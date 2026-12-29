use radius_repo_types::bump;
use soroban_sdk::{contracttype, Address, Env, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedAdapterConfig {
    pub factory: Address,
    pub assets: Vec<Address>,
}

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Config,
}

pub(crate) fn config(e: &Env) -> FixedAdapterConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
