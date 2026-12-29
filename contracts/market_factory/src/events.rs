use crate::code::{MarketCode, MarketCodeProposal};
use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct MarketCreated {
    pub engine: Address,
    pub market: Address,
    pub lender: Address,
    pub collateral: Address,
    pub depth: u32,
    pub maturity: u64,
    pub lending_vault: Address,
}

#[contractevent]
pub struct MarketCodeProposed {
    pub proposal: MarketCodeProposal,
}

#[contractevent]
pub struct MarketCodeCancelled {
    pub code: MarketCode,
}

#[contractevent]
pub struct MarketCodeActivated {
    pub code: MarketCode,
}
