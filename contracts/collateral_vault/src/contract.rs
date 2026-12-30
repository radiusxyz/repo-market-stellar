use crate::accounting::{
    add, assets, check_total, debit_allocation, live, market_index, positive, shares, sync,
    transfer_out, withdrawable, withdrawal_shares,
};
use crate::dependencies::{AssetConfig, AssetKind, LowerVaultClient, MarketRegistryClient};
use crate::errors::Error;
use crate::events::{movement, ShareBurned, ShareMinted};
use crate::storage::{address, read, write, Accounting, Allocation, Key, MAX_ALLOCATIONS};
use soroban_sdk::{
    contract, contractimpl, panic_with_error, token, Address, Env, Executable, String, Vec,
};

// 대상이 WASM 컨트랙트인지 확인한다. 일반 계정이나 SAC 주소는 이 검사에서 거부한다.
pub(crate) fn contract_address(env: &Env, who: &Address) {
    if !matches!(who.executable(), Some(Executable::Wasm(_))) {
        panic_with_error!(env, Error::InvalidContract);
    }
}
// 등록 시장의 담보 자산이 이 볼트 자산과 같은지 확인한 후 해당 시장의 승인을 요구한다.
pub(crate) fn market_auth(env: &Env, market: &Address) {
    let registry = MarketRegistryClient::new(env, &address(env, Key::MarketFactory));
    if registry.market_asset(market) != Some(address(env, Key::Asset)) {
        panic_with_error!(env, Error::UnknownMarket);
    }
    let engine = registry.market_engine(market);
    contract_address(env, &engine);
    engine.require_auth();
}

#[contract]
pub struct CollateralVault;

#[contractimpl]
impl CollateralVault {
    // 소유자 승인을 받고 연결 컨트랙트와 자산 출처·깊이를 검사한 뒤 빈 담보 장부를 만든다.
    pub fn __constructor(
        env: Env,
        owner: Address,
        asset: Address,
        router: Address,
        market_factory: Address,
    ) {
        owner.require_auth();
        contract_address(&env, &router);
        contract_address(&env, &market_factory);
        let cfg = MarketRegistryClient::new(&env, &market_factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&env, Error::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => {
                if asset != cfg.base_asset
                    || cfg.depth != 0
                    || asset.executable() != Some(Executable::StellarAsset)
                {
                    panic_with_error!(&env, Error::UnsupportedAsset);
                }
            }
            AssetKind::LendingShare => {
                contract_address(&env, &asset);
                if cfg.depth == 0
                    || cfg.depth >= 3
                    || cfg.base_asset.executable() != Some(Executable::StellarAsset)
                {
                    panic_with_error!(&env, Error::UnsupportedAsset);
                }
            }
        }
        env.storage().instance().set(&Key::Owner, &owner);
        env.storage().instance().set(&Key::Asset, &asset);
        env.storage().instance().set(&Key::Router, &router);
        env.storage()
            .instance()
            .set(&Key::MarketFactory, &market_factory);
        env.storage().instance().set(&Key::AssetConfig, &cfg);
        write(
            &env,
            &Accounting {
                supply: 0,
                free: 0,
                total: 0,
                allocations: Vec::new(&env),
            },
        );
    }
    // 이 담보 볼트에 고정된 소유자 주소를 반환한다.
    pub fn owner(env: Env) -> Address {
        address(&env, Key::Owner)
    }
    // 이 담보 볼트가 보관하는 토큰 컨트랙트 주소를 반환한다.
    pub fn asset(env: Env) -> Address {
        address(&env, Key::Asset)
    }
    // 배포 시 연결한 Router 주소를 반환한다.
    pub fn router(env: Env) -> Address {
        address(&env, Key::Router)
    }
    // 자산·시장 출처를 확인하는 MarketFactory 주소를 반환한다.
    pub fn market_factory(env: Env) -> Address {
        address(&env, Key::MarketFactory)
    }
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    pub fn asset_config(env: Env) -> AssetConfig {
        env.storage().instance().get(&Key::AssetConfig).unwrap()
    }
    // 토큰 컨트랙트가 보고하는 실제 잔고를 반환한다. 기록 총액과 다를 수 있다.
    pub fn total_assets(env: Env) -> i128 {
        token::Client::new(&env, &Self::asset(env.clone())).balance(&env.current_contract_address())
    }
    // CV 자체가 비양도성 지분 토큰이며 소유자만 지분을 보유함
    pub fn name(env: Env) -> String {
        String::from_str(&env, "Radius Collateral Vault")
    }
    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "rcVAULT")
    }
    pub fn decimals(env: Env) -> u32 {
        token::Client::new(&env, &Self::asset(env.clone()))
            .decimals()
            .checked_add(6)
            .unwrap_or_else(|| panic_with_error!(&env, Error::Overflow))
    }
    pub fn total_supply(env: Env) -> i128 {
        live(&env).supply
    }
    pub fn balance(env: Env, id: Address) -> i128 {
        if id == Self::owner(env.clone()) {
            Self::total_supply(env)
        } else {
            0
        }
    }
    pub fn free_shares(env: Env) -> i128 {
        live(&env).free
    }
    pub fn allocated_shares(env: Env, market: Address) -> i128 {
        let state = read(&env);
        market_index(&state, &market)
            .map(|i| state.allocations.get(i).unwrap().amount)
            .unwrap_or(0)
    }
    pub fn convert_to_assets(env: Env, amount: i128) -> i128 {
        assets(&env, &live(&env), amount)
    }
    pub fn convert_to_shares(env: Env, amount: i128) -> i128 {
        shares(&env, &live(&env), amount, false)
    }
    pub fn preview_deposit(env: Env, amount: i128) -> i128 {
        Self::convert_to_shares(env, amount)
    }
    pub fn preview_withdraw(env: Env, amount: i128) -> i128 {
        withdrawal_shares(&env, &live(&env), amount)
    }
    // EVM CV와 같이 일반 전송을 금지하며 외부 burn으로 담보 검사를 우회할 수 없음
    pub fn transfer(env: Env, _from: Address, _to: Address, _amount: i128) {
        panic_with_error!(&env, Error::SharesNotTransferable);
    }
    pub fn transfer_from(env: Env, _spender: Address, _from: Address, _to: Address, _amount: i128) {
        panic_with_error!(&env, Error::SharesNotTransferable);
    }
    // 마지막으로 동기화한 장부 총액을 조회한다.
    pub fn recorded_total(env: Env) -> i128 {
        read(&env).total
    }
    // 동기화 직전 장부의 자유 담보. Router가 이번 순손실 중 마켓 부담액을 구할 때 사용함
    pub fn recorded_free(env: Env) -> i128 {
        withdrawable(&env, &read(&env))
    }
    // 인출 가능한 수량임. 지분 없는 잔액은 인출할 수 있지만 그대로 잠글 수는 없음
    pub fn unencumbered(env: Env) -> i128 {
        withdrawable(&env, &live(&env))
    }
    // 외부 호환 API: 지분 배정을 현재 기초 자산 단위로 환산함 — 0가치 배정도 최종 검사 대상으로 유지
    pub fn allocations(env: Env) -> Vec<Allocation> {
        let state = live(&env);
        let mut result = state.allocations.clone();
        for i in 0..result.len() {
            let mut a = result.get(i).unwrap();
            a.amount = assets(&env, &state, a.amount);
            result.set(i, a);
        }
        result
    }
    // 특정 시장에 배정된 수량을 반환한다. 배정이 없으면 0이다.
    pub fn allocation(env: Env, market: Address) -> i128 {
        let state = live(&env);
        market_index(&state, &market)
            .map(|i| assets(&env, &state, state.allocations.get(i).unwrap().amount))
            .unwrap_or(0)
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(env: Env) {
        let _ = read(&env);
    }
    // 누구나 실제 잔고와 장부를 동기화하고 (잉여, 부족액)을 조회할 수 있다.
    pub fn sync_balance(env: Env) -> (i128, i128) {
        let (_, surplus, shortfall) = sync(&env);
        (surplus, shortfall)
    }
    // 소유자 승인으로 토큰을 받아 자유 담보에 더한다. 전송 전후 실제 잔고가 예상값과 같은지도 검사한다.
    pub fn deposit(env: Env, amount: i128) {
        positive(&env, amount);
        let (state, _) = receive_deposit(&env, amount);
        write(&env, &state);
    }

    // 동일 금액을 예치·잠금할 때는 이번에 발행한 지분만 배정함.
    // 예치 후 환율로 재환산하면 최소 지분 한 단위가 부족하거나 기존 자유 지분을 쓸 수 있음.
    pub fn deposit_and_lock(env: Env, market: Address, amount: i128) {
        positive(&env, amount);
        authorize_lock(&env, &market);
        let (state, minted) = receive_deposit(&env, amount);
        let value = assets(&env, &state, minted);
        allocate(&env, state, market, minted, value);
    }
    // 소유자 승인으로 자유 담보만 인출한다. 잠긴 배정분은 인출할 수 없고 SAC 동결 시 전송도 실패한다.
    pub fn withdraw(env: Env, amount: i128) {
        // CV 호출 종료 후 Router가 최종 건전성을 검사한다. 직접 출금은 허용하지 않는다.
        Self::router(env.clone()).require_auth();
        positive(&env, amount);
        let owner = Self::owner(env.clone());
        owner.require_auth();
        let (mut state, _, _) = sync(&env);
        let burned = withdrawal_shares(&env, &state, amount);
        if burned > state.free || burned > state.supply {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        if burned > 0 {
            state.free -= burned;
            state.supply -= burned;
            ShareBurned {
                owner: owner.clone(),
                assets: amount,
                shares: burned,
            }
            .publish(&env);
        }
        state.total -= amount;
        transfer_out(&env, &owner, amount);
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "withdrawn", None, Some(owner), amount);
    }
    // 자유 CV 지분을 내림 환산해 반환함 — 0자산 지분도 소각 가능하며 Router 최종 검사는 필수
    pub fn redeem(env: Env, amount: i128) {
        Self::router(env.clone()).require_auth();
        let owner = Self::owner(env.clone());
        owner.require_auth();
        positive(&env, amount);
        let (mut state, _, _) = sync(&env);
        if amount > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        let returned = assets(&env, &state, amount);
        state.free -= amount;
        state.supply -= amount;
        state.total -= returned;
        if returned > 0 {
            transfer_out(&env, &owner, returned);
        }
        check_total(&env, state.total);
        write(&env, &state);
        ShareBurned {
            owner: owner.clone(),
            assets: returned,
            shares: amount,
        }
        .publish(&env);
        movement(&env, "redeemed", None, Some(owner), returned);
    }
    // 고정 Router와 소유자 승인으로 자유 담보를 등록 시장에 배정한다. 활성 배정은 최대 10개다.
    pub fn lock(env: Env, market: Address, amount: i128) {
        positive(&env, amount);
        authorize_lock(&env, &market);
        Self::owner(env.clone()).require_auth();
        let (state, _, _) = sync(&env);
        let locked = shares(&env, &state, amount, true);
        allocate(&env, state, market, locked, amount);
    }
    // lock의 반대 동작: 해당 시장 승인으로 배정분을 자유 담보로 되돌린다. 토큰 인출은 별도다.
    pub fn unlock(env: Env, market: Address) {
        market_auth(&env, &market);
        let (mut state, _, _) = sync(&env);
        // 회수로 가치가 0이 되어도 지분 배정은 유지되므로 상환 시 해제함
        if let Some(i) = market_index(&state, &market) {
            let a = state.allocations.get(i).unwrap();
            state.allocations.remove(i);
            state.free = add(&env, state.free, a.amount);
            write(&env, &state);
            movement(
                &env,
                "released",
                Some(market),
                None,
                assets(&env, &state, a.amount),
            );
        }
    }
    // 하위 LV의 현금은 현재 마켓 LV로 직접 수령함. 소각한 지분은 해당 마켓 할당에서만 차감함
    pub fn collect_lower(env: Env, market: Address, recipient: Address, cash: i128, spent: i128) {
        positive(&env, cash);
        positive(&env, spent);
        market_auth(&env, &market);
        let owner = env.current_contract_address();
        if Self::asset_config(env.clone()).kind != AssetKind::LendingShare || recipient == owner {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let state = debit_allocation(env.clone(), market.clone(), spent);
        let lv = LowerVaultClient::new(&env, &Self::asset(env.clone()));
        if lv.withdraw(&cash, &recipient, &owner, &owner) != spent {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "lower_cash", Some(market), Some(recipient), spent);
    }
    // 해당 시장의 승인으로 그 배정분 한도에서 수령자에게 실제 토큰을 전송한다. 다른 시장 담보는 건드리지 않는다.
    pub fn seize(env: Env, market: Address, recipient: Address, amount: i128) {
        positive(&env, amount);
        market_auth(&env, &market);
        if recipient == env.current_contract_address() {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let cfg = Self::asset_config(env.clone());
        if cfg.kind == AssetKind::LendingShare
            && !MarketRegistryClient::new(&env, &Self::market_factory(env.clone()))
                .can_receive(&Self::asset(env.clone()), &recipient)
        {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let state = debit_allocation(env.clone(), market.clone(), amount);
        transfer_out(&env, &recipient, amount);
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "seized", Some(market), Some(recipient), amount);
    }
}

// 원장 잔액과 동기화한 뒤 전송 전 환율로 지분을 발행함. 호출자가 최종 상태를 한 번 저장함
fn receive_deposit(env: &Env, amount: i128) -> (Accounting, i128) {
    let owner = CollateralVault::owner(env.clone());
    owner.require_auth();
    let (mut state, _, _) = sync(env);
    let minted = shares(env, &state, amount, false);
    if minted == 0 {
        panic_with_error!(env, Error::ZeroShares);
    }
    let total = add(env, state.total, amount);
    let client = token::Client::new(env, &CollateralVault::asset(env.clone()));
    client.transfer(&owner, env.current_contract_address(), &amount);
    if client.balance(&env.current_contract_address()) != total {
        panic_with_error!(env, Error::TransferMismatch);
    }
    state.total = total;
    state.supply = add(env, state.supply, minted);
    state.free = add(env, state.free, minted);
    ShareMinted {
        owner,
        assets: amount,
        shares: minted,
    }
    .publish(env);
    movement(env, "deposited", None, None, amount);
    (state, minted)
}

fn authorize_lock(env: &Env, market: &Address) {
    CollateralVault::router(env.clone()).require_auth();
    let registry = MarketRegistryClient::new(env, &CollateralVault::market_factory(env.clone()));
    if registry.market_asset(market) != Some(CollateralVault::asset(env.clone())) {
        panic_with_error!(env, Error::UnknownMarket);
    }
    contract_address(env, &registry.market_engine(market));
}

fn allocate(env: &Env, mut state: Accounting, market: Address, locked: i128, value: i128) {
    if locked == 0 {
        panic_with_error!(env, Error::ZeroShares);
    }
    if locked > state.free {
        panic_with_error!(env, Error::InsufficientFree);
    }
    if let Some(i) = market_index(&state, &market) {
        let mut a = state.allocations.get(i).unwrap();
        a.amount = add(env, a.amount, locked);
        state.allocations.set(i, a);
    } else {
        if state.allocations.len() >= MAX_ALLOCATIONS {
            panic_with_error!(env, Error::AllocationLimit);
        }
        let i = state
            .allocations
            .iter()
            .position(|a| a.market > market)
            .map(|i| i as u32)
            .unwrap_or(state.allocations.len());
        state.allocations.insert(
            i,
            Allocation {
                market: market.clone(),
                amount: locked,
            },
        );
    }
    state.free -= locked;
    write(env, &state);
    movement(env, "locked", Some(market), None, value);
}
