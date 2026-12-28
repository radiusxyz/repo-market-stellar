use soroban_sdk::{contracterror, panic_with_error, Env};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum NavOracleError {
    InvalidSource = 1,
    InvalidDelay = 2,
    InvalidPrice = 3,
    AlreadyApproved = 4,
    AlreadyProposed = 5,
    NotProposed = 6,
    NotReady = 7,
    NotApproved = 8,
    SourceActive = 9,
    RenounceDisabled = 10,
    NoPendingOwner = 11,
    Overflow = 12,
}
pub type Error = NavOracleError;

pub(crate) fn check(e: &Env, ok: bool, error: Error) {
    if !ok {
        panic_with_error!(e, error);
    }
}
