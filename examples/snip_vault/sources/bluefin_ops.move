/// Bluefin Spot snip (buy + LP) and sell — Pool<Token, SUI> (token is coin A).
/// Uses `bluefin_spot::pool` public APIs (not gateway). See
/// `docs/contracts/bluefin-spot-contract-interface-main/sources/pool.move`.
module snip_vault::bluefin_ops;

use bluefin_spot::config::GlobalConfig;
use bluefin_spot::pool::{Self, Pool};
use bluefin_spot::position::Position;
use cetusclmm::tick_math;
use snip_vault::vault::{Self, Vault};
use sui::balance::{Self, Balance};
use sui::clock::Clock;
use sui::coin::{Self, Coin};
use sui::event;
use sui::sui::SUI;

#[error]
const ETokenForLpZero: vector<u8> = b"token amount for LP must be positive";

public struct BluefinSniped has copy, drop {
    vault_id: ID,
    pool_id: ID,
    buy_sui: u64,
    token_received: u64,
    token_for_lp: u64,
}

public struct BluefinSold has copy, drop {
    vault_id: ID,
    pool_id: ID,
    token_in: u64,
    sui_out: u64,
}

/// Buy token with SUI then open a Bluefin position + add liquidity in one transaction.
public fun snip_and_lp_bluefin<Token>(
    vault: &mut Vault,
    config: &GlobalConfig,
    pool: &mut Pool<Token, SUI>,
    sui_in: Coin<SUI>,
    tick_lower: u32,
    tick_upper: u32,
    token_for_lp: u64,
    clock: &Clock,
    ctx: &mut TxContext,
) {
    vault::assert_authorized(vault, ctx);
    let buy_sui = coin::value(&sui_in);
    let pool_id = object::id(pool);

    let token_coin = swap_b2a(config, pool, sui_in, clock, ctx);
    let token_received = coin::value(&token_coin);

    let lp_amount = if (token_for_lp > token_received) {
        token_received
    } else {
        token_for_lp
    };
    assert!(lp_amount > 0, ETokenForLpZero);

    let mut token_coin = token_coin;
    let lp_coin = token_coin.split(lp_amount, ctx);
    if (coin::value(&token_coin) > 0) {
        vault::deposit_coin(vault, token_coin);
    } else {
        coin::destroy_zero(token_coin);
    };

    let mut position = pool::open_position<Token, SUI>(
        config,
        pool,
        tick_lower,
        tick_upper,
        ctx,
    );

    // Fixed coin A (token); supply empty SUI balance — pool pulls what it needs from bal_a.
    let bal_a = coin::into_balance(lp_coin);
    let bal_b = balance::zero<SUI>();
    let (_used_a, _used_b, rem_a, rem_b) = pool::add_liquidity_with_fixed_amount<Token, SUI>(
        clock,
        config,
        pool,
        &mut position,
        bal_a,
        bal_b,
        lp_amount,
        true,
    );
    deposit_balance_optional(vault, rem_a);
    deposit_balance_optional(vault, rem_b);

    vault::store_position_object(vault, pool_id, position);

    event::emit(BluefinSniped {
        vault_id: object::id(vault),
        pool_id,
        buy_sui,
        token_received,
        token_for_lp: lp_amount,
    });
}

/// Sell token from vault; returns SUI for the bot PTB to merge into gas coin.
public fun sell_bluefin<Token>(
    vault: &mut Vault,
    config: &GlobalConfig,
    pool: &mut Pool<Token, SUI>,
    amount: u64,
    clock: &Clock,
    ctx: &mut TxContext,
): Coin<SUI> {
    vault::assert_authorized(vault, ctx);
    let token_coin = vault::withdraw_coin<Token>(vault, amount, ctx);
    let token_in = coin::value(&token_coin);
    let sui_out = swap_a2b(config, pool, token_coin, clock, ctx);
    event::emit(BluefinSold {
        vault_id: object::id(vault),
        pool_id: object::id(pool),
        token_in,
        sui_out: coin::value(&sui_out),
    });
    sui_out
}

fun swap_a2b<Token>(
    config: &GlobalConfig,
    pool: &mut Pool<Token, SUI>,
    coin_a: Coin<Token>,
    clock: &Clock,
    ctx: &mut TxContext,
): Coin<SUI> {
    let amount_in = coin::value(&coin_a);
    let balance_a = coin::into_balance(coin_a);
    let balance_b = balance::zero<SUI>();
    let (receive_a, receive_b) = pool::swap<Token, SUI>(
        clock,
        config,
        pool,
        balance_a,
        balance_b,
        true,
        true,
        amount_in,
        0,
        tick_math::min_sqrt_price() + 1,
    );
    destroy_balance_zero(receive_a);
    coin::from_balance(receive_b, ctx)
}

fun swap_b2a<Token>(
    config: &GlobalConfig,
    pool: &mut Pool<Token, SUI>,
    coin_b: Coin<SUI>,
    clock: &Clock,
    ctx: &mut TxContext,
): Coin<Token> {
    let amount_in = coin::value(&coin_b);
    let balance_b = coin::into_balance(coin_b);
    let balance_a = balance::zero<Token>();
    let (receive_a, receive_b) = pool::swap<Token, SUI>(
        clock,
        config,
        pool,
        balance_a,
        balance_b,
        false,
        true,
        amount_in,
        0,
        tick_math::max_sqrt_price() - 1,
    );
    destroy_balance_zero(receive_b);
    coin::from_balance(receive_a, ctx)
}

fun deposit_balance_optional<T>(vault: &mut Vault, bal: Balance<T>) {
    if (balance::value(&bal) == 0) {
        balance::destroy_zero(bal);
    } else {
        vault::deposit_balance(vault, bal);
    }
}

fun destroy_balance_zero<T>(bal: Balance<T>) {
    bal.destroy_zero();
}
