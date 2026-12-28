#![no_std]

// 고정 비율 또는 지정 오라클로 담보 가치를 계산한다. 배포 후 가격 모드·피드 매핑은 고정된다.
// 오라클 장애·오래된 가격을 고정 가격으로 대체하지 않고 실패시킨다.

mod contract;
mod dependencies;
mod errors;
mod events;
pub mod providers;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use dependencies::*;
pub use errors::*;
pub use events::*;
pub use storage::*;
