#![no_std]

// 불변 조건의 RepoMarket과 LendingVault를 한 쌍으로 배포하고 출처를 기록한다.
// 기초 SAC와 LendingVault 지분을 구분하여 재담보 깊이·만기·수령 정책을 검사한다.

mod code;
mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use code::{MarketCode, MarketCodeProposal};
pub use contract::*;
pub use errors::*;
pub use events::*;
