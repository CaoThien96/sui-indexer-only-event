//! Cetus CLMM tick helpers for token-only LP (coin A only when `current < tick_lower`).

use anyhow::{bail, ensure, Result};
use serde_json::Value;

const MIN_TICK: i32 = -443_636;
const MAX_TICK: i32 = 443_636;
/// Historical hardcoded band width (69120 - 37680), rounded down per spacing.
const DEFAULT_WIDTH: i32 = 31_440;

/// Default human-sized LP size (1 whole token). Raw = `10^decimals`.
pub const LP_HUMAN_TOKENS: u64 = 1;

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

pub fn align_down(tick: i32, spacing: i32) -> i32 {
    floor_div(tick, spacing) * spacing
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

/// Build a tick range entirely above `current` so LP needs only coin A (token).
/// Returns Cetus `u32` tick encodings (two's-complement bits for negative ticks).
pub fn token_only_tick_range(current: i32, spacing: u32) -> Result<(u32, u32)> {
    ensure!(spacing > 0, "tick_spacing must be > 0");
    let spacing = i32::try_from(spacing).map_err(|_| anyhow::anyhow!("tick_spacing too large"))?;

    let width = {
        let w = (DEFAULT_WIDTH / spacing) * spacing;
        w.max(spacing)
    };

    // First aligned tick strictly above current → `current < lower`.
    let mut lower = align_down(current, spacing) + spacing;
    let mut upper = lower + width;

    let max_aligned = align_down(MAX_TICK, spacing);
    if upper > max_aligned {
        upper = max_aligned;
        lower = upper - width;
    }

    if current >= lower {
        lower = align_down(current, spacing) + spacing;
        upper = (lower + width).min(max_aligned);
    }

    ensure!(lower < upper, "invalid tick range lower={lower} upper={upper}");
    ensure!(
        current < lower,
        "token-only LP requires current ({current}) < lower ({lower})"
    );
    ensure!(
        lower >= MIN_TICK && upper <= MAX_TICK,
        "ticks out of bounds lower={lower} upper={upper}"
    );
    ensure!(
        lower % spacing == 0 && upper % spacing == 0,
        "ticks not aligned to spacing={spacing}"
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
    fn suipump_like_ticks() {
        let (lo, hi) = token_only_tick_range(-35782, 200).unwrap();
        let lower = u32_as_i32(lo);
        let upper = u32_as_i32(hi);
        assert_eq!(lower, -35600);
        assert_eq!(upper, -4200);
        assert!(-35782 < lower);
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
