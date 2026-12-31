//! 코드와 마켓 데이터가 만료됐을 때 실제 WASM 거래가 처리되는지 Testnet의 최소 TTL과 네트워크 거래 한도로 확인함
use super::*;
use soroban_sdk::xdr::{LedgerKey, ScVal};
use std::{string::String, vec::Vec as StdVec};

const LEDGERS_PER_DAY: u32 = 17_280;
const MAX_TTL: u32 = 180 * LEDGERS_PER_DAY;

// 공개 Testnet의 최소·최대 TTL을 적용한 뒤 시각과 원장 번호를 5초당 1개로 함께 진행함
fn network() -> F {
    let f = F::wasm();
    f.e.ledger().with_mut(|l| {
        l.min_persistent_entry_ttl = 7 * LEDGERS_PER_DAY;
        l.max_entry_ttl = MAX_TTL;
    });
    f
}
fn wait_until(f: &F, time: u64) {
    let seconds = time - f.e.ledger().timestamp();
    f.e.ledger().with_mut(|l| {
        l.timestamp = time;
        l.sequence_number += (seconds / 5) as u32;
    });
    f.e.cost_estimate().budget().reset_unlimited();
}
// 컨트랙트가 가진 persistent 항목의 이름과 남은 TTL. 음수는 만료되어 보관된 상태임
fn entries(f: &F, contract: &Address) -> StdVec<(String, i64)> {
    let now = i64::from(f.e.ledger().sequence());
    let id = contract.into();
    f.e.to_ledger_snapshot()
        .ledger_entries
        .iter()
        .filter_map(|(key, (_, until))| match &**key {
            LedgerKey::ContractData(d) if d.contract == id => {
                let name = match &d.key {
                    ScVal::LedgerKeyContractInstance => "Instance".into(),
                    ScVal::Vec(Some(parts)) => match &parts[0] {
                        ScVal::Symbol(s) => s.0.to_utf8_string_lossy(),
                        _ => return None,
                    },
                    _ => return None,
                };
                Some((name, i64::from((*until)?) - now))
            }
            _ => None,
        })
        .collect()
}
fn code_ttls(f: &F) -> StdVec<i64> {
    let now = i64::from(f.e.ledger().sequence());
    f.e.to_ledger_snapshot()
        .ledger_entries
        .iter()
        .filter_map(|(key, (_, until))| match &**key {
            LedgerKey::ContractCode(_) => Some(i64::from((*until)?) - now),
            _ => None,
        })
        .collect()
}
// Storage Keeper가 코드를 유지하는 상황. 마켓 데이터는 연장하지 않음
fn keep_code(f: &F, market: &Address, lv: &Address) {
    let registry = MarketFactoryClient::new(&f.e, &f.factory)
        .market_links()
        .market_registry;
    let permission = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let nav = LendingClient::new(&f.e, lv).nav_policy().adapter;
    for id in [
        &MarketFactoryClient::new(&f.e, &f.factory).market_engine(market),
        lv,
        &f.cv,
        &f.vf,
        &f.factory,
        &f.router,
        &f.registry,
        &f.adapter,
        &f.protocol_config,
        &registry,
        &permission,
        &nav,
    ] {
        f.e.as_contract(id, || {
            f.e.deployer()
                .extend_ttl_for_code(id.clone(), MAX_TTL - 1, MAX_TTL - 1)
        });
    }
}
fn terms(f: &F, days: u64) -> MarketTerms {
    let mut p = f.market().config().params;
    p.maturity = f.e.ledger().timestamp() + days * DAY;
    p.borrow_window = days * DAY - p.grace_period;
    p.apr = 1000; // 기본 시장과 조건이 겹치지 않게 함
    p
}
fn start(f: &F, p: &MarketTerms) -> (Address, Address) {
    let pair = f.create(p);
    LendingClient::new(&f.e, &pair.1).deposit(&20_000, &f.b, &f.b, &f.b);
    borrow(f, &pair.0, p, 5_000);
    pair
}
fn borrow(f: &F, market: &Address, p: &MarketTerms, principal: i128) {
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        market,
        &10_000,
        &10_000,
        &principal,
        &p.maturity,
    );
}
// 코드가 유지되면 만기까지 거래가 없어 마켓 데이터가 모두 보관돼도 각 거래가 필요한 항목을 복원함
#[test]
fn settlement_restores_archived_market_data_while_code_is_live() {
    for liquidate in [false, true] {
        let f = network();
        let p = terms(&f, 90);
        let (market, lv) = start(&f, &p);
        keep_code(&f, &market, &lv);
        wait_until(&f, p.liquidation_opens_at().unwrap());
        assert!(code_ttls(&f).iter().any(|n| *n > 0));
        assert!(row_metrics(&f, &market).0 < 0);
        for contract in [&lv, &f.cv] {
            assert!(entries(&f, contract).iter().all(|(_, ttl)| *ttl < 0));
        }
        let router = RepoRouterClient::new(&f.e, &f.router);
        let due = 5_125; // 원금 5,000 + 연 10%, 90일 이자
        if liquidate {
            let request = radius_repo_types::LiquidationRequest {
                holder: f.a.clone(),
                liquidator: f.b.clone(),
                recipient: f.b.clone(),
                max_cash: due,
                max_shares: 0,
                min_seized: 0,
            };
            assert_eq!(router.liquidate(&market, &request).cash, due);
        } else {
            assert_eq!(f.market_at(&market).repay(&f.a, &f.a), due);
            router.withdraw(&f.a, &market, &10_000);
        }
        assert!(f.market_at(&market).position(&f.a).is_none());
        let lending = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
        let shares = lending.balance(&f.b);
        assert!(lending.redeem(&shares, &f.b, &f.b, &f.b) > 20_000);
    }
}

// Keeper가 끝난 마켓을 제외해 코드와 데이터가 모두 보관돼도 담보와 대여금을 찾을 수 있음
#[test]
fn funds_can_be_claimed_from_an_ended_market_after_everything_is_archived() {
    let f = network();
    let p = terms(&f, 90);
    let (market, lv) = start(&f, &p);
    keep_code(&f, &market, &lv);
    wait_until(&f, p.maturity);
    f.market_at(&market).repay(&f.a, &f.a);
    wait_until(&f, f.e.ledger().timestamp() + 200 * DAY);
    assert!(code_ttls(&f).iter().all(|ttl| *ttl < 0));
    assert!(row_metrics(&f, &market).0 < 0);
    for contract in [&lv, &f.cv] {
        assert!(entries(&f, contract).iter().all(|(_, ttl)| *ttl < 0));
    }
    let lending = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    let shares = lending.balance(&f.b);
    assert!(lending.redeem(&shares, &f.b, &f.b, &f.b) > 20_000);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &market, &10_000);
}

// 모든 코드가 보관된 뒤에는 한 거래의 쓰기 한도를 넘어 차입할 수 없음
#[test]
#[should_panic(expected = "ExceededLimit")]
fn a_borrow_cannot_restore_all_archived_code_at_once() {
    let f = network();
    let p = terms(&f, 90);
    let (market, _) = start(&f, &p);
    wait_until(&f, f.e.ledger().timestamp() + 60 * DAY);
    assert!(code_ttls(&f).iter().all(|n| *n < 0));
    borrow(&f, &market, &p, 100);
}

// 코드를 여러 거래로 나눠 복원하면 같은 차입이 다시 성공함
#[test]
fn a_borrow_succeeds_after_restoring_code_in_batches() {
    let f = network();
    let p = terms(&f, 90);
    let (market, lv) = start(&f, &p);
    wait_until(&f, f.e.ledger().timestamp() + 60 * DAY);
    assert!(code_ttls(&f).iter().all(|n| *n < 0));
    // 읽기 호출도 거래로 제출하면 필요한 코드를 복원함
    f.market_at(&market).config();
    LendingClient::new(&f.e, &lv).terms();
    CollateralClient::new(&f.e, &f.cv).allocation(&market);
    MarketFactoryClient::new(&f.e, &f.factory).market_info(&market);
    borrow(&f, &market, &p, 100);
    assert_eq!(
        f.market_at(&market).position(&f.a).unwrap().principal,
        5_100
    );
}

// 동일한 만기 장부를 두 번 정산함. 두 번째는 SDK 호스트에서 모든 TTL을 지난 뒤
// 첫 접근으로 영속 항목을 복원함. 실제 Testnet 복원 거래 증거는 별도 문서에 기록함
#[test]
fn archived_maturity_and_atomic_fee_match_live_redemption() {
    fn settle(expire: bool) -> [i128; 8] {
        let f = F::wasm();
        let e = &f.e;
        radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config)
            .set_fee(&1000, &Some(f.third.clone()));
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = f.market_at(&market);
        let v = radius_lending_vault::LendingVaultClient::new(e, &lv);
        let router = RepoRouterClient::new(e, &f.router);
        let cv = CollateralClient::new(e, &f.cv);
        let cash = token::Client::new(e, &f.cash);
        let sac = token::StellarAssetClient::new(e, &f.cash);
        let shares = v.deposit(&20000, &f.b, &f.b, &f.b);
        assert_eq!((v.decimals(), shares), (13, 20000 * SHARE_SCALE));
        router.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
        // 외부에서 직접 보낸 현금은 복원 후에도 환매 재원에 포함되지 않아야 함
        cash.transfer(&f.a, &lv, &7);
        sac.set_authorized(&f.third, &false);
        e.ledger().set_timestamp(terms.maturity);
        let idle = || {
            let snapshot = e.to_ledger_snapshot();
            let last = snapshot
                .ledger_entries
                .iter()
                .filter_map(|(_, (_, ttl))| *ttl)
                .max()
                .unwrap();
            assert!(last >= e.ledger().sequence());
            e.ledger().set_sequence_number(last + 1);
            e.ledger().set_timestamp(e.ledger().timestamp() + 180 * DAY);
            e.cost_estimate().budget().reset_unlimited();
        };
        let books = || {
            [
                m.position(&f.a).unwrap().due,
                v.outstanding(),
                v.position_due(&f.a),
                v.available_cash(),
                cash.balance(&lv),
                v.accruedFees(),
                v.balance(&f.b),
                v.total_supply(),
                cv.allocation(&market),
                v.preview_redeem(&shares),
            ]
        };
        let before = books();
        if expire {
            idle();
        }
        assert_eq!(books(), before);
        assert_eq!(
            (before[0], before[3], before[4], before[5], before[8]),
            (9090, 11000, 11007, 9, 10000)
        );
        let recipient = cash.balance(&f.third);
        assert!(m.try_repay(&f.a, &f.a).is_err());
        assert_eq!(books(), before);
        assert_eq!(cash.balance(&f.third), recipient);
        sac.set_authorized(&f.third, &true);
        assert_eq!(m.repay(&f.a, &f.a), 9090);
        assert_eq!((v.outstanding(), cv.allocation(&market)), (0, 0));
        assert_eq!(cash.balance(&f.third), recipient + 9);
        let settled = || {
            [
                v.available_cash(),
                cash.balance(&lv),
                v.balance(&f.b),
                v.preview_redeem(&shares),
            ]
        };
        let after = settled();
        if expire {
            idle();
        }
        assert_eq!(settled(), after);
        assert_eq!((after[0], after[1]), (20081, 20088));
        router.withdraw(&f.a, &market, &10000);
        let paid = v.redeem(&shares, &f.b, &f.b, &f.b);
        assert_eq!(paid, after[3]);
        assert_eq!((paid, v.available_cash(), cash.balance(&lv)), (20081, 0, 7));
        assert_eq!((v.total_supply(), v.accruedFees()), (0, 0));
        [
            paid,
            cash.balance(&lv),
            cash.balance(&f.a),
            cash.balance(&f.b),
            cash.balance(&f.third),
            token::Client::new(e, &f.coll).balance(&f.a),
            v.available_cash(),
            v.outstanding(),
        ]
    }
    assert_eq!(settle(false), settle(true));
}

// 엔진 공통 인스턴스나 다른 마켓의 만료 원장을 섞지 않고 Market(id) 한 건을 찾음
fn row_metrics(f: &F, id: &Address) -> (i64, usize) {
    use soroban_sdk::xdr::{Limits, WriteXdr};
    let engine = (&f.engine).into();
    let target = ScVal::Address(id.into());
    let snapshot = f.e.to_ledger_snapshot();
    snapshot
        .ledger_entries
        .iter()
        .find_map(|(k, (v, ttl))| {
            let LedgerKey::ContractData(d) = &**k else {
                return None;
            };
            let ScVal::Vec(Some(parts)) = &d.key else {
                return None;
            };
            if d.contract != engine
                || parts.len() != 2
                || parts[1] != target
                || !matches!(&parts[0],ScVal::Symbol(s) if s.0.to_utf8_string_lossy()=="Market")
            {
                return None;
            }
            Some((
                i64::from(ttl.unwrap()) - i64::from(f.e.ledger().sequence()),
                v.to_xdr(Limits::none()).unwrap().len(),
            ))
        })
        .expect("Market(id)")
}

// Mainnet의 초기 수명 120일과 최대 수명 180일을 적용하고, 6시간 간격으로 만료 원장을 점검함.
// 거래를 제출할 때만 keep_alive를 실행해 P2, 만기, 차입자 지정, 다른 주소의 조회 격리를 확인함.
#[test]
fn market_row_renewals_cover_maturity_and_unsettled_debt() {
    for days in [180, 360, 365] {
        let f = network();
        f.e.ledger()
            .with_mut(|l| l.min_persistent_entry_ttl = 120 * LEDGERS_PER_DAY);
        let start_time = f.e.ledger().timestamp();
        let p = terms(&f, days);
        let (market, _) = start(&f, &p);
        let m = f.market_at(&market);
        let position = m.position(&f.a).unwrap();
        let ttl = || row_metrics(&f, &market).0 as u32;
        let size = row_metrics(&f, &market).1;
        use soroban_sdk::xdr::{Limits, WriteXdr};
        let engine = (&f.engine).into();
        let instance =
            f.e.to_ledger_snapshot()
                .ledger_entries
                .iter()
                .find_map(|(key, (v, _))| match &**key {
                    LedgerKey::ContractData(d)
                        if d.contract == engine && d.key == ScVal::LedgerKeyContractInstance =>
                    {
                        Some(v.to_xdr(Limits::none()).unwrap().len())
                    }
                    _ => None,
                })
                .unwrap();
        std::println!("term={days}d active RepoMarket={size} B engine={instance} B");
        assert!(size < 2072);
        let mut left = 120 * LEDGERS_PER_DAY - 1;
        assert_eq!(ttl(), left);
        m.keep_alive(&f.a);
        assert_eq!(ttl(), left);
        let mut renewals = 0;
        for step in 1..=4 * days {
            left = left.checked_sub(LEDGERS_PER_DAY / 4).unwrap();
            if left > 100_000 {
                continue;
            }
            wait_until(&f, start_time + step * DAY / 4);
            assert_eq!(ttl(), left);
            m.keep_alive(&f.third);
            assert_eq!(ttl(), left);
            m.keep_alive(&f.a);
            let cost = f.e.cost_estimate().resources();
            std::println!(
                "step={step} instructions={} writes={} bytes={} rent_byte_ledgers={}",
                cost.instructions,
                cost.write_entries,
                cost.write_bytes,
                cost.persistent_rent_ledger_bytes
            );
            left = (((days + 7) * 4 - step) as u32 * (LEDGERS_PER_DAY / 4)).min(MAX_TTL - 1);
            assert_eq!(ttl(), left);
            assert_eq!(m.position(&f.a), Some(position.clone()));
            assert_eq!(m.config().params.maturity, p.maturity);
            renewals += 1;
        }
        assert_eq!(renewals, if days == 180 { 1 } else { 2 });
        wait_until(&f, p.maturity);
        assert_eq!(ttl(), 7 * LEDGERS_PER_DAY);
        assert_eq!(m.debtOf(&f.a), position.due);
        assert_eq!(m.borrower(), Some(f.a.clone()));
        wait_until(&f, p.maturity + 2 * DAY);
        m.keep_alive(&f.a);
        assert_eq!(ttl(), radius_repo_types::TTL_EXTEND);
        assert_eq!(m.debtOf(&f.a), position.due);
        assert!(m.position(&f.third).is_none());
    }
}

// 서로 다른 두 마켓에서 같은 차입자가 빌려도 영속 키 연장은 마켓별로 독립적임
#[test]
fn keep_alive_does_not_renew_a_sibling_market() {
    let f = network();
    let (a, _) = start(&f, &terms(&f, 90));
    let (b, _) = start(&f, &terms(&f, 100));
    let now = f.e.ledger().timestamp();
    let until = row_metrics(&f, &a).0;
    let threshold = i64::from(radius_repo_types::TTL_THRESHOLD);
    wait_until(&f, now + (until - threshold - 1) as u64 * 5);
    let m = f.market_at(&a);
    m.keep_alive(&f.a);
    assert_eq!(row_metrics(&f, &a).0, threshold + 1);
    wait_until(&f, f.e.ledger().timestamp() + 5);
    let sibling = row_metrics(&f, &b);
    m.keep_alive(&f.a);
    assert!(row_metrics(&f, &a).0 > threshold);
    assert_eq!(row_metrics(&f, &b), sibling);
}

// 만기가 가까워 '남은 기간 + 정산 여유 7일'이 기본 연장보다 짧아도 keep_alive는 기본 연장만큼 늘림
#[test]
fn keep_alive_near_maturity_extends_at_least_the_default() {
    let f = network();
    let p = terms(&f, 20);
    let (market, _) = start(&f, &p);
    let m = f.market_at(&market);
    let threshold = i64::from(radius_repo_types::TTL_THRESHOLD);
    let default = radius_repo_types::TTL_EXTEND;
    let now = f.e.ledger().timestamp();
    let until = row_metrics(&f, &market).0;
    wait_until(&f, now + (until - threshold + 1) as u64 * 5);
    assert_eq!(row_metrics(&f, &market).0, threshold - 1);
    let remaining = p.maturity - f.e.ledger().timestamp();
    assert!((remaining + 7 * DAY).div_ceil(5) < u64::from(default));
    // 대출 중에는 차입자 주소로 호출할 때만 연장함
    m.keep_alive(&f.third);
    assert_eq!(row_metrics(&f, &market).0, threshold - 1);
    m.keep_alive(&f.a);
    assert_eq!(row_metrics(&f, &market).0, i64::from(default));
}

// B가 보관된 동안에도 A를 조회할 수 있고 B만 복원해도 A 장부와 TTL은 그대로임
#[test]
fn archived_sibling_restores_without_rewriting_live_market() {
    let f = network();
    let (a, _) = start(&f, &terms(&f, 90));
    let (b, _) = start(&f, &terms(&f, 100));
    let first = f.market_at(&a);
    let second = f.market_at(&b);
    let before = second.position(&f.a).unwrap();
    let now = f.e.ledger().timestamp();
    let ttl = row_metrics(&f, &b).0 as u64;
    wait_until(
        &f,
        now + (ttl - u64::from(radius_repo_types::TTL_THRESHOLD)) * 5,
    );
    first.keep_alive(&f.a);
    wait_until(&f, now + (ttl + 1) * 5);
    assert!(first.position(&f.a).is_some());
    let active = row_metrics(&f, &a);
    assert!(active.0 > 0 && row_metrics(&f, &b).0 < 0);
    assert_eq!(second.position(&f.a), Some(before));
    assert!(row_metrics(&f, &b).0 > 0);
    assert_eq!(row_metrics(&f, &a), active);
}
