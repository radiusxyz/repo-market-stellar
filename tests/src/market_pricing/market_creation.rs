//! 마켓 생성 조건, 정책 스냅샷 및 등록된 계약 간 연결을 검증함

use super::*;

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 재담보 깊이 3과 상위 만기 제한을 확인하고 4단계 생성을 거부한다.
// 사전 조건: 기존 마켓의 지분을 담보로 상위 마켓을 만드는 조건을 준비한다.
// 실행: 상위 만기 제한과 연속 마켓의 깊이 한도를 검사한다.
// 기대 결과: 상위 만기는 하위와 같아야 하고 4단계는 거부된다.
#[test]
fn three_depth_limit_and_maturity_order_are_enforced() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.borrow_window = 0;
    p.grace_period = 0;
    p.lender = f.third.clone();
    p.borrow_ltv -= 100;
    let (m2, lv2) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m2), 2);
    let mut invalid = p.clone();
    invalid.maturity += 2 * DAY;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&invalid))
        .is_err());
    p.collateral = lv2;
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.borrow_window = 0;
    p.grace_period = 0;
    p.borrow_ltv -= 100;
    let (m3, lv3) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m3), 3);
    p.collateral = lv3;
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.borrow_window = 0;
    p.grace_period = 0;
    p.borrow_ltv -= 100;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
}

// [유형: 전체 WASM · 이자 기준 거부]
// 검증 대상: ProtocolConfig와 직접 배포한 Market 모두 360·365만 허용한다.
// 실행: 0·364·366·400·최대값으로 생성과 직접 초기화를 시도한다.
// 기대 결과: Factory 우회 여부와 관계없이 잘못된 기준은 거부된다.
#[test]
fn year_basis_rejects_unsupported_configuration() {
    let f = F::wasm();
    for basis in [0u32, 364, 366, 400, u32::MAX] {
        let mut config = f.market().config();
        config.params.year_basis_days = basis;
        assert!(
            radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
                .try_set_lending_asset(
                    &f.cash,
                    &radius_repo_types::LendingPolicy {
                        min_debt: 10,
                        day_count_basis: basis
                    }
                )
                .is_err()
        );
        let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            radius_repo_market::RepoMarketClient::new(&f.e, &f.engine)
                .create(&Address::generate(&f.e), &config);
        }));
        assert!(rejected.is_err());
    }
}

// [유형: ProtocolConfig 전체 WASM 배포 연동]
// 기존 조건은 고정된다. 새 요청은 변경된 LTV 상한을 준수하고 새 어댑터·최소 채무를 받는다.
#[test]
fn protocol_config_wasm_snapshots_policy_and_adapter_per_market() {
    let f = F::wasm();
    let old = f.market().config();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let adapter = f.e.register(
        FIXED_ADAPTER,
        (FixedAdapterConfig {
            factory: f.factory.clone(),
            assets: soroban_sdk::vec![&f.e, f.coll.clone(), f.cash.clone()],
        },),
    );
    pc.set_collateral(
        &f.coll,
        &radius_repo_types::CollateralProfile {
            collateral_vault_factory: f.vf.clone(),
            price_adapter: adapter.clone(),
            participants: f.registry.clone(),
            liquidation_ltv: 9500,
            liquidation_discount_bps: 200,
        },
    );
    pc.set_borrow_ltv(&f.coll, &1, &8500);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 100,
            day_count_basis: 360,
        },
    );
    let mut request = radius_repo_types::MarketRequest::from(&old.params);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(factory.try_create_market(&request).is_err());
    request.borrow_ltv = 8500;
    let (market, _) = factory.create_market(&request);
    assert_ne!(market, f.m);
    let next = f.market_at(&market).config();
    assert_eq!(next.params.adapter, adapter);
    assert_eq!(next.params.borrow_ltv, 8500);
    assert_eq!(next.min_debt, 100);
    assert_eq!(next.params.year_basis_days, 360);
    assert_eq!(next.protocol_policy, pc.policy());
    assert_eq!(f.market().config(), old);
    assert!(factory.try_create_market(&request).is_err());
    // 삭제와 신규 배포 차단은 기존 시장의 약정 상환을 막지 않는다.
    f.open();
    pc.remove_collateral(&f.coll);
    pc.remove_lending_asset(&f.cash);
    assert!(factory.try_create_market(&request).is_err());
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
}

// [유형: ProtocolConfig 정책 거부]
// 현금을 받을 수 있는 수령자의 수수료 설정은 배포를 막지 않으며 공통 Registry에 연결되지 않은 프로필은 거부한다.
#[test]
fn protocol_config_allows_fee_settings_but_rejects_incompatible_profiles() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.maturity += 1;
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    pc.set_fee(&100, &Some(f.b.clone()));
    let (market, _) = factory.create_market(&request);
    assert_eq!(f.market_at(&market).config().protocol_policy.fee_bps, 100);
    pc.set_fee(&0, &None);
    let mut profile = pc.collateral_profile(&f.coll).unwrap();
    profile.participants = f.adapter.clone();
    pc.set_collateral(&f.coll, &profile);
    assert!(factory.try_create_market(&request).is_err());
    profile.participants = f.registry.clone();
    profile.price_adapter = f.adapter.clone();
    pc.set_collateral(&f.coll, &profile);
    factory.create_market(&request);
}

// [유형: 수수료 수령자 사전 확인]
// 수수료 전송이 실패하면 상환·청산 전체가 취소되므로, 수수료가 있으면 수령자가 현금 SAC를 받을 수 있어야 마켓을 만들 수 있다.
// 설정 단계부터 거절하고, 설정 이후에 승인이 철회되면 Factory가 다시 거절한다.
#[test]
fn positive_fee_requires_a_recipient_that_can_receive_the_cash_asset() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let cash = token::Client::new(&f.e, &f.cash);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.maturity += 1;
    // 다른 자산의 발행 계정은 원장에 존재하지만 이 현금 자산의 신뢰선은 없음
    let no_trustline =
        f.e.register_stellar_asset_contract_v2(f.admin.clone())
            .issuer()
            .address();
    // 이 현금 자산은 발행자 승인이 필요하며, 새 주소는 아직 승인받지 않았음
    let unauthorized = Address::generate(&f.e);
    for recipient in [&no_trustline, &unauthorized] {
        assert!(cash.try_transfer(&f.b, recipient, &1).is_err());
        let policy = pc.policy();
        assert!(pc.try_set_fee(&100, &Some(recipient.clone())).is_err());
        assert_eq!(pc.policy(), policy);
    }
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    sac.set_authorized(&unauthorized, &true);
    pc.set_fee(&100, &Some(unauthorized.clone()));
    sac.set_authorized(&unauthorized, &false);
    assert_eq!(
        factory.try_create_market(&request),
        Err(Ok(radius_repo_types::Error::InvalidRecipient.into()))
    );
    sac.set_authorized(&unauthorized, &true);
    let (market, _) = factory.create_market(&request);
    assert_eq!(
        f.market_at(&market).config().protocol_policy.fee_recipient,
        Some(unauthorized.clone())
    );
    // 수수료가 0이면 전송이 없으므로 받을 수 없는 수령자가 남아 있어도 생성됨
    sac.set_authorized(&unauthorized, &false);
    pc.set_fee(&0, &None);
    request.maturity += 1;
    factory.create_market(&request);
}

// [유형: 단계별 정책]
// 하위 지분의 기초 담보 프로필을 읽고 깊이별 LTV를 적용한다. 깊이 제한 변경은 새 시장에만 적용된다.
#[test]
fn protocol_config_applies_base_profile_and_depth_specific_ltv() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_borrow_ltv(&f.coll, &2, &8000);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.borrow_ltv = 8000;
    params.collateral_market =
        MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
    params.borrow_window = 0;
    params.grace_period = 0;
    let (market, _) = f.create(&params);
    let cfg = f.market_at(&market).config();
    assert_eq!(cfg.params.borrow_ltv, 8000);
    assert_eq!(cfg.params.adapter, f.adapter);
    pc.set_max_depth(&1);
    params.maturity -= 1;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    assert_eq!(f.market_at(&market).config(), cfg);
}

// [유형: 실제 WASM TTL 유지] 거래 없이 TTL 임계값에 도달해도 유지 호출로 정책을 보존한다.
// 테스트 호스트의 원장 진행 검증이며, 공개 네트워크 아카이브 복원 검증은 아니다.
#[test]
fn protocol_config_wasm_keep_alive_preserves_policy_without_admin_auth() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let policy = pc.policy();
    let cash = pc.lending_policy(&f.cash);
    let collateral = pc.collateral_profile(&f.coll);
    f.e.mock_auths(&[]);
    for sequence in [420_000, 840_000, 1_260_000] {
        f.e.ledger().set_sequence_number(sequence);
        pc.keep_alive(&f.cash);
        pc.keep_alive(&f.coll);
        assert_eq!(pc.policy(), policy);
        assert_eq!(pc.lending_policy(&f.cash), cash);
        assert_eq!(pc.collateral_profile(&f.coll), collateral);
        for depth in 1..=3 {
            assert_eq!(pc.borrow_ltv(&f.coll, &depth), Some(9200));
        }
    }
}

// 하위 마켓 입력이 기초 담보 또는 LV 지분의 실제 출처와 일치해야 한다.
#[test]
fn collateral_market_must_match_registered_share_provenance() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.collateral_market = Some(f.m.clone());
    request.borrow_window = 0;
    request.grace_period = 0;
    assert!(factory.try_create_market(&request).is_err()); // 기초 SAC에는 하위 마켓 없음
    request.collateral = f.lv.clone();
    request.collateral_market = None;
    assert!(factory.try_create_market(&request).is_err());
    request.collateral_market = Some(f.router.clone());
    request.borrow_window = 0;
    request.grace_period = 0;
    assert!(factory.try_create_market(&request).is_err());
    request.collateral_market = Some(f.m.clone());
    request.borrow_window = 0;
    request.grace_period = 0;
    request.borrow_ltv = 9100;
    // 지분 담보의 사전 검사는 기초 SAC로 전달되어 Factory 재진입 없이 성공한다.
    request.designated_borrower = Some(f.a.clone());
    let (market, _) = factory.create_market(&request);
    assert_eq!(
        f.market_at(&market).config().params.collateral_market,
        Some(f.m.clone())
    );
}

// [전체 WASM: 만기 조회] 포지션이 없어도 저장된 만기와 현재 원장 시각만으로 만기 여부를 판정한다.
#[test]
fn market_maturity_view_matches_terms_without_a_position() {
    let f = F::wasm();
    let market = f.market();
    let maturity = market.config().params.maturity;
    for (timestamp, expected) in [
        (maturity - 1, false),
        (maturity, true),
        (maturity + 1, true),
    ] {
        f.e.ledger().set_timestamp(timestamp);
        assert_eq!(market.isMatured(), expected);
        assert!(market.position(&f.a).is_none());
        assert_eq!(market.debtOf(&f.a), 0);
    }
}

// [전체 WASM] max_term 경계는 생성 시각 기준이며 설정 변경이 기존 만기를 바꾸지 않는다.
#[test]
fn max_term_creation_boundary_and_snapshot() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let old = f.market().config();
    pc.set_max_term(&700);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut req = radius_repo_types::MarketRequest::from(&old.params);
    let now = f.e.ledger().timestamp();
    req.grace_period = 600;
    req.borrow_window = 100;
    req.maturity = now;
    assert!(factory.try_create_market(&req).is_err());
    req.maturity = now + 701;
    assert!(factory.try_create_market(&req).is_err());
    req.maturity = now + 700;
    let (m, lv) = factory.create_market(&req);
    let market = f.market_at(&m);
    assert_eq!(market.config().protocol_policy.max_term, 700);
    assert_eq!(
        radius_lending_vault::LendingVaultClient::new(&f.e, &lv).maturity(),
        now + 700
    );
    pc.set_max_term(&699);
    assert!(factory.try_create_market(&req).is_err());
    assert_eq!(market.config().params.maturity, now + 700);
    assert_eq!(f.market().config(), old);
}

// 최초 마켓과 동일한 조건에서 LTV만 바꾸고 마켓과 지분의 양방향 등록을 확인함
fn assert_created_borrow_ltv(ltv: u32) {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let policy = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    assert_eq!(policy.borrow_ltv(&f.coll, &1), Some(9200));
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.borrow_ltv = ltv;
    let (market, vault) = factory.create_market(&request);
    let config = f.market_at(&market).config();
    assert_eq!(config.params.borrow_ltv, ltv);
    assert_eq!(config.lending_vault, vault);
    assert_eq!(factory.market_info(&market).unwrap().lending_vault, vault);
    assert_eq!(factory.share_market(&vault), Some(market));
}

#[test]
fn borrow_ltv_accepts_one_basis_point() {
    assert_created_borrow_ltv(1);
}

#[test]
fn borrow_ltv_accepts_one_basis_point_below_cap() {
    assert_created_borrow_ltv(9199);
}

// [유형: 실제 WASM 생성 정책] 선택 LTV는 상한 이하, 첫 차입 비율은 1~10,000만 허용한다.
#[test]
fn selected_ltv_and_first_draw_creation_boundaries() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    let registry =
        radius_market_registry::MarketRegistryClient::new(&f.e, &factory.market_registry());
    let before = registry.market_count();
    for ltv in [0, 9201, 9500, 10001] {
        request.borrow_ltv = ltv;
        assert_eq!(
            factory.try_create_market(&request),
            Err(Ok(radius_repo_types::Error::InvalidConfig.into()))
        );
        assert_eq!(registry.market_count(), before);
    }
    request.borrow_ltv = 8000;
    for bps in [0, 10001] {
        request.min_first_draw_bps = bps;
        assert!(factory.try_create_market(&request).is_err());
    }
    for (ltv, bps) in [(8000, 1), (9200, 10000)] {
        request.borrow_ltv = ltv;
        request.min_first_draw_bps = bps;
        let (m, _) = factory.create_market(&request);
        let terms = f.market_at(&m).config().params;
        assert_eq!(terms.borrow_ltv, ltv);
        assert_eq!(terms.min_first_draw_bps, bps);
    }
}

// [유형: 실제 WASM 생성 정책] APR 양수·상한·동일 지정 차입자 거부와 기존 조건 보존을 확인한다.
#[test]
fn creation_apr_limit_and_distinct_designated_borrower() {
    let f = F::wasm();
    let old = f.market().config();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&old.params);
    pc.set_max_apr(&600);
    for apr in [0, 601] {
        request.apr = apr;
        assert!(factory.try_create_market(&request).is_err());
    }
    request.apr = 600;
    request.designated_borrower = Some(f.b.clone());
    assert!(factory.try_create_market(&request).is_err());
    for borrower in [None, Some(f.a.clone())] {
        request.designated_borrower = borrower;
        let (m, _) = factory.create_market(&request);
        let config = f.market_at(&m).config();
        assert_eq!(config.params.apr, 600);
        assert_eq!(config.protocol_policy.max_apr, 600);
    }
    request.apr = 1;
    factory.create_market(&request);
    assert_eq!(f.market().config(), old);
}

// [유형: 실제 WASM Registry] 배포된 계약에서 읽은 출처·LV·만기·단계를 기록하고 중복을 거부한다.
#[test]
fn market_registry_records_and_revocation_preserves_existing_exit() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let record = registry.record(&f.m).unwrap();
    assert_eq!(record.factory, f.factory);
    assert_eq!(record.info.lending_vault, f.lv);
    assert_eq!(record.info.maturity, f.market().config().params.maturity);
    assert_eq!(record.info.depth, 1);
    assert_eq!(record.collateral_market, None);
    assert_eq!(factory.market_info(&f.m), Some(record.info.clone()));
    assert_eq!(registry.market_count(), 1);
    assert_eq!(
        registry.markets_slice(&0, &100),
        soroban_sdk::vec![&f.e, f.m.clone()]
    );
    assert!(registry.try_register(&f.factory, &f.m, &f.engine).is_err());
    f.open();
    registry.revoke_factory(&f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.apr = 1100;
    assert!(factory.try_create_market(&request).is_err());
    assert!(registry.try_register(&f.factory, &f.m, &f.engine).is_err());
    assert_eq!(registry.market_count(), 1);
    assert_eq!(registry.record(&f.m), Some(record));
    // Factory 취소는 기존 채무의 상환·담보 반환·현금 환매를 막지 않는다.
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    LendingClient::new(&f.e, &f.lv).withdraw(&100000, &f.b, &f.b, &f.b);
    registry.propose_factory(&f.factory);
    assert!(registry.try_accept_factory(&f.factory).is_err());
    f.e.ledger().set_timestamp(f.e.ledger().timestamp() + 60);
    registry.accept_factory(&f.factory);
    request.maturity = f.e.ledger().timestamp() + 30 * DAY;
    let (next, _) = factory.create_market(&request);
    assert!(registry.is_market(&next));
    assert_eq!(registry.market_count(), 2);
}

// [유형: 실제 WASM Registry] 하위 마켓의 공식 LV만 연결하며 호출 Factory 인증을 강제한다.
#[test]
fn market_registry_lower_provenance_and_factory_auth() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market = Some(f.m.clone());
    params.borrow_window = 0;
    params.grace_period = 0;
    params.borrow_ltv = 9100;
    let (upper, lv) = f.create(&params);
    let record = registry.record(&upper).unwrap();
    assert_eq!(record.info.depth, 2);
    assert_eq!(record.collateral_market, Some(f.m.clone()));
    assert_eq!(registry.share_market(&lv), Some(upper.clone()));
    assert_eq!(registry.market_at(&1), Some(upper));
    f.e.mock_auths(&[]);
    assert!(registry
        .try_register(&f.factory, &Address::generate(&f.e), &f.engine)
        .is_err());
    assert_eq!(registry.market_count(), 2);
}

// [유형: 등록 무결성] 승인된 Factory도 다른 Factory 출처·잘못된 LV 연결을 등록할 수 없다.
#[test]
fn market_registry_rejects_forged_factory_and_vault_links() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let config = f.market().config();
    let wrong_factory = f.e.register(MARKET, (f.router.clone(),));
    let wrong_id = Address::generate(&f.e);
    assert!(registry
        .try_register(&f.factory, &wrong_id, &wrong_factory)
        .is_err());
    // 기존 LV는 원래 마켓을 가리키므로 새 마켓과의 연결 검사는 실패해야 한다.
    let wrong_vault = Address::generate(&f.e);
    radius_repo_market::RepoMarketClient::new(&f.e, &f.engine).create(&wrong_vault, &config);
    assert!(registry
        .try_register(&f.factory, &wrong_vault, &f.engine)
        .is_err());
    assert!(!registry.is_market(&wrong_id));
    assert!(!registry.is_market(&wrong_vault));
    assert_eq!(registry.market_count(), 1);
}

// [유형: 재담보 생성 정책] 만기 일치·동일 대여 자산·엄격히 낮은 LTV를 각각 검사한다.
#[test]
fn rehypothecation_requires_equal_terms_and_strictly_lower_ltv() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let original = f.market().config().params;
    let mut req = radius_repo_types::MarketRequest::from(&original);
    req.collateral = f.lv.clone();
    req.collateral_market = Some(f.m.clone());
    req.borrow_window = 0;
    req.grace_period = 0;
    req.borrow_ltv = 9100;
    for maturity in [original.maturity - 1, original.maturity + 1] {
        req.maturity = maturity;
        assert_eq!(
            factory.try_create_market(&req),
            Err(Ok(radius_repo_types::Error::Maturity.into()))
        );
    }
    req.maturity = original.maturity;
    for ltv in [9200, 9201] {
        req.borrow_ltv = ltv;
        assert!(factory.try_create_market(&req).is_err());
    }
    req.borrow_ltv = 9100;
    // 다른 SAC도 유효한 대여 자산으로 등록해 자산 미등록 오류와 구분한다.
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config).set_lending_asset(
        &f.coll,
        &radius_repo_types::LendingPolicy {
            min_debt: 10,
            day_count_basis: 360,
        },
    );
    req.asset = f.coll.clone();
    assert_eq!(
        factory.try_create_market(&req),
        Err(Ok(radius_repo_types::Error::InvalidConfig.into()))
    );
    assert_eq!(registry.market_count(), 1);
    req.asset = f.cash.clone();
    let (m, _) = factory.create_market(&req);
    let cfg = f.market_at(&m).config();
    assert_eq!(cfg.params.borrow_ltv, 9100);
    assert_eq!(cfg.params.maturity, original.maturity);
    assert_eq!(cfg.router, f.router);
    assert_eq!(registry.market_count(), 2);
}

// [유형: Registry 방어] Factory 검사를 우회해도 Router·자산·만기·LTV 불일치를 등록하지 못한다.
#[test]
fn registry_rechecks_lower_market_terms() {
    let f = F::wasm();
    let registry_address = MarketFactoryClient::new(&f.e, &f.factory).market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    for case in 0..11 {
        let mut config = f.market().config();
        config.depth = 2;
        config.params.collateral = f.lv.clone();
        config.params.collateral_market = Some(f.m.clone());
        config.params.borrow_ltv = 9100;
        match case {
            0 => config.router = Address::generate(&f.e),
            1 => config.params.asset = f.coll.clone(),
            2 => config.params.maturity -= 1,
            3 => config.params.maturity += 1,
            4 => config.params.borrow_ltv = 9200,
            5 => config.params.borrow_ltv = 9201,
            // 생성 시각과 일치해도 하위 마켓에서 상속한 기간과 다르면 거절해야 함
            9 => {
                config.params.borrow_window -= 1;
                config.borrow_closes_at -= 1;
            }
            10 => config.params.grace_period += 1,
            _ => {}
        }
        let market = Address::generate(&f.e);
        let lv = Address::generate(&f.e);
        config.lending_vault = lv.clone();
        radius_repo_market::RepoMarketClient::new(&f.e, &f.engine).create(&market, &config);
        let mut lending_terms = radius_repo_types::LendingTerms {
            apr: config.params.apr,
            year_basis_days: config.params.year_basis_days,
            fee_bps: config.protocol_policy.fee_bps,
        };
        // 배포 연결은 같아도 지분 평가 조건이 다른 볼트는 등록하면 안 된다.
        match case {
            6 => lending_terms.apr += 1,
            7 => lending_terms.year_basis_days = 365,
            8 => lending_terms.fee_bps = 1000,
            _ => {}
        }
        f.e.register_at(
            &lv,
            LV,
            (
                config.params.lender.clone(),
                config.params.asset.clone(),
                market.clone(),
                f.engine.clone(),
                f.factory.clone(),
                config.params.maturity,
                radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv).nav_policy(),
                lending_terms,
            ),
        );
        assert_eq!(
            registry.try_register(&f.factory, &market, &f.engine),
            Err(Ok(radius_market_registry::Error::InvalidConfig.into()))
        );
        assert_eq!(registry.record(&market), None);
        assert_eq!(registry.share_market(&lv), None);
        assert_eq!(registry.market_count(), 1);
    }
}

// 동일한 생성 요청도 프로필의 LLTV 변경 후에는 변경된 청산 기준으로 새 마켓을 생성함
// 청산 할인 200bps와의 합이 10,000bps를 넘을 수 없으므로 상한은 9,800bps임
#[test]
fn liquidation_threshold_is_above_borrow_limit_and_fixed_per_market() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let mut profile = pc.collateral_profile(&f.coll).unwrap();
    for lltv in [0, 9199, 9200, 9801, 10_000, 10_001, u32::MAX] {
        profile.liquidation_ltv = lltv;
        assert!(pc.try_set_collateral(&f.coll, &profile).is_err());
    }
    for lltv in [9201, 9800] {
        profile.liquidation_ltv = lltv;
        pc.set_collateral(&f.coll, &profile);
        let (market, _) = factory.create_market(&request);
        assert_ne!(market, f.m);
        let client = f.market_at(&market);
        assert_eq!(client.liquidation_threshold(&f.a), lltv);
        assert_eq!(client.config().params.liquidation_ltv, lltv);
        assert_eq!(f.market().liquidation_threshold(&f.a), 9500);
    }
}

// 구형 프로필은 필수 LLTV가 없어 거절됨. 구형 요청의 추가 필드는 WASM 디코더가 무시함
#[test]
fn legacy_inputs_cannot_omit_or_override_the_profile_lltv() {
    use soroban_sdk::{Map, Symbol, TryFromVal, Val};
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let profile = pc.collateral_profile(&f.coll).unwrap();
    let policy = pc.policy();
    let key = Symbol::new(&f.e, "liquidation_ltv");
    let encoded: Val = profile.into_val(&f.e);
    let mut old_profile = Map::<Symbol, Val>::try_from_val(&f.e, &encoded).unwrap();
    old_profile.remove(key.clone()).unwrap();
    assert!(f
        .e
        .try_invoke_contract::<(), soroban_sdk::Error>(
            &f.protocol_config,
            &Symbol::new(&f.e, "set_collateral"),
            (f.coll.clone(), old_profile).into_val(&f.e)
        )
        .is_err());
    assert_eq!(pc.policy(), policy);
    assert_eq!(pc.collateral_profile(&f.coll), Some(profile));

    let initial = f.market().config().params;
    let mut request = radius_repo_types::MarketRequest::from(&initial);
    request.apr += 1;
    let encoded: Val = request.into_val(&f.e);
    let mut legacy = Map::<Symbol, Val>::try_from_val(&f.e, &encoded).unwrap();
    legacy.set(key, 9400u32.into_val(&f.e));
    let (market, _): (Address, Address) = f.e.invoke_contract(
        &f.factory,
        &Symbol::new(&f.e, "create_market"),
        (legacy,).into_val(&f.e),
    );
    assert_eq!(f.market_at(&market).config().params.liquidation_ltv, 9500);
    assert_eq!(f.market().config().params, initial);
}

// #80 · 상한을 낮춘 뒤에도 기존 마켓은 원래 만기와 금리로 차입·상환·환매함
#[test]
fn lower_term_and_apr_caps_apply_only_to_new_markets() {
    use radius_lending_vault::LendingVaultClient;
    use radius_protocol_config::ProtocolConfigClient;

    let f = F::wasm();
    let now = f.e.ledger().timestamp();
    let old = f.market().config();
    let vault = LendingVaultClient::new(&f.e, &f.lv);
    let pc = ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    pc.set_max_term(&(21 * DAY));
    pc.set_max_apr(&600);

    // 동일한 대여자가 새 마켓을 만들 때 기간과 금리를 각각 검사하고 두 상한의 등호는 허용함
    let mut req = radius_repo_types::MarketRequest::from(&old.params);
    req.apr = 600;
    assert!(factory.try_create_market(&req).is_err());
    req.maturity = now + 21 * DAY;
    req.apr = 601;
    assert!(factory.try_create_market(&req).is_err());
    req.apr = 600;
    let (id, _) = factory.create_market(&req);
    let new = f.market_at(&id).config().params;
    assert_eq!((new.maturity, new.apr), (now + 21 * DAY, 600));

    // 기존 30일·연 12% 마켓에서 ACT/360 이자는 9,000 × 12% × 30/360 = 90
    assert_eq!(f.market().config(), old);
    assert_eq!(
        (vault.maturity(), vault.terms().apr),
        (now + 30 * DAY, 1200)
    );
    f.open();
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    f.e.ledger().set_timestamp(new.maturity);
    assert!(!f.market().isMatured());
    f.e.ledger().set_timestamp(old.params.maturity);
    assert_eq!(f.market().repay(&f.a, &f.a), 9090);
    assert_eq!(
        vault.redeem(&vault.balance(&f.b), &f.b, &f.b, &f.b),
        100_090
    );
}
