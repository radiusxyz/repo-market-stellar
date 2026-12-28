use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct ApprovalUpdated {
    pub participant: Address,
    pub asset: Address,
    pub valid_until: u64,
}
