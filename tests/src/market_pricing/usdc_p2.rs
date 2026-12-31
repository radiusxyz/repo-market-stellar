//! #68 · 7자리 현금 SAC에서 ACT/360·ACT/365의 만기 이자와 수수료를 실제 WASM 정산액과 대조함

use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_protocol_config::ProtocolConfigClient;
use radius_repo_types::LendingPolicy;

const UNIT: i128 = 10_000_000;
const PRINCIPAL: i128 = 9_000 * UNIT;
const COLLATERAL: i128 = 25_000 * UNIT;

// 차입마다 남은 초를 직접 곱해 합산함. 컨트랙트의 가중 시작 시각이나 이자 함수를 사용하지 않음
fn expected_interest(basis: u32, bps: u32, term: u64, draws: &[(u64, i128)]) -> i128 {
    let weighted_seconds: i128 = draws
        .iter()
        .map(|&(delay, amount)| amount * i128::from(term - delay))
        .sum();
    let numerator = weighted_seconds * i128::from(bps);
    let denominator = 10_000 * i128::from(basis) * i128::from(DAY);
    (numerator + denominator - 1) / denominator
}

// draws의 각 항목은 마켓 생성 후 경과 초와 해당 시점의 추가 원금임
fn open_and_repay(
    basis: u32,
    bps: u32,
    fee_bps: u32,
    term: u64,
    draws: &[(u64, i128)],
) -> (i128, i128) {
    let f = F::wasm();
    let cash = token::Client::new(&f.e, &f.cash);
    assert_eq!(cash.decimals(), 7);
    let pc = ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_lending_asset(
        &f.cash,
        &LendingPolicy {
            min_debt: 10,
            day_count_basis: basis,
        },
    );
    pc.set_fee(&fee_bps, &Some(f.third.clone()));
    let start = f.e.ledger().timestamp();
    let mut terms = f.market().config().params;
    terms.designated_borrower = Some(f.a.clone());
    terms.maturity = start + term;
    terms.grace_period = 600;
    terms.borrow_window = term - terms.grace_period;
    terms.apr = bps;
    let (market, vault) = f.create(&terms);
    let m = f.market_at(&market);
    let config = m.config();
    assert_eq!(config.params.year_basis_days, basis);
    assert_eq!(config.params.apr, bps);
    assert_eq!(config.params.maturity, terms.maturity);
    assert_eq!(config.lending_vault, vault);
    let lv = LendingVaultClient::new(&f.e, &vault);
    assert_eq!(lv.terms().year_basis_days, basis);
    assert_eq!(lv.terms().apr, bps);
    assert_eq!(lv.terms().fee_bps, fee_bps);

    let principal: i128 = draws.iter().map(|&(_, amount)| amount).sum();
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.mint(&f.b, &principal);
    issuer.mint(&f.a, &(10_000 * UNIT)); // 365일·연 100% 사례의 이자까지 충당함
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &COLLATERAL);
    let shares = lv.deposit(&principal, &f.b, &f.b, &f.b);

    assert_eq!(m.debtOf(&f.a), 0);
    assert!(m.position(&f.a).is_none());
    let before = cash.balance(&f.a);
    let recipient = cash.balance(&f.third);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let mut borrowed = 0;
    for (i, &(delay, amount)) in draws.iter().enumerate() {
        f.e.ledger().set_timestamp(start + delay);
        let pledge = if i == 0 { COLLATERAL } else { 0 };
        router.open(&f.a, &market, &pledge, &pledge, &amount, &terms.maturity);
        borrowed += amount;
        let due = borrowed + expected_interest(basis, bps, term, &draws[..=i]);
        let position = m.position(&f.a).unwrap();
        assert_eq!(position.opened, start + draws[0].0);
        assert_eq!(position.due, due);
        assert_eq!(lv.position_due(&f.a), due);
        assert_eq!(cash.balance(&f.a) - before, borrowed);
    }

    let interest = expected_interest(basis, bps, term, draws);
    let expected = principal + interest;
    let fee = interest * i128::from(fee_bps) / 10_000;
    f.e.ledger().set_timestamp(terms.maturity - 1);
    assert_eq!(
        m.try_repay(&f.a, &f.a),
        Err(Ok(radius_repo_types::Error::NotMatured.into()))
    );
    assert_eq!(m.position(&f.a).unwrap().due, expected);
    assert_eq!(cash.balance(&f.third), recipient);
    f.e.ledger().set_timestamp(terms.maturity);
    let before_repay = cash.balance(&f.a);
    let paid = m.repay(&f.a, &f.a);
    let received_fee = cash.balance(&f.third) - recipient;
    assert_eq!(paid, expected);
    assert_eq!(before_repay - cash.balance(&f.a), expected);
    assert_eq!(received_fee, fee);
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(m.config(), config);
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(lv.accruedFees(), 0);
    assert_eq!(lv.available_cash(), expected - fee);
    assert_eq!(cash.balance(&vault), expected - fee);
    let lender = cash.balance(&f.b);
    assert_eq!(lv.redeem(&shares, &f.b, &f.b, &f.b), expected - fee);
    assert_eq!(cash.balance(&f.b) - lender + received_fee, paid);
    assert_eq!(
        (lv.total_supply(), lv.available_cash(), cash.balance(&vault)),
        (0, 0, 0)
    );
    (paid, received_fee)
}

#[test]
fn same_maturity_one_second_apart() {
    // 두 사례의 최초 견적 시각과 만기는 같고 실제 개설 시각만 1초 차이가 남
    let term = 30 * DAY + 1;
    let quote = PRINCIPAL + expected_interest(360, 1_200, term, &[(0, PRINCIPAL)]);
    let (now, _) = open_and_repay(360, 1_200, 0, term, &[(0, PRINCIPAL)]);
    let (later, _) = open_and_repay(360, 1_200, 0, term, &[(1, PRINCIPAL)]);
    assert_eq!(now, quote);
    assert_eq!(now, 90_900_000_348); // 9,090.0000348 USDC
    assert_eq!(later, 90_900_000_000); // 9,090.0000000 USDC
    assert_eq!(now - later, 348);
}

fn check_terms_and_rates(basis: u32) {
    for days in [1, 7, 30, 365] {
        for bps in [1, 100, 525, 1_200, 10_000] {
            open_and_repay(basis, bps, 1_000, days * DAY, &[(0, PRINCIPAL)]);
        }
    }
}

#[test]
fn act360_across_terms_and_rates() {
    check_terms_and_rates(360);
}

#[test]
fn act365_across_terms_and_rates() {
    check_terms_and_rates(365);
}

#[test]
fn two_decimal_apr_and_fee_for_single_and_multiple_draws() {
    // 5.25% APR, 이자의 10% 수수료. 6,000을 먼저 빌린 뒤 10일 1초 후 3,000을 추가 차입함
    let split = [(0, 6_000 * UNIT), (10 * DAY + 1, 3_000 * UNIT)];
    for (basis, single, multiple) in [
        (
            360,
            (90_393_750_000, 39_375_000),
            (90_349_999_950, 34_999_995),
        ),
        (
            365,
            (90_388_356_165, 38_835_616),
            (90_345_205_430, 34_520_543),
        ),
    ] {
        assert_eq!(
            open_and_repay(basis, 525, 1_000, 30 * DAY, &[(0, PRINCIPAL)]),
            single
        );
        assert_eq!(
            open_and_repay(basis, 525, 1_000, 30 * DAY, &split),
            multiple
        );
    }
}

#[test]
fn subunit_draw_interest_rounds_once_before_the_fee() {
    // 두 차입의 합산 이자는 1 최소 단위 미만임. 차입별로 올리면 2가 되어 실패함
    let split = [(0, 10), (1, 1)];
    for basis in [360, 365] {
        for (rate, fee) in [(0, 0), (1, 0), (9_999, 0), (10_000, 1)] {
            assert_eq!(open_and_repay(basis, 1, rate, DAY, &split), (12, fee));
        }
    }
}
