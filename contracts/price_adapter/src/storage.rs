use crate::dependencies::OracleAsset;
use crate::providers::OracleBackend;
use radius_repo_types::bump;
use soroban_sdk::{contracttype, Address, BytesN, Env, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedPrice {
    pub asset: Address,
    pub price: i128,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedBinding {
    pub asset: Address,
    pub feed_asset: OracleAsset,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PriceMode {
    /// All prices use the same quote currency and precision. Ratios cancel precision.
    Fixed(Vec<FixedPrice>),
    Oracle(OracleConfig),
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleConfig {
    pub backend: OracleBackend,
    pub network_id: BytesN<32>,
    pub feed: Address,
    pub base: OracleAsset,
    pub decimals: u32,
    pub max_age: u64,
    pub bindings: Vec<FeedBinding>,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterConfig {
    pub factory: Address,
    pub mode: PriceMode,
}

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Config,
    PythPrice(u32),
    PythTime(u32),
}
// 배포 시 고정한 설정을 조회한다.
pub(crate) fn config(e: &Env) -> AdapterConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
