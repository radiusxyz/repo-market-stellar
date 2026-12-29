use crate::accounting::{
    accrue_draw, actual_cash, add, asset_room, assets, capacity, debt_at, empty_accrual,
    nonnegative, pay_cash, put_debt, ratio, receive_cash, shares, value,
};
use crate::eligibility::{accepts, enter, receipt};
use crate::errors::Error;
use crate::storage::{accrual, addr, bump, cash, debt, deferred_fee, set_accrual, set_cash, Key};
use radius_repo_types::{
    LendingTerms, LiquidationQuote, LiquidationRequest, NavPolicy, TTL_EXTEND, TTL_THRESHOLD,
    VIRTUAL_SHARES,
};
use soroban_sdk::{
    contract, contractimpl, panic_with_error, token, Address, Env, Executable, MuxedAddress, String,
};
use stellar_tokens::fungible::total_supply::{FungibleTotalSupply, TotalSupply};
use stellar_tokens::fungible::{Base, FungibleToken};
use stellar_tokens::vault::{FungibleVault, Vault};

// 같은 엔진의 다른 마켓은 이 볼트의 현금과 수수료를 이동할 수 없음
fn authorize_market(e: &Env, market: &Address) {
    if addr(e, Key::Market) != *market {
        panic_with_error!(e, Error::InvalidContract);
    }
    addr(e, Key::Engine).require_auth();
}

#[contract]
pub struct LendingVault;
#[contractimpl]
impl LendingVault {
    // 대여자 승인으로 시장·수령 정책·현금 SAC를 고정하고 청구권 장부와 지분 메타데이터를 초기화한다.
    #[allow(clippy::too_many_arguments)]
    pub fn __constructor(
        e: Env,
        lender: Address,
        asset: Address,
        market: Address,
        engine: Address,
        registry: Address,
        maturity: u64,
        nav_policy: NavPolicy,
        terms: LendingTerms,
    ) {
        lender.require_auth();
        if terms.apr == 0 || !matches!(terms.year_basis_days, 360 | 365) || terms.fee_bps > 10000 {
            panic_with_error!(&e, Error::InvalidTerms);
        }
        e.storage().instance().set(&Key::Terms, &terms);
        if nav_policy.floor <= 0
            || !matches!(nav_policy.adapter.executable(), Some(Executable::Wasm(_)))
        {
            panic_with_error!(&e, Error::InvalidContract);
        }
        e.storage().instance().set(&Key::NavPolicy, &nav_policy);
        if maturity <= e.ledger().timestamp() {
            panic_with_error!(&e, Error::Matured)
        }
        e.storage().instance().set(&Key::Maturity, &maturity);
        for a in [&engine, &registry] {
            if !matches!(a.executable(), Some(Executable::Wasm(_))) {
                panic_with_error!(&e, Error::InvalidContract)
            }
        }
        if asset.executable() != Some(Executable::StellarAsset) {
            panic_with_error!(&e, Error::UnsupportedAsset)
        }
        e.storage().instance().set(&Key::Lender, &lender);
        e.storage().instance().set(&Key::Market, &market);
        e.storage().instance().set(&Key::Engine, &engine);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage().persistent().set(&Key::Debt, &0i128);
        bump(&e, &Key::Debt);
        set_cash(&e, 0);
        set_accrual(&e, &Key::Accrual, &empty_accrual(&e));
        Vault::set_asset(&e, asset);
        Vault::set_decimals_offset(&e, 6);
        Base::set_metadata(
            &e,
            Vault::decimals(&e),
            String::from_str(&e, "radius Lending Vault"),
            String::from_str(&e, "rlVault"),
        );
    }
    pub fn terms(e: Env) -> LendingTerms {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::Terms).unwrap()
    }
    // 현재 전체 채무: 개별 채무 올림과 달리 전체 원금·가중시각으로 한 번만 내림한다.
    #[allow(non_snake_case)]
    pub fn totalBorrows(e: Env) -> i128 {
        let _ = debt(&e);
        debt_at(
            &e,
            &accrual(&e, &Key::Accrual),
            e.ledger().timestamp(),
            false,
        )
    }
    // 현재 발생 이자에 대한 프로토콜 수수료를 내림 계산한다.
    #[allow(non_snake_case)]
    pub fn accruedFees(e: Env) -> i128 {
        let value = accrual(&e, &Key::Accrual);
        let borrows = debt_at(&e, &value, e.ledger().timestamp(), false);
        ratio(
            &e,
            borrows - value.principal,
            Self::terms(e.clone()).fee_bps as i128,
            10000,
            false,
        )
    }
    // 시장에 고정된 대여자 주소를 조회한다.
    pub fn nav_policy(e: Env) -> NavPolicy {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::NavPolicy).unwrap()
    }
    pub fn maturity(e: Env) -> u64 {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::Maturity).unwrap()
    }
    pub fn lender(e: Env) -> Address {
        addr(&e, Key::Lender)
    }
    // 이 볼트의 지급·정산을 요청할 수 있는 고정 시장 주소를 조회한다.
    pub fn engine(e: Env) -> Address {
        addr(&e, Key::Engine)
    }
    pub fn market(e: Env) -> Address {
        addr(&e, Key::Market)
    }
    // 기부를 제외하고 대여자에게 귀속된 내부 현금 잔고를 반환한다.
    pub fn available_cash(e: Env) -> i128 {
        cash(&e)
    }
    // 아직 정산되지 않은 전체 청구권 장부값을 반환한다.
    pub fn outstanding(e: Env) -> i128 {
        debt(&e)
    }
    // 보유자별 잔여 청구권을 조회한다. 항목이 없으면 0이다.
    pub fn position_due(e: Env, holder: Address) -> i128 {
        let k = Key::Position(holder);
        if e.storage().persistent().has(&k) {
            bump(&e, &k)
        }
        e.storage().persistent().get(&k).unwrap_or(0)
    }
    // 고정 Market만 호출한다. 자체 원금·실행시각 장부로 전달된 만기 채권 증가분을 교차 확인한다.
    pub fn pay_out(e: Env, market: Address, holder: Address, principal: i128, due: i128) {
        authorize_market(&e, &market);
        if principal <= 0 || due < principal || holder == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidAmount)
        }
        if e.ledger().timestamp() >= Self::maturity(e.clone()) {
            panic_with_error!(&e, Error::Matured);
        }
        let old_due = Self::position_due(e.clone(), holder.clone());
        let holder_key = Key::HolderAccrual(holder.clone());
        let old_accrual = if old_due == 0 {
            empty_accrual(&e)
        } else {
            accrual(&e, &holder_key)
        };
        let new_accrual = accrue_draw(&e, &old_accrual, principal);
        let new_due = add(&e, old_due, due);
        if new_due != debt_at(&e, &new_accrual, Self::maturity(e.clone()), true) {
            panic_with_error!(&e, Error::AccountingMismatch);
        }
        let before = cash(&e);
        if principal > before {
            panic_with_error!(&e, Error::InsufficientCash)
        }
        let projected = add(&e, before - principal, add(&e, debt(&e), due));
        let _ = add(&e, projected, 1);
        let total = accrue_draw(&e, &accrual(&e, &Key::Accrual), principal);
        set_accrual(&e, &Key::Accrual, &total);
        set_accrual(&e, &holder_key, &new_accrual);
        set_cash(&e, before - principal);
        put_debt(&e, &holder, old_due, new_due, principal);
        let actual_before = actual_cash(&e);
        let t = token::Client::new(&e, &Vault::query_asset(&e));
        let b = t.balance(&holder);
        t.transfer(&e.current_contract_address(), &holder, &principal);
        if actual_cash(&e) != actual_before - principal
            || t.balance(&holder) != add(&e, b, principal)
        {
            panic_with_error!(&e, Error::TransferMismatch)
        }
    }
    // 전액 정산 직후의 순자산으로 지분 납부액을 계산함. 담보 볼트에 잠긴 지분은 지갑 잔고에 포함되지 않음
    pub fn preview_liquidation_payment(
        e: Env,
        payer: Address,
        amount: i128,
        max_shares: i128,
    ) -> (i128, i128) {
        nonnegative(&e, amount);
        nonnegative(&e, max_shares);
        if amount == 0 || max_shares == 0 {
            return (0, 0);
        }
        let principal = accrual(&e, &Key::Accrual).principal;
        let due = debt(&e);
        let fee = ratio(
            &e,
            due - principal,
            Self::terms(e.clone()).fee_bps as i128,
            10000,
            false,
        );
        let net = add(&e, cash(&e), due - fee);
        let shares = add(&e, TotalSupply::total_supply(&e), VIRTUAL_SHARES);
        let pay = amount.min(net);
        let burn = ratio(&e, pay, shares, add(&e, net, 1), true)
            .min(max_shares)
            .min(Base::balance(&e, &payer));
        let value = ratio(&e, burn, add(&e, net, 1), shares, false).min(pay);
        if value == 0 {
            (0, 0)
        } else {
            (burn, value)
        }
    }
    // 만기 전액 상환만 수납한다. Market 역호출 없이 해당 원금·가중시각을 전체 장부에서 제거한다.
    pub fn settle(
        e: Env,
        market: Address,
        holder: Address,
        payer: Address,
        paid: i128,
        remaining: i128,
    ) {
        authorize_market(&e, &market);
        nonnegative(&e, paid);
        let old = Self::position_due(e.clone(), holder.clone());
        if old == 0 {
            panic_with_error!(&e, Error::UnknownPosition)
        }
        if remaining != 0
            || paid != old
            || payer == e.current_contract_address()
            || e.ledger().timestamp() < Self::maturity(e.clone())
        {
            panic_with_error!(&e, Error::InvalidSettlement)
        }
        payer.require_auth();
        let before = actual_cash(&e);
        token::Client::new(&e, &Vault::query_asset(&e)).transfer(
            &payer,
            &e.current_contract_address(),
            &paid,
        );
        if actual_cash(&e) != add(&e, before, paid) {
            panic_with_error!(&e, Error::TransferMismatch)
        }
        Self::close_debt(&e, holder, old, paid);
    }

    // 전용 마켓만 호출할 수 있음. 기존 settle의 만기 검사와 분리함
    pub fn settle_direct(
        e: Env,
        market: Address,
        request: LiquidationRequest,
        quote: LiquidationQuote,
        prior_cash: i128,
    ) {
        authorize_market(&e, &market);
        let payer = &request.liquidator;
        let old = Self::position_due(e.clone(), request.holder.clone());
        if old <= 0
            || old != debt(&e)
            || quote.due != old
            || quote.lower_cash < 0
            || quote.lower_cash > old
            || quote.cash < 0
            || quote.cash > request.max_cash
            || *payer == e.current_contract_address()
            || actual_cash(&e) != add(&e, prior_cash, quote.lower_cash)
        {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        let rest = old - quote.lower_cash;
        let (burn, credit) =
            Self::preview_liquidation_payment(e.clone(), payer.clone(), rest, request.max_shares);
        if (burn, credit) != (quote.shares_burned, quote.share_payment)
            || quote.cash != rest - credit
        {
            panic_with_error!(&e, Error::AccountingMismatch);
        }
        if burn > 0 {
            // OZ burn이 동일한 호출 범위에서 지분 소유자 승인을 직접 요구함
            TotalSupply::burn(&e, payer, burn);
        } else {
            payer.require_auth();
        }
        if quote.cash > 0 {
            token::Client::new(&e, &Vault::query_asset(&e)).transfer(
                payer,
                &e.current_contract_address(),
                &quote.cash,
            );
        }
        let received = old - credit;
        if actual_cash(&e) != add(&e, prior_cash, received) {
            panic_with_error!(&e, Error::TransferMismatch);
        }
        Self::close_debt(&e, request.holder, old, received);
    }

    fn close_debt(e: &Env, holder: Address, old: i128, paid: i128) {
        let key = Key::HolderAccrual(holder.clone());
        let position = accrual(e, &key);
        let mut total = accrual(e, &Key::Accrual);
        if total.principal < position.principal
            || total.principal_times_start < position.principal_times_start
        {
            panic_with_error!(e, Error::AccountingMismatch);
        }
        total.principal -= position.principal;
        total.principal_times_start = total
            .principal_times_start
            .sub(&position.principal_times_start);
        let next_cash = add(e, cash(&e), paid);
        let _ = add(e, add(e, next_cash, debt(&e) - old), 1);
        set_cash(e, next_cash);
        set_accrual(e, &Key::Accrual, &total);
        e.storage().persistent().remove(&key);
        put_debt(e, &holder, old, 0, paid);
    }
    // 고정 Market이 계산한 상환 수수료를 대여자 현금에서 떼어 전송한다. Market을 재호출하지 않는다.
    // 수령자 trustline 해제 등으로 전송이 실패해도 상환을 막지 않도록 수수료를 보류 장부로 옮긴다.
    // 실제로 전송했으면 true, 보류했으면 false를 반환한다.
    pub fn pay_fee(e: Env, market: Address, recipient: Address, amount: i128) -> bool {
        authorize_market(&e, &market);
        if amount <= 0 || recipient == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        if amount > cash(&e) {
            panic_with_error!(&e, Error::InsufficientCash);
        }
        let before = actual_cash(&e);
        set_cash(&e, cash(&e) - amount);
        let sent = matches!(
            token::Client::new(&e, &Vault::query_asset(&e)).try_transfer(
                &e.current_contract_address(),
                &recipient,
                &amount,
            ),
            Ok(Ok(()))
        );
        if sent {
            if actual_cash(&e) != before - amount {
                panic_with_error!(&e, Error::TransferMismatch);
            }
        } else {
            // 실패한 전송은 롤백되므로 실제 잔고는 그대로여야 한다.
            if actual_cash(&e) != before {
                panic_with_error!(&e, Error::TransferMismatch);
            }
            let k = Key::DeferredFee;
            e.storage()
                .persistent()
                .set(&k, &add(&e, deferred_fee(&e), amount));
            bump(&e, &k);
        }
        sent
    }
    // 보류 중인 프로토콜 수수료 합계를 조회한다.
    pub fn deferred_fees(e: Env) -> i128 {
        deferred_fee(&e)
    }
    // 고정 Market의 요청으로 보류 수수료 전액을 수령자에게 전송한다. 전송 실패 시 보류 상태를 유지한다.
    pub fn claim_deferred_fee(e: Env, market: Address, recipient: Address) -> i128 {
        authorize_market(&e, &market);
        if recipient == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        let amount = deferred_fee(&e);
        if amount == 0 {
            return 0;
        }
        e.storage().persistent().remove(&Key::DeferredFee);
        let before = actual_cash(&e);
        token::Client::new(&e, &Vault::query_asset(&e)).transfer(
            &e.current_contract_address(),
            &recipient,
            &amount,
        );
        if actual_cash(&e) != before - amount {
            panic_with_error!(&e, Error::TransferMismatch);
        }
        amount
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = debt(&e);
        let _ = cash(&e);
        let _ = accrual(&e, &Key::Accrual);
        let _ = deferred_fee(&e);
        // 지분 수량과 총공급량은 OpenZeppelin의 영속 키임. 기한이 있는 위임 한도는 제외함
        let _ = TotalSupply::total_supply(&e);
        let _ = Base::balance(&e, &holder);
        if Self::position_due(e.clone(), holder.clone()) > 0 {
            let _ = accrual(&e, &Key::HolderAccrual(holder));
        }
    }
}
pub struct RepoVault;
impl stellar_tokens::fungible::ContractOverrides for RepoVault {}
impl stellar_tokens::fungible::total_supply::TotalSupplyOverrides for RepoVault {}
impl stellar_tokens::vault::VaultOverrides for RepoVault {}
#[contractimpl]
impl LendingVault {
    // 보유자의 지분을 OpenZeppelin 소각 경로로 처리한다. 현금을 인출하는 redeem과 다르다.
    pub fn burn(e: Env, from: Address, amount: i128) {
        TotalSupply::burn(&e, &from, amount);
    }
    // 위임된 지분 소각을 OpenZeppelin 승인·allowance 경로로 처리한다.
    pub fn burn_from(e: Env, spender: Address, from: Address, amount: i128) {
        TotalSupply::burn_from(&e, &spender, &from, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleToken for LendingVault {
    type ContractType = RepoVault;
    // 기초 자산과 오프셋에 따라 지분 표시 소수 자릿수를 조회한다.
    fn decimals(e: &Env) -> u32 {
        Vault::decimals(e)
    }
    // 수령 자격을 검사한 뒤 지분을 이전한다. 송신자 승인과 잔고 처리는 OpenZeppelin에 위임한다.
    fn transfer(e: &Env, from: Address, to: MuxedAddress, amount: i128) {
        receipt(e, &to.address());
        Base::transfer(e, &from, &to, amount);
    }
    // 수령 자격을 검사한 뒤 allowance를 사용하는 지분 이전을 OpenZeppelin에 위임한다.
    fn transfer_from(e: &Env, spender: Address, from: Address, to: Address, amount: i128) {
        receipt(e, &to);
        Base::transfer_from(e, &spender, &from, &to, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleTotalSupply for LendingVault {}
// OpenZeppelin 기본 Vault는 현금만 평가하므로 여기서는 모든 가격 함수를 현금 + 채권 기준으로 재정의한다.
// All pricing methods are overridden: OZ's default Vault prices cash only.
#[contractimpl(contracttrait)]
impl FungibleVault for LendingVault {
    // LendingVault가 현금으로 사용하는 기초 SAC 주소를 조회한다.
    fn query_asset(e: &Env) -> Address {
        Vault::query_asset(e)
    }
    // 내부 현금 + 현재 발생 채무 - 미정산 수수료를 총자산으로 반환한다.
    fn total_assets(e: &Env) -> i128 {
        assets(e)
    }
    // 자산 수량을 현재 장부 비율에 따라 지분 수량으로 내림 환산한다.
    fn convert_to_shares(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    // 지분 수량을 현재 순자산 기준의 자산 수량으로 내림 환산한다.
    fn convert_to_assets(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    // 입금할 현금에 대해 받을 지분을 내림 계산한다. 자산은 이동하지 않는다.
    fn preview_deposit(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    // 목표 지분 발행에 필요한 현금을 올림 계산한다.
    fn preview_mint(e: &Env, x: i128) -> i128 {
        value(e, x, true)
    }
    // 지정 현금을 인출할 때 소각해야 할 지분 수량을 올림 계산한다.
    fn preview_withdraw(e: &Env, x: i128) -> i128 {
        shares(e, x, true)
    }
    // 소각할 지분으로 받을 현금을 내림 계산한다.
    fn preview_redeem(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    // 수령 자격과 자산·지분의 정수 범위를 고려한 입금 상한을 계산한다.
    fn max_deposit(e: &Env, receiver: Address) -> i128 {
        if !accepts(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        let room = asset_room(e);
        room.min(capacity(
            e,
            i128::MAX - VIRTUAL_SHARES - supply,
            total + 1,
            supply + VIRTUAL_SHARES,
        ))
    }
    // 수령 자격과 정수 범위를 고려한 지분 발행 상한을 계산한다.
    fn max_mint(e: &Env, receiver: Address) -> i128 {
        if !accepts(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        (i128::MAX - VIRTUAL_SHARES - supply).min(capacity(
            e,
            asset_room(e),
            supply + VIRTUAL_SHARES,
            total + 1,
        ))
    }
    // 소유자 지분의 가치와 실제 현금 중 작은 값을 출금 한도로 삼는다.
    fn max_withdraw(e: &Env, owner: Address) -> i128 {
        cash(e).min(value(e, Base::balance(e, &owner), false))
    }
    // 보유 지분과 현재 현금으로 감당할 수 있는 지분 수량 중 작은 값을 반환한다.
    fn max_redeem(e: &Env, owner: Address) -> i128 {
        Base::balance(e, &owner).min(shares(e, cash(e), false))
    }
    // 대여자 현금을 받고 내림 계산한 지분을 발행한다. 실제 현금 증가와 이벤트를 확인한다.
    fn deposit(e: &Env, amount: i128, receiver: Address, from: Address, operator: Address) -> i128 {
        enter(e, &receiver, &from, &operator);
        nonnegative(e, amount);
        if amount > Self::max_deposit(e, receiver.clone()) {
            panic_with_error!(e, Error::Overflow)
        }
        let s = shares(e, amount, false);
        receive_cash(e, &receiver, amount, s, &from, &operator);
        s
    }
    // 목표 지분을 발행하고 올림 계산한 현금을 대여자에게서 받는다.
    fn mint(e: &Env, s: i128, receiver: Address, from: Address, operator: Address) -> i128 {
        enter(e, &receiver, &from, &operator);
        nonnegative(e, s);
        if s > Self::max_mint(e, receiver.clone()) {
            panic_with_error!(e, Error::Overflow)
        }
        let amount = value(e, s, true);
        receive_cash(e, &receiver, amount, s, &from, &operator);
        amount
    }
    // operator 승인으로 지정 현금을 지급하고 필요한 지분을 올림 소각한다.
    // operator와 owner가 다르면 내부 OpenZeppelin 경로에서 지분 allowance를 사용한다.
    fn withdraw(
        e: &Env,
        amount: i128,
        receiver: Address,
        owner: Address,
        operator: Address,
    ) -> i128 {
        operator.require_auth();
        nonnegative(e, amount);
        if amount > Self::max_withdraw(e, owner.clone()) {
            panic_with_error!(e, Error::InsufficientCash)
        }
        let s = shares(e, amount, true);
        pay_cash(e, &receiver, &owner, amount, s, &operator);
        s
    }
    // amount는 소각할 LV 지분 수량이다. operator 승인 후 현금을 내림 지급하며 유휴 현금 한도를 넘을 수 없다.
    fn redeem(e: &Env, amount: i128, receiver: Address, owner: Address, operator: Address) -> i128 {
        operator.require_auth();
        nonnegative(e, amount);
        if amount > Self::max_redeem(e, owner.clone()) {
            panic_with_error!(e, Error::InsufficientCash)
        }
        let assets = value(e, amount, false);
        pay_cash(e, &receiver, &owner, assets, amount, &operator);
        assets
    }
}
