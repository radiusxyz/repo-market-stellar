#![no_std]

// 시장별 현금을 보관하고 대여자의 청구권을 지분 토큰으로 표현한다.
// 지분 가격은 내부 현금 + 현재 발생 채무 - 미정산 이자 수수료로 계산한다. 직접 기부는 장부에 포함하지 않는다.

mod accounting;
mod contract;
mod dependencies;
mod eligibility;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use dependencies::*;
pub use errors::*;
pub use events::*;
