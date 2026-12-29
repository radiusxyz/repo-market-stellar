use soroban_sdk::{contractclient, Address, Env};

#[contractclient(name = "RegistryClient")]
pub trait Registry {
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    fn can_receive(env: Env, asset: Address, recipient: Address) -> bool;
}
