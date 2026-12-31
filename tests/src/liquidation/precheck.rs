// #87 · 서명 없이 조회한 견적과 청산 시 다시 판정한 결과를 비교함
use super::*;
use radius_price_adapter::{OracleAsset, PriceData};
use radius_repo_types::{LiquidationBlocker as B, LiquidationPreview as Preview, LiquidationQuote};

fn empty(reason: B) -> Preview {
    Preview::Blocked(
        reason,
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

// 세 경계 모두 직전·정각·직후를 검사함. 정상 포지션은 유예 종료 전까지 청산액이 0임
#[test]
fn deadlines_and_margin_priority_leave_books_untouched() {
    for margin in [false, true] {
        let f = F::wasm();
        f.open();
        if margin {
            token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
        }
        let m = f.market();
        let r = RepoRouterClient::new(&f.e, &f.router);
        let cv = CollateralClient::new(&f.e, &f.cv);
        let lv = LendingClient::new(&f.e, &f.lv);
        let cash = token::Client::new(&f.e, &f.cash);
        let coll = token::Client::new(&f.e, &f.coll);
        let books = || {
            (
                m.position(&f.a),
                cv.allocation(&f.m),
                lv.outstanding(),
                lv.total_supply(),
                lv.balance(&f.b),
                cash.balance(&f.lv),
                cash.balance(&f.b),
                cash.balance(&f.third),
                coll.balance(&f.cv),
                coll.balance(&f.b),
                coll.balance(&f.third),
            )
        };
        let before = books();
        let opens = m.liquidation_opens_at();
        let public = m.public_liquidation_opens_at();
        f.e.mock_auths(&[]);
        for boundary in [m.config().params.maturity, opens, public] {
            for now in [boundary - 1, boundary, boundary + 1] {
                f.e.ledger().set_timestamp(now);
                for who in [&f.b, &f.third] {
                    let req = request(&f, who);
                    let preview = r.liquidation_precheck(&f.m, &req);
                    assert!(f.e.auths().is_empty());
                    assert!(f.e.events().all().events().is_empty());
                    if !margin && now < opens {
                        assert_eq!(preview, empty(B::NotLiquidatable));
                    } else if !margin && now < public && who == &f.third {
                        let Preview::Blocked(B::LenderPriority, q) = preview else {
                            panic!()
                        };
                        assert_eq!(
                            (q.trigger, q.due, q.seized),
                            (Trigger::Maturity, 9090, 9275)
                        );
                    } else {
                        let q = ready_quote(preview);
                        assert_eq!(
                            q.trigger,
                            if margin {
                                Trigger::Margin
                            } else {
                                Trigger::Maturity
                            }
                        );
                        assert_eq!(
                            (q.due, q.cash, q.seized),
                            (9090, 9090, if margin { 9000 } else { 9275 })
                        );
                    }
                }
            }
        }
        assert_eq!(books(), before);
    }
}

// 유효하지 않은 마켓, 볼트 누락, 채무 없음, 실제 조회 오류를 구분함
#[test]
fn missing_state_and_failed_reads_never_offer_a_settlement() {
    let f = F::oracle();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut req = request(&f, &f.third);
    assert_eq!(
        r.liquidation_precheck(&f.lv, &req),
        Preview::Rejected(B::InvalidMarket)
    );
    req.holder = f.b.clone();
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Rejected(B::MissingVault)
    );
    req.holder = f.a.clone();
    assert_eq!(r.liquidation_precheck(&f.m, &req), empty(B::NoDebt));
    f.open();
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    let key = OracleAsset::Stellar(f.coll.clone());
    feed.set(&key, &None);
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Rejected(B::CheckFailed)
    );
    assert!(r.try_liquidate(&f.m, &req).is_err());
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    // 거절 사유가 가격 조회보다 먼저 결정되는 경우
    req.liquidator = f.a.clone();
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Rejected(B::SelfLiquidation)
    );
    req.max_shares = -1;
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Rejected(B::InvalidAmount)
    );
}

#[test]
fn ordered_blockers_and_changed_approvals_are_rechecked() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let mut req = request(&f, &f.third);
    let coll = token::StellarAssetClient::new(&f.e, &f.coll);
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    f.e.ledger().set_timestamp(m.liquidation_opens_at());
    let quote = ready_quote(r.liquidation_precheck(&f.m, &request(&f, &f.b)));
    let blocked = |req: &LiquidationRequest, why, code: Error| {
        assert_eq!(
            r.liquidation_precheck(&f.m, req),
            Preview::Blocked(why, quote.clone())
        );
        atomicity::assert_rollback(&f, &f.m, req, code as u32, &[]);
        assert_eq!(m.position(&f.a).unwrap().due, 9090);
    };
    req.recipient = f.cv.clone();
    blocked(&req, B::LenderPriority, Error::Priority);
    f.e.ledger().set_timestamp(m.public_liquidation_opens_at());
    blocked(&req, B::InvalidRecipient, Error::InvalidRecipient);
    req.recipient = f.b.clone();
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Ready(quote.clone())
    );
    req.max_cash -= 1;
    req.min_seized = quote.seized + 1;
    coll.set_authorized(&f.b, &false);
    coll.set_authorized(&f.cv, &false);
    cash.set_authorized(&f.third, &false);
    cash.set_authorized(&f.lv, &false);
    blocked(&req, B::PayerIneligible, Error::Ineligible);
    cash.set_authorized(&f.third, &true);
    blocked(&req, B::LendingVaultIneligible, Error::Ineligible);
    cash.set_authorized(&f.lv, &true);
    blocked(&req, B::RecipientIneligible, Error::InvalidRecipient);
    coll.set_authorized(&f.b, &true);
    blocked(&req, B::CollateralVaultFrozen, Error::Ineligible);
    coll.set_authorized(&f.cv, &true);
    blocked(&req, B::CashLimitExceeded, Error::InvalidAmount);
    req.max_cash += 1;
    blocked(&req, B::BelowMinSeized, Error::InvalidAmount);
    req.min_seized -= 1;
    // 담보를 받지 않는 납부자의 담보 승인은 필요 없음
    coll.set_authorized(&f.third, &false);
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Ready(quote.clone())
    );
    assert_eq!(r.liquidate(&f.m, &req), quote);
    assert_eq!(r.liquidation_precheck(&f.m, &req), empty(B::NoDebt));
}

// 같은 요청이라도 가격 회복이나 선행 상환 뒤에는 이전 견적을 실행할 수 없음
#[test]
fn repricing_and_prior_repayment_invalidate_ready_quote() {
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let req = request(&f, &f.third);
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    let key = OracleAsset::Stellar(f.coll.clone());
    let set = |price| {
        feed.set(
            &key,
            &Some(PriceData {
                price,
                timestamp: 1000,
            }),
        )
    };
    set(90_000_000);
    let Preview::Ready(q) = r.liquidation_precheck(&f.m, &req) else {
        panic!()
    };
    assert_eq!((q.trigger, q.due, q.seized), (Trigger::Margin, 9090, 10000));
    set(100_000_000);
    assert_eq!(
        r.try_liquidate(&f.m, &req),
        Err(Ok(Error::NotLiquidatable.into()))
    );
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        empty(B::NotLiquidatable)
    );
    set(90_000_000);
    assert!(matches!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Ready(_)
    ));
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert_eq!(f.market().repay(&f.a, &f.a), 9090);
    assert_eq!(r.try_liquidate(&f.m, &req), Err(Ok(Error::NoDebt.into())));
    assert_eq!(r.liquidation_precheck(&f.m, &req), empty(B::NoDebt));
}

// 자격 공급자의 메서드가 사라진 경우를 단순한 승인 철회와 구분함
#[test]
fn permission_provider_failure_is_not_a_recipient_denial() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let req = request(&f, &f.b);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let provider = registry.permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &provider);
    f.e.ledger()
        .set_timestamp(f.market().liquidation_opens_at());
    kyc.revoke(&f.b, &f.coll);
    assert!(matches!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Blocked(B::RecipientIneligible, _)
    ));
    f.e.register_at(&provider, MockFeed, ());
    assert!(!registry.is_eligible(&f.b, &f.coll));
    assert_eq!(
        r.liquidation_precheck(&f.m, &req),
        Preview::Rejected(B::CheckFailed)
    );
    assert_eq!(
        r.try_liquidate(&f.m, &req),
        Err(Ok(Error::CheckFailed.into()))
    );
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// 신뢰선을 만들지 않은 계정은 다시 조회해도 풀리지 않으므로 조회 장애가 아니라 자격 미달로 안내함
#[test]
fn missing_trustline_is_reported_as_ineligible_not_as_a_failed_check() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    f.e.ledger()
        .set_timestamp(f.market().public_liquidation_opens_at());
    let quote = ready_quote(r.liquidation_precheck(&f.m, &request(&f, &f.third)));
    // 다른 자산의 발행 계정은 원장에 존재하지만 현금과 담보의 신뢰선이 없음
    let stranger =
        f.e.register_stellar_asset_contract_v2(f.admin.clone())
            .issuer()
            .address();
    let payer = request(&f, &stranger);
    assert_eq!(
        r.liquidation_precheck(&f.m, &payer),
        Preview::Blocked(B::PayerIneligible, quote.clone())
    );
    assert_eq!(
        r.try_liquidate(&f.m, &payer),
        Err(Ok(Error::Ineligible.into()))
    );
    let mut receiver = request(&f, &f.third);
    receiver.recipient = stranger;
    assert_eq!(
        r.liquidation_precheck(&f.m, &receiver),
        Preview::Blocked(B::RecipientIneligible, quote)
    );
    assert_eq!(
        r.try_liquidate(&f.m, &receiver),
        Err(Ok(Error::InvalidRecipient.into()))
    );
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}
