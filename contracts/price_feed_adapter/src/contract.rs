use crate::dependencies::{FeedAsset, FeedClient};
use crate::errors::{check, Error};
use crate::storage::{FeedConfig, Key};
use radius_repo_types::{bump, mul_div};
use soroban_sdk::{contract, contractimpl, panic_with_error, Address, Env, Executable, Symbol};

// repo-market과 동일한 설정 범위: 최소 1분, 최대 72시간. 단위는 초다.
pub(crate) const MIN_MAX_AGE: u64 = 60;
pub(crate) const MAX_MAX_AGE: u64 = 72 * 60 * 60;
pub(crate) fn metadata(e: &Env, c: &FeedConfig) {
    check(
        e,
        e.ledger().network_id() == c.network_id,
        Error::FeedMismatch,
    );
    let feed = FeedClient::new(e, &c.feed);
    check(
        e,
        matches!(feed.try_base(), Ok(Ok(base)) if base == FeedAsset::Other(Symbol::new(e, "USD"))),
        Error::FeedMismatch,
    );
    check(
        e,
        matches!(feed.try_decimals(), Ok(Ok(n)) if n == c.decimals),
        Error::FeedMismatch,
    );
}
#[contract]
pub struct PriceFeedAdapter;
#[contractimpl]
impl PriceFeedAdapter {
    // 가격원·식별자·네트워크·최대 경과 시간은 배포 후 고정된다.
    pub fn __constructor(e: Env, config: FeedConfig) {
        check(
            &e,
            config.collateral.executable() == Some(Executable::StellarAsset)
                && matches!(config.feed.executable(), Some(Executable::Wasm(_)))
                && config.decimals <= 18
                && (MIN_MAX_AGE..=MAX_MAX_AGE).contains(&config.max_age),
            Error::InvalidConfig,
        );
        metadata(&e, &config);
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    pub fn config(e: Env) -> FeedConfig {
        bump(&e);
        e.storage().instance().get(&Key::Config).unwrap()
    }
    pub fn collateral(e: Env) -> Address {
        Self::config(e).collateral
    }
    // USD/담보 1토큰, 7자리 정수. 값 없음·실패·오래된 시각을 모두 거부한다.
    pub fn get_price(e: Env) -> i128 {
        let c = Self::config(e.clone());
        metadata(&e, &c);
        let data = match FeedClient::new(&e, &c.feed).try_lastprice(&c.feed_asset) {
            Ok(Ok(Some(data))) => data,
            _ => panic_with_error!(&e, Error::FeedUnavailable),
        };
        check(
            &e,
            data.price > 0 && data.timestamp > 0,
            Error::InvalidPrice,
        );
        let now = e.ledger().timestamp();
        check(&e, data.timestamp <= now, Error::FuturePrice);
        check(&e, now - data.timestamp <= c.max_age, Error::StalePrice);
        let price = mul_div(&e, data.price, 10_000_000, 10i128.pow(c.decimals), false);
        check(&e, price > 0, Error::InvalidPrice);
        price
    }
}
