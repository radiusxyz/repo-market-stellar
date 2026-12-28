#![no_std]

// 한 소유자의 한 자산을 보관하고 자유 담보와 시장별 배정분을 관리한다.
// SAC 또는 등록된 LendingVault 지분을 받으며, 실제 전송은 토큰 컨트랙트의 제한을 따른다.

mod accounting;
mod contract;
mod dependencies;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use dependencies::*;
pub use errors::*;
pub use events::*;
pub use storage::*;
