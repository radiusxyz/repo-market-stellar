#![no_std]

// 시장별 Repo 포지션을 관리한다. 만기 전에는 차입하고 만기부터 원금+약정 이자(P2)를 전액 상환한다.
// Router가 개시를 요청하고, Market이 현금 볼트 정산과 담보 볼트 해제를 연결한다. 직접 청산은 고정 Router를 통해서만 실행함

mod contract;
mod errors;
mod events;
mod liquidation;
mod position;
mod storage;
mod valuation;

#[cfg(test)]
mod test;

pub use contract::*;
pub use errors::*;
pub use events::*;
