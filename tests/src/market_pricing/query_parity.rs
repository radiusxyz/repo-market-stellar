//! #84 · 공개 목록, 실제 실행, 만기 후 미상환 장부를 같은 원장 시각에서 대조함
//! USDC·WTGXX 역할의 로컬 7자리 SAC, 13자리 대여 지분, 1:1 고정 가격을 사용함
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_market_registry::MarketRegistryClient;
use radius_repo_types::{Error, LiquidationRequest, Trigger};

const UNIT: i128 = 10_000_000;
const SUPPLY: i128 = 1_000 * UNIT;
const DRAW: i128 = 800 * UNIT;
const DUE: i128 = 808 * UNIT;

fn funded() -> F {
    let f = F::wasm();
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    // 기본 테스트 마켓의 기존 공급분을 포함해 정확히 1,000 USDC로 맞춤
    let extra = SUPPLY - lv.available_cash();
    issuer.mint(&f.b, &extra);
    issuer.mint(&f.third, &DUE);
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &SUPPLY);
    lv.deposit(&extra, &f.b, &f.b, &f.b);
    assert_eq!(lv.total_supply(), SUPPLY * SHARE_SCALE);
    f
}

// 앱의 공개 제안 필터와 대조할 실제 조회값. 마켓 등록 여부와 개인별 차입 자격은 별도임
fn offer(f: &F) -> bool {
    let m = f.market();
    let cfg = m.config();
    let now = f.e.ledger().timestamp();
    let cash = LendingClient::new(&f.e, &f.lv).available_cash();
    let open = cfg.params.designated_borrower.is_none()
        && now < cfg.borrow_closes_at
        && !m.isMatured()
        && m.borrower().is_none()
        && cash >= cfg.min_debt
        && cash > 0;
    std::println!(
        "offer now={} close={} maturity={} cash={} min={} assigned={} open={}",
        now,
        cfg.borrow_closes_at,
        cfg.params.maturity,
        cash,
        cfg.min_debt,
        m.borrower().is_some(),
        open
    );
    open
}

#[test]
fn unassigned_public_offer_matches_first_draw_at_cutoff() {
    for offset in [-1, 0, 1] {
        let f = funded();
        let e = &f.e;
        let m = f.market();
        let cfg = m.config();
        let registry = MarketFactoryClient::new(e, &f.factory).market_registry();
        let list = MarketRegistryClient::new(e, &registry);
        let r = RepoRouterClient::new(e, &f.router);
        let cv = CollateralClient::new(e, &f.cv);
        e.ledger()
            .set_timestamp(cfg.borrow_closes_at.checked_add_signed(offset).unwrap());
        assert_eq!(list.markets_slice(&0, &6).get(0), Some(f.m.clone()));
        assert!(!m.isMatured());
        let visible = offer(&f);
        assert_eq!(visible, offset < 0);
        let result = r.try_open(&f.a, &f.m, &SUPPLY, &SUPPLY, &DRAW, &cfg.params.maturity);
        assert_eq!(result.is_ok(), visible);
        if !visible {
            assert_eq!(result, Err(Ok(Error::BorrowWindowClosed.into())));
            assert!(m.borrower().is_none());
            assert_eq!(cv.allocation(&f.m), 0);
            assert_eq!(token::Client::new(e, &f.cash).balance(&f.lv), SUPPLY);
            assert_eq!(token::Client::new(e, &f.coll).balance(&f.cv), 0);
        }
        // 마감되거나 최초 차입자가 정해지면 공개 목록에서만 빠짐
        assert!(!offer(&f));
        assert_eq!(list.market_count(), 1);
    }
}

#[test]
fn assigned_market_keeps_additional_draw_and_uses_the_same_vault() {
    let f = funded();
    let m = f.market();
    let cfg = m.config();
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let predicted = vf.vault_address(&f.a, &f.coll);
    assert_eq!(vf.vault_of(&f.a, &f.coll), Some(predicted.clone()));
    let cv = CollateralClient::new(&f.e, &predicted);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let t = cfg.params.maturity;
    assert!(offer(&f));
    r.open(&f.a, &f.m, &SUPPLY, &SUPPLY, &DRAW, &t);
    assert_eq!(m.position(&f.a).unwrap().due, DUE);
    assert_eq!(cv.allocation(&f.m), SUPPLY);
    assert_eq!(m.borrower(), Some(f.a.clone()));
    f.e.ledger().set_timestamp(t - 15 * DAY);
    assert!(!offer(&f));
    r.open(&f.a, &f.m, &0, &0, &(100 * UNIT), &t);
    // 최초 800 × 12% × 30/360 + 추가 100 × 12% × 15/360 = 8.5
    let due = 908 * UNIT + UNIT / 2;
    assert_eq!(m.position(&f.a).unwrap().due, due);
    assert_eq!(m.debtOf(&f.a), 904 * UNIT);
    assert_eq!(cv.allocation(&f.m), SUPPLY);
    assert_eq!(vf.vault_of(&f.a, &f.coll), Some(predicted));
    f.e.ledger().set_timestamp(cfg.borrow_closes_at);
    assert_eq!(
        r.try_open(&f.a, &f.m, &0, &0, &UNIT, &t),
        Err(Ok(Error::BorrowWindowClosed.into()))
    );
    assert_eq!(m.position(&f.a).unwrap().due, due);
    assert_eq!(LendingClient::new(&f.e, &f.lv).available_cash(), 100 * UNIT);
}

#[test]
fn registry_and_engine_agree_on_each_parent_and_depth() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry = MarketRegistryClient::new(&f.e, &factory.market_registry());
    let mut terms = f.market().config().params;
    let (mut id, mut vault) = (f.m.clone(), f.lv.clone());
    for depth in 1..=3 {
        let record = registry.record(&id).unwrap();
        let cfg = f.market_at(&id).config();
        assert_eq!(record.info.depth, depth);
        assert_eq!(cfg.depth, depth);
        assert_eq!(record.info.engine, f.engine);
        assert_eq!(record.info.lending_vault, vault);
        assert_eq!(record.info.collateral, terms.collateral);
        assert_eq!(record.collateral_market, terms.collateral_market);
        assert_eq!(cfg.params.collateral_market, record.collateral_market);
        assert_eq!(registry.share_market(&vault), Some(id.clone()));
        assert_eq!(record.info.maturity, cfg.params.maturity);
        if depth < 3 {
            terms.collateral = vault;
            terms.collateral_market = Some(id);
            terms.borrow_window = 0;
            terms.grace_period = 0;
            terms.liquidation_ltv = 0;
            terms.borrow_ltv -= 400;
            (id, vault) = f.create(&terms);
        }
    }
}

fn settle(late: bool) {
    let f = funded();
    let e = &f.e;
    let m = f.market();
    let t = m.config().params.maturity;
    let r = RepoRouterClient::new(e, &f.router);
    let cv = CollateralClient::new(e, &f.cv);
    let lv = LendingVaultClient::new(e, &f.lv);
    let cash = token::Client::new(e, &f.cash);
    let coll = token::Client::new(e, &f.coll);
    let collateral_before = coll.balance(&f.a);
    let shares = lv.total_supply();
    r.open(&f.a, &f.m, &SUPPLY, &SUPPLY, &DRAW, &t);
    let position = m.position(&f.a).unwrap();
    assert_eq!(position.due, DUE);
    e.ledger().set_timestamp(t - 1);
    assert!(!m.isMatured());
    assert_eq!(
        m.try_repay(&f.a, &f.third),
        Err(Ok(Error::NotMatured.into()))
    );
    let unpaid = || {
        assert!(m.isMatured());
        assert_eq!(m.position(&f.a).as_ref(), Some(&position));
        assert_eq!(
            (m.debtOf(&f.a), lv.outstanding(), lv.position_due(&f.a)),
            (DUE, DUE, DUE)
        );
        assert_eq!((cv.allocation(&f.m), coll.balance(&f.cv)), (SUPPLY, SUPPLY));
        assert_eq!(
            (lv.available_cash(), cash.balance(&f.lv)),
            (SUPPLY - DRAW, SUPPLY - DRAW)
        );
        assert_eq!((lv.total_supply(), lv.balance(&f.b)), (shares, shares));
    };
    e.ledger().set_timestamp(t);
    unpaid();
    if late {
        let req = LiquidationRequest {
            holder: f.a.clone(),
            liquidator: f.b.clone(),
            recipient: f.b.clone(),
            max_cash: DUE,
            max_shares: 0,
            min_seized: 0,
        };
        let start = m.liquidation_opens_at();
        let public = m.public_liquidation_opens_at();
        assert_eq!((start, public), (t + DAY, t + 2 * DAY));
        for at in [t + 1, start - 1, start, public + 1] {
            e.ledger().set_timestamp(at);
            unpaid();
            if at < start {
                assert!(matches!(
                    r.liquidation_precheck(&f.m, &req),
                    LiquidationPreview::Blocked(LiquidationBlocker::NotLiquidatable, _)
                ));
            } else {
                assert_eq!(
                    ready_quote(r.liquidation_precheck(&f.m, &req)).trigger,
                    Trigger::Maturity
                );
            }
            assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
            assert!(lv.try_redeem(&shares, &f.b, &f.b, &f.b).is_err());
            unpaid();
        }
    }
    // 청산 가능 시각이 지나도 아직 정산 전이면 제3자가 기존 P2로 전액 상환할 수 있어야 함
    let payer = cash.balance(&f.third);
    let lender = cash.balance(&f.b);
    assert_eq!(m.repay(&f.a, &f.third), DUE);
    assert_eq!(payer - cash.balance(&f.third), DUE);
    assert!(m.isMatured());
    assert_eq!(m.borrower(), Some(f.a.clone()));
    assert!(m.position(&f.a).is_none());
    assert_eq!(
        (m.debtOf(&f.a), lv.outstanding(), cv.allocation(&f.m)),
        (0, 0, 0)
    );
    assert_eq!(lv.available_cash(), 1_008 * UNIT);
    assert_eq!(m.try_repay(&f.a, &f.third), Err(Ok(Error::NoDebt.into())));
    r.withdraw(&f.a, &f.m, &SUPPLY);
    assert_eq!(coll.balance(&f.a), collateral_before);
    assert_eq!(coll.balance(&f.cv), 0);
    assert_eq!(lv.preview_redeem(&shares), 1_008 * UNIT);
    assert_eq!(lv.redeem(&shares, &f.b, &f.b, &f.b), 1_008 * UNIT);
    assert_eq!(cash.balance(&f.b) - lender, 1_008 * UNIT);
    assert_eq!(
        (lv.total_supply(), lv.available_cash(), cash.balance(&f.lv)),
        (0, 0, 0)
    );
}

#[test]
fn full_exit_at_exact_maturity() {
    settle(false);
}

#[test]
fn missed_payment_preserves_debt_and_lock_until_late_full_exit() {
    settle(true);
}
