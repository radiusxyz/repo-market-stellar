use crate::dependencies::PriceData;
use crate::errors::{check, Error};
use crate::providers::{read_source, validate_source};
use crate::storage::{config, AdapterConfig, Key, PriceMode};
use radius_repo_types::{
    bump, require, AssetKind, Error as RepoError, FactoryClient, LendingClient,
};
use soroban_sdk::{
    contract, contractimpl, panic_with_error, token, Address, Env, Executable, U256,
};

// 설정된 자산 가격을 찾는다. 오라클 모드에서는 네트워크와 가격 유효기간도 검사한다.
pub(crate) fn price(e: &Env, c: &AdapterConfig, asset: &Address) -> i128 {
    match &c.mode {
        PriceMode::Fixed(prices) => prices
            .iter()
            .find(|p| p.asset == *asset)
            .map(|p| p.price)
            .unwrap_or_else(|| panic_with_error!(e, Error::UnsupportedPrice)),
        PriceMode::Oracle(o) => {
            let binding = o
                .bindings
                .iter()
                .find(|p| p.asset == *asset)
                .unwrap_or_else(|| panic_with_error!(e, Error::UnsupportedPrice));
            check(
                e,
                e.ledger().network_id() == o.network_id,
                Error::WrongNetwork,
            );
            let p = read_source(e, o, &binding.feed_asset);
            validate_price(e, &p, o.max_age);
            // 반올림이나 경계값 대체 없이 피드 정밀도 그대로 검사함
            check(
                e,
                p.price >= binding.min_price && p.price <= binding.max_price,
                Error::PriceOutOfBounds,
            );
            p.price
        }
    }
}
// 가격·시각이 양수이고 미래가 아니며 max_age 이내인지 검사한다.
pub(crate) fn validate_price(e: &Env, p: &PriceData, max_age: u64) {
    check(e, p.price > 0 && p.timestamp > 0, Error::InvalidPrice);
    let now = e.ledger().timestamp();
    check(e, p.timestamp <= now, Error::FuturePrice);
    check(e, now - p.timestamp <= max_age, Error::StalePrice);
}
/// One final division prevents repeated rounding losses. Checked U256 arithmetic
/// fails closed for values outside the supported intermediate numeric range.
// 양쪽 가격과 토큰 소수 자릿수를 함께 반영하여 한 번의 최종 나눗셈으로 환산한다.
pub(crate) fn exchange(
    e: &Env,
    c: &AdapterConfig,
    from: &Address,
    to: &Address,
    amount: i128,
) -> i128 {
    let pf = price(e, c, from);
    let pt = price(e, c, to);
    let df = token::Client::new(e, from).decimals();
    let dt = token::Client::new(e, to).decimals();
    check(e, df <= 18 && dt <= 18, Error::InvalidConfig);
    let a = U256::from_u128(e, amount as u128);
    let numerator = a
        .checked_mul(&U256::from_u128(e, pf as u128))
        .and_then(|n| n.checked_mul(&U256::from_u128(e, 10u128.pow(dt))))
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic));
    let denominator = U256::from_u128(e, pt as u128)
        .checked_mul(&U256::from_u128(e, 10u128.pow(df)))
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic));
    numerator
        .div(&denominator)
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic))
}
#[contract]
pub struct PriceAdapter;
#[contractimpl]
impl PriceAdapter {
    // 가격 목록·자산 출처·중복·네트워크·피드 메타데이터를 검사하고 가격 정책을 고정한다.
    pub fn __constructor(e: Env, config: AdapterConfig) {
        match &config.mode {
            PriceMode::Fixed(prices) => {
                check(
                    &e,
                    !prices.is_empty() && prices.len() <= 16,
                    Error::InvalidConfig,
                );
                for (i, p) in prices.iter().enumerate() {
                    check(
                        &e,
                        p.price > 0 && p.asset.executable() == Some(Executable::StellarAsset),
                        Error::InvalidConfig,
                    );
                    for prior in prices.iter().take(i) {
                        check(&e, prior.asset != p.asset, Error::InvalidConfig);
                    }
                }
            }
            PriceMode::Oracle(o) => {
                check(
                    &e,
                    matches!(o.feed.executable(), Some(Executable::Wasm(_)))
                        && o.decimals <= 18
                        && o.max_age > 0
                        && !o.bindings.is_empty()
                        && o.bindings.len() <= 16,
                    Error::InvalidConfig,
                );
                for (i, p) in o.bindings.iter().enumerate() {
                    check(
                        &e,
                        p.min_price > 0
                            && p.min_price < p.max_price
                            && p.asset.executable() == Some(Executable::StellarAsset),
                        Error::InvalidConfig,
                    );
                    for prior in o.bindings.iter().take(i) {
                        check(&e, prior.asset != p.asset, Error::InvalidConfig);
                    }
                }
                check(
                    &e,
                    e.ledger().network_id() == o.network_id,
                    Error::WrongNetwork,
                );
                validate_source(&e, o);
            }
        }
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env) -> AdapterConfig {
        config(&e)
    }
    // 담보 수량을 현금 자산의 최소 단위로 환산한다. 지분은 기초 현금으로 먼저 환산한다.
    // 기초 SAC와 현금 SAC의 소수 자릿수는 모두 7자리임
    pub fn base_ratio(e: Env, asset: Address, cash: Address) -> (i128, i128) {
        let c = config(&e);
        check(
            &e,
            asset.executable() == Some(Executable::StellarAsset)
                && cash.executable() == Some(Executable::StellarAsset),
            Error::InvalidConfig,
        );
        let from = price(&e, &c, &asset);
        let to = if asset == cash {
            from
        } else {
            price(&e, &c, &cash)
        };
        (from, to)
    }

    pub fn quote(e: Env, asset: Address, cash: Address, amount: i128) -> i128 {
        require(
            &e,
            amount >= 0 && cash.executable() == Some(Executable::StellarAsset),
            RepoError::InvalidAmount,
        );
        let c = config(&e);
        let cfg = FactoryClient::new(&e, &c.factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&e, RepoError::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => exchange(&e, &c, &asset, &cash, amount),
            AssetKind::LendingShare => {
                let l = LendingClient::new(&e, &asset);
                exchange(
                    &e,
                    &c,
                    &l.query_asset(),
                    &cash,
                    l.convert_to_assets(&amount),
                )
            }
        }
    }
    // 현금 가치에 대응하는 담보 수량을 내림 계산한다. 지분도 같은 가치 상한을 검사한다.
    pub fn amount_for_value(e: Env, asset: Address, cash: Address, value: i128) -> i128 {
        require(
            &e,
            value >= 0 && cash.executable() == Some(Executable::StellarAsset),
            RepoError::InvalidAmount,
        );
        let c = config(&e);
        let cfg = FactoryClient::new(&e, &c.factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&e, RepoError::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => exchange(&e, &c, &cash, &asset, value),
            AssetKind::LendingShare => {
                let l = LendingClient::new(&e, &asset);
                let underlying = l.query_asset();
                let target = exchange(&e, &c, &cash, &underlying, value);
                let shares = l.convert_to_shares(&target);
                require(
                    &e,
                    Self::quote(e.clone(), asset, cash, shares) <= value,
                    RepoError::InvalidAmount,
                );
                shares
            }
        }
    }
}
