use crate::storage::Key;
use radius_repo_types::*;
use soroban_sdk::{contractevent, contracttype, BytesN, Env};

/// 신규 시장에 사용할 두 코드만 묶어서 변경함. Factory 자체에는 코드 교체 경로가 없음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketCode {
    pub version: u32,
    pub market_hash: BytesN<32>,
    pub vault_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketCodeProposal {
    pub code: MarketCode,
    pub ready_at: u64,
}

#[contractevent]
pub struct MarketCodeProposed {
    pub proposal: MarketCodeProposal,
}
#[contractevent]
pub struct MarketCodeCancelled {
    pub code: MarketCode,
}
#[contractevent]
pub struct MarketCodeActivated {
    pub code: MarketCode,
}

pub(crate) fn validate(e: &Env, code: &MarketCode) {
    let zero = BytesN::from_array(e, &[0; 32]);
    require(
        e,
        code.market_hash != zero && code.vault_hash != zero && code.market_hash != code.vault_hash,
        Error::InvalidConfig,
    );
}

pub(super) fn activate(e: &Env, code: MarketCode) {
    validate(e, &code);
    e.storage().instance().set(&Key::ActiveCode, &code);
    MarketCodeActivated { code }.publish(e);
}
