//! Static event bindings generated via `move_contract!` at compile time.
//!
//! Requires network on first `cargo build` (GraphQL package fetch).
//! Patched move-binding: `../vendor/move-binding` (updated GraphQL URL).
//!
//! Event coverage follows **mainnet on-chain package** layouts (via GraphQL), aligned with
//! `docs/contracts/cetus-contracts-main/`, `docs/contracts/turbos-sui-move-interface-main/`,
//! and `docs/contracts/bluefin-spot-contract-interface-main/` where the deployed package
//! matches the local interface.

mod parsed_json;

use move_binding_derive::move_contract;

// Sui framework — register type paths for cross-package references (no codegen).
move_contract! {
    alias = "sui",
    package = "0x2",
    network = "mainnet",
    register_only = true
}

// Cetus CLMM dependency: integer types used by pool events (I32 tick fields, etc.)
move_contract! {
    alias = "integer_mate",
    package = "0xdfaadf86be9af246900d1e3f3b996cf549e7948e662a9977bdd7646d8fa3a778",
    network = "mainnet",
    emit_mode = "module_structs",
    modules = "i32,i64,i128,full_math_u128,full_math_u64,math_u128,math_u256,math_u64"
}

// Cetus CLMM — package 0x1eab…
move_contract! {
    alias = "pkg_1eab",
    package = "0x1eabed72c53feb3805120a081dc15963c204dc8d091542592abaf7a35689b2fb",
    network = "mainnet",
    event_modules = "pool,partner,factory,rewarder,config",
    linkage = "0x2=sui,0xdfaadf86be9af246900d1e3f3b996cf549e7948e662a9977bdd7646d8fa3a778=integer_mate,0x714a63a0dba6da4f017b42d5d0fb78867f18bcde904868e51d951a5a6f5b7f57=integer_mate"
}

// Turbos CLMM — package 0x91bf… (i32 lives in the same package)
move_contract! {
    alias = "pkg_91bf",
    package = "0x91bfbc386a41afcfd9b2533058d7e915a1d3829089cc268ff4333d54d6339ca1",
    network = "mainnet",
    event_modules = "pool,position_manager,pool_factory,position_nft",
    support_modules = "i32,i64,i128,full_math_u128,full_math_u64,math_u128,math_u64,math_u256,math_sqrt_price,math_tick,math_liquidity,math_bit,math_swap",
    linkage = "0x2=sui"
}

// Bluefin Spot — package 0x3492… (events + pool; I32/I128 via integer_mate).
// Use modules + module_structs: Bluefin event names mostly do not end in `Event`,
// so event_modules (EmitMode::EventStructs) would only emit *Event suffixes.
// `pool::SwapResult` is emitted on-chain (copy+drop) in addition to `events::*`.
move_contract! {
    alias = "pkg_3492",
    package = "0x3492c874c1e3b3e2984e8c41b589e642d4d0a5d6459e5a9cfc2d52fd7c89c267",
    network = "mainnet",
    modules = "events,pool",
    emit_mode = "module_structs",
    linkage = "0x2=sui,0xdfaadf86be9af246900d1e3f3b996cf549e7948e662a9977bdd7646d8fa3a778=integer_mate,0x714a63a0dba6da4f017b42d5d0fb78867f18bcde904868e51d951a5a6f5b7f57=integer_mate"
}

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Cetus `config::SetPackageVersion` is emitted on-chain but does not end in `Event`,
/// so `EmitMode::EventStructs` (via `event_modules`) never codegen's it. Hand-decode instead.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CetusSetPackageVersion {
    #[serde(serialize_with = "parsed_json::serialize_num")]
    new_version: u64,
    #[serde(serialize_with = "parsed_json::serialize_num")]
    old_version: u64,
}

const CETUS_PKG: &str =
    "0x1eabed72c53feb3805120a081dc15963c204dc8d091542592abaf7a35689b2fb";
const TURBOS_PKG: &str =
    "0x91bfbc386a41afcfd9b2533058d7e915a1d3829089cc268ff4333d54d6339ca1";
const BLUEFIN_PKG: &str =
    "0x3492c874c1e3b3e2984e8c41b589e642d4d0a5d6459e5a9cfc2d52fd7c89c267";

macro_rules! decode_arm {
    ($bcs:expr, $ty:ty) => {{
        let decoded: $ty = bcs::from_bytes($bcs)?;
        Ok(parsed_json::normalize(serde_json::to_value(decoded)?))
    }};
}

macro_rules! decode_if_type {
    ($event_type:expr, $bcs:expr, $canonical:expr, $ty:ty) => {
        if $event_type.eq_ignore_ascii_case($canonical) {
            return decode_arm!($bcs, $ty);
        }
    };
}

/// Register decode arms for `alias::module::Event` using a mainnet package address literal.
macro_rules! decode_pkg_events {
    ($event_type:expr, $bcs:expr, $alias:ident, $package:literal, {
        $($module:ident :: $event:ident),* $(,)?
    }) => {
        $(
            decode_if_type!(
                $event_type,
                $bcs,
                concat!($package, "::", stringify!($module), "::", stringify!($event)),
                $alias::$module::$event
            );
        )+
    };
}

/// Decode event BCS bytes into JSON matching fullnode `parsedJson` shape.
pub fn decode_parsed_json(event_type: &str, bcs: &[u8]) -> Result<Value> {
    // Hand-bound: name does not end in `Event`, so move_contract EventStructs omits it.
    if event_type.eq_ignore_ascii_case(concat!(
        "0x1eabed72c53feb3805120a081dc15963c204dc8d091542592abaf7a35689b2fb",
        "::config::SetPackageVersion"
    )) {
        return decode_arm!(bcs, CetusSetPackageVersion);
    }

    // Cetus upgrade package 0xdb5c… emits LiquidityV2 events (same BCS layout as 0x1eab types).
    decode_if_type!(
        event_type,
        bcs,
        "0xdb5cd62a06c79695bfc9982eb08534706d3752fe123b48e0144f480209b3117f::pool::AddLiquidityV2Event",
        pkg_1eab::pool::AddLiquidityV2Event
    );
    decode_if_type!(
        event_type,
        bcs,
        "0xdb5cd62a06c79695bfc9982eb08534706d3752fe123b48e0144f480209b3117f::pool::RemoveLiquidityV2Event",
        pkg_1eab::pool::RemoveLiquidityV2Event
    );

    decode_pkg_events!(event_type, bcs, pkg_1eab, "0x1eabed72c53feb3805120a081dc15963c204dc8d091542592abaf7a35689b2fb", {
        // config
        config::AddFeeTierEvent,
        config::AddRoleEvent,
        config::DeleteFeeTierEvent,
        config::InitConfigEvent,
        config::RemoveMemberEvent,
        config::RemoveRoleEvent,
        config::SetRolesEvent,
        config::UpdateFeeRateEvent,
        config::UpdateFeeTierEvent,
        // factory
        factory::CreatePoolEvent,
        factory::InitFactoryEvent,
        // partner
        partner::ClaimRefFeeEvent,
        partner::CreatePartnerEvent,
        partner::InitPartnerEvent,
        partner::ReceiveRefFeeEvent,
        partner::UpdateRefFeeRateEvent,
        partner::UpdateTimeRangeEvent,
        // pool
        pool::AddLiquidityEvent,
        pool::AddLiquidityV2Event,
        pool::AddRewarderEvent,
        pool::ClosePositionEvent,
        pool::CollectFeeEvent,
        pool::CollectProtocolFeeEvent,
        pool::CollectRewardEvent,
        pool::OpenPositionEvent,
        pool::RemoveLiquidityEvent,
        pool::RemoveLiquidityV2Event,
        pool::SwapEvent,
        pool::UpdateEmissionEvent,
        pool::UpdateFeeRateEvent,
        // rewarder
        rewarder::DepositEvent,
        rewarder::EmergentWithdrawEvent,
        rewarder::RewarderInitEvent,
    });

    decode_pkg_events!(event_type, bcs, pkg_91bf, "0x91bfbc386a41afcfd9b2533058d7e915a1d3829089cc268ff4333d54d6339ca1", {
        // pool
        pool::AddRewardEvent,
        pool::BurnEvent,
        pool::CollectEvent,
        pool::CollectProtocolFeeEvent,
        pool::CollectRewardEvent,
        pool::InitRewardEvent,
        pool::MintEvent,
        pool::RemoveRewardEvent,
        pool::SwapEvent,
        pool::TogglePoolStatusEvent,
        pool::UpdatePoolFeeProtocolEvent,
        pool::UpdateRewardEmissionsEvent,
        pool::UpdateRewardManagerEvent,
        pool::UpgradeEvent,
        // pool_factory
        pool_factory::FeeAmountEnabledEvent,
        pool_factory::PoolCreatedEvent,
        pool_factory::SetFeeProtocolEvent,
        // position_manager
        position_manager::CollectEvent,
        position_manager::CollectRewardEvent,
        position_manager::DecreaseLiquidityEvent,
        position_manager::IncreaseLiquidityEvent,
        // position_nft
        position_nft::MintNFTEvent,
    });

    decode_pkg_events!(event_type, bcs, pkg_3492, "0x3492c874c1e3b3e2984e8c41b589e642d4d0a5d6459e5a9cfc2d52fd7c89c267", {
        // events — structs present on origin package 0x3492 (mainnet)
        events::AdminCapTransferred,
        events::ProtocolFeeCapTransferred,
        events::PoolCreated,
        events::PositionOpened,
        events::PositionClosed,
        events::AssetSwap,
        events::FlashSwap,
        events::ProtocolFeeCollected,
        events::UserFeeCollected,
        events::UserRewardCollected,
        events::LiquidityProvided,
        events::LiquidityRemoved,
        events::UpdatePoolRewardEmissionEvent,
        // pool — SwapResult is emitted as an event (hot path)
        pool::SwapResult,
    });

    bail!("no static binding for event type: {event_type}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CETUS_SWAP_BCS: &str = "00440e5e3b13b8220c5c338bb5a4291cab5c58064eaf3654c77f3e9aed5147689c000000000000000000000000000000000000000000000000000000000000000000f9cc2f3c0000006d76b10a00000000000000000000000040cbd01e000000003177cdee010000009ffe799f2475000097577ecc93beb5ea2500000000000000962cd524d50bebec25000000000000000100000000000000";

    const TURBOS_SWAP_BCS: &str = "5eb2dfcdd1b15d2021328258f6d5ec081e9a0cdcfa9e13a0eaeb9b5f7505ca78788a9ada3f7ee01cb93352878d84e68dce92a3ebcdd418f7dde34ccba262db6bf3ab2d9309000000aa4eb301000000008ae2192ed90400000000000000000000f9e3fefffde3feff9fb818799e89c006000000000000000062c034020000000049815a07000000000101";

    // Base64 from suix_queryEvents MoveEventType AssetSwap (mainnet), converted to hex.
    const BLUEFIN_ASSET_SWAP_BCS: &str = "11dbeb991fea4b2c7efcba4b6b21cbecd3f94be99ec8c9205839eaf03356d35800354f1800000000005e8f96760000000047021b8b77140000a04319be00000000a000000000000000d2f4140c910100000000000000000000d2f4140c9101000000000000000000009a1fea1a05603e0700000000000000003969aa28896f3e07000000000000000078e9feff0004b69a00000000000000000000000000";

    // From suix_queryEvents MoveEventType pool::SwapResult (mainnet).
    const BLUEFIN_SWAP_RESULT_BCS: &str = "00014c1f8b0c0000000010650e0400000000c38080af2b000000583fe7b50700e9000000000000000000b4c1020000000000ae0b010000000000e8a912aa48cc0b070000000000000000e52185e3d3d70b0700000000000000004ee7feff016a8215c7e2bb000000000000000000006a8215c7e2bb000000000000000000000100000000000000014fe7feff01e8a912aa48cc0b0700000000000000003a1743765bdc0b070000000000000000daec780800000000c38080af2b000000b4c102000000000010650e0400000000";

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn decode_cetus_set_package_version() {
        // BCS: two u64 LE fields (new_version=2, old_version=1) — matches live bcs_len=16
        let bcs = hex_to_bytes("02000000000000000100000000000000");
        let event_type = format!("{CETUS_PKG}::config::SetPackageVersion");
        let parsed = decode_parsed_json(&event_type, &bcs).unwrap();
        assert_eq!(parsed["new_version"], "2");
        assert_eq!(parsed["old_version"], "1");
    }

    #[test]
    fn decode_cetus_swap_event_from_db_bcs() {
        let event_type = format!("{CETUS_PKG}::pool::SwapEvent");
        let parsed = decode_parsed_json(&event_type, &hex_to_bytes(CETUS_SWAP_BCS)).unwrap();
        assert_eq!(parsed["atob"], false);
        assert_eq!(parsed["amount_in"], "258500000000");
        assert_eq!(parsed["steps"], "1");
    }

    #[test]
    fn decode_accepts_legacy_lowercase_event_type() {
        let event_type = format!("{CETUS_PKG}::pool::swapevent");
        let parsed = decode_parsed_json(&event_type, &hex_to_bytes(CETUS_SWAP_BCS)).unwrap();
        assert_eq!(parsed["amount_in"], "258500000000");
    }

    #[test]
    fn decode_turbos_swap_event_from_db_bcs() {
        let event_type = format!("{TURBOS_PKG}::pool::SwapEvent");
        let parsed = decode_parsed_json(&event_type, &hex_to_bytes(TURBOS_SWAP_BCS)).unwrap();
        assert_eq!(parsed["a_to_b"], true);
        assert_eq!(parsed["amount_a"], "41123949555");
        assert_eq!(parsed["fee_amount"], "123371849");
    }

    #[test]
    fn decode_bluefin_asset_swap_event_from_rpc_bcs() {
        let event_type = format!("{BLUEFIN_PKG}::events::AssetSwap");
        let parsed = decode_parsed_json(&event_type, &hex_to_bytes(BLUEFIN_ASSET_SWAP_BCS)).unwrap();
        assert_eq!(parsed["a2b"], false);
        assert_eq!(parsed["amount_in"], "1593141");
        assert_eq!(
            parsed["pool_id"],
            "0x11dbeb991fea4b2c7efcba4b6b21cbecd3f94be99ec8c9205839eaf03356d358"
        );
        assert_eq!(parsed["fee"], "160");
    }

    #[test]
    fn decode_bluefin_pool_swap_result_from_rpc_bcs() {
        let event_type = format!("{BLUEFIN_PKG}::pool::SwapResult");
        let parsed =
            decode_parsed_json(&event_type, &hex_to_bytes(BLUEFIN_SWAP_RESULT_BCS)).unwrap();
        assert_eq!(parsed["a2b"], false);
        assert_eq!(parsed["by_amount_in"], true);
        assert_eq!(parsed["amount_specified"], "210444108");
        assert_eq!(parsed["amount_calculated"], "187628028099");
        assert_eq!(parsed["fee_amount"], "180660");
        assert_eq!(parsed["steps"], "1");
    }
}
