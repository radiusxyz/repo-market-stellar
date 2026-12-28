#![no_std]

// 통합 Testnet 전용 SEP-40 모의 가격. 신규 마켓의 NAV와 담보 환산에 같은 WTGXX 가격과 관측 시각을 제공함
use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

#[contracttype]
pub enum Asset {
    Stellar(Address),
    Other(Symbol),
}

#[contracttype]
#[derive(Clone, Debug, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

const USD: i128 = 10_000_000;

#[contract]
pub struct IntegrationPrice;

#[contractimpl]
impl IntegrationPrice {
    pub fn __constructor(env: Env, admin: Address, collateral: Address) {
        let store = env.storage().instance();
        store.set(&symbol_short!("admin"), &admin);
        store.set(&symbol_short!("asset"), &collateral);
        save(&env, USD);
    }

    pub fn set_price(env: Env, price: i128) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&symbol_short!("admin"))
            .unwrap();
        admin.require_auth();
        save(&env, price);
    }

    pub fn decimals() -> u32 {
        7
    }
    pub fn base() -> Asset {
        Asset::Other(symbol_short!("USD"))
    }

    pub fn lastprice(env: Env, asset: Asset) -> Option<PriceData> {
        let store = env.storage().instance();
        let mut data: PriceData = store.get(&symbol_short!("price"))?;
        match asset {
            Asset::Stellar(id) if Some(id.clone()) == store.get(&symbol_short!("asset")) => {}
            Asset::Other(code)
                if code == symbol_short!("USDC") || code == symbol_short!("USDM1") =>
            {
                data.price = USD
            }
            _ => return None,
        }
        Some(data)
    }
}

fn save(env: &Env, price: i128) {
    assert!(price > 0);
    let value = PriceData {
        price,
        timestamp: env.ledger().timestamp(),
    };
    env.storage()
        .instance()
        .set(&symbol_short!("price"), &value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger};

    #[test]
    fn only_admin_reprices_collateral_and_reads_preserve_timestamp() {
        let env = Env::default();
        let asset = Address::generate(&env);
        let id = env.register(IntegrationPrice, (Address::generate(&env), asset.clone()));
        let client = IntegrationPriceClient::new(&env, &id);
        assert!(client.try_set_price(&8_300_000).is_err());
        env.mock_all_auths();
        assert!(client.try_set_price(&0).is_err());
        env.ledger().set_timestamp(100);
        client.set_price(&8_300_000);
        env.ledger().set_timestamp(200);
        assert_eq!(
            client.lastprice(&Asset::Stellar(asset)),
            Some(PriceData {
                price: 8_300_000,
                timestamp: 100
            })
        );
        for code in [symbol_short!("USDC"), symbol_short!("USDM1")] {
            assert_eq!(
                client.lastprice(&Asset::Other(code)),
                Some(PriceData {
                    price: USD,
                    timestamp: 100
                })
            );
        }
        assert_eq!(
            client.lastprice(&Asset::Stellar(Address::generate(&env))),
            None
        );
    }
}
