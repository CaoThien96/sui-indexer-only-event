//! Bluefin Spot wallet LP fallback (open_position + gateway provide fixed amount).
//!
//! Contract APIs from `docs/contracts/bluefin-spot-contract-interface-main/`:
//! - `pool::open_position`
//! - `gateway::provide_liquidity_with_fixed_amount` (entry; residuals to sender)

use anyhow::{Context, Result};
use sui_types::base_types::{ObjectRef, SuiAddress};
use sui_types::programmable_transaction_builder::ProgrammableTransactionBuilder;
use sui_types::transaction::{Argument, Command, ObjectArg, TransactionData};
use tracing::info;

use crate::bot::config::BotRuntime;
use crate::bot::pool_shared::persist_pool_shared_version;
use crate::bot::state::BotStateStore;
use crate::bot::token_type::{normalize_coin_type, parse_type_tag};
use crate::dex::agg_swap::clock_arg;
use crate::telegram_format::format_add_liquidity_fail;

/// Origin package (event types + modules). Entry calls use this package ID.
const BLUEFIN_PACKAGE: &str =
    "0x3492c874c1e3b3e2984e8c41b589e642d4d0a5d6459e5a9cfc2d52fd7c89c267";
const BLUEFIN_GLOBAL_CONFIG: &str =
    "0x03db251ba509a8d5d8777b6338836082335d93eecbdd09a11e190a1cff51c352";

const TICK_LOWER: u32 = 37_680;
const TICK_UPPER: u32 = 69_120;
const TOKEN_FOR_LP: u64 = 1_000_000_000;

pub async fn open_pool_position_with_lp_fixed(
    runtime: &BotRuntime,
    store: Option<&BotStateStore>,
    pool: &str,
    symbol: &str,
    notify_fail: bool,
    dry_run: bool,
) -> Result<String> {
    let mut attempt = 0;
    let mut last_err: Option<anyhow::Error> = None;
    let max_attempts = if dry_run { 1 } else { 3 };
    while attempt < max_attempts {
        match try_open(runtime, store, pool, dry_run).await {
            Ok(digest) => {
                info!(digest = %digest, pool = %pool, "bluefin lp fixed success");
                return Ok(digest);
            }
            Err(err) => {
                last_err = Some(err);
                attempt += 1;
                if attempt >= max_attempts {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    }
    let err = last_err.unwrap_or_else(|| anyhow::anyhow!("bluefin lp failed with no attempts"));
    if notify_fail {
        crate::telegram_notify::send_bot_message(&format_add_liquidity_fail(
            symbol,
            pool,
            &err.to_string(),
        ))
        .await;
    }
    Err(err)
}

async fn try_open(
    runtime: &BotRuntime,
    store: Option<&BotStateStore>,
    pool: &str,
    dry_run: bool,
) -> Result<String> {
    let rpc = &runtime.rpc;
    let vault = &runtime.vault;
    let sender = vault.address();
    let token_type = rpc.get_pool_token_type(pool).await?;
    let sui_type = "0x2::sui::SUI";

    let mut ptb = ProgrammableTransactionBuilder::new();
    let token_coin = take_coin(rpc, &mut ptb, sender, &token_type, TOKEN_FOR_LP).await?;
    // Provide enough SUI for the other side; gateway returns unused to sender.
    let sui_coin = take_coin(rpc, &mut ptb, sender, sui_type, 10_000_000_000).await?;

    let config = ptb.obj(rpc.object_arg(BLUEFIN_GLOBAL_CONFIG, false).await?)?;
    let pool_raw = rpc.object_arg(pool, true).await?;
    persist_pool_shared_version(store, pool, &pool_raw).await?;
    let pool_obj = ptb.obj(pool_raw)?;
    let lower = ptb.pure(TICK_LOWER)?;
    let upper = ptb.pure(TICK_UPPER)?;
    let clock = clock_arg(&mut ptb)?;

    let position = ptb.programmable_move_call(
        BLUEFIN_PACKAGE.parse()?,
        "pool".parse()?,
        "open_position".parse()?,
        vec![parse_type_tag(&token_type)?, parse_type_tag(sui_type)?],
        vec![config, pool_obj, lower, upper],
    );

    let amount = ptb.pure(TOKEN_FOR_LP)?;
    let coin_a_max = ptb.pure(TOKEN_FOR_LP)?;
    let coin_b_max = ptb.pure(10_000_000_000u64)?;
    let is_fixed_a = ptb.pure(true)?;

    // Re-fetch shared args for second call (config/pool already used once as ObjectArg —
    // reuse NestedResult-friendly inputs by re-adding object args).
    let config2 = ptb.obj(rpc.object_arg(BLUEFIN_GLOBAL_CONFIG, false).await?)?;
    let pool2 = ptb.obj(rpc.object_arg(pool, true).await?)?;

    ptb.programmable_move_call(
        BLUEFIN_PACKAGE.parse()?,
        "gateway".parse()?,
        "provide_liquidity_with_fixed_amount".parse()?,
        vec![parse_type_tag(&token_type)?, parse_type_tag(sui_type)?],
        vec![
            clock,
            config2,
            pool2,
            position,
            token_coin,
            sui_coin,
            amount,
            coin_a_max,
            coin_b_max,
            is_fixed_a,
        ],
    );

    ptb.transfer_arg(sender, position);

    let gas = select_gas(rpc, sender).await?;
    let gas_price = rpc.get_reference_gas_price().await?;
    let tx_data =
        TransactionData::new_programmable(sender, vec![gas], ptb.finish(), 500_000_000, gas_price);
    let sig = vault.sign_transaction(&tx_data);
    rpc.execute_or_dry_run(tx_data, sig, dry_run, None).await
}

async fn take_coin(
    rpc: &crate::provider::SuiRpcClient,
    ptb: &mut ProgrammableTransactionBuilder,
    owner: SuiAddress,
    coin_type: &str,
    amount: u64,
) -> Result<Argument> {
    if coin_type == "0x2::sui::SUI" {
        let amt = ptb.pure(amount)?;
        return Ok(ptb.command(Command::SplitCoins(Argument::GasCoin, vec![amt])));
    }
    let coins = rpc.get_coins(owner, &normalize_coin_type(coin_type)).await?;
    let first = coins.first().context("no coin")?;
    let object_ref = rpc.get_object_ref(&first.coin_object_id).await?;
    let arg = ptb.obj(ObjectArg::ImmOrOwnedObject(object_ref))?;
    if amount > 0 {
        let amt = ptb.pure(amount)?;
        Ok(ptb.command(Command::SplitCoins(arg, vec![amt])))
    } else {
        Ok(arg)
    }
}

async fn select_gas(
    rpc: &crate::provider::SuiRpcClient,
    owner: SuiAddress,
) -> Result<ObjectRef> {
    let coins = rpc.get_coins(owner, "0x2::sui::SUI").await?;
    let first = coins.first().context("gas coin")?;
    rpc.get_object_ref(&first.coin_object_id).await
}
