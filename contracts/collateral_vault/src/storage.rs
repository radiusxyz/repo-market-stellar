use crate::errors::Error;
use soroban_sdk::{contracttype, panic_with_error, Address, Env, Vec};

pub const MAX_ALLOCATIONS: u32 = 10;
pub(crate) const TTL_THRESHOLD: u32 = 100_000;
pub(crate) const TTL_EXTEND: u32 = 500_000;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub market: Address,
    pub amount: i128,
}

/// 지분 공급·자유 지분·마켓별 잠금 지분은 같은 persistent 항목과 TTL로 관리함
#[contracttype]
#[derive(Clone)]
pub(crate) struct Accounting {
    // 자유·배정 수량은 CV 지분 단위, total은 마지막 실제 기초 자산 잔고
    pub(crate) supply: i128,
    pub(crate) free: i128,
    pub(crate) total: i128,
    pub(crate) allocations: Vec<Allocation>,
}

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Owner,
    Asset,
    Router,
    MarketFactory,
    AssetConfig,
    Accounting,
}

// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
pub(crate) fn bump(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    env.storage()
        .persistent()
        .extend_ttl(&Key::Accounting, TTL_THRESHOLD, TTL_EXTEND);
}
// 담보 회계 상태를 읽고 TTL을 연장한다. 상태가 사라졌다면 0으로 재초기화하지 않고 실패한다.
pub(crate) fn read(env: &Env) -> Accounting {
    let state = env
        .storage()
        .persistent()
        .get(&Key::Accounting)
        .unwrap_or_else(|| panic_with_error!(env, Error::MissingAccounting));
    bump(env);
    state
}
// 자유 잔액·총액·시장 배정분을 하나의 회계 항목으로 저장한다.
pub(crate) fn write(env: &Env, state: &Accounting) {
    env.storage().persistent().set(&Key::Accounting, state);
    bump(env);
}
// 저장 키에 대응하는 소유자·자산·연결 컨트랙트 주소를 읽는다.
pub(crate) fn address(env: &Env, key: Key) -> Address {
    env.storage().instance().get(&key).unwrap()
}
