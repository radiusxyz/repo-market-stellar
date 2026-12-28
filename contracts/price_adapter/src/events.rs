use soroban_sdk::contractevent;

#[contractevent]
pub struct PriceUpdated {
    pub feed_id: u32,
    pub price: i128,
    pub timestamp: u64,
}
