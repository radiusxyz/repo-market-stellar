use soroban_sdk::{contracterror, panic_with_error, Env};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// 주소·연결·기간이 올바르지 않다.
    InvalidConfig = 1,
    /// 최초 승인을 이미 사용했다.
    AlreadyBootstrapped = 2,
    /// 이미 승인되었거나 제안된 Factory다.
    AlreadyFactory = 3,
    /// 승인 제안이 없다.
    NotProposed = 4,
    /// 승인 대기 시간이 지나지 않았다.
    DelayNotElapsed = 5,
    /// 승인되지 않은 Factory다.
    NotFactory = 6,
    /// 이미 등록된 마켓 또는 LV다.
    AlreadyRegistered = 7,
    /// 하위 마켓이 등록되지 않았다.
    UnknownMarket = 8,
    /// 시간·단계·목록 인덱스가 범위를 벗어났다.
    Overflow = 9,
}
pub(crate) fn check(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err);
    }
}
