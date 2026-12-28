use soroban_sdk::{contractclient, contracttype, Address, BytesN, Env, String, Symbol};

/// SEP-40 wire representation. Provider identifiers must be explicitly mapped.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OracleAsset {
    Stellar(Address),
    Other(Symbol),
    Band(Symbol),
    Dia(String),
    Chainlink(BytesN<32>),
    RedStone(String),
    Pyth(u32),
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}
#[contractclient(name = "OracleClient")]
pub trait Oracle {
    fn base(e: Env) -> OracleAsset;
    fn decimals(e: Env) -> u32;
    fn lastprice(e: Env, asset: OracleAsset) -> Option<PriceData>;
}
