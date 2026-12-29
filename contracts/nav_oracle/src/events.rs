use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct SourceProposed {
    #[topic]
    pub source: Address,
    pub ready_at: u64,
}
#[contractevent]
pub struct SourceApproved {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct SourceRemoved {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct ActiveSourceSet {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct OwnershipTransferStarted {
    pub owner: Address,
    pub pending_owner: Option<Address>,
}
#[contractevent]
pub struct OwnershipTransferred {
    pub previous_owner: Address,
    pub owner: Address,
}
