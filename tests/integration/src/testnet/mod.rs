//! WASM 인터페이스와 외부 발행 자산의 Testnet SAC 주소를 오프라인에서 확인함
use super::std;
use std::process::Command;

mod abi;

const PASSPHRASE: &str = "Test SDF Network ; September 2015";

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
        .args(["../../scripts/DEPLOY_TESTNET.sh", "--check"])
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
