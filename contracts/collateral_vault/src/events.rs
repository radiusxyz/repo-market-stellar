use soroban_sdk::{contractevent, Address, Env, Symbol};

#[contractevent]
pub struct Movement {
    pub kind: Symbol,
    pub market: Option<Address>,
    pub recipient: Option<Address>,
    pub amount: i128,
}

#[contractevent]
pub struct Synced {
    pub surplus: i128,
    pub shortfall: i128,
}
pub(crate) fn movement(
    env: &Env,
    kind: &str,
    market: Option<Address>,
    recipient: Option<Address>,
    amount: i128,
) {
    Movement {
        kind: Symbol::new(env, kind),
        market,
        recipient,
        amount,
    }
    .publish(env);
}
#[contractevent]
pub struct ShareMinted {
    pub owner: Address,
    pub assets: i128,
    pub shares: i128,
}
#[contractevent]
pub struct ShareBurned {
    pub owner: Address,
    pub assets: i128,
    pub shares: i128,
}
