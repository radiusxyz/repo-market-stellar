//! RepoRouter #122 · 마켓을 지정하지 않는 자유 담보 인출과 환매
use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::CollateralVaultClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_types::Error;

// 준비. 현금 자산은 지원 자산이지만 이를 담보로 쓰는 마켓이 없음. 보유자가 그 볼트를 만들고 5,000을 예치함
// 실행. 마켓을 받는 인출을 시도한 뒤 담보 자산으로 일부를 인출하고 남은 지분을 환매함
// 기대 결과. 마켓 경로는 UnknownMarket으로 거절되고 자산 경로로는 전액이 소유자에게 돌아옴
#[test]
fn collateral_without_any_market_leaves_by_asset() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cash = token::Client::new(&f.e, &f.cash);
    let initial = cash.balance(&f.a);
    let vault = f.share_vault(&f.a, &f.cash);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&vault, &true);
    let cv = CollateralVaultClient::new(&f.e, &vault);
    cv.deposit(&5_000);
    assert_eq!(cash.balance(&vault), 5_000);
    assert!(cv.allocations().is_empty());
    assert_eq!(
        router.try_withdraw(&f.a, &f.cash, &5_000),
        Err(Ok(Error::UnknownMarket.into()))
    );
    assert_eq!(
        router.try_redeem(&f.a, &f.cash, &1),
        Err(Ok(Error::UnknownMarket.into()))
    );

    router.withdraw_free(&f.a, &f.cash, &2_000);
    assert_eq!(cash.balance(&f.a), initial - 3_000);
    let shares = cv.free_shares();
    assert!(shares > 0);
    router.redeem_free(&f.a, &f.cash, &shares);
    assert_eq!(cash.balance(&f.a), initial);
    assert_eq!(cash.balance(&vault), 0);
    assert_eq!(
        (cv.free_shares(), cv.total_supply(), cv.recorded_total()),
        (0, 0, 0)
    );
    assert!(router.try_withdraw_free(&f.a, &f.cash, &1).is_err());
}

// 준비. 담보 10,000을 잠근 대출이 있고 자유 담보 1,000을 더 예치함
// 실행. 건전한 동안 자유 담보를 인출하고, 자유분을 넘는 금액과 잠긴 지분의 환매를 시도함
// 기대 결과. 자유 담보만 나가고 잠긴 배정과 채무는 그대로임. 거절된 호출은 상태를 바꾸지 않음
#[test]
fn only_unlocked_collateral_leaves_while_a_loan_is_open() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let collateral = token::Client::new(&f.e, &f.coll);
    f.open();
    cv.deposit(&1_000);
    let due = f.market().position(&f.a).unwrap().due;
    let held = collateral.balance(&f.a);

    router.withdraw_free(&f.a, &f.coll, &400);
    assert_eq!(collateral.balance(&f.a), held + 400);
    assert_eq!(cv.allocation(&f.m), 10_000);
    assert_eq!(cv.unencumbered(), 600);

    let before = snapshot(&f);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &601).is_err());
    assert_eq!(snapshot(&f), before);
    assert!(router
        .try_redeem_free(&f.a, &f.coll, &(cv.free_shares() + 1))
        .is_err());
    assert_eq!(snapshot(&f), before);

    router.redeem_free(&f.a, &f.coll, &cv.free_shares());
    assert_eq!(collateral.balance(&f.a), held + 1_000);
    assert_eq!(cv.allocation(&f.m), 10_000);
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(f.market().position(&f.a).unwrap().due, due);
}

// 준비. 자유 담보가 남은 대출의 담보 가격을 낮춰 차입 한도를 넘김
// 실행. 같은 금액을 마켓 경로와 자산 경로로 인출하고 환매도 시도함
// 기대 결과. 두 경로 모두 Undercollateralized로 거절되고 잔액, 지분, 배정이 유지됨
#[test]
fn final_check_matches_the_market_path_when_the_vault_has_allocations() {
    let f = F::oracle();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    f.open();
    cv.deposit(&1_000);
    router.withdraw_free(&f.a, &f.coll, &10);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &Some(radius_price_adapter::PriceData {
            price: 50_000_000,
            timestamp: 1000,
        }),
    );
    assert!(!f.market().check_account_status(&f.a));
    let before = snapshot(&f);
    let refused = Err(Ok(Error::Undercollateralized.into()));
    assert_eq!(router.try_withdraw(&f.a, &f.m, &10), refused);
    assert_eq!(router.try_withdraw_free(&f.a, &f.coll, &10), refused);
    assert_eq!(router.try_redeem_free(&f.a, &f.coll, &1), refused);
    assert_eq!(snapshot(&f), before);
    // 가격을 읽을 수 없어도 채무가 있으면 자유 담보는 나가지 않음
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    assert!(router.try_withdraw_free(&f.a, &f.coll, &10).is_err());
    assert_eq!(snapshot(&f), before);
}

// 준비. 대출이 없는 소유자가 담보를 예치한 뒤 신규 개설이 중지되고 KYC/KYB 기록이 철회되며 가격도 사라짐
// 실행. 담보 자산으로 전액을 인출함
// 기대 결과. 배정이 없어 자격과 가격을 읽지 않고 전액이 돌아옴
#[test]
fn owner_without_a_loan_exits_during_a_pause_revocation_and_price_outage() {
    let f = F::oracle();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let collateral = token::Client::new(&f.e, &f.coll);
    let initial = collateral.balance(&f.a);
    CollateralVaultClient::new(&f.e, &f.cv).deposit(&7_000);
    registry.pause_openings(&true);
    PermissionAdapterClient::new(&f.e, &registry.permission_adapter()).revoke(&f.a, &f.coll);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    assert!(!registry.is_eligible(&f.a, &f.coll));
    router.withdraw_free(&f.a, &f.coll, &7_000);
    assert_eq!(collateral.balance(&f.a), initial);
    assert_eq!(collateral.balance(&f.cv), 0);
}

// 준비. 소유자가 자유 담보 1,000을 가진 볼트
// 실행. 서명 없는 호출, 제3자의 서명, 볼트가 없는 보유자와 자산, 0과 음수 수량을 시도한 뒤 정확한 승인 트리로 인출함
// 기대 결과. 모두 거절되고 상태가 유지됨. 소유자 서명 1개로만 성공하며 담보는 소유자에게만 감
#[test]
fn refuses_other_signers_unknown_vaults_and_bad_amounts() {
    check_withdraw_auth(false);
}

// #82 지분 없이 직접 수령한 자산에도 정상 인출과 같은 서명 범위를 요구함
#[test]
fn residual_withdrawal_requires_the_same_owner_and_router_authorization() {
    check_withdraw_auth(true);
}

fn check_withdraw_auth(direct_transfer: bool) {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let collateral = token::Client::new(&f.e, &f.coll);
    if direct_transfer {
        collateral.transfer(&f.a, &f.cv, &1_000);
    } else {
        CollateralVaultClient::new(&f.e, &f.cv).deposit(&1_000);
    }
    let before = snapshot(&f);
    // 볼트가 없는 보유자와, 볼트가 없는 자산
    assert_eq!(
        router.try_withdraw_free(&f.third, &f.coll, &1),
        Err(Ok(Error::NoCollateral.into()))
    );
    assert_eq!(
        router.try_withdraw_free(&f.a, &f.m, &1),
        Err(Ok(Error::NoCollateral.into()))
    );
    assert_eq!(
        router.try_redeem_free(&f.a, &f.cash, &1),
        Err(Ok(Error::NoCollateral.into()))
    );
    for amount in [0, -1] {
        assert!(router.try_withdraw_free(&f.a, &f.coll, &amount).is_err());
        assert!(router.try_redeem_free(&f.a, &f.coll, &amount).is_err());
    }
    assert_eq!(snapshot(&f), before);

    f.e.mock_auths(&[]);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &1_000).is_err());
    let call = [MockAuthInvoke {
        contract: &f.cv,
        fn_name: "withdraw",
        args: (1_000i128,).into_val(&f.e),
        sub_invokes: &[],
    }];
    let root = MockAuthInvoke {
        contract: &f.router,
        fn_name: "withdraw_free",
        args: (&f.a, &f.coll, 1_000i128).into_val(&f.e),
        sub_invokes: &call,
    };
    // 제3자가 같은 호출에 서명해도 소유자의 볼트는 열리지 않음
    f.e.mock_auths(&[MockAuth {
        address: &f.third,
        invoke: &root,
    }]);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &1_000).is_err());
    // 서명한 금액과 다른 금액은 거절됨
    let approved = [MockAuth {
        address: &f.a,
        invoke: &root,
    }];
    f.e.mock_auths(&approved);
    assert!(router.try_withdraw_free(&f.a, &f.coll, &999).is_err());
    // 볼트를 직접 호출하는 우회도 Router 승인이 없어 거절됨
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &call[0],
    }]);
    assert!(CollateralVaultClient::new(&f.e, &f.cv)
        .try_withdraw(&1_000)
        .is_err());
    f.e.mock_all_auths();
    assert_eq!(snapshot(&f), before);

    let held = collateral.balance(&f.a);
    f.e.mock_auths(&approved);
    router.withdraw_free(&f.a, &f.coll, &1_000);
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(f.e.auths()[0].0, f.a);
    f.e.mock_all_auths();
    assert_eq!(collateral.balance(&f.a), held + 1_000);
    assert_eq!(collateral.balance(&f.cv), 0);
}
