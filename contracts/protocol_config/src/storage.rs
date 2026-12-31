use radius_repo_types::{bump, TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
// ProtocolConfig 저장소에서 어떤 데이터를 저장하고 찾을지 구분하는 이름.
pub(crate) enum Key {
    Admin,
    Policy,
    LendingAssets,
    Lending(Address),
    Collateral(Address),
    Ltv(Address, u32),
    LltvCap(Address),
    Nav(Address),
}
pub(crate) fn read<T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
    e: &Env,
    k: &Key,
) -> Option<T> {
    bump(e);
    if e.storage().persistent().has(k) {
        e.storage()
            .persistent()
            .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
    }
    e.storage().persistent().get(k)
}
