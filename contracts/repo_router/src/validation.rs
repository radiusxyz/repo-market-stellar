use crate::errors::Error;
use crate::storage::{addr, Key};
use radius_repo_types::*;
use soroban_sdk::{Address, Env, Map};

// 등록 시장의 출처와 담보, 신규 개시 중지 상태, 보유자 자격을 검사한다.
// 보유자에게 이 담보의 볼트가 없으면 같은 거래 안에서 만든다. 자격 검사 뒤에만 만든다.
pub(crate) fn config(e: &Env, market: &Address, holder: &Address) -> (MarketConfig, Address) {
    let f = addr(e, Key::Factory);
    let record = FactoryClient::new(e, &f)
        .market_info(market)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    let c = MarketClient::new(e, market).config();
    require(
        e,
        c.market_factory == f && c.params.collateral == record.collateral,
        Error::UnknownMarket,
    );
    can_borrow(e, holder, &record.collateral);
    let vf = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory));
    let v = vf
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| vf.deploy_from_router(holder, &record.collateral, &links(e)));
    (c, v)
}
// Router에 고정된 연결 주소. router_links 조회와 볼트 생성 요청이 같은 값을 쓴다.
pub(crate) fn links(e: &Env) -> RouterLinks {
    RouterLinks {
        market_factory: addr(e, Key::Factory),
        participants: addr(e, Key::Registry),
        vault_factory: addr(e, Key::VaultFactory),
    }
}
// 신규 진입 중지와 보유자 자격을 Registry에서 검사한다. 실패하면 Registry 오류로 중단한다.
pub(crate) fn can_borrow(e: &Env, holder: &Address, collateral: &Address) {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_borrow(holder, collateral);
}
// 최종 검사에서 이번 거래로 현금을 받은 기초 담보 볼트와 차입자의 자격만 다시 확인함
pub(crate) fn check_draw(e: &Env, holder: &Address, vault: &Address, collateral: &Address) {
    let registry = addr(e, Key::Registry);
    RegistryClient::new(e, &registry).can_borrow(holder, collateral);
    require_vault_authorized(e, &registry, vault, collateral);
}

// Exit and cure operations must remain usable while openings are paused.
pub(crate) fn batch_config(e: &Env, market: &Address, holder: &Address) -> (MarketConfig, Address) {
    let factory = addr(e, Key::Factory);
    let record = FactoryClient::new(e, &factory)
        .market_info(market)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    let c = MarketClient::new(e, market).config();
    require(
        e,
        c.market_factory == factory
            && c.params.collateral == record.collateral
            && c.router == e.current_contract_address()
            && c.registry == addr(e, Key::Registry)
            && c.vault_factory == addr(e, Key::VaultFactory)
            && c.lending_vault == record.lending_vault
            && c.params.asset == record.cash
            && c.depth == record.depth
            && c.params.maturity == record.maturity,
        Error::UnknownMarket,
    );
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    let vc = CollateralClient::new(e, &v);
    require(
        e,
        vc.owner() == *holder && vc.asset() == record.collateral,
        Error::InvalidConfig,
    );
    (c, v)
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
            MarketClient::new(e, &market).check_account_status(holder),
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
    for a in CollateralClient::new(e, vault).allocations().iter() {
        let status = match MarketClient::new(e, &a.market).try_liquidation_status(holder) {
            Ok(Ok(status)) => Some(status),
            _ => None,
        };
        results.set(a.market, status);
    }
    results
}
