use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct FactoryStatus {
    pub factory: Address,
    pub approved: bool,
}
#[contractevent]
pub struct FactoryProposal {
    pub factory: Address,
    pub ready_at: u64,
}
#[contractevent]
pub struct MarketRegistered {
    pub engine: Address,
    pub market: Address,
    pub factory: Address,
    pub lending_vault: Address,
    pub depth: u32,
}
