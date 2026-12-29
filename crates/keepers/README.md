# Radius Keepers · 운영 자동화

`radius-keepers`는 세 작업을 하나의 Rust 실행 파일로 제공함. 명령 하나가 선택한 작업 하나를 실행함. 기본은 1회 조회이며 `--execute`를 지정한 경우에만 Stellar CLI로 거래를 제출함. Node.js는 필요하지 않음

| 작업 | 제출 조건 | 처리 결과 |
|---|---|---|
| `storage` | 등록한 저장 항목을 찾지 못하거나 남은 원장 수가 설정한 기준 이하임 | 필요한 경우 복원하고 수명을 연장한 뒤 TTL을 다시 확인함 |
| `fee` | 보류 수수료가 양수이고 마켓 생성 시 고정된 수령자가 현금 SAC에서 승인됨 | `RepoMarket.collect_fees()`를 호출함. 보류액이 없으면 제출하지 않음 |
| `liquidation` | 등록된 마켓의 차입자가 설정과 일치하고 Router 견적이 현금·지분 한도와 최소 수령량을 만족함 | `RepoRouter.liquidate()`로 정산함. 청산자가 직접 납부하며 담보는 지정 수령자가 받음 |

## Storage 설정

- [신규 Factory](../../contracts/market_factory/README.md)에서 자동 탐색은 첫 사용 전의 활성 WASM 두 개, 마켓별 배포 기록, 담보 볼트 코드, RepoRouter, 등록된 마켓의 가격·NAV 어댑터의 현재 코드를 포함함. 제안 승인이나 코드 교체는 실행하지 않음

- [자동 탐색 코드](src/storage/discovery.rs)가 매 점검마다 Registry와 신규 이벤트를 대조하고 점검 대상을 갱신함. `discovery`를 생략하면 명시한 목록만 사용함
- 아래 예시를 `out/keepers/storage.json`에 저장하고 실제 배포 주소와 WASM 해시를 입력함
- 설정 파일은 실행할 때 경로로 전달함. 개인키는 저장하지 않음
- [Rust 통합 테스트](../../tests/integration/src/keepers.rs)에서 복원 후 상환과 환매를 검증함

<details><summary>Storage Keeper 설정 예시</summary>

```json
{
  "rpc_url": "https://soroban-testnet.stellar.org",
  "network_passphrase": "Test SDF Network ; September 2015",
  "threshold": 100000,
  "extend_to": 500000,
  "code": {"threshold": 518400, "extend_to": 1036800},
  "discovery": {
    "market_registry": "REPLACE_WITH_MARKET_REGISTRY_ID",
    "market_factory": "REPLACE_WITH_MARKET_FACTORY_ID",
    "vault_factory": "REPLACE_WITH_COLLATERAL_VAULT_FACTORY_ID",
    "from_ledger": 0,
    "max_markets": 100,
    "max_targets": 3000
  },
  "contracts": [
    {
      "id": "REPLACE_WITH_PROTOCOL_CONFIG_CONTRACT_ID",
      "wasm_hash": "REPLACE_WITH_DEPLOYED_WASM_SHA256",
      "lending_assets": ["REPLACE_WITH_CASH_SAC_ID"],
      "collateral_assets": [
        {"asset": "REPLACE_WITH_BASE_COLLATERAL_SAC_ID", "depths": [1, 2, 3], "nav": true, "lltv_cap": false}
      ],
      "keys_xdr": []
    }
  ]
}
```

</details>

- RPC 주소와 네트워크는 해당 JSON으로 지정함. `state.json`은 필요하지 않음. 기존 설정과 `KEEPER_SOURCE` 별칭을 그대로 사용할 수 있음
- 조회 결과를 설정 파일 옆 `.status.json`에 기록함. 점검 중 조치할 항목이 있거나 작업 실패 시 종료 코드 1로 종료됨. 이 경우 `--watch`도 종료하므로 보고서를 확인한 뒤 다시 시작함

```sh
cargo build --locked -p radius-keepers
target/debug/radius-keepers storage out/keepers/storage.json
```

- `code.threshold`, `code.extend_to` 값은 컨트랙트 코드에만 적용함. 생략하면 기본 `threshold`와 `extend_to`를 코드에도 적용함

## 코드와 데이터의 연장 기준

| 대상 | 예제 기준 | 원장당 5초 가정 | 만료된 경우 |
|---|---|---|---|
| 데이터 | 100,000개 이하이면 500,000개로 연장 | 5.8일 → 28.9일 | 다음 거래에서 자동 복원함 |
| 코드 | 518,400개 이하이면 1,036,800개로 연장 | 30일 → 60일 | 한꺼번에 만료되면 차입과 청산이 거래의 쓰기 한도를 넘음 |

- 컨트랙트도 코드가 100,000개 미만으로 남으면 사용자 거래에서 연장함. 코드 기준을 이보다 높게 두어 Keeper가 먼저 비용을 부담함
- 코드는 같은 버전을 쓰는 모든 마켓이 공유하므로 마켓 수만큼 비용이 늘지 않음
- 모든 코드가 만료된 배포는 인스턴스도 함께 만료되어 자동 탐색이 중단될 수 있음. 이때는 `discovery`를 생략하고 `contracts`에 주소와 `wasm_hash`를 명시한 설정을 `--execute`로 실행해 하나씩 복원함. 이후 차입이나 청산을 다시 제출함
- [통합 테스트](../../tests/integration/src/ttl.rs)에서 한도 초과와 나눠 복원한 뒤의 차입을 확인함

- `max_markets`는 끝나지 않은 마켓 수, `max_targets`는 중복 제거한 필수·선택 후보 수의 상한임. 초과하거나 주소 연결이 다르면 거래 제출 전에 중단함. XLM 수수료 한도는 별도로 관리해야 함
- 공유 코드 탐색 시 각 인스턴스의 실행 코드와 Factory에 저장된 마켓·대여 볼트·담보 볼트 코드를 등록함. RepoRouter와 등록된 마켓의 가격·NAV 어댑터도 포함함. NavOracle이 참조하는 가격 소스의 코드는 `contracts`에 명시함
- 상환 후 다음 점검에서 차입자 채권 키를 제외함. 만기 전에는 다시 차입할 수 있으므로 나머지 마켓 데이터는 계속 점검함
- 원장 시각이 만기를 지났고 LendingVault의 `Debt`가 0이면 끝난 마켓으로 `.discovery.json`에 기록함. 이후 해당 RepoMarket·LendingVault의 데이터와 더 이상 쓰지 않는 코드는 읽거나 연장하지 않음. 신규 마켓이 사용할 코드는 유지함. 가격·NAV 어댑터는 진행 중인 마켓에서 찾으므로 그런 마켓이 없을 때도 유지하려면 `contracts`에 명시함. 보고서의 `ended_markets`에서 수를 확인함
- 끝난 마켓의 잔여 지분과 보류 수수료는 삭제되지 않음. 만료된 뒤 환매하거나 회수하는 거래에서 자동 복원함
- 하위 마켓의 지분을 담보로 쓰는 상위 마켓이 끝나지 않았으면 하위 마켓도 유지함. 공유 담보 볼트와 Registry의 마켓 목록은 마켓이 끝나도 유지함
- `.discovery.json`에 다음 시작 원장과 발견한 주소·키 수명 정보를 보존함. 재시작 시 같은 네트워크와 주소를 사용함. 설정 파일과 함께 백업함. 기록을 잃으면 데이터가 만료된 끝난 마켓을 구분할 수 없어 탐색이 중단됨

## Fee와 Liquidation 설정

- 로컬 노드와 최신 계약이 필요함. RPC는 `http://127.0.0.1:8000/rpc`이며 네트워크는 `Standalone Network ; February 2017`로 고정함
- `STELLAR_LOCAL_STATE_PATH`로 [로컬 배포 스크립트](../../scripts/DEPLOY_LOCAL.sh)의 v2 주소록을 지정함. 배포 완료 여부와 네트워크 ID를 확인하고 Factory·Router 주소를 읽음
- 아래 예시를 `out/keepers/policy.json`에 저장하고 주소와 금액을 실제 로컬 마켓에 맞게 바꿈

<details><summary>Fee와 Liquidation Keeper 설정 예시</summary>

```json
{
  "source": "local-keeper",
  "account": "REPLACE_WITH_LOCAL_KEEPER_G_ADDRESS",
  "markets": [
    {
      "market": "REPLACE_WITH_LOCAL_MARKET_C_ADDRESS",
      "fees": true,
      "liquidation": {
        "holder": "REPLACE_WITH_BORROWER_ADDRESS",
        "recipient": "REPLACE_WITH_APPROVED_RECIPIENT_ADDRESS",
        "max_cash": "90900000000",
        "max_shares": "0",
        "min_seized": "90000000000"
      }
    }
  ]
}
```

</details>
- `source`는 로컬 Stellar CLI 키 별칭, `account`는 같은 계정의 G 주소임. 비밀키를 정책에 넣지 않음. 실행 시점마다 일치 여부를 확인함
- `markets`에 등록한 마켓만 순차 조회함. `fees: false`면 수수료 작업에서 제외함. `liquidation`을 생략하면 청산 작업에서 제외함
- `holder`는 차입자, `recipient`는 담보 수령자임. 고정 수수료 수령자는 이 설정으로 변경할 수 없음

| 필드 | 허용 범위 | 적용 시점 |
|---|---|---|
| `max_cash` | 0 이상 i128 정수 문자열, 현금 최소 단위 | 청산자가 낼 현금 상한 |
| `max_shares` | 0 이상 i128 정수 문자열, 현재 대여 볼트 지분 최소 단위 | 소각할 지분 상한. 0이면 지분 납부를 사용하지 않음 |
| `min_seized` | 0 이상 i128 정수 문자열, 담보 최소 단위 | 최소 담보 수령량. 0이면 담보가 없어도 전액을 납부할 수 있음 |

- 현금·기초 SAC는 소수점 7자리, 대여 볼트 지분은 13자리임. 재담보 마켓의 수령 단위는 지분임
- 각 한도는 한 마켓의 한 번의 실행에 적용함. 여러 마켓의 누적 지출 한도는 별도로 관리해야 함
- 청산 사유와 유예·우선 기간은 계약의 `preview_liquidation`으로 판단함. 하위 현금 + 지분 납부액 + 현금 납부액이 P2와 일치해야 함
- 제출 시 현금·지분 상한과 최소 담보 수령량을 견적에 맞춰 좁힘. 실제 실행 시 Router가 자격과 조건을 다시 검사함

## 로컬 마켓 실행

저장소 루트에서 실행함. 먼저 조회 결과와 지급 조건을 확인함

```sh
cargo build --locked -p radius-keepers
export STELLAR_LOCAL_STATE_PATH=/absolute/path/to/state.json
mkdir -p out/keepers
# out/keepers/policy.json에 로컬 계정·마켓·한도를 설정함
target/debug/radius-keepers fee out/keepers/policy.json
target/debug/radius-keepers liquidation out/keepers/policy.json
```

- 마켓 조회 모드에서는 모든 호출에 `--send no`를 사용함. `--watch 60`은 스캔이 끝난 뒤 60초 간격으로 반복함. 종료는 Ctrl+C
- 실제 로컬 제출은 정책 경로 뒤에 `--execute`를 명시함. 자동 실행은 `--execute --watch 60`으로 시작함. 같은 납부 계정의 동시 실행은 피함
- 설정은 시작 시 읽음. 주소록이나 한도가 바뀌면 재시작함. 반복 모드에서는 이후 같은 마켓에 개설되는 적격 포지션도 처리할 수 있음
- `ready`는 조회만 완료한 상태임. `waiting`은 청산 조건 미충족 또는 대여자 우선 기간임. `frozen`은 수수료 수령 승인을 기다리는 상태임
- `collected`와 `liquidated`는 제출 결과임. 오류가 발생하면 나머지 마켓을 확인한 뒤 종료 코드 1로 중단함. 제출 결과가 불분명하면 잔액·포지션·거래 기록을 확인한 뒤 재시작함

## 검증

```sh
make protocol-build
cargo test --locked -p radius-keepers
cargo test --locked -p radius-integration-tests --lib test::keepers
```

[Storage 테스트](src/storage/tests.rs)는 기존 SDK의 키 인코딩, 복원·연장 순서, 처리 후 재조회, 중복 실행 방지, 잘못된 응답과 실패 처리를 검증함

[통합 테스트](../../tests/integration/src/keepers.rs)는 Soroban SDK의 로컬 WASM 계약으로 수수료 보류·복원, 청산 기한, 혼합 납부와 승인 철회 시 롤백을 검증함. CLI 응답 변환과 계정 승인은 테스트 대역을 사용함. 실제 노드·지갑·Testnet 검증은 별도임
