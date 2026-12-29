use soroban_sdk::{contracttype, Address};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Updater,
    UpgradeAdmin,
    Approval(Address, Address),
}
