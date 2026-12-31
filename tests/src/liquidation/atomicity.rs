// #88 · 실제 WASM과 SDK 내장 SAC로 정산 도중의 실패를 재현함. 금액은 최소 단위임.
use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;
use soroban_sdk::xdr::{ContractEventBody, ScAddress, ScVal};

// SDK 내장 SAC의 오류 번호. Router의 사전 조건 거절과 구분함.
pub(super) const SAC_BALANCE: u32 = 10;
pub(super) const SAC_DEAUTHORIZED: u32 = 11;
const SAC_OVERFLOW: u32 = 12;

// 원장 전체를 대조해 SAC 잔액, 양쪽 볼트의 지분·채무·할당, 수수료와 다른 마켓까지 검사함.
// 실패한 호출의 이벤트는 실행 경로를 확인하는 증거로만 사용함. 확정 이벤트는 없어야 함.
pub(super) fn assert_rollback(
    f: &F,
    market: &Address,
    req: &LiquidationRequest,
    code: u32,
    checkpoints: &[(&Address, &str)],
) {
    let router = RepoRouterClient::new(&f.e, &f.router);
    let before = f.e.to_ledger_snapshot();
    assert_eq!(
        router.try_liquidate(market, req),
        Err(Ok(soroban_sdk::Error::from_contract_error(code)))
    );
    let events = f.e.host().get_contract_events().unwrap().0;
    assert!(f.e.events().all().events().is_empty());
    let after = f.e.to_ledger_snapshot();
    assert_eq!(before.ledger_entries.len(), after.ledger_entries.len());
    for ((key, old), (actual, new)) in before.ledger_entries.iter().zip(&after.ledger_entries) {
        assert_eq!(key, actual);
        assert!(old == new, "failed liquidation changed {key:?}");
    }
    // 같은 실패 호출 안에서 지정한 순서로 실행된 단계만 인정함.
    let mut trace = events.iter().filter(|ev| ev.failed_call);
    for &(address, topic) in checkpoints {
        let source: ScAddress = address.into();
        let reached = trace.any(|ev| {
            let ContractEventBody::V0(body) = &ev.event.body;
            let Some(id) = &ev.event.contract_id else {
                return false;
            };
            source == ScAddress::Contract(id.clone())
                && matches!(body.topics.first(), Some(ScVal::Symbol(s)) if s.0.to_utf8_string_lossy() == topic)
        });
        assert!(reached, "missing rolled-back {topic} from {address:?}");
    }
}

pub(super) fn assert_no_replay(f: &F, market: &Address, req: &LiquidationRequest) {
    let router = RepoRouterClient::new(&f.e, &f.router);
    assert!(matches!(
        router.liquidation_precheck(market, req),
        LiquidationPreview::Blocked(LiquidationBlocker::NoDebt, _)
    ));
    assert_rollback(f, market, req, Error::NoDebt as u32, &[]);
}

#[derive(Clone, Copy)]
enum Failure {
    Cash,
    CashAfterBurn,
    CollateralAfterCash,
}

fn base_case(failure: Failure) {
    let f = F::wasm();
    // 차입자가 같은 담보 볼트로 다른 마켓에도 담보를 제공한 상태를 유지함.
    f.open();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    let (market, lending) = f.create(&terms);
    let lv = LendingVaultClient::new(&f.e, &lending);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cash = token::Client::new(&f.e, &f.cash);
    let coll = token::Client::new(&f.e, &f.coll);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    lv.deposit(&20000, &f.b, &f.b, &f.b);
    r.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger()
        .set_timestamp(f.market_at(&market).liquidation_opens_at());

    let mut req = request(&f, &f.b);
    if matches!(failure, Failure::CashAfterBurn) {
        req.max_shares = 1000 * SHARE_SCALE;
    }
    let q = ready_quote(r.liquidation_precheck(&market, &req));
    assert_eq!((q.due, q.fee, q.seized), (9090, 9, 9275));
    assert_eq!(q.shares_burned, req.max_shares);
    assert_eq!(q.cash + q.share_payment, q.due);
    assert!(q.cash > 0);
    req.max_cash = q.cash;
    req.min_seized = q.seized;
    let fee_before = cash.balance(&f.third);
    let supply = lv.total_supply();
    assert_eq!(lv.accruedFees(), q.fee);

    match failure {
        Failure::Cash | Failure::CashAfterBurn => {
            // 청산자의 SAC 승인은 유효하지만 실제 납부액보다 1단위 부족함.
            cash.transfer(&f.b, &f.a, &(cash.balance(&f.b) - q.cash + 1));
            assert_eq!(cash.balance(&f.b), q.cash - 1);
            assert_eq!(ready_quote(r.liquidation_precheck(&market, &req)), q);
            let burn = [(&lending, "burn")];
            assert_rollback(
                &f,
                &market,
                &req,
                SAC_BALANCE,
                if q.shares_burned > 0 { &burn } else { &[] },
            );
            cash.transfer(&f.a, &f.b, &1);
        }
        Failure::CollateralAfterCash => {
            // C 주소 수령자의 SAC 잔액 한도를 이용함. 승인 검사 통과 후 실제 전송에서 실패함.
            issuer.mint(&f.b, &(i128::MAX - q.seized + 1));
            assert_eq!(ready_quote(r.liquidation_precheck(&market, &req)), q);
            assert_rollback(&f, &market, &req, SAC_OVERFLOW, &[(&f.cash, "transfer")]);
            issuer.clawback(&f.b, &1);
        }
    }
    // 실패 원인만 해소한 뒤 동일한 한도로 한 번만 정산함.
    assert_eq!(lv.accruedFees(), q.fee);
    assert_eq!(lv.outstanding(), q.due);
    assert_eq!(cv.allocation(&market), 10000);
    let payer = cash.balance(&f.b);
    let received = coll.balance(&f.b);
    assert_eq!(r.liquidate(&market, &req), q);
    assert_eq!(cash.balance(&f.b), payer - q.cash);
    assert_eq!(coll.balance(&f.b), received + q.seized);
    assert_eq!(cash.balance(&f.third), fee_before + q.fee);
    assert_eq!(cash.balance(&lending), 11000 + q.cash - q.fee);
    assert_eq!(lv.available_cash(), cash.balance(&lending));
    assert_eq!(lv.total_supply(), supply - q.shares_burned);
    assert_eq!(lv.balance(&f.b), lv.total_supply());
    assert_eq!(
        (lv.outstanding(), lv.position_due(&f.a), lv.accruedFees()),
        (0, 0, 0)
    );
    assert!(f.market_at(&market).position(&f.a).is_none());
    assert_eq!(
        (cv.allocation(&market), cv.allocated_shares(&market)),
        (0, 0)
    );
    assert_eq!(cv.recorded_free(), 10000 - q.seized);
    assert_eq!(coll.balance(&f.cv), 20000 - q.seized);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_no_replay(&f, &market, &req);
}

#[test]
fn cash_one_unit_short_rolls_back() {
    base_case(Failure::Cash);
}

#[test]
fn cash_shortage_after_burn_restores_shares() {
    base_case(Failure::CashAfterBurn);
}

#[test]
fn collateral_transfer_overflow_after_payment_restores_cash() {
    base_case(Failure::CollateralAfterCash);
}
