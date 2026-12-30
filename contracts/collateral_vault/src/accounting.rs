use crate::contract::CollateralVault;
use crate::errors::Error;
use crate::events::{ShareBurned, Synced};
use crate::storage::{read, write, Accounting};
use soroban_sdk::{panic_with_error, token, Address, Env, U256};

pub(crate) const SHARE_OFFSET: i128 = 1_000_000;
// 수량이 양수인지 검사한다. 0과 음수는 허용하지 않는다.
pub(crate) fn positive(env: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }
}
// 덧셈 오버플로를 검사하고 범위를 넘으면 거래를 실패시킨다.
pub(crate) fn add(env: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}
// 시장별 배정 목록에서 해당 시장의 위치를 찾는다.
pub(crate) fn market_index(state: &Accounting, market: &Address) -> Option<u32> {
    state
        .allocations
        .iter()
        .position(|a| a.market == *market)
        .map(|i| i as u32)
}
// 예치·인출·잠금·해제·압류의 수량과 대상을 공통 이벤트로 기록한다.
// 볼트의 SAC를 수령자에게 보낸다. 이 실제 전송에서 SAC 승인·동결 또는 지분 수령 정책이 적용된다.
pub(crate) fn transfer_out(env: &Env, to: &Address, amount: i128) {
    token::Client::new(env, &CollateralVault::asset(env.clone())).transfer(
        &env.current_contract_address(),
        to,
        &amount,
    );
}
// 전송 후 실제 보유 잔액이 장부상 총자산과 같은지 확인한다.
pub(crate) fn check_total(env: &Env, expected: i128) {
    if CollateralVault::total_assets(env.clone()) != expected {
        panic_with_error!(env, Error::TransferMismatch);
    }
}

// 조회와 동기화에 같은 손실 배분을 적용함. 장부 저장과 이벤트 발행은 sync에서만 수행함
pub(crate) fn reconciled(env: &Env) -> (Accounting, Synced, Option<ShareBurned>) {
    let mut state = read(env);
    let actual = CollateralVault::total_assets(env.clone());
    if actual < 0 {
        panic_with_error!(env, Error::TransferMismatch);
    }
    let surplus = (actual - state.total).max(0);
    let shortfall = (state.total - actual).max(0);
    let mut burn = None;
    if shortfall > 0 && state.free > 0 {
        // 회수 전 환율로 자유 담보를 먼저 차감함. 출금과 같은 올림으로 잠금 지분을 보호함
        let available = assets(env, &state, state.free);
        let burned = if shortfall > available {
            // 최소 자산 단위 미만의 자유 지분까지 소진한 뒤에만 잠금 지분이 손실을 부담함
            state.free
        } else {
            shares(env, &state, shortfall, true)
        };
        state.free -= burned;
        state.supply -= burned;
        burn = Some(ShareBurned {
            owner: CollateralVault::owner(env.clone()),
            assets: shortfall.min(available),
            shares: burned,
        });
    }
    // 초과 손실은 모든 잠금 지분에 동일한 환율로 반영함. 배정 비율과 검사 대상은 유지함
    state.total = actual;
    (state, Synced { surplus, shortfall }, burn)
}

pub(crate) fn sync(env: &Env) -> (Accounting, i128, i128) {
    let (state, change, burn) = reconciled(env);
    write(env, &state);
    if let Some(event) = burn {
        event.publish(env);
    }
    if change.surplus != 0 || change.shortfall != 0 {
        change.publish(env);
    }
    (state, change.surplus, change.shortfall)
}

// ERC-4626의 가상 자산 1·가상 지분 10^6을 적용하고 U256으로 중간 곱셈을 보호함
pub(crate) fn ratio(env: &Env, amount: i128, numerator: U256, denominator: U256, up: bool) -> i128 {
    if amount < 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }
    let product = U256::from_u128(env, amount as u128).mul(&numerator);
    let divisor = denominator;
    let q = product.div(&divisor);
    let q = if up && product != q.mul(&divisor) {
        q.add(&U256::from_u128(env, 1))
    } else {
        q
    };
    q.to_u128()
        .and_then(|n| i128::try_from(n).ok())
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}
pub(crate) fn shares(env: &Env, state: &Accounting, amount: i128, up: bool) -> i128 {
    ratio(
        env,
        amount,
        U256::from_u128(env, state.supply as u128).add(&U256::from_u128(env, SHARE_OFFSET as u128)),
        U256::from_u128(env, state.total as u128).add(&U256::from_u128(env, 1)),
        up,
    )
}
pub(crate) fn assets(env: &Env, state: &Accounting, amount: i128) -> i128 {
    ratio(
        env,
        amount,
        U256::from_u128(env, state.total as u128).add(&U256::from_u128(env, 1)),
        U256::from_u128(env, state.supply as u128).add(&U256::from_u128(env, SHARE_OFFSET as u128)),
        false,
    )
}

// 채무가 있는 동안에는 전액 클로백 뒤에도 배정 항목이 남음.
// 환산 가치가 0인 배정도 잔여 자산 회수 대상에서 제외함.
fn no_claims(state: &Accounting) -> bool {
    state.supply == 0 && state.free == 0 && state.allocations.is_empty()
}

pub(crate) fn withdrawable(env: &Env, state: &Accounting) -> i128 {
    if no_claims(state) {
        state.total
    } else {
        assets(env, state, state.free)
    }
}

// 지분 없이 직접 수령한 자산은 소각 없이 인출함. 잠금·예치에 쓰는 환산식은 유지함.
pub(crate) fn withdrawal_shares(env: &Env, state: &Accounting, amount: i128) -> i128 {
    if amount > 0 && amount <= state.total && no_claims(state) {
        return 0;
    }
    shares(env, state, amount, true)
}

pub(crate) fn live(env: &Env) -> Accounting {
    reconciled(env).0
}
pub(crate) fn debit_allocation(env: Env, market: Address, amount: i128) -> Accounting {
    let (mut state, _, _) = sync(&env);
    let i = market_index(&state, &market)
        .unwrap_or_else(|| panic_with_error!(&env, Error::InsufficientAllocation));
    let mut a = state.allocations.get(i).unwrap();
    let burned = shares(&env, &state, amount, true);
    if burned > a.amount {
        panic_with_error!(&env, Error::InsufficientAllocation);
    }
    a.amount -= burned;
    if a.amount == 0 {
        state.allocations.remove(i);
    } else {
        state.allocations.set(i, a);
    }
    state.total -= amount;
    state.supply -= burned;
    ShareBurned {
        owner: CollateralVault::owner(env.clone()),
        assets: amount,
        shares: burned,
    }
    .publish(&env);
    state
}
