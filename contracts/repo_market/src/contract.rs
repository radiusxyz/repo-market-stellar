use crate::errors::Error;
use crate::events::{
    FeeDeferred, FeePaid, Liquidated, MarginCleared, MarginDeficit, PositionClosed, PositionOpened,
    Repaid,
};
use crate::position::{claim, draw_debt, is_matured, nav_above_floor, vault};
use crate::storage::{self, load, save, Key, Loan, LoanState, Row};
use crate::{liquidation, valuation};
use radius_repo_types::*;
use soroban_sdk::{contract, contractimpl, Address, Env, U256};

#[contract]
pub struct RepoMarket;
#[contractimpl]
impl RepoMarket {
    pub fn __constructor(e: Env, factory: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        bump(&e);
    }

    pub fn factory(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Factory).unwrap()
    }

    // Factory가 LV를 배포하고 Registry에 등록하는 동일 거래 안에서만 호출함
    pub fn create(e: Env, market: Address, config: MarketConfig) {
        let factory = Self::factory(e.clone());
        factory.require_auth();
        require(
            &e,
            factory == config.market_factory && market != config.lending_vault,
            Error::InvalidConfig,
        );
        require(
            &e,
            !e.storage().persistent().has(&Key::Market(market.clone())),
            Error::AlreadyCreated,
        );
        require(
            &e,
            matches!(config.params.year_basis_days, 360 | 365)
                && config.min_debt > 0
                && config.params.valid_ltv()
                && config.params.valid_liquidation_terms(),
            Error::InvalidConfig,
        );
        require(
            &e,
            config.protocol_policy.fee_bps <= 10000
                && (config.protocol_policy.fee_bps == 0
                    || config.protocol_policy.fee_recipient.is_some()),
            Error::InvalidConfig,
        );
        save(
            &e,
            &market,
            &Row {
                config,
                first_borrower: None,
                loan: LoanState::Empty,
            },
        );
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env, market: Address) -> MarketConfig {
        load(&e, &market).config
    }
    // 별도 선언이나 상태 변경 없이 현재 원장 시각과 만기를 비교한다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn isMatured(e: Env, market: Address) -> bool {
        is_matured(&e, &load(&e, &market).config)
    }
    // 신규 예치·차입의 NAV 조건이다. 건전성·상환·담보 보충에서는 호출하지 않는다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn navAboveFloor(e: Env, market: Address) -> bool {
        nav_above_floor(&e, &load(&e, &market).config)
    }
    // 지정 차입자 또는 처음 성공한 차입자를 조회한다. 상환 후에도 고정은 유지한다.
    pub fn borrower(e: Env, market: Address) -> Option<Address> {
        load(&e, &market).borrower()
    }
    // 보유자의 원금·만기 채무·개시 시각을 조회한다.
    pub fn position(e: Env, market: Address, holder: Address) -> Option<Position> {
        load(&e, &market).position(&holder)
    }
    // Ethereum debtOf와 동일: 현재까지 발생한 원금+이자. 만기 이후에는 증가하지 않는다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn debtOf(e: Env, market: Address, account: Address) -> i128 {
        let row = load(&e, &market);
        let c = &row.config;
        let Some(l) = row.loan(&account) else {
            return 0;
        };
        draw_debt(
            &e,
            c,
            l.position.principal,
            &l.principal_times_start,
            e.ledger().timestamp(),
        )
    }
    // 고정 Router와 보유자의 승인을 요구한다. 담보 배정·만기·자격을 검사하고 P2 기록 후 P1을 지급한다.
    // 최종 담보 가치 검사는 이 호출을 감싼 Router가 수행하며 실패 시 전체 거래가 되돌아간다.
    pub fn open_position(
        e: Env,
        market: Address,
        holder: Address,
        collateral: i128,
        principal: i128,
    ) {
        let mut row = load(&e, &market);
        let c = &row.config;
        c.router.require_auth();
        holder.require_auth();
        // 지정 차입자가 있으면 해당 주소만 개시한다. 대리인은 기존 승인 트리를 사용한다.
        require(
            &e,
            row.borrower().as_ref().is_none_or(|who| who == &holder),
            Error::Ineligible,
        );
        require(&e, principal > 0 && collateral > 0, Error::InvalidAmount);
        let r = RegistryClient::new(&e, &c.registry);
        r.can_borrow(&holder, &c.params.collateral);
        require(&e, !is_matured(&e, c), Error::Maturity);
        // 예치 이후 NAV가 악화되어도 첫 차입과 추가 차입을 모두 막는다.
        require(&e, nav_above_floor(&e, c), Error::NavUnavailable);
        let previous = row.loan(&holder).filter(|l| l.position.due > 0);
        let v = vault(&e, c, &holder);
        // 기존 담보만으로 차입하면 전송 검사가 없으므로 지급마다 볼트의 SAC 승인을 확인함
        if c.params.collateral_market.is_none() {
            require_vault_authorized(&e, &c.registry, &v, &c.params.collateral);
        }
        require(
            &e,
            CollateralClient::new(&e, &v).allocation(&market) == collateral,
            Error::NoCollateral,
        );
        // 첫 차입에만 원금 기준 최소 채무와 현금 대비 최소 차입 비율을 적용한다.
        if previous.is_none() {
            let cash = LendingClient::new(&e, &c.lending_vault).available_cash();
            let minimum = mul_div(&e, cash, c.params.min_first_draw_bps as i128, 10000, true);
            require(
                &e,
                principal >= minimum && principal >= c.min_debt,
                Error::InvalidAmount,
            );
        }
        let now = e.ledger().timestamp();
        let old_due = previous.map_or(0, |l| l.position.due);
        let total_principal = add(&e, previous.map_or(0, |l| l.position.principal), principal);
        let opened = previous.map_or(now, |l| l.position.opened);
        let ps = previous
            .map_or_else(
                || U256::from_u128(&e, 0),
                |l| l.principal_times_start.clone(),
            )
            .add(&U256::from_u128(&e, principal as u128).mul(&U256::from_u128(&e, now as u128)));
        let p2 = draw_debt(&e, c, total_principal, &ps, c.params.maturity);
        let p = Position {
            principal: total_principal,
            due: p2,
            opened,
        };
        // 뒤의 지급·Router 최종 검사가 실패하면 이 고정도 원자적으로 취소된다.
        if c.params.designated_borrower.is_none() && row.first_borrower.is_none() {
            row.first_borrower = Some(holder.clone());
        }
        row.loan = LoanState::Active(Loan {
            position: p,
            principal_times_start: ps,
            last_draw: now,
        });
        save(&e, &market, &row);
        LendingClient::new(&e, &c.lending_vault).pay_out(
            &market,
            &holder,
            &principal,
            &(p2 - old_due),
        );
        PositionOpened {
            market: market.clone(),
            holder,
            p1: principal,
            p2,
            maturity: c.params.maturity,
        }
        .publish(&e);
    }
    // 만기 채무가 담보 인정액보다 엄격히 작은지 검사한다. 동일한 값은 거부한다.
    pub fn check_position(e: Env, market: Address, holder: Address) -> bool {
        Self::within_limit(&e, &market, &holder, &load(&e, &market), false)
    }

    fn within_limit(
        e: &Env,
        market: &Address,
        holder: &Address,
        row: &Row,
        allow_empty: bool,
    ) -> bool {
        let c = &row.config;
        let Some(p) = row.position(holder) else {
            return allow_empty;
        };
        if p.due == 0 {
            return true;
        }
        let amount = CollateralClient::new(e, &vault(e, c, holder)).allocation(market);
        if amount <= 0 {
            return false;
        }
        let value = valuation::valuation(e, c, amount);
        value.compare(e, p.due, c.params.borrow_ltv).is_lt()
    }
    // Router 최종 검사: 채무가 없으면 가격 조회 없이 통과한다.
    pub fn check_account_status(e: Env, market: Address, holder: Address) -> bool {
        Self::within_limit(&e, &market, &holder, &load(&e, &market), true)
    }
    // 잔고를 동기화하고 부족 여부만 알린다. 부도 상태 변경이나 자산 이동은 하지 않는다.
    pub fn check_margin(e: Env, market: Address, holder: Address) {
        let row = load(&e, &market);
        require(
            &e,
            row.position(&holder).is_some_and(|p| p.due > 0),
            Error::NoPosition,
        );
        CollateralClient::new(&e, &vault(&e, &row.config, &holder)).sync_balance();
        if Self::within_limit(&e, &market, &holder, &row, false) {
            MarginCleared {
                market: market.clone(),
                holder,
            }
            .publish(&e);
        } else {
            MarginDeficit {
                market: market.clone(),
                holder,
            }
            .publish(&e);
        }
    }
    // TODO: 대여자 합의에 의한 조기 상환(repay_accrued / repay_accrued_at)은 이후 별도 설계한다.
    // Ethereum은 _msgSender()로 납부자를 얻지만 Stellar는 payer 인자와 승인으로 확인한다.
    // 누구나 account의 채무 전액을 대신 납부할 수 있다. account의 승인은 요구하지 않는다.
    // 이자 수수료는 내림 계산해 즉시 전송한다. 수령자 전송이 실패하면 LV에 보류하고 상환은 완료한다.
    pub fn repay(e: Env, market: Address, account: Address, payer: Address) -> i128 {
        payer.require_auth();
        require(
            &e,
            !e.storage()
                .temporary()
                .get::<_, bool>(&Key::Seizing(market.clone()))
                .unwrap_or(false),
            Error::SeizureInProgress,
        );
        let row = load(&e, &market);
        let c = &row.config;
        require(&e, is_matured(&e, c), Error::NotMatured);
        let loan = row
            .loan(&account)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::NoDebt));
        let p = &loan.position;
        require(&e, p.due > 0, Error::NoDebt);
        let paid = draw_debt(
            &e,
            c,
            p.principal,
            &loan.principal_times_start,
            e.ledger().timestamp(),
        );
        let fee = mul_div(
            &e,
            paid - p.principal,
            c.protocol_policy.fee_bps as i128,
            10000,
            false,
        );
        let lv = LendingClient::new(&e, &c.lending_vault);
        lv.settle(&market, &account, &payer, &paid, &0);
        Self::close(e, market, row, account, payer, paid, fee, None);
        paid
    }
    // 청산자의 한도는 서명에 포함되며 실행 시점의 조건과 가격을 다시 계산함
    pub fn settle_direct(e: Env, market: Address, request: LiquidationRequest) -> LiquidationQuote {
        let row = load(&e, &market);
        let c = &row.config;
        c.router.require_auth();
        request.liquidator.require_auth();
        let q = liquidation::quote(&e, &market, &row, &request);
        let cv = CollateralClient::new(&e, &vault(&e, c, &request.holder));

        let before = soroban_sdk::token::Client::new(&e, &c.params.asset).balance(&c.lending_vault);
        if q.lower_cash > 0 {
            cv.collect_lower(&market, &c.lending_vault, &q.lower_cash, &q.lower_shares);
        }
        LendingClient::new(&e, &c.lending_vault).settle_direct(&market, &request, &q, &before);
        if q.seized > 0 {
            cv.seize(&market, &request.recipient, &q.seized);
        }
        let event = Liquidated {
            market: market.clone(),
            holder: request.holder.clone(),
            liquidator: request.liquidator.clone(),
            recipient: request.recipient,
            paid: q.due,
            trigger: q.trigger.clone(),
            lower_cash: q.lower_cash,
            burned: q.shares_burned,
            share_payment: q.share_payment,
            cash: q.cash,
            fee: q.fee,
            seized: q.seized,
            discount: c.params.liquidation_discount_bps,
            loss: 0,
        };
        Self::close(
            e,
            market,
            row,
            request.holder,
            request.liquidator,
            q.due,
            q.fee,
            Some(event),
        );
        q
    }
    #[allow(clippy::too_many_arguments)]
    fn close(
        e: Env,
        market: Address,
        mut row: Row,
        account: Address,
        payer: Address,
        paid: i128,
        fee: i128,
        liquidation: Option<Liquidated>,
    ) {
        let c = &row.config;
        let lv = LendingClient::new(&e, &c.lending_vault);
        let fee_sent = fee > 0 && {
            let recipient = c
                .protocol_policy
                .fee_recipient
                .clone()
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
            lv.pay_fee(&market, &recipient, &fee)
        };
        require(
            &e,
            row.position(&account).is_some_and(|p| p.due == paid),
            Error::MissingState,
        );
        row.loan = LoanState::Empty;
        save(&e, &market, &row);
        CollateralClient::new(&e, &vault(&e, c, &account)).unlock(&market);
        if let Some(event) = liquidation {
            event.publish(&e);
        } else {
            Repaid {
                market: market.clone(),
                holder: account.clone(),
                payer,
                amount: paid,
            }
            .publish(&e);
        }
        // 수납·포지션 삭제·잠금 해제가 모두 성공한 뒤 상환 이벤트 다음에 발행한다.
        PositionClosed {
            market: market.clone(),
            account,
        }
        .publish(&e);
        if fee > 0 {
            let recipient = c.protocol_policy.fee_recipient.clone().unwrap();
            if fee_sent {
                FeePaid {
                    market: market.clone(),
                    recipient,
                    amount: fee,
                }
                .publish(&e);
            } else {
                FeeDeferred {
                    market: market.clone(),
                    recipient,
                    amount: fee,
                }
                .publish(&e);
            }
        }
    }
    // 보류된 프로토콜 수수료를 고정 수령자에게 전송한다. 수령처가 고정이므로 누구나 호출할 수 있다.
    pub fn collect_fees(e: Env, market: Address) -> i128 {
        let c = load(&e, &market).config;
        let recipient = c
            .protocol_policy
            .fee_recipient
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
        let amount =
            LendingClient::new(&e, &c.lending_vault).claim_deferred_fee(&market, &recipient);
        if amount > 0 {
            FeePaid {
                market: market.clone(),
                recipient,
                amount,
            }
            .publish(&e);
        }
        amount
    }
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    pub fn is_claimant(e: Env, market: Address, who: Address) -> bool {
        claim(&e, &load(&e, &market).config, &who)
    }
    // 대여자가 미상환 채무를 만기 청산할 수 있는 시각: 만기 + 유예 기간. 상환은 만기에 열림
    pub fn liquidation_opens_at(e: Env, market: Address) -> u64 {
        load(&e, &market)
            .config
            .params
            .liquidation_opens_at()
            .unwrap()
    }
    // 누구나 미상환 채무를 만기 청산할 수 있는 시각: 유예 종료 + 대여자 우선 기간
    pub fn public_liquidation_opens_at(e: Env, market: Address) -> u64 {
        load(&e, &market)
            .config
            .params
            .public_liquidation_opens_at()
            .unwrap()
    }
    // 청산 사유와 납부 한도를 자산 이동 없이 조회함
    pub fn preview_liquidation(
        e: Env,
        market: Address,
        request: LiquidationRequest,
    ) -> LiquidationQuote {
        liquidation::quote(&e, &market, &load(&e, &market), &request)
    }

    pub fn liquidation_threshold(e: Env, market: Address, holder: Address) -> u32 {
        let _ = holder;
        load(&e, &market).config.params.liquidation_ltv
    }

    // 차입 검사와 같은 P2·현금 단위를 사용함. 판정만 수행하고 청산이나 채무 변경은 하지 않음
    pub fn liquidation_status(e: Env, market: Address, holder: Address) -> LiquidationStatus {
        Self::position_health(e, market, holder).status
    }
    pub fn position_health(e: Env, market: Address, holder: Address) -> PositionHealth {
        let row = load(&e, &market);
        let due = row.position(&holder).map_or(0, |p| p.due);
        let c = row.config;
        let limit = c.params.liquidation_ltv;
        let borrow = c.params.borrow_ltv;
        let amount = if due == 0 {
            0
        } else {
            CollateralClient::new(&e, &vault(&e, &c, &holder)).allocation(&market)
        };
        let value = valuation::valuation(&e, &c, amount);
        let (value_num, value_den) = value.ratio(&e);
        PositionHealth {
            value_num,
            value_den,
            borrow_ltv: borrow,
            below_borrow_limit: due == 0 || value.compare(&e, due, borrow).is_lt(),
            borrow_health_bps: value.health(&e, due, borrow),
            liquidation_health_bps: value.health(&e, due, limit),
            status: LiquidationStatus {
                due,
                collateral_value: value.floor(&e),
                ltv_bps: (!value.is_zero(&e)).then(|| value.displayed(&e, due)),
                lltv_bps: limit,
                liquidatable: due > 0 && value.compare(&e, due, limit).is_gt(),
            },
        }
    }
    // 기존 공개 청산 및 임의 상각 경로는 계속 차단함
    pub fn liquidate(
        e: Env,
        market: Address,
        holder: Address,
        liquidator: Address,
        recipient: Address,
        amount: i128,
        claimant: Address,
    ) {
        let _ = (market, holder, liquidator, recipient, amount, claimant);
        soroban_sdk::panic_with_error!(&e, Error::LiquidationNotSupported)
    }
    pub fn settle_exhausted(e: Env, market: Address, holder: Address) {
        let _ = (market, holder);
        soroban_sdk::panic_with_error!(&e, Error::LiquidationNotSupported)
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, market: Address, holder: Address) {
        storage::maintain(&e, &market, &holder);
    }
}
