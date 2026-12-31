//! 배포 생성자와 마켓·볼트·권한 관련 공개 함수의 인자 순서를 확인함
use super::super::{
    ADAPTER, CV, FIXED_ADAPTER, LV, MARKET, MF, MR, NAV_ADAPTER, PC, REGISTRY, ROUTER, VF,
};
use super::std::{collections::BTreeMap, string::ToString, vec::Vec};
use soroban_sdk::xdr::ScSpecEntry;

// Frontend·Sandbox·외부 Keeper가 공유하는 상태별 응답 순서와 사유 번호를 WASM에서 직접 검사함
#[test]
fn liquidation_precheck_wire_format_is_stable() {
    use soroban_sdk::xdr::{ScSpecTypeDef, ScSpecUdtUnionCaseV0};

    let spec = soroban_spec::read::from_wasm(ROUTER).unwrap();
    let udt = |ty: &ScSpecTypeDef| match ty {
        ScSpecTypeDef::Udt(v) => v.name.to_string(),
        _ => panic!("expected a named precheck type"),
    };
    let mut codes = BTreeMap::new();
    let mut states = BTreeMap::new();
    for entry in spec {
        match entry {
            ScSpecEntry::FunctionV0(f) if f.name.0.to_string() == "liquidation_precheck" => {
                assert_eq!(udt(&f.outputs[0]), "LiquidationPreview");
            }
            ScSpecEntry::UdtEnumV0(e) if e.name.to_string() == "LiquidationBlocker" => {
                for case in e.cases.iter() {
                    codes.insert(case.value, case.name.to_string());
                }
            }
            ScSpecEntry::UdtUnionV0(u) if u.name.to_string() == "LiquidationPreview" => {
                for case in u.cases.iter() {
                    let ScSpecUdtUnionCaseV0::TupleV0(t) = case else {
                        panic!("missing precheck payload")
                    };
                    states.insert(
                        t.name.to_string(),
                        t.type_.iter().map(udt).collect::<Vec<_>>(),
                    );
                }
            }
            _ => (),
        }
    }
    assert_eq!(states.len(), 3);
    assert_eq!(states["Ready"], ["LiquidationQuote"]);
    assert_eq!(
        states["Blocked"],
        ["LiquidationBlocker", "LiquidationQuote"]
    );
    assert_eq!(states["Rejected"], ["LiquidationBlocker"]);
    let expected = [
        "InvalidMarket",
        "MissingVault",
        "InvalidVault",
        "InvalidAmount",
        "SelfLiquidation",
        "NoDebt",
        "NotLiquidatable",
        "LenderPriority",
        "InvalidRecipient",
        "PayerIneligible",
        "LendingVaultIneligible",
        "RecipientIneligible",
        "CollateralVaultFrozen",
        "CashLimitExceeded",
        "BelowMinSeized",
        "CheckFailed",
    ];
    for (i, name) in expected.iter().enumerate() {
        assert_eq!(codes[&(i as u32 + 1)], *name);
    }
}

#[test]
fn deployment_and_contract_arguments_match_wasm() {
    const PERMISSION: &[u8] = include_bytes!("../../../artifacts/radius_permission_adapter.wasm");
    const NAV: &[u8] = include_bytes!("../../../artifacts/radius_nav_oracle.wasm");
    for (name, wasm, constructor) in [
        ("collateral_vault", CV, "owner asset router market_factory"),
        ("collateral_vault_factory", VF, "wasm_hash router market_factory"),
        ("lending_vault", LV, "lender asset market engine registry maturity nav_policy terms"),
        ("market_factory", MF, "router registry vault_factory protocol_config market_registry market_hash vault_hash base_assets code_admin"),
        ("market_registry", MR, "admin_address factory_delay"),
        ("nav_oracle", NAV, "owner collateral initial_source source_delay"),
        ("participant_registry", REGISTRY, "admin factory permission_adapter"),
        ("permission_adapter", PERMISSION, "updater upgrade_admin"),
        ("protocol_config", PC, "admin_address max_depth"),
        ("repo_market", MARKET, "factory"),
        ("repo_router", ROUTER, "factory registry vault_factory"),
        ("price_adapter", ADAPTER, "config"),
        ("price_feed_adapter", NAV_ADAPTER, "config"),
        ("fixed_price_adapter", FIXED_ADAPTER, "config"),
    ] {
        let mut methods = BTreeMap::new();
        for entry in soroban_spec::read::from_wasm(wasm).unwrap() {
            if let ScSpecEntry::EventV0(event) = &entry {
                assert_ne!(event.name.to_string(), "FeeDeferred");
                if name == "participant_registry" {
                    assert_ne!(event.name.to_string(), "DelegateSet");
                }
            }
            if let ScSpecEntry::FunctionV0(f) = entry {
                if name == "lending_vault" && f.name.0.to_string() == "pay_fee" {
                    // 이전 bool 반환 규격이 섞이면 새 엔진과 호환되지 않음
                    assert!(f.outputs.is_empty());
                }
                let args = f.inputs.iter().map(|i| i.name.to_string()).collect::<Vec<_>>();
                methods.insert(f.name.0.to_string(), args.join(" "));
            }
        }
        let check = |method: &str, expected: &str| {
            assert_eq!(methods.get(method).map(|s|s.as_str()), Some(expected), "{name}.{method}");
        };
        check("__constructor", constructor);
        if matches!(name, "repo_router" | "repo_market") {
            check("liquidation_precheck", "market request");
            assert!(!methods.contains_key("preview_liquidation"));
        }
        match name {
            "collateral_vault_factory" => check("deploy", "owner asset"),
            "market_factory" => {
                check("create_market_at_version", "request version");
                check("market_engine", "market");
            }
            "market_registry" => check("register", "factory market engine"),
            "lending_vault" => {
                check("deposit", "amount receiver from operator");
                check("withdraw", "amount receiver owner operator");
                check("redeem", "amount receiver owner operator");
                check("market", "");
                check("engine", "");
                check("pay_out", "market holder principal due");
                check("settle", "market holder payer paid remaining");
                check("settle_direct", "market request quote prior_cash");
                check("pay_fee", "market recipient amount");
                for retired in ["deferred_fees", "claim_deferred_fee"] {
                    assert!(!methods.contains_key(retired));
                }
            }
            "protocol_config" => {
                check("set_nav_policy", "asset policy");
                check("set_collateral", "asset profile");
                check("collateral_profile", "asset");
                assert!(!methods.contains_key("liquidation_ltv_cap"));
                assert!(!methods.contains_key("set_liquidation_ltv_cap"));
            }
            "participant_registry" => {
                check("is_lender_eligible", "lender cash");
                check("can_lend", "lender cash");
                check("can_borrow", "participant asset");
                for retired in ["set_delegate", "is_delegate"] {
                    assert!(!methods.contains_key(retired));
                }
            }
            "repo_router" => {
                check("liquidate", "market request");
                check("open", "holder market deposit_amount collateral principal maturity");
                check("withdraw", "holder market amount");
            }
            "repo_market" => {
                check("create", "market config");
                check("config", "market");
                check("open_position", "market holder collateral principal");
                check("keep_alive", "market holder");
                check("settle_direct", "market request");
                check("repay", "market account payer");
                check("isMatured", "market");
                for retired in ["repay_accrued", "repay_accrued_at", "mark_default", "collect_fees"] {
                    assert!(!methods.contains_key(retired));
                }
            }
            _ => (),
        }
    }
}

// 클라이언트가 읽는 WASM 명세에서 LLTV의 입력 위치와 약정 조회 필드를 확인함
#[test]
fn lltv_is_in_the_collateral_profile_and_market_terms_only() {
    use soroban_sdk::xdr::ScSpecTypeDef;
    for (wasm, name, expected) in [
        (PC, "CollateralProfile", Some(ScSpecTypeDef::U32)),
        (MF, "MarketParams", None),
        (MARKET, "MarketTerms", Some(ScSpecTypeDef::U32)),
    ] {
        let fields = soroban_spec::read::from_wasm(wasm)
            .unwrap()
            .into_iter()
            .find_map(|entry| match entry {
                ScSpecEntry::UdtStructV0(s) if s.name.to_string() == name => Some(s.fields),
                _ => None,
            })
            .expect("missing ABI struct");
        let field = fields
            .iter()
            .find(|f| f.name.to_string() == "liquidation_ltv");
        assert_eq!(field.map(|f| &f.type_), expected.as_ref(), "{name}");
    }
}
