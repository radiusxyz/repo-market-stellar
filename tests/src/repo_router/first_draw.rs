//! 볼트가 없는 보유자의 첫 차입이 한 거래에서 담보 볼트를 만드는지 검증함

use super::*;

// 볼트가 없는 차입자 third에게 담보를 주고, 발행자가 예상 볼트 주소를 승인했는지 여부를 고른다.
fn holder_without_vault(f: &F, authorize_vault: bool) -> Address {
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    assert_eq!(vf.vault_of(&f.third, &f.coll), None);
    let predicted = vf.vault_address(&f.third, &f.coll);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    sac.mint(&f.third, &10000);
    if authorize_vault {
        sac.set_authorized(&predicted, &true);
    }
    predicted
}

// 최상위 호출의 자원 사용량을 출력하고 Mainnet·Testnet 거래 한도 안인지 확인한다.
fn within_network_limits(f: &F, label: &str) {
    extern crate std;
    let used = f.e.cost_estimate().resources();
    std::println!(
        "first draw with a new vault ({label}): {} instructions, {} bytes",
        used.instructions,
        used.mem_bytes
    );
    assert!(used.instructions > 0 && used.instructions <= 400_000_000);
    assert!(used.mem_bytes > 0 && used.mem_bytes <= 41_943_040);
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 볼트가 없는 보유자가 승인 한 번으로 볼트 생성·예치·잠금·차입을 끝낸다.
// 사전 조건: 발행자가 예상 볼트 주소를 승인했고 보유자에게는 볼트가 없다.
// 실행: RepoRouter.open을 한 번 호출한다.
// 기대 결과: 볼트가 미리 조회한 주소에 생기고, 담보가 그 볼트에 잠기며, 보유자의 승인은 최상위 한 건이다.
#[test]
fn first_draw_creates_the_vault_at_the_predicted_address_with_one_approval() {
    let f = F::wasm();
    let predicted = holder_without_vault(&f, true);
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let maturity = f.market().config().params.maturity;
    assert!(!predicted.exists());
    RepoRouterClient::new(&f.e, &f.router).open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    within_network_limits(&f, "base collateral");
    let auths = f.e.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths.get(0).unwrap().0, f.third);
    assert_eq!(vf.vault_of(&f.third, &f.coll), Some(predicted.clone()));
    assert_eq!(
        vf.vault_identity(&predicted),
        Some((f.third.clone(), f.coll.clone()))
    );
    let cv = CollateralClient::new(&f.e, &predicted);
    assert_eq!(cv.owner(), f.third);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&predicted), 10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.third), 0);
    assert_eq!(f.market().position(&f.third).unwrap().principal, 9000);
    // 두 번째 차입은 같은 볼트를 그대로 쓴다.
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.third, &1000);
    RepoRouterClient::new(&f.e, &f.router).open(&f.third, &f.m, &1000, &1000, &900, &maturity);
    assert_eq!(vf.vault_of(&f.third, &f.coll), Some(predicted.clone()));
    assert_eq!(cv.allocation(&f.m), 11000);
}

// [유형: 전체 WASM 통합 · 실패·롤백]
// 검증 대상: 볼트를 만든 뒤의 단계가 실패하면 볼트·예치·잠금이 함께 취소된다.
// 사전 조건: 발행자가 예상 볼트 주소를 승인했고 보유자에게는 볼트가 없다.
// 실행: 최종 LTV 검사를 통과하지 못하는 조건으로 개시한다.
// 기대 결과: 볼트 컨트랙트와 팩토리 매핑이 남지 않고 담보는 지갑에 그대로다. 이후 정상 조건의 개시는 성공한다.
#[test]
fn failed_first_draw_leaves_no_vault_deposit_or_lock() {
    let f = F::wasm();
    let predicted = holder_without_vault(&f, true);
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let maturity = f.market().config().params.maturity;
    assert!(r
        .try_open(&f.third, &f.m, &1000, &1000, &9000, &maturity)
        .is_err());
    assert_eq!(vf.vault_of(&f.third, &f.coll), None);
    assert_eq!(vf.vault_identity(&predicted), None);
    assert!(!predicted.exists());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.third), 10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&predicted), 0);
    assert!(f.market().position(&f.third).is_none());
    r.open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    assert_eq!(vf.vault_of(&f.third, &f.coll), Some(predicted));
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 발행자가 승인하지 않은 주소에는 볼트가 생기지 않고, 예상 주소를 승인한 뒤에는 차입이 된다.
// 사전 조건: 보유자에게 볼트가 없고 예상 볼트 주소는 담보 SAC 보유 승인을 받지 않았다.
// 실행: 승인 전과 후에 각각 개시한다.
// 기대 결과: 승인 전에는 거부되고 볼트가 남지 않는다. 승인 후에는 같은 주소에 볼트가 생긴다.
#[test]
fn unauthorized_vault_address_is_refused_until_the_issuer_authorizes_it() {
    let f = F::wasm();
    let predicted = holder_without_vault(&f, false);
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let maturity = f.market().config().params.maturity;
    assert!(r
        .try_open(&f.third, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    assert_eq!(vf.vault_of(&f.third, &f.coll), None);
    assert!(!predicted.exists());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.third), 10000);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&predicted, &true);
    r.open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    assert_eq!(vf.vault_of(&f.third, &f.coll), Some(predicted));
}

// [유형: 전체 WASM 통합 · 자격]
// 검증 대상: 신규 개설이 중지됐거나 보유자가 자격이 없으면 볼트를 만들지 않는다.
// 사전 조건: 발행자가 예상 볼트 주소를 승인했고 보유자에게는 볼트가 없다.
// 실행: 개설 중지 상태와 KYC 승인 취소 상태에서 각각 개시한다.
// 기대 결과: Paused, Ineligible로 거부되고 볼트가 남지 않는다.
#[test]
fn no_vault_is_created_while_paused_or_for_an_ineligible_holder() {
    let f = F::wasm();
    let predicted = holder_without_vault(&f, true);
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let maturity = f.market().config().params.maturity;
    registry.pause_openings(&true);
    assert!(r
        .try_open(&f.third, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    assert_eq!(vf.vault_of(&f.third, &f.coll), None);
    assert!(!predicted.exists());
    registry.pause_openings(&false);
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(
        &f.e,
        &registry.permission_adapter(),
    );
    kyc.revoke(&f.third, &f.coll);
    assert!(r
        .try_open(&f.third, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    assert_eq!(vf.vault_of(&f.third, &f.coll), None);
    assert!(!predicted.exists());
    kyc.set_approval(&f.third, &f.coll, &u64::MAX);
    r.open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    assert_eq!(vf.vault_of(&f.third, &f.coll), Some(predicted));
}

// [유형: 전체 WASM 통합 · 재담보]
// 검증 대상: LendingVault 지분을 재담보하는 2·3단계 첫 차입도 지분 볼트를 같은 거래에서 만든다.
// 사전 조건: 1단계 포지션이 열려 있고, 2·3단계 차입자에게는 해당 지분의 볼트가 없다.
// 실행: 지분 볼트를 따로 배포하지 않고 2단계와 3단계를 차례로 개시한다.
// 기대 결과: 각 지분 볼트가 예상 주소에 생기고, 원담보 토큰은 최하단 볼트에만 남는다.
#[test]
fn repledged_shares_open_without_a_vault_at_depths_two_and_three() {
    let f = F::wasm();
    f.open();
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.grace_period = 0;
    p.liquidation_ltv = 0;
    p.lender = f.third.clone();
    p.borrow_ltv -= 100;
    p.apr = 1;
    let (m2, lv2) = f.create(&p);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    let bcv = vf.vault_address(&f.b, &f.lv);
    assert_eq!(vf.vault_of(&f.b, &f.lv), None);
    f.e.cost_estimate().budget().reset_unlimited();
    r.open(
        &f.b,
        &m2,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &p.maturity,
    );
    within_network_limits(&f, "re-pledge, depth 2");
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(vf.vault_of(&f.b, &f.lv), Some(bcv.clone()));
    let d = Address::generate(&f.e);
    let u = token::StellarAssetClient::new(&f.e, &f.cash);
    u.set_authorized(&d, &true);
    u.mint(&d, &100000);
    p.collateral = lv2.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = d.clone();
    p.borrow_ltv -= 100;
    let (m3, lv3) = f.create(&p);
    LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
    let ccv = vf.vault_address(&f.third, &lv2);
    assert_eq!(vf.vault_of(&f.third, &lv2), None);
    f.e.cost_estimate().budget().reset_unlimited();
    r.open(
        &f.third,
        &m3,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &7000,
        &p.maturity,
    );
    within_network_limits(&f, "re-pledge, depth 3");
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(vf.vault_of(&f.third, &lv2), Some(ccv.clone()));
    assert_eq!(
        CollateralClient::new(&f.e, &bcv).allocation(&m2),
        10000 * SHARE_SCALE
    );
    assert_eq!(
        CollateralClient::new(&f.e, &ccv).allocation(&m3),
        10000 * SHARE_SCALE
    );
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&bcv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&ccv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m2).debtOf(&f.b) > 0);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m3).debtOf(&f.third) > 0);
}
