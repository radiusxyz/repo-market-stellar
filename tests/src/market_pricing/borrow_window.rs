//! #79. 실제 Factory·Registry·Router·Market WASM으로 차입 마감과 상환 개시를 구분함
use super::*;
use radius_repo_router::BatchAction;
use radius_repo_types::{Error, MarketRequest};

#[test]
fn base_window_requires_a_positive_duration_and_room_for_grace() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let now = f.e.ledger().timestamp();
    let mut req = MarketRequest::from(&f.market().config().params);
    req.grace_period = 600;
    for (term, window) in [(599, 1), (600, 1), (601, 0), (601, 2), (700, u64::MAX)] {
        req.maturity = now + term;
        req.borrow_window = window;
        assert_eq!(
            factory.try_create_market(&req),
            Err(Ok(Error::InvalidConfig.into()))
        );
    }
    for (term, window) in [(601, 1), (700, 1), (700, 100)] {
        req.maturity = now + term;
        req.borrow_window = window;
        let (id, _) = factory.create_market(&req);
        let c = f.market_at(&id).config();
        assert_eq!(c.params.borrow_window, window);
        assert_eq!(c.borrow_closes_at, now + window);
    }
}

#[test]
fn later_repledges_inherit_duration_and_cap_their_own_cutoff() {
    let f = F::wasm();
    let e = &f.e;
    let start = e.ledger().timestamp();
    let factory = MarketFactoryClient::new(e, &f.factory);
    let a = f.market().config();
    assert_eq!(a.borrow_closes_at, start + 20 * DAY);
    let mut req = MarketRequest::from(&a.params);
    e.ledger().set_timestamp(start + 4 * DAY);
    // ID와 마감은 재요청 시각이나 첫 차입 시각에 따라 바뀌지 않음
    assert_eq!(
        factory.try_create_market(&req),
        Err(Ok(Error::AlreadyCreated.into()))
    );
    req.collateral_market = Some(f.m.clone());
    req.collateral = f.lv.clone();
    req.borrow_ltv = 8800;
    req.liquidation_ltv = 0;
    req.grace_period = 0;
    assert_eq!(
        factory.try_create_market(&req),
        Err(Ok(Error::InvalidConfig.into()))
    );
    req.borrow_window = 0;
    let (b, lv) = factory.create_market(&req);
    let cfg = f.market_at(&b).config();
    assert_eq!(cfg.params.borrow_window, 20 * DAY);
    assert_eq!(cfg.borrow_closes_at, start + 24 * DAY);

    e.ledger().set_timestamp(start + 14 * DAY);
    req.collateral_market = Some(b);
    req.collateral = lv;
    req.borrow_ltv = 8400;
    let (c, _) = factory.create_market(&req);
    let upper = f.market_at(&c).config();
    assert_eq!(upper.params.borrow_window, 20 * DAY);
    assert_eq!(upper.borrow_closes_at, start + 29 * DAY);
    assert_eq!(f.market().config(), a);
    e.ledger().set_timestamp(upper.borrow_closes_at);
    req.apr += 1;
    assert_eq!(
        factory.try_create_market(&req),
        Err(Ok(Error::InvalidConfig.into()))
    );
}

// 최초·추가 차입을 단일 호출과 예치→잠금→차입 배치 양쪽에서 검사함
fn draws(batch: bool, additional: bool) {
    for offset in [-1, 0, 1] {
        let f = F::wasm();
        let e = &f.e;
        let m = f.market();
        let cfg = m.config();
        let maturity = cfg.params.maturity;
        let r = RepoRouterClient::new(e, &f.router);
        if additional {
            f.open();
        }
        e.ledger()
            .set_timestamp(cfg.borrow_closes_at.checked_add_signed(offset).unwrap());
        let cash = token::Client::new(e, &f.cash);
        let collateral = token::Client::new(e, &f.coll);
        let cv = CollateralClient::new(e, &f.cv);
        let lv = LendingClient::new(e, &f.lv);
        let snapshot = || {
            (
                cash.balance(&f.a),
                cash.balance(&f.lv),
                collateral.balance(&f.a),
                collateral.balance(&f.cv),
                cv.allocation(&f.m),
                m.borrower(),
                m.position(&f.a),
                m.debtOf(&f.a),
                lv.available_cash(),
                lv.outstanding(),
            )
        };
        let before = snapshot();
        let result = if batch {
            r.try_batch(
                &f.a,
                &soroban_sdk::vec![
                    e,
                    BatchAction::Deposit(f.m.clone(), 10_000),
                    BatchAction::Lock(f.m.clone(), 10_000),
                    BatchAction::Open(f.m.clone(), 5_000, maturity)
                ],
            )
        } else {
            r.try_open(&f.a, &f.m, &10_000, &10_000, &5_000, &maturity)
        };
        if offset < 0 {
            assert_eq!(result, Ok(Ok(())));
            assert_eq!(cash.balance(&f.a), before.0 + 5_000);
            assert_eq!(cv.allocation(&f.m), before.4 + 10_000);
            assert_eq!(
                m.position(&f.a).unwrap().principal,
                if additional { 14_000 } else { 5_000 }
            );
        } else {
            assert_eq!(result, Err(Ok(Error::BorrowWindowClosed.into())));
            assert_eq!(snapshot(), before);
        }
    }
}

#[test]
fn first_draw_cutoff() {
    draws(false, false);
}
#[test]
fn additional_draw_cutoff() {
    draws(false, true);
}
#[test]
fn batch_first_draw_cutoff() {
    draws(true, false);
}
#[test]
fn batch_additional_draw_cutoff() {
    draws(true, true);
}

#[test]
fn cutoff_keeps_top_up_open_and_third_party_repayment_waits_for_maturity() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    let cfg = m.config();
    let due = m.position(&f.a).unwrap().due;
    let cv = CollateralClient::new(&f.e, &f.cv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    f.e.ledger().set_timestamp(cfg.borrow_closes_at);
    assert_eq!(
        r.try_open(&f.a, &f.m, &0, &0, &1, &cfg.params.maturity),
        Err(Ok(Error::BorrowWindowClosed.into()))
    );
    r.top_up(&f.a, &f.m, &100, &100);
    for at in [cfg.borrow_closes_at, cfg.params.maturity - 1] {
        f.e.ledger().set_timestamp(at);
        assert_eq!(
            m.try_repay(&f.a, &f.third),
            Err(Ok(Error::NotMatured.into()))
        );
        assert_eq!(cv.allocation(&f.m), 10_100);
        assert_eq!(m.position(&f.a).unwrap().due, due);
    }
    f.e.ledger().set_timestamp(cfg.params.maturity);
    assert_eq!(m.repay(&f.a, &f.third), due);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(m.debtOf(&f.a), 0);
}
