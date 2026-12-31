use soroban_sdk::contracttype;

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Admin,
    Factory,
    PermissionAdapter,
    Paused,
}
