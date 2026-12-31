use crate::errors::{valid, Error};
use crate::events::ConfigChanged;
use crate::storage::{read, Key};
use radius_repo_types::{
    bump, CollateralProfile, LendingPolicy, NavClient, NavPolicy, ProtocolPolicy,
    GRACE_PERIOD_FLOOR, MAX_LIQUIDATION_DISCOUNT_BPS, MAX_PERIOD, TTL_EXTEND, TTL_THRESHOLD,
};
use soroban_sdk::{contract, contractimpl, panic_with_error, token, Address, Env, Executable, Vec};

// 신규 마켓의 기본 수령자 설정 시 검사할 현금 SAC 목록. 자산별 상세 정책은 기존 영속 키에 둠.
fn lending_assets(e: &Env) -> Vec<Address> {
    e.storage()
        .instance()
        .get(&Key::LendingAssets)
        .unwrap_or_else(|| Vec::new(e))
}

fn check_recipient(e: &Env, cash: &Address, recipient: &Address) {
    valid(
        e,
        matches!(
            token::StellarAssetClient::new(e, cash).try_authorized(recipient),
            Ok(Ok(true))
        ) && radius_repo_types::excludes_cash_issuer(e, cash, recipient),
    );
}

#[contract]
pub struct ProtocolConfig;
// V1: 접근 시 TTL 연장. 미사용 키·코드의 주기적 연장과 복원은 별도 운영 저장소의 radius-keepers storage가 담당
pub(crate) fn admin(e: &Env) {
    let a: Address = e.storage().instance().get(&Key::Admin).unwrap();
    a.require_auth();
}
pub(crate) fn sac(e: &Env, a: &Address) {
    if a.executable() != Some(Executable::StellarAsset) {
        panic_with_error!(e, Error::UnsupportedAsset);
    }
}
pub(crate) fn contract_address(e: &Env, a: &Address) {
    valid(e, matches!(a.executable(), Some(Executable::Wasm(_))));
}
pub(crate) fn changed(e: &Env) {
    let mut p: ProtocolPolicy = e.storage().instance().get(&Key::Policy).unwrap();
    p.revision = p
        .revision
        .checked_add(1)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    e.storage().instance().set(&Key::Policy, &p);
    bump(e);
    ConfigChanged {
        revision: p.revision,
    }
    .publish(e);
}
// 상한 변경으로 기존 단계의 차입 LTV에 허용 가능한 청산 임계값이 없어지면 저장하지 않음
pub(crate) fn check_cap(e: &Env, asset: &Address, cap: u32, discount: u32) {
    valid(e, cap > 1 && cap <= 10_000 - discount);
    for depth in 1..=3 {
        if let Some(ltv) = ProtocolConfig::borrow_ltv(e.clone(), asset.clone(), depth) {
            valid(e, ltv < cap);
        }
    }
}
#[contractimpl]
impl ProtocolConfig {
    // 누구나 등록 자산의 정책·모든 단계 LTV를 연장할 수 있다. 값·버전·권한은 변경하지 않음
    pub fn keep_alive(e: Env, asset: Address) {
        let lending = Self::lending_policy(e.clone(), asset.clone());
        let collateral = Self::collateral_profile(e.clone(), asset.clone());
        if lending.is_none() && collateral.is_none() {
            panic_with_error!(&e, Error::NotListed);
        }
        let _: Option<u32> = read(&e, &Key::LltvCap(asset.clone()));
        let _: Option<NavPolicy> = read(&e, &Key::Nav(asset.clone()));
        for depth in 1..=3 {
            let _: Option<u32> = read(&e, &Key::Ltv(asset.clone(), depth));
        }
    }
    // 관리자 서명으로 초기화한다. 운영 LTV·자산 목록은 자동으로 만들지 않는다.
    pub fn __constructor(e: Env, admin_address: Address, max_depth: u32) {
        admin_address.require_auth();
        valid(&e, max_depth > 0 && max_depth <= 3);
        e.storage().instance().set(&Key::Admin, &admin_address);
        e.storage().instance().set(
            &Key::Policy,
            &ProtocolPolicy {
                max_term: 0,
                max_apr: 0,
                fee_bps: 0,
                fee_recipient: None,
                max_rehypothecation_depth: max_depth,
                revision: 0,
                min_grace_period: 0,
                max_grace_period: 0,
                lender_priority_period: 0,
            },
        );
        bump(&e);
    }
    pub fn policy(e: Env) -> ProtocolPolicy {
        bump(&e);
        e.storage().instance().get(&Key::Policy).unwrap()
    }
    // 이후 생성될 마켓의 기본값만 설정함. 기존 마켓은 저장한 수령자와 요율을 유지함.
    pub fn set_fee(e: Env, fee_bps: u32, recipient: Option<Address>) {
        admin(&e);
        valid(
            &e,
            fee_bps <= 10_000 && (fee_bps == 0 || recipient.is_some()),
        );
        let mut p = Self::policy(e.clone());
        if let Some(next) = &recipient {
            let assets = lending_assets(&e);
            valid(&e, !assets.is_empty());
            for cash in assets {
                check_recipient(&e, &cash, next);
            }
        }
        p.fee_bps = fee_bps;
        p.fee_recipient = recipient;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    // 최대 만기는 운영자가 명시한다. 기존 시장의 만기에는 소급하지 않는다.
    pub fn set_max_term(e: Env, max_term: u64) {
        admin(&e);
        valid(&e, max_term > 0);
        let mut p = Self::policy(e.clone());
        p.max_term = max_term;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    // 신규 시장 금리 상한(bps). 기존 시장 금리는 변경하지 않는다.
    pub fn set_max_apr(e: Env, max_apr: u32) {
        admin(&e);
        valid(&e, max_apr > 0);
        let mut p = Self::policy(e.clone());
        p.max_apr = max_apr;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    // 신규 기초 마켓이 고를 수 있는 유예 기간 범위(초). 기존 시장의 기한은 바꾸지 않는다.
    pub fn set_grace_period_bounds(e: Env, min: u64, max: u64) {
        admin(&e);
        valid(
            &e,
            GRACE_PERIOD_FLOOR <= min && min <= max && max <= MAX_PERIOD,
        );
        let mut p = Self::policy(e.clone());
        p.min_grace_period = min;
        p.max_grace_period = max;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    // 신규 기초 마켓에 고정할 대여자 우선 기간(초). 재담보 마켓은 하위 마켓 값을 물려받는다.
    pub fn set_lender_priority_period(e: Env, period: u64) {
        admin(&e);
        valid(&e, period <= MAX_PERIOD);
        let mut p = Self::policy(e.clone());
        p.lender_priority_period = period;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    pub fn set_max_depth(e: Env, max_depth: u32) {
        admin(&e);
        valid(&e, max_depth > 0 && max_depth <= 3);
        let mut p = Self::policy(e.clone());
        p.max_rehypothecation_depth = max_depth;
        e.storage().instance().set(&Key::Policy, &p);
        changed(&e);
    }
    // min_debt는 자산 최소 단위. ACT/360 또는 ACT/365 Fixed를 지원한다.
    pub fn set_lending_asset(e: Env, asset: Address, policy: LendingPolicy) {
        admin(&e);
        sac(&e, &asset);
        valid(
            &e,
            policy.min_debt > 0 && matches!(policy.day_count_basis, 360 | 365),
        );
        let mut assets = lending_assets(&e);
        if !assets.contains(&asset) {
            // 수령자 변경 한 번에 필요한 SAC 조회 수를 제한함.
            valid(&e, assets.len() < 16);
            if let Some(recipient) = Self::policy(e.clone()).fee_recipient {
                check_recipient(&e, &asset, &recipient);
            }
            assets.push_back(asset.clone());
            e.storage().instance().set(&Key::LendingAssets, &assets);
        }
        let k = Key::Lending(asset);
        e.storage().persistent().set(&k, &policy);
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        changed(&e);
    }
    pub fn lending_policy(e: Env, asset: Address) -> Option<LendingPolicy> {
        read(&e, &Key::Lending(asset))
    }
    pub fn remove_lending_asset(e: Env, asset: Address) {
        admin(&e);
        let k = Key::Lending(asset.clone());
        if !e.storage().persistent().has(&k) {
            panic_with_error!(&e, Error::NotListed);
        }
        e.storage().persistent().remove(&k);
        let mut assets = lending_assets(&e);
        if let Some(index) = assets.first_index_of(&asset) {
            assets.remove(index);
            e.storage().instance().set(&Key::LendingAssets, &assets);
        }
        changed(&e);
    }
    // 주소가 WASM 계약인지 검사한다. Factory 연결은 시장 생성 때, 가격 페어는 실제 대출 평가 때 검증한다.
    pub fn set_collateral(e: Env, asset: Address, profile: CollateralProfile) {
        admin(&e);
        sac(&e, &asset);
        contract_address(&e, &profile.collateral_vault_factory);
        contract_address(&e, &profile.price_adapter);
        contract_address(&e, &profile.participants);
        valid(
            &e,
            profile.liquidation_discount_bps > 0
                && profile.liquidation_discount_bps <= MAX_LIQUIDATION_DISCOUNT_BPS,
        );
        let cap = read::<u32>(&e, &Key::LltvCap(asset.clone()))
            .unwrap_or(10_000 - profile.liquidation_discount_bps);
        check_cap(&e, &asset, cap, profile.liquidation_discount_bps);
        let k = Key::Collateral(asset);
        e.storage().persistent().set(&k, &profile);
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        changed(&e);
    }
    pub fn collateral_profile(e: Env, asset: Address) -> Option<CollateralProfile> {
        read(&e, &Key::Collateral(asset))
    }
    // 관리자 지정 상한이 없으면 기존 정책과 같은 100% − 청산 할인율을 사용함
    pub fn liquidation_ltv_cap(e: Env, asset: Address) -> Option<u32> {
        let profile = Self::collateral_profile(e.clone(), asset.clone())?;
        Some(
            read::<u32>(&e, &Key::LltvCap(asset))
                .unwrap_or(10_000 - profile.liquidation_discount_bps),
        )
    }
    pub fn set_liquidation_ltv_cap(e: Env, asset: Address, cap: Option<u32>) {
        admin(&e);
        let profile = Self::collateral_profile(e.clone(), asset.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NotListed));
        let discount = profile.liquidation_discount_bps;
        check_cap(&e, &asset, cap.unwrap_or(10_000 - discount), discount);
        let key = Key::LltvCap(asset);
        if let Some(value) = cap {
            e.storage().persistent().set(&key, &value);
            e.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        } else {
            e.storage().persistent().remove(&key);
        }
        changed(&e);
    }
    pub fn remove_collateral(e: Env, asset: Address) {
        admin(&e);
        let k = Key::Collateral(asset.clone());
        if !e.storage().persistent().has(&k) {
            panic_with_error!(&e, Error::NotListed);
        }
        e.storage().persistent().remove(&k);
        e.storage()
            .persistent()
            .remove(&Key::LltvCap(asset.clone()));
        e.storage().persistent().remove(&Key::Nav(asset.clone()));
        // 재등록 시 이전 담보 정책이 부활하지 않도록 단계별 LTV도 지운다.
        for depth in 1..=3 {
            e.storage()
                .persistent()
                .remove(&Key::Ltv(asset.clone(), depth));
        }
        changed(&e);
    }
    // 새로운 기초 마켓의 NAV 진입 정책. 이미 배포한 마켓에는 소급하지 않는다.
    pub fn set_nav_policy(e: Env, asset: Address, policy: NavPolicy) {
        admin(&e);
        if Self::collateral_profile(e.clone(), asset.clone()).is_none() {
            panic_with_error!(&e, Error::NotListed);
        }
        contract_address(&e, &policy.adapter);
        valid(
            &e,
            policy.valid() && NavClient::new(&e, &policy.adapter).collateral() == asset,
        );
        let k = Key::Nav(asset);
        e.storage().persistent().set(&k, &policy);
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        changed(&e);
    }
    pub fn nav_policy(e: Env, asset: Address) -> Option<NavPolicy> {
        read(&e, &Key::Nav(asset))
    }
    // 신규 시장에서 선택할 LTV 상한. 기존 시장 조건은 바꾸지 않는다.
    pub fn set_borrow_ltv(e: Env, asset: Address, depth: u32, ltv_bps: u32) {
        admin(&e);
        valid(
            &e,
            depth > 0 && depth <= 3 && ltv_bps > 0 && ltv_bps <= 10_000,
        );
        let cap = Self::liquidation_ltv_cap(e.clone(), asset.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NotListed));
        valid(&e, ltv_bps < cap);
        let k = Key::Ltv(asset, depth);
        e.storage().persistent().set(&k, &ltv_bps);
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        changed(&e);
    }
    pub fn borrow_ltv(e: Env, asset: Address, depth: u32) -> Option<u32> {
        read(&e, &Key::Ltv(asset, depth))
    }
}
