# 빌드·배포

Sandbox는 저장소 루트에서 `make build`로 WASM을 빌드한 뒤 네트워크에 맞는 배포 스크립트를 호출함

```text
make build → build_protocol.sh → stellar_cli.sh

Sandbox
├── Local   → DEPLOY_LOCAL.sh   → deploy_steps.sh → stellar_cli.sh
└── Testnet → DEPLOY_TESTNET.sh → deploy_steps.sh → stellar_cli.sh
```

| 파일 | 역할 |
| --- | --- |
| [build_protocol.sh](build_protocol.sh) | `make build`로 프로토콜 13종과 기본 배포에 포함하지 않는 외부 가격 피드용 `price_adapter`를 빌드함 |
| [stellar_cli.sh](stellar_cli.sh) | 빌드와 배포에 사용할 Stellar CLI 버전을 확인함 |
| [DEPLOY_LOCAL.sh](DEPLOY_LOCAL.sh) | Sandbox의 Standalone 배포 진입점임 |
| [DEPLOY_TESTNET.sh](DEPLOY_TESTNET.sh) | Sandbox의 Testnet 배포 진입점임 |
| [deploy_steps.sh](deploy_steps.sh) | 두 환경의 배포 대상, 초기화 순서와 중단된 거래의 재개를 관리함 |

## 거래 제출 없이 확인하기

- `make test-deployment`로 WASM을 빌드하고 함수 인자와 테스트용 발행자에 대한 SAC 주소 검사를 확인함
- `bash scripts/DEPLOY_LOCAL.sh --check`와 `bash scripts/DEPLOY_TESTNET.sh --check`로 필수 도구와 배포에 필요한 WASM 파일을 확인함
- 기본 배포는 프로토콜 13종과 별도 빌드하는 모의 가격 피드 `mocks/integration_price`를 사용함. `price_adapter`는 Rust 통합 테스트에서 사용함

## NAV 가격

- NAV는 `IntegrationPrice` 모의 피드 → PriceFeedAdapter → NavOracle 순서로 읽음. 담보 환산은 FixedPriceAdapter의 1:1 고정값을 사용함
- 가격은 1 USD로 시작함. 마지막 `set_price` 후 72시간(`deploy_steps.sh`의 `nav_max_age`)이 지나면 만료되어 신규 예치와 차입이 거절됨. 기존 상환에는 NAV 검사가 없음
- 만료된 가격은 배포자 키로 `stellar contract invoke --id <integration_price 주소> -- set_price --price 10000000`을 호출해 갱신함. 주소는 `state.json`의 `contracts.integration_price`임. 자동 갱신은 없음

## 외부 발행 자산

- `repo-market-sandbox-stellar/profiles/stellar-testnet-wisdomtree.yaml`에서 외부 자산 모드를 선택함
- Sandbox CLI가 `STELLAR_TESTNET_ASSETS=wisdomtree`를 설정함
- 배포 스크립트와 지갑 조회 도구는 `../repo-market-sandbox-stellar/deployments/stellar-testnet-wisdomtree.json`의 `issuers`와 `contracts`를 읽음
- Sandbox 위치나 주소록 경로가 다르면 `RADIUS_ASSET_BOOK`에 해당 JSON의 절대 경로를 지정함
- USDC·USDM1·WTGXX의 발행자와 자산 코드로 Testnet SAC 주소를 계산함. 누락 또는 불일치 시 거래 제출 전에 중단함
- `STELLAR_TESTNET_ASSETS=wisdomtree bash scripts/DEPLOY_TESTNET.sh --check`와 `cargo run --locked --bin wallet-check -- --check-assets`로 오프라인에서 검사함
- `stellar-testnet.yaml`은 배포 계정이 발행하는 모의 자산을 사용함. 외부 자산 모드에서는 `--fund`를 차단함

## 관련 경로

- [Rust 지갑 조회 도구](../tests/src/wallet_check/)
- [빌드와 배포 절차](../README.md#deploy)
- [Rust 통합 테스트와 배포 전 검사](../tests/README.md)
- [Rust Keeper](../crates/keepers/README.md)
