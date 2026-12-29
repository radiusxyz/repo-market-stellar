#![no_std]

// 대여는 현금 SAC 승인, 차입은 기초 담보 SAC 승인과 별도 KYC/KYB 기록을 요구함
// 관리자의 신규 개시 중지와 참여자의 대리인 등록을 별도로 관리한다.

mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
