// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use radius_collateral_vault_factory::{CollateralVaultFactory, CollateralVaultFactoryClient};
use radius_fixed_price_adapter::{FixedAdapterConfig, FixedPriceAdapter};
use radius_market_factory::{MarketFactory, MarketFactoryClient};
use radius_participant_registry::{ParticipantRegistry, ParticipantRegistryClient};
use radius_price_adapter::{
    AdapterConfig, FixedPrice, PriceAdapter, PriceAdapterClient, PriceMode,
};
use radius_repo_router::{RepoRouter, RepoRouterClient};
use radius_repo_types::{
    CollateralClient, LendingClient, LiquidationBlocker, LiquidationPreview, LiquidationQuote,
    MarketTerms,
};
use soroban_sdk::{
    testutils::{Address as _, Events as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, Vec,
};

const REGISTRY: &[u8] = include_bytes!("../../artifacts/radius_participant_registry.wasm");
const ROUTER: &[u8] = include_bytes!("../../artifacts/radius_repo_router.wasm");
const FIXED_ADAPTER: &[u8] = include_bytes!("../../artifacts/radius_fixed_price_adapter.wasm");
const ADAPTER: &[u8] = include_bytes!("../../artifacts/radius_price_adapter.wasm");
const VF: &[u8] = include_bytes!("../../artifacts/radius_collateral_vault_factory.wasm");
const PC: &[u8] = include_bytes!("../../artifacts/radius_protocol_config.wasm");
const MR: &[u8] = include_bytes!("../../artifacts/radius_market_registry.wasm");
const NAV_ADAPTER: &[u8] = include_bytes!("../../artifacts/radius_price_feed_adapter.wasm");
const MF: &[u8] = include_bytes!("../../artifacts/radius_market_factory.wasm");
const DAY: u64 = 86400;
// Ethereum과 동일한 LV 추가 정밀도 6자리. 현금 SAC 7자리와 지분 13자리를 구분한다.
const SHARE_SCALE: i128 = 1_000_000;
const CV: &[u8] = include_bytes!("../../artifacts/radius_collateral_vault.wasm");
const LV: &[u8] = include_bytes!("../../artifacts/radius_lending_vault.wasm");
const MARKET: &[u8] = include_bytes!("../../artifacts/radius_repo_market.wasm");
// 프로토콜 통합 환경. a=기초 차입자, b=대여자, third=제3자이며 cv/lv/m은 담보 볼트·현금 볼트·마켓이다.
struct F {
    e: Env,
    admin: Address,
    a: Address,
    b: Address,
    third: Address,
    coll: Address,
    cash: Address,
    factory: Address,
    registry: Address,
    protocol_config: Address,
    router: Address,
    adapter: Address,
    vf: Address,
    m: Address,
    engine: Address,
    lv: Address,
    cv: Address,
}
impl F {
    // 공용 컨트랙트는 네이티브 구현, 팩토리 배포 대상은 WASM인 기본 환경을 만든다.
    fn new() -> Self {
        Self::setup(false, false)
    }
    // 공용 컨트랙트까지 실제 WASM으로 등록한 환경을 만든다.
    fn wasm() -> Self {
        Self::setup(true, false)
    }
    // 전체 WASM 환경에 로컬 오라클 대역을 연결한다.
    fn oracle() -> Self {
        Self::setup(true, true)
    }
    // SAC·참여자 승인·초기 잔액·공용 주소·팩토리·시장·담보 볼트를 구성한다.
    fn setup(vm: bool, use_oracle: bool) -> Self {
        Self::setup_with_nav(vm, use_oracle, false)
    }
    fn managed_nav() -> Self {
        Self::setup_with_nav(true, false, true)
    }
    fn setup_with_nav(vm: bool, use_oracle: bool, managed_nav: bool) -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths_allowing_non_root_auth();
        e.ledger().with_mut(|l| {
            l.timestamp = 1000;
            l.sequence_number = 100;
        });
        let admin = Address::generate(&e);
        let a = Address::generate(&e);
        let b = Address::generate(&e);
        let third = Address::generate(&e);
        let cs = e.register_stellar_asset_contract_v2(Address::generate(&e));
        cs.issuer().set_flag(IssuerFlags::RequiredFlag);
        cs.issuer().set_flag(IssuerFlags::RevocableFlag);
        cs.issuer().set_flag(IssuerFlags::ClawbackEnabledFlag);
        let coll = cs.address();
        let us = e.register_stellar_asset_contract_v2(Address::generate(&e));
        us.issuer().set_flag(IssuerFlags::RequiredFlag);
        us.issuer().set_flag(IssuerFlags::RevocableFlag);
        let cash = us.address();
        let factory = Address::generate(&e);
        let registry = Address::generate(&e);
        let router = Address::generate(&e);
        let adapter = Address::generate(&e);
        let vf = Address::generate(&e);
        let permission = if vm {
            e.register(
                include_bytes!("../../artifacts/radius_permission_adapter.wasm").as_slice(),
                (admin.clone(), third.clone()),
            )
        } else {
            e.register(
                radius_permission_adapter::PermissionAdapter,
                (admin.clone(), third.clone()),
            )
        };
        if vm {
            e.register_at(
                &registry,
                REGISTRY,
                (admin.clone(), factory.clone(), permission.clone()),
            );
        } else {
            e.register_at(
                &registry,
                ParticipantRegistry,
                (admin.clone(), factory.clone(), permission.clone()),
            );
        }
        if vm {
            e.register_at(
                &router,
                ROUTER,
                (factory.clone(), registry.clone(), vf.clone()),
            );
        } else {
            e.register_at(
                &router,
                RepoRouter,
                (factory.clone(), registry.clone(), vf.clone()),
            );
        }
        if use_oracle {
            let pricing = oracle_config(&e, &factory, &coll, &cash);
            if vm {
                e.register_at(&adapter, ADAPTER, (pricing,));
            } else {
                e.register_at(&adapter, PriceAdapter, (pricing,));
            }
        } else {
            let pricing = FixedAdapterConfig {
                factory: factory.clone(),
                assets: soroban_sdk::vec![&e, coll.clone(), cash.clone()],
            };
            if vm {
                e.register_at(&adapter, FIXED_ADAPTER, (pricing,));
            } else {
                e.register_at(&adapter, FixedPriceAdapter, (pricing,));
            }
        }
        let ch: BytesN<32> = e.deployer().upload_contract_wasm(CV);
        let mh = e.deployer().upload_contract_wasm(MARKET);
        let lh = e.deployer().upload_contract_wasm(LV);
        if vm {
            e.register_at(&vf, VF, (ch, router.clone(), factory.clone()));
        } else {
            e.register_at(
                &vf,
                CollateralVaultFactory,
                (ch, router.clone(), factory.clone()),
            );
        }
        let pc = if vm {
            e.register(PC, (admin.clone(), 3u32))
        } else {
            e.register(
                radius_protocol_config::ProtocolConfig,
                (admin.clone(), 3u32),
            )
        };
        let policies = radius_protocol_config::ProtocolConfigClient::new(&e, &pc);
        // 로컬 검증용 기간. 실제 운영 상한은 별도로 설정한다.
        policies.set_max_term(&(365 * DAY));
        policies.set_max_apr(&10000);
        policies.set_grace_period_bounds(&600, &(30 * DAY));
        policies.set_lender_priority_period(&DAY);
        policies.set_lending_asset(
            &cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: 360,
            },
        );
        policies.set_collateral(
            &coll,
            &radius_repo_types::CollateralProfile {
                collateral_vault_factory: vf.clone(),
                price_adapter: adapter.clone(),
                participants: registry.clone(),
                liquidation_ltv: 9500,
                liquidation_discount_bps: 200,
            },
        );
        let nav_feed = e.register(NavFeedMock, ());
        let nav_config = radius_price_feed_adapter::FeedConfig {
            collateral: coll.clone(),
            feed: nav_feed,
            feed_asset: radius_price_feed_adapter::FeedAsset::Stellar(coll.clone()),
            network_id: e.ledger().network_id(),
            decimals: 8,
            max_age: 60,
        };
        let nav_adapter = if vm {
            e.register(NAV_ADAPTER, (nav_config,))
        } else {
            e.register(radius_price_feed_adapter::PriceFeedAdapter, (nav_config,))
        };
        let nav_adapter = if managed_nav {
            e.register(
                include_bytes!("../../artifacts/radius_nav_oracle.wasm").as_slice(),
                (admin.clone(), coll.clone(), nav_adapter, 60u64),
            )
        } else {
            nav_adapter
        };
        policies.set_nav_policy(
            &coll,
            &radius_repo_types::NavPolicy {
                adapter: nav_adapter,
                floor: 9_500_000,
                ceiling: 10_200_000,
            },
        );
        for d in 1..=3 {
            policies.set_borrow_ltv(&coll, &d, &9200);
        }
        let mut base = Vec::new(&e);
        base.push_back(coll.clone());
        base.push_back(cash.clone());
        let mr = if vm {
            e.register(MR, (admin.clone(), 60u64))
        } else {
            e.register(
                radius_market_registry::MarketRegistry,
                (admin.clone(), 60u64),
            )
        };
        if vm {
            e.register_at(
                &factory,
                MF,
                (
                    router.clone(),
                    registry.clone(),
                    vf.clone(),
                    pc.clone(),
                    mr.clone(),
                    mh,
                    lh,
                    base,
                    admin.clone(),
                ),
            );
        } else {
            e.register_at(
                &factory,
                MarketFactory,
                (
                    router.clone(),
                    registry.clone(),
                    vf.clone(),
                    pc.clone(),
                    mr.clone(),
                    mh,
                    lh,
                    base,
                    admin.clone(),
                ),
            );
        }
        radius_market_registry::MarketRegistryClient::new(&e, &mr).bootstrap_factory(&factory);
        let ca = token::StellarAssetClient::new(&e, &coll);
        let ua = token::StellarAssetClient::new(&e, &cash);
        for who in [&a, &b, &third] {
            // 로컬 테스트용 KYC 기록. 실제 공급자 API 연결을 의미하지 않는다.
            let kyc = radius_permission_adapter::PermissionAdapterClient::new(&e, &permission);
            kyc.set_approval(who, &coll, &u64::MAX);
            // 대여 자산에는 별도 승인 기록을 만들지 않음
            // Vault Connector 01의 보유자 a도 여기에서 담보 SAC 승인을 받음
            ca.set_authorized(who, &true);
            ua.set_authorized(who, &true);
        }
        ca.mint(&a, &1_000_000);
        ua.mint(&b, &1_000_000);
        ua.mint(&a, &100_000);
        ua.mint(&third, &1_000_000);
        let p = MarketTerms {
            collateral_market: None,
            designated_borrower: None,
            lender: b.clone(),
            collateral: coll.clone(),
            asset: cash.clone(),
            adapter: adapter.clone(),
            maturity: 1000 + 30 * DAY,
            apr: 1200,
            year_basis_days: 360,
            borrow_ltv: 9200,
            liquidation_ltv: 9500,
            min_first_draw_bps: 1,
            borrow_window: 20 * DAY,
            grace_period: DAY,
            lender_priority_period: DAY,
            liquidation_discount_bps: 200,
        };
        // 테스트 호스트의 누적 예산만 분리함. SDK의 거래별 네트워크 한도 검사는 그대로 유지함
        e.cost_estimate()
            .budget()
            .reset_limits(1_000_000_000, 256 * 1024 * 1024);
        let (m, lv) = MarketFactoryClient::new(&e, &factory)
            .create_market(&radius_repo_types::MarketRequest::from(&p));

        check_creation_cost(&e);
        let engine = MarketFactoryClient::new(&e, &factory).market_engine(&m);
        ua.set_authorized(&lv, &true);
        LendingClient::new(&e, &lv).deposit(&100_000, &b, &b, &b);
        // Vault Connector 03. 담보 입금 전에 보유자·자산 조합으로 계산한 볼트 주소를 별도 승인함
        let predicted = CollateralVaultFactoryClient::new(&e, &vf).compute_address(&a, &coll);
        ca.set_authorized(&predicted, &true);
        let cv = CollateralVaultFactoryClient::new(&e, &vf).deploy(&a, &coll);
        assert_eq!(cv, predicted);
        // 실제 최상위 호출의 SDK 자원 제한 검사는 유지한다. 환경 구성과
        // 모의 승인 준비에서 누적된 테스트 도구 예산만 초기화한다.
        e.mock_all_auths();
        e.cost_estimate().budget().reset_unlimited();
        Self {
            e,
            admin,
            a,
            b,
            third,
            coll,
            cash,
            factory,
            registry,
            protocol_config: pc,
            router,
            adapter,
            vf,
            m,
            engine,
            lv,
            cv,
        }
    }
    // 기본 시장의 클라이언트를 생성한다.
    fn market(&self) -> BoundMarket<'_> {
        BoundMarket::new(&self.e, &self.engine, &self.m)
    }
    fn market_at(&self, market: &Address) -> BoundMarket<'_> {
        let engine = MarketFactoryClient::new(&self.e, &self.factory).market_engine(market);
        BoundMarket::new(&self.e, &engine, market)
    }
    // 기본 보유자가 담보 10,000, 원금 9,000의 포지션을 개시한다. 수량은 최소 단위다.
    fn open(&self) {
        self.e.cost_estimate().budget().reset_unlimited();
        RepoRouterClient::new(&self.e, &self.router).open(
            &self.a,
            &self.m,
            &10000,
            &10000,
            &9000,
            &(1000 + 30 * DAY),
        );
    }

    // 새 시장·현금 볼트를 생성하고 테스트 발행자가 현금 볼트 수령을 승인한다.
    fn create(&self, p: &MarketTerms) -> (Address, Address) {
        let pair = MarketFactoryClient::new(&self.e, &self.factory)
            .create_market(&radius_repo_types::MarketRequest::from(p));
        check_creation_cost(&self.e);
        token::StellarAssetClient::new(&self.e, &self.cash).set_authorized(&pair.1, &true);
        pair
    }
    // 지분을 재담보할 보유자 전용 CollateralVault를 생성한다.
    fn share_vault(&self, owner: &Address, asset: &Address) -> Address {
        CollateralVaultFactoryClient::new(&self.e, &self.vf).deploy(owner, asset)
    }
}

// 값을 변경할 수 있는 SEP-40 대역은 테스트 전용이며 운영 오라클이 아니다.
#[soroban_sdk::contract]
// 가격·시각·메타데이터를 임의 변경하는 시험용 SEP-40 피드다. 실제 외부 가격 지원을 뜻하지 않는다.
struct MockFeed;
#[soroban_sdk::contractimpl]
impl MockFeed {
    pub fn base(e: Env) -> radius_price_adapter::OracleAsset {
        e.storage()
            .instance()
            .get(&0u32)
            .unwrap_or(radius_price_adapter::OracleAsset::Other(
                soroban_sdk::Symbol::new(&e, "USD"),
            ))
    }
    pub fn decimals(e: Env) -> u32 {
        e.storage().instance().get(&1u32).unwrap_or(8)
    }
    pub fn lastprice(
        e: Env,
        asset: radius_price_adapter::OracleAsset,
    ) -> Option<radius_price_adapter::PriceData> {
        e.storage().persistent().get(&asset)
    }
    pub fn set(
        e: Env,
        asset: radius_price_adapter::OracleAsset,
        data: Option<radius_price_adapter::PriceData>,
    ) {
        if let Some(p) = data {
            e.storage().persistent().set(&asset, &p);
        } else {
            e.storage().persistent().remove(&asset);
        }
    }
    pub fn metadata(e: Env, base: radius_price_adapter::OracleAsset, decimals: u32) {
        e.storage().instance().set(&0u32, &base);
        e.storage().instance().set(&1u32, &decimals);
    }
}
fn oracle_config(e: &Env, factory: &Address, coll: &Address, cash: &Address) -> AdapterConfig {
    use radius_price_adapter::{FeedBinding, OracleAsset, OracleConfig, PriceData};
    let feed = e.register(MockFeed, ());
    let client = MockFeedClient::new(e, &feed);
    let mut bindings = Vec::new(e);
    for (asset, price) in [(coll, 200_000_000i128), (cash, 100_000_000i128)] {
        let id = OracleAsset::Stellar(asset.clone());
        client.set(
            &id,
            &Some(PriceData {
                price,
                timestamp: e.ledger().timestamp(),
            }),
        );
        bindings.push_back(FeedBinding {
            asset: asset.clone(),
            feed_asset: id,
            min_price: 50_000_000,
            max_price: 200_000_000,
        });
    }
    AdapterConfig {
        factory: factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend: radius_price_adapter::providers::OracleBackend::Sep40,
            network_id: e.ledger().network_id(),
            feed,
            base: OracleAsset::Other(soroban_sdk::Symbol::new(e, "USD")),
            decimals: 8,
            max_age: 300,
            bindings,
        }),
    }
}
fn feed_of(f: &F) -> Address {
    match PriceAdapterClient::new(&f.e, &f.adapter).config().mode {
        PriceMode::Oracle(o) => o.feed,
        _ => panic!("expected oracle"),
    }
}

// 외부 피드 대역은 테스트에서만 현재 시각을 제공한다. 실제 어댑터에는 가격 쓰기 API가 없다.
#[soroban_sdk::contract]
struct NavFeedMock;
#[soroban_sdk::contractimpl]
impl NavFeedMock {
    pub fn base(e: Env) -> radius_price_feed_adapter::FeedAsset {
        radius_price_feed_adapter::FeedAsset::Other(soroban_sdk::Symbol::new(&e, "USD"))
    }
    pub fn decimals(_e: Env) -> u32 {
        8
    }
    pub fn lastprice(
        e: Env,
        _asset: radius_price_feed_adapter::FeedAsset,
    ) -> Option<radius_price_feed_adapter::PriceData> {
        if e.storage()
            .instance()
            .get::<_, bool>(&"missing")
            .unwrap_or(false)
        {
            return None;
        }
        Some(radius_price_feed_adapter::PriceData {
            price: e.storage().instance().get(&"price").unwrap_or(100_000_000),
            timestamp: e
                .storage()
                .instance()
                .get(&"time")
                .unwrap_or(e.ledger().timestamp()),
        })
    }
    pub fn set(e: Env, price: i128, time: u64, missing: bool) {
        e.storage().instance().set(&"price", &price);
        e.storage().instance().set(&"time", &time);
        e.storage().instance().set(&"missing", &missing);
    }
}

// Blocked에도 견적이 들어 있으므로 실행 가능한 결과만 추출함
#[track_caller]
fn ready_quote(preview: LiquidationPreview) -> LiquidationQuote {
    match preview {
        LiquidationPreview::Ready(q) => q,
        other => panic!("expected Ready, got {other:?}"),
    }
}

// 각 산출물의 통합 테스트는 같은 원장 설정과 모의 가격 피드를 사용함
#[path = "liquidation/mod.rs"]
mod liquidation;
#[path = "market_pricing/mod.rs"]
mod market_pricing;
#[path = "repo_router/mod.rs"]
mod repo_router;
#[path = "singleton.rs"]
mod singleton;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "testnet/mod.rs"]
mod testnet;
#[path = "ttl.rs"]
mod ttl;
#[path = "upgrades.rs"]
mod upgrades;
#[path = "vault_connector/mod.rs"]
mod vault_connector;

#[path = "bound_market.rs"]
mod bound_market;
use bound_market::BoundMarket;

// 첫 마켓의 엔진 배포와 이후 마켓의 키 추가 비용을 각각 최상위 호출 단위로 검사함
fn check_creation_cost(e: &Env) {
    let used = e.cost_estimate().resources();
    assert!(used.instructions > 0 && used.instructions <= 100_000_000);
    assert!(used.mem_bytes > 0 && used.mem_bytes <= 40 * 1024 * 1024);
}

fn check_repledge_cost(e: &Env, depth: u32, action: &str) {
    let u = e.cost_estimate().resources();
    // 2026-12-30 Testnet 설정으로 단일 호출의 자원 상한을 대조함.
    std::println!(
        "{action} depth={depth} cpu={} memory={} disk={} mem_reads={} writes={} read_bytes={} write_bytes={}",
        u.instructions, u.mem_bytes, u.disk_read_entries, u.memory_read_entries,
        u.write_entries, u.disk_read_bytes, u.write_bytes,
    );
    assert!((1..=400_000_000).contains(&u.instructions));
    assert!((1..=40 * 1024 * 1024).contains(&u.mem_bytes));
    assert!(u.disk_read_entries <= 200 && u.write_entries <= 200);
    assert!(u.disk_read_bytes <= 200_000 && u.write_bytes <= 132_096);
    assert!(u.memory_read_entries + u.disk_read_entries + u.write_entries <= 400);
}
