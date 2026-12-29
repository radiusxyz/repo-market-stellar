#![no_std]
//! 프로토콜 공통·자산별 설정 저장소. MarketFactory는 생성 시 조회한 값을 시장에 고정한다.
//! 자산 이동·수수료 정산·NAV 조회는 수행하지 않는다.

mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
