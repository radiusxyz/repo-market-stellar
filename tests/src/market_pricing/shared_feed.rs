//! 기본 배포와 같은 모의 SEP-40 피드를 NAV와 청산 평가에 함께 사용함
use super::*;
use integration_price::IntegrationPriceClient;
use radius_lending_vault::LendingVaultClient;
use radius_price_adapter::{providers::OracleBackend, FeedBinding, OracleAsset, OracleConfig};
use radius_price_feed_adapter::{FeedAsset, FeedConfig};
use radius_repo_types::{LiquidationRequest, Trigger};

const MAX_AGE: u64 = 3 * DAY;

fn shared_market(f: &F) -> (Address, Address, Address, Address) {
    shared_market_for(f, "USDC")
}

// 테스트용 현금 SAC에 선택한 코드의 피드를 연결하고 두 번째 SAC에는 나머지 피드를 연결함
pub(super) fn shared_market_for(f: &F, code: &str) -> (Address, Address, Address, Address) {
    let result = funded_market(f, code, 100_000);
    let maturity = f.market_at(&result.0).config().params.maturity;
    RepoRouterClient::new(&f.e, &f.router)
        .open(&f.a, &result.0, &10_000, &10_000, &8_000, &maturity);
    result
}

fn funded_market(f: &F, code: &str, cash: i128) -> (Address, Address, Address, Address) {
    let e = &f.e;
    let old = LendingVaultClient::new(e, &f.lv).nav_policy();
    let feed = e.register(
        include_bytes!("../../../artifacts/integration_price.wasm").as_slice(),
        (f.admin.clone(), f.coll.clone()),
    );
    let other_cash = e
        .register_stellar_asset_contract_v2(f.admin.clone())
        .address();
    let usd = |code| OracleAsset::Other(soroban_sdk::Symbol::new(e, code));
    let pricing = AdapterConfig {
        factory: f.factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend: OracleBackend::Sep40,
            network_id: e.ledger().network_id(),
            feed: feed.clone(),
            base: usd("USD"),
            decimals: 7,
            max_age: MAX_AGE,
            bindings: soroban_sdk::vec![
                e,
                FeedBinding {
                    asset: f.coll.clone(),
                    feed_asset: OracleAsset::Stellar(f.coll.clone()),
                    min_price: 8_000_000,
                    max_price: 10_200_000,
                },
                FeedBinding {
                    asset: f.cash.clone(),
                    feed_asset: usd(code),
                    min_price: 9_800_000,
                    max_price: 10_200_000,
                },
                FeedBinding {
                    asset: other_cash.clone(),
                    feed_asset: usd(if code == "USDC" { "USDM1" } else { "USDC" }),
                    min_price: 9_800_000,
                    max_price: 10_200_000,
                }
            ],
        }),
    };
    let adapter = e.register(ADAPTER, (pricing,));
    let source = e.register(
        NAV_ADAPTER,
        (FeedConfig {
            collateral: f.coll.clone(),
            feed: feed.clone(),
            feed_asset: FeedAsset::Stellar(f.coll.clone()),
            network_id: e.ledger().network_id(),
            decimals: 7,
            max_age: MAX_AGE,
        },),
    );
    let oracle = e.register(
        include_bytes!("../../../artifacts/radius_nav_oracle.wasm").as_slice(),
        (f.admin.clone(), f.coll.clone(), source, 60u64),
    );
    let pc = radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config);
    let mut profile = pc.collateral_profile(&f.coll).unwrap();
    profile.price_adapter = adapter.clone();
    pc.set_collateral(&f.coll, &profile);
    pc.set_nav_policy(
        &f.coll,
        &radius_repo_types::NavPolicy {
            adapter: oracle.clone(),
            floor: old.floor,
            ceiling: old.ceiling,
        },
    );
    let mut terms = f.market().config().params;
    terms.maturity += 1;
    let (id, vault) = f.create(&terms);
    let lv = LendingVaultClient::new(e, &vault);
    let market = f.market_at(&id);
    assert_eq!(lv.nav_policy().adapter, oracle);
    assert_eq!(market.config().params.adapter, adapter);
    lv.deposit(&cash, &f.b, &f.b, &f.b);
    (id, vault, feed, other_cash)
}

#[test]
fn one_update_controls_nav_and_health_only_for_new_markets() {
    let f = F::managed_nav();
    let e = &f.e;
    let old = LendingVaultClient::new(e, &f.lv).nav_policy();
    let (id, vault, feed, usdm1) = shared_market(&f);
    let price = IntegrationPriceClient::new(e, &feed);
    let lv = LendingVaultClient::new(e, &vault);
    let market = f.market_at(&id);
    let router = RepoRouterClient::new(e, &f.router);
    let terms = market.config().params;
    let initial = market.position_health(&f.a);
    assert!(market.navAboveFloor() && initial.below_borrow_limit);
    assert!(!initial.status.liquidatable);
    // NAV 0.94는 하한 미달이지만 기존 차입은 아직 한도 이내임
    price.set_price(&9_400_000);
    assert!(!market.navAboveFloor());
    assert!(market.position_health(&f.a).below_borrow_limit);
    assert!(lv.try_deposit(&100, &f.b, &f.b, &f.b).is_err());
    assert!(router
        .try_open(&f.a, &id, &100, &100, &10, &terms.maturity)
        .is_err());
    // 가격 한 번 변경으로 NAV·담보 평가·LLTV가 함께 바뀌며 기존 마켓은 격리됨
    price.set_price(&8_300_000);
    let low = market.position_health(&f.a);
    assert!(!market.navAboveFloor() && !low.below_borrow_limit);
    assert_eq!(low.status.collateral_value, 8_300);
    assert_eq!(low.status.due, initial.status.due);
    assert!(low.status.liquidatable);
    let adapter = PriceAdapterClient::new(e, &terms.adapter);
    for cash in [&f.cash, &usdm1] {
        assert_eq!(adapter.base_ratio(&f.coll, cash), (8_300_000, 10_000_000));
        assert_eq!(adapter.quote(&f.coll, cash, &10_000), 8_300);
    }
    assert_eq!(LendingVaultClient::new(e, &f.lv).nav_policy(), old);
    assert!(f.market().navAboveFloor());
    price.set_price(&9_500_000);
    assert!(market.navAboveFloor());
    assert!(!market.position_health(&f.a).status.liquidatable);
    e.ledger().set_timestamp(1000 + MAX_AGE);
    assert!(market.navAboveFloor());
    assert!(market.try_position_health(&f.a).is_ok());
    e.ledger().set_timestamp(1000 + MAX_AGE + 1);
    assert!(!market.navAboveFloor());
    assert!(market.try_position_health(&f.a).is_err());
    price.set_price(&10_000_000);
    assert!(market.navAboveFloor());
    // 담보 관측값만 갱신해도 오래된 USDC 가격은 그대로임
    assert!(market.try_position_health(&f.a).is_err());
    price.set_cash_price(&soroban_sdk::symbol_short!("USDC"), &10_000_000);
    assert_eq!(market.position_health(&f.a), initial);
}

// 같은 가격 갱신이 NAV와 압류 수량을 바꾸며 실행 시점에 가격을 다시 확인함
#[test]
fn shared_feed_reprices_liquidation_and_settles_once() {
    let f = F::managed_nav();
    let e = &f.e;
    let (id, vault, feed, _) = shared_market(&f);
    let market = f.market_at(&id);
    let router = RepoRouterClient::new(e, &f.router);
    let price = IntegrationPriceClient::new(e, &feed);
    let due = market.position(&f.a).unwrap().due;
    let req = LiquidationRequest {
        holder: f.a.clone(),
        liquidator: f.third.clone(),
        recipient: f.third.clone(),
        max_cash: due,
        max_shares: 0,
        min_seized: 1,
    };
    price.set_price(&9_400_000);
    assert!(!market.navAboveFloor());
    assert!(matches!(
        router.liquidation_precheck(&id, &req),
        LiquidationPreview::Blocked(LiquidationBlocker::NotLiquidatable, _)
    ));
    price.set_price(&8_300_000);
    let quote = ready_quote(router.liquidation_precheck(&id, &req));
    assert_eq!(quote.trigger, Trigger::Margin);
    assert_eq!(quote.cash, due);
    assert_eq!(quote.seized, due * 100 * 100 / (83 * 98));
    let cash = token::Client::new(e, &f.cash);
    let collateral = token::Client::new(e, &f.coll);
    let before = (cash.balance(&f.third), collateral.balance(&f.third));
    price.set_price(&10_000_000);
    assert!(router.try_liquidate(&id, &req).is_err());
    assert_eq!(
        (cash.balance(&f.third), collateral.balance(&f.third)),
        before
    );
    price.set_price(&8_300_000);
    assert_eq!(router.liquidate(&id, &req), quote);
    assert_eq!(cash.balance(&f.third), before.0 - due);
    assert_eq!(collateral.balance(&f.third), before.1 + quote.seized);
    assert_eq!(CollateralClient::new(e, &f.cv).allocation(&id), 0);
    assert_eq!(LendingVaultClient::new(e, &vault).outstanding(), 0);
    assert!(market.position(&f.a).is_none());
    assert!(router.try_liquidate(&id, &req).is_err());
}

// 만료된 관측값으로 담보를 압류하지 않으며 만기 상환과 지분 환매는 그대로 허용함
#[test]
fn expired_shared_feed_preserves_maturity_exit() {
    let f = F::managed_nav();
    let e = &f.e;
    let (id, vault, feed, _) = shared_market(&f);
    let market = f.market_at(&id);
    let lv = LendingVaultClient::new(e, &vault);
    let due = market.position(&f.a).unwrap().due;
    IntegrationPriceClient::new(e, &feed).set_price(&8_300_000);
    assert!(market.liquidation_status(&f.a).liquidatable);
    e.ledger().set_timestamp(market.config().params.maturity);
    assert!(!market.navAboveFloor());
    assert!(market.try_position_health(&f.a).is_err());
    let req = LiquidationRequest {
        holder: f.a.clone(),
        liquidator: f.third.clone(),
        recipient: f.third.clone(),
        max_cash: due,
        max_shares: 0,
        min_seized: 1,
    };
    assert!(RepoRouterClient::new(e, &f.router)
        .try_liquidate(&id, &req)
        .is_err());
    assert_eq!(market.repay(&f.a, &f.a), due);
    assert_eq!(CollateralClient::new(e, &f.cv).allocation(&id), 0);
    assert_eq!(lv.outstanding(), 0);
    assert!(lv.redeem(&lv.balance(&f.b), &f.b, &f.b, &f.b) >= 100_000);
    assert_eq!(lv.balance(&f.b), 0);
}

mod metering;
