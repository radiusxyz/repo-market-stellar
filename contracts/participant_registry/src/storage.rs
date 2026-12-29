use soroban_sdk::{contracttype, Address};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Admin,
    Factory,
    PermissionAdapter,
    Paused,
    Delegate(Address, Address),
}
