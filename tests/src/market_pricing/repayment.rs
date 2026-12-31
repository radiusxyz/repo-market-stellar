//! 만기 상환, 담보 해제, 현금 정산 및 수수료 처리를 검증함

use super::*;

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 실제 팩토리로 만든 시장에서 개시·P2 상환·담보와 현금 인출을 확인한다. 만기부터 가능한 전액 상환 사례다.
// 사전 조건: 실제 팩토리로 생성한 마켓·현금 볼트·담보 볼트를 준비한다.
// 실행: 담보 10,000으로 원금 9,000을 빌린 뒤 만기에 P2를 상환하고 담보·유휴 현금을 인출한다.
// 기대 결과: P2=9,090 정산 후 채무·할당이 0이 되고 담보가 소유자에게 돌아온다.
#[test]
fn real_factories_open_repay_and_exit() {
    let f = F::new();
    f.open();
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    let c = CollateralClient::new(&f.e, &f.cv);
    assert_eq!(c.allocation(&f.m), 10000);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(c.allocation(&f.m), 0);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
    assert_eq!(
        LendingClient::new(&f.e, &f.lv).withdraw(&1000, &f.b, &f.b, &f.b),
        (1000 * 100001 * SHARE_SCALE + 100090) / 100091
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 상환 완료 후 중복 상환이 거부되고 시간이 지나도 채무가 다시 생기지 않는다.
// 사전 조건: 전체 WASM 포지션을 전액 상환한다.
// 실행: 중복 상환을 시도하고 만기 이후 채무를 조회한다.
// 기대 결과: 이미 닫힌 채무에 추가 수납·채무·할당 변경이 생기지 않는다.
#[test]
fn repaid_position_rejects_repayment_and_stays_debt_free_after_maturity() {
    let f = F::wasm();
    f.open();
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    assert!(f.market().try_repay(&f.a, &f.a).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity + DAY);
    assert!(f.market().isMatured());
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [유형: 전체 WASM 통합 · 회계·반올림]
// 검증 대상: 전체 WASM 환경에서 만기 상환·담보 반환·전체 지분 환매와 장부 잔액을 확인한다.
// 사전 조건: 전체 WASM 포지션을 만기까지 진행한다.
// 실행: P2를 상환하고 담보를 인출한 뒤 대여자의 전 지분을 환매한다.
// 기대 결과: 채무·할당이 해제되고 현금·지분 잔액이 모두 0이 된다.
#[test]
fn matured_repayment_returns_collateral_and_redeems_all_lender_shares() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    let cash = token::Client::new(&f.e, &f.cash);
    let vault = LendingClient::new(&f.e, &f.lv);
    let assets = cash.balance(&f.lv);
    let shares = vault.balance(&f.b);
    let before = cash.balance(&f.b);
    assert_eq!(assets, 100090);
    let exit = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    assert_eq!(exit.max_withdraw(&f.b), assets);
    assert_eq!(exit.preview_withdraw(&assets), shares);
    assert_eq!(exit.preview_redeem(&shares), assets);
    assert!(exit.try_withdraw(&(assets + 1), &f.b, &f.b, &f.b).is_err());
    assert_eq!(cash.balance(&f.b), before);
    assert_eq!(vault.balance(&f.b), shares);
    assert_eq!(exit.redeem(&shares, &f.b, &f.b, &f.b), assets);
    assert_eq!(cash.balance(&f.b), before + assets);
    assert_eq!(cash.balance(&f.lv), 0);
    assert_eq!((exit.total_supply(), exit.available_cash()), (0, 0));
    assert_eq!(vault.balance(&f.b), 0);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
}

// [유형: 전체 WASM 통합 · 실패·롤백]
// 검증 대상: 같은 배치의 마지막 인출이 실패하면 앞서 수행한 상환과 담보 해제도 취소한다.
// 사전 조건: 활성 포지션에서 마지막 인출이 실패하는 상환 배치를 준비한다.
// 실행: 상환·해제 뒤 잘못된 인출을 같은 배치에서 실행한다.
// 기대 결과: 마지막 실패가 앞선 상환과 담보 해제까지 되돌린다.
#[test]
fn batch_late_withdraw_failure_rolls_back_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    f.open();
    let cash_before = token::Client::new(&f.e, &f.cash).balance(&f.a);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10001)]
        )
        .is_err());
    // 실패한 배치의 Repaid·PositionClosed는 성공 이벤트 목록에 남지 않는다.
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.a), cash_before);
}

// [수수료 적용] 납부자는 원금+이자 전액을 내고, 이자 수수료만 수령자에게 전송한다.
#[test]
fn protocol_config_fee_is_paid_from_interest() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_fee(&1000, &Some(f.b.clone()));
    let params = f.market().config().params;
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let cash = token::Client::new(&f.e, &f.cash);
    let recipient_before = cash.balance(&f.b);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &9000,
        &params.maturity,
    );
    let client = f.market_at(&market);
    assert_eq!(client.debtOf(&f.a), 9000);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(client.config().params.maturity),
    );
    client.repay(&f.a, &f.a);
    assert_eq!(cash.balance(&lv), 20081);
    assert_eq!(cash.balance(&f.b), recipient_before + 9);
    assert_eq!(client.debtOf(&f.a), 0);
}

// [전체 WASM: 만기 경계·상환] 만기 직전에는 상환 불가, 만기부터 제3자가 전액 상환하고 담보를 인출한다.
#[test]
fn maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled() {
    for delay in [0u64, 1, DAY] {
        let f = F::wasm();
        let mut terms = f.market().config().params;
        terms.apr = 1000; // 기본 시장과 다른 조건으로 별도 주소 생성
        let (market, lv) = f.create(&terms);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        let router = RepoRouterClient::new(&f.e, &f.router);
        router.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
        let open_cost = f.e.cost_estimate().resources();
        let m = f.market_at(&market);
        let due = m.position(&f.a).unwrap().due;
        let cash = token::Client::new(&f.e, &f.cash);
        let payer_before = cash.balance(&f.third);
        let borrower_before = cash.balance(&f.a);
        f.e.ledger().set_timestamp(terms.maturity - 1);
        assert!(!m.isMatured());
        assert_eq!(
            m.try_repay(&f.a, &f.third),
            Err(Ok(radius_repo_types::Error::NotMatured.into()))
        );
        assert_eq!(cash.balance(&f.third), payer_before);
        assert_eq!(m.position(&f.a).unwrap().due, due);

        f.e.ledger().set_timestamp(terms.maturity);
        assert!(m.isMatured());
        assert_eq!(m.debtOf(&f.a), due);
        f.e.ledger().set_timestamp(terms.maturity + delay);
        assert!(m.isMatured());
        assert_eq!(m.debtOf(&f.a), due); // 만기 이후 추가 이자를 붙이지 않는다.
        let before = (
            cash.balance(&lv),
            token::Client::new(&f.e, &f.coll).balance(&f.cv),
            m.position(&f.a),
        );
        assert_eq!(
            m.try_liquidate(&f.a, &f.b, &f.b, &due, &f.b),
            Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
        );
        assert_eq!(
            m.try_settle_exhausted(&f.a),
            Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
        );
        assert_eq!(m.liquidation_threshold(&f.a), terms.liquidation_ltv);
        assert!(!m.liquidation_status(&f.a).liquidatable);
        assert_eq!(
            (
                cash.balance(&lv),
                token::Client::new(&f.e, &f.coll).balance(&f.cv),
                m.position(&f.a)
            ),
            before
        );
        // 별도 만기 처리 계약이나 부도 선언 없이 제3자 지급으로 상환·담보 해제를 완료한다.
        m.repay(&f.a, &f.third);
        let repay_cost = f.e.cost_estimate().resources();
        assert_eq!(cash.balance(&f.third), payer_before - due);
        assert_eq!(cash.balance(&f.a), borrower_before);
        assert_eq!(m.debtOf(&f.a), 0);
        assert!(m.position(&f.a).is_none());
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
        router.withdraw(&f.a, &market, &10000);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
        std::println!("ALL_WASM_OPEN {:?}", open_cost);
        std::println!("ALL_WASM_REPAY {:?}", repay_cost);
    }
}

// [전체 WASM: 일수 기준] Config에서 읽은 360/365는 정책 변경 뒤에도 개시·만기 상환에 동일하게 적용한다.
#[test]
fn configured_day_basis_applies_to_open_and_maturity_repayment() {
    for basis in [360u32, 365] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: basis,
            },
        );
        let mut terms = f.market().config().params;
        terms.apr = 1000;
        let (market, lv) = f.create(&terms);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: if basis == 360 { 365 } else { 360 },
            },
        );
        LendingClient::new(&f.e, &lv).deposit(&200000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &100000,
            &100000,
            &90000,
            &terms.maturity,
        );
        let m = f.market_at(&market);
        assert_eq!(m.config().params.year_basis_days, basis);
        assert_eq!(
            m.position(&f.a).unwrap().due,
            90000 + (270000 + basis as i128 - 1) / basis as i128
        );
        f.e.ledger().set_timestamp(1000 + 10 * DAY);
        let expected = m.position(&f.a).unwrap().due;
        let before = token::Client::new(&f.e, &f.cash).balance(&f.a);
        f.e.ledger().set_timestamp(m.config().params.maturity);
        m.repay(&f.a, &f.a);
        assert_eq!(
            before - token::Client::new(&f.e, &f.cash).balance(&f.a),
            expected
        );
    }
}

// [전체 WASM: 미래 청산 정책] 담보 부족은 진단만 하며 청산이나 채무 감액을 일으키지 않는다.
#[test]
fn collateral_deficit_preserves_debt_and_allows_full_maturity_repayment() {
    let f = F::wasm();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &2000);
    f.market().check_margin(&f.a);
    assert!(!f.market().check_position(&f.a));
    assert!(!f.market().isMatured());
    assert_eq!(
        f.market().try_liquidate(&f.a, &f.b, &f.b, &9090, &f.b),
        Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
    );
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(f.market().isMatured());
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
}

// [전체 WASM] 만기 직전 예치는 허용하고 정확한 만기부터 deposit/mint를 거절한다. 환매는 유지한다.
#[test]
fn lending_deposit_maturity_boundary_preserves_exit() {
    let f = F::wasm();
    let c = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let maturity = f.market().config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert!(!f.market().isMatured());
    c.deposit(&10, &f.b, &f.b, &f.b);
    c.mint(&10, &f.b, &f.b, &f.b);
    f.e.ledger().set_timestamp(maturity);
    assert!(f.market().isMatured());
    let before = (c.balance(&f.b), c.total_assets());
    assert_eq!(c.max_deposit(&f.b), 0);
    assert_eq!(c.max_mint(&f.b), 0);
    assert_eq!(
        c.try_deposit(&10, &f.b, &f.b, &f.b),
        Err(Ok(radius_lending_vault::Error::Matured.into()))
    );
    assert_eq!(
        c.try_mint(&10, &f.b, &f.b, &f.b),
        Err(Ok(radius_lending_vault::Error::Matured.into()))
    );
    assert_eq!((c.balance(&f.b), c.total_assets()), before);
    c.redeem(&10, &f.b, &f.b, &f.b);
    c.withdraw(&10, &f.b, &f.b, &f.b);
}

// [만기 전액 상환] 만기 직전 거부, 만기 경계 전액 수납, 담보 해제와 중복 상환 거부를 확인한다.
#[test]
fn mature_full_repayment_unlocks_collateral() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let maturity = m.config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert_eq!(
        m.try_repay(&f.a, &f.a),
        Err(Ok(radius_repo_types::Error::NotMatured.into()))
    );
    assert_eq!(m.debtOf(&f.a), 9090);
    assert_eq!(cv.allocation(&f.m), 10000);
    f.e.ledger().set_timestamp(maturity);
    let assets = lv.total_assets();
    let shares = lv.total_supply();
    assert_eq!(m.repay(&f.a, &f.a), 9090);
    assert!(m.position(&f.a).is_none());
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(lv.total_assets(), assets);
    assert_eq!(lv.total_supply(), shares);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(
        radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv).unencumbered(),
        10000
    );
    assert!(m.try_repay(&f.a, &f.a).is_err());
}

// [전액 상환 실패] 현금 전송 실패 시 기존 원금·가중합·채무·담보 배정은 변하지 않는다.
#[test]
fn full_repayment_transfer_failure_rolls_back() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    f.e.ledger().set_timestamp(m.config().params.maturity);
    let position = m.position(&f.a);
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cash = lv.available_cash();
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    assert!(m.try_repay(&f.a, &f.a).is_err());
    assert_eq!(m.position(&f.a), position);
    assert_eq!(lv.position_due(&f.a), 9090);
    assert_eq!(lv.available_cash(), cash);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// [대리 상환 잔액 부족] 납부자 승인이 있어도 전액 송금에 실패하면 채무·담보는 유지된다.
#[test]
fn third_party_repayment_insufficient_funds_preserves_position() {
    let f = F::wasm();
    f.open();
    let payer = Address::generate(&f.e);
    let m = f.market();
    f.e.ledger().set_timestamp(m.config().params.maturity);
    let before = m.position(&f.a);
    let cash = token::Client::new(&f.e, &f.cash);
    let vault_cash = cash.balance(&f.lv);
    assert!(m.try_repay(&f.a, &payer).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(cash.balance(&f.lv), vault_cash);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// [상환 종료 이벤트] 실제 WASM 대리 상환에서 수납·해제 후 Repaid → PositionClosed 순서와 필드를 검증한다.
#[test]
fn full_repayment_emits_repaid_then_position_closed_once() {
    use soroban_sdk::events::Event;
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let before =
        f.e.events()
            .all()
            .filter_by_contract(&f.engine)
            .events()
            .len();
    assert_eq!(f.market().repay(&f.a, &f.b), 9090);
    let events = f.e.events().all().filter_by_contract(&f.engine);
    let expected = [
        radius_repo_market::Repaid {
            market: f.m.clone(),
            holder: f.a.clone(),
            payer: f.b.clone(),
            amount: 9090,
        }
        .to_xdr(&f.e, &f.engine),
        radius_repo_market::PositionClosed {
            market: f.m.clone(),
            account: f.a.clone(),
        }
        .to_xdr(&f.e, &f.engine),
    ];
    assert_eq!(&events.events()[before..], &expected);
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    // 종료는 출금이 아니다. 담보 토큰은 CV 안에 그대로 남는다.
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    let committed = f.e.events().all();
    assert!(f.market().try_repay(&f.a, &f.b).is_err());
    assert_eq!(f.e.events().all(), committed);
}

// [현재 채무 조회] ACT/360·365의 현재 발생액, 만기 상한, 미차입·상환 후 0을 확인한다.
#[test]
fn debt_query_tracks_elapsed_interest_and_stops_at_maturity() {
    for basis in [360u32, 365] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: basis,
            },
        );
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = f.market_at(&market);
        assert_eq!(m.debtOf(&f.a), 0);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &10000,
            &10000,
            &9000,
            &terms.maturity,
        );
        assert_eq!(m.debtOf(&f.a), 9000);
        let maturity_due = m.position(&f.a).unwrap().due;
        for days in [1u64, 15, 30, 100] {
            f.e.ledger().set_timestamp(1000 + days * DAY);
            let n = 9000i128 * 1200 * days.min(30) as i128;
            let d = 10000 * basis as i128;
            let expected = 9000 + (n + d - 1) / d;
            assert_eq!(m.debtOf(&f.a), expected);
            // 건전성 담보 기준과 LV 장부는 현재 발생액이 아니라 만기 약정액을 유지한다.
            assert_eq!(m.position(&f.a).unwrap().due, maturity_due);
            assert_eq!(
                radius_lending_vault::LendingVaultClient::new(&f.e, &lv).position_due(&f.a),
                maturity_due
            );
            if days < 30 {
                assert!(m.try_repay(&f.a, &f.a).is_err());
            }
        }
        assert_eq!(m.repay(&f.a, &f.a), maturity_due);
        assert_eq!(m.debtOf(&f.a), 0);
    }
}

// [수수료 정산] 생성 후 기본값이 바뀌어도 원래 요율과 지급 주소를 사용함.
#[test]
fn maturity_fee_is_floored_paid_immediately_and_snapshotted() {
    use soroban_sdk::events::Event;
    for bps in [0u32, 1, 1000, 10000] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_fee(&bps, &Some(f.third.clone()));
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = f.market_at(&market);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &10000,
            &10000,
            &9000,
            &terms.maturity,
        );
        pc.set_fee(&5000, &Some(f.b.clone()));
        assert_eq!(m.config().protocol_policy.fee_bps, bps);
        assert_eq!(
            m.config().protocol_policy.fee_recipient,
            Some(f.third.clone())
        );
        let (new_market, _) = f.create(&terms);
        assert_ne!(market, new_market);
        let new_policy = f.market_at(&new_market).config().protocol_policy;
        assert_eq!(new_policy.fee_bps, 5000);
        assert_eq!(new_policy.fee_recipient, Some(f.b.clone()));
        f.e.ledger().set_timestamp(terms.maturity);
        let cash = token::Client::new(&f.e, &f.cash);
        let payer_before = cash.balance(&f.a);
        let original_before = cash.balance(&f.third);
        let new_wallet_before = cash.balance(&f.b);
        let fee = 90i128 * bps as i128 / 10000;
        if fee == 0 {
            // 수수료가 내림으로 0이 되면 수령자 동결과 무관하게 정산함
            token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.third, &false);
        }
        assert_eq!(m.repay(&f.a, &f.a), 9090);
        let events = f.e.events().all().filter_by_contract(&f.engine);
        if fee > 0 {
            assert_eq!(
                events.events().last().unwrap(),
                &radius_repo_market::FeePaid {
                    market: market.clone(),
                    recipient: f.third.clone(),
                    amount: fee
                }
                .to_xdr(&f.e, &f.engine)
            );
            assert_eq!(events.events().len(), 3);
        } else {
            assert_eq!(events.events().len(), 2);
        }
        assert_eq!(cash.balance(&f.a), payer_before - 9090);
        assert_eq!(cash.balance(&f.third), original_before + fee);
        assert_eq!(cash.balance(&f.b), new_wallet_before);
        assert_eq!(cash.balance(&lv), 20090 - fee);
        assert_eq!(
            radius_lending_vault::LendingVaultClient::new(&f.e, &lv).position_due(&f.a),
            0
        );
        assert!(m.position(&f.a).is_none());
    }
}

// 수수료 전송 실패로 상환 전체가 취소됨. 수령 권한 복원 후 같은 채무를 한 번만 정산함
#[test]
fn fee_transfer_failure_reverts_repayment_until_recipient_is_authorized() {
    use soroban_sdk::events::Event;
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    let (market, lv) = f.create(&terms);
    let m = f.market_at(&market);
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &9000,
        &terms.maturity,
    );
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    let (payer_before, lv_before, third_before) = (
        cash.balance(&f.a),
        cash.balance(&lv),
        cash.balance(&f.third),
    );
    sac.set_authorized(&f.third, &false);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let shares = v.balance(&f.b);
    let position = m.position(&f.a);
    let before = (v.available_cash(), v.total_assets(), v.accruedFees());
    assert!(m.try_repay(&f.a, &f.a).is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(m.position(&f.a), position);
    assert_eq!((v.position_due(&f.a), v.outstanding()), (9090, 9090));
    assert_eq!((cv.allocation(&market), cv.recorded_free()), (10000, 0));
    assert_eq!(cash.balance(&f.a), payer_before);
    assert_eq!(cash.balance(&lv), lv_before);
    assert_eq!(cash.balance(&f.third), third_before);
    assert_eq!(
        (v.available_cash(), v.total_assets(), v.accruedFees()),
        before
    );
    assert_eq!(v.balance(&f.b), shares);

    sac.set_authorized(&f.third, &true);
    assert_eq!(m.repay(&f.a, &f.a), 9090);
    let events = f.e.events().all().filter_by_contract(&f.engine);
    assert_eq!(events.events().len(), 3);
    assert_eq!(
        events.events().last().unwrap(),
        &radius_repo_market::FeePaid {
            market: market.clone(),
            recipient: f.third.clone(),
            amount: 9
        }
        .to_xdr(&f.e, &f.engine)
    );
    assert!(m.position(&f.a).is_none());
    assert_eq!(v.position_due(&f.a), 0);
    assert_eq!(cv.allocation(&market), 0);
    assert_eq!(cash.balance(&f.a), payer_before - 9090);
    assert_eq!(cash.balance(&lv), lv_before + 9090 - 9);
    assert_eq!(v.available_cash(), lv_before + 9090 - 9);
    assert_eq!(v.total_assets(), lv_before + 9090 - 9);
    assert!(m.try_repay(&f.a, &f.a).is_err());
    assert_eq!(cash.balance(&f.third), third_before + 9);
    let lender_max = v.max_withdraw(&f.b);
    assert!(lender_max <= v.available_cash() && lender_max >= v.available_cash() - 1);
}

// [후속 실패 원자성] 상환 뒤 같은 배치의 출금이 실패하면 수수료·상환·종료 이벤트까지 취소한다.
#[test]
fn later_batch_failure_restores_fee_and_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    let (market, lv) = f.create(&terms);
    let m = f.market_at(&market);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = (
        cash.balance(&f.a),
        cash.balance(&lv),
        cash.balance(&f.third),
    );
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(market.clone()), Withdraw(market.clone(), 10001)]
        )
        .is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&lv),
            cash.balance(&f.third)
        ),
        before
    );
    assert_eq!(m.position(&f.a).unwrap().due, 9090);
    assert_eq!(
        CollateralClient::new(&f.e, &f.cv).allocation(&market),
        10000
    );
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    assert_eq!(v.position_due(&f.a), 9090);
    // Market 승인 없이는 수수료 지급을 호출할 수 없다.
    f.e.mock_auths(&[]);
    assert!(v.try_pay_fee(&market, &f.third, &9).is_err());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&lv),
            cash.balance(&f.third)
        ),
        before
    );
}

// #69 · Testnet 원장 6375140의 차입 조건을 현재 WASM과 로컬 테스트 SAC로 재현함
// 마켓을 만들고 70초 뒤에 차입했으므로 실제 이자 기간은 86,330초임
#[test]
fn testnet_terms_replayed_locally_at_exact_maturity() {
    use radius_collateral_vault::CollateralVaultClient;
    use radius_lending_vault::LendingVaultClient;
    use radius_repo_types::{Error, LendingPolicy};

    const UNIT: i128 = 10_000_000;
    const DEPOSIT: i128 = 100 * UNIT;
    const PRINCIPAL: i128 = 80 * UNIT;
    const OPENED: u64 = 1_797_899_357;
    const MATURITY: u64 = 1_797_985_687;
    // Testnet 개설 시 기록한 P2. ACT/360 단리 이자를 최소 단위로 올림한 값임
    const DUE: i128 = 800_266_451;

    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.maturity = MATURITY;
    terms.grace_period = 600;
    terms.borrow_window = DAY - terms.grace_period;
    terms.apr = 1_200;
    f.e.ledger().set_timestamp(MATURITY - DAY);
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config).set_lending_asset(
        &f.cash,
        &LendingPolicy {
            min_debt: UNIT / 10,
            day_count_basis: 360,
        },
    );
    let (market, lv) = f.create(&terms);
    let m = f.market_at(&market);
    let lender = LendingVaultClient::new(&f.e, &lv);
    let vault = CollateralVaultClient::new(&f.e, &f.cv);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cash = token::Client::new(&f.e, &f.cash);
    let collateral = token::Client::new(&f.e, &f.coll);
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &DEPOSIT);
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.mint(&f.b, &DEPOSIT);
    issuer.mint(&f.a, &UNIT); // 이자를 낼 수 있도록 차입자 현금을 미리 준비함
    let initial_collateral = collateral.balance(&f.a);
    let initial_cash = cash.balance(&f.a);
    let shares = lender.deposit(&DEPOSIT, &f.b, &f.b, &f.b);

    f.e.ledger().set_timestamp(OPENED);
    router.open(&f.a, &market, &DEPOSIT, &DEPOSIT, &PRINCIPAL, &MATURITY);
    let position = m.position(&f.a).unwrap();
    assert_eq!(position.opened, OPENED);
    assert_eq!(position.due, DUE);
    assert_eq!(cash.balance(&f.a), initial_cash + PRINCIPAL);
    assert_eq!(collateral.balance(&f.a), initial_collateral - DEPOSIT);

    // 만기 1초 전 상환 거절 시 현금, 채무, 담보 할당이 유지됨
    f.e.ledger().set_timestamp(MATURITY - 1);
    assert!(!m.isMatured());
    assert_eq!(m.try_repay(&f.a, &f.a), Err(Ok(Error::NotMatured.into())));
    assert_eq!(m.position(&f.a), Some(position));
    assert_eq!(cash.balance(&f.a), initial_cash + PRINCIPAL);
    assert_eq!(cash.balance(&lv), DEPOSIT - PRINCIPAL);
    assert_eq!(vault.allocation(&market), DEPOSIT);

    // 만기 도달만으로 상환되지 않음. 전액 수납 후 잠금이 풀리고 별도 인출이 가능함
    f.e.ledger().set_timestamp(MATURITY);
    assert!(m.isMatured());
    assert_eq!(m.debtOf(&f.a), DUE);
    assert_eq!(m.repay(&f.a, &f.a), DUE);
    assert!(m.position(&f.a).is_none());
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(lender.outstanding(), 0);
    assert_eq!(cash.balance(&f.a), initial_cash + PRINCIPAL - DUE);
    assert_eq!(vault.allocation(&market), 0);
    assert_eq!(vault.unencumbered(), DEPOSIT);
    router.withdraw(&f.a, &market, &DEPOSIT);
    assert_eq!(collateral.balance(&f.a), initial_collateral);
    assert_eq!(collateral.balance(&f.cv), 0);

    // 마지막 환매로 이자를 포함한 장부 현금을 모두 정산함
    let before = cash.balance(&f.b);
    let redeemed = lender.redeem(&shares, &f.b, &f.b, &f.b);
    assert_eq!(redeemed, DEPOSIT + DUE - PRINCIPAL);
    assert_eq!(cash.balance(&f.b), before + redeemed);
    assert_eq!(lender.total_supply(), 0);
    assert_eq!((cash.balance(&lv), lender.available_cash()), (0, 0));
    assert_eq!(m.try_repay(&f.a, &f.a), Err(Ok(Error::NoDebt.into())));
}

// 생성 때는 현금을 받을 수 있던 수령자가 이후 발행자 승인을 잃은 경우를 재현함.
// 처음부터 받을 수 없는 수령자는 Factory가 마켓 생성 단계에서 거부함.
// 정책 변경은 이미 생성된 마켓을 구제하지 못하며, 같은 엔진의 다른 마켓은 독립적으로 정산함.
#[test]
fn revoked_fee_recipient_blocks_only_the_market_with_that_recipient() {
    use radius_repo_router::BatchAction::Repay;

    let f = F::wasm();
    f.open();
    let recipient = f.third.clone();
    let cash = token::Client::new(&f.e, &f.cash);
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_fee(&1000, &Some(recipient.clone()));
    let terms = f.market().config().params;
    let (id, lv) = f.create(&terms);
    let market = f.market_at(&id);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    v.deposit(&20000, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    router.open(&f.a, &id, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&recipient, &false);
    assert!(cash.try_transfer(&f.a, &recipient, &1).is_err());
    let before = (cash.balance(&f.a), cash.balance(&lv), v.available_cash());
    assert!(market.try_repay(&f.a, &f.a).is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(
        (cash.balance(&f.a), cash.balance(&lv), v.available_cash()),
        before
    );
    assert_eq!((cv.allocation(&id), cv.allocation(&f.m)), (10000, 10000));

    pc.set_fee(&0, &None);
    assert_eq!(
        market.config().protocol_policy.fee_recipient,
        Some(recipient)
    );
    assert!(market.try_repay(&f.a, &f.a).is_err());
    // 같은 거래로 묶으면 첫 마켓의 상환도 취소됨. 별도 거래로 제출하면 정상 마켓은 상환 가능함
    let both = soroban_sdk::vec![&f.e, Repay(f.m.clone()), Repay(id.clone())];
    let other_cash = cash.balance(&f.lv);
    assert!(router.try_batch(&f.a, &both).is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(cash.balance(&f.a), before.0);
    assert_eq!(cash.balance(&f.lv), other_cash);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!((cv.allocation(&id), cv.allocation(&f.m)), (10000, 10000));
    router.batch(&f.a, &soroban_sdk::vec![&f.e, Repay(f.m.clone())]);
    assert_eq!(cash.balance(&f.lv), other_cash + 9090);
    assert_eq!((cv.allocation(&id), cv.allocation(&f.m)), (10000, 0));
    assert_eq!(market.position(&f.a).unwrap().due, 9090);
    assert_eq!(v.position_due(&f.a), 9090);
}
