use soroban_sdk::{contracttype, Address};

// 컨트랙트 WASM에 다른 컨트랙트 크레이트를 링크하지 않으려고 CollateralVault와 같은 값을 따로 둔다.
pub(crate) const TTL_THRESHOLD: u32 = 100_000;
pub(crate) const TTL_EXTEND: u32 = 500_000;
#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Wasm,
    Identity(Address),
    Router,
    MarketFactory,
    Vault(Address, Address),
}
