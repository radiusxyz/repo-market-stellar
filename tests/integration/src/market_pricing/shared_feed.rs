// 통합 Testnet과 같은 모의 SEP-40 피드를 두 WASM 어댑터에서 공유함
use super::*;
use integration_price::{IntegrationPrice, IntegrationPriceClient};
use radius_lending_vault::LendingVaultClient;
use radius_price_adapter::{providers::OracleBackend, FeedBinding, OracleAsset, OracleConfig};
use radius_price_feed_adapter::{FeedAsset, FeedConfig};
use radius_repo_market::RepoMarketClient;

#[test]
fn one_update_controls_nav_and_health_only_for_new_markets() {
    let f = F::managed_nav();
    let e = &f.e;
    let old = LendingVaultClient::new(e, &f.lv).nav_policy();
    let feed = e.register(IntegrationPrice, (f.admin.clone(), f.coll.clone()));
    let price = IntegrationPriceClient::new(e, &feed);
    let usd = |code| OracleAsset::Other(soroban_sdk::Symbol::new(e, code));
    let pricing = AdapterConfig {
        factory: f.factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend: OracleBackend::Sep40,
            network_id: e.ledger().network_id(),
            feed: feed.clone(),
            base: usd("USD"),
            decimals: 7,
            max_age: DAY,
            bindings: soroban_sdk::vec![
                e,
                FeedBinding {
                    asset: f.coll.clone(),
                    feed_asset: OracleAsset::Stellar(f.coll.clone())
                },
                FeedBinding {
                    asset: f.cash.clone(),
                    feed_asset: usd("USDC")
                }
            ],
        }),
    };
    let adapter = e.register(ADAPTER, (pricing,));
    let source = e.register(
        NAV_ADAPTER,
        (FeedConfig {
            collateral: f.coll.clone(),
            feed,
            feed_asset: FeedAsset::Stellar(f.coll.clone()),
            network_id: e.ledger().network_id(),
            decimals: 7,
            max_age: DAY,
        },),
    );
    let oracle = e.register(
        include_bytes!("../../../../artifacts/radius_nav_oracle.wasm").as_slice(),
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
        },
    );
    let mut terms = f.market().config().params;
    terms.maturity += 1;
    let (id, vault) = f.create(&terms);
    let lv = LendingVaultClient::new(e, &vault);
    let market = RepoMarketClient::new(e, &id);
    let router = RepoRouterClient::new(e, &f.router);
    assert_eq!(lv.nav_policy().adapter, oracle);
    assert_eq!(market.config().params.adapter, adapter);
    lv.deposit(&100_000, &f.b, &f.b, &f.b);
    router.open(&f.a, &id, &10_000, &10_000, &8_000, &terms.maturity);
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
    assert_eq!(LendingVaultClient::new(e, &f.lv).nav_policy(), old);
    assert!(f.market().navAboveFloor());
    price.set_price(&9_500_000);
    assert!(market.navAboveFloor());
    assert!(!market.position_health(&f.a).status.liquidatable);
    e.ledger().set_timestamp(1000 + DAY);
    assert!(market.navAboveFloor());
    assert!(market.try_position_health(&f.a).is_ok());
    e.ledger().set_timestamp(1000 + DAY + 1);
    assert!(!market.navAboveFloor());
    assert!(market.try_position_health(&f.a).is_err());
    price.set_price(&10_000_000);
    assert!(market.navAboveFloor());
    assert_eq!(market.position_health(&f.a), initial);
}
