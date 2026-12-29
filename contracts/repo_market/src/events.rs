use radius_repo_types::*;
use soroban_sdk::{contractevent, Address};

#[contractevent]
pub struct PositionOpened {
    pub market: Address,
    pub holder: Address,
    pub p1: i128,
    pub p2: i128,
    pub maturity: u64,
}
#[contractevent]
pub struct Repaid {
    pub market: Address,
    pub holder: Address,
    pub payer: Address,
    pub amount: i128,
}
// 채무 종료를 알린다. 담보 토큰의 실제 인출 완료를 뜻하지 않는다.
#[contractevent]
pub struct PositionClosed {
    pub market: Address,
    pub account: Address,
}
// 상환 이자에서 공제해 실제 전송한 프로토콜 수수료.
#[contractevent]
pub struct FeePaid {
    pub market: Address,
    pub recipient: Address,
    pub amount: i128,
}
// 수령자 전송 실패로 LendingVault에 보류한 프로토콜 수수료. collect_fees로 나중에 전송한다.
#[contractevent]
pub struct FeeDeferred {
    pub market: Address,
    pub recipient: Address,
    pub amount: i128,
}
#[contractevent]
pub struct MarginDeficit {
    pub market: Address,
    pub holder: Address,
}
#[contractevent]
pub struct MarginCleared {
    pub market: Address,
    pub holder: Address,
}
// 전액 정산 금액과 지급 수단별 기여액을 구분함
#[contractevent]
pub struct Liquidated {
    pub market: Address,
    pub holder: Address,
    pub liquidator: Address,
    pub recipient: Address,
    pub paid: i128,
    pub trigger: Trigger,
    pub lower_cash: i128,
    pub burned: i128,
    pub share_payment: i128,
    pub cash: i128,
    pub fee: i128,
    pub seized: i128,
    pub discount: u32,
    pub loss: i128,
}
