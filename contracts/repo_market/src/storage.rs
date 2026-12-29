use radius_repo_types::*;
use soroban_sdk::{contracttype, Address, Env, U256};

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Config,
    FirstBorrower,
    // 기존 상환 경로의 압류 검사 키를 유지함
    Seizing,
    Position(Address),
    PrincipalTimesStart(Address),
    LastDraw(Address),
}
// 시장 설정을 읽으며 인스턴스 TTL을 연장한다.
pub(crate) fn cfg(e: &Env) -> MarketConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
// 보유자별 포지션을 읽고 존재하는 항목의 TTL을 연장한다.
pub(crate) fn read(e: &Env, who: &Address) -> Option<Position> {
    let k = Key::Position(who.clone());
    if e.storage().persistent().has(&k) {
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    }
    bump(e);
    e.storage().persistent().get(&k)
}
// 보유자별 포지션을 저장하고 TTL을 연장한다.
pub(crate) fn save(e: &Env, who: &Address, p: &Position) {
    let k = Key::Position(who.clone());
    e.storage().persistent().set(&k, p);
    e.storage()
        .persistent()
        .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    bump(e);
}
// 각 차입 원금 × 실행 시각의 합. 추가 차입 전 기간의 이자를 새 원금에 부과하지 않는다.
pub(crate) fn weighted_start(e: &Env, holder: &Address, p: &Position) -> U256 {
    // 이자 가중합과 마지막 차입 시각은 함께 보존해야 과거 시각 상환을 막을 수 있다.
    let k = touch_draw_keys(e, holder);
    e.storage().persistent().get(&k).unwrap_or_else(|| {
        U256::from_u128(e, p.principal as u128).mul(&U256::from_u128(e, p.opened as u128))
    })
}
// 차입 시각과 원금 가중합은 포지션과 함께 유지하되 없는 항목을 새로 만들지 않음
pub(crate) fn touch_draw_keys(e: &Env, holder: &Address) -> Key {
    let last = Key::LastDraw(holder.clone());
    if e.storage().persistent().has(&last) {
        e.storage()
            .persistent()
            .extend_ttl(&last, TTL_THRESHOLD, TTL_EXTEND);
    }
    let k = Key::PrincipalTimesStart(holder.clone());
    if e.storage().persistent().has(&k) {
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    }
    k
}
