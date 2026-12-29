use soroban_sdk::contractevent;

#[contractevent]
pub struct ConfigChanged {
    pub revision: u64,
}
