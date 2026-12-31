#![no_std]

// 대여는 현금 SAC 승인, 차입은 기초 담보 SAC 승인과 별도 KYC/KYB 기록을 요구함
// 신규 개시 중지는 관리자가 설정함. 거래별 지갑 승인은 각 진입점에서 검사함

mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
