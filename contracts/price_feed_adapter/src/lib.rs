#![no_std]
//! SEP-40 온체인 USD 피드 전용 NAV 조회. HTTP·수동 가격 입력·고정값 대체 기능은 없다.

mod contract;
mod dependencies;
mod errors;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use dependencies::*;
pub use errors::*;
pub use storage::*;
