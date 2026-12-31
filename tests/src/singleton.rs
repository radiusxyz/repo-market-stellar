//! 동일한 엔진에서 ID와 실제 호출 권한이 각각 독립적으로 검증되는지 확인함
use super::*;
use radius_lending_vault::{Error as VaultError, LendingVaultClient};
use radius_repo_market::RepoMarketClient;

#[test]
fn one_engine_separate_records_and_immutable_vault_pairs() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let engine = RepoMarketClient::new(&f.e, &f.engine);
    let config = f.market().config();
    let mut terms = config.params.clone();
    terms.apr += 1;
    let (id, vault) = f.create(&terms);
    assert_ne!(id, f.m);
    assert_ne!(vault, f.lv);
    for (key, lv) in [(&f.m, &f.lv), (&id, &vault)] {
        assert!(key.executable().is_none());
        assert_eq!(factory.market_engine(key), f.engine);
        // 담보 볼트가 쓰는 묶음 조회도 같은 담보 자산과 엔진을 돌려줌
        assert_eq!(
            factory.market_asset_and_engine(key),
            Some((config.params.collateral.clone(), f.engine.clone()))
        );
        let record = factory.market_info(key).unwrap();
        assert_eq!(record.engine, f.engine);
        assert_eq!(record.lending_vault, *lv);
        assert_eq!(engine.config(key).lending_vault, *lv);
        let client = LendingVaultClient::new(&f.e, lv);
        assert_eq!(client.engine(), f.engine);
        assert_eq!(client.market(), *key);
    }
    // Factory 승인을 모의해도 기존 ID에는 다른 약정을 덮어쓸 수 없음
    assert!(engine.try_create(&id, &config).is_err());
    assert_eq!(engine.config(&id).params, terms);
    assert_eq!(engine.config(&f.m), config);
    f.e.mock_auths(&[]);
    let unknown = Address::generate(&f.e);
    assert!(engine.try_create(&unknown, &config).is_err());
    assert!(engine.try_config(&unknown).is_err());
    assert!(engine.try_keep_alive(&unknown, &f.a).is_err());
    assert!(factory.try_market_engine(&unknown).is_err());
    assert_eq!(factory.market_asset_and_engine(&unknown), None);
}

#[test]
fn even_an_authorized_engine_cannot_use_a_sibling_id_in_a_vault() {
    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.apr += 1;
    let (id, _) = f.create(&terms);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.lv);
    f.e.mock_auths(&[]);
    assert!(lv.try_pay_out(&f.m, &f.a, &100, &101).is_err());
    f.e.as_contract(&f.engine, || {
        let invalid =
            || soroban_sdk::Error::from_contract_error(VaultError::InvalidContract as u32);
        assert_eq!(lv.try_pay_out(&id, &f.a, &100, &101), Err(Ok(invalid())));
        assert_eq!(lv.try_settle(&id, &f.a, &f.a, &101, &0), Err(Ok(invalid())));
        assert_eq!(lv.try_pay_fee(&id, &f.b, &1), Err(Ok(invalid())));
    });
    assert_eq!(cash.balance(&f.lv), before);
    assert_eq!(lv.outstanding(), 0);
}

#[test]
fn repayment_signature_is_bound_to_id_even_with_equal_debts() {
    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    let (id, vault) = f.create(&terms);
    LendingClient::new(&f.e, &vault).deposit(&20_000, &f.third, &f.third, &f.third);
    f.open();
    RepoRouterClient::new(&f.e, &f.router).open(&f.a, &id, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    let sibling = f.market_at(&id);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&vault);
    let due = f.market().debtOf(&f.a);
    assert_eq!(sibling.debtOf(&f.a), due);
    // 하위 호출은 B에 맞추고 상위 승인에서 ID 하나만 다르게 하여 거절 원인을 구분함
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (&f.a, &vault, due).into_val(&f.e),
        sub_invokes: &[],
    };
    let settle = MockAuthInvoke {
        contract: &vault,
        fn_name: "settle",
        args: (&id, &f.a, &f.a, due, 0i128).into_val(&f.e),
        sub_invokes: &[transfer],
    };
    let approve = |market: &Address| {
        f.e.mock_auths(&[MockAuth {
            address: &f.a,
            invoke: &MockAuthInvoke {
                contract: &f.engine,
                fn_name: "repay",
                args: (market, &f.a, &f.a).into_val(&f.e),
                sub_invokes: core::slice::from_ref(&settle),
            },
        }])
    };
    approve(&f.m);
    assert!(sibling.try_repay(&f.a, &f.a).is_err());
    assert_eq!(cash.balance(&vault), before);
    assert_eq!(cv.allocation(&id), 10000);
    assert_eq!(sibling.debtOf(&f.a), due);
    approve(&id);
    assert_eq!(sibling.repay(&f.a, &f.a), due);
    assert_eq!(sibling.debtOf(&f.a), 0);
    assert_eq!(cv.allocation(&id), 0);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(f.market().debtOf(&f.a), due);
}

// 한 담보 볼트에서 두 마켓 모두 담보 부족이어도 A의 정산은 B의 채무·지분·할당에 영향을 주지 않음
#[test]
fn liquidating_one_id_preserves_the_other_under_the_same_engine() {
    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    let (id, vault) = f.create(&terms);
    LendingClient::new(&f.e, &vault).deposit(&20_000, &f.third, &f.third, &f.third);
    f.open();
    let router = RepoRouterClient::new(&f.e, &f.router);
    router.open(&f.a, &id, &10000, &10000, &9000, &terms.maturity);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &2000);
    router.sync_and_assess(&f.a, &f.coll);
    let market = f.market_at(&id);
    let cash = token::Client::new(&f.e, &f.cash);
    let shares = token::Client::new(&f.e, &vault);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let sibling = || {
        (
            market.position(&f.a),
            cash.balance(&vault),
            shares.balance(&f.third),
            cv.allocation(&id),
        )
    };
    let before = sibling();
    assert_eq!(before.3, 9000);
    let request = radius_repo_types::LiquidationRequest {
        holder: f.a.clone(),
        liquidator: f.third.clone(),
        recipient: f.third.clone(),
        max_cash: 9090,
        max_shares: 0,
        min_seized: 9000,
    };
    let quote = ready_quote(router.liquidation_precheck(&f.m, &request));
    // 올바른 엔진이라도 다른 ID의 볼트로 청산 대금을 보낼 수 없음
    let lv = LendingVaultClient::new(&f.e, &vault);
    assert_eq!(
        lv.try_settle_direct(&f.m, &request, &quote, &before.1),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            VaultError::InvalidContract as u32
        )))
    );
    let result = router.liquidate(&f.m, &request);
    assert_eq!((result.seized, result.cash), (9000, 9090));
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(sibling(), before);
}
