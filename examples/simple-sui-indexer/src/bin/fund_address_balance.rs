//! Move Coin<SUI> objects into the sender's SUI address balance via `coin::send_funds`.
//!
//! Gas is paid from the smallest coin that covers the budget. Every other coin is
//! merged and deposited into the address balance. Address-balance sells reserve
//! `SNIP_VAULT_GAS_BUDGET` (500000000) from that balance, not from coin objects.
//!
//!   cd examples/simple-sui-indexer
//!   cargo run --release --bin fund-address-balance -- --amount 20000000000
//!   cargo run --release --bin fund-address-balance --            # all non-gas coins

use anyhow::{bail, Context, Result};
use clap::Parser;
use simple_sui_indexer::bootstrap;
use simple_sui_indexer::bot::token_type::parse_type_tag;
use simple_sui_indexer::provider::{SuiRpcClient, VaultKeypair};
use sui_types::base_types::{ObjectID, ObjectRef};
use sui_types::programmable_transaction_builder::ProgrammableTransactionBuilder;
use sui_types::transaction::{Argument, Command, ObjectArg, TransactionData};

const GAS_BUDGET: u64 = 100_000_000;

#[derive(Parser, Debug)]
#[command(name = "fund-address-balance")]
struct Args {
    /// MIST to deposit. Omit to deposit every coin except the gas coin.
    #[arg(long)]
    amount: Option<u64>,

    #[arg(long)]
    dry_run: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let dotenv = bootstrap::load_dotenv();
    bootstrap::init_tracing();
    bootstrap::log_dotenv_load(&dotenv);

    let args = Args::parse();
    let vault = VaultKeypair::from_env()?;
    let rpc = SuiRpcClient::from_env().await?;
    let sender = vault.address();

    let mut coins = rpc.get_coins(sender, "0x2::sui::SUI").await?;
    if coins.is_empty() {
        bail!("no Coin<SUI> objects");
    }
    coins.sort_by_key(|c| c.balance);

    let gas_idx = coins
        .iter()
        .position(|c| c.balance >= GAS_BUDGET as u128)
        .context("no coin covers the gas budget")?;
    let gas_coin = coins.remove(gas_idx);
    let gas_ref = rpc.get_object_ref(&gas_coin.coin_object_id).await?;

    let mut source_refs = Vec::new();
    let mut source_total: u128 = 0;
    for coin in &coins {
        source_refs.push(rpc.get_object_ref(&coin.coin_object_id).await?);
        source_total += coin.balance;
    }

    let deposit = match args.amount {
        Some(amount) => {
            if amount == 0 {
                bail!("amount must be positive");
            }
            if source_refs.is_empty() {
                let spendable = gas_coin.balance.saturating_sub(GAS_BUDGET as u128);
                if u128::from(amount) > spendable {
                    bail!("only one coin; max deposit after gas reserve is {spendable}");
                }
                amount
            } else if u128::from(amount) > source_total {
                bail!("non-gas coins total {source_total} < requested {amount}");
            } else {
                amount
            }
        }
        None => {
            if source_refs.is_empty() {
                bail!("only one coin; pass --amount, leaving {GAS_BUDGET} for gas");
            }
            u64::try_from(source_total).context("source total exceeds u64")?
        }
    };

    println!(
        "sender={sender} deposit={deposit} gas_coin={} gas_balance={} source_coins={} source_total={source_total}",
        gas_coin.coin_object_id,
        gas_coin.balance,
        source_refs.len(),
    );

    let mut ptb = ProgrammableTransactionBuilder::new();
    let coin_arg = if source_refs.is_empty() {
        let amt = ptb.pure(deposit)?;
        ptb.command(Command::SplitCoins(Argument::GasCoin, vec![amt]))
    } else {
        let primary = merge_sources(&mut ptb, &source_refs)?;
        if u128::from(deposit) == source_total {
            primary
        } else {
            let amt = ptb.pure(deposit)?;
            ptb.command(Command::SplitCoins(primary, vec![amt]))
        }
    };

    let recipient = ptb.pure(sender)?;
    ptb.programmable_move_call(
        ObjectID::from_hex_literal("0x2").context("0x2")?,
        "coin".parse()?,
        "send_funds".parse()?,
        vec![parse_type_tag("0x2::sui::SUI")?],
        vec![coin_arg, recipient],
    );

    let gas_price = rpc.get_reference_gas_price().await?;
    let tx_data = TransactionData::new_programmable(
        sender,
        vec![gas_ref],
        ptb.finish(),
        GAS_BUDGET,
        gas_price,
    );
    let sig = vault.sign_transaction(&tx_data);
    let digest = rpc
        .execute_or_dry_run(tx_data, sig, args.dry_run, Some("WaitForLocalExecution"))
        .await?;
    println!("{digest}");
    println!("check suix_getBalance fundsInAddressBalance for {sender}");
    Ok(())
}

fn merge_sources(ptb: &mut ProgrammableTransactionBuilder, refs: &[ObjectRef]) -> Result<Argument> {
    let primary = ptb.obj(ObjectArg::ImmOrOwnedObject(refs[0]))?;
    if refs.len() > 1 {
        let rest = refs[1..]
            .iter()
            .map(|r| ptb.obj(ObjectArg::ImmOrOwnedObject(*r)))
            .collect::<Result<Vec<_>, _>>()?;
        ptb.command(Command::MergeCoins(primary, rest));
    }
    Ok(primary)
}
