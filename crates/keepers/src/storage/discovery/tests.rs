use super::*;
use crate::storage::config::encode;
use stellar_xdr::{
    ContractDataDurability, ContractDataEntry, ContractId, Hash, Int128Parts, ScAddress,
    ScContractInstance, ScMapEntry,
};

fn addr(n: u8) -> ScVal {
    ScVal::Address(ScAddress::Contract(ContractId(Hash([n; 32]))))
}
fn name(n: u8) -> String {
    id(&addr(n)).unwrap()
}
fn hash(byte: u8) -> ScVal {
    ScVal::Bytes(vec![byte; 32].try_into().unwrap())
}
fn map(fields: &[(&str, ScVal)], instance: bool) -> ScVal {
    let items: Vec<_> = fields
        .iter()
        .map(|(s, v)| ScMapEntry {
            key: if instance {
                key(s, &[]).unwrap()
            } else {
                symbol(s).unwrap()
            },
            val: v.clone(),
        })
        .collect();
    let values = Some(ScMap(items.try_into().unwrap()));
    if instance {
        ScVal::ContractInstance(ScContractInstance {
            executable: ContractExecutable::Wasm(Hash([42; 32])),
            storage: values,
        })
    } else {
        ScVal::Map(values)
    }
}
const MATURITY: u64 = 1_000;
fn info(lv: u8, collateral: u8) -> ScVal {
    map(
        &[
            ("lending_vault", addr(lv)),
            ("collateral", addr(collateral)),
            ("maturity", ScVal::U64(MATURITY)),
        ],
        false,
    )
}
#[derive(Default)]
struct Fixture {
    rows: HashMap<String, String>,
    now: u64,
    events: Vec<Value>,
}
impl Reader for Fixture {
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        match method {
            "getLatestLedger" => Ok(json!({"sequence":80,"closeTime":self.now.to_string()})),
            "getLedgerEntries" => {
                let mut result = vec![];
                for k in args["keys"].as_array().unwrap().iter().rev() {
                    if let Some(raw) = self.rows.get(k.as_str().unwrap()) {
                        result.push(json!({"key":k,"xdr":raw,"liveUntilLedgerSeq":900}));
                    }
                }
                Ok(json!({"entries":result,"latestLedger":80}))
            }
            "getEvents" => Ok(json!({"events":self.events,"latestLedger":80})),
            _ => panic!("조회만 허용함"),
        }
    }
}

impl Fixture {
    fn put(&mut self, n: u8, k: ScVal, v: ScVal) {
        let row = LedgerEntryData::ContractData(ContractDataEntry {
            contract: contract(&name(n)).unwrap(),
            key: k.clone(),
            val: v,
            durability: ContractDataDurability::Persistent,
            ..Default::default()
        });
        self.rows.insert(
            Target::data(&name(n), k).unwrap().key,
            encode(&row).unwrap(),
        );
    }
    fn instance(&mut self, n: u8, fields: &[(&str, ScVal)]) {
        self.put(n, ScVal::LedgerKeyContractInstance, map(fields, true));
    }
    fn instance_with_code(&mut self, n: u8, code: u8) {
        let mut value = map(&[], true);
        if let ScVal::ContractInstance(ref mut i) = value {
            i.executable = ContractExecutable::Wasm(Hash([code; 32]));
        }
        self.put(n, ScVal::LedgerKeyContractInstance, value);
    }
    fn set_debt(&mut self, lo: u64) {
        self.put(
            8,
            key("Debt", &[]).unwrap(),
            ScVal::I128(Int128Parts { hi: 0, lo }),
        );
    }
}

fn setup() -> (Fixture, Discovery) {
    let mut r = Fixture::default();
    let d = Discovery {
        market_registry: name(1),
        market_factory: name(2),
        vault_factory: name(3),
        from_ledger: 50,
        max_markets: 2,
        max_targets: 100,
    };
    r.instance(1, &[("Count", ScVal::U32(1))]);
    r.instance(
        2,
        &[
            ("MarketRegistry", addr(1)),
            ("MarketHash", hash(46)),
            ("VaultHash", hash(47)),
            ("VaultFactory", addr(3)),
            ("Registry", addr(4)),
            ("ProtocolConfig", addr(6)),
            ("Router", addr(20)),
        ],
    );
    r.instance(3, &[("MarketFactory", addr(2)), ("Wasm", hash(43))]);
    r.instance_with_code(20, 44);
    r.instance_with_code(21, 45);
    r.instance(4, &[("PermissionAdapter", addr(5))]);
    r.instance(5, &[]);
    r.instance(6, &[]);
    r.put(1, key("Index", &[ScVal::U32(0)]).unwrap(), addr(7));
    r.put(
        1,
        key("Market", &[addr(7)]).unwrap(),
        map(&[("factory", addr(2)), ("info", info(8, 11))], false),
    );
    r.put(1, key("Share", &[addr(8)]).unwrap(), addr(7));
    let params = map(
        &[
            ("lender", addr(9)),
            ("designated_borrower", ScVal::Void),
            ("collateral", addr(11)),
            ("adapter", addr(21)),
        ],
        false,
    );
    let cfg = map(
        &[
            ("market_factory", addr(2)),
            ("vault_factory", addr(3)),
            ("lending_vault", addr(8)),
            ("depth", ScVal::U32(1)),
            ("params", params),
        ],
        false,
    );
    r.instance(7, &[("Config", cfg), ("FirstBorrower", addr(10))]);
    r.instance(8, &[("Market", addr(7)), ("Lender", addr(9))]);
    r.set_debt(1);
    r.put(3, key("Vault", &[addr(10), addr(11)]).unwrap(), addr(12));
    r.put(
        3,
        key("Identity", &[addr(12)]).unwrap(),
        ScVal::Vec(Some(ScVec(vec![addr(10), addr(11)].try_into().unwrap()))),
    );
    r.instance(
        12,
        &[
            ("Owner", addr(10)),
            ("Asset", addr(11)),
            ("MarketFactory", addr(2)),
        ],
    );
    r.events.push(json!({"contractId":name(8),"ledger":60,"topic":[encode(&symbol("transfer").unwrap()).unwrap(),encode(&addr(9)).unwrap(),encode(&addr(13)).unwrap()]}));
    r.put(8, key("Balance", &[addr(13)]).unwrap(), ScVal::U32(1));
    (r, d)
}

#[test]
fn discovers_active_position_and_transferred_shares_then_reconciles_repayment() {
    let (mut r, d) = setup();
    let mut h = History::default();
    let mut targets = vec![];
    let first = discover(&r, &d, &mut h, &mut targets).unwrap();
    assert_eq!(first["open_positions"], 1);
    assert_eq!(first["collateral_vaults"], 1);
    // 공통 코드 42, 볼트 Factory가 배포할 코드 43, Router 44, 가격 어댑터 45, 신규 마켓과 대여 볼트 46·47
    for code in 42..=47 {
        let expected = Target::code(&name(1), Hash([code; 32])).unwrap();
        assert_eq!(targets.iter().filter(|t| t.key == expected.key).count(), 1);
    }
    assert_eq!(
        targets
            .iter()
            .filter(|t| t.label.ends_with(":code"))
            .count(),
        6
    );
    for tag in [
        "Position",
        "PrincipalTimesStart",
        "LastDraw",
        "HolderAccrual",
        "Accounting",
        "Balance",
    ] {
        assert!(
            targets
                .iter()
                .any(|t| t.label.split(':').nth(1) == Some(tag)),
            "{tag}"
        );
    }
    assert!(!targets
        .iter()
        .any(|t| t.label.contains("Allowance") || t.label.contains("DeferredFee")));
    let mut saved: History = serde_json::from_value(serde_json::to_value(h).unwrap()).unwrap();
    r.set_debt(0);
    targets.clear();
    let second = discover(&r, &d, &mut saved, &mut targets).unwrap();
    assert_eq!(second["start_ledger"], 80);
    assert_eq!(second["open_positions"], 0);
    assert!(!targets.iter().any(|t| t.label.contains("Position")));
    assert!(targets
        .iter()
        .any(|t| t.label == format!("{}:Balance:{}", name(8), name(13))));
}

#[test]
fn rejects_mismatched_reverse_mapping_and_excess_targets() {
    let (mut r, mut d) = setup();
    let mut h = History::default();
    d.max_targets = 1;
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
    d.max_targets = 100;
    r.put(1, key("Share", &[addr(8)]).unwrap(), addr(99));
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
}
#[test]
fn rejects_events_outside_requested_range() {
    let (mut r, d) = setup();
    r.events[0]["ledger"] = json!(80);
    assert!(discover(&r, &d, &mut History::default(), &mut vec![]).is_err());
}

#[test]
fn previously_seen_balance_missing_at_expiry_requires_review() {
    let (mut r, d) = setup();
    let mut h = History::default();
    discover(&r, &d, &mut h, &mut vec![]).unwrap();
    let balance = data(&name(8), "Balance", &[addr(13)]).unwrap();
    r.rows.remove(&balance.key);
    h.last_live.insert(balance.label.clone(), 80);
    let report = discover(&r, &d, &mut h, &mut vec![]).unwrap();
    assert_eq!(report["review_missing"], json!([balance.label]));
}

#[test]
fn approval_revocation_drops_candidate_and_forged_market_event_stops_discovery() {
    let (mut r, d) = setup();
    let mut h = History::default();
    for until in [500u64, 0] {
        let value = map(
            &[
                ("participant", addr(10)),
                ("asset", addr(11)),
                ("valid_until", ScVal::U64(until)),
            ],
            false,
        );
        let event = json!({"contractId":name(5),"topic":[encode(&symbol("approval_updated").unwrap()).unwrap()],"value":encode(&value).unwrap()});
        process_event(&mut h, &d, &event).unwrap();
        assert_eq!(h.approvals.is_empty(), until == 0);
    }
    let value = map(&[("market", addr(7)), ("lending_vault", addr(99))], false);
    r.events.push(json!({"contractId":name(2),"ledger":65,"topic":[encode(&symbol("market_created").unwrap()).unwrap()],"value":encode(&value).unwrap()}));
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    assert_eq!(h.next, 0);
}

#[test]
fn keeps_active_code_before_first_use_and_old_market_history() {
    let (mut r, d) = setup();
    r.instance(
        8,
        &[
            ("Market", addr(7)),
            ("Lender", addr(9)),
            ("NavPolicy", map(&[("adapter", addr(22))], false)),
        ],
    );
    r.instance_with_code(22, 88);
    let active = map(
        &[
            ("market_hash", hash(10)),
            ("vault_hash", hash(11)),
            ("version", ScVal::U32(2)),
        ],
        false,
    );
    r.instance(
        2,
        &[
            ("MarketRegistry", addr(1)),
            ("VaultFactory", addr(3)),
            ("Registry", addr(4)),
            ("ProtocolConfig", addr(6)),
            ("Router", addr(20)),
            ("ActiveCode", active),
        ],
    );
    let mut targets = vec![];
    discover(&r, &d, &mut History::default(), &mut targets).unwrap();
    for expected in [
        Target::code(&name(22), Hash([88; 32])).unwrap(),
        Target::code(&name(2), Hash([10; 32])).unwrap(),
        Target::code(&name(2), Hash([11; 32])).unwrap(),
        data(&name(2), "DeployedCode", &[addr(7)]).unwrap(),
    ] {
        assert!(targets.iter().any(|t| t.key == expected.key));
    }
}

// ActiveCode가 없는 기존 Factory의 마켓도 NAV 어댑터를 사용할 수 있음
#[test]
fn keeps_nav_adapter_code_without_active_code() {
    let (mut r, d) = setup();
    r.instance(
        8,
        &[
            ("Market", addr(7)),
            ("Lender", addr(9)),
            ("NavPolicy", map(&[("adapter", addr(22))], false)),
        ],
    );
    r.instance_with_code(22, 88);
    let mut targets = vec![];
    discover(&r, &d, &mut History::default(), &mut targets).unwrap();
    let expected = Target::code(&name(22), Hash([88; 32])).unwrap();
    assert!(targets.iter().any(|t| t.key == expected.key));
}

fn owned_by(targets: &[Target], n: u8) -> bool {
    targets.iter().any(|t| t.label.starts_with(&name(n)))
}

// 만기 전에는 다시 차입할 수 있고, 만기 후에도 채무가 남으면 청산해야 하므로 둘 다 유지함
#[test]
fn drops_a_market_only_after_maturity_without_debt() {
    let (mut r, mut d) = setup();
    let mut h = History::default();
    for (now, debt) in [(MATURITY - 1, 0), (MATURITY, 1)] {
        r.now = now;
        r.set_debt(debt);
        let mut targets = vec![];
        let report = discover(&r, &d, &mut h, &mut targets).unwrap();
        assert_eq!(
            (&report["markets"], &report["ended_markets"]),
            (&json!(1), &json!(0))
        );
        assert!(owned_by(&targets, 7) && owned_by(&targets, 8));
    }
    r.set_debt(0);
    discover(&r, &d, &mut h, &mut vec![]).unwrap();
    // 이후 마켓과 대여 볼트 데이터가 보관되어도 저장한 기록으로 탐색을 계속함
    for (n, k) in [
        (7, ScVal::LedgerKeyContractInstance),
        (8, ScVal::LedgerKeyContractInstance),
        (8, key("Debt", &[]).unwrap()),
        (1, key("Share", &[addr(8)]).unwrap()),
    ] {
        let removed = r.rows.remove(&Target::data(&name(n), k).unwrap().key);
        assert!(removed.is_some());
    }
    let mut h: History = serde_json::from_value(serde_json::to_value(h).unwrap()).unwrap();
    d.max_markets = 1;
    let mut targets = vec![];
    let report = discover(&r, &d, &mut h, &mut targets).unwrap();
    assert_eq!(
        (&report["markets"], &report["ended_markets"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(report["review_missing"], json!([]));
    assert!(!owned_by(&targets, 7) && !owned_by(&targets, 8));
    // 신규 마켓이 사용할 코드는 진행 중인 마켓이 없어도 유지함
    for code in [46, 47] {
        let expected = Target::code(&name(2), Hash([code; 32])).unwrap();
        assert!(targets.iter().any(|t| t.key == expected.key));
    }
    // 담보 볼트는 다른 마켓에서도 쓰므로 계속 유지함
    assert!(owned_by(&targets, 12));
}

// 하위 채무가 0이어도 그 지분을 담보로 쓰는 상위 마켓이 끝날 때까지 함께 유지함
#[test]
fn keeps_a_settled_lower_market_until_its_upper_market_ends() {
    let (mut r, mut d) = setup();
    r.now = MATURITY;
    r.set_debt(0);
    r.instance(1, &[("Count", ScVal::U32(2))]);
    r.put(1, key("Index", &[ScVal::U32(1)]).unwrap(), addr(14));
    let record = map(&[("factory", addr(2)), ("info", info(15, 8))], false);
    r.put(1, key("Market", &[addr(14)]).unwrap(), record);
    r.put(1, key("Share", &[addr(15)]).unwrap(), addr(14));
    let params = map(
        &[
            ("lender", addr(16)),
            ("designated_borrower", addr(9)),
            ("collateral", addr(8)),
            ("adapter", addr(21)),
        ],
        false,
    );
    let cfg = map(
        &[
            ("market_factory", addr(2)),
            ("vault_factory", addr(3)),
            ("lending_vault", addr(15)),
            ("depth", ScVal::U32(2)),
            ("params", params),
        ],
        false,
    );
    r.instance(14, &[("Config", cfg)]);
    r.instance(15, &[("Market", addr(14)), ("Lender", addr(16))]);
    let debt = |lo| ScVal::I128(Int128Parts { hi: 0, lo });
    r.put(15, key("Debt", &[]).unwrap(), debt(1));
    let mut h = History::default();
    d.max_markets = 1;
    assert!(discover(&r, &d, &mut h, &mut vec![]).is_err());
    d.max_markets = 2;
    let report = discover(&r, &d, &mut h, &mut vec![]).unwrap();
    assert_eq!(
        (&report["markets"], &report["ended_markets"]),
        (&json!(2), &json!(0))
    );
    r.put(15, key("Debt", &[]).unwrap(), debt(0));
    let report = discover(&r, &d, &mut h, &mut vec![]).unwrap();
    assert_eq!(
        (&report["markets"], &report["ended_markets"]),
        (&json!(0), &json!(2))
    );
}
