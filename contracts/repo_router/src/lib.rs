#![no_std]

// 차입자의 예치 → 담보 잠금 → 시장 개시 → 최종 건전성 검사를 한 거래로 묶는 진입점이다.
// 중간 단계가 실패하면 현금과 담보의 변경도 함께 롤백된다.

mod contract;
mod errors;
mod storage;
mod validation;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
