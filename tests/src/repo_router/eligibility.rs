//! WASM으로 대여자와 차입자의 역할별 참여 자격 및 지분 수령 정책을 검증함
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_types::Error;

// #80 · 담보 승인과 KYC/KYB 없이 현금으로 대여하고 만기 상환 후 순이자를 받음
#[test]
fn cash_sac_alone_allows_lending_but_not_receiving_collateral() {
    let f = F::wasm();
    let id = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = PermissionAdapterClient::new(&f.e, &id);
    kyc.revoke(&f.b, &f.coll);
    assert!(!kyc.is_address_whitelisted(&f.b, &f.coll));
    assert!(!kyc.is_address_whitelisted(&f.b, &f.cash));
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    let params = f.market().config().params;
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let (market, vault) = f.create(&params);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(factory.can_receive(&vault, &f.b));
    assert!(!factory.can_receive(&f.coll, &f.b));
    let lv = LendingVaultClient::new(&f.e, &vault);
    let cash = token::Client::new(&f.e, &f.cash);
    let initial = cash.balance(&f.b);
    let fees = cash.balance(&f.third);
    let shares = lv.deposit(&10000, &f.b, &f.b, &f.b);
    assert_eq!(lv.mint(&shares, &f.b, &f.b, &f.b), 10000);
    assert!(lv.try_deposit(&1, &f.third, &f.third, &f.third).is_err());
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &8000,
        &params.maturity,
    );
    f.e.ledger().set_timestamp(params.maturity);
    // 최소 단위 기준. 8,000 × 12% × 30/360 = 80, 수수료 8, 순이자 72
    let paid = f.market_at(&market).repay(&f.a, &f.a);
    assert_eq!(paid, 8080);
    assert_eq!(cash.balance(&f.third) - fees, 8);
    let received = lv.redeem(&(2 * shares), &f.b, &f.b, &f.b);
    assert_eq!(received, 20072);
    assert_eq!(cash.balance(&f.b) - initial, 72);
    assert_eq!((cash.balance(&vault), lv.total_supply()), (0, 0));
    let coll = token::Client::new(&f.e, &f.coll);
    assert_eq!((coll.balance(&f.b), coll.balance(&f.cv)), (0, 10000));
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
}

// 기초 담보 정책이 바뀌어도 B·C의 신규 대여자는 현금 자격으로만 자기 지분을 받음
#[test]
fn cash_only_lenders_can_fund_repledges_after_collateral_policy_changes() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    let mut terms = f.market().config().params;
    let mut lower = f.m.clone();
    let mut shares = f.lv.clone();
    terms.borrow_window = 0;
    terms.grace_period = 0;
    for (ltv, lltv) in [(8500, 9600), (7800, 9400)] {
        let mut profile = pc.collateral_profile(&f.coll).unwrap();
        profile.liquidation_ltv = lltv;
        pc.set_collateral(&f.coll, &profile);
        let lender = Address::generate(&f.e);
        cash.set_authorized(&lender, &true);
        cash.mint(&lender, &10000);
        assert_eq!(registry.sac_status(&lender, &f.coll), Some(false));
        assert!(!factory.can_receive(&f.coll, &lender));
        terms.lender = lender.clone();
        terms.collateral_market = Some(lower);
        terms.collateral = shares;
        terms.borrow_ltv = ltv;
        (lower, shares) = f.create(&terms);
        assert_eq!(f.market_at(&lower).config().params.liquidation_ltv, 9500);
        assert!(factory.can_receive(&shares, &lender));
        let lv = LendingVaultClient::new(&f.e, &shares);
        let minted = lv.deposit(&10000, &lender, &lender, &lender);
        assert_eq!(lv.balance(&lender), 10000 * SHARE_SCALE);
        assert_eq!(lv.redeem(&minted, &lender, &lender, &lender), 10000);
    }
}

// 담보 SAC와 KYC가 유효해도 현금 SAC 철회 시 자기 마켓의 지분 수령·입금은 불가함
#[test]
fn revoked_cash_cannot_fall_through_to_collateral_eligibility() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    let shares = lv.balance(&f.b);
    sac.set_authorized(&f.b, &false);
    assert!(factory.can_receive(&f.coll, &f.b));
    assert!(!factory.can_receive(&f.lv, &f.b));
    assert_eq!((lv.max_deposit(&f.b), lv.max_mint(&f.b)), (0, 0));
    assert!(lv.try_deposit(&1, &f.b, &f.b, &f.b).is_err());
    assert!(lv.try_mint(&SHARE_SCALE, &f.b, &f.b, &f.b).is_err());
    assert_eq!(lv.balance(&f.b), shares);
    sac.set_authorized(&f.b, &true);
    assert!(factory.can_receive(&f.lv, &f.b));
    assert!(lv.max_deposit(&f.b) > 0 && lv.max_mint(&f.b) > 0);
    lv.deposit(&1, &f.b, &f.b, &f.b);
}

// 하위 대여자도 상위 마켓의 차입자가 되면 기초 담보 승인과 KYC/KYB를 모두 재검사함
#[test]
fn lender_borrowing_against_shares_requires_live_base_approval() {
    let f = F::wasm();
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let id = registry.permission_adapter();
    let kyc = PermissionAdapterClient::new(&f.e, &id);
    let mut p = f.market().config().params;
    p.lender = f.third.clone();
    p.collateral = f.lv.clone();
    p.collateral_market = Some(f.m.clone());
    p.borrow_window = 0;
    p.grace_period = 0;
    p.borrow_ltv -= 100;
    let (m, lv) = f.create(&p);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv = f.share_vault(&f.b, &f.lv);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let amount = 10000 * SHARE_SCALE;
    kyc.revoke(&f.b, &f.coll);
    registry.can_lend(&f.b, &f.cash);
    assert_eq!(
        registry.try_can_borrow(&f.b, &f.lv),
        Err(Ok(Error::Ineligible))
    );
    assert!(router
        .try_open(&f.b, &m, &amount, &amount, &8000, &p.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &cv).allocation(&m), 0);
    kyc.set_approval(&f.b, &f.coll, &u64::MAX);
    router.open(&f.b, &m, &amount, &amount, &8000, &p.maturity);
    kyc.revoke(&f.b, &f.coll);
    assert!(router
        .try_open(&f.b, &m, &0, &0, &100, &p.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &cv).allocation(&m), amount);
    kyc.set_approval(&f.b, &f.coll, &u64::MAX);
    router.open(&f.b, &m, &0, &0, &100, &p.maturity);
}

// v0.0.2 모의 자산에서 담보 SAC 승인을 고정하고 KYC와 NAV만 변경함
// 동일한 개설 요청의 현금 수령 여부와 거절 시 담보·채무 원복을 확인함
#[test]
fn wasm_mock_kyc_and_nav_gate_cash_receipt_independently() {
    let f = F::wasm();
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let kyc = PermissionAdapterClient::new(&f.e, &registry.permission_adapter());
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let policy = lv.nav_policy();
    let feed = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &policy.adapter)
        .config()
        .feed;
    let nav = NavFeedMockClient::new(&f.e, &feed);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let market = f.market();
    let maturity = market.config().params.maturity;
    let cash = token::Client::new(&f.e, &f.cash);
    let coll = token::Client::new(&f.e, &f.coll);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let snapshot = || {
        (
            cash.balance(&f.a),
            cash.balance(&f.lv),
            coll.balance(&f.a),
            coll.balance(&f.cv),
            cv.allocation(&f.m),
            market.position(&f.a),
            lv.outstanding(),
        )
    };
    assert_eq!(policy.floor, 9_500_000);
    assert!(sac.authorized(&f.a) && sac.authorized(&f.cv));
    let before = snapshot();
    let open = || router.try_open(&f.a, &f.m, &10000, &10000, &8000, &maturity);
    let now = f.e.ledger().timestamp();

    // 정상 가격이어도 모의 KYC가 철회되거나 만료된 차입자에게 지급하지 않음
    nav.set(&100_000_000, &now, &false);
    kyc.revoke(&f.a, &f.coll);
    assert!(market.navAboveFloor());
    assert!(!registry.is_eligible(&f.a, &f.coll));
    assert_eq!(open(), Err(Ok(Error::Ineligible.into())));
    assert_eq!(snapshot(), before);
    kyc.set_approval(&f.a, &f.coll, &(now + 1));
    f.e.ledger().set_timestamp(now + 1);
    assert!(!registry.is_eligible(&f.a, &f.coll));
    assert_eq!(open(), Err(Ok(Error::Ineligible.into())));
    assert_eq!(snapshot(), before);

    // 피드 8자리 기준 0.94999990은 하한보다 7자리 기준 1단위 낮음
    kyc.set_approval(&f.a, &f.coll, &maturity);
    assert!(registry.is_eligible(&f.a, &f.coll));
    nav.set(&94_999_990, &(now + 1), &false);
    assert!(!market.navAboveFloor());
    assert_eq!(open(), Err(Ok(Error::NavUnavailable.into())));
    assert_eq!(snapshot(), before);

    // 정확히 하한이면 개설되고 볼트에서 빠진 현금 전액을 차입자가 받음
    nav.set(&95_000_000, &(now + 1), &false);
    assert!(market.navAboveFloor());
    router.open(&f.a, &f.m, &10000, &10000, &8000, &maturity);
    assert_eq!(cash.balance(&f.a), before.0 + 8000);
    assert_eq!(cash.balance(&f.lv), before.1 - 8000);
    assert_eq!(coll.balance(&f.a), before.2 - 10000);
    assert_eq!(coll.balance(&f.cv), before.3 + 10000);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(market.position(&f.a).unwrap().principal, 8000);
}
