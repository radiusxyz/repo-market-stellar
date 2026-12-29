#![no_std]

// 설계 2.1: 배포 시 명시한 SAC만 1:1로 평가한다. 외부 피드와 가격 변경 권한은 없다.
// 지분은 팩토리 등록을 확인한 뒤 직하위 LendingVault의 현금 수량으로 환산한다.

mod contract;
mod errors;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use storage::*;
