use crate::errors::Error;
use crate::storage::{addr, Key};
use radius_repo_types::*;
use soroban_sdk::{Address, Env, Map};

// 신규 차입, 담보 보충, 상환·청산에서 동일한 ID, 엔진과 볼트 조합을 사용함
pub(crate) fn verified_market(e: &Env, market: &Address) -> (MarketConfig, MarketRecord) {
    checked_market(e, market).unwrap_or_else(|err| soroban_sdk::panic_with_error!(e, err))
}

// 호출 실패와 정상 응답의 미등록·불일치를 구분함
fn read<T, A, B>(value: Result<Result<T, A>, B>) -> Result<T, Error> {
    match value {
        Ok(Ok(data)) => Ok(data),
        _ => Err(Error::CheckFailed),
    }
}

fn checked_market(e: &Env, market: &Address) -> Result<(MarketConfig, MarketRecord), Error> {
    let f = addr(e, Key::Factory);
    let record =
        read(FactoryClient::new(e, &f).try_market_info(market))?.ok_or(Error::UnknownMarket)?;
    let c = read(MarketClient::new(e, &record.engine).try_config(market))?;
    if c.market_factory != f
        || c.params.collateral != record.collateral
        || c.lending_vault != record.lending_vault
        || c.router != e.current_contract_address()
        || c.registry != addr(e, Key::Registry)
        || c.vault_factory != addr(e, Key::VaultFactory)
        || c.params.asset != record.cash
        || c.params.maturity != record.maturity
        || c.depth != record.depth
    {
        return Err(Error::UnknownMarket);
    }
    Ok((c, record))
}

// 등록 시장의 출처와 담보, 신규 개시 중지 상태, 보유자 자격, 담보 볼트 존재 여부를 검사한다.
pub(crate) fn config(
    e: &Env,
    market: &Address,
    holder: &Address,
) -> (MarketConfig, Address, Address) {
    let (c, record) = verified_market(e, market);
    can_borrow(e, holder, &record.collateral);
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    (c, v, record.engine)
}
// 신규 진입 중지와 보유자 자격을 Registry에서 검사한다. 실패하면 Registry 오류로 중단한다.
pub(crate) fn can_borrow(e: &Env, holder: &Address, collateral: &Address) {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_borrow(holder, collateral);
}
// 신규·추가 차입만 검사함. 모든 볼트 호출이 돌아온 뒤 등록된 지분의 출처를 한 단계씩 조회함.
pub(crate) fn check_draw(
    e: &Env,
    holder: &Address,
    vault: &Address,
    collateral: &Address,
    lower: Option<Address>,
) {
    let registry = addr(e, Key::Registry);
    RegistryClient::new(e, &registry).can_borrow(holder, collateral);
    let Some(mut market) = lower else {
        return require_vault_authorized(e, &registry, vault, collateral);
    };
    let mut share = collateral.clone();
    // 전체 최대 3단계. 현재 마켓의 한도는 check_markets가 이미 확인함.
    for max_depth in [2, 1] {
        let (config, record) = verified_market(e, &market);
        let lv = LendingClient::new(e, &share);
        require(
            e,
            record.lending_vault == share
                && lv.market() == market
                && lv.engine() == record.engine
                && (1..=max_depth).contains(&record.depth)
                && config.params.collateral_market.is_some() == (record.depth > 1),
            Error::InvalidConfig,
        );
        let engine = MarketClient::new(e, &record.engine);
        let debt = lv.outstanding();
        let borrower = engine.borrower(&market);
        // 현금만 남은 지분은 더 내려가지 않음. 조회 실패나 장부 불일치는 무채무로 간주하지 않음.
        if debt == 0 {
            if let Some(who) = borrower {
                require(
                    e,
                    engine.position(&market, &who).is_none() && lv.position_due(&who) == 0,
                    Error::MissingState,
                );
            }
            return;
        }
        let who =
            borrower.unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::MissingState));
        let health = engine.position_health(&market, &who);
        require(
            e,
            debt > 0 && health.status.due == debt && lv.position_due(&who) == debt,
            Error::MissingState,
        );
        require(e, health.below_borrow_limit, Error::Undercollateralized);
        share = record.collateral;
        match config.params.collateral_market {
            Some(next) => market = next,
            None => {
                let base = holder_vault(e, &who, &share);
                return require_vault_authorized(e, &registry, &base, &share);
            }
        }
    }
    soroban_sdk::panic_with_error!(e, Error::Depth)
}

// Exit and cure operations must remain usable while openings are paused.
pub(crate) fn batch_config(
    e: &Env,
    market: &Address,
    holder: &Address,
) -> (MarketConfig, Address, Address) {
    checked_batch_config(e, market, holder)
        .unwrap_or_else(|err| soroban_sdk::panic_with_error!(e, err))
}

pub(crate) fn checked_batch_config(
    e: &Env,
    market: &Address,
    holder: &Address,
) -> Result<(MarketConfig, Address, Address), Error> {
    let (c, record) = checked_market(e, market)?;
    let v = checked_vault(e, holder, &record.collateral)?;
    Ok((c, v, record.engine))
}

// 보유자·담보 조합의 정식 볼트만 인정함
pub(crate) fn owned_vault(e: &Env, holder: &Address, collateral: &Address) -> Address {
    checked_vault(e, holder, collateral)
        .unwrap_or_else(|err| soroban_sdk::panic_with_error!(e, err))
}

fn checked_vault(e: &Env, holder: &Address, collateral: &Address) -> Result<Address, Error> {
    let v = read(
        VaultFactoryClient::new(e, &addr(e, Key::VaultFactory)).try_vault_of(holder, collateral),
    )?
    .ok_or(Error::NoCollateral)?;
    let vc = CollateralClient::new(e, &v);
    if read(vc.try_owner())? != *holder || read(vc.try_asset())? != *collateral {
        return Err(Error::InvalidConfig);
    }
    Ok(v)
}

// 볼트 호출이 모두 끝난 뒤 잔고를 동기화하고, 동기화 후 배정 마켓도 검사 대상에 더한다.
// 사용자가 지정하지 않은 마켓의 배정도 동기화의 영향을 받는다.
pub(crate) fn sync_markets(
    e: &Env,
    holder: &Address,
    vault: &Address,
    markets: &mut Map<Address, bool>,
) {
    let vc = CollateralClient::new(e, vault);
    vc.sync_balance();
    for allocation in vc.allocations().iter() {
        batch_config(e, &allocation.market, holder);
        if !markets.contains_key(allocation.market.clone()) {
            markets.set(allocation.market, false);
        }
    }
}
// 변경 전후 배정을 합쳐, 동기화로 배정이 사라진 마켓도 검사 대상에 남긴다.
pub(crate) fn collect_markets(e: &Env, vault: &Address, markets: &mut Map<Address, bool>) {
    for a in CollateralClient::new(e, vault).allocations().iter() {
        markets.set(a.market, true);
    }
}
// 모든 CV 호출이 끝난 뒤 실행하여 CV → Market → CV 재진입을 피한다.
pub(crate) fn check_markets(e: &Env, holder: &Address, markets: &Map<Address, bool>) {
    for (market, _) in markets.iter() {
        require(
            e,
            engine(e, &market).check_account_status(&market, holder),
            Error::Undercollateralized,
        );
    }
}

pub(crate) fn holder_vault(e: &Env, holder: &Address, collateral: &Address) -> Address {
    VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral))
}

pub(crate) fn assess(
    e: &Env,
    holder: &Address,
    vault: &Address,
) -> Map<Address, Option<LiquidationStatus>> {
    let mut results = Map::new(e);
    // 정식 볼트의 전체 할당 목록을 사용함. 전액 회수된 마켓도 검사 대상임
    let factory = FactoryClient::new(e, &addr(e, Key::Factory));
    for a in CollateralClient::new(e, vault).allocations().iter() {
        // 보고서에서는 엔진 조회 실패도 해당 마켓의 미확인 상태로 남김
        let status = match factory.try_market_info(&a.market) {
            Ok(Ok(Some(record))) => MarketClient::new(e, &record.engine)
                .try_liquidation_status(&a.market, holder)
                .ok()
                .and_then(Result::ok),
            _ => None,
        };
        results.set(a.market, status);
    }
    results
}

pub(crate) fn engine<'a>(e: &'a Env, id: &Address) -> MarketClient<'a> {
    let record = FactoryClient::new(e, &addr(e, Key::Factory))
        .market_info(id)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    MarketClient::new(e, &record.engine)
}
