#![no_std]

// 소유자·자산 조합별로 담보 볼트 하나를 결정적 주소에 배포한다.
// 예상 주소를 미리 구할 수 있으므로 실제 발행자에게 배포 전 SAC 보유 승인을 요청할 수 있다.

mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
