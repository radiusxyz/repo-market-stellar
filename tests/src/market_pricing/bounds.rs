//! #119 · 최신 관측값의 크기를 검사함. 일시적인 가격 오류로 부채나 담보가 바뀌면 안 됨
use super::shared_feed::shared_market_for;
use super::*;
use integration_price::IntegrationPriceClient;
use radius_lending_vault::LendingVaultClient;
use radius_price_adapter::{Error::PriceOutOfBounds, OracleAsset, PriceData};
use radius_repo_types::{LiquidationRequest, Trigger};
use soroban_sdk::Symbol;

const USD: i128 = 10_000_000;

fn request(holder: &Address, payer: &Address) -> LiquidationRequest {
    LiquidationRequest {
        holder: holder.clone(),
        liquidator: payer.clone(),
        recipient: payer.clone(),
        max_cash: 100_000,
        max_shares: 0,
        min_seized: 0,
    }
}

// 양쪽 경계와 그 직전·직후를 7자리 최소 단위로 비교함. 환산 방향과 무관하게 같은 검사를 적용함
#[test]
fn inclusive_valuation_bounds_on_both_legs_and_both_cash_codes() {
    let f = F::managed_nav();
    let e = &f.e;
    let (id, _, feed, other) = shared_market_for(&f, "USDC");
    let price = IntegrationPriceClient::new(e, &feed);
    let adapter = PriceAdapterClient::new(e, &f.market_at(&id).config().params.adapter);
    for (code, cash, lo) in [
        ("", &f.cash, 8_000_000),
        ("USDC", &f.cash, 9_800_000),
        ("USDM1", &other, 9_800_000),
    ] {
        let set = |value| {
            if code.is_empty() {
                price.set_price(&value)
            } else {
                price.set_cash_price(&Symbol::new(e, code), &value)
            }
        };
        let hi = 10_200_000;
        for p in [lo - 1, lo, lo + 1, hi - 1, hi, hi + 1] {
            set(p);
            if (lo..=hi).contains(&p) {
                let ratio = if code.is_empty() { (p, USD) } else { (USD, p) };
                assert_eq!(adapter.base_ratio(&f.coll, cash), ratio);
                assert_eq!(adapter.quote(&f.coll, cash, &ratio.1), ratio.0);
                assert_eq!(adapter.amount_for_value(&f.coll, cash, &ratio.0), ratio.1);
            } else {
                assert_eq!(
                    adapter.try_base_ratio(&f.coll, cash),
                    Err(Ok(PriceOutOfBounds.into()))
                );
                assert_eq!(
                    adapter.try_quote(&f.coll, cash, &USD),
                    Err(Ok(PriceOutOfBounds.into()))
                );
                assert_eq!(
                    adapter.try_amount_for_value(&f.coll, cash, &USD),
                    Err(Ok(PriceOutOfBounds.into()))
                );
            }
        }
        set(USD);
    }
}

#[test]
fn nav_ceiling_applies_to_deposit_mint_and_draw_and_recovers() {
    let f = F::managed_nav();
    let e = &f.e;
    let (id, vault, feed, _) = shared_market_for(&f, "USDC");
    let price = IntegrationPriceClient::new(e, &feed);
    let m = f.market_at(&id);
    let lv = LendingVaultClient::new(e, &vault);
    let router = RepoRouterClient::new(e, &f.router);
    let maturity = m.config().params.maturity;
    let state = || {
        (
            lv.total_supply(),
            lv.available_cash(),
            m.position(&f.a),
            CollateralClient::new(e, &f.cv).allocation(&id),
        )
    };
    let before = state();
    for p in [9_499_999, 10_200_001, 1_000_000_000] {
        price.set_price(&p);
        assert!(!m.navAboveFloor());
        assert_eq!((lv.max_deposit(&f.b), lv.max_mint(&f.b)), (0, 0));
        assert!(lv.try_deposit(&100, &f.b, &f.b, &f.b).is_err());
        assert!(lv.try_mint(&SHARE_SCALE, &f.b, &f.b, &f.b).is_err());
        assert_eq!(
            router.try_open(&f.a, &id, &100, &100, &10, &maturity),
            Err(Ok(radius_repo_types::Error::NavUnavailable.into()))
        );
        assert_eq!(state(), before);
    }
    for p in [9_500_000, 9_500_001, 10_199_999, 10_200_000] {
        price.set_price(&p);
        assert!(m.navAboveFloor());
        lv.deposit(&10, &f.b, &f.b, &f.b);
        lv.mint(&SHARE_SCALE, &f.b, &f.b, &f.b);
        router.open(&f.a, &id, &100, &100, &10, &maturity);
    }
}

// NAV 정상 상태에서 현금 평가만 실패하는 경우도 확인함. 정상 가격 복원 뒤 실제 청산까지 실행함
#[test]
fn cash_bounds_block_draw_and_margin_execution_without_mutation() {
    for code in ["USDC", "USDM1"] {
        let f = F::managed_nav();
        let e = &f.e;
        let (id, vault, feed, _) = shared_market_for(&f, code);
        let price = IntegrationPriceClient::new(e, &feed);
        let cash_code = Symbol::new(e, code);
        let m = f.market_at(&id);
        let router = RepoRouterClient::new(e, &f.router);
        let cash = token::Client::new(e, &f.cash);
        let coll = token::Client::new(e, &f.coll);
        let lv = LendingVaultClient::new(e, &vault);
        let req = request(&f.a, &f.third);
        let snapshot = || {
            (
                m.position(&f.a),
                lv.outstanding(),
                CollateralClient::new(e, &f.cv).allocation(&id),
                cash.balance(&f.a),
                cash.balance(&vault),
                cash.balance(&f.third),
                coll.balance(&f.a),
                coll.balance(&f.cv),
                coll.balance(&f.third),
            )
        };
        let initial = snapshot();
        price.set_price(&8_300_000);
        let quote = ready_quote(router.liquidation_precheck(&id, &req));
        assert_eq!(quote.trigger, Trigger::Margin);
        for p in [9_799_999, 10_200_001] {
            price.set_price(&USD);
            price.set_cash_price(&cash_code, &p);
            assert!(m.navAboveFloor());
            assert!(m.try_position_health(&f.a).is_err());
            assert!(router
                .try_open(&f.a, &id, &100, &100, &10, &m.config().params.maturity)
                .is_err());
            price.set_price(&8_300_000);
            assert_eq!(
                router.liquidation_precheck(&id, &req),
                LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
            );
            assert!(router.try_liquidate(&id, &req).is_err());
            assert_eq!(snapshot(), initial);
        }
        price.set_cash_price(&cash_code, &USD);
        assert_eq!(router.liquidate(&id, &req), quote);
    }
}

fn observe(f: &F, coll: i128, cash: i128) {
    let feed = MockFeedClient::new(&f.e, &feed_of(f));
    for (asset, price) in [(&f.coll, coll), (&f.cash, cash)] {
        feed.set(
            &OracleAsset::Stellar(asset.clone()),
            &Some(PriceData {
                price,
                timestamp: f.e.ledger().timestamp(),
            }),
        );
    }
}

// 독립 NAV는 정상으로 유지함. 8자리 모의 평가 피드에서만 범위를 벗어난 경우 첫 개설도 전부 원복함
#[test]
fn valuation_rejection_rolls_back_first_draw_and_seizure() {
    let f = F::oracle();
    let e = &f.e;
    let router = RepoRouterClient::new(e, &f.router);
    let m = f.market();
    let cash = token::Client::new(e, &f.cash);
    let coll = token::Client::new(e, &f.coll);
    let state = || {
        (
            m.borrower(),
            m.position(&f.a),
            LendingClient::new(e, &f.lv).outstanding(),
            CollateralClient::new(e, &f.cv).allocation(&f.m),
            cash.balance(&f.a),
            cash.balance(&f.lv),
            cash.balance(&f.third),
            coll.balance(&f.a),
            coll.balance(&f.cv),
            coll.balance(&f.third),
        )
    };
    let before = state();
    for (c, u) in [(20_000_000_000, 100_000_000), (200_000_000, 49_999_999)] {
        observe(&f, c, u);
        assert!(m.navAboveFloor());
        assert!(router
            .try_open(
                &f.a,
                &f.m,
                &10000,
                &10000,
                &9000,
                &m.config().params.maturity
            )
            .is_err());
        assert_eq!(state(), before);
    }
    observe(&f, 200_000_000, 100_000_000);
    f.open();
    let opened = state();
    observe(&f, 49_999_999, 100_000_000);
    let req = request(&f.a, &f.third);
    assert_eq!(
        router.liquidation_precheck(&f.m, &req),
        LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
    );
    assert!(router.try_liquidate(&f.m, &req).is_err());
    assert_eq!(state(), opened);
}

// 만기 유예가 끝나도 담보 압류량을 임의로 정하지 않음. 같은 시각에 가격이 복원되면 재시도 가능함
#[test]
fn maturity_waits_for_valid_seizure_price_but_repayment_never_needs_it() {
    for (recover, invalid_cash) in [(false, false), (false, true), (true, false)] {
        let f = F::managed_nav();
        let e = &f.e;
        let (id, vault, feed, _) = shared_market_for(&f, "USDC");
        let price = IntegrationPriceClient::new(e, &feed);
        let m = f.market_at(&id);
        let router = RepoRouterClient::new(e, &f.router);
        let lv = LendingVaultClient::new(e, &vault);
        let cv = CollateralClient::new(e, &f.cv);
        let req = request(&f.a, &f.b);
        let code = Symbol::new(e, "USDC");
        let due = m.position(&f.a).unwrap().due;
        e.ledger().set_timestamp(m.liquidation_opens_at());
        let snapshot = || {
            (
                m.position(&f.a),
                cv.allocation(&id),
                lv.outstanding(),
                lv.available_cash(),
            )
        };
        let before = snapshot();
        for (coll, cash) in [(10_200_001, USD), (USD, 9_799_999), (7_999_999, USD)] {
            price.set_price(&coll);
            price.set_cash_price(&code, &cash);
            assert_eq!(
                router.liquidation_precheck(&id, &req),
                LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
            );
            assert!(router.try_liquidate(&id, &req).is_err());
            assert_eq!(snapshot(), before);
        }
        if recover {
            price.set_price(&USD);
            let q = ready_quote(router.liquidation_precheck(&id, &req));
            assert_eq!(q.trigger, Trigger::Maturity);
            assert!(q.seized > 0);
            assert_eq!(router.liquidate(&id, &req), q);
        } else {
            if invalid_cash {
                price.set_price(&USD);
                price.set_cash_price(&code, &9_799_999);
            }
            assert!(m.try_position_health(&f.a).is_err());
            assert_eq!(m.repay(&f.a, &f.a), due);
        }
        assert_eq!(
            (m.position(&f.a), cv.allocation(&id), lv.outstanding()),
            (None, 0, 0)
        );
    }
}

// A의 담보 가격 오류는 미상환 지분을 담보로 한 B·C에 전파됨. 각 단계에서 첫 차입과 추가 차입을 확인함
#[test]
fn lower_price_error_propagates_to_two_and_three_levels_but_cash_only_exit_works() {
    let f = F::oracle();
    f.open();
    let e = &f.e;
    let router = RepoRouterClient::new(e, &f.router);
    let fourth = Address::generate(e);
    let issuer = token::StellarAssetClient::new(e, &f.cash);
    issuer.set_authorized(&fourth, &true);
    issuer.mint(&fourth, &20_000);
    let mut terms = f.market().config().params;
    terms.borrow_window = 0;
    terms.grace_period = 0;
    let mut lower = f.m.clone();
    let mut shares = f.lv.clone();
    let pledged = 10_000 * SHARE_SCALE;
    for (holder, lender, ltv, draw) in [
        (&f.b, &f.third, 9100, 8900),
        (&f.third, &fourth, 9000, 8000),
    ] {
        terms.lender = lender.clone();
        terms.collateral = shares.clone();
        terms.collateral_market = Some(lower.clone());
        terms.borrow_ltv = ltv;
        let (market, vault) = f.create(&terms);
        let lv = LendingClient::new(e, &vault);
        lv.deposit(&20_000, lender, lender, lender);
        let cv_id = f.share_vault(holder, &shares);
        let cv = CollateralClient::new(e, &cv_id);
        let m = f.market_at(&market);
        let cash = token::Client::new(e, &f.cash);
        let share = token::Client::new(e, &shares);
        let snapshot = || {
            (
                m.borrower(),
                m.position(holder),
                lv.outstanding(),
                cv.allocation(&market),
                share.balance(holder),
                share.balance(&cv_id),
                cash.balance(&vault),
                cash.balance(holder),
            )
        };
        let before = snapshot();
        observe(&f, 49_999_999, 100_000_000);
        assert!(m.navAboveFloor());
        assert!(router
            .try_open(holder, &market, &pledged, &pledged, &draw, &terms.maturity)
            .is_err());
        assert_eq!(snapshot(), before);
        observe(&f, 200_000_000, 100_000_000);
        router.open(holder, &market, &pledged, &pledged, &draw, &terms.maturity);
        let active = snapshot();
        let req = request(holder, lender);
        for (coll, usd) in [
            (49_999_999, 100_000_000),
            (200_000_001, 100_000_000),
            (200_000_000, 49_999_999),
        ] {
            observe(&f, coll, usd);
            assert!(m.try_position_health(holder).is_err());
            assert!(router
                .try_open(holder, &market, &0, &0, &1, &terms.maturity)
                .is_err());
            assert_eq!(
                router.liquidation_precheck(&market, &req),
                LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
            );
            assert!(router.try_liquidate(&market, &req).is_err());
            assert_eq!(snapshot(), active);
        }
        observe(&f, 200_000_000, 100_000_000);
        assert!(m.position_health(holder).below_borrow_limit);
        router.open(holder, &market, &0, &0, &1, &terms.maturity);
        lower = market;
        shares = vault;
    }
    // C의 만기 미상환은 하위 볼트 현금만으로 전액 충당 가능함. A·B 채무를 그대로 유지함
    let third = f.market_at(&lower);
    let second = f.market_at(terms.collateral_market.as_ref().unwrap());
    e.ledger().set_timestamp(third.liquidation_opens_at());
    observe(&f, 49_999_999, 100_000_000);
    assert!(third.try_position_health(&f.third).is_err());
    let loans = || (f.market().position(&f.a), second.position(&f.b));
    let before = loans();
    let req = request(&f.third, &fourth);
    let preview = router.liquidation_precheck(&lower, &req);
    assert_eq!(loans(), before);
    let q = router.liquidate(&lower, &req);
    assert_eq!(preview, LiquidationPreview::Ready(q.clone()));
    assert_eq!(q.trigger, Trigger::Maturity);
    assert_eq!((q.lower_cash, q.cash, q.seized), (q.due, 0, 0));
    assert!(third.position(&f.third).is_none());
    assert_eq!(loans(), before);
    assert_eq!(second.repay(&f.b, &f.b), before.1.unwrap().due);
    assert_eq!(f.market().repay(&f.a, &f.a), before.0.unwrap().due);
}

// #86 · 다른 조건은 모두 청산 가능하게 유지하고, 담보와 현금 중 한쪽의 관측값만 손상시킴
#[test]
fn invalid_observations_reject_margin_execution_until_repaired() {
    let f = F::oracle();
    f.open();
    let e = &f.e;
    let router = RepoRouterClient::new(e, &f.router);
    let req = request(&f.a, &f.third);
    let feed = feed_of(&f);
    let source = MockFeedClient::new(e, &feed);
    let now = e.ledger().timestamp();
    let data = |price, timestamp| Some(PriceData { price, timestamp });
    observe(&f, 90_000_000, 100_000_000);
    let quote = ready_quote(router.liquidation_precheck(&f.m, &req));
    assert_eq!(quote.trigger, Trigger::Margin);
    let before = snapshot::snapshot(&f);
    let check = || {
        assert!(f.market().try_position_health(&f.a).is_err());
        assert_eq!(
            router.liquidation_precheck(&f.m, &req),
            LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
        );
        assert_eq!(snapshot::snapshot(&f), before);
        assert!(router.try_liquidate(&f.m, &req).is_err());
        assert_eq!(snapshot::snapshot(&f), before);
    };
    for (asset, price) in [(&f.coll, 90_000_000), (&f.cash, 100_000_000)] {
        let key = OracleAsset::Stellar(asset.clone());
        for bad in [
            None,
            data(0, now),
            data(-1, now),
            data(price, 0),
            data(price, now + 1),
            data(price, now - 301),
            data(49_999_999, now),
            data(200_000_001, now),
        ] {
            source.set(&key, &bad);
            check();
        }
        // 없는 값과 구분하기 위해 PriceData로 읽을 수 없는 원장 항목을 주입함
        e.as_contract(&feed, || e.storage().persistent().set(&key, &false));
        check();
        source.set(&key, &data(price, now));
        assert_eq!(ready_quote(router.liquidation_precheck(&f.m, &req)), quote);
    }
    let usd = OracleAsset::Other(Symbol::new(e, "USD"));
    source.metadata(&usd, &7);
    check();
    source.metadata(&usd, &8);
    assert_eq!(router.liquidate(&f.m, &req), quote);
    assert_eq!(LendingClient::new(e, &f.lv).outstanding(), 0);
    assert_eq!(CollateralClient::new(e, &f.cv).allocation(&f.m), 0);
    assert!(router.try_liquidate(&f.m, &req).is_err());
}
