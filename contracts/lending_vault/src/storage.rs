use crate::accounting::nonnegative;
use crate::errors::Error;
use radius_repo_types::{TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::{contracttype, panic_with_error, Address, Env, U256};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    NavPolicy,
    Lender,
    Maturity,
    Market,
    Engine,
    Registry,
    Debt,
    Position(Address),
    Terms,
    Cash,
    Accrual,
    HolderAccrual(Address),
    // 수령자 전송 실패로 보류한 프로토콜 수수료. 대여자 현금(Cash)과 분리해 보관한다.
    DeferredFee,
}
// 원금과 각 차입 원금 × 실행 시각의 합. 전체 장부와 보유자별 장부를 함께 보존한다.
#[contracttype]
#[derive(Clone)]
pub(crate) struct Accrual {
    pub(crate) principal: i128,
    pub(crate) principal_times_start: U256,
}
// 저장 키에 대응하는 고정 컨트랙트 주소를 읽는다.
pub(crate) fn addr(e: &Env, k: Key) -> Address {
    e.storage().instance().get(&k).unwrap()
}
// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
pub(crate) fn bump(e: &Env, k: &Key) {
    e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    e.storage()
        .persistent()
        .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
}
// 전체 잔여 청구권 장부값을 조회한다. 회계 항목 누락은 오류로 처리한다.
pub(crate) fn debt(e: &Env) -> i128 {
    let n = e
        .storage()
        .persistent()
        .get(&Key::Debt)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, &Key::Debt);
    n
}
// 기부를 제외한 내부 현금 장부. 실제 SAC 잔고는 전송 전후 정합성 검증에만 사용한다.
pub(crate) fn cash(e: &Env) -> i128 {
    let amount = e
        .storage()
        .persistent()
        .get(&Key::Cash)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, &Key::Cash);
    amount
}
pub(crate) fn set_cash(e: &Env, amount: i128) {
    nonnegative(e, amount);
    e.storage().persistent().set(&Key::Cash, &amount);
    bump(e, &Key::Cash);
}
// 보류 중인 수수료 합계. 항목이 없으면 0이다.
pub(crate) fn deferred_fee(e: &Env) -> i128 {
    let k = Key::DeferredFee;
    if !e.storage().persistent().has(&k) {
        return 0;
    }
    bump(e, &k);
    e.storage().persistent().get(&k).unwrap()
}
pub(crate) fn accrual(e: &Env, key: &Key) -> Accrual {
    let value = e
        .storage()
        .persistent()
        .get(key)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, key);
    value
}
pub(crate) fn set_accrual(e: &Env, key: &Key, value: &Accrual) {
    e.storage().persistent().set(key, value);
    bump(e, key);
}
