//! WASM 인터페이스와 외부 발행 자산의 Testnet SAC 주소를 오프라인에서 확인함
use super::std;
use std::process::Command;

mod abi;

const PASSPHRASE: &str = "Test SDF Network ; September 2015";

// Local·Testnet 공통 배포 함수가 만드는 두 정책을 서명이나 원장 제출 없이 확인함
#[test]
fn fresh_cash_assets_use_act365_fixed() {
    let output = Command::new("bash")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["-ec", r#"
            source ../scripts/deploy_steps.sh
            cash=USDC
            usdm1=USDM1
            invoke() {
                [[ $2 == protocol_config && $3 == set_lending_asset && $4 == --asset && $6 == --policy ]]
                printf '%s %s %s\n' "$1" "$5" "$7"
            }
            configure_lending_assets
        "#])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut lines = std::str::from_utf8(&output.stdout).unwrap().lines();
    for prefix in ["policy-lending USDC ", "policy-lending-usdm1 USDM1 "] {
        let policy = lines.next().unwrap().strip_prefix(prefix).unwrap();
        let policy: serde_json::Value = serde_json::from_str(policy).unwrap();
        assert_eq!(policy["day_count_basis"], 365);
        assert_eq!(policy["min_debt"], "1000000");
    }
    assert!(lines.next().is_none());
}

// 임의의 발행자로 SAC를 독립 계산하고 배포 스크립트의 사전 검사를 실행함
#[test]
fn deployment_checks_testnet_sac_addresses() {
    use sha2::{Digest, Sha256};
    use std::string::ToString;
    use stellar_xdr::{
        AlphaNum12, AlphaNum4, Asset, ContractId, ContractIdPreimage, Hash, HashIdPreimage,
        HashIdPreimageContractId, Limits, ScAddress, WriteXdr,
    };

    let mut check = Command::new("bash");
    check
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["../scripts/DEPLOY_TESTNET.sh", "--check"])
        .env_remove("STELLAR_DEPLOYER_KEY")
        .env("STELLAR_TESTNET_ASSETS", "wisdomtree");
    let network = Sha256::digest(PASSPHRASE);
    let mut book = serde_json::json!({"network":"testnet","networkId":std::format!("{network:x}")});
    for (i, (name, symbol)) in [
        ("cash", "USDC"),
        ("usdm1", "USDM1"),
        ("collateral", "WTGXX"),
    ]
    .into_iter()
    .enumerate()
    {
        let account = stellar_strkey::ed25519::PublicKey([i as u8 + 1; 32]).to_string();
        let issuer = account.parse().unwrap();
        let asset = if symbol.len() <= 4 {
            Asset::CreditAlphanum4(AlphaNum4 {
                asset_code: symbol.parse().unwrap(),
                issuer,
            })
        } else {
            Asset::CreditAlphanum12(AlphaNum12 {
                asset_code: symbol.parse().unwrap(),
                issuer,
            })
        };
        let preimage = HashIdPreimage::ContractId(HashIdPreimageContractId {
            network_id: Hash(network.into()),
            contract_id_preimage: ContractIdPreimage::Asset(asset),
        });
        let hash = Sha256::digest(preimage.to_xdr(Limits::none()).unwrap());
        let sac = ScAddress::Contract(ContractId(Hash(hash.into())));
        book["issuers"][name] = account.as_str().into();
        book["contracts"][name] = sac.to_string().into();
    }
    // 테스트 주소록을 표준 입력으로 전달해 Sandbox 체크아웃 없이 검사함
    let mut run = |book: &serde_json::Value| {
        let mut child = check
            .env("RADIUS_ASSET_BOOK", "/dev/stdin")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), book).unwrap();
        child.wait_with_output().unwrap()
    };
    let ok = run(&book);
    assert!(
        ok.status.success(),
        "{}",
        std::string::String::from_utf8_lossy(&ok.stderr)
    );
    let mut wrong = book.clone();
    wrong["networkId"] = "other".into();
    assert!(!run(&wrong).status.success());
    let mut mock = book.clone();
    mock["issuers"]["collateral"] = book["issuers"]["cash"].clone();
    assert!(!run(&mock).status.success());
    book["contracts"]["collateral"] = "wrong".into();
    let bad = run(&book);
    assert!(!bad.status.success());
    assert!(std::string::String::from_utf8_lossy(&bad.stderr)
        .contains("WTGXX issuer and Testnet SAC do not match"));
}

// 실제 배포 함수에서 전송만 대체하고, 생성자와 ProtocolConfig가 같은 가격원을 연결하는지 검사함
#[test]
fn deployment_uses_one_feed_for_nav_and_liquidation() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let output = Command::new("bash")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("STELLAR_NETWORK_PASSPHRASE", PASSPHRASE)
        .args(["-c", r#"
set -euo pipefail
source ../scripts/deploy_steps.sh
issuer=admin issuer_key=unused code_admin=admin collateral=wtgxx cash=usdc usdm1=usdm1
# 주소 대신 배포 이름을 사용해 각 참조가 실제 배포 대상인지 검사함
contract_id() {
    [[ " ${order[*]} " == *" $1 "* && " ${modules[*]} " == *" $1 "* ]] || exit 1
    echo "$1"
}
wasm_hash() { echo "$1"; }
submit() { :; }
deploy() {
    case "$1" in
        price_feed_adapter|price_adapter) jq -cn --argjson cfg "$3" --arg name "$1" '{($name):$cfg}' ;;
        nav_oracle) [[ "$6" == --initial_source && "$7" == price_feed_adapter ]] ;;
        integration_price) [[ "$4" == --collateral && "$5" == "$collateral" ]] ;;
    esac
}
invoke() {
    case "$1" in
        policy-collateral|policy-nav) jq -cn --argjson cfg "${!#}" --arg name "$1" '{($name):$cfg}' ;;
    esac
}
deploy_protocol
"#])
        .output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        std::string::String::from_utf8_lossy(&output.stderr)
    );
    let mut config = json!({});
    for item in
        serde_json::Deserializer::from_slice(&output.stdout).into_iter::<serde_json::Value>()
    {
        for (key, value) in item.unwrap().as_object().unwrap() {
            config[key] = value.clone();
        }
    }
    assert_eq!(
        config["policy-collateral"]["price_adapter"],
        "price_adapter"
    );
    assert_eq!(config["policy-collateral"]["liquidation_ltv"], 9500);
    assert_eq!(config["policy-collateral"]["liquidation_discount_bps"], 200);
    assert_eq!(
        config["policy-nav"],
        json!({"adapter":"nav_oracle","floor":"9500000","ceiling":"10200000"})
    );
    let nav = &config["price_feed_adapter"];
    let prices = &config["price_adapter"]["mode"]["Oracle"];
    assert_eq!(nav["feed"], "integration_price");
    assert_eq!(nav["max_age"], 259200);
    assert_eq!(nav["decimals"], 7);
    assert_eq!(
        nav["network_id"],
        std::format!("{:x}", Sha256::digest(PASSPHRASE))
    );
    for field in ["feed", "network_id", "max_age", "decimals"] {
        assert_eq!(prices[field], nav[field]);
    }
    assert_eq!(prices["backend"], "Sep40");
    assert_eq!(prices["base"], json!({"Other":"USD"}));
    assert_eq!(nav["feed_asset"], json!({"Stellar":"wtgxx"}));
    assert_eq!(
        prices["bindings"],
        json!([
            {"asset":"wtgxx","feed_asset":{"Stellar":"wtgxx"},"min_price":"8000000","max_price":"10200000"},
            {"asset":"usdc","feed_asset":{"Other":"USDC"},"min_price":"9800000","max_price":"10200000"},
            {"asset":"usdm1","feed_asset":{"Other":"USDM1"},"min_price":"9800000","max_price":"10200000"}
        ])
    );
}
