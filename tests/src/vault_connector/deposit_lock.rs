//! #124 · 직접 전송과 클로백으로 환율이 바뀐 담보 볼트에서 실제 WASM 경로를 검증함
use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::{CollateralVaultClient, Error as CvError};
use radius_repo_router::BatchAction::{Deposit, Lock, Open};

const MATURITY: u64 = 1000 + 30 * DAY;

// 직접 전송 1·2 단위 뒤 동일 금액, 한 단위 적은 잠금, 한 단위 많은 예치를 대조함.
// 전액을 잠그면 기존 자유 지분이 없어도 이번에 발행한 지분을 정확히 배정해야 함.
#[test]
fn router_rounding_matrix_after_direct_transfers() {
    for top_up in [false, true] {
        for donation in [0, 1, 2] {
            let x = if top_up { 1_000 } else { 10_000 };
            for (deposit, lock) in [(x, x), (x, x - 1), (x + 1, x)] {
                let f = F::wasm();
                let cv = CollateralVaultClient::new(&f.e, &f.cv);
                let router = RepoRouterClient::new(&f.e, &f.router);
                if top_up {
                    f.open();
                }
                if donation > 0 {
                    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &donation);
                }
                let before = cv.allocated_shares(&f.m);
                let supply = cv.total_supply();
                let total = cv.total_assets();
                let minted = deposit * (supply + 1_000_000) / (total + 1);
                let expected = if deposit == lock {
                    minted
                } else {
                    // 기존 부분 잠금은 예치 후 환율을 적용해 필요한 지분을 올림함
                    let d = total + deposit + 1;
                    (lock * (supply + minted + 1_000_000) + d - 1) / d
                };
                if top_up {
                    router.top_up(&f.a, &f.m, &deposit, &lock);
                } else {
                    router.open(&f.a, &f.m, &deposit, &lock, &9_000, &MATURITY);
                }
                assert_eq!(cv.total_assets(), total + deposit);
                assert_eq!(cv.total_supply(), supply + minted);
                assert_eq!(cv.allocated_shares(&f.m), before + expected);
                assert_eq!(cv.free_shares(), minted - expected);
                assert!(f.market().check_account_status(&f.a));
            }
        }
    }
}

// 두 대여자가 같은 볼트를 사용함. 자유 지분이 남거나 모두 소진된 상태에서 보충함.
// B의 지분은 보존하며, B의 자산 환산액에는 외부 입금과 회수로 달라진 환율이 적용됨.
#[test]
fn top_up_only_locks_new_shares_after_clawback() {
    for (free, donation, loss) in [(0, 0, 2), (0, 1, 3), (0, 3, 2), (10, 1, 3), (10, 1, 0)] {
        let f = F::wasm();
        let mut terms = f.market().config().params;
        terms.lender = f.third.clone();
        let (b, lv) = f.create(&terms);
        LendingClient::new(&f.e, &lv).deposit(&1000, &f.third, &f.third, &f.third);
        let cv = CollateralVaultClient::new(&f.e, &f.cv);
        let router = RepoRouterClient::new(&f.e, &f.router);
        router.open(&f.a, &f.m, &(250 + free), &100, &70, &MATURITY);
        router.open(&f.a, &b, &0, &150, &100, &MATURITY);
        if donation > 0 {
            token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &donation);
        }
        if loss > 0 {
            token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &loss);
        }
        let old_free = cv.free_shares();
        let old_b = (cv.allocated_shares(&b), f.market_at(&b).position(&f.a));
        let minted = 100 * (cv.total_supply() + 1_000_000) / (cv.total_assets() + 1);
        router.top_up(&f.a, &f.m, &100, &100);
        assert_eq!(cv.free_shares(), old_free);
        assert_eq!(cv.allocated_shares(&f.m), 100_000_000 + minted);
        assert_eq!(
            (cv.allocated_shares(&b), f.market_at(&b).position(&f.a)),
            old_b
        );
    }
}

// 배치의 인접한 동일 금액 예치·잠금에도 같은 정책을 적용함.
#[test]
fn adjacent_batch_uses_minted_shares() {
    let f = F::wasm();
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &2);
    let actions = soroban_sdk::vec![
        &f.e,
        Deposit(f.m.clone(), 10_000),
        Lock(f.m.clone(), 10_000),
        Open(f.m.clone(), 9_000, MATURITY)
    ];
    RepoRouterClient::new(&f.e, &f.router).batch(&f.a, &actions);
    assert_eq!(cv.allocated_shares(&f.m), 3_333_333_333);
    assert_eq!(cv.allocation(&f.m), 9_999);
    assert_eq!(cv.free_shares(), 0);
}

// 101 예치 후 배정 가치는 100임. P2가 92이면 한도에 도달하므로 전체 거래를 되돌림.
#[test]
fn actual_allocation_controls_health_and_rollback() {
    // 직접 입금액이 크면 내림으로 생기는 평가 차이가 자산 최소 단위 1보다 클 수 있음
    for (donation, amount, rejected, allowed, value) in [
        (2, 101, 91, 90, 100),
        (6_000_000_000, 10_000, 9_000, 5_000, 6_000),
    ] {
        let f = F::wasm();
        let router = RepoRouterClient::new(&f.e, &f.router);
        token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &donation);
        token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &donation);
        let before = snapshot(&f);
        assert_eq!(
            router.try_open(&f.a, &f.m, &amount, &amount, &rejected, &MATURITY),
            Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
        );
        assert_eq!(snapshot(&f), before);
        router.open(&f.a, &f.m, &amount, &amount, &allowed, &MATURITY);
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), value);
    }
}

// 0 지분이 발행되는 예치는 전송 전에 거절하고 기존 직접 입금액을 보존함.
#[test]
fn zero_mint_reverts_the_entire_open() {
    let f = F::wasm();
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &100);
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &1_000_000);
    let before = snapshot(&f);
    let router = RepoRouterClient::new(&f.e, &f.router);
    assert_eq!(
        router.try_open(&f.a, &f.m, &1, &1, &10, &MATURITY),
        Err(Ok(CvError::ZeroShares.into()))
    );
    assert_eq!(snapshot(&f), before);
}

// 추가 차입도 같은 경로를 사용함. 클로백 직후 보충할 때 기존 지분을 건드리지 않음.
#[test]
fn repeated_draw_and_top_up_after_loss_use_real_issuance() {
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &2);
    let old = cv.allocated_shares(&f.m);
    r.top_up(&f.a, &f.m, &1_000, &1_000);
    assert_eq!(cv.allocated_shares(&f.m), old + 1_000_200_020);
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &1);
    let minted = cv.preview_deposit(&100);
    let before = cv.allocated_shares(&f.m);
    f.e.ledger().set_timestamp(1001);
    r.open(&f.a, &f.m, &100, &100, &50, &MATURITY);
    assert_eq!(cv.allocated_shares(&f.m), before + minted);
    assert_eq!(cv.free_shares(), 0);
    assert_eq!(f.market().position(&f.a).unwrap().principal, 9050);
}

// 볼트 소유자만 서명해도 고정 Router를 통하지 않으면 직접 배정할 수 없음.
#[test]
fn owner_cannot_bypass_router_with_combined_call() {
    let f = F::wasm();
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let before = snapshot(&f);
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.cv,
            fn_name: "deposit_and_lock",
            args: (&f.m, 100i128).into_val(&f.e),
            sub_invokes: &[MockAuthInvoke {
                contract: &f.coll,
                fn_name: "transfer",
                args: (&f.a, &f.cv, 100i128).into_val(&f.e),
                sub_invokes: &[],
            }],
        },
    }]);
    assert!(cv.try_deposit_and_lock(&f.m, &100).is_err());
    assert_eq!(snapshot(&f), before);
}
