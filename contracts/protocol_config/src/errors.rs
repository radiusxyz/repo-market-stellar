use soroban_sdk::{contracterror, panic_with_error, Env};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// 설정값 또는 연결 주소가 유효하지 않음.
    InvalidConfig = 1,
    /// 등록하려는 자산이 실제 SAC가 아님.
    UnsupportedAsset = 2,
    /// 필요한 자산 정책이 등록되지 않음.
    NotListed = 3,
    /// 설정 버전(revision)이 u64 최댓값을 초과함.
    Overflow = 4,
}
pub(crate) fn valid(e: &Env, b: bool) {
    if !b {
        panic_with_error!(e, Error::InvalidConfig);
    }
}
