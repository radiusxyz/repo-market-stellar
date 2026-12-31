use crate::code;
use crate::code::{activate, validate, MarketCode, MarketCodeProposal};
use crate::errors::Error;
use crate::events::{MarketCodeCancelled, MarketCodeProposed, MarketCreated};
use crate::storage::{addr, Key};
use radius_repo_types::*;
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{
    contract, contractimpl, panic_with_error, Address, BytesN, ContractExecutable, Env, Executable,
    Vec,
};

// 코드 버전별로 인스턴스 하나를 공유함. 과거 버전의 미상환 약정은 기존 엔진에 고정됨
fn engine_salt(e: &Env, code: &MarketCode) -> BytesN<32> {
    e.crypto()
        .sha256(
            &(
                soroban_sdk::symbol_short!("market"),
                code.version,
                code.market_hash.clone(),
            )
                .to_xdr(e),
        )
        .into()
}

fn engine_address(e: &Env, code: &MarketCode) -> Address {
    e.deployer()
        .with_current_contract(engine_salt(e, code))
        .deployed_address()
}

#[contract]
pub struct MarketFactory;
#[contractimpl]
impl MarketFactory {
    #[allow(clippy::too_many_arguments)]
    // 공용 연결 주소와 배포 코드 해시를 저장한다. 기초 자산은 실제 SAC여야 하며 깊이 상한은 최대 3이다.
    pub fn __constructor(
        e: Env,
        router: Address,
        registry: Address,
        vault_factory: Address,
        protocol_config: Address,
        market_registry: Address,
        market_hash: BytesN<32>,
        vault_hash: BytesN<32>,
        base_assets: Vec<Address>,
        code_admin: Address,
    ) {
        require(
            &e,
            !base_assets.is_empty() && base_assets.len() <= 16,
            Error::InvalidConfig,
        );
        e.storage().instance().set(&Key::Router, &router);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        e.storage()
            .instance()
            .set(&Key::ProtocolConfig, &protocol_config);
        e.storage()
            .instance()
            .set(&Key::MarketRegistry, &market_registry);
        e.storage().instance().set(&Key::CodeAdmin, &code_admin);
        code::activate(
            &e,
            MarketCode {
                version: 1,
                market_hash,
                vault_hash,
            },
        );
        // 사전 계산한 Factory 주소로 배포된 고정 연결은 생성 시 한 번만 검사함
        let links = Self::market_links(e.clone());
        let vf = VaultFactoryClient::new(&e, &links.vault_factory);
        let factory = e.current_contract_address();
        require(
            &e,
            vf.market_factory() == factory
                && vf.router() == links.router
                && links.matches_router_and_registry(&e, &factory),
            Error::InvalidConfig,
        );
        for asset in base_assets.iter() {
            require(
                &e,
                asset.executable() == Some(Executable::StellarAsset),
                Error::UnsupportedAsset,
            );
            e.storage().instance().set(
                &Key::Asset(asset.clone()),
                &AssetConfig {
                    kind: AssetKind::BaseSac,
                    base_asset: asset,
                    depth: 0,
                },
            );
        }
        bump(&e);
    }
    pub fn market_links(e: Env) -> MarketLinks {
        MarketLinks {
            router: addr(&e, Key::Router),
            participants: addr(&e, Key::Registry),
            vault_factory: addr(&e, Key::VaultFactory),
            market_registry: addr(&e, Key::MarketRegistry),
        }
    }
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    pub fn asset_config(e: Env, asset: Address) -> Option<AssetConfig> {
        let k = Key::Asset(asset);
        bump(&e);
        if let Some(c) = e.storage().instance().get(&k) {
            return Some(c);
        }
        if e.storage().persistent().has(&k) {
            e.storage()
                .persistent()
                .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        }
        e.storage().persistent().get(&k)
    }
    // 팩토리에 등록된 시장의 담보·현금·만기·깊이 정보를 조회한다.
    pub fn market_info(e: Env, market: Address) -> Option<MarketRecord> {
        MarketRegistryClient::new(&e, &addr(&e, Key::MarketRegistry)).market_info(&market)
    }
    // 중앙 마켓 등록소 주소. ParticipantRegistry와 별개다.
    pub fn market_registry(e: Env) -> Address {
        addr(&e, Key::MarketRegistry)
    }
    // 마켓 ID는 호출 주소가 아님. 이 Factory가 생성한 마켓의 엔진만 반환함
    pub fn market_engine(e: Env, market: Address) -> Address {
        let code = Self::market_code(e.clone(), market)
            .unwrap_or_else(|| panic_with_error!(&e, Error::UnknownMarket));
        engine_address(&e, &code)
    }
    // 등록된 시장이 받는 담보 자산 주소를 조회한다.
    pub fn market_asset(e: Env, market: Address) -> Option<Address> {
        Self::market_info(e, market).map(|r| r.collateral)
    }
    // 담보 볼트가 잠금·해제·압류마다 한 번의 호출로 마켓의 담보 자산과 엔진을 함께 확인함.
    // 엔진 주소는 market_engine과 같이 이 Factory가 기록한 코드 버전에서 계산함
    pub fn market_asset_and_engine(e: Env, market: Address) -> Option<(Address, Address)> {
        let code = Self::market_code(e.clone(), market.clone())?;
        let asset = Self::market_asset(e.clone(), market)?;
        Some((asset, engine_address(&e, &code)))
    }
    // 시장에 등록된 대출 현금 자산을 조회한다.
    pub fn market_cash_asset(e: Env, market: Address) -> Option<Address> {
        Self::market_info(e, market).map(|r| r.cash)
    }
    // 등록 시장의 재담보 깊이를 반환한다.
    pub fn depth_of(e: Env, market: Address) -> u32 {
        Self::market_info(e, market).unwrap().depth
    }
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    pub fn can_receive(e: Env, asset: Address, recipient: Address) -> bool {
        Self::receive_status(e, asset, recipient).unwrap_or(false)
    }

    // 미승인(false)과 조회 실패(None)를 구분하고 기존 등록 지분 볼트 예외를 유지함
    pub fn receive_status(e: Env, asset: Address, recipient: Address) -> Option<bool> {
        let cfg = Self::asset_config(e.clone(), asset.clone())?;
        let r = RegistryClient::new(&e, &addr(&e, Key::Registry));
        // 고정 대여자는 담보 보유 승인 없이도 자기 시장의 현금 청구권을 받을 수 있다.
        // Market을 재호출하지 않고 등록 정보를 읽어 청산 중 재진입을 피한다.
        if cfg.kind == AssetKind::LendingShare {
            let k = Key::ShareLender(asset.clone());
            if let Some((lender, cash)) = e.storage().persistent().get::<_, (Address, Address)>(&k)
            {
                e.storage()
                    .persistent()
                    .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
                if recipient == lender {
                    // 현금 승인이 없으면 담보 자격으로 우회할 수 없음
                    return r.sac_status(&lender, &cash);
                }
            } else {
                return None;
            }
        }
        let eligible = r.eligibility_status(&recipient, &cfg.base_asset);
        if eligible == Some(true) || cfg.kind != AssetKind::LendingShare {
            return eligible;
        }
        let vf = VaultFactoryClient::new(&e, &addr(&e, Key::VaultFactory));
        if let Some((owner, held)) = vf.vault_identity(&recipient) {
            if held == asset && vf.vault_of(&owner, &asset) == Some(recipient) {
                return Some(true);
            }
        }
        eligible
    }
    // 대여자 승인과 자격을 검사하고 조건으로 주소를 계산해 시장·현금 볼트를 배포한다.
    // 재담보는 동일 Router·자산·만기·기초 담보 출처와 하위보다 낮은 LTV를 요구한다.
    // SDK가 WASM 명세에서 찾을 수 있도록 별칭 대신 실제 계약 타입을 노출한다.
    pub fn create_market(e: Env, request: MarketParams) -> (Address, Address) {
        let version = Self::active_code(e.clone()).version;
        Self::create_market_at_version(e, request, version)
    }
    // 대여자가 미리 확인한 버전으로만 신규 배포하도록 서명할 수 있음
    pub fn create_market_at_version(
        e: Env,
        request: MarketParams,
        version: u32,
    ) -> (Address, Address) {
        let code = Self::active_code(e.clone());
        require(&e, version == code.version, Error::UpgradeMismatch);
        // 고정 대여자가 생성 요청과 하위 호출을 승인해야 한다.
        request.lender.require_auth();
        // 미승인 Factory는 배포 전에 차단하고, Registry 등록 시에도 재검사한다.
        let market_registry = addr(&e, Key::MarketRegistry);
        require(
            &e,
            MarketRegistryClient::new(&e, &market_registry)
                .is_factory(&e.current_contract_address()),
            Error::InvalidConfig,
        );
        let asset = Self::asset_config(e.clone(), request.collateral.clone())
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        // 지정한 하위 마켓이 담보 LV 지분의 실제 출처와 일치해야 한다.
        match asset.kind {
            AssetKind::BaseSac => require(
                &e,
                request.collateral_market.is_none(),
                Error::InvalidConfig,
            ),
            AssetKind::LendingShare => {
                let lower = Self::share_market(e.clone(), request.collateral.clone())
                    .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnknownMarket));
                require(
                    &e,
                    request.collateral_market == Some(lower),
                    Error::InvalidConfig,
                );
            }
        }
        let config_client = ProtocolConfigClient::new(&e, &addr(&e, Key::ProtocolConfig));
        let policy = config_client.policy();
        // 수수료 정책은 Market 정산과 LendingVault의 순청구권 평가에 같은 값으로 고정한다.
        let lending = config_client
            .lending_policy(&request.asset)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        let profile = config_client
            .collateral_profile(&asset.base_asset)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnsupportedAsset));
        let depth = asset.depth + 1;
        require(
            &e,
            depth <= policy.max_rehypothecation_depth && depth <= 3,
            Error::Depth,
        );
        let ltv = config_client
            .borrow_ltv(&asset.base_asset, &depth)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
        // 현재 Router의 공통 연결과 다른 프로필은 아직 지원하지 않으므로 명시적으로 거부한다.
        require(
            &e,
            profile.participants == addr(&e, Key::Registry)
                && profile.collateral_vault_factory == addr(&e, Key::VaultFactory)
                && matches!(lending.day_count_basis, 360 | 365)
                && lending.min_debt > 0,
            Error::InvalidConfig,
        );
        // 청산 LTV·기한·할인율. 기초 마켓은 요청한 유예 기간과 Config의 청산 LTV·우선 기간·담보 할인을 쓰고,
        // 재담보 마켓은 하위 마켓 값을 그대로 물려받아 한 담보 체인이 같은 청산 조건을 유지한다.
        let inherited = request.collateral_market.as_ref().map(|lower| {
            MarketClient::new(&e, &Self::market_engine(e.clone(), lower.clone())).config(lower)
        });
        let (liquidation_ltv, grace_period, lender_priority_period, liquidation_discount_bps) =
            match &inherited {
                None => {
                    require(
                        &e,
                        policy.max_grace_period > 0
                            && request.grace_period >= policy.min_grace_period
                            && request.grace_period <= policy.max_grace_period,
                        Error::InvalidConfig,
                    );
                    (
                        profile.liquidation_ltv,
                        request.grace_period,
                        policy.lender_priority_period,
                        profile.liquidation_discount_bps,
                    )
                }
                Some(lower) => {
                    require(
                        &e,
                        request.borrow_window == 0 && request.grace_period == 0,
                        Error::InvalidConfig,
                    );
                    let l = &lower.params;
                    (
                        l.liquidation_ltv,
                        l.grace_period,
                        l.lender_priority_period,
                        l.liquidation_discount_bps,
                    )
                }
            };
        let params = MarketTerms {
            borrow_window: inherited
                .as_ref()
                .map_or(request.borrow_window, |lower| lower.params.borrow_window),
            lender: request.lender,
            collateral: request.collateral,
            asset: request.asset,
            adapter: profile.price_adapter,
            maturity: request.maturity,
            apr: request.apr,
            collateral_market: request.collateral_market,
            designated_borrower: request.designated_borrower,
            year_basis_days: lending.day_count_basis,
            borrow_ltv: request.borrow_ltv,
            liquidation_ltv,
            min_first_draw_bps: request.min_first_draw_bps,
            grace_period,
            lender_priority_period,
            liquidation_discount_bps,
        };
        // 가격 평가는 대출 시 수행한다. 여기서 quote를 호출하면 Adapter → Factory 재진입이 발생한다.
        let registry = addr(&e, Key::Registry);
        let r = RegistryClient::new(&e, &registry);
        // [담보 등록] 함수 시작에서 조회한 담보 설정을 그대로 사용한다. 미등록 담보는 이미 거부됐다.
        let collateral = asset;
        // [2: UnsupportedAsset] 현금 주소가 실제 Stellar Asset Contract(SAC)인지 검사한다.
        // 일반 WASM 토큰 계약이나 계정 주소는 이 시장의 현금으로 허용하지 않는다.
        require(
            &e,
            params.asset.executable() == Some(Executable::StellarAsset),
            Error::UnsupportedAsset,
        );
        // [3: Ineligible] 대여자는 현금 SAC 보유 자격만 요구한다.
        // 담보 SAC 보유 승인은 요구하지 않으며, 실제 담보 수령 시 별도로 검사한다.
        // 중지 여부와 대여자의 현금 자격을 Registry에서 함께 검사한다.
        r.can_lend(&params.lender, &params.asset);
        // [117: InvalidRecipient] 수수료 전송이 실패하면 상환·청산 전체가 취소되므로, 수수료가 있으면
        // 수령자가 이 현금 SAC를 받을 수 있는지(신뢰선·발행자 승인) 생성 시점에 확인한다.
        // 대여자와 같은 현금 보유 검사를 쓴다. 생성 이후의 신뢰선 제거나 동결은 막지 못한다.
        if policy.fee_bps > 0 {
            let recipient = policy
                .fee_recipient
                .clone()
                .unwrap_or_else(|| panic_with_error!(&e, Error::InvalidConfig));
            require(
                &e,
                r.is_lender_eligible(&recipient, &params.asset)
                    && excludes_cash_issuer(&e, &params.asset, &recipient),
                Error::InvalidRecipient,
            );
        }
        // 지정 차입자는 생성 시에도 담보 자격을 확인한다. None이면 생략한다.
        // 이미 확인한 기초 SAC를 전달해 Registry → Factory 재진입을 피한다.
        if let Some(borrower) = &params.designated_borrower {
            // 공통 owner 매핑은 없으므로 동일 주소의 자기 대여를 금지한다.
            require(&e, borrower != &params.lender, Error::InvalidConfig);
            r.can_borrow(borrower, &collateral.base_asset);
        }
        // [4: Depth] 새 시장 깊이(담보 깊이 + 1)는 함수 앞부분에서 최대 재담보 깊이와 비교했다.
        let created_at = e.ledger().timestamp();
        // [5: InvalidConfig] 아래 시장 조건 중 하나라도 맞지 않으면 생성을 거부한다.
        require(
            &e,
            // 가격 어댑터는 ProtocolConfig에서 읽는다. 만기는 실행 원장 시각보다 미래여야 한다.
            params.maturity > created_at
                && policy.max_term > 0
                && params.maturity - created_at <= policy.max_term
                && params.valid_ltv()
                && params.valid_liquidation_terms()
                && params.borrow_ltv <= ltv
                && params.min_first_draw_bps > 0
                && params.min_first_draw_bps <= 10000
                && params.apr > 0
                && params.apr <= policy.max_apr
                && matches!(params.year_basis_days, 360 | 365),
            Error::InvalidConfig,
        );
        if let Some(lower_config) = inherited {
            // 앞서 검증한 지분의 출처와 동일한 하위 마켓 설정을 재사용함
            let lower_asset = Self::asset_config(e.clone(), lower_config.params.collateral.clone())
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::UnknownMarket));
            require(
                &e,
                params.maturity == lower_config.params.maturity,
                Error::Maturity,
            );
            require(
                &e,
                lower_config.router == addr(&e, Key::Router)
                    && lower_config.lending_vault == params.collateral
                    && params.asset == lower_config.params.asset
                    && collateral.base_asset == lower_asset.base_asset
                    && params.borrow_ltv < lower_config.params.borrow_ltv,
                Error::InvalidConfig,
            );
        }
        let borrow_closes_at = params
            .borrow_deadline(created_at)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
        // 모든 재담보 단계는 최하단 마켓의 NAV 어댑터·floor를 그대로 사용한다.
        let nav_policy = match &params.collateral_market {
            Some(_) => LendingClient::new(&e, &params.collateral).nav_policy(),
            None => config_client
                .nav_policy(&collateral.base_asset)
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig)),
        };
        require(
            &e,
            nav_policy.valid()
                && NavClient::new(&e, &nav_policy.adapter).collateral() == collateral.base_asset,
            Error::InvalidConfig,
        );
        let salt: BytesN<32> = e
            .crypto()
            .sha256(
                &(
                    params.clone(),
                    policy.clone(),
                    lending.min_debt,
                    nav_policy.clone(),
                )
                    .to_xdr(&e),
            )
            .into();
        // 조건별 결정적 ID를 기존 주소 형식으로 유지함. 이 위치에 컨트랙트를 배포하지 않음
        let market = e
            .deployer()
            .with_current_contract(salt.clone())
            .deployed_address();
        // [7: AlreadyCreated] 같은 Factory와 동일 params로 계산한 시장이 이미 등록됐으면 거부한다.
        // UI 시장 이름을 바꾸는 것만으로는 params나 계산 주소가 달라지지 않는다.
        require(
            &e,
            Self::market_info(e.clone(), market.clone()).is_none(),
            Error::AlreadyCreated,
        );
        let vsalt: BytesN<32> = e.crypto().sha256(&(salt.clone(), 1u32).to_xdr(&e)).into();
        let lv = e
            .deployer()
            .with_current_contract(vsalt.clone())
            .deployed_address();
        let config = MarketConfig {
            borrow_closes_at,
            protocol_policy: policy.clone(),
            min_debt: lending.min_debt,
            params: params.clone(),
            lending_vault: lv.clone(),
            router: addr(&e, Key::Router),
            vault_factory: addr(&e, Key::VaultFactory),
            market_factory: e.current_contract_address(),
            registry,
            depth,
        };
        let engine = engine_address(&e, &code);
        if engine.executable().is_none() {
            e.deployer()
                .with_current_contract(engine_salt(&e, &code))
                .deploy_contract(
                    ContractExecutable::Wasm(code.market_hash.clone()),
                    (e.current_contract_address(),),
                );
        }
        require(
            &e,
            engine.executable() == Some(Executable::Wasm(code.market_hash.clone())),
            Error::InvalidConfig,
        );
        MarketClient::new(&e, &engine).create(&market, &config);
        let vh = code.vault_hash.clone();
        e.deployer().with_current_contract(vsalt).deploy_contract(
            ContractExecutable::Wasm(vh),
            (
                params.lender.clone(),
                params.asset.clone(),
                market.clone(),
                engine.clone(),
                e.current_contract_address(),
                params.maturity,
                nav_policy,
                LendingTerms {
                    apr: params.apr,
                    year_basis_days: params.year_basis_days,
                    fee_bps: policy.fee_bps,
                },
            ),
        );
        // 배포된 Market/LV를 Registry가 읽어 등록한다. 실패하면 배포도 원자적으로 취소된다.
        MarketRegistryClient::new(&e, &market_registry).register(
            &e.current_contract_address(),
            &market,
            &engine,
        );
        let deployed_code = Key::DeployedCode(market.clone());
        e.storage().persistent().set(&deployed_code, &code);
        e.storage()
            .persistent()
            .extend_ttl(&deployed_code, TTL_THRESHOLD, TTL_EXTEND);
        let k = Key::Asset(lv.clone());
        e.storage().persistent().set(
            &k,
            &AssetConfig {
                kind: AssetKind::LendingShare,
                base_asset: collateral.base_asset,
                depth,
            },
        );
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        let k = Key::ShareLender(lv.clone());
        e.storage()
            .persistent()
            .set(&k, &(params.lender.clone(), params.asset.clone()));
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        MarketCreated {
            engine,
            market: market.clone(),
            lender: params.lender,
            collateral: params.collateral,
            depth,
            maturity: params.maturity,
            lending_vault: lv.clone(),
        }
        .publish(&e);
        (market, lv)
    }
    // LendingVault 지분을 발행한 원래 시장 주소를 조회한다.
    pub fn share_market(e: Env, share: Address) -> Option<Address> {
        MarketRegistryClient::new(&e, &addr(&e, Key::MarketRegistry)).share_market(&share)
    }
}

#[contractimpl]
impl MarketFactory {
    pub fn code_admin(e: Env) -> Address {
        addr(&e, Key::CodeAdmin)
    }
    pub fn active_code(e: Env) -> MarketCode {
        bump(&e);
        e.storage().instance().get(&Key::ActiveCode).unwrap()
    }
    pub fn pending_code(e: Env) -> Option<MarketCodeProposal> {
        bump(&e);
        e.storage().instance().get(&Key::PendingCode)
    }
    pub fn propose_code(e: Env, code: MarketCode) {
        Self::code_admin(e.clone()).require_auth();
        require(
            &e,
            Self::pending_code(e.clone()).is_none(),
            Error::UpgradePending,
        );
        validate(&e, &code);
        let old = Self::active_code(e.clone());
        require(
            &e,
            old.version.checked_add(1) == Some(code.version)
                && (old.market_hash != code.market_hash || old.vault_hash != code.vault_hash)
                && old.market_hash != code.vault_hash
                && old.vault_hash != code.market_hash,
            Error::InvalidConfig,
        );
        let proposal = MarketCodeProposal {
            code,
            ready_at: time_add(&e, e.ledger().timestamp(), upgrade::CODE_DELAY),
        };
        e.storage().instance().set(&Key::PendingCode, &proposal);
        MarketCodeProposed { proposal }.publish(&e);
    }
    pub fn cancel_code(e: Env) {
        Self::code_admin(e.clone()).require_auth();
        let proposal = Self::pending_code(e.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NoUpgrade));
        e.storage().instance().remove(&Key::PendingCode);
        MarketCodeCancelled {
            code: proposal.code,
        }
        .publish(&e);
    }
    // 서명에 버전과 해시 두 개를 모두 포함해 다른 제안의 실행을 막음
    pub fn activate_code(e: Env, code: MarketCode) {
        Self::code_admin(e.clone()).require_auth();
        let proposal = Self::pending_code(e.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NoUpgrade));
        require(&e, code == proposal.code, Error::UpgradeMismatch);
        require(
            &e,
            e.ledger().timestamp() >= proposal.ready_at,
            Error::UpgradeNotReady,
        );
        e.storage().instance().remove(&Key::PendingCode);
        activate(&e, code);
    }
    pub fn market_code(e: Env, market: Address) -> Option<MarketCode> {
        bump(&e);
        let key = Key::DeployedCode(market);
        let code = e.storage().persistent().get(&key);
        if code.is_some() {
            e.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        code
    }
}
