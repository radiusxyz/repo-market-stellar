//! #77. A의 WTGXX → B의 A 지분 → C의 B 지분. WASM 통합 테스트와 승인 조회 오류 대역을 함께 사용함.
use super::*;
use radius_repo_router::BatchAction;
use radius_repo_types::Error;
use soroban_sdk::symbol_short;

mod settlement;

struct Level {
    id: Address,
    lv: Address,
    cv: Address,
    holder: Address,
    asset: Address,
    maturity: u64,
}

const LOCK: i128 = 10_000 * SHARE_SCALE;

impl Level {
    fn new(
        f: &F,
        lower: &Address,
        asset: &Address,
        holder: &Address,
        lender: &Address,
        ltv: u32,
    ) -> Self {
        let mut t = f.market().config().params;
        t.collateral = asset.clone();
        t.collateral_market = Some(lower.clone());
        t.lender = lender.clone();
        t.borrow_ltv = ltv;
        t.liquidation_ltv = 0;
        t.borrow_window = 0;
        t.grace_period = 0;
        let (id, lv) = f.create(&t);
        LendingClient::new(&f.e, &lv).deposit(&20_000, lender, lender, lender);
        let cv = f.share_vault(holder, asset);
        Self {
            id,
            lv,
            cv,
            holder: holder.clone(),
            asset: asset.clone(),
            maturity: t.maturity,
        }
    }

    // 단일/배치에서 첫 차입의 예치·잠금·차입자 지정과 추가 차입의 현금·부채를 모두 비교함.
    fn draw(&self, f: &F, batch: bool, expected: Option<Error>) {
        let r = RepoRouterClient::new(&f.e, &f.router);
        let m = f.market_at(&self.id);
        let h = &self.holder;
        let cash = token::Client::new(&f.e, &f.cash);
        let share = token::Client::new(&f.e, &self.asset);
        let v = CollateralClient::new(&f.e, &self.cv);
        let lv = LendingClient::new(&f.e, &self.lv);
        let snapshot = || {
            (
                m.borrower(),
                m.position(h),
                cash.balance(h),
                cash.balance(&self.lv),
                share.balance(h),
                share.balance(&self.cv),
                v.allocation(&self.id),
                lv.available_cash(),
                lv.outstanding(),
                lv.position_due(h),
            )
        };
        let before = snapshot();
        let (amount, draw) = if before.1.is_some() {
            (0, 1)
        } else {
            (LOCK, 7000)
        };
        let result = if batch {
            let mut actions = Vec::new(&f.e);
            if amount > 0 {
                actions.push_back(BatchAction::Deposit(self.id.clone(), amount));
                actions.push_back(BatchAction::Lock(self.id.clone(), amount));
            }
            actions.push_back(BatchAction::Open(self.id.clone(), draw, self.maturity));
            r.try_batch(h, &actions)
        } else {
            r.try_open(h, &self.id, &amount, &amount, &draw, &self.maturity)
        };
        if let Some(error) = expected {
            assert_eq!(result, Err(Ok(error.into())));
            assert_eq!(before, snapshot());
        } else {
            assert_eq!(result, Ok(Ok(())));
            cost(&f.e, if self.holder == f.b { 2 } else { 3 });
            assert_eq!(cash.balance(h), before.2 + draw);
        }
    }
}

fn cost(e: &Env, depth: u32) {
    let u = e.cost_estimate().resources();
    // 2026-12-30 Testnet 설정으로 단일 호출의 자원 상한을 대조함.
    std::println!(
        "depth={depth} cpu={} memory={} disk={} mem_reads={} writes={} read_bytes={} write_bytes={}",
        u.instructions, u.mem_bytes, u.disk_read_entries, u.memory_read_entries,
        u.write_entries, u.disk_read_bytes, u.write_bytes,
    );
    assert!((1..=400_000_000).contains(&u.instructions));
    assert!((1..=40 * 1024 * 1024).contains(&u.mem_bytes));
    assert!(u.disk_read_entries <= 200 && u.write_entries <= 200);
    assert!(u.disk_read_bytes <= 200_000 && u.write_bytes <= 132_096);
    assert!(u.memory_read_entries + u.disk_read_entries + u.write_entries <= 400);
}
fn pair(f: &F) -> (Level, Level) {
    let b = Level::new(f, &f.m, &f.lv, &f.b, &f.third, 8500);
    let d = Address::generate(&f.e);
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.set_authorized(&d, &true);
    issuer.mint(&d, &100_000);
    let c = Level::new(f, &b.id, &b.lv, &f.third, &d, 7800);
    (b, c)
}

// #79. A의 마감 후에도 B는 자체 마감 전까지 A의 건전성을 확인하고 차입할 수 있음
#[test]
fn upper_draw_checks_its_own_cutoff_with_an_active_lower_loan() {
    let f = F::wasm();
    f.open();
    let close = f.market().config().borrow_closes_at;
    f.e.ledger().set_timestamp(f.e.ledger().timestamp() + DAY);
    let b = Level::new(&f, &f.m, &f.lv, &f.b, &f.third, 8500);
    assert_eq!(f.market_at(&b.id).config().borrow_closes_at, close + DAY);
    f.e.ledger().set_timestamp(close);
    b.draw(&f, false, None);
    f.e.ledger().set_timestamp(close + DAY);
    b.draw(&f, true, Some(Error::BorrowWindowClosed));
}

#[test]
fn revoked_base_blocks_first_and_incremental_draws_and_batch_rolls_back() {
    let f = F::wasm();
    f.open();
    cost(&f.e, 1);
    let (b, c) = pair(&f);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    for level in [&b, &c] {
        for _ in 0..2 {
            issuer.set_authorized(&f.cv, &false);
            for batch in [false, true] {
                level.draw(&f, batch, Some(Error::Ineligible));
            }
            issuer.set_authorized(&f.cv, &true);
            level.draw(&f, false, None);
        }
    }
    // 현재 C의 LTV는 여유가 있어도 A의 차입 한도 위반으로 두 진입점 모두 차단됨.
    issuer.clawback(&f.cv, &200);
    assert!(!f.market().position_health(&f.a).below_borrow_limit);
    assert!(
        f.market_at(&c.id)
            .position_health(&c.holder)
            .below_borrow_limit
    );
    for level in [&b, &c] {
        for batch in [false, true] {
            level.draw(&f, batch, Some(Error::Undercollateralized));
        }
    }
    let r = RepoRouterClient::new(&f.e, &f.router);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    registry.pause_openings(&true);
    r.top_up(&f.a, &f.m, &200, &200);
    c.draw(&f, false, Some(Error::Paused));
    registry.pause_openings(&false);
    c.draw(&f, true, None);
    f.e.ledger().set_timestamp(c.maturity);
    issuer.set_authorized(&f.cv, &false);
    f.market().repay(&f.a, &f.a);
    c.draw(&f, false, Some(Error::Maturity));
    f.market_at(&b.id).repay(&b.holder, &b.holder);
    f.market_at(&c.id).repay(&c.holder, &c.holder);
}

// P2 = 9,200 또는 9,500. 담보 10,000을 기준으로 최소 단위 양쪽과 경계를 확인함.
#[test]
fn strict_borrow_and_liquidation_boundaries_propagate_without_rounding() {
    for (principal, limit) in [(9108, 9200), (9405, 9500)] {
        let f = F::wasm();
        let (b, c) = pair(&f);
        let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &f.m,
            &10500,
            &10500,
            &principal,
            &b.maturity,
        );
        b.draw(&f, false, None);
        for remaining in [10001, 10000, 9999] {
            issuer.clawback(&f.cv, &if remaining == 10001 { 499 } else { 1 });
            let h = f.market().position_health(&f.a);
            assert_eq!(h.status.due, limit);
            assert_eq!(h.status.collateral_value, remaining);
            assert_eq!(h.status.liquidatable, limit == 9500 && remaining < 10000);
            let allowed = limit == 9200 && remaining > 10000;
            assert_eq!(h.below_borrow_limit, allowed);
            c.draw(&f, false, (!allowed).then_some(Error::Undercollateralized));
            if !allowed {
                c.draw(&f, true, Some(Error::Undercollateralized));
            }
        }
    }
}

// 신규 하위 볼트에 원금이 없으면 현금만 평가함. 유효한 채무를 0으로 오인하지 않도록 저장 오류를 주입함.
#[test]
fn no_loan_is_distinct_from_missing_or_inconsistent_lower_books() {
    let f = F::wasm();
    let (b, c) = pair(&f);
    b.draw(&f, true, None);
    c.draw(&f, false, None);
    f.open();
    let key = (symbol_short!("Debt"),);
    for wrong in [Some(0i128), Some(9089), None] {
        f.e.as_contract(&f.lv, || {
            let store = f.e.storage().persistent();
            if let Some(v) = wrong {
                store.set(&key, &v)
            } else {
                store.remove(&key)
            }
        });
        let before = f.market_at(&c.id).position(&c.holder);
        assert!(RepoRouterClient::new(&f.e, &f.router)
            .try_open(&c.holder, &c.id, &0, &0, &1, &c.maturity)
            .is_err());
        assert_eq!(before, f.market_at(&c.id).position(&c.holder));
    }
    f.e.as_contract(&f.lv, || f.e.storage().persistent().set(&key, &9090i128));
    c.draw(&f, false, None);
}

fn liquidation_request(holder: &Address, payer: &Address) -> radius_repo_types::LiquidationRequest {
    radius_repo_types::LiquidationRequest {
        holder: holder.clone(),
        liquidator: payer.clone(),
        recipient: payer.clone(),
        max_cash: 10_000,
        max_shares: 0,
        min_seized: 0,
    }
}

// R10. 각 정산 직전에 다시 평가함. 하위 채권 회복으로 기존의 상위 견적이 무효가 될 수 있음.
#[test]
fn simultaneous_impairment_requotes_each_leg_in_both_orders() {
    use radius_lending_vault::LendingVaultClient;
    for base_first in [true, false] {
        let f = F::wasm();
        let e = &f.e;
        f.open();
        let recipient = Address::generate(e);
        let issuer = token::StellarAssetClient::new(e, &f.cash);
        issuer.set_authorized(&recipient, &true);
        radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config)
            .set_fee(&1000, &Some(recipient.clone()));
        let (b, c) = pair(&f);
        LendingVaultClient::new(e, &f.lv).withdraw(&90_000, &f.b, &f.b, &f.b);
        b.draw(&f, false, None);
        LendingVaultClient::new(e, &b.lv).withdraw(&10_000, &f.third, &f.third, &f.third);
        c.draw(&f, false, None);
        let r = RepoRouterClient::new(e, &f.router);
        token::StellarAssetClient::new(e, &f.coll).clawback(&f.cv, &9_000);
        let payer = f.b.clone();
        let req_a = liquidation_request(&f.a, &payer);
        let req_c = liquidation_request(&f.third, &payer);
        let before = ready_quote(r.liquidation_precheck(&c.id, &req_c));
        assert_eq!(before.lower_cash, 3000);
        assert_eq!(before.lower_cash + before.share_payment + before.cash, 7070);
        assert!(f.market().liquidation_status(&f.a).liquidatable);
        assert!(f.market_at(&b.id).liquidation_status(&f.b).liquidatable);
        if base_first {
            r.liquidate(&f.m, &req_a);
            assert!(!f.market_at(&b.id).liquidation_status(&f.b).liquidatable);
            assert!(r.try_liquidate(&c.id, &req_c).is_err());
            assert_eq!(LendingClient::new(e, &b.lv).available_cash(), 3000);
            assert_eq!(LendingClient::new(e, &c.lv).outstanding(), 7070);
        } else {
            // B 지분 일부를 먼저 환매했더라도 C 수수료 지급 실패 시 B 장부까지 되돌려야 함.
            let lower = LendingClient::new(e, &b.lv);
            let cash = token::Client::new(e, &f.cash);
            let snapshot = || {
                (
                    lower.available_cash(),
                    lower.total_supply(),
                    lower.balance(&c.cv),
                    lower.balance(&payer),
                    cash.balance(&b.lv),
                    cash.balance(&c.lv),
                    cash.balance(&payer),
                    cash.balance(&recipient),
                    CollateralClient::new(e, &c.cv).allocation(&c.id),
                    f.market_at(&c.id).position(&c.holder),
                )
            };
            assert_eq!(before.fee, 7);
            issuer.set_authorized(&recipient, &false);
            let state = snapshot();
            assert!(r.try_liquidate(&c.id, &req_c).is_err());
            assert_eq!(snapshot(), state);
            issuer.set_authorized(&recipient, &true);
            assert_eq!(r.liquidate(&c.id, &req_c), before);
            assert_eq!(cash.balance(&recipient), before.fee);
            assert_eq!(LendingClient::new(e, &b.lv).available_cash(), 0);
            assert_eq!(LendingClient::new(e, &b.lv).outstanding(), 7070);
            assert!(r.try_liquidate(&c.id, &req_c).is_err());
            r.liquidate(&f.m, &req_a);
            assert_eq!(LendingClient::new(e, &c.lv).outstanding(), 0);
        }
        assert!(r.try_liquidate(&f.m, &req_a).is_err());
        assert_eq!(LendingClient::new(e, &f.lv).outstanding(), 0);
    }
}

// R11. B 지급에 쓸 수 있는 B 지분은 C에 맡긴 지분을 제외한 소유자의 지갑 잔액뿐임.
#[test]
fn only_released_shares_can_fund_liquidation_and_exact_cap_is_enforced() {
    let f = F::wasm();
    let e = &f.e;
    f.open();
    let (b, c) = pair(&f);
    let r = RepoRouterClient::new(e, &f.router);
    b.draw(&f, false, None);
    c.draw(&f, false, None);
    r.top_up(&f.third, &c.id, &LOCK, &LOCK);
    let lv = LendingClient::new(e, &b.lv);
    assert_eq!(lv.balance(&f.third), 0);
    let mut req = liquidation_request(&f.b, &f.third);
    req.max_shares = 2 * LOCK;
    // B에 잠긴 A 지분 10,000개만 남기고 환매하면 A의 가용 현금은 1,000임.
    radius_lending_vault::LendingVaultClient::new(e, &f.lv).withdraw(&90_000, &f.b, &f.b, &f.b);
    e.ledger().set_timestamp(f.market().liquidation_opens_at());
    let locked = ready_quote(r.liquidation_precheck(&b.id, &req));
    assert_eq!(
        (
            locked.lower_cash,
            locked.share_payment,
            locked.shares_burned,
            locked.cash
        ),
        (1000, 0, 0, 6070)
    );
    req.max_cash = 0;
    assert!(r.try_liquidate(&b.id, &req).is_err());
    assert_eq!(lv.balance(&c.cv), 2 * LOCK);
    // Router.batch 안에서 C 상환과 지분 반환을 마친 뒤, 별도 청산 요청으로 B를 정산함.
    let actions = soroban_sdk::vec![
        e,
        BatchAction::Repay(c.id.clone()),
        BatchAction::Withdraw(c.id.clone(), 2 * LOCK)
    ];
    r.batch(&f.third, &actions);
    assert_eq!(lv.balance(&f.third), 2 * LOCK);
    let q = ready_quote(r.liquidation_precheck(&b.id, &req));
    assert_eq!(q.lower_cash + q.share_payment + q.cash, q.due);
    assert_eq!((q.lower_cash, q.share_payment, q.cash), (1000, 6070, 0));
    req.max_shares = q.shares_burned - 1;
    assert!(r.try_liquidate(&b.id, &req).is_err());
    req.max_shares = q.shares_burned;
    e.mock_auths(&[]);
    assert!(r.try_liquidate(&b.id, &req).is_err());
    e.mock_all_auths();
    assert_eq!(lv.balance(&f.third), 2 * LOCK);
    assert_eq!(r.liquidate(&b.id, &req), q);
    assert_eq!(lv.balance(&f.third), 2 * LOCK - q.shares_burned);
    assert_eq!(lv.outstanding(), 0);
    assert!(r.try_liquidate(&b.id, &req).is_err());
}

// R03. 동일한 회수 가능액에 도달하는 가격 하락과 발행자 회수를 대조함.
// 가격 하락은 토큰 수량을 바꾸지 않으며, 회수는 자유 잔액 500을 먼저 소진함.
#[test]
fn price_and_clawback_cap_the_same_claim_once() {
    use radius_lending_vault::LendingVaultClient;
    use radius_price_adapter::{OracleAsset, PriceData};
    for idle in [1_000, 91_000] {
        let f = F::oracle();
        let e = &f.e;
        let feed = MockFeedClient::new(e, &feed_of(&f));
        let set = |price| {
            feed.set(
                &OracleAsset::Stellar(f.coll.clone()),
                &Some(PriceData {
                    price,
                    timestamp: e.ledger().timestamp(),
                }),
            )
        };
        set(100_000_000);
        f.open();
        let (b, c) = pair(&f);
        if idle == 1000 {
            LendingVaultClient::new(e, &f.lv).withdraw(&90_000, &f.b, &f.b, &f.b);
        }
        b.draw(&f, false, None);
        c.draw(&f, false, None);
        let cv = CollateralClient::new(e, &f.cv);
        cv.deposit(&500);
        let value = || {
            [(&f.m, &f.a), (&b.id, &f.b), (&c.id, &f.third)]
                .map(|(m, h)| f.market_at(m).liquidation_status(h).collateral_value)
        };
        let initial = value();
        set(50_000_000);
        let stressed = value();
        assert_eq!(cv.allocation(&f.m), 10000);
        assert_eq!(stressed[0], 5000);
        assert_eq!(stressed[1], (idle + 5001) * 10_000 / (idle + 9001));
        if idle == 1000 {
            assert_eq!(stressed[2], 9500);
        } else {
            assert_eq!(stressed[2], 10_000);
        }
        set(100_000_000);
        assert_eq!(value(), initial);
        let issuer = token::StellarAssetClient::new(e, &f.coll);
        issuer.clawback(&f.cv, &500);
        assert_eq!(value(), initial);
        issuer.clawback(&f.cv, &5000);
        cv.sync_balance();
        assert_eq!(value(), stressed);
        assert_eq!(cv.recorded_free(), 0);
    }
}

// B의 할당만 감소하는 비정상 잔고를 테스트 원장에 주입함. A는 정상이고 C도 자체 한도에 여유가 있음.
#[test]
fn impaired_intermediate_blocks_c_without_a_base_deficit() {
    let f = F::wasm();
    f.open();
    let (b, c) = pair(&f);
    b.draw(&f, false, None);
    let e = &f.e;
    let lv = token::Client::new(e, &f.lv);
    // 실제 사용자는 볼트 주소로 서명할 수 없음. SDK 모의 승인으로 장부 외 손실을 재현함.
    lv.transfer(&b.cv, &f.b, &(2000 * SHARE_SCALE));
    assert!(f.market().position_health(&f.a).below_borrow_limit);
    assert!(!f.market_at(&b.id).position_health(&f.b).below_borrow_limit);
    c.draw(&f, true, Some(Error::Undercollateralized));
    c.draw(&f, false, Some(Error::Undercollateralized));
}

// R01. 동일 담보액, LLTV 95%, 누적 가치 하락 15%의 단순 비교. 실제 가격 예측이 아님.
#[test]
fn pilot_caps_leave_more_room_without_changing_existing_terms() {
    let f = F::wasm();
    let policy = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let threshold = 9500i128 * 8500 / 10000;
    for (caps, expected) in [
        ([9200u32, 9100, 9000], 3),
        ([9200, 8800, 8400], 3),
        ([9200, 8500, 7800], 2),
    ] {
        for (ix, bps) in caps.iter().enumerate() {
            policy.set_borrow_ltv(&f.coll, &(ix as u32 + 1), bps);
            assert_eq!(policy.borrow_ltv(&f.coll, &(ix as u32 + 1)), Some(*bps));
        }
        assert_eq!(
            caps.iter()
                .filter(|&&cap| i128::from(cap) - 1 > threshold)
                .count(),
            expected
        );
    }
    let (b, c) = pair(&f);
    for (m, cap) in [(&f.m, 9200), (&b.id, 8500), (&c.id, 7800)] {
        let p = f.market_at(m).config().params;
        assert_eq!((p.borrow_ltv, p.liquidation_ltv), (cap, 9500));
    }
    policy.set_borrow_ltv(&f.coll, &3, &7500);
    assert_eq!(f.market_at(&c.id).config().params.borrow_ltv, 7800);
}

// R04·R06. 원장 상태 오류를 주입해 순환 링크·차입자 누락 시 상위 신규 지급이 차단되는지 확인함.
#[test]
fn cyclic_or_incomplete_lower_row_cannot_release_upper_cash() {
    use soroban_sdk::{Map, Symbol, Val};
    let f = F::wasm();
    f.open();
    let (b, c) = pair(&f);
    b.draw(&f, false, None);
    let e = &f.e;
    let row_key = (symbol_short!("Market"), b.id.clone());
    let original: Map<Symbol, Val> = e.as_contract(&f.engine, || {
        e.storage().persistent().get(&row_key).unwrap()
    });
    for cycle in [false, true] {
        let mut row = original.clone();
        if cycle {
            let mut cfg = f.market_at(&b.id).config();
            cfg.params.collateral_market = Some(b.id.clone());
            row.set(symbol_short!("config"), cfg.into_val(e));
        } else {
            row.set(Symbol::new(e, "first_borrower"), ().into_val(e));
        }
        e.as_contract(&f.engine, || e.storage().persistent().set(&row_key, &row));
        let balance = token::Client::new(e, &f.cash).balance(&c.lv);
        assert!(RepoRouterClient::new(e, &f.router)
            .try_open(&c.holder, &c.id, &LOCK, &LOCK, &7000, &c.maturity)
            .is_err());
        assert_eq!(token::Client::new(e, &f.cash).balance(&c.lv), balance);
        assert_eq!(f.market_at(&c.id).borrower(), None);
        assert_eq!(CollateralClient::new(e, &c.cv).allocation(&c.id), 0);
        e.as_contract(&f.engine, || {
            e.storage().persistent().set(&row_key, &original)
        });
    }
    c.draw(&f, true, None);
}

// 최종 검사에서 하위 볼트 승인 조회 오류를 모의함. 기존 지분은 더 예치하지 않음.
#[soroban_sdk::contract]
struct Unavailable;
#[soroban_sdk::contractimpl]
impl Unavailable {
    pub fn can_borrow(_e: Env, _holder: Address, _asset: Address) {}
    pub fn is_vault_authorized(_e: Env, _vault: Address, _asset: Address) -> Result<bool, Error> {
        Err(Error::InvalidConfig)
    }
}

#[test]
fn base_authorization_lookup_error_reverts_upper_draws() {
    let f = F::wasm();
    f.open();
    let (b, c) = pair(&f);
    b.draw(&f, false, None);
    c.draw(&f, false, None);
    f.e.register_at(&f.registry, Unavailable, ());
    for level in [&b, &c] {
        for batch in [false, true] {
            level.draw(&f, batch, Some(Error::Ineligible));
        }
    }
}

#[test]
fn unhealthy_base_blocks_first_b_then_both_unhealthy_block_c() {
    let f = F::wasm();
    f.open();
    let (b, c) = pair(&f);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    issuer.clawback(&f.cv, &200);
    for batch in [false, true] {
        b.draw(&f, batch, Some(Error::Undercollateralized));
    }
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.top_up(&f.a, &f.m, &200, &200);
    b.draw(&f, false, None);
    radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv).withdraw(&90_000, &f.b, &f.b, &f.b);
    issuer.clawback(&f.cv, &5000);
    assert!(!f.market().position_health(&f.a).below_borrow_limit);
    assert!(!f.market_at(&b.id).position_health(&f.b).below_borrow_limit);
    for batch in [false, true] {
        c.draw(&f, batch, Some(Error::Undercollateralized));
    }
}

// R08·R09. A 차입자가 B에 현금을 공급해 C의 차입자도 된 경우, 배치 마지막에 A의 보충을 반영함.
#[test]
fn batch_checks_final_base_after_upper_draw_and_rolls_back_incomplete_cure() {
    let f = F::wasm();
    f.open();
    let e = &f.e;
    let b = Level::new(&f, &f.m, &f.lv, &f.b, &f.a, 8500);
    let c = Level::new(&f, &b.id, &b.lv, &f.a, &f.third, 7800);
    b.draw(&f, false, None);
    c.draw(&f, false, None);
    let router = RepoRouterClient::new(e, &f.router);
    token::StellarAssetClient::new(e, &f.coll).clawback(&f.cv, &200);
    c.draw(&f, false, Some(Error::Undercollateralized));
    let actions = |amount| {
        soroban_sdk::vec![
            e,
            BatchAction::Open(c.id.clone(), 1, c.maturity),
            BatchAction::Deposit(f.m.clone(), amount),
            BatchAction::Lock(f.m.clone(), amount)
        ]
    };
    let snapshot = || {
        (
            token::Client::new(e, &f.cash).balance(&f.a),
            token::Client::new(e, &f.coll).balance(&f.a),
            f.market_at(&c.id).position(&f.a),
            CollateralClient::new(e, &f.cv).allocation(&f.m),
        )
    };
    let before = snapshot();
    assert_eq!(
        router.try_batch(&f.a, &actions(1)),
        Err(Ok(Error::Undercollateralized.into()))
    );
    assert_eq!(snapshot(), before);
    router.batch(&f.a, &actions(200));
    cost(e, 3);
    let after = snapshot();
    assert_eq!(
        (after.0, after.1, after.3),
        (before.0 + 1, before.1 - 200, 10000)
    );
    assert!(f.market().position_health(&f.a).below_borrow_limit);
}
