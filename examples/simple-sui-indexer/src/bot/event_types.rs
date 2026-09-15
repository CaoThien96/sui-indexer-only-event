pub const CETUS_PKG: &str =
    "0x1eabed72c53feb3805120a081dc15963c204dc8d091542592abaf7a35689b2fb";
/// Cetus CLMM upgrade package that emits Add/RemoveLiquidityV2Event on mainnet.
pub const CETUS_PKG_V2: &str =
    "0xdb5cd62a06c79695bfc9982eb08534706d3752fe123b48e0144f480209b3117f";
pub const TURBOS_PKG: &str =
    "0x91bfbc386a41afcfd9b2533058d7e915a1d3829089cc268ff4333d54d6339ca1";
pub const BLUEFIN_PKG: &str =
    "0x3492c874c1e3b3e2984e8c41b589e642d4d0a5d6459e5a9cfc2d52fd7c89c267";
pub const SUI_TYPE: &str = "0x2::sui::SUI";

pub fn cetus_swap() -> String {
    format!("{CETUS_PKG}::pool::SwapEvent")
}

pub fn turbos_swap() -> String {
    format!("{TURBOS_PKG}::pool::SwapEvent")
}

pub fn bluefin_swap() -> String {
    format!("{BLUEFIN_PKG}::events::AssetSwap")
}

pub fn cetus_create_pool() -> String {
    format!("{CETUS_PKG}::factory::CreatePoolEvent")
}

pub fn turbos_create_pool() -> String {
    format!("{TURBOS_PKG}::pool_factory::PoolCreatedEvent")
}

pub fn bluefin_create_pool() -> String {
    format!("{BLUEFIN_PKG}::events::PoolCreated")
}

pub fn cetus_add_liquidity() -> String {
    format!("{CETUS_PKG}::pool::AddLiquidityEvent")
}

pub fn cetus_add_liquidity_v2() -> String {
    format!("{CETUS_PKG_V2}::pool::AddLiquidityV2Event")
}

pub fn cetus_remove_liquidity() -> String {
    format!("{CETUS_PKG}::pool::RemoveLiquidityEvent")
}

pub fn cetus_remove_liquidity_v2() -> String {
    format!("{CETUS_PKG_V2}::pool::RemoveLiquidityV2Event")
}

pub fn is_cetus_add_liquidity(event_type: &str) -> bool {
    event_type == cetus_add_liquidity() || event_type == cetus_add_liquidity_v2()
}

pub fn is_cetus_remove_liquidity(event_type: &str) -> bool {
    event_type == cetus_remove_liquidity() || event_type == cetus_remove_liquidity_v2()
}

pub fn is_cetus_event_type(event_type: &str) -> bool {
    event_type.starts_with(CETUS_PKG) || event_type.starts_with(CETUS_PKG_V2)
}

pub fn turbos_mint_liquidity() -> String {
    format!("{TURBOS_PKG}::pool::MintEvent")
}

pub fn turbos_remove_liquidity() -> String {
    format!("{TURBOS_PKG}::pool::BurnEvent")
}

pub fn bluefin_add_liquidity() -> String {
    format!("{BLUEFIN_PKG}::events::LiquidityProvided")
}

pub fn bluefin_remove_liquidity() -> String {
    format!("{BLUEFIN_PKG}::events::LiquidityRemoved")
}
