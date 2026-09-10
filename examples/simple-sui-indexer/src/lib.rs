pub mod app_metrics;
pub mod bootstrap;
pub mod bot;
pub mod clickhouse_events;
pub mod dex;
pub mod handlers;
pub mod metrics_config;
pub mod models;
pub mod prefix;
pub mod provider;
pub mod static_event_decode;
pub mod telegram_format;
pub mod telegram_notify;

pub mod schema;

use std::sync::Arc;

use anyhow::{Result, bail};
use clap::Parser;
use diesel_migrations::{EmbeddedMigrations, embed_migrations};
use handlers::EventTypeHandler;
use sui_indexer_alt_framework::pipeline::Processor;
use sui_indexer_alt_framework::{
    cluster::Args,
    ingestion::{IngestConcurrencyConfig, IngestionConfig},
    pipeline::{CommitterConfig, sequential::SequentialConfig},
    postgres::DbArgs,
    service::Error,
};
use tracing::info;
use url::Url;

use crate::bootstrap::{IndexerRuntime, log_key_builtin_metrics};
use crate::bot::reactor::try_init_reactor;

const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");
const COLLECT_INTERVAL_MS: u64 = 100;
/// Public GCS (`checkpoints.mainnet.sui.io`) returns 429 SlowDown when too many
/// parallel HTTP/1.1 GETs hit the shared bucket. Default framework max is 500.
const DEFAULT_INGEST_CONCURRENCY_MAX: usize = 16;

fn ingestion_config() -> IngestionConfig {
    let max = std::env::var("INGEST_CONCURRENCY_MAX")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|&v| v >= 1)
        .unwrap_or(DEFAULT_INGEST_CONCURRENCY_MAX);
    let initial = max.min(8).max(1);
    IngestionConfig {
        ingest_concurrency: IngestConcurrencyConfig::Adaptive {
            initial,
            min: 1,
            max,
            dead_band: None,
        },
        retry_interval_ms: 500,
        ..Default::default()
    }
}

fn sequential_config() -> SequentialConfig {
    SequentialConfig {
        committer: CommitterConfig {
            collect_interval_ms: COLLECT_INTERVAL_MS,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn parse_event_type_prefixes() -> Result<Vec<String>> {
    let raw = std::env::var("EVENT_TYPE_PREFIXES").map_err(|_| {
        anyhow::anyhow!(
            "EVENT_TYPE_PREFIXES must be set (comma-separated Move event type prefixes)"
        )
    })?;

    let prefixes: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();

    if prefixes.is_empty() {
        bail!("EVENT_TYPE_PREFIXES is empty after parsing; provide at least one prefix");
    }

    for prefix in &prefixes {
        if !prefix.contains("::") {
            bail!(
                "Invalid prefix '{prefix}': each prefix must contain '::' (e.g. 0xabc:: or 0xabc::pool)"
            );
        }
    }

    Ok(prefixes)
}

pub async fn run_indexer() -> Result<()> {
    let dotenv = bootstrap::load_dotenv();
    bootstrap::init_tracing();
    bootstrap::log_dotenv_load(&dotenv);

    let database_url_str = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set in the environment");
    let database_url = database_url_str
        .parse::<Url>()
        .expect("Invalid database URL");

    let mut args = Args::parse();
    metrics_config::apply_metrics_env(&mut args);
    metrics_config::log_metrics_endpoint(&args);

    let streaming_url = args.client_args.streaming.streaming_url.as_ref().map(|u| {
        format!(
            "{}://{}{}",
            u.scheme().map(|s| s.as_str()).unwrap_or("https"),
            u.host().unwrap_or(""),
            if u.path().is_empty() || u.path() == "/" {
                ""
            } else {
                u.path()
            }
        )
    });
    let has_streaming_bearer = args
        .client_args
        .streaming
        .streaming_auth_bearer
        .as_ref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    info!(
        ?streaming_url,
        has_streaming_bearer,
        "Streaming client config (Bearer value never logged)"
    );

    info!("Parsed CLI arguments and initialized runtime");
    let event_type_prefixes = parse_event_type_prefixes()?;
    info!(
        event_type_prefix_count = event_type_prefixes.len(),
        event_type_prefixes = ?event_type_prefixes,
        "Loaded EVENT_TYPE_PREFIXES configuration"
    );

    let metrics_prefix = metrics_config::metrics_prefix_from_env();
    if let Some(ref prefix) = metrics_prefix {
        info!(metrics_prefix = %prefix, "Using Prometheus metric name prefix");
    }

    let pipeline_config = sequential_config();
    info!(
        collect_interval_ms = COLLECT_INTERVAL_MS,
        "Using sequential pipeline config"
    );

    let ingest_cfg = ingestion_config();
    info!(
        ingest_concurrency_max = ingest_cfg.ingest_concurrency.max(),
        retry_interval_ms = ingest_cfg.retry_interval_ms,
        "Using GCS-safe ingestion config"
    );

    let mut runtime = IndexerRuntime::build(
        database_url,
        DbArgs::default(),
        args,
        ingest_cfg,
        &MIGRATIONS,
        metrics_prefix,
    )
    .await?;
    info!("Indexer runtime initialized (Postgres + Prometheus)");

    let ch_writer = Arc::new(clickhouse_events::ClickHouseEventsWriter::from_env()?);
    info!("ClickHouse events writer configured (PostgreSQL watermarks only)");

    let bot_reactor = try_init_reactor(&database_url_str)
        .await?
        .map(|reactor| {
            info!("Bot reactor enabled");
            reactor
        });
    if bot_reactor.is_none() {
        info!("Bot reactor disabled (set BOT_ENABLED=true to enable)");
    }

    let app_metrics = Arc::clone(&runtime.app_metrics);
    runtime
        .indexer
        .sequential_pipeline(
            EventTypeHandler::new(
                event_type_prefixes,
                app_metrics,
                ch_writer,
                bot_reactor,
            ),
            pipeline_config,
        )
        .await?;
    info!("Event prefix pipeline registered, indexer is starting");

    log_key_builtin_metrics(&runtime.indexer, EventTypeHandler::NAME);

    match runtime.run().await {
        Ok(()) | Err(Error::Terminated) => {
            info!("Indexer terminated normally");
            Ok(())
        }
        Err(Error::Aborted) => bail!("Indexer aborted due to an unexpected error"),
        Err(Error::Task(e)) => bail!(e),
    }
}
