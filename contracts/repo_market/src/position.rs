use crate::errors::Error;
use radius_repo_types::*;
use soroban_sdk::{Address, Env, U256};

// Ethereum isMatured와 같은 경계: 정확한 만기부터 신규 차입을 닫고 상환을 연다.
pub(crate) fn is_matured(e: &Env, c: &MarketConfig) -> bool {
    e.ledger().timestamp() >= c.params.maturity
}
// 모든 단계는 Factory가 고정한 최하단 NAV 정책을 사용한다. 조회 실패도 진입 불가로 처리한다.
pub(crate) fn nav_above_floor(e: &Env, c: &MarketConfig) -> bool {
    let policy = LendingClient::new(e, &c.lending_vault).nav_policy();
    matches!(NavClient::new(e, &policy.adapter).try_get_price(), Ok(Ok(price)) if price > 0 && price >= policy.floor)
}
// 보유자와 시장 담보에 해당하는 정식 볼트를 찾는다. 미배포 상태는 거부한다.
pub(crate) fn vault(e: &Env, c: &MarketConfig, holder: &Address) -> Address {
    VaultFactoryClient::new(e, &c.vault_factory)
        .vault_of(holder, &c.params.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral))
}
// 현재 지분 또는 자신의 지분 볼트 잔고를 확인한다. 최초 대여자 주소만으로 판정하지 않는다.
pub(crate) fn claim(e: &Env, c: &MarketConfig, who: &Address) -> bool {
    let lv = LendingClient::new(e, &c.lending_vault);
    if lv.balance(who) > 0 {
        return true;
    }
    match VaultFactoryClient::new(e, &c.vault_factory).vault_of(who, &c.lending_vault) {
        Some(v) => lv.balance(&v) > 0,
        None => false,
    }
}
// 원금·시간 가중합으로 전체 이자를 한 번만 올림한다.
pub(crate) fn draw_debt(e: &Env, c: &MarketConfig, principal: i128, ps: &U256, at: u64) -> i128 {
    let elapsed = U256::from_u128(e, principal as u128)
        .mul(&U256::from_u128(e, at.min(c.params.maturity) as u128))
        .sub(ps);
    let numerator = elapsed.mul(&U256::from_u128(e, c.params.apr as u128));
    let denominator = U256::from_u128(e, 10000 * c.params.year_basis_days as u128 * 86400);
    let q = numerator.div(&denominator);
    let interest = q
        .to_u128()
        .and_then(|n| i128::try_from(n).ok())
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow));
    add(
        e,
        principal,
        if numerator != q.mul(&denominator) {
            add(e, interest, 1)
        } else {
            interest
        },
    )
}
