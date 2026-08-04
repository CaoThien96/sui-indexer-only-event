//! Scan sniped tokens in vault Bag and estimate SUI output.
//!
//! Requires `DATABASE_URL`, `MAIN_RPC`, `VAULT_PATH`,
//! `USE_SNIP_VAULT=true`, `SNIP_VAULT_PACKAGE`, `SNIP_VAULT_OBJECT_ID`.
//!
//! Example:
//!   cargo run --release --bin vault-scan -- \
//!     --after 2026-06-28T10:14:05Z --limit 200
//!
//! Quiet table output (default). CSV for scripts:
//!   cargo run --release --bin vault-scan -- --format csv

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use simple_sui_indexer::bootstrap;
use simple_sui_indexer::bot::config::BotRuntime;
use simple_sui_indexer::bot::state::Dex;
use tokio_postgres::NoTls;

#[derive(Parser, Debug)]
#[command(name = "vault-scan")]
struct Args {
    /// RFC3339 timestamp filter on `bot_tokens.created_at`.
    #[arg(long, default_value = "2026-06-28T10:14:05Z")]
    after: String,

    /// Optional max rows from DB before on-chain quoting.
    #[arg(long)]
    limit: Option<i64>,

    /// Skip rows where vault Bag balance is below this amount (base units).
    #[arg(long, default_value_t = 0)]
    min_bag_mist: u64,

    /// Output format.
    #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
    format: OutputFormat,

    /// Suppress RPC/tracing noise (recommended).
    #[arg(long, default_value_t = true)]
    quiet: bool,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum OutputFormat {
    Table,
    Csv,
}

#[derive(Debug)]
struct Candidate {
    token: String,
    symbol: String,
    decimals: i32,
    pool: String,
    dex: Dex,
    created_at: String,
}

#[derive(Debug)]
struct OutputRow {
    token: String,
    symbol: String,
    pool: String,
    dex: Dex,
    created_at: String,
    decimals: i32,
    bag_balance_mist: u64,
    estimated_sui_mist: Option<u64>,
    error: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let dotenv = bootstrap::load_dotenv();
    let args = Args::parse();
    if args.quiet && std::env::var_os("RUST_LOG").is_none() {
        init_tracing_quiet();
    } else {
        bootstrap::init_tracing();
    }
    bootstrap::log_dotenv_load(&dotenv);
    let runtime = BotRuntime::init().await?;
    let vault = runtime
        .snip_vault
        .as_ref()
        .context("USE_SNIP_VAULT must be true with SNIP_VAULT_PACKAGE and SNIP_VAULT_OBJECT_ID")?;
    let db_url = std::env::var("DATABASE_URL").context("DATABASE_URL must be set")?;
    let after = chrono::DateTime::parse_from_rfc3339(&args.after)
        .with_context(|| format!("invalid --after timestamp: {}", args.after))?
        .with_timezone(&chrono::Utc);

    let (client, connection) = tokio_postgres::connect(&db_url, NoTls)
        .await
        .context("connect DATABASE_URL")?;
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let sql = if args.limit.is_some() {
        r#"
        SELECT t.id, t.symbol, t.decimals, t.pool_id, p.dex::text, t.created_at
        FROM bot_tokens t
        INNER JOIN bot_pools p ON p.id = t.pool_id
        WHERE t.created_at > $1
          AND t.status::text IN ('listing','done')
          AND t.pool_id IS NOT NULL
        ORDER BY t.created_at DESC
        LIMIT $2
        "#
    } else {
        r#"
        SELECT t.id, t.symbol, t.decimals, t.pool_id, p.dex::text, t.created_at
        FROM bot_tokens t
        INNER JOIN bot_pools p ON p.id = t.pool_id
        WHERE t.created_at > $1
          AND t.status::text IN ('listing','done')
          AND t.pool_id IS NOT NULL
        ORDER BY t.created_at DESC
        "#
    };

    let rows = if let Some(limit) = args.limit {
        client.query(sql, &[&after, &limit]).await?
    } else {
        client.query(sql, &[&after]).await?
    };

    let mut candidates = Vec::with_capacity(rows.len());
    for row in rows {
        let dex = match row.get::<_, String>(4).as_str() {
            "CETUS" => Dex::Cetus,
            "TURBOS" => Dex::Turbos,
            "BLUEFIN" => Dex::Bluefin,
            _ => continue,
        };
        candidates.push(Candidate {
            token: row.get(0),
            symbol: row.get(1),
            decimals: row.get(2),
            pool: row.get(3),
            dex,
            created_at: row
                .get::<_, chrono::DateTime<chrono::Utc>>(5)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
    }

    let total = candidates.len();
    if args.quiet && matches!(args.format, OutputFormat::Table) {
        eprintln!("vault-scan: {total} token(s) after {after} …");
    }

    let mut out = Vec::new();
    for (i, c) in candidates.into_iter().enumerate() {
        if args.quiet && matches!(args.format, OutputFormat::Table) {
            eprint!("\r[{}/{}] {} …", i + 1, total, c.symbol);
        }

        let bag_balance = match vault.vault_token_balance(&runtime, &c.token).await {
            Ok(v) => v,
            Err(err) => {
                out.push(OutputRow {
                    token: c.token,
                    symbol: c.symbol,
                    pool: c.pool,
                    dex: c.dex,
                    created_at: c.created_at,
                    decimals: c.decimals,
                    bag_balance_mist: 0,
                    estimated_sui_mist: None,
                    error: Some(format!("token_balance failed: {err}")),
                });
                continue;
            }
        };

        if bag_balance < args.min_bag_mist {
            continue;
        }
        if bag_balance == 0 {
            out.push(OutputRow {
                token: c.token,
                symbol: c.symbol,
                pool: c.pool,
                dex: c.dex,
                created_at: c.created_at,
                decimals: c.decimals,
                bag_balance_mist: 0,
                estimated_sui_mist: Some(0),
                error: None,
            });
            continue;
        }

        let quote = vault
            .quote_sell_to_sui(
                &runtime,
                None,
                c.dex,
                &c.token,
                &c.pool,
                bag_balance,
                true,
            )
            .await;

        match quote {
            Ok(estimated_sui_mist) => out.push(OutputRow {
                token: c.token,
                symbol: c.symbol,
                pool: c.pool,
                dex: c.dex,
                created_at: c.created_at,
                decimals: c.decimals,
                bag_balance_mist: bag_balance,
                estimated_sui_mist: Some(estimated_sui_mist),
                error: None,
            }),
            Err(err) => out.push(OutputRow {
                token: c.token,
                symbol: c.symbol,
                pool: c.pool,
                dex: c.dex,
                created_at: c.created_at,
                decimals: c.decimals,
                bag_balance_mist: bag_balance,
                estimated_sui_mist: None,
                error: Some(err.to_string()),
            }),
        }
    }

    if args.quiet && matches!(args.format, OutputFormat::Table) {
        eprintln!();
    }

    out.sort_by(|a, b| {
        b.estimated_sui_mist
            .unwrap_or(0)
            .cmp(&a.estimated_sui_mist.unwrap_or(0))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    match args.format {
        OutputFormat::Csv => print_csv(&out),
        OutputFormat::Table => print_table(&out, &args.after),
    }

    Ok(())
}

fn init_tracing_quiet() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("error"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn print_csv(rows: &[OutputRow]) {
    println!(
        "symbol,dex,pool,token,created_at,bag_balance_mist,bag_balance_ui,estimated_sui_mist,estimated_sui_ui,error"
    );
    for row in rows {
        let bag_ui = to_ui(row.bag_balance_mist, row.decimals as u32);
        let est_ui = row
            .estimated_sui_mist
            .map(|v| to_ui(v, 9))
            .unwrap_or_default();
        let est_raw = row
            .estimated_sui_mist
            .map(|v| v.to_string())
            .unwrap_or_default();
        let err = row.error.clone().unwrap_or_default().replace('\n', " ");
        println!(
            "{},{},{},{},{},{},{},{},{},{}",
            row.symbol,
            row.dex.as_str(),
            row.pool,
            row.token,
            row.created_at,
            row.bag_balance_mist,
            bag_ui,
            est_raw,
            est_ui,
            err
        );
    }
}

fn print_table(rows: &[OutputRow], after: &str) {
    let quoted: u64 = rows
        .iter()
        .filter_map(|r| r.estimated_sui_mist)
        .sum();
    let failed = rows.iter().filter(|r| r.error.is_some()).count();
    let ok = rows.len().saturating_sub(failed);

    println!();
    println!("vault-scan  after={after}");
    println!(
        "rows={}  quoted_ok={}  quote_failed={}  total_est_sui={} SUI",
        rows.len(),
        ok,
        failed,
        to_ui(quoted, 9)
    );
    println!();

    if rows.is_empty() {
        println!("(no rows)");
        return;
    }

    println!(
        "{:>3}  {:<12} {:<6} {:>14} {:>12} {:>14}  {}",
        "#",
        "SYMBOL",
        "DEX",
        "BAG",
        "EST SUI",
        "CREATED",
        "NOTE"
    );
    println!("{}", "-".repeat(88));

    for (i, row) in rows.iter().enumerate() {
        let bag = to_ui_compact(row.bag_balance_mist, row.decimals as u32);
        let est = row
            .estimated_sui_mist
            .map(|v| to_ui_compact(v, 9))
            .unwrap_or_else(|| "—".into());
        let created = short_ts(&row.created_at);
        let note = row
            .error
            .as_deref()
            .map(short_error)
            .unwrap_or_default();

        println!(
            "{:>3}  {:<12} {:<6} {:>14} {:>12} {:>14}  {}",
            i + 1,
            trunc(&row.symbol, 12),
            row.dex.as_str(),
            bag,
            est,
            created,
            note
        );
    }

    println!();
    println!("pool / token (full ids):");
    for row in rows {
        println!(
            "  {}  pool={}  token={}",
            row.symbol,
            short_id(&row.pool),
            short_token_type(&row.token)
        );
    }
}

fn short_ts(ts: &str) -> String {
    ts.strip_suffix('Z')
        .unwrap_or(ts)
        .get(5..16)
        .map(str::to_string)
        .unwrap_or_else(|| ts.to_string())
}

fn short_id(id: &str) -> String {
    if id.len() <= 18 {
        return id.to_string();
    }
    format!("{}…{}", &id[..8], &id[id.len() - 6..])
}

fn short_token_type(token: &str) -> String {
    if let Some((pkg, rest)) = token.split_once("::") {
        return format!("{}::{}", short_id(pkg), rest);
    }
    short_id(token)
}

fn trunc(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max.saturating_sub(1)])
    }
}

fn short_error(err: &str) -> String {
    if let Some(idx) = err.find("MoveAbort") {
        let tail = &err[idx..];
        if let Some(end) = tail.find(" in command") {
            return trunc(&tail[..end], 48);
        }
        return trunc(tail, 48);
    }
    if let Some(idx) = err.find("quote sell devInspect failed: ") {
        return trunc(&err[idx + "quote sell devInspect failed: ".len()..], 48);
    }
    trunc(err, 48)
}

fn to_ui(value: u64, decimals: u32) -> String {
    if decimals == 0 {
        return value.to_string();
    }
    let div = 10u128.pow(decimals);
    let v = value as u128;
    let whole = v / div;
    let frac = v % div;
    format!("{whole}.{frac:0width$}", width = decimals as usize)
}

fn to_ui_compact(value: u64, decimals: u32) -> String {
    let full = to_ui(value, decimals);
    if let Some((whole, frac)) = full.split_once('.') {
        let trimmed = frac.trim_end_matches('0');
        if trimmed.is_empty() {
            return whole.to_string();
        }
        let show = trimmed.len().min(6);
        return format!("{whole}.{}", &trimmed[..show]);
    }
    full
}
