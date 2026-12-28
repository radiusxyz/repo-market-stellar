use soroban_sdk::{contracterror, panic_with_error, Env};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PriceFeedAdapterError {
    InvalidConfig = 1,
    FeedUnavailable = 2,
    InvalidPrice = 3,
    StalePrice = 4,
    FuturePrice = 5,
    FeedMismatch = 6,
}
pub(crate) fn check(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err);
    }
}
// 기존 Rust 호출 경로를 유지하고 WASM에서는 공통 Error와 이름을 구분함
pub use PriceFeedAdapterError as Error;
