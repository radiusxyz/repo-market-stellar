use radius_repo_types::{bump, TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Admin,
    Delay,
    Bootstrapped,
    Factory(Address),
    Proposal(Address),
    Market(Address),
    Share(Address),
    Count,
    Index(u32),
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
pub(crate) fn write<T: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, k: &Key, value: &T) {
    e.storage().persistent().set(k, value);
    e.storage()
        .persistent()
        .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
}
