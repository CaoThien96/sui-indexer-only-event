//! Cetus CLMM tick helpers for token-only LP.
//!
//! CLMM: only coin A when `current < lower`; only coin B when `current >= upper`.

use anyhow::{bail, ensure, Result};
use serde_json::Value;

const MIN_TICK: i32 = -443_636;
const MAX_TICK: i32 = 443_636;
/// Nest `TX2_RANGE_WIDTH_TICKS` (69120 - 37680), rounded down per spacing.
const DEFAULT_WIDTH: i32 = 31_440;
/// Legacy high token-only anchor to preserve the large empty gap below range.
const LEGACY_A_LOWER_ANCHOR: i32 = 37_680;

/// Default human-sized LP size (1 whole token). Raw = `10^decimals`.
pub const LP_HUMAN_TOKENS: u64 = 2;

pub fn i32_as_u32(v: i32) -> u32 {
    v as u32
}

pub fn u32_as_i32(v: u32) -> i32 {
    v as i32
}

fn floor_div(a: i32, b: i32) -> i32 {
    let d = a / b;
    let r = a % b;
    if r != 0 && a < 0 {
        d - 1
    } else {
        d
    }
}

fn ceil_div(a: i32, b: i32) -> i32 {
    let d = a / b;
    let r = a % b;
    if r != 0 && a > 0 {
        d + 1
    } else {
        d
    }
}

pub fn align_down(tick: i32, spacing: i32) -> i32 {
    floor_div(tick, spacing) * spacing
}

pub fn align_up(tick: i32, spacing: i32) -> i32 {
    ceil_div(tick, spacing) * spacing
}

/// Nest `pumpOffsetTicks(pumpPct, spacing)` — tick delta for a `pump_pct` price move, aligned up.
/// `pump_pct` is percent (e.g. `4.0` = +4%). Default `0` → no offset.
pub fn pump_offset_ticks(pump_pct: f64, spacing: i32) -> i32 {
    if pump_pct <= 0.0 || spacing <= 0 {
        return 0;
    }
    let ratio = 1.0 + pump_pct / 100.0;
    let ticks = (ratio.ln() / 1.0001_f64.ln()).round() as i32;
    if ticks <= 0 {
        return 0;
    }
    align_up(ticks, spacing)
}

/// Parse `(tick_spacing, current_tick)` from a Cetus pool `sui_getObject` JSON.
pub fn parse_pool_tick_state(pool_json: &Value) -> Result<(u32, i32)> {
    let fields = pool_json
        .pointer("/data/content/fields")
        .ok_or_else(|| anyhow::anyhow!("pool fields missing"))?;
    let spacing = fields
        .get("tick_spacing")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| anyhow::anyhow!("tick_spacing missing"))? as u32;
    let bits = fields
        .pointer("/current_tick_index/fields/bits")
        .and_then(|b| b.as_u64())
        .ok_or_else(|| anyhow::anyhow!("current_tick_index missing"))? as u32;
    Ok((spacing, u32_as_i32(bits)))
}

/// Parse `(coin_type_a, coin_type_b)` from Cetus `Pool<A, B>` type string on the object.
pub fn parse_pool_coin_types(pool_json: &Value) -> Result<(String, String)> {
    let pool_type = pool_json
        .pointer("/data/type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("pool type missing"))?;
    let inner = pool_type
        .split('<')
        .nth(1)
        .map(|s| s.trim_end_matches('>'))
        .ok_or_else(|| anyhow::anyhow!("pool type generics missing"))?;
    let mut parts = inner.split(',').map(str::trim);
    let coin_a = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("pool coin_type_a missing"))?;
    let coin_b = parts
        .next()
        .ok_or_else(|| anyhow::anyhow!("pool coin_type_b missing"))?;
    Ok((
        crate::bot::token_type::normalize_coin_type(coin_a),
        crate::bot::token_type::normalize_coin_type(coin_b),
    ))
}

/// Token-only range above (A) or below (B) spot.
/// - A-side keeps legacy high-anchor placement (spacing-aligned) to preserve jump behavior.
/// - B-side stays spot-adjacent (with optional pump offset).
/// Returns Cetus `u32` tick encodings (two's-complement bits for negative ticks).
pub fn token_only_tick_range(
    current: i32,
    spacing: u32,
    token_is_coin_a: bool,
    pump_pct: f64,
) -> Result<(u32, u32)> {
    ensure!(spacing > 0, "tick_spacing must be > 0");
    let spacing = i32::try_from(spacing).map_err(|_| anyhow::anyhow!("tick_spacing too large"))?;

    let width = {
        let w = (DEFAULT_WIDTH / spacing) * spacing;
        w.max(spacing)
    };
    let offset = pump_offset_ticks(pump_pct, spacing);
    let min_tick = align_up(MIN_TICK, spacing);
    let max_tick = align_down(MAX_TICK, spacing);

    let (lower, upper) = if token_is_coin_a {
        // Only A when current < lower. Keep range far above listing by anchoring to legacy lower tick.
        let mut lower = align_up(LEGACY_A_LOWER_ANCHOR, spacing) + offset;
        let mut upper = lower + width;
        if upper > max_tick {
            upper = max_tick;
            lower = (upper - width).max(align_up(LEGACY_A_LOWER_ANCHOR, spacing));
        }
        ensure!(
            lower < upper && current < lower,
            "invalid token-A-only ticks: current={current} lower={lower} upper={upper} spacing={spacing} offset={offset}"
        );
        (lower, upper)
    } else {
        // Only B when current >= upper.
        let near_upper = align_down(current, spacing) - offset;
        let mut upper = near_upper;
        let mut lower = upper - width;
        if lower < min_tick {
            lower = min_tick;
            upper = near_upper.min(lower + width);
        }
        ensure!(
            lower < upper && current >= upper,
            "invalid token-B-only ticks: current={current} lower={lower} upper={upper} spacing={spacing} offset={offset}"
        );
        (lower, upper)
    };

    ensure!(
        lower % spacing == 0 && upper % spacing == 0,
        "ticks not aligned to spacing={spacing}"
    );
    ensure!(
        lower >= MIN_TICK && upper <= MAX_TICK,
        "ticks out of bounds lower={lower} upper={upper}"
    );

    Ok((i32_as_u32(lower), i32_as_u32(upper)))
}

/// Raw LP target for `human` whole tokens given on-chain decimals.
pub fn lp_target_raw(decimals: u8, human: u64) -> Result<u64> {
    ensure!(decimals <= 18, "decimals too large: {decimals}");
    let scale = 10u128.pow(u32::from(decimals));
    let raw = u128::from(human).saturating_mul(scale);
    u64::try_from(raw).map_err(|_| anyhow::anyhow!("LP target overflows u64"))
}

/// Cap LP amount to wallet balance (never requests more than available).
pub fn lp_amount_from_balance(available: u128, target: u64) -> Result<u64> {
    if available == 0 {
        bail!("no token balance for LP");
    }
    let available_u64 =
        u64::try_from(available.min(u128::from(u64::MAX))).unwrap_or(u64::MAX);
    let amount = available_u64.min(target);
    ensure!(amount > 0, "LP amount is zero");
    Ok(amount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_offset_zero_by_default() {
        assert_eq!(pump_offset_ticks(0.0, 200), 0);
        assert_eq!(pump_offset_ticks(-1.0, 200), 0);
    }

    #[test]
    fn suipump_like_ticks_a_side_offset_zero() {
        // A-side uses legacy high anchor (spacing-aligned), not spot-adjacent placement.
        let (lo, hi) = token_only_tick_range(-35782, 200, true, 0.0).unwrap();
        let lower = u32_as_i32(lo);
        let upper = u32_as_i32(hi);
        assert_eq!(lower, 37_800);
        assert_eq!(upper, 69_200);
        assert!(-35782 < lower);
        assert_eq!(lower % 200, 0);
        assert_eq!(upper % 200, 0);
    }

    #[test]
    fn token_b_side_below_spot() {
        let (lo, hi) = token_only_tick_range(-35782, 200, false, 0.0).unwrap();
        let lower = u32_as_i32(lo);
        let upper = u32_as_i32(hi);
        assert_eq!(upper, -35800);
        assert_eq!(lower, -67200);
        assert!(-35782 >= upper);
        assert_eq!(lower % 200, 0);
        assert_eq!(upper % 200, 0);
    }

    #[test]
    fn lp_target_uses_decimals() {
        assert_eq!(lp_target_raw(9, 1).unwrap(), 1_000_000_000);
        assert_eq!(lp_target_raw(6, 1).unwrap(), 1_000_000);
    }

    #[test]
    fn lp_amount_does_not_drain_when_target_small() {
        assert_eq!(
            lp_amount_from_balance(306_251_419, 1_000_000).unwrap(),
            1_000_000
        );
    }
}
