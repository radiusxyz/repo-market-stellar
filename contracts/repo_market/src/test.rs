//! [유형: Market 단위·Mock] 실제 포지션·이자·상환·증거금 상태 전이를 격리해 검증한다.
//! Mock 볼트는 요청 금액을 기록할 뿐 토큰을 전송하지 않는다. 실제 회계는 전체 WASM 테스트가 담당한다.
//! 실행: cargo test --manifest-path repo_market/Cargo.toml --locked --offline
use crate::contract::{RepoMarket, RepoMarketClient};
use crate::storage::{load, save};
use radius_repo_types::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger},
};
use soroban_sdk::{Address, Env};

#[contract]
// 할당·자격·가격·지급·정산을 제어하는 대역이다. 지급액을 기록하지만 실제 현금을 보내지는 않는다.
struct Dependencies;
#[contractimpl]
impl Dependencies {
    pub fn available_cash(_e: Env) -> i128 {
        100_000
    }
    pub fn setup(e: Env, lender: Address) {
        e.storage().instance().set(&"allocation", &10000i128);
        e.storage().instance().set(&"lender", &lender);
        Self::set_nav(e, 10_000_000, true);
    }
    // LV의 불변 NAV 정책과 피드 실패를 분리해 대역으로 제공한다.
    pub fn nav_policy(e: Env) -> NavPolicy {
        NavPolicy {
            adapter: e.current_contract_address(),
            floor: 9_500_000,
            ceiling: 10_200_000,
        }
    }
    pub fn set_nav(e: Env, price: i128, available: bool) {
        e.storage().instance().set(&"nav_price", &price);
        e.storage().instance().set(&"nav_available", &available);
    }
    pub fn get_price(e: Env) -> i128 {
        require(
            &e,
            e.storage().instance().get(&"nav_available").unwrap(),
            Error::InvalidConfig,
        );
        e.storage().instance().get(&"nav_price").unwrap()
    }
    // 실제 Registry와 같은 진입 오류를 반환하는 검사 대역이다.
    pub fn can_borrow(e: Env, participant: Address, asset: Address) -> Result<(), Error> {
        if Self::openings_paused(e.clone()) {
            return Err(Error::Paused);
        }
        if !Self::is_eligible(e, participant, asset) {
            return Err(Error::Ineligible);
        }
        Ok(())
    }
    pub fn openings_paused(_e: Env) -> bool {
        false
    }
    pub fn is_eligible(_e: Env, _who: Address, _asset: Address) -> bool {
        true
    }
    pub fn is_vault_authorized(e: Env, vault: Address, _collateral: Address) -> bool {
        vault == e.current_contract_address()
    }
    pub fn vault_of(e: Env, _owner: Address, _asset: Address) -> Option<Address> {
        Some(e.current_contract_address())
    }
    pub fn allocation(e: Env, _market: Address) -> i128 {
        e.storage().instance().get(&"allocation").unwrap()
    }
    pub fn set_allocation(e: Env, amount: i128) {
        e.storage().instance().set(&"allocation", &amount);
    }
    pub fn sync_balance(_e: Env) -> (i128, i128) {
        (0, 0)
    }
    pub fn base_ratio(_e: Env, _asset: Address, _cash: Address) -> (i128, i128) {
        (1, 1)
    }
    pub fn quote(_e: Env, _asset: Address, _cash: Address, amount: i128) -> i128 {
        amount
    }
    pub fn pay_out(e: Env, _market: Address, _holder: Address, principal: i128, due: i128) {
        e.storage().instance().set(&"principal", &principal);
        e.storage().instance().set(&"remaining", &due);
    }
    pub fn settle(
        e: Env,
        _market: Address,
        _holder: Address,
        _payer: Address,
        paid: i128,
        remaining: i128,
    ) {
        e.storage().instance().set(&"paid", &paid);
        e.storage().instance().set(&"remaining", &remaining);
    }
    pub fn unlock(e: Env, _market: Address) {
        e.storage().instance().set(&"allocation", &0i128);
    }
    pub fn balance(e: Env, account: Address) -> i128 {
        if account == e.storage().instance().get::<_, Address>(&"lender").unwrap() {
            100
        } else {
            0
        }
    }
    pub fn accounting(e: Env) -> (i128, i128, i128) {
        (
            e.storage().instance().get(&"principal").unwrap_or(0),
            e.storage().instance().get(&"paid").unwrap_or(0),
            e.storage().instance().get(&"remaining").unwrap_or(0),
        )
    }
}
const DAY: u64 = 86400;
// 실제 RepoMarket의 포지션 상태 전이를 검증하는 환경이다. 금융 자산의 실제 이동은 통합 테스트에서 확인한다.
struct F {
    e: Env,
    market: Address,
    id: Address,
    dependencies: Address,
    holder: Address,
    maturity: u64,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        e.ledger().set_timestamp(1000);
        let dependencies = e.register(Dependencies, ());
        let holder = Address::generate(&e);
        let lender = Address::generate(&e);
        DependenciesClient::new(&e, &dependencies).setup(&lender);
        let maturity = 1000 + 30 * DAY;
        let market = e.register(RepoMarket, (dependencies.clone(),));
        let id = Address::generate(&e);
        RepoMarketClient::new(&e, &market).create(
            &id,
            &MarketConfig {
                borrow_closes_at: 1000 + 7 * DAY,
                protocol_policy: ProtocolPolicy {
                    max_apr: 10000,
                    max_term: 365 * 86400,
                    fee_bps: 0,
                    fee_recipient: None,
                    max_rehypothecation_depth: 3,
                    revision: 0,
                    min_grace_period: 600,
                    max_grace_period: 30 * 86_400,
                    lender_priority_period: 86_400,
                },
                min_debt: 1,
                params: MarketTerms {
                    collateral_market: None,
                    designated_borrower: None,
                    lender,
                    collateral: dependencies.clone(),
                    asset: dependencies.clone(),
                    adapter: dependencies.clone(),
                    maturity,
                    apr: 1200,
                    year_basis_days: 360,
                    borrow_ltv: 9200,
                    liquidation_ltv: 9500,
                    min_first_draw_bps: 1,
                    borrow_window: 7 * DAY,
                    grace_period: 86_400,
                    lender_priority_period: 86_400,
                    liquidation_discount_bps: 200,
                },
                lending_vault: dependencies.clone(),
                router: dependencies.clone(),
                vault_factory: dependencies.clone(),
                market_factory: dependencies.clone(),
                registry: dependencies.clone(),
                depth: 1,
            },
        );
        Self {
            id,
            e,
            market,
            dependencies,
            holder,
            maturity,
        }
    }
    fn client(&self) -> RepoMarketClient<'_> {
        RepoMarketClient::new(&self.e, &self.market)
    }
    fn mock(&self) -> DependenciesClient<'_> {
        DependenciesClient::new(&self.e, &self.dependencies)
    }
    fn open(&self) {
        self.client()
            .open_position(&self.id, &self.holder, &10000, &9000);
    }
}

// [유형: P1/P2 상태]
// 검증 대상: ACT/360의 P2를 개시 때 고정하고 볼트에 같은 원금·채권을 전달한다.
// 사전 조건: 원금 9,000, 30일, 연 12%, ACT/360 조건과 담보 10,000을 준비한다.
// 실행: 포지션을 열고 지급 Mock 기록을 확인한 뒤 같은 보유자로 재개시한다.
// 기대 결과: P2=9,090과 개시 시각을 기록하고 정확한 원금·채권을 전달하며 추가 차입은 원금·채무를 누적한다.
#[test]
fn opening_records_fixed_repurchase_price_and_payout_arguments() {
    let f = F::new();
    f.open();
    let p = f.client().position(&f.id, &f.holder).unwrap();
    assert_eq!(p.principal, 9000);
    assert_eq!(p.due, 9090);
    assert_eq!(p.opened, 1000);
    assert_eq!(f.mock().accounting(), (9000, 0, 9090));
    assert!(f.client().check_position(&f.id, &f.holder));
    f.client().open_position(&f.id, &f.holder, &10000, &10);
    assert_eq!(
        f.client().position(&f.id, &f.holder).unwrap().principal,
        9010
    );
    assert_eq!(f.client().debtOf(&f.id, &f.holder), 9010);
    assert_eq!(f.client().position(&f.id, &f.holder).unwrap().due, 9101);
}

// [NAV 진입 거부] 하한 미달·비정상 값·피드 오류는 첫/추가 차입을 막고 포지션·지급 기록을 보존한다.
#[test]
fn unavailable_nav_blocks_first_and_additional_draws_without_state_changes() {
    for existing in [false, true] {
        for (price, available) in [
            (9_499_999, true),
            (0, true),
            (-1, true),
            (10_000_000, false),
        ] {
            let f = F::new();
            if existing {
                f.open();
            }
            f.mock().set_nav(&price, &available);
            let before = (f.client().position(&f.id, &f.holder), f.mock().accounting());
            assert!(!f.client().navAboveFloor(&f.id));
            assert_eq!(
                f.client().try_open_position(&f.id, &f.holder, &10000, &10),
                Err(Ok(Error::NavUnavailable.into()))
            );
            assert_eq!(
                (f.client().position(&f.id, &f.holder), f.mock().accounting()),
                before
            );
            assert_eq!(
                f.client().borrower(&f.id),
                existing.then(|| f.holder.clone())
            );
        }
    }
}

// [NAV 하한 포함] 가격이 정확히 floor이면 첫 차입과 추가 차입을 모두 허용한다.
#[test]
fn nav_at_floor_allows_first_and_additional_draws() {
    let f = F::new();
    f.mock().set_nav(&9_500_000, &true);
    assert!(f.client().navAboveFloor(&f.id));
    f.open();
    f.client().open_position(&f.id, &f.holder, &10000, &10);
    assert_eq!(
        f.client().position(&f.id, &f.holder).unwrap().principal,
        9010
    );
}

// [NAV 장애와 출구 분리] 피드 조회가 실패해도 고정 1:1 건전성 검사와 만기 전액 상환은 가능하다.
#[test]
fn health_and_maturity_repayment_do_not_depend_on_nav() {
    let f = F::new();
    f.open();
    f.mock().set_nav(&0, &false);
    assert!(!f.client().navAboveFloor(&f.id));
    assert!(f.client().check_account_status(&f.id, &f.holder));
    f.e.ledger().set_timestamp(f.maturity);
    assert_eq!(f.client().repay(&f.id, &f.holder, &f.holder), 9090);
    assert!(f.client().position(&f.id, &f.holder).is_none());
}

// [유형: 만기 후 상환]
// 검증 대상: 만기 후 시간이 지나도 P2를 더 늘리지 않고 전액 상환 후 할당을 해제한다.
// 사전 조건: 정상 개시 후 원장 시각을 만기 100일 뒤로 옮긴다.
// 실행: 약정 채무 조회, 전액 상환, 중복 상환을 순서대로 실행한다.
// 기대 결과: 상환액은 P2=9,090으로 유지되고 채권·할당을 정산한 뒤 재상환은 거부한다.
#[test]
fn repayment_after_maturity_uses_fixed_due_and_rejects_double_payment() {
    let f = F::new();
    f.open();
    f.e.ledger().set_timestamp(f.maturity + 100 * DAY);
    assert_eq!(f.client().debtOf(&f.id, &f.holder), 9090);
    f.client().repay(&f.id, &f.holder, &f.holder);
    assert_eq!(f.client().debtOf(&f.id, &f.holder), 0);
    assert_eq!(f.mock().allocation(&f.market), 0);
    assert_eq!(f.mock().accounting(), (9000, 9090, 0));
    assert_eq!(
        f.client().try_repay(&f.id, &f.holder, &f.holder),
        Err(Ok(Error::NoDebt.into()))
    );
}

// [유형: 권한 거부]
// 검증 대상: 무서명 개시·상환은 포지션과 모의 정산 금액을 변경하지 않는다.
// 사전 조건: 승인을 비운 초기 상태와 정상 개시 후의 상태를 준비한다.
// 실행: 무승인 개시·상환을 시도한다.
// 기대 결과: 요청을 거부하고 포지션과 지급·정산 Mock 기록이 바뀌지 않는다.
#[test]
fn missing_authorization_rejects_open_and_repay() {
    let f = F::new();
    f.e.mock_auths(&[]);
    assert!(f
        .client()
        .try_open_position(&f.id, &f.holder, &10000, &9000)
        .is_err());
    assert!(f.client().position(&f.id, &f.holder).is_none());
    f.e.mock_all_auths();
    f.open();
    f.e.mock_auths(&[]);
    let before = f.client().position(&f.id, &f.holder);
    assert!(f.client().try_repay(&f.id, &f.holder, &f.holder).is_err());
    assert_eq!(f.client().position(&f.id, &f.holder), before);
    assert_eq!(f.mock().accounting(), (9000, 0, 9090));
}

// [만기 경계] isMatured는 만기 직전 false, 정확한 만기와 이후 true이며 포지션은 변경하지 않는다.
#[test]
fn is_matured_tracks_time_without_a_controller_or_position_transition() {
    let f = F::new();
    f.open();
    let before = f.client().position(&f.id, &f.holder);
    f.e.mock_auths(&[]);
    for (at, expected) in [
        (f.maturity - 1, false),
        (f.maturity, true),
        (f.maturity + 365 * DAY, true),
    ] {
        f.e.ledger().set_timestamp(at);
        assert_eq!(f.client().isMatured(&f.id), expected);
        assert_eq!(f.client().position(&f.id, &f.holder), before);
    }
    assert_eq!(f.client().debtOf(&f.id, &f.holder), 9090);
}

// [신규·추가 차입 경계] 만기부터 모든 차입을 거부하고 기존 포지션과 지급 장부를 보존한다.
#[test]
fn maturity_rejects_first_and_additional_draws() {
    for existing in [false, true] {
        let f = F::new();
        if existing {
            f.open();
        }
        let position = f.client().position(&f.id, &f.holder);
        let accounting = f.mock().accounting();
        for at in [f.maturity, f.maturity + 365 * DAY] {
            f.e.ledger().set_timestamp(at);
            assert_eq!(
                f.client()
                    .try_open_position(&f.id, &f.holder, &10000, &9000),
                Err(Ok(Error::Maturity.into()))
            );
            assert_eq!(f.client().position(&f.id, &f.holder), position);
            assert_eq!(f.mock().accounting(), accounting);
        }
    }
}

// [상환 개시 경계] 만기 1초 전에는 거부하고 정확한 만기에는 제3자 전액 상환을 즉시 허용한다.
#[test]
fn repayment_opens_at_exact_maturity_without_a_grace_period() {
    let f = F::new();
    f.open();
    let payer = Address::generate(&f.e);
    f.e.ledger().set_timestamp(f.maturity - 1);
    assert_eq!(
        f.client().try_repay(&f.id, &f.holder, &payer),
        Err(Ok(Error::NotMatured.into()))
    );
    assert_eq!(f.mock().accounting(), (9000, 0, 9090));
    f.e.ledger().set_timestamp(f.maturity);
    assert_eq!(f.client().repay(&f.id, &f.holder, &payer), 9090);
    assert!(f.client().position(&f.id, &f.holder).is_none());
    assert_eq!(f.client().debtOf(&f.id, &f.holder), 0);
    assert_eq!(f.mock().accounting(), (9000, 9090, 0));
}

// 한 마켓의 장부를 다른 주소로 읽거나 대신 종료할 수 없어야 함
#[test]
fn market_loan_is_bound_to_the_borrower_until_close() {
    let f = F::new();
    let other = Address::generate(&f.e);
    f.open();
    let m = f.client();
    let before = m.position(&f.id, &f.holder).unwrap();
    assert!(m.position(&f.id, &other).is_none());
    assert_eq!(m.debtOf(&f.id, &other), 0);
    f.e.ledger().set_timestamp(f.maturity);
    assert_eq!(
        m.try_repay(&f.id, &other, &f.holder),
        Err(Ok(Error::NoDebt.into()))
    );
    assert_eq!(m.position(&f.id, &f.holder), Some(before));
    assert_eq!(m.repay(&f.id, &f.holder, &other), 9090);
    assert_eq!(m.borrower(&f.id), Some(f.holder.clone()));
    f.e.as_contract(&f.market, || {
        assert!(load(&f.e, &f.id).loan(&f.holder).is_none())
    });
}

// [마켓별 이벤트 조회] 공용 엔진이 모든 마켓의 이벤트를 발행하므로, 이벤트 이름 다음 topic이 마켓 ID여야
// RPC에서 마켓별로 걸러 받을 수 있다. 일곱 이벤트 모두 topic이 [이름, 마켓 ID] 두 개인지 검증한다.
#[test]
fn every_event_names_its_market_in_the_second_topic() {
    use crate::events::*;
    use soroban_sdk::{events::Event, Symbol, TryFromVal, Val, Vec};
    let e = Env::default();
    let market = Address::generate(&e);
    let who = Address::generate(&e);
    let (market_id, holder) = (market.clone(), who.clone());
    let topics: [(&str, Vec<Val>); 7] = [
        (
            "position_opened",
            PositionOpened {
                market: market_id.clone(),
                holder: holder.clone(),
                p1: 1,
                p2: 2,
                maturity: 3,
            }
            .topics(&e),
        ),
        (
            "repaid",
            Repaid {
                market: market_id.clone(),
                holder: holder.clone(),
                payer: who.clone(),
                amount: 1,
            }
            .topics(&e),
        ),
        (
            "position_closed",
            PositionClosed {
                market: market_id.clone(),
                account: holder.clone(),
            }
            .topics(&e),
        ),
        (
            "fee_paid",
            FeePaid {
                market: market_id.clone(),
                recipient: who.clone(),
                amount: 1,
            }
            .topics(&e),
        ),
        (
            "margin_deficit",
            MarginDeficit {
                market: market_id.clone(),
                holder: holder.clone(),
            }
            .topics(&e),
        ),
        (
            "margin_cleared",
            MarginCleared {
                market: market_id.clone(),
                holder: holder.clone(),
            }
            .topics(&e),
        ),
        (
            "liquidated",
            Liquidated {
                market: market_id,
                holder,
                liquidator: who.clone(),
                recipient: who,
                paid: 1,
                trigger: Trigger::Maturity,
                lower_cash: 0,
                burned: 0,
                share_payment: 0,
                cash: 1,
                fee: 0,
                seized: 0,
                discount: 0,
                loss: 0,
            }
            .topics(&e),
        ),
    ];
    for (name, found) in topics {
        assert_eq!(found.len(), 2, "{name}");
        assert_eq!(
            Symbol::try_from_val(&e, &found.get(0).unwrap()).unwrap(),
            Symbol::new(&e, name),
            "{name}"
        );
        assert_eq!(
            Address::try_from_val(&e, &found.get(1).unwrap()).unwrap(),
            market,
            "{name}"
        );
    }
}

// [건전성 경계] 정확한 동률은 거부하고, 소수 인정액과 i128 최대 금액도 내림·오버플로 없이 비교한다.
#[test]
fn health_uses_strict_cross_products_without_rounding_or_overflow() {
    let f = F::new();
    f.open();
    for (due, value, ltv, expected) in [
        (8999, 10000, 9000, true),
        (9000, 10000, 9000, false),
        (9001, 10000, 9000, false),
        (9000, 10001, 9000, true), // 9000 < 9000.9: floor 후 < 비교하면 잘못 거부한다.
        (1, 0, 9000, false),
        (1, -1, 9000, false),
        (i128::MAX - 1, i128::MAX, 10000, true),
        (i128::MAX, i128::MAX, 10000, false),
        (i128::MAX, i128::MAX, 9999, false),
    ] {
        f.e.as_contract(&f.market, || {
            let mut row = load(&f.e, &f.id);
            row.config.params.borrow_ltv = ltv;
            let crate::storage::LoanState::Active(l) = &mut row.loan else {
                panic!()
            };
            l.position.due = due;
            save(&f.e, &f.id, &row);
        });
        f.mock().set_allocation(&value);
        assert_eq!(f.client().check_account_status(&f.id, &f.holder), expected);
    }
}

#[test]
fn create_rejects_a_cutoff_that_does_not_match_the_creation_ledger() {
    let f = F::new();
    let mut config = f.client().config(&f.id);
    config.borrow_closes_at += 1;
    let id = Address::generate(&f.e);
    assert_eq!(
        f.client().try_create(&id, &config),
        Err(Ok(Error::InvalidConfig.into()))
    );
    config.borrow_closes_at -= 1;
    f.client().create(&id, &config);
    assert_eq!(f.client().config(&id), config);
}

// [유형: 청산 조건 생성자 검사]
// 검증 대상: 마켓은 할인 1~1,500bps, 청산 LTV + 할인 ≤ 10,000bps, 유예 10분~30일, 우선 기간 30일 이하,
// 만기 + 유예 + 우선 기간이 u64 안인 조건만 저장하고, 두 청산 시각을 조회로 노출한다.
// 사전 조건: 정상 마켓의 설정을 복사해 한 항목씩 바꾼다.
// 실행: 바꾼 설정으로 새 마켓 등록을 시도한다.
// 기대 결과: 범위 밖 조건은 생성자에서 거부되고 정상 마켓의 시각은 만기 + 1일, + 2일임
#[test]
fn constructor_rejects_unsafe_liquidation_terms_and_exposes_deadlines() {
    extern crate std;
    let f = F::new();
    assert_eq!(f.client().liquidation_opens_at(&f.id), f.maturity + DAY);
    assert_eq!(
        f.client().public_liquidation_opens_at(&f.id),
        f.maturity + 2 * DAY
    );
    let good = f.client().config(&f.id);
    let cases: [fn(&mut MarketTerms); 7] = [
        |t| t.liquidation_discount_bps = 0,
        |t| t.liquidation_discount_bps = MAX_LIQUIDATION_DISCOUNT_BPS + 1,
        |t| t.liquidation_discount_bps = 501,
        |t| t.grace_period = GRACE_PERIOD_FLOOR - 1,
        |t| t.grace_period = MAX_PERIOD + 1,
        |t| t.lender_priority_period = MAX_PERIOD + 1,
        |t| t.maturity = u64::MAX - DAY,
    ];
    for change in cases {
        let mut config = good.clone();
        change(&mut config.params);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            f.client().create(&Address::generate(&f.e), &config)
        }));
        assert!(result.is_err());
    }
    let mut edge = good.clone();
    edge.params.liquidation_discount_bps = 500;
    edge.params.maturity += MAX_PERIOD;
    edge.params.grace_period = MAX_PERIOD;
    edge.params.lender_priority_period = MAX_PERIOD;
    let market = f.e.register(RepoMarket, (edge.market_factory.clone(),));
    let client = RepoMarketClient::new(&f.e, &market);
    client.create(&f.id, &edge);
    assert_eq!(client.config(&f.id), edge);
    assert_eq!(
        client.public_liquidation_opens_at(&f.id),
        edge.params.maturity + 2 * MAX_PERIOD
    );
}
