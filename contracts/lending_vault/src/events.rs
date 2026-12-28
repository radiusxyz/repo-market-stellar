use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct DebtChanged {
    pub holder: Address,
    pub previous: i128,
    pub current: i128,
    pub cash: i128,
}
