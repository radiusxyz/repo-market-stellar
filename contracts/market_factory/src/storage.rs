use radius_repo_types::*;
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Router,
    Registry,
    VaultFactory,
    ProtocolConfig,
    MarketRegistry,
    CodeAdmin,
    ActiveCode,
    PendingCode,
    DeployedCode(Address),
    Asset(Address),
    ShareLender(Address),
}
// 저장 키에 대응하는 고정 컨트랙트 주소를 읽는다.
pub(crate) fn addr(e: &Env, k: Key) -> Address {
    bump(e);
    e.storage().instance().get(&k).unwrap()
}
