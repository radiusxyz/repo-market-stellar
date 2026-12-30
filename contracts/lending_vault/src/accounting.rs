use crate::errors::Error;
use crate::events::DebtChanged;
use crate::storage::{accrual, bump, cash, debt, set_cash, Accrual, Key};
use radius_repo_types::{LendingTerms, VIRTUAL_SHARES};
use soroban_sdk::{panic_with_error, token, Address, Env, U256};
use stellar_tokens::fungible::total_supply::TotalSupply;
use stellar_tokens::vault::{emit_deposit, emit_withdraw, Vault};

// 수량이 음수이면 거부한다. 0은 호출별 추가 조건에서 판단한다.
pub(crate) fn nonnegative(e: &Env, x: i128) {
    if x < 0 {
        panic_with_error!(e, Error::InvalidAmount)
    }
}
// 덧셈 오버플로를 검사하고 범위를 넘으면 거래를 실패시킨다.
pub(crate) fn add(e: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
pub(crate) fn actual_cash(e: &Env) -> i128 {
    token::Client::new(e, &Vault::query_asset(e)).balance(&e.current_contract_address())
}
pub(crate) fn empty_accrual(e: &Env) -> Accrual {
    Accrual {
        principal: 0,
        principal_times_start: U256::from_u128(e, 0),
    }
}
pub(crate) fn accrue_draw(e: &Env, value: &Accrual, principal: i128) -> Accrual {
    Accrual {
        principal: add(e, value.principal, principal),
        principal_times_start: value.principal_times_start.add(
            &U256::from_u128(e, principal as u128)
                .mul(&U256::from_u128(e, e.ledger().timestamp() as u128)),
        ),
    }
}
// Ethereum InterestMath와 같은 가중 단리. 개별 만기 채무는 올림, 전체 현재 채무는 내림한다.
pub(crate) fn debt_at(e: &Env, value: &Accrual, at: u64, up: bool) -> i128 {
    let terms: LendingTerms = e.storage().instance().get(&Key::Terms).unwrap();
    let maturity: u64 = e.storage().instance().get(&Key::Maturity).unwrap();
    let end = U256::from_u128(e, value.principal as u128)
        .mul(&U256::from_u128(e, at.min(maturity) as u128));
    if end < value.principal_times_start {
        panic_with_error!(e, Error::AccountingMismatch);
    }
    let numerator = end
        .sub(&value.principal_times_start)
        .mul(&U256::from_u128(e, terms.apr as u128));
    let denominator = U256::from_u128(e, 10000 * terms.year_basis_days as u128 * 86400);
    let q = numerator.div(&denominator);
    let interest = q
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    add(
        e,
        value.principal,
        if up && numerator != q.mul(&denominator) {
            add(e, interest, 1)
        } else {
            interest
        },
    )
}
// 현재 발생 채무에서 프로토콜 몫을 내림 차감한다. 만기 P2 전체를 미리 지분 가격에 넣지 않는다.
pub(crate) fn assets(e: &Env) -> i128 {
    let _ = debt(e); // P2 정산 증빙도 현재 평가 장부와 함께 연장한다.
    let value = accrual(e, &Key::Accrual);
    let borrows = debt_at(e, &value, e.ledger().timestamp(), false);
    let terms: LendingTerms = e.storage().instance().get(&Key::Terms).unwrap();
    let fee = ratio(
        e,
        borrows - value.principal,
        terms.fee_bps as i128,
        10000,
        false,
    );
    add(e, cash(e), borrows - fee)
}
// 만기까지 이자가 누적되어도 i128 및 가상 자산 1을 넘지 않도록 입금 여유를 보수적으로 예약한다.
pub(crate) fn asset_room(e: &Env) -> i128 {
    i128::MAX - 1 - add(e, cash(e), debt(e))
}
// U256으로 곱셈·나눗셈을 수행하고 up에 따라 나머지가 있으면 올림한다.
pub(crate) fn ratio(e: &Env, x: i128, n: i128, d: i128, up: bool) -> i128 {
    nonnegative(e, x);
    let p = U256::from_u128(e, x as u128).mul(&U256::from_u128(e, n as u128));
    let den = U256::from_u128(e, d as u128);
    let q = p.div(&den);
    let mut v = q
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    if up && p != q.mul(&den) {
        v = add(e, v, 1)
    }
    v
}
// 최대 입금·발행 한도 계산용 비율이다. 계산값이 i128 범위를 넘으면 최대값으로 제한한다.
pub(crate) fn capacity(e: &Env, x: i128, n: i128, d: i128) -> i128 {
    let q = U256::from_u128(e, x as u128)
        .mul(&U256::from_u128(e, n as u128))
        .div(&U256::from_u128(e, d as u128));
    if q > U256::from_u128(e, i128::MAX as u128) {
        i128::MAX
    } else {
        q.to_u128().unwrap() as i128
    }
}
// 자산을 지분으로 환산한다. 가상 지분 10^6·가상 자산 1과 지정된 반올림을 적용한다.
pub(crate) fn shares(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, TotalSupply::total_supply(e), VIRTUAL_SHARES),
        add(e, assets(e), 1),
        up,
    )
}
// 지분을 자산으로 환산한다. 현금뿐 아니라 청구권 장부값과 가상 자산·지분을 사용한다.
pub(crate) fn value(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, assets(e), 1),
        add(e, TotalSupply::total_supply(e), VIRTUAL_SHARES),
        up,
    )
}

// 정산 거래에서 수수료를 차감한 장부 현금만 사용한다. 직접 송금된 SAC 잔액은 제외한다.
pub(crate) fn settled_cash(e: &Env) -> Option<i128> {
    if debt(e) != 0 {
        return None;
    }
    let total = accrual(e, &Key::Accrual);
    if total.principal != 0 || total.principal_times_start != U256::from_u128(e, 0) {
        panic_with_error!(e, Error::AccountingMismatch);
    }
    Some(cash(e))
}

// 직접 소각으로 현금이나 미상환 채권을 받을 마지막 지분이 사라지는 것을 막는다.
pub(crate) fn check_burn(e: &Env, amount: i128) {
    if amount > 0 && amount == TotalSupply::total_supply(e) && settled_cash(e) != Some(0) {
        panic_with_error!(e, Error::InvalidAmount);
    }
}

// 개별 포지션 채권과 총채권을 함께 갱신한다. 잔액이 0이면 개별 항목을 제거하고 변경 이벤트를 남긴다.
pub(crate) fn put_debt(e: &Env, holder: &Address, old: i128, new: i128, paid: i128) {
    let total = add(e, debt(e) - old, new);
    // Reserve the virtual asset used by every conversion.
    let _ = add(e, total, 1);
    e.storage().persistent().set(&Key::Debt, &total);
    bump(e, &Key::Debt);
    let k = Key::Position(holder.clone());
    if new == 0 {
        e.storage().persistent().remove(&k)
    } else {
        e.storage().persistent().set(&k, &new);
        bump(e, &k)
    }
    DebtChanged {
        holder: holder.clone(),
        previous: old,
        current: new,
        cash: paid,
    }
    .publish(e);
}
// 대여자 현금을 받아 지분을 발행하고, 실제 잔액 증가를 확인한 뒤 내부 현금과 이벤트를 갱신한다.
pub(crate) fn receive_cash(
    e: &Env,
    receiver: &Address,
    amount: i128,
    s: i128,
    from: &Address,
    operator: &Address,
) {
    let before = actual_cash(e);
    Vault::deposit_internal(e, receiver, amount, s, from, operator);
    if actual_cash(e) != add(e, before, amount) {
        panic_with_error!(e, Error::TransferMismatch)
    }
    set_cash(e, add(e, cash(e), amount));
    emit_deposit(e, operator, from, receiver, amount, s);
}
// 지분을 소각하고 현금을 지급한 뒤 실제 잔액 감소를 확인하고 내부 현금과 이벤트를 갱신한다.
pub(crate) fn pay_cash(
    e: &Env,
    receiver: &Address,
    owner: &Address,
    amount: i128,
    s: i128,
    operator: &Address,
) {
    let before = actual_cash(e);
    Vault::withdraw_internal(e, receiver, owner, amount, s, operator);
    if actual_cash(e) != before - amount {
        panic_with_error!(e, Error::TransferMismatch)
    }
    set_cash(e, cash(e) - amount);
    emit_withdraw(e, operator, receiver, owner, amount, s);
}
