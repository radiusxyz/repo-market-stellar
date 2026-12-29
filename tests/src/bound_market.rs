// 테스트에서 같은 마켓을 여러 번 호출할 때 엔진과 서명할 ID를 한 쌍으로 유지함
use radius_repo_types::{
    LiquidationQuote, LiquidationRequest, LiquidationStatus, MarketConfig, Position, PositionHealth,
};
use soroban_sdk::{Address, Env, Error, InvokeError, TryFromVal, Val};

pub(super) struct BoundMarket<'a> {
    client: radius_repo_market::RepoMarketClient<'a>,
    id: Address,
}

type Attempt<T> = Result<Result<T, <T as TryFromVal<Env, Val>>::Error>, Result<Error, InvokeError>>;

macro_rules! calls {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {$(
        pub fn $name(&self, $($arg: &$ty),*) -> $ret {
            self.client.$name(&self.id, $($arg),*)
        }
    )*};
}

#[allow(non_snake_case)]
impl<'a> BoundMarket<'a> {
    pub fn new(e: &Env, engine: &Address, id: &Address) -> Self {
        Self {
            client: radius_repo_market::RepoMarketClient::new(e, engine),
            id: id.clone(),
        }
    }

    calls! {
        config() -> MarketConfig;
        borrower() -> Option<Address>;
        position(holder: Address) -> Option<Position>;
        debtOf(holder: Address) -> i128;
        isMatured() -> bool;
        navAboveFloor() -> bool;
        check_position(holder: Address) -> bool;
        check_account_status(holder: Address) -> bool;
        check_margin(holder: Address) -> ();
        position_health(holder: Address) -> PositionHealth;
        try_position_health(holder: Address) -> Attempt<PositionHealth>;
        try_open_position(holder: Address, collateral:i128, principal:i128) -> Attempt<()>;
        repay(account: Address, payer: Address) -> i128;
        try_repay(account: Address, payer: Address) -> Attempt<i128>;
        collect_fees() -> i128;
        try_collect_fees() -> Attempt<i128>;
        liquidation_status(holder: Address) -> LiquidationStatus;
        liquidation_threshold(holder: Address) -> u32;
        liquidation_opens_at() -> u64;
        public_liquidation_opens_at() -> u64;
        try_settle_direct(request: LiquidationRequest) -> Attempt<LiquidationQuote>;
        try_liquidate(holder: Address, liquidator: Address, recipient: Address, amount:i128, claimant: Address) -> Attempt<()>;
        try_settle_exhausted(holder: Address) -> Attempt<()>;
        keep_alive(holder: Address) -> ();
    }
}
