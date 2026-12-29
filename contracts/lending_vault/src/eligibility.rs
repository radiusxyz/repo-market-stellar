use crate::contract::LendingVault;
use crate::dependencies::RegistryClient;
use crate::errors::Error;
use crate::storage::{addr, Key};
use radius_repo_types::{NavClient, NavPolicy};
use soroban_sdk::{panic_with_error, Address, Env};

// MarketFactory의 지분 수령 정책을 조회한다.
pub(crate) fn eligible(e: &Env, to: &Address) -> bool {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_receive(&e.current_contract_address(), to)
}
// 수령 자격이 없는 주소로의 지분 발행·이전을 거부한다.
pub(crate) fn receipt(e: &Env, to: &Address) {
    if !eligible(e, to) {
        panic_with_error!(e, Error::Ineligible)
    }
}
// 고정 가격으로 대체하지 않는다. 상환·환매에서는 호출하지 않는다.
pub(crate) fn nav_open(e: &Env) -> bool {
    let policy: NavPolicy = e.storage().instance().get(&Key::NavPolicy).unwrap();
    matches!(NavClient::new(e, &policy.adapter).try_get_price(), Ok(Ok(price)) if price > 0 && price >= policy.floor)
}
// 입금 자금 출처와 지분 수령자는 모두 고정 대여자만 허용한다. 대여자·별도 operator 승인과 지분 수령 자격을 검사한다.
pub(crate) fn enter(e: &Env, receiver: &Address, from: &Address, operator: &Address) {
    if e.ledger().timestamp()
        >= e.storage()
            .instance()
            .get::<_, u64>(&Key::Maturity)
            .unwrap()
    {
        panic_with_error!(e, Error::Matured)
    }
    if *from != addr(e, Key::Lender) || *receiver != addr(e, Key::Lender) {
        panic_with_error!(e, Error::NotLenderAccount)
    }
    from.require_auth();
    if operator != from {
        operator.require_auth();
    }
    receipt(e, receiver);
    if !nav_open(e) {
        panic_with_error!(e, Error::NavUnavailable);
    }
}
// 신규 입금을 받을 수 있는 수령자인지 판단한다. 조건 확인 순서는 max_deposit·max_mint와 같다.
pub(crate) fn accepts(e: &Env, receiver: &Address) -> bool {
    *receiver == addr(e, Key::Lender)
        && e.ledger().timestamp() < LendingVault::maturity(e.clone())
        && eligible(e, receiver)
        && nav_open(e)
}
