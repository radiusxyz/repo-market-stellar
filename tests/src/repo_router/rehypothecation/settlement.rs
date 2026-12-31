//! #89 · Keeper의 조회·실행 순서를 테스트가 담당함. 견적과 정산은 실제 WASM을 호출함.
use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;
use radius_repo_types::{LiquidationRequest, Trigger};

// A의 가용 현금을 1,000으로 줄여 B 청산에 6,070의 추가 납부가 필요하도록 함.
// B·C에만 이자의 10%를 부과함. 각 마켓의 이자 70에서 7씩 수령함.
fn chain() -> (F, Level, Level, Address) {
    let f = F::wasm();
    f.open();
    let e = &f.e;
    let fees = Address::generate(e);
    token::StellarAssetClient::new(e, &f.cash).set_authorized(&fees, &true);
    radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config)
        .set_fee(&1000, &Some(fees.clone()));
    let (b, c) = pair(&f);
    LendingVaultClient::new(e, &f.lv).withdraw(&90_000, &f.b, &f.b, &f.b);
    b.draw(&f, false, None);
    c.draw(&f, false, None);
    (f, b, c, fees)
}

fn share_request(f: &F, b: &Level) -> LiquidationRequest {
    let mut req = liquidation_request(&b.holder, &f.third);
    req.max_shares = 2 * LOCK;
    req.max_cash = 0;
    req
}

#[test]
fn partial_pledge_burns_only_wallet_shares_and_charges_the_difference() {
    let (f, b, c, fees) = chain();
    let e = &f.e;
    let r = RepoRouterClient::new(e, &f.router);
    let lv = LendingVaultClient::new(e, &b.lv);
    let cv = CollateralVaultClient::new(e, &c.cv);
    let cash = token::Client::new(e, &f.cash);
    let free = 2_000 * SHARE_SCALE;
    let extra = LOCK - free;
    r.top_up(&f.third, &c.id, &extra, &extra);
    e.ledger().set_timestamp(f.market().liquidation_opens_at());
    let mut req = share_request(&f, &b);
    let locked = 2 * LOCK - free;
    assert_eq!(lv.balance(&f.third), free);
    assert_eq!(cv.allocation(&c.id), locked);
    let LiquidationPreview::Blocked(LiquidationBlocker::CashLimitExceeded, q) =
        r.liquidation_precheck(&b.id, &req)
    else {
        panic!("expected cash shortfall")
    };
    assert_eq!(q.shares_burned, free);
    // 순자산 20,063에 가상 현금 1과 가상 지분을 반영하고 내림함.
    assert_eq!(q.share_payment, free * 20_064 / (2 * LOCK + SHARE_SCALE));
    assert_eq!(q.cash, 6070 - q.share_payment);
    assert_eq!(
        r.try_liquidate(&b.id, &req),
        Err(Ok(Error::InvalidAmount.into()))
    );
    req.max_cash = q.cash;
    let before = cash.balance(&f.third);
    assert_eq!(ready_quote(r.liquidation_precheck(&b.id, &req)), q);
    assert_eq!(r.liquidate(&b.id, &req), q);
    assert_eq!(cash.balance(&f.third), before - q.cash);
    assert_eq!(cash.balance(&fees), 7);
    assert_eq!(lv.balance(&f.third), 0);
    assert_eq!(lv.total_supply(), locked);
    assert_eq!(lv.balance(&c.cv), locked);
    assert_eq!(cv.allocation(&c.id), locked);
    assert_eq!(LendingClient::new(e, &c.lv).outstanding(), 7070);
}

#[test]
fn failed_release_and_unwithdrawn_shares_cannot_pay_for_b() {
    let (f, b, c, fees) = chain();
    let e = &f.e;
    let r = RepoRouterClient::new(e, &f.router);
    let lv = LendingClient::new(e, &b.lv);
    let cv = CollateralVaultClient::new(e, &c.cv);
    let cash = token::Client::new(e, &f.cash);
    let all = 2 * LOCK;
    r.top_up(&f.third, &c.id, &LOCK, &LOCK);
    e.ledger().set_timestamp(f.market().liquidation_opens_at());
    let req = share_request(&f, &b);
    let blocked = || {
        assert_eq!(lv.balance(&f.third), 0);
        assert_eq!(lv.balance(&c.cv), all);
        let LiquidationPreview::Blocked(LiquidationBlocker::CashLimitExceeded, q) =
            r.liquidation_precheck(&b.id, &req)
        else {
            panic!("expected locked or unwithdrawn shares")
        };
        assert_eq!((q.shares_burned, q.share_payment, q.cash), (0, 0, 6070));
        assert_eq!(
            r.try_liquidate(&b.id, &req),
            Err(Ok(Error::InvalidAmount.into()))
        );
        assert_eq!(lv.outstanding(), 7070);
    };
    blocked();
    // 상환과 인출이 끝난 뒤 닫힌 C에 재배정하면 Router의 배치 최종 검사에서 실패함.
    let actions = soroban_sdk::vec![
        e,
        BatchAction::Repay(c.id.clone()),
        BatchAction::Withdraw(c.id.clone(), all),
        BatchAction::Deposit(c.id.clone(), LOCK),
        BatchAction::Lock(c.id.clone(), LOCK)
    ];
    let before = e.to_ledger_snapshot();
    assert_eq!(
        r.try_batch(&f.third, &actions),
        Err(Ok(Error::NoPosition.into()))
    );
    assert!(before.ledger_entries == e.to_ledger_snapshot().ledger_entries);
    assert_eq!(cv.allocation(&c.id), all);
    assert_eq!(cash.balance(&fees), 0);
    blocked();
    assert_eq!(f.market_at(&c.id).repay(&f.third, &f.third), 7070);
    assert_eq!(cv.allocation(&c.id), 0);
    assert_eq!(cv.unencumbered(), all);
    assert_eq!(cash.balance(&fees), 7);
    blocked();
    r.withdraw(&f.third, &c.id, &all);
    let q = ready_quote(r.liquidation_precheck(&b.id, &req));
    assert_eq!((q.share_payment, q.cash), (6070, 0));
    assert_eq!(r.liquidate(&b.id, &req), q);
    assert_eq!(cash.balance(&fees), 14);
    assert_eq!(lv.balance(&f.third), all - q.shares_burned);
}

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;

#[derive(Clone, Copy)]
enum Step {
    Repay(usize),
    Liquidate(usize),
}
use Step::{Liquidate, Repay};

// 세 마켓 모두 유예 기간이 끝난 시점임. 각 약정 대여자가 청산을 요청함.
// 하위 현금을 먼저 회수하고 나머지는 현금으로 납부함. 지분 납부는 위 테스트에서 검증함.
fn settle_chain(order: [Step; 3]) {
    let (f, b, c, fees) = chain();
    let e = &f.e;
    let r = RepoRouterClient::new(e, &f.router);
    let cash = token::Client::new(e, &f.cash);
    let last = f.market_at(&c.id).config().params.lender;
    let markets = [
        (&f.m, &f.lv, &f.cv, &f.a, &f.b),
        (&b.id, &b.lv, &b.cv, &f.b, &f.third),
        (&c.id, &c.lv, &c.cv, &f.third, &last),
    ];
    let mut due = [9090, 7070, 7070];
    let mut accrued = [0, 7, 7];
    let mut book = [1000, 13000, 13000];
    let mut supply = [LOCK, 2 * LOCK, 2 * LOCK];
    let mut paid_fees = 0;
    e.ledger().set_timestamp(f.market().liquidation_opens_at());

    for step in order {
        let (i, liquidating) = match step {
            Repay(i) => (i, false),
            Liquidate(i) => (i, true),
        };
        let (id, _, _, holder, lender) = markets[i];
        let m = f.market_at(id);
        let request = liquidation_request(holder, lender);
        let q = ready_quote(r.liquidation_precheck(id, &request));
        assert_eq!(q.trigger, Trigger::Maturity);
        assert_eq!((q.due, q.fee), (due[i], accrued[i]));
        let payer = if liquidating { lender } else { holder };
        let before = cash.balance(payer);
        if liquidating {
            let lower = if i == A { 0 } else { book[i - 1].min(due[i]) };
            assert_eq!(
                (q.lower_cash, q.cash, q.share_payment),
                (lower, due[i] - lower, 0)
            );
            if lower > 0 {
                let lv = LendingVaultClient::new(e, markets[i - 1].1);
                assert_eq!(q.lower_shares, lv.preview_withdraw(&lower));
                book[i - 1] -= lower;
                supply[i - 1] -= q.lower_shares;
            }
            if lower == due[i] {
                assert_eq!(q.seized, 0);
            }
            assert_eq!(r.liquidate(id, &request), q);
            assert_eq!(cash.balance(payer), before - q.cash);
        } else {
            assert_eq!(m.repay(holder, holder), due[i]);
            assert_eq!(cash.balance(payer), before - due[i]);
        }
        book[i] += due[i] - accrued[i];
        paid_fees += accrued[i];
        accrued[i] = 0;
        due[i] = 0;

        // 이전에 Ready였어도 확정된 거래 뒤에는 두 경로 모두 동일 채무를 거절해야 함.
        assert_eq!(m.try_repay(holder, holder), Err(Ok(Error::NoDebt.into())));
        assert_eq!(r.try_liquidate(id, &request), Err(Ok(Error::NoDebt.into())));
        assert_eq!(cash.balance(&fees), paid_fees);
        for (j, (market, vault, cv, borrower, owner)) in markets.into_iter().enumerate() {
            let lv = LendingVaultClient::new(e, vault);
            let allocation = CollateralVaultClient::new(e, cv).allocation(market);
            let locked = if j == A { 10_000 } else { LOCK };
            assert_eq!(allocation, if due[j] == 0 { 0 } else { locked });
            assert_eq!(f.market_at(market).debtOf(borrower), due[j]);
            assert_eq!(
                (lv.outstanding(), lv.position_due(borrower)),
                (due[j], due[j])
            );
            assert_eq!(lv.accruedFees(), accrued[j]);
            assert_eq!(
                (lv.available_cash(), cash.balance(vault)),
                (book[j], book[j])
            );
            assert_eq!(lv.total_supply(), supply[j]);
            let status = r.liquidation_precheck(market, &liquidation_request(borrower, owner));
            if due[j] == 0 {
                assert!(matches!(
                    status,
                    LiquidationPreview::Blocked(LiquidationBlocker::NoDebt, _)
                ));
            } else {
                assert_eq!(ready_quote(status).due, due[j]);
            }
        }
    }
    assert_eq!(cash.balance(&fees), 14);

    // 먼저 모든 담보를 반환해야 상위 CV에 남아 있던 하위 LV 지분까지 환매할 수 있음.
    for (id, _, addr, holder, _) in markets {
        let cv = CollateralVaultClient::new(e, addr);
        let free = cv.unencumbered();
        if free > 0 {
            r.withdraw(holder, id, &free);
        }
        assert_eq!((cv.total_supply(), cv.recorded_total()), (0, 0));
        assert_eq!(token::Client::new(e, &cv.asset()).balance(addr), 0);
    }
    // 청산으로 지분이 다른 대여자에게 이전된 경우에도 모든 보유자의 실제 입금액을 합산함.
    for (i, (_, vault, _, _, _)) in markets.into_iter().enumerate() {
        let lv = LendingVaultClient::new(e, vault);
        let mut redeemed = 0;
        for owner in [&f.b, &f.third, &last] {
            let shares = lv.balance(owner);
            if shares > 0 {
                let before = cash.balance(owner);
                let quote = lv.preview_redeem(&shares);
                assert_eq!(lv.redeem(&shares, owner, owner, owner), quote);
                assert_eq!(cash.balance(owner), before + quote);
                redeemed += quote;
            }
        }
        assert_eq!(redeemed, book[i]);
        assert_eq!(
            (
                lv.available_cash(),
                lv.total_assets(),
                lv.total_supply(),
                cash.balance(vault)
            ),
            (0, 0, 0, 0)
        );
    }
}

#[test]
fn repay_a_then_liquidate_b_and_c() {
    settle_chain([Repay(A), Liquidate(B), Liquidate(C)]);
}

#[test]
fn repay_c_then_liquidate_b_and_a() {
    settle_chain([Repay(C), Liquidate(B), Liquidate(A)]);
}

#[test]
fn liquidate_b_then_repay_c() {
    settle_chain([Liquidate(B), Repay(C), Repay(A)]);
}

#[test]
fn repay_b_then_liquidate_c() {
    settle_chain([Repay(B), Liquidate(C), Repay(A)]);
}

// 만기 전 동시 부실. Keeper가 탐색한 시점의 Ready 목록을 그대로 실행하면 안 됨.
#[test]
fn keeper_rechecks_each_market_and_skips_recovered_claims() {
    let (f, b, c, fees) = chain();
    let e = &f.e;
    let r = RepoRouterClient::new(e, &f.router);
    LendingVaultClient::new(e, &b.lv).withdraw(&10_000, &f.third, &f.third, &f.third);
    token::StellarAssetClient::new(e, &f.coll).clawback(&f.cv, &9_000);
    let candidates = [
        (&f.m, liquidation_request(&f.a, &f.b)),
        (&b.id, liquidation_request(&f.b, &f.third)),
        (&c.id, liquidation_request(&f.third, &f.b)),
    ];
    for (id, req) in &candidates {
        assert_eq!(
            ready_quote(r.liquidation_precheck(id, req)).trigger,
            Trigger::Margin
        );
    }
    let executed = candidates.map(|(id, req)| match r.liquidation_precheck(id, &req) {
        LiquidationPreview::Ready(q) => {
            assert_eq!(r.liquidate(id, &req), q);
            true
        }
        LiquidationPreview::Blocked(LiquidationBlocker::NotLiquidatable, _) => false,
        other => panic!("unexpected precheck {other:?}"),
    });
    assert_eq!(executed, [true, false, false]);
    assert_eq!(LendingClient::new(e, &f.lv).outstanding(), 0);
    for level in [b, c] {
        assert_eq!(LendingClient::new(e, &level.lv).outstanding(), 7070);
        assert_eq!(
            CollateralClient::new(e, &level.cv).allocation(&level.id),
            LOCK
        );
    }
    assert_eq!(token::Client::new(e, &f.cash).balance(&fees), 0);
}
