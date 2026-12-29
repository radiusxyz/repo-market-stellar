use soroban_sdk::{contractclient, contracttype, Address, Env};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AssetKind {
    BaseSac,
    LendingShare,
}

/// Immutable provenance supplied by the trusted market factory, not by a holder.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetConfig {
    pub kind: AssetKind,
    pub base_asset: Address,
    pub depth: u32,
}

#[contractclient(name = "MarketRegistryClient")]
pub trait MarketRegistry {
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    fn asset_config(env: Env, asset: Address) -> Option<AssetConfig>;
    // 등록된 시장이 받는 담보 자산 주소를 조회한다.
    fn market_engine(env: Env, market: Address) -> Address;
    fn market_asset(env: Env, market: Address) -> Option<Address>;
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    fn can_receive(env: Env, asset: Address, recipient: Address) -> bool;
}

#[contractclient(name = "LowerVaultClient")]
pub trait LowerVault {
    fn withdraw(e: Env, amount: i128, receiver: Address, owner: Address, operator: Address)
        -> i128;
}
