#![no_std]
//! 고정 주소에서 승인된 NAV 가격원을 선택한다. 가격 직접 입력 기능은 없다.
//! PriceFeedAdapter → NavOracle 배포 후 ProtocolConfig의 NavPolicy.adapter에 Oracle을 지정한다.
//! 이후 생성된 Market/LV는 같은 Oracle 주소로 활성 가격원을 조회한다.
//! 기존 Adapter 직접 참조 마켓은 소급 변경되지 않으므로 새 배포가 필요하다.

mod contract;
mod errors;
mod events;
mod storage;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
