// 미리보기와 정산이 같은 원장 값과 한도, 거절 순서를 사용함
use crate::errors::Error;
use crate::position::vault;
use crate::storage::Row;
use crate::valuation;
use radius_repo_types::{LiquidationBlocker as Blocker, *};
use soroban_sdk::{panic_with_error, Address, Env};

// 실제 정산 직전에 다시 판정하고 Ready인 견적만 사용함
pub(super) fn execution_quote(
    e: &Env,
    market: &Address,
    row: &Row,
    r: &LiquidationRequest,
) -> LiquidationQuote {
    let reason = match precheck(e, market, row, r) {
        LiquidationPreview::Ready(q) => return q,
        LiquidationPreview::Blocked(reason, _) | LiquidationPreview::Rejected(reason) => reason,
    };
    let error = match reason {
        Blocker::InvalidAmount | Blocker::CashLimitExceeded | Blocker::BelowMinSeized => {
            Error::InvalidAmount
        }
        Blocker::NoDebt => Error::NoDebt,
        Blocker::NotLiquidatable => Error::NotLiquidatable,
        Blocker::LenderPriority => Error::Priority,
        Blocker::InvalidRecipient | Blocker::RecipientIneligible => Error::InvalidRecipient,
        Blocker::SelfLiquidation
        | Blocker::PayerIneligible
        | Blocker::LendingVaultIneligible
        | Blocker::CollateralVaultFrozen => Error::Ineligible,
        Blocker::InvalidMarket => Error::UnknownMarket,
        Blocker::MissingVault => Error::NoCollateral,
        Blocker::InvalidVault => Error::InvalidConfig,
        Blocker::CheckFailed => Error::CheckFailed,
    };
    panic_with_error!(e, error)
}

fn no_trigger(blocker: Blocker) -> LiquidationPreview {
    LiquidationPreview::Blocked(
        blocker,
        LiquidationQuote {
            trigger: Trigger::None,
            due: 0,
            lower_cash: 0,
            lower_shares: 0,
            shares_burned: 0,
            share_payment: 0,
            cash: 0,
            seized: 0,
            fee: 0,
        },
    )
}

pub(super) fn precheck(
    e: &Env,
    market: &Address,
    row: &Row,
    r: &LiquidationRequest,
) -> LiquidationPreview {
    if r.max_cash < 0 || r.max_shares < 0 || r.min_seized < 0 {
        return LiquidationPreview::Rejected(Blocker::InvalidAmount);
    }
    if r.holder == r.liquidator {
        return LiquidationPreview::Rejected(Blocker::SelfLiquidation);
    }
    let Some(p) = row.position(&r.holder).filter(|p| p.due > 0) else {
        return no_trigger(Blocker::NoDebt);
    };
    let c = &row.config;
    let cv = vault(e, c, &r.holder);
    let amount = CollateralClient::new(e, &cv).allocation(market);
    let t = &c.params;
    let lv = LendingClient::new(e, &c.lending_vault);
    require(
        e,
        lv.market() == *market
            && lv.engine() == e.current_contract_address()
            && lv.outstanding() == p.due
            && lv.position_due(&r.holder) == p.due,
        Error::MissingState,
    );
    let past = e.ledger().timestamp() >= t.liquidation_opens_at().unwrap();
    let mut lower_cash = 0;
    let mut lower_shares = 0;
    if let Some(lower) = &t.collateral_market {
        let l = LendingClient::new(e, &t.collateral);
        require(
            e,
            l.market() == *lower && l.query_asset() == t.asset,
            Error::InvalidConfig,
        );
        lower_cash = l
            .available_cash()
            .min(l.convert_to_assets(&amount))
            .min(p.due);
        lower_shares = l.preview_withdraw(&lower_cash);
        require(e, lower_shares <= amount, Error::InvalidAmount);
    }
    let rest = p.due - lower_cash;
    // 유예가 끝났고 하위 현금만으로 전액 정산되면 가격이나 할인율이 필요 없음
    let (trigger, seized) = if past && rest == 0 {
        (Trigger::Maturity, 0)
    } else if amount == 0 {
        (Trigger::Margin, 0)
    } else {
        let value = valuation::valuation(e, c, amount);
        let trigger = if value.compare(e, p.due, t.liquidation_ltv).is_gt() {
            Trigger::Margin
        } else if past {
            Trigger::Maturity
        } else {
            return no_trigger(Blocker::NotLiquidatable);
        };
        (
            trigger,
            value.seizure(
                e,
                amount - lower_shares,
                rest,
                t.liquidation_discount_bps,
                lower_cash,
                lower_shares,
            ),
        )
    };
    let (shares_burned, share_payment) =
        lv.preview_liquidation_payment(&r.liquidator, &rest, &r.max_shares);
    let cash = rest - share_payment;
    require(e, cash >= 0, Error::InvalidAmount);
    let fee = mul_div(
        e,
        p.due - p.principal,
        c.protocol_policy.fee_bps as i128,
        10000,
        false,
    );
    let q = LiquidationQuote {
        trigger,
        due: p.due,
        lower_cash,
        lower_shares,
        shares_burned,
        share_payment,
        cash,
        seized,
        fee,
    };
    match blocker(e, c, &cv, r, &q) {
        Some(reason) => LiquidationPreview::Blocked(reason, q),
        None => LiquidationPreview::Ready(q),
    }
}

fn blocker(
    e: &Env,
    c: &MarketConfig,
    cv: &Address,
    r: &LiquidationRequest,
    q: &LiquidationQuote,
) -> Option<Blocker> {
    let t = &c.params;
    if q.trigger == Trigger::Maturity
        && e.ledger().timestamp() < t.public_liquidation_opens_at().unwrap()
        && r.liquidator != t.lender
    {
        return Some(Blocker::LenderPriority);
    }
    if *cv == r.recipient || r.recipient == c.lending_vault {
        return Some(Blocker::InvalidRecipient);
    }
    let registry = RegistryClient::new(e, &c.registry);
    let checked =
        |value: Option<bool>| value.unwrap_or_else(|| panic_with_error!(e, Error::CheckFailed));
    if r.liquidator == c.lending_vault || !checked(registry.sac_status(&r.liquidator, &t.asset)) {
        return Some(Blocker::PayerIneligible);
    }
    if !checked(registry.sac_status(&c.lending_vault, &t.asset)) {
        return Some(Blocker::LendingVaultIneligible);
    }
    if q.seized > 0 {
        if !checked(
            FactoryClient::new(e, &c.market_factory).receive_status(&t.collateral, &r.recipient),
        ) {
            return Some(Blocker::RecipientIneligible);
        }
        if t.collateral_market.is_none() && !checked(registry.sac_status(cv, &t.collateral)) {
            return Some(Blocker::CollateralVaultFrozen);
        }
    }
    if q.cash > r.max_cash {
        return Some(Blocker::CashLimitExceeded);
    }
    if q.seized < r.min_seized {
        return Some(Blocker::BelowMinSeized);
    }
    None
}
