use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 1,
    InsufficientFree = 2,
    UnknownMarket = 3,
    InsufficientAllocation = 4,
    AllocationLimit = 5,
    UnsupportedAsset = 6,
    InvalidContract = 7,
    TransferMismatch = 8,
    Overflow = 9,
    MissingAccounting = 10,
    InvalidRecipient = 11,
    ZeroShares = 12,
    SharesNotTransferable = 13,
}
