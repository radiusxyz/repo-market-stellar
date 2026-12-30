//! #82 · 지분이 소멸한 뒤 직접 받은 담보를 기존 Router 인출 경로로 회수함
use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::CollateralVaultClient;

// 자유 지분이 없는 잔액은 잠금에 사용할 수 없고, 회수 후 재예치해야 함
#[test]
fn residual_is_withdrawable_but_not_pledgeable_until_redeposited() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let maturity = f.market().config().params.maturity;
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &10_001);
    assert_eq!(cv.sync_balance(), (10_001, 0));
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1);
    let report = router.sync_and_assess(&f.a, &f.coll);
    assert_eq!((report.free_loss, report.allocation_loss), (1, 0));
    assert!(report.markets.is_empty());
    assert_eq!((cv.unencumbered(), cv.free_shares()), (10_000, 0));
    let before = snapshot(&f);
    assert!(router
        .try_open(&f.a, &f.m, &0, &10_000, &9_000, &maturity)
        .is_err());
    assert_eq!(snapshot(&f), before);
    router.withdraw_free(&f.a, &f.coll, &10_000);
    f.open();
    assert_eq!(cv.allocation(&f.m), 10_000);
}

#[test]
fn after_repayment_owner_can_withdraw_only_the_actual_residual_and_deposit_again() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let token = token::Client::new(&f.e, &f.coll);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let initial = token.balance(&f.a);
    f.open();
    let market = f.market();
    f.e.ledger().set_timestamp(market.config().params.maturity);
    market.repay(&f.a, &f.a);
    router.withdraw(&f.a, &f.m, &10_000);
    assert_eq!(market.debtOf(&f.a), 0);
    assert!(cv.allocations().is_empty());
    assert_eq!((cv.total_supply(), cv.total_assets()), (0, 0));

    // deposit을 거치지 않은 전송은 지분을 만들지 않음. 실패하면 sync까지 원복함
    token.transfer(&f.a, &f.cv, &7);
    assert_eq!((cv.recorded_total(), cv.unencumbered()), (0, 7));
    assert_eq!(cv.preview_withdraw(&7), 0);
    let before = snapshot(&f);
    assert!(router.try_withdraw(&f.a, &f.m, &8).is_err());
    assert_eq!(snapshot(&f), before);
    issuer.set_authorized(&f.a, &false);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &7).is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(snapshot(&f), before);
    issuer.set_authorized(&f.a, &true);

    // 요청한 수량만 인출하고 클로백 이후 장부보다 줄어든 실제 잔액을 한도로 적용함
    router.withdraw(&f.a, &f.m, &2);
    assert_eq!((cv.recorded_free(), cv.total_assets()), (5, 5));
    assert_eq!(cv.total_supply(), 0);
    issuer.clawback(&f.cv, &1);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &5).is_err());
    assert_eq!((cv.recorded_total(), cv.unencumbered()), (5, 4));
    router.withdraw_free(&f.a, &f.coll, &4);
    assert_eq!((cv.recorded_total(), cv.total_assets()), (0, 0));
    assert_eq!(token.balance(&f.a), initial - 1);
    assert!(router.try_withdraw(&f.a, &f.m, &1).is_err());
    cv.deposit(&100);
    assert_eq!(cv.total_supply(), 100 * SHARE_SCALE);
    assert_eq!(cv.preview_withdraw(&100), cv.free_shares());
    router.withdraw_free(&f.a, &f.coll, &100);
    assert_eq!(token.balance(&f.a), initial - 1);
}

#[test]
fn zero_value_allocation_still_protects_the_next_transfer() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &10_000);
    cv.sync_balance();
    assert_eq!((cv.allocation(&f.m), cv.free_shares()), (0, 0));
    assert!(cv.allocated_shares(&f.m) > 0);
    assert!(f.market().debtOf(&f.a) > 0);
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &5);
    assert_eq!(cv.unencumbered(), 0);
    let before = snapshot(&f);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &1).is_err());
    assert_eq!(snapshot(&f), before);
}

#[test]
fn residual_lending_shares_still_require_recipient_eligibility() {
    let f = F::wasm();
    let vault = f.share_vault(&f.b, &f.lv);
    let cv = CollateralVaultClient::new(&f.e, &vault);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let shares = token::Client::new(&f.e, &f.lv);
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    let initial = shares.balance(&f.b);
    let amount = 2 * SHARE_SCALE + 1;
    cv.deposit(&amount);
    router.withdraw_free(&f.b, &f.lv, &amount);
    shares.transfer(&f.b, &vault, &amount);
    assert_eq!((cv.total_supply(), cv.unencumbered()), (0, amount));
    cash.set_authorized(&f.b, &false);
    assert!(router.try_withdraw_free(&f.b, &f.lv, &amount).is_err());
    assert_eq!((cv.recorded_total(), shares.balance(&vault)), (0, amount));
    cash.set_authorized(&f.b, &true);
    router.withdraw_free(&f.b, &f.lv, &amount);
    assert_eq!(shares.balance(&f.b), initial);
    assert_eq!((cv.total_supply(), shares.balance(&vault)), (0, 0));
    assert!(router.try_withdraw_free(&f.b, &f.lv, &1).is_err());
}
