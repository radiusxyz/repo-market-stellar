use crate::dependencies::FeedAsset;
use soroban_sdk::{contracttype, Address, BytesN};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedConfig {
    pub collateral: Address,
    pub feed: Address,
    pub feed_asset: FeedAsset,
    pub network_id: BytesN<32>,
    // 토큰 소수점과 다른 피드 가격 정밀도. USD 7자리로 정규화한다.
    pub decimals: u32,
    // 마지막 가격 관측 이후 허용하는 경과 시간(60~259,200초). 갱신 주기나 TTL이 아니다.
    pub max_age: u64,
}

#[contracttype]
#[derive(Clone)]
pub(crate) enum Key {
    Config,
}
