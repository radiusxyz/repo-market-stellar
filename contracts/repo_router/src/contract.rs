use crate::errors::Error;
use crate::storage::{addr, Key};
use crate::validation::{
    assess, batch_config, can_borrow, check_draw, check_markets, collect_markets, config, engine,
    holder_vault, owned_vault, sync_markets,
};
use radius_repo_types::*;
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Map, Vec};

/// 수량은 기초 토큰 최소 단위이며 Redeem만 CV 지분 최소 단위임
/// Deposit/Withdraw use a registered market to resolve the holder's vault.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BatchAction {
    Deposit(Address, i128),
    Lock(Address, i128),
    Open(Address, i128, u64),
    Repay(Address),
    Withdraw(Address, i128),
    // CV 지분 단위 환매이며 LV 환매와 구분함
    Redeem(Address, i128),
}
pub const MAX_BATCH_ACTIONS: u32 = 16;
// None은 해당 마켓 평가 실패임. 미평가를 청산 가능 또는 정상으로 처리하지 않음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VaultAssessment {
    pub surplus: i128,
    pub shortfall: i128,
    pub free_loss: i128,
    pub allocation_loss: i128,
    pub markets: Map<Address, Option<LiquidationStatus>>,
}

#[contract]
pub struct RepoRouter;

// 개설 중지와 무관하게 등록된 마켓만 정산함. 납부자 서명에 마켓과 모든 한도를 포함함
#[contractimpl]
impl RepoRouter {
    pub fn liquidate(e: Env, market: Address, request: LiquidationRequest) -> LiquidationQuote {
        request.liquidator.require_auth();
        let (_, _, book) = batch_config(&e, &market, &request.holder);
        MarketClient::new(&e, &book).settle_direct(&market, &request)
    }
    // 호출할 MarketFactory·Registry·VaultFactory 주소를 고정한다.
    pub fn __constructor(e: Env, factory: Address, registry: Address, vault_factory: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        bump(&e);
    }
    // 서명 없는 조회 전용. 하위 호출이 실패하면 실행 가능한 견적을 만들지 않음
    pub fn liquidation_precheck(
        e: Env,
        market: Address,
        request: LiquidationRequest,
    ) -> LiquidationPreview {
        use LiquidationBlocker as Blocker;
        let book = match crate::validation::checked_batch_config(&e, &market, &request.holder) {
            Ok((_, _, book)) => book,
            Err(err) => {
                return LiquidationPreview::Rejected(match err {
                    Error::UnknownMarket => Blocker::InvalidMarket,
                    Error::NoCollateral => Blocker::MissingVault,
                    Error::InvalidConfig => Blocker::InvalidVault,
                    _ => Blocker::CheckFailed,
                })
            }
        };
        match MarketClient::new(&e, &book).try_liquidation_precheck(&market, &request) {
            Ok(Ok(preview)) => preview,
            _ => LiquidationPreview::Rejected(Blocker::CheckFailed),
        }
    }

    pub fn router_links(e: Env) -> RouterLinks {
        RouterLinks {
            market_factory: addr(&e, Key::Factory),
            participants: addr(&e, Key::Registry),
            vault_factory: addr(&e, Key::VaultFactory),
        }
    }
    // 발행자 회수 후 누구나 호출 가능함. CV 호출이 끝난 뒤에만 각 마켓을 호출함
    pub fn sync_and_assess(e: Env, holder: Address, collateral: Address) -> VaultAssessment {
        let vault = holder_vault(&e, &holder, &collateral);
        let cv = CollateralClient::new(&e, &vault);
        let free = cv.recorded_free();
        let (surplus, shortfall) = cv.sync_balance();
        let free_loss = shortfall.min(free);
        let allocation_loss = shortfall - free_loss;
        let markets = if allocation_loss > 0 {
            assess(&e, &holder, &vault)
        } else {
            Map::new(&e)
        };
        VaultAssessment {
            surplus,
            shortfall,
            free_loss,
            allocation_loss,
            markets,
        }
    }
    // 이미 잔고를 동기화한 경우나 가격 복구 후 다시 평가할 때 사용함
    pub fn assess_vault(
        e: Env,
        holder: Address,
        collateral: Address,
    ) -> Map<Address, Option<LiquidationStatus>> {
        assess(&e, &holder, &holder_vault(&e, &holder, &collateral))
    }
    /// Atomic, holder-authorized composition. No arbitrary external calls.
    pub fn batch(e: Env, holder: Address, actions: Vec<BatchAction>) {
        holder.require_auth();
        require(
            &e,
            !actions.is_empty() && actions.len() <= MAX_BATCH_ACTIONS,
            Error::InvalidAmount,
        );
        let mut touched: Map<Address, bool> = Map::new(&e);
        // 공유 볼트는 한 번만 검사함. 상환·인출만 한 볼트를 진입 검사에 포함하지 않음
        let mut draws: Map<Address, (Address, Option<Address>)> = Map::new(&e);
        let mut vaults: Vec<Address> = Vec::new(&e);
        let mut locked: Vec<Address> = Vec::new(&e);
        let mut strict = false;
        let mut actions = actions.iter().peekable();
        while let Some(action) = actions.next() {
            // 같은 마켓·같은 금액의 연속 예치와 잠금만 결합함. 중간 상태 변화가 있으면 별도 처리함
            let combined = matches!((&action, actions.peek()),
                (BatchAction::Deposit(m, x), Some(BatchAction::Lock(n, y))) if m == n && x == y);
            if combined {
                actions.next();
            }
            let market = match &action {
                BatchAction::Deposit(m, _)
                | BatchAction::Lock(m, _)
                | BatchAction::Open(m, _, _)
                | BatchAction::Repay(m)
                | BatchAction::Withdraw(m, _)
                | BatchAction::Redeem(m, _) => m.clone(),
            };
            let (c, v, book) = batch_config(&e, &market, &holder);
            if !vaults.contains(&v) {
                collect_markets(&e, &v, &mut touched);
                vaults.push_back(v.clone());
            }
            if !touched.contains_key(market.clone()) {
                touched.set(market.clone(), false);
            }
            let vc = CollateralClient::new(&e, &v);
            let mc = MarketClient::new(&e, &book);
            match action {
                BatchAction::Deposit(_, amount) if !combined => vc.deposit(&amount),
                BatchAction::Withdraw(_, amount) => {
                    strict = true;
                    vc.withdraw(&amount);
                }
                BatchAction::Redeem(_, amount) => {
                    strict = true;
                    vc.redeem(&amount);
                }
                BatchAction::Deposit(_, amount) | BatchAction::Lock(_, amount) => {
                    if let Some(p) = mc.position(&market, &holder) {
                        require(&e, p.due > 0, Error::NoPosition);
                    } else {
                        can_borrow(&e, &holder, &c.params.collateral);
                    }
                    if combined {
                        vc.deposit_and_lock(&market, &amount);
                    } else {
                        vc.lock(&market, &amount);
                    }
                    if !locked.contains(&market) {
                        locked.push_back(market.clone());
                    }
                }
                BatchAction::Open(_, principal, maturity) => {
                    strict = true;
                    can_borrow(&e, &holder, &c.params.collateral);
                    require(&e, maturity == c.params.maturity, Error::Maturity);
                    mc.open_position(&market, &holder, &vc.allocation(&market), &principal);
                    draws.set(v, (c.params.collateral, c.params.collateral_market));
                    touched.set(market.clone(), true);
                }
                BatchAction::Repay(_) => {
                    mc.repay(&market, &holder, &holder);
                }
            }
        }
        // Synchronization may affect every allocation in a shared vault,
        // including markets omitted from the user-provided action list.
        for v in vaults.iter() {
            sync_markets(&e, &holder, &v, &mut touched);
        }
        // A standalone lock must not strand funds without a position.
        for market in locked.iter() {
            require(
                &e,
                engine(&e, &market).position(&market, &holder).is_some(),
                Error::NoPosition,
            );
        }
        // 상환·보충만 하는 거래는 가격 장애나 남은 담보 부족으로 막지 않는다.
        if strict {
            check_markets(&e, &holder, &touched);
            for (vault, (collateral, lower)) in draws.iter() {
                check_draw(&e, &holder, &vault, &collateral, lower);
            }
        }
    }
    // 출금을 배치와 같은 최종 검사 경로로 보낸다.
    pub fn withdraw(e: Env, holder: Address, market: Address, amount: i128) {
        let actions = soroban_sdk::vec![&e, BatchAction::Withdraw(market, amount)];
        Self::batch(e, holder, actions);
    }
    // CV 지분 환매도 출금과 동일한 전체 관련 마켓 최종 검사를 적용함
    pub fn redeem(e: Env, holder: Address, market: Address, amount: i128) {
        let actions = soroban_sdk::vec![&e, BatchAction::Redeem(market, amount)];
        Self::batch(e, holder, actions);
    }
    // 마켓 대신 담보 자산으로 볼트를 찾아 자유 담보를 인출한다. 그 담보를 쓰는 마켓이 없어도 된다.
    // 볼트에 배정이 있으면 withdraw와 같은 최종 검사를 적용하고, 없으면 가격을 읽지 않는다.
    pub fn withdraw_free(e: Env, holder: Address, collateral: Address, amount: i128) {
        exit(&e, &holder, &collateral, |vc| vc.withdraw(&amount));
    }
    // 자유 CV 지분을 담보 자산으로 찾은 볼트에서 환매한다. 검사는 withdraw_free와 같다.
    pub fn redeem_free(e: Env, holder: Address, collateral: Address, shares: i128) {
        exit(&e, &holder, &collateral, |vc| vc.redeem(&shares));
    }
    // 보유자 승인을 받아 필요한 예치와 담보 잠금을 수행하고 대출을 연 뒤 최종 LTV를 검사한다.
    pub fn open(
        e: Env,
        holder: Address,
        market: Address,
        deposit_amount: i128,
        collateral: i128,
        principal: i128,
        maturity: u64,
    ) {
        holder.require_auth();
        require(
            &e,
            deposit_amount >= 0 && collateral >= 0 && principal > 0,
            Error::InvalidAmount,
        );
        let (c, v, book) = config(&e, &market, &holder);
        require(
            &e,
            maturity == c.params.maturity && e.ledger().timestamp() < maturity,
            Error::Maturity,
        );
        let vc = CollateralClient::new(&e, &v);
        let mut touched = Map::new(&e);
        touched.set(market.clone(), true);
        collect_markets(&e, &v, &mut touched);
        fund_collateral(&vc, &market, deposit_amount, collateral);
        if collateral == 0 {
            // 추가 예치·잠금이 없어도 발행자 회수 등 실제 잔고 변화를 반영한다.
            vc.sync_balance();
        }
        let m = MarketClient::new(&e, &book);
        m.open_position(&market, &holder, &vc.allocation(&market), &principal);
        vc.sync_balance();
        collect_markets(&e, &v, &mut touched);
        check_markets(&e, &holder, &touched);
        check_draw(
            &e,
            &holder,
            &v,
            &c.params.collateral,
            c.params.collateral_market,
        );
    }
    // 보유자 승인으로 담보를 보충한다. 만기 후에도 가격 검사 없이 일부 부족을 허용한다.
    // 신규 개시 pause는 이 경로를 막지 않지만 실제 토큰 전송에는 SAC 제한이 적용된다.
    pub fn top_up(e: Env, holder: Address, market: Address, deposit_amount: i128, amount: i128) {
        holder.require_auth();
        require(&e, deposit_amount >= 0 && amount > 0, Error::InvalidAmount);
        let f = addr(&e, Key::Factory);
        let record = FactoryClient::new(&e, &f)
            .market_info(&market)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnknownMarket));
        let m = MarketClient::new(&e, &record.engine);
        let c = m.config(&market);
        require(
            &e,
            c.market_factory == f && c.lending_vault == record.lending_vault,
            Error::UnknownMarket,
        );
        let p = m
            .position(&market, &holder)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::NoPosition));
        require(&e, p.due > 0, Error::NoPosition);
        // Cure and repayment remain available during an openings pause or revoked eligibility.
        let v = holder_vault(&e, &holder, &c.params.collateral);
        let vc = CollateralClient::new(&e, &v);
        fund_collateral(&vc, &market, deposit_amount, amount);
        // 보충만으로 부족분을 모두 해소하지 못해도 허용한다. 가격 점검은 별도 호출한다.
    }
}

// 예치 전액을 잠그는 경우에만 실제 발행 지분을 사용함. 그 외에는 기초 자산 지정 잠금을 유지함
fn fund_collateral(vc: &CollateralClient<'_>, market: &Address, deposit: i128, lock: i128) {
    if deposit > 0 && deposit == lock {
        vc.deposit_and_lock(market, &deposit);
        return;
    }
    if deposit > 0 {
        vc.deposit(&deposit);
    }
    if lock > 0 {
        vc.lock(market, &lock);
    }
}

// 담보 자산으로 찾은 볼트의 자유 담보만 내보낸다. 차입 자격, 개설 중지, 자산 지원 여부는 검사하지 않아
// 대출이 없는 소유자의 출구를 막지 않는다. 볼트 호출 전후의 배정 마켓은 batch의 출금과 같이 모두 검사한다.
fn exit(e: &Env, holder: &Address, collateral: &Address, call: impl FnOnce(&CollateralClient)) {
    holder.require_auth();
    let vault = owned_vault(e, holder, collateral);
    let mut touched = Map::new(e);
    collect_markets(e, &vault, &mut touched);
    call(&CollateralClient::new(e, &vault));
    sync_markets(e, holder, &vault, &mut touched);
    check_markets(e, holder, &touched);
}
