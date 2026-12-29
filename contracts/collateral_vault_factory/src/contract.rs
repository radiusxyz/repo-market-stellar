use crate::errors::Error;
use crate::events::VaultDeployed;
use crate::storage::{Key, TTL_EXTEND, TTL_THRESHOLD};
use radius_repo_types::{FactoryClient, MarketLinks, MarketRegistryClient, RouterLinks};
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{contract, contractimpl, Address, BytesN, ContractExecutable, Env};

#[contract]
pub struct CollateralVaultFactory;
#[contractimpl]
impl CollateralVaultFactory {
    // 배포할 볼트 WASM 해시와 Router·MarketFactory 주소를 고정한다.
    pub fn __constructor(
        env: Env,
        wasm_hash: BytesN<32>,
        router: Address,
        market_factory: Address,
    ) {
        env.storage().instance().set(&Key::Wasm, &wasm_hash);
        env.storage().instance().set(&Key::Router, &router);
        env.storage()
            .instance()
            .set(&Key::MarketFactory, &market_factory);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    }
    // 새 볼트 배포에 사용할 WASM 코드 해시를 반환한다.
    pub fn wasm_hash(env: Env) -> BytesN<32> {
        env.storage().instance().get(&Key::Wasm).unwrap()
    }
    // 배포 시 연결한 Router 주소를 반환한다.
    pub fn router(env: Env) -> Address {
        env.storage().instance().get(&Key::Router).unwrap()
    }
    // 자산·시장 출처를 확인하는 MarketFactory 주소를 반환한다.
    pub fn market_factory(env: Env) -> Address {
        env.storage().instance().get(&Key::MarketFactory).unwrap()
    }
    // 소유자와 자산을 XDR로 직렬화하고 해시하여 동일 조합에 동일 salt를 만든다.
    pub fn salt_for(env: Env, owner: Address, asset: Address) -> BytesN<32> {
        env.crypto().sha256(&(owner, asset).to_xdr(&env)).into()
    }
    // 소유자·자산에서 유도한 salt로 배포 전 볼트 주소를 계산한다.
    pub fn compute_address(env: Env, owner: Address, asset: Address) -> Address {
        let salt = Self::salt_for(env.clone(), owner, asset);
        env.deployer()
            .with_current_contract(salt)
            .deployed_address()
    }
    // 주소 사전 승인에 사용할 예상 볼트 주소를 반환한다. 아직 배포하지 않는다.
    pub fn vault_address(env: Env, owner: Address, asset: Address) -> Address {
        Self::compute_address(env, owner, asset)
    }
    // 이 팩토리가 만든 볼트의 소유자와 보관 자산을 조회한다.
    pub fn vault_identity(env: Env, vault: Address) -> Option<(Address, Address)> {
        let key = Key::Identity(vault);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        env.storage().persistent().get(&key)
    }
    // 소유자·자산 조합으로 이미 배포된 볼트를 조회한다. 없으면 None이다.
    pub fn vault_of(env: Env, owner: Address, asset: Address) -> Option<Address> {
        let key = Key::Vault(owner, asset);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        env.storage().persistent().get(&key)
    }
    // 소유자 승인을 검사하고 중복 배포를 거부한다. 볼트 배포 후 정방향·역방향 출처 정보를 저장한다.
    // 이 함수가 SAC 발행자 승인을 자동 부여하는 것은 아니다.
    pub fn deploy(env: Env, owner: Address, asset: Address) -> Result<Address, Error> {
        owner.require_auth();
        if Self::vault_of(env.clone(), owner.clone(), asset.clone()).is_some() {
            return Err(Error::AlreadyDeployed);
        }
        // 배포 전 설정만 순차 조회함. 사용자 자격과 신규 개설 중지는 차입 시 검사함
        let router = Self::router(env.clone());
        let factory = Self::market_factory(env.clone());
        let links = Self::links(&env, &router, &factory)?;
        if !links.matches_router_and_registry(&env, &factory) {
            return Err(Error::InvalidConfig);
        }
        Ok(Self::create(env, owner, asset, router, factory))
    }
    // 고정 Router가 첫 차입 거래 안에서 호출함. 소유자 승인과 설정 검사는 deploy와 같음.
    // 호출 중인 Router를 다시 호출하면 재진입이므로, Router가 넘긴 연결 정보와 대조함.
    // 사용자 자격과 신규 개설 중지는 Router가 이 호출 전에 검사함
    pub fn deploy_from_router(
        env: Env,
        owner: Address,
        asset: Address,
        links: RouterLinks,
    ) -> Result<Address, Error> {
        let router = Self::router(env.clone());
        router.require_auth();
        owner.require_auth();
        if Self::vault_of(env.clone(), owner.clone(), asset.clone()).is_some() {
            return Err(Error::AlreadyDeployed);
        }
        let factory = Self::market_factory(env.clone());
        if !Self::links(&env, &router, &factory)?.matches_links_and_registry(&env, &factory, &links)
        {
            return Err(Error::InvalidConfig);
        }
        Ok(Self::create(env, owner, asset, router, factory))
    }
}

impl CollateralVaultFactory {
    // MarketFactory의 연결 정보가 이 팩토리와 고정 Router, 승인된 MarketFactory를 가리키는지 확인한다.
    fn links(env: &Env, router: &Address, factory: &Address) -> Result<MarketLinks, Error> {
        let links = FactoryClient::new(env, factory).market_links();
        if links.vault_factory != env.current_contract_address()
            || links.router != *router
            || !MarketRegistryClient::new(env, &links.market_registry).is_factory(factory)
        {
            return Err(Error::InvalidConfig);
        }
        Ok(links)
    }
    // 볼트를 배포하고 정방향·역방향 출처 정보를 저장한다.
    fn create(
        env: Env,
        owner: Address,
        asset: Address,
        router: Address,
        factory: Address,
    ) -> Address {
        let salt = Self::salt_for(env.clone(), owner.clone(), asset.clone());
        let vault = env
            .deployer()
            .with_current_contract(salt.clone())
            .deploy_contract(
                ContractExecutable::Wasm(Self::wasm_hash(env.clone())),
                (owner.clone(), asset.clone(), router, factory),
            );
        let identity = Key::Identity(vault.clone());
        env.storage()
            .persistent()
            .set(&identity, &(owner.clone(), asset.clone()));
        env.storage()
            .persistent()
            .extend_ttl(&identity, TTL_THRESHOLD, TTL_EXTEND);
        let key = Key::Vault(owner.clone(), asset.clone());
        env.storage().persistent().set(&key, &vault);
        env.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        VaultDeployed {
            owner,
            asset,
            vault: vault.clone(),
            salt,
        }
        .publish(&env);
        vault
    }
}
