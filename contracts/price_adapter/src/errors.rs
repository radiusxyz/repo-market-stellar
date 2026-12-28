use soroban_sdk::{contracterror, panic_with_error, Env};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PriceAdapterError {
    InvalidConfig = 200,
    UnsupportedPrice = 201,
    MissingPrice = 202,
    InvalidPrice = 203,
    StalePrice = 204,
    FuturePrice = 205,
    FeedMismatch = 206,
    Arithmetic = 207,
    WrongNetwork = 208,
    InvalidUpdate = 209,
    Replay = 210,
}
// 조건이 거짓이면 지정된 가격 어댑터 오류로 호출을 중단한다.
pub(crate) fn check(e: &Env, ok: bool, error: Error) {
    if !ok {
        panic_with_error!(e, error)
    }
}
// 기존 Rust 호출 경로를 유지하고 WASM에서는 공통 Error와 이름을 구분함
pub use PriceAdapterError as Error;
