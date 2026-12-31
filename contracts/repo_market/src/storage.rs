use radius_repo_types::*;
use soroban_sdk::{contracttype, panic_with_error, Address, Env, U256};

#[derive(Clone)]
#[contracttype]
pub(crate) enum Key {
    Factory,
    Market(Address),
}

#[contracttype]
#[derive(Clone)]
pub(crate) struct Loan {
    pub position: Position,
    pub principal_times_start: U256,
}

#[contracttype]
pub(crate) enum LoanState {
    Empty,
    Active(Loan),
}

// 하나의 영속 키에 한 마켓의 불변 조건과 활성 장부만 보관함
#[contracttype]
pub(crate) struct Row {
    pub config: MarketConfig,
    pub first_borrower: Option<Address>,
    pub loan: LoanState,
}

impl Row {
    pub fn borrower(&self) -> Option<Address> {
        self.config
            .params
            .designated_borrower
            .clone()
            .or_else(|| self.first_borrower.clone())
    }

    pub fn loan(&self, holder: &Address) -> Option<&Loan> {
        match &self.loan {
            LoanState::Active(loan) if self.borrower().as_ref() == Some(holder) => Some(loan),
            _ => None,
        }
    }

    pub fn position(&self, holder: &Address) -> Option<Position> {
        self.loan(holder).map(|l| l.position.clone())
    }
}

pub(crate) fn load(e: &Env, id: &Address) -> Row {
    let k = Key::Market(id.clone());
    let p = e.storage().persistent();
    let row = p
        .get(&k)
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownMarket));
    p.extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    bump(e);
    row
}

pub(crate) fn save(e: &Env, id: &Address, row: &Row) {
    let k = Key::Market(id.clone());
    let p = e.storage().persistent();
    p.set(&k, row);
    p.extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    bump(e);
}

// 일반 조회의 기본 연장을 먼저 적용하면 장기 연장 임계값을 놓치므로 직접 읽음
pub(crate) fn maintain(e: &Env, id: &Address, holder: &Address) {
    const LEDGER_SECONDS: u64 = 5;
    const SETTLEMENT_BUFFER: u64 = 7 * 86_400;
    let key = Key::Market(id.clone());
    let p = e.storage().persistent();
    let row: Row = p
        .get(&key)
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownMarket));
    if matches!(row.loan, LoanState::Active(_)) && row.loan(holder).is_none() {
        return;
    }
    let remaining = row
        .config
        .params
        .maturity
        .saturating_sub(e.ledger().timestamp());
    let target = if remaining == 0 || matches!(row.loan, LoanState::Empty) {
        TTL_EXTEND
    } else {
        // 만기와 정산 여유까지 연장하되, 만기가 가까워도 일반 조회의 기본 연장보다 짧아지지 않게 함
        (remaining
            .saturating_add(SETTLEMENT_BUFFER)
            .div_ceil(LEDGER_SECONDS)
            .min(u64::from(u32::MAX)) as u32)
            .max(TTL_EXTEND)
    }
    .min(e.storage().max_ttl());
    p.extend_ttl(&key, TTL_THRESHOLD.min(target), target);
    // 다른 마켓의 영속 키에는 접근하지 않음. 공통 코드와 인스턴스도 만료가 가까우면 연장함
    e.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD.min(target), target);
}
