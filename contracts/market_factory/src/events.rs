use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct MarketCreated {
    pub market: Address,
    pub lender: Address,
    pub collateral: Address,
    pub depth: u32,
    pub maturity: u64,
    pub lending_vault: Address,
}
