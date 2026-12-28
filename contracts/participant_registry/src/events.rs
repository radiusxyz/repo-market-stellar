use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct OpeningsPaused {
    pub paused: bool,
}
#[contractevent]
pub struct DelegateSet {
    pub participant: Address,
    pub agent: Address,
    pub allowed: bool,
}
