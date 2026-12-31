//! #81 · 모의 발행자 한 명의 USDC·USDM1 SAC를 준비해 자산별 승인과 실제 지급을 대조함.
use super::*;
use radius_protocol_config::ProtocolConfigClient;
use soroban_sdk::{xdr, TryIntoVal};

// SDK 기본 테스트 자산은 코드가 aaa임. 같은 발행자 아래 4자리·5자리 코드를 각각 배포함.
fn cash_assets(e: &Env) -> (Address, Address, Address) {
    let seed = e.register_stellar_asset_contract_v2(Address::generate(e));
    seed.issuer().set_flag(IssuerFlags::RequiredFlag);
    seed.issuer().set_flag(IssuerFlags::RevocableFlag);
    let xdr::Asset::CreditAlphanum4(base) = seed.asset() else {
        unreachable!()
    };
    let deploy = |asset| -> Address {
        e.host()
            .invoke_function(xdr::HostFunction::CreateContract(xdr::CreateContractArgs {
                contract_id_preimage: xdr::ContractIdPreimage::Asset(asset),
                executable: xdr::ContractExecutable::StellarAsset,
            }))
            .unwrap()
            .try_into_val(e)
            .unwrap()
    };
    let usdc = deploy(xdr::Asset::CreditAlphanum4(xdr::AlphaNum4 {
        asset_code: xdr::AssetCode4(*b"USDC"),
        issuer: base.issuer.clone(),
    }));
    let usdm1 = deploy(xdr::Asset::CreditAlphanum12(xdr::AlphaNum12 {
        asset_code: xdr::AssetCode12(*b"USDM1\0\0\0\0\0\0\0"),
        issuer: base.issuer,
    }));
    (usdc, usdm1, seed.issuer().address())
}

// G 계정의 신뢰선 승인은 유효하지만 남은 한도 8은 실제 수수료 9보다 작음.
fn limited_usdc_wallet(e: &Env, issuer: Address) -> Address {
    use std::rc::Rc;
    let wallet = e
        .register_stellar_asset_contract_v2(Address::generate(e))
        .issuer()
        .address();
    let account_id = xdr::AccountId::try_from(&wallet).unwrap();
    let asset = xdr::TrustLineAsset::CreditAlphanum4(xdr::AlphaNum4 {
        asset_code: xdr::AssetCode4(*b"USDC"),
        issuer: issuer.try_into().unwrap(),
    });
    let key = xdr::LedgerKey::Trustline(xdr::LedgerKeyTrustLine {
        account_id: account_id.clone(),
        asset: asset.clone(),
    });
    let entry = xdr::LedgerEntry {
        last_modified_ledger_seq: e.ledger().sequence(),
        data: xdr::LedgerEntryData::Trustline(xdr::TrustLineEntry {
            account_id,
            asset,
            balance: 92,
            limit: 100,
            flags: xdr::TrustLineFlags::AuthorizedFlag as u32,
            ext: xdr::TrustLineEntryExt::V0,
        }),
        ext: xdr::LedgerEntryExt::V0,
    };
    e.host()
        .add_ledger_entry(&Rc::new(key), &Rc::new(entry), None)
        .unwrap();
    wallet
}

#[test]
fn new_market_fee_policy_checks_both_assets_and_rejects_the_issuer_after_admin_change() {
    let f = F::wasm();
    let e = &f.e;
    let pc = ProtocolConfigClient::new(e, &f.protocol_config);
    let policy = pc.lending_policy(&f.cash).unwrap();
    let (usdc, usdm1, issuer) = cash_assets(e);
    pc.remove_lending_asset(&f.cash);
    for asset in [&usdc, &usdm1] {
        let sac = token::StellarAssetClient::new(e, asset);
        sac.set_admin(&f.admin);
        assert!(sac.authorized(&issuer));
        sac.set_authorized(&f.third, &true);
        pc.set_lending_asset(asset, &policy);
        let before = pc.policy();
        assert!(pc.try_set_fee(&1000, &Some(issuer.clone())).is_err());
        assert_eq!(pc.policy(), before);
        pc.set_fee(&1000, &Some(f.third.clone()));
        if asset == &usdc {
            assert!(pc.try_set_lending_asset(&usdm1, &policy).is_err());
            assert!(pc.lending_policy(&usdm1).is_none());
        }
    }
    let old = pc.policy();
    let next = Some(f.b.clone());
    token::StellarAssetClient::new(e, &usdc).set_authorized(&f.b, &true);
    assert!(pc.try_set_fee(&2000, &next).is_err());
    assert!(e.events().all().events().is_empty());
    assert_eq!(pc.policy(), old);
    token::StellarAssetClient::new(e, &usdm1).set_authorized(&f.b, &true);
    e.mock_auths(&[]);
    assert!(pc.try_set_fee(&2000, &next).is_err());
    assert_eq!(pc.policy(), old);
    e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &f.protocol_config,
            fn_name: "set_fee",
            args: (2000u32, next.clone()).into_val(e),
            sub_invokes: &[],
        },
    }]);
    pc.set_fee(&2000, &next);
    assert_eq!(pc.policy().fee_recipient, next);
    assert_eq!(pc.policy().revision, old.revision + 1);
}

// 기본 정책 변경과 등록 해제로 기존 마켓의 수령자 동결 또는 한도 부족을 우회할 수 없음.
#[test]
fn settlement_requires_the_original_recipient_for_both_cash_assets() {
    for (use_usdm1, liquidate, limited) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (false, true, true),
    ] {
        let f = F::wasm();
        let e = &f.e;
        let (usdc, usdm1, issuer) = cash_assets(e);
        let cash = if use_usdm1 { usdm1 } else { usdc };
        let sac = token::StellarAssetClient::new(e, &cash);
        let token = token::Client::new(e, &cash);
        let next = Address::generate(e);
        for who in [&f.a, &f.b, &f.third, &next] {
            sac.set_authorized(who, &true);
        }
        sac.mint(&f.b, &40000);
        sac.mint(&f.a, &1000);
        let pc = ProtocolConfigClient::new(e, &f.protocol_config);
        pc.set_lending_asset(&cash, &pc.lending_policy(&f.cash).unwrap());
        let mut profile = pc.collateral_profile(&f.coll).unwrap();
        profile.price_adapter = e.register(
            FIXED_ADAPTER,
            (FixedAdapterConfig {
                factory: f.factory.clone(),
                assets: soroban_sdk::vec![e, f.coll.clone(), cash.clone()],
            },),
        );
        pc.set_collateral(&f.coll, &profile);
        pc.remove_lending_asset(&f.cash);
        let original = if limited {
            limited_usdc_wallet(e, issuer)
        } else {
            f.third.clone()
        };
        pc.set_fee(&1000, &Some(original.clone()));
        let mut terms = f.market().config().params;
        terms.asset = cash.clone();
        let (id, lv) = MarketFactoryClient::new(e, &f.factory)
            .create_market(&radius_repo_types::MarketRequest::from(&terms));
        sac.set_authorized(&lv, &true);
        let v = radius_lending_vault::LendingVaultClient::new(e, &lv);
        let shares = v.deposit(&20000, &f.b, &f.b, &f.b);
        let m = f.market_at(&id);
        let r = RepoRouterClient::new(e, &f.router);
        r.open(&f.a, &id, &10000, &10000, &9000, &terms.maturity);
        let config = m.config();
        pc.set_fee(&2000, &Some(next.clone()));
        if use_usdm1 {
            pc.remove_lending_asset(&cash);
        }
        e.ledger().set_timestamp(m.liquidation_opens_at());
        if !limited {
            sac.set_authorized(&original, &false);
        }
        let before = token.balance(&original);
        let settle = || {
            if liquidate {
                r.try_liquidate(
                    &id,
                    &radius_repo_types::LiquidationRequest {
                        holder: f.a.clone(),
                        liquidator: f.b.clone(),
                        recipient: f.b.clone(),
                        max_cash: 9090,
                        max_shares: 0,
                        min_seized: 0,
                    },
                )
                .is_ok()
            } else {
                m.try_repay(&f.a, &f.a).is_ok()
            }
        };
        assert!(!settle());
        assert!(e.events().all().events().is_empty());
        assert_eq!(v.position_due(&f.a), 9090);
        assert_eq!(token.balance(&lv), 11000);
        assert_eq!(CollateralClient::new(e, &f.cv).allocation(&id), 10000);
        assert_eq!(token.balance(&next), 0);
        assert_eq!(token.balance(&original), before);
        assert_eq!(m.config(), config);
        if limited {
            // 원래 신뢰선에 수수료 9를 받을 공간을 확보함.
            token.transfer(&original, &f.b, &1);
        } else {
            sac.set_authorized(&original, &true);
        }
        let restored = token.balance(&original);
        assert!(settle());
        assert!(!settle());
        assert_eq!(token.balance(&next), 0);
        assert_eq!(token.balance(&original), restored + 9);
        assert_eq!(m.config(), config);
        assert_eq!(v.position_due(&f.a), 0);
        assert_eq!(CollateralClient::new(e, &f.cv).allocation(&id), 0);
        assert_eq!(v.redeem(&shares, &f.b, &f.b, &f.b), 20081);
        assert_eq!((v.total_supply(), token.balance(&lv)), (0, 0));
    }
}
