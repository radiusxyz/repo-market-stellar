//! Stellar Testnet 전용 지갑 조회. 서명키를 받지 않고 컨트랙트 호출은 시뮬레이션만 함
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, fs, path::PathBuf, process::Command, time::Duration};
use stellar_strkey::Strkey;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PASS: &str = "Test SDF Network ; September 2015";
const RPC: &str = "https://soroban-testnet.stellar.org";
const HORIZON: &str = "https://horizon-testnet.stellar.org";
fn asset_book_path() -> PathBuf {
    env::var_os("RADIUS_ASSET_BOOK")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
                "../../repo-market-sandbox-stellar/deployments/stellar-testnet-wisdomtree.json",
            )
        })
}

const ASSETS: [(&str, &str); 3] = [
    ("collateral", "WTGXX"),
    ("cash", "USDC"),
    ("usdm1", "USDM1"),
];

#[derive(Deserialize)]
struct Account {
    role: String,
    address: String,
}

fn accounts(args: Vec<String>) -> Result<Vec<Account>> {
    let wallets: Vec<Account> = if args.is_empty() {
        serde_json::from_str(&env::var("STELLAR_TESTNET_ACCOUNTS").unwrap_or_default())
            .map_err(|_| "공개 G 주소 또는 STELLAR_TESTNET_ACCOUNTS가 필요함")?
    } else {
        args.into_iter()
            .enumerate()
            .map(|(i, address)| Account {
                role: format!("wallet-{}", i + 1),
                address,
            })
            .collect()
    };
    if wallets.is_empty()
        || wallets.iter().any(|w| {
            w.role.trim().is_empty()
                || !matches!(w.address.parse::<Strkey>(), Ok(Strkey::PublicKeyEd25519(_)))
        })
    {
        return Err("유효한 Stellar G 공개 주소만 사용 가능함".into());
    }
    Ok(wallets)
}

fn stellar(args: &[&str]) -> Command {
    let mut cmd = Command::new("stellar");
    for (key, _) in env::vars_os() {
        if key.to_string_lossy().starts_with("STELLAR_") {
            cmd.env_remove(key);
        }
    }
    cmd.args(args).args([
        "--quiet",
        "--no-cache",
        "--rpc-url",
        RPC,
        "--network-passphrase",
        PASS,
    ]);
    cmd
}

fn output(cmd: &mut Command) -> Result<String> {
    let result = cmd.output()?;
    if !result.status.success() {
        let err = String::from_utf8_lossy(&result.stderr);
        return Err(format!(
            "Stellar CLI 조회 실패 · {}",
            err.lines().next().unwrap_or("응답 없음")
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}

fn simulation(source: &str, id: &str, method: &str, args: &[&str]) -> Command {
    let mut cmd = stellar(&["contract", "invoke"]);
    cmd.args([
        "--send=no",
        "--source-account",
        source,
        "--contract-id",
        id,
        "--",
        method,
    ])
    .args(args);
    cmd
}

fn read(source: &str, id: &str, method: &str, args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&output(&mut simulation(
        source, id, method, args,
    ))?)?)
}

fn get(client: &Client, path: &str) -> Result<Value> {
    Ok(client
        .get(format!("{HORIZON}{path}"))
        .send()?
        .error_for_status()?
        .json()?)
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .ok_or_else(|| format!("필드 누락 · {key}").into())
}

fn parse_assets(book: &Value) -> Result<Value> {
    if book["issuers"]["cash"] == book["issuers"]["collateral"] {
        return Err("Stellar Testnet 외부 자산 주소록이 필요함".into());
    }
    testnet_assets(book)
}

fn testnet_assets(book: &Value) -> Result<Value> {
    if book["network"] != "testnet"
        || book["networkId"] != "cee0302d59844d32bdca915c8203dd44b33fbb7edc19051ea37abedf28ecd472"
    {
        return Err("Stellar Testnet 주소록이 필요함".into());
    }
    let mut assets = json!({});
    for (key, code) in ASSETS {
        let issuer = field(&book["issuers"], key)?;
        let sac = field(&book["contracts"], key)?;
        if !matches!(issuer.parse::<Strkey>(), Ok(Strkey::PublicKeyEd25519(_)))
            || !matches!(sac.parse::<Strkey>(), Ok(Strkey::Contract(_)))
        {
            return Err(format!("{code} 자산 설정 오류").into());
        }
        assets[key] = json!({"stellar_code":code, "issuer":issuer, "sac_address":sac});
    }
    Ok(assets)
}

fn verify_assets(profile: &Value) -> Result<()> {
    for (key, code) in ASSETS {
        let a = &profile[key];
        let asset = format!("{code}:{}", field(a, "issuer")?);
        let sac = output(&mut stellar(&[
            "contract", "id", "asset", "--asset", &asset,
        ]))?;
        if a["stellar_code"] != code || a["sac_address"] != sac {
            return Err(format!("{code} 발행자와 SAC 불일치").into());
        }
    }
    Ok(())
}

// 외부 발행 자산과 다른 모의 배포의 자격 판정이 섞이지 않도록 함
fn validate_book(book: &Value, profile: &Value) -> Result<()> {
    let c = &book["contracts"];
    if book["network"] != "testnet"
        || ASSETS
            .iter()
            .any(|(key, _)| c[key] != profile[key]["sac_address"])
    {
        return Err("Testnet 주소록과 외부 발행 자산 불일치".into());
    }
    for key in ["participant_registry", "permission_adapter"] {
        if !matches!(field(c, key)?.parse::<Strkey>(), Ok(Strkey::Contract(_))) {
            return Err(format!("{key} 주소 오류").into());
        }
    }
    Ok(())
}

struct Registry {
    id: String,
    adapter: String,
    split: bool,
    paused: bool,
}

fn registry(book: &Value, profile: &Value, source: &str) -> Result<Option<Registry>> {
    if book["contracts"]["participant_registry"].is_null() {
        return Ok(None);
    }
    validate_book(book, profile)?;
    let c = &book["contracts"];
    let id = field(c, "participant_registry")?;
    let adapter = field(c, "permission_adapter")?;
    if read(source, id, "permission_adapter", &[])? != adapter {
        return Err("PermissionAdapter 연결 불일치".into());
    }
    let spec: Vec<Value> = serde_json::from_str(&output(&mut stellar(&[
        "contract",
        "info",
        "interface",
        "--contract-id",
        id,
        "--output",
        "json",
    ]))?)?;
    let split = spec
        .iter()
        .any(|v| v["function_v0"]["name"] == "is_lender_eligible");
    let paused = read(source, id, "openings_paused", &[])?
        .as_bool()
        .ok_or("중지 상태 확인 실패")?;
    Ok(Some(Registry {
        id: id.into(),
        adapter: adapter.into(),
        split,
        paused,
    }))
}

fn approved(line: Option<&Value>, sac: Option<bool>) -> &'static str {
    let Some(line) = line else { return "NO LINE" };
    match (line["is_authorized"].as_bool(), sac) {
        (Some(a), Some(b)) if a != b => "MISMATCH",
        (Some(true), Some(true)) => "YES",
        (Some(false), Some(false)) => "NO",
        _ => "?",
    }
}

fn matches_asset(row: &Value, asset: &Value) -> bool {
    row["asset_code"] == asset["stellar_code"] && row["asset_issuer"] == asset["issuer"]
}

// Horizon의 7자리 소수 문자열을 SAC 최소 단위로 변환함. 반올림이나 누락값 대체는 하지 않음.
fn units(s: &str) -> Result<i64> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty()
        || frac.len() > 7
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err("7자리 이내의 음이 아닌 금액이 필요함".into());
    }
    Ok(format!("{whole}{frac:0<7}").parse()?)
}

fn capacity(line: &Value) -> Result<i64> {
    let available = units(field(line, "limit")?)? - units(field(line, "balance")?)?;
    let buying = units(field(line, "buying_liabilities")?)?;
    if buying > available {
        return Err("신뢰선 한도와 잔액·매수 부채 불일치".into());
    }
    Ok(available - buying)
}

fn check_fee_capacity(profile: &Value, args: &[String]) -> Result<()> {
    let [code, who, amount] = args else {
        return Err("--fee-capacity USDC|USDM1 G주소 예상수수료".into());
    };
    let key = match code.as_str() {
        "USDC" => "cash",
        "USDM1" => "usdm1",
        _ => return Err("현금 자산은 USDC 또는 USDM1이어야 함".into()),
    };
    let fee = units(amount)?;
    let asset = &profile[key];
    if fee == 0
        || !matches!(who.parse::<Strkey>(), Ok(Strkey::PublicKeyEd25519(_)))
        || asset["issuer"] == *who
    {
        return Err("양수 수수료와 발행자가 아닌 G 주소가 필요함".into());
    }
    let client = Client::builder().timeout(Duration::from_secs(12)).build()?;
    let data = get(&client, &format!("/accounts/{who}"))?;
    let line = data["balances"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| matches_asset(r, asset)))
        .ok_or("수령자의 해당 현금 신뢰선이 없음")?;
    let sac = read(
        who,
        field(asset, "sac_address")?,
        "authorized",
        &["--id", who],
    )?;
    let approval = approved(Some(line), sac.as_bool());
    let room = capacity(line)?;
    let ready = approval == "YES" && room >= fee;
    println!(
        "{}",
        json!({"address":who, "asset":code, "issuer":asset["issuer"], "approval":approval,
        "available_units":room.to_string(), "fee_units":fee.to_string(), "ready":ready})
    );
    if !ready {
        return Err("수령 승인 또는 신뢰선 여유 한도 확인 필요".into());
    }
    Ok(())
}

fn inspect(
    client: &Client,
    wallet: &Account,
    profile: &Value,
    registry: Option<&Registry>,
) -> Result<bool> {
    let who = wallet.address.as_str();
    let data = get(client, &format!("/accounts/{who}"))?;
    let lines = data["balances"].as_array().ok_or("신뢰선 응답 누락")?;
    let mut ok = true;
    let mut query = |id: &str, method: &str, args: &[&str]| match read(who, id, method, args)
        .and_then(|v| v.as_bool().ok_or("boolean 응답 필요".into()))
    {
        Ok(value) => Some(value),
        Err(err) => {
            eprintln!("{method} · {err}");
            ok = false;
            None
        }
    };
    for (key, code) in ASSETS {
        let asset = &profile[key];
        let id = field(asset, "sac_address")?;
        let line = lines.iter().find(|v| matches_asset(v, asset));
        let sac = line.and_then(|_| query(id, "authorized", &["--id", who]));
        let mut row = json!({"wallet":wallet.role,"address":who,"asset":code,"trustline":line.is_some(),
            "balance":line.map(|v|&v["balance"]),"horizon":line.map(|v|&v["is_authorized"]),
            "sac":sac,"approved":approved(line,sac)});
        if let Some(r) = registry {
            let lender = r.split && key != "collateral";
            row["role"] = json!(if !r.split {
                "Legacy"
            } else if lender {
                "Lender"
            } else {
                "Borrower"
            });
            let eligible = if lender {
                row["kyc"] = json!("N/A");
                query(
                    &r.id,
                    "is_lender_eligible",
                    &["--lender", who, "--cash", id],
                )
            } else {
                row["kyc"] = json!(query(
                    &r.adapter,
                    "is_address_whitelisted",
                    &["--participant", who, "--asset", id]
                ));
                query(&r.id, "is_eligible", &["--who", who, "--asset", id])
            };
            row["eligible"] = json!(eligible);
            row["openings_paused"] = json!(r.paused);
            row["can_enter"] = json!(if r.paused { Some(false) } else { eligible });
        }
        println!("{row}");
    }
    let ops = get(
        client,
        &format!("/accounts/{who}/operations?order=desc&limit=50"),
    )?;
    let records = ops["_embedded"]["records"]
        .as_array()
        .ok_or("활동 응답 누락")?;
    for (key, count) in [("cash", 5), ("collateral", 1)] {
        for op in records
            .iter()
            .filter(|op| {
                op["transaction_successful"] == true
                    && matches_asset(op, &profile[key])
                    && match (key, op["type"].as_str()) {
                        ("cash", Some("payment")) => op["to"] == who,
                        ("cash", Some("change_trust"))
                        | ("collateral", Some("set_trust_line_flags" | "allow_trust")) => {
                            op["trustor"] == who
                        }
                        _ => false,
                    }
            })
            .take(count)
        {
            println!(
                "{}",
                json!({"wallet":wallet.role,"asset":op["asset_code"],"type":op["type"],"amount":op["amount"],
                "flags":op["set_flags_s"],"time":op["created_at"],"hash":op["transaction_hash"]})
            );
        }
    }
    Ok(ok)
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let path = asset_book_path();
    let book: Value = serde_json::from_slice(&fs::read(&path).map_err(|err| {
        format!(
            "Sandbox 주소록 읽기 실패 · {} · {err} · RADIUS_ASSET_BOOK 경로를 확인하세요",
            path.display()
        )
    })?)?;
    // 지정한 주소록의 현금 SAC만 점검함. 별도 Registry의 KYC 결과와 결합하지 않음.
    if args.first().is_some_and(|arg| arg == "--fee-capacity") {
        let profile = testnet_assets(&book)?;
        verify_assets(&profile)?;
        return check_fee_capacity(&profile, &args[1..]);
    }
    let profile = parse_assets(&book)?;
    verify_assets(&profile)?;
    if args == ["--check-assets"] {
        println!("Stellar Testnet · USDC, USDM1, WTGXX 발행자와 SAC 주소 일치");
        return Ok(());
    }
    let wallets = accounts(args)?;
    let client = Client::builder().timeout(Duration::from_secs(12)).build()?;
    let horizon = get(&client, "/")?;
    let rpc: Value = serde_json::from_str(&output(&mut stellar(&[
        "network", "info", "--output", "json",
    ]))?)?;
    if horizon["network_passphrase"] != PASS || rpc["passphrase"] != PASS {
        return Err("Testnet 네트워크 불일치".into());
    }
    eprintln!(
        "Testnet · Horizon ledger {}",
        horizon["history_latest_ledger"]
    );
    let mut ok = true;
    let override_book: Option<Value> = env::var_os("RADIUS_WALLET_BOOK")
        .map(|path| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(path)?)?) })
        .transpose()?;
    let registry = registry(
        override_book.as_ref().unwrap_or(&book),
        &profile,
        &wallets[0].address,
    )
    .unwrap_or_else(|e| {
        eprintln!("{e}");
        ok = false;
        None
    });
    if registry.is_none() {
        eprintln!("Radius 자격 미확인 · 지갑 및 SAC만 조회함");
    }
    for wallet in wallets {
        match inspect(&client, &wallet, &profile, registry.as_ref()) {
            Ok(success) => ok &= success,
            Err(e) => {
                eprintln!("{} · {e}", wallet.role);
                ok = false;
            }
        }
    }
    if !ok {
        return Err("일부 조회 실패".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const G: &str = "GCJUX3D3R52KDWHMHBNSDBCQXLBQJEJ7N2W4ARZ34PQVALGRDHBHMFKV";
    #[test]
    fn fee_capacity_includes_buying_liabilities_at_seven_decimals() {
        let mut line =
            json!({"balance":"99.0000000","limit":"100.0000000","buying_liabilities":"0.9999999"});
        assert_eq!(capacity(&line).unwrap(), 1);
        assert_eq!(units("0.0000001").unwrap(), 1);
        assert_eq!(units("9").unwrap(), 90_000_000);
        assert_eq!(units("922337203685.4775807").unwrap(), i64::MAX);
        for bad in ["-1", "0.00000001", "922337203685.4775808", ""] {
            assert!(units(bad).is_err());
        }
        line["buying_liabilities"] = json!("1");
        assert_eq!(capacity(&line).unwrap(), 0);
        line["buying_liabilities"] = Value::Null;
        assert!(capacity(&line).is_err());
    }
    #[test]
    fn only_public_accounts() {
        assert!(accounts(vec![G.into()]).is_ok());
        assert!(accounts(vec!["invalid".into()]).is_err());
        let contract = stellar_strkey::Contract([1; 32]).to_string();
        assert!(accounts(vec![contract.as_str().to_owned()]).is_err());
    }
    #[test]
    fn only_external_testnet_books() {
        let mut book = json!({"network":"testnet", "networkId":"cee0302d59844d32bdca915c8203dd44b33fbb7edc19051ea37abedf28ecd472"});
        assert!(parse_assets(&book).is_err());
        for (i, (key, _)) in ASSETS.into_iter().enumerate() {
            book["issuers"][key] = stellar_strkey::ed25519::PublicKey([i as u8; 32])
                .to_string()
                .as_str()
                .into();
            book["contracts"][key] = stellar_strkey::Contract([i as u8; 32])
                .to_string()
                .as_str()
                .into();
        }
        assert_eq!(parse_assets(&book).unwrap()["cash"]["stellar_code"], "USDC");
        book["network"] = "local".into();
        assert!(parse_assets(&book).is_err());
        book["network"] = "testnet".into();
        book["issuers"]["cash"] = book["issuers"]["collateral"].clone();
        assert!(parse_assets(&book).is_err());
    }
    #[test]
    fn never_submit() {
        let cmd = simulation(G, "id", "authorized", &["--id", G]);
        let args: Vec<_> = cmd.get_args().map(|v| v.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|v| v == ["--source-account", G]));
        assert!(
            args.iter().position(|v| *v == "--send=no").unwrap()
                < args.iter().position(|v| *v == "--").unwrap()
        );
    }
    #[test]
    fn approval_needs_both_sources() {
        let line = json!({"is_authorized":true});
        assert_eq!(approved(Some(&line), Some(true)), "YES");
        assert_eq!(approved(Some(&line), Some(false)), "MISMATCH");
        assert_eq!(approved(Some(&line), None), "?");
        assert_eq!(approved(None, None), "NO LINE");
        assert_eq!(
            approved(Some(&json!({"is_authorized":false})), Some(false)),
            "NO"
        );
    }
    #[test]
    fn reject_unrelated_issuer_and_book() {
        let mut profile = json!({});
        for (i, (key, code)) in ASSETS.into_iter().enumerate() {
            profile[key] = json!({
                "stellar_code": code, "issuer": "other",
                "sac_address": stellar_strkey::Contract([i as u8; 32]).to_string().as_str()
            });
        }
        assert!(!matches_asset(
            &json!({"asset_code":"USDC","asset_issuer":G}),
            &profile["cash"]
        ));
        let mut book = json!({"network":"testnet","contracts":{"permission_adapter":profile["cash"]["sac_address"],"participant_registry":profile["usdm1"]["sac_address"]}});
        for (key, _) in ASSETS {
            book["contracts"][key] = profile[key]["sac_address"].clone();
        }
        validate_book(&book, &profile).unwrap();
        book["contracts"]["cash"] = json!("mock");
        assert!(validate_book(&book, &profile).is_err());
    }
}
