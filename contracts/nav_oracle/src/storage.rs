use radius_repo_types::{bump, TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Owner,
    PendingOwner,
    Collateral,
    Delay,
    Active,
    Source(Address),
}
#[contracttype]
#[derive(Clone)]
pub(crate) enum SourceStatus {
    Proposed(u64),
    Approved,
}
pub(crate) fn source_status(e: &Env, source: &Address) -> Option<SourceStatus> {
    bump(e);
    let key = Key::Source(source.clone());
    let value = e.storage().persistent().get(&key);
    if value.is_some() {
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
    }
    value
}
pub(crate) fn store_source(e: &Env, source: &Address, status: SourceStatus) {
    let key = Key::Source(source.clone());
    e.storage().persistent().set(&key, &status);
    e.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
}
