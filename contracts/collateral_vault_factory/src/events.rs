use soroban_sdk::{contractevent, Address, BytesN};

#[contractevent]
pub struct VaultDeployed {
    #[topic]
    pub owner: Address,
    #[topic]
    pub asset: Address,
    pub vault: Address,
    pub salt: BytesN<32>,
}
