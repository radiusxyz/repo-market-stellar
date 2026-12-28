# 실행 스크립트 사용법

저장소 루트에서 실행합니다. `make protocol-test`는 Soroban 테스트 환경 검증이며 공개 네트워크 거래를 제출하지 않습니다. 현재 계약의 Testnet 배포와 실제 피드·발행자 연동 검증은 별도입니다.

| 명령 | 실행 내용 | 네트워크 거래 제출 |
| --- | --- | --- |
| `make build` / `make protocol-build` | `build_protocol.sh`: 현재 프로토콜 WASM을 `artifacts/`에 빌드. Stellar CLI가 `stellar_cli.sh`에 정한 버전이 아니면 중단함 | 없음 |
| `bash scripts/DEPLOY_LOCAL.sh` | Sandbox가 시작한 로컬 원장에서 Stellar CLI로 계정·모의 자산·계약·정책을 설정하고 v2 `state.json`을 저장함 | 로컬 전용 |
| `bash scripts/DEPLOY_TESTNET.sh` | Sandbox가 전달한 배포자 키로 Testnet에 모의 자산·계약·정책을 배포하고 v2 `state.json`을 저장함 | Testnet |
| `make test` / `make protocol-test` | `verify_protocol.py`: 빌드·테스트·증빙 JSON·HTML 생성 | 없음 |
| `make protocol-report` | `render_protocol_html.py`: 마지막 증빙으로 HTML 재생성 | 없음 |
| `make docs` | 저장소와 주소록, 저장된 검증 기록을 HTML에 반영함 | 없음 |
| `make docs-watch` | 실행 중 입력 파일 변경을 감지해 HTML을 갱신함 | 없음 |
| `make docs-check` | 자동 생성 구간에 차이가 있으면 파일 수정 없이 실패함 | 없음 |
| `python3 scripts/oracle_profiles.py validate --network testnet` | Testnet 오라클 카탈로그 설정 검사 | 없음 |
| `python3 scripts/oracle_profiles.py validate --network mainnet` | Mainnet 오라클 카탈로그 설정 검사 | 없음 |
| `python3 scripts/probe_oracles.py --network both` | 공개 RPC의 인터페이스·필수 함수·네트워크 조회 | 없음 |
| `KEY_WALLET=로컬별칭 bash scripts/testnet-redstone.sh BTC` | 별도 BTC 피드 읽기 전용 시뮬레이션 | 없음 |

`testnet-redstone.sh`는 WTGXX 가격이나 Radius 배포를 검증하지 않습니다. ABI 함수 확인은 실제 가격 지원·최신성 검증과 다릅니다. `oracle_profiles.py prepare`는 자산별 실제 지원 증빙과 설정이 완성되어야 성공합니다.

### 저장소 구조와 테스트 결과 자동 갱신

- `make docs` 실행 후 [Radius Stellar 구조 → 문서 자동 생성](../docs/visualizations/radius-stellar-browser.html#repository/generator)을 브라우저에서 엶
- `make docs-watch`는 약 1초 간격으로 변경을 감지함. 브라우저에서 새로고침하고 작업 종료 시 Ctrl+C로 중지함
- `scripts/browser_docs.py`는 `docs/visualizations/`와 `out/visualizations/`의 `radius-stellar-browser.html`에서 `<!-- AUTO 이름 -->`과 `<!-- END 이름 -->` 사이를 갱신함. 최초 실행 시 로컬 사본이 없으면 docs 원본으로 생성함
- 설명과 발표 순서는 HTML에서 관리하고 공통 컨트랙트 구조도는 `scripts/contract-overview.html`에서 관리함. 구조도의 수동 배치와 정책 설명은 코드 변경 시 별도 검토함

| 입력 | 반영 범위 |
| --- | --- |
| `Cargo.toml` · `contracts/` · `crates/` · `mocks/` | 오프라인 Cargo 메타데이터에서 모듈과 직접 의존성을 수집함. Rust의 `Client::new` 위치와 이름으로 참조 관계를 추정하며 동적 주소나 전체 실행 경로는 확정하지 않음 |
| `config/testnet-integration.json` | 통합 Testnet 주소록의 네트워크, 준비 상태, C 주소 형식과 중복 여부를 검사함. 실제 배포 상태는 별도 확인함 |
| `../repo-market-sandbox/deployments/stellar-testnet.json` | 공유 앱 주소를 별도로 갱신함. 파일이 없으면 기존 표시를 유지함. `RADIUS_SHARED_BOOK`으로 경로를 지정한 경우 파일이 없으면 실패함 |
| `test-suites/src/` | 소스의 `#[test]` 정의와 위치를 수집함. 조건부 컴파일과 모듈 등록에 따라 실행 수와 다를 수 있음 |
| `out/protocol-verification/protocol-validation.json` | 마지막으로 저장된 로컬 검증 결과와 소스 해시를 대조함. 기록이 없으면 HTML에 포함된 결과를 유지함 |

테스트 결과를 갱신하려면 `make test`를 실행함. 실패로 검증이 중단되면 이전 기록이 남을 수 있으므로 실행 로그를 확인함. 공개 Testnet 거래와 GitHub 이슈의 완료 여부는 자동으로 변경하지 않음

## Sandbox 로컬 배포

- `make build` 후 `bash scripts/DEPLOY_LOCAL.sh --check`로 Stellar CLI와 그 버전, jq, curl, shasum과 프로토콜 WASM을 확인함
- `repo-market-sandbox`에서 `--profile profiles/stellar-local.yaml start`를 실행하면 로컬 노드가 시작되고 Sandbox가 배포 스크립트를 호출함
- Sandbox는 `STELLAR_SANDBOX_NETWORK=stellar-local`, `STELLAR_LOCAL_RUNTIME`과 배포 결과의 절대 경로 `STELLAR_LOCAL_STATE_PATH`를 전달함
- 스크립트는 `http://127.0.0.1:8000/rpc`의 독립 원장을 확인하고 모의 가격 피드 `mocks/integration_price`를 빌드함. 기존 계정과 호환되는 개발용 키로 USDC·USDM1·WTGXX를 발행하고 계약 초기화와 정책 등록을 수행함
- NAV는 `IntegrationPrice` 모의 피드 → PriceFeedAdapter → NavOracle 순서로 읽음. 가격은 1 USD로 시작하며 마지막 `set_price` 후 72시간(`deploy_steps.sh`의 `nav_max_age`)이 지나면 만료되어 신규 예치와 차입이 거절됨. 기존 상환에는 NAV 검사가 없음
- 만료된 가격은 배포자 키로 `stellar contract invoke --id <integration_price 주소> -- set_price --price 10000000`을 호출해 갱신함. 주소는 `state.json`의 `contracts.integration_price`임. 자동 갱신은 없음
- `steps.json`에 각 거래 진행 상태를 기록함. 중단 후 같은 프로필에서 `start`를 다시 실행하면 이전 거래를 확인하고 이어서 진행함. 완료 시 Sandbox가 `state.json`의 주소를 읽어 배포를 검증함

## Sandbox Testnet 배포

- `repo-market-sandbox`에서 `--profile profiles/stellar-testnet.yaml deploy`를 실행하면 Sandbox가 `DEPLOY_TESTNET.sh`를 호출하고 공개 주소록을 `deployments/stellar-testnet.json`에 기록함
- 배포 단계와 정책은 로컬과 같으며 `deploy_steps.sh`를 함께 사용함. 배포자가 USDC·USDM1·WTGXX 모의 자산을 발행함
- Sandbox는 `STELLAR_DEPLOYER_KEY`, `STELLAR_DEPLOYMENT_STATE_PATH`, `STELLAR_TESTNET_RPC_URL`을 전달함. 비밀키는 환경 변수로만 받고 출력과 `state.json`에 남기지 않음
- 중단 후 다시 실행하면 이어서 진행함. 계약 WASM이 바뀌면 새 주소에 배포하고 자산은 그대로 사용함
- 실제 자산을 쓰려면 `--profile profiles/stellar-testnet-wisdomtree.yaml deploy`를 실행함. Sandbox가 `STELLAR_TESTNET_ASSETS=wisdomtree`를 전달하고, 스크립트가 `config/testnet-wisdomtree.json`의 Circle USDC, USDM1, WisdomTree Sandbox WTGXX를 등록함. 모의 배포와는 주소가 겹치지 않음
- 실제 자산 배포도 담보 환산은 1:1 고정이고 NAV는 `IntegrationPrice` 모의 값임. 가격 만료와 갱신 방법은 로컬 배포와 같음. CollateralVault가 WTGXX를 보유하려면 WisdomTree의 주소 승인이 별도로 필요함
- `--fund`는 모의 자산 배포에서만 동작함
- `--fund G...`는 해당 계정에 모의 자산을 각 10,000씩 보내고 WTGXX 담보 사용을 승인함. 지갑에 세 자산의 신뢰선이 먼저 있어야 함

## 현재 만기 정책과 배포 전환

- RepoMarket의 `isMatured()`가 `현재 원장 시각 >= maturity`를 판정합니다.
- 정확한 만기부터 현금 예치·신규/추가 차입은 금지하고 전액 상환을 허용합니다. 이자는 만기에서 종료됩니다.
- MaturityController 배포·부도 선언은 제거했습니다. 유예 기간은 만기 청산 시각에만 적용하며 상환은 만기에 열립니다. 조기 상환은 미지원임
- MarketParams에 `grace_period`가 추가되어 11개임. 독립 CLI는 신규 배포 시 v5 형식을 사용함. v4와 v5에서 마켓을 생성할 수 있고 기존 v2·v3 마켓의 상환과 인출 경로도 유지함
- 기초 마켓의 LLTV는 차입 LTV보다 크고 청산 할인과의 합이 10,000bps 이하여야 함. 기본값은 9,500bps임. 최초 배포의 기본 마켓은 할인이 500bps를 넘으면 허용 상한으로 낮춰 생성함
- 재담보 마켓은 LLTV와 유예 기간을 지정하지 않고 하위 마켓에서 상속함
- `MarketConfig.controller`, `Position.default_at` 제거로 ABI·저장 구조가 바뀌어 신규 배포·바인딩 갱신이 필요합니다.
- CLI는 기존 상태 파일이나 배포 주소를 자동 마이그레이션하지 않음

## Cargo 테스트 유형

각 테스트 위 한국어 주석에서 검증 목적을 확인합니다. MockAuth는 호출 승인 대역이며 실제 지갑 서명을 검증하지 않습니다. WASM을 사용하는 테스트에 앞서 `make protocol-build`를 실행합니다.

| 유형 | 실행 명령 | 확인하는 내용 |
| --- | --- | --- |
| 계약별 단위·연동 | `make test-unit` | 개별 계약·공통 계산·별도 가격 어댑터 회귀 |
| 통합 테스트 전체 | `make test-integration` | `test-suites`의 모든 테스트 |
| Mock 호출 검사 | `make test-mock` | Router의 호출 순서·조건부 생략·실패 전파 |
| 전체 WASM 통합 | `make test-wasm` | 공용 계약까지 WASM으로 연결한 거래·권한·회계·롤백 |
| 권한 | `make test-auth` | 무권한 진입 거부·승인 트리 |
| 회계 | `make test-accounting` | P1/P2·현금과 채권·지분·시장별 배정 |
| 실패·롤백 | `make test-rollback` | 실패 시 거래의 잔액·포지션·배정 복원 |
| 지분 반환 회귀 | `make test-regression` | 고정 대여자의 자기 LV 지분 반환 정책 |
| 속성·상태 전이 | `make test-properties` | 무작위 볼트 상태 전이·계산 반올림·단조성 |
| 전체 검증 | `make protocol-test` | 빌드·전체 테스트·설정 검사·JSON/HTML 보고서 |

```sh
make protocol-build

# 전체 WASM 사례
CARGO_TARGET_DIR=target cargo test \
  --manifest-path test-suites/Cargo.toml --locked --offline wasm_scenarios

# 계약별 단위 테스트: 경로를 바꿔 선택
CARGO_TARGET_DIR=target cargo test \
  --manifest-path contracts/repo_market/Cargo.toml --locked --offline

# 전체 검증 및 보고서 재생성
make protocol-test
```

### 산출물별 통합 테스트

각 디렉터리의 README에서 트랜치 1 완료 기준별 테스트 함수와 남은 검증 범위를 확인할 수 있음
저장소 루트에서 아래 명령을 실행하면 WASM 빌드 후 해당 디렉터리의 통합 테스트만 실행함
계약별 단위 테스트는 기존 위치에서 `make test-unit`으로 별도 실행함

| 산출물 | 실행 명령 | 주요 검증 |
| --- | --- | --- |
| [Vault Connector](../test-suites/src/vault_connector/) | `make test-vault-connector` | 담보 할당, 공유 볼트, 재담보, 인출 및 환매 |
| [RepoRouter와 참여 자격](../test-suites/src/repo_router/) | `make test-repo-router` | 포지션 개설, 서명, 참여 자격, 롤백 |
| [마켓과 가격 책정](../test-suites/src/market_pricing/) | `make test-market-pricing` | 마켓 생성, 상환, 지분, 이자, 가격 피드와 NAV |

[담보 300 예치 검증](../test-suites/src/vault_connector/README.md)은 단계별 잔액을 출력함. 8개 항목의 단위·통합 테스트를 함께 실행할 때는 `make test-vault-checklist`를 사용함

### 거래 단계별 통합 테스트

[`test-suites/src/test.rs`](../test-suites/src/test.rs)는 공통 테스트 환경을 구성하고 각 모듈을 연결함
아래 명령은 저장소 루트에서 WASM을 빌드한 뒤 선택한 모듈만 실행함

| 구분 | 실행 명령 | 테스트 파일 | 검증 범위 |
| --- | --- | --- | --- |
| 마켓 생성 | `make test-market-creation` | [market_creation.rs](../test-suites/src/market_pricing/market_creation.rs) | 금리·만기·LTV 조건, 마켓 등록 및 정책 고정 |
| 포지션 개설 | `make test-opening` | [opening.rs](../test-suites/src/repo_router/opening.rs) | 최초·추가 차입, 배치 개설, 실패 시 복원 |
| 상환 | `make test-repayment` | [repayment.rs](../test-suites/src/market_pricing/repayment.rs) | 만기 채무, 전액 상환, 담보 해제, 수수료 정산 |
| 권한 | `make test-permissions` | [permissions.rs](../test-suites/src/repo_router/permissions.rs) · [eligibility.rs](../test-suites/src/repo_router/eligibility.rs) · [exits.rs](../test-suites/src/repo_router/exits.rs) | 서명, 대리인, 개설 중지, 대여자 현금 SAC 및 차입자 담보 SAC·KYC/KYB 승인 철회 |
| 공유 볼트 | `make test-shared-vault` | [shared_vault.rs](../test-suites/src/vault_connector/shared_vault.rs) | 인출 조건, 마켓별 할당, 서로 다른 대여자 간 상환 독립성 |
| 가격 계산 | `make test-pricing` | [pricing.rs](../test-suites/src/market_pricing/pricing.rs) | 가격 환산, 외부 피드 오류, NAV 정책, 이자 반올림 |

여러 그룹을 함께 실행하면 WASM 빌드를 한 번만 수행함

```sh
make test-opening test-repayment test-shared-vault

# 이미 빌드된 WASM으로 서로 다른 대여자의 공유 볼트 사례만 실행
cargo test -p radius-integration-tests --locked --offline -- --exact test::vault_connector::shared_vault::distinct_lenders_repay_only_a
```

기존 `make test-auth`는 서명과 권한 거절 사례를 선별해 실행함
`make test-wasm`은 세 디렉터리의 `wasm_scenarios.rs`만 실행하며, 외부 피드와 가격 비교 등 별도 모듈까지 한 번에 실행하려면 `make test-integration`을 사용함

테스트 수·WASM 해시·소스 해시는 [검증 JSON](../out/protocol-verification/protocol-validation.json)을 기준으로 확인합니다. HTML 재생성만으로 테스트가 재실행되지는 않습니다. 계약을 변경했다면 다시 빌드·검증해야 합니다. 롤백 검증은 업무 잔액·지분·채권·포지션·배정을 대상으로 하며 TTL·실행 비용 자체의 동일성을 뜻하지 않습니다.

## Testnet 도구

브라우저 화면은 [repo-market-sandbox](https://github.com/radiusxyz/repo-market-sandbox)에서 `start --frontend`로 [repo-market-frontend](https://github.com/radiusxyz/repo-market-frontend)를 실행함. 이 저장소의 `scripts/console/`은 Node.js CLI와 검증 코드를 제공함

- 공유 앱과 통합 검증은 [서로 다른 주소록](../config/README.md)을 사용함
- `npm run testnet:status`는 서명 없이 원장과 두 주소록, 가격 및 예시 계정 자격을 대조함
- 신규 통합 마켓에서 `IntegrationPrice`의 WTGXX 가격이 NAV와 담보 환산에 함께 반영됨. `testnet:status`의 `feed`, `nav`, `aboveFloor`, `ratios`로 확인함
- `npm run testnet:test`는 네트워크 연결 없이 주소 혼용, 가격원 불일치와 자격 오류 차단을 검사함
- `node scripts/console/testnet-flows.mjs`는 통합 환경에서 만기·환매와 동결·복구 거래를 실행함
  - `RADIUS_INTEGRATION_KEYS_DIR`에 전용 `issuer`·`lender`·`borrower` 키 파일이 있는 비공개 디렉터리를 지정함
  - 모의 USDC 10개와 WTGXX 10개, 차입자 이자 지급용 현금, 유효한 승인 및 1 USD 가격이 필요함
  - 거래와 실행 상태를 `out/testnet-integration/flows`에 기록함. 같은 지갑과 볼트로 다른 작업을 동시에 실행하지 않음
- 독립 CLI는 별도 배포가 필요한 경우에만 `npm run console:bootstrap`으로 준비함. 과거 독립 실행기의 재개 옵션은 `node scripts/console/testnet-flows.mjs --standalone-console`임

## 가격 피드 지원 확인

### Testnet USDC/USD

```bash
node scripts/check_repo_feeds.mjs --network testnet --pair USDC/USD --max-age 86400
```

- [Chainlink Stellar Testnet](https://docs.chain.link/data-feeds/price-feeds/addresses?network=stellar&networkType=testnet)의 USDC/USD만 조회함. Reflector 교차 검증과 자동 대체는 사용하지 않음
- [프록시](https://docs.chain.link/data-feeds/stellar)에서 통화쌍과 소수점 18자리를 확인한 뒤 `latest_round`를 조회함. `price_usd`는 달러 단위 문자열임
- `--max-age`는 조회 시 허용하는 최대 경과 시간(초)임. 예시의 86,400초는 점검용이며 마켓 정책을 변경하지 않음
- 조회 오류·라운드 누락은 종료 코드 1, 유효기간 초과 등 가격 검증 실패는 2로 종료함. 결과 파일은 `out/oracles/usdc-usd-feed-health.testnet.json`임
- 이 명령은 서명이나 거래 제출 없이 동작하며 배포된 마켓의 고정 평가 방식에 영향을 주지 않음

### WTGXX·USDM1

기본 담보 가치는 FixedPriceAdapter가 SAC 1:1(소수점 보정) 또는 직하위 LendingVault의 지분 환산으로 평가합니다. 신규 예치·mint와 매 차입(추가 포함)에는 별도 PriceFeedAdapter의 온체인 NAV·최신성·floor 검사를 적용합니다. 운영용 피드 주소·지원 자산 매핑은 별도 확정이 필요합니다. 기존 `price_adapter`는 기본 경로와 분리한 회귀 대상입니다.

`node scripts/check_repo_feeds.mjs --network mainnet --max-age 86400`은 WTGXX·USDM1 SAC를 SEP-40 피드에서 읽기 전용으로 확인합니다. Reflector는 `--provider reflector --dataset stellar_dex`로 선택합니다. 미지원·누락은 종료 코드 2이며 자동 고정가 대체는 없습니다. 조회 결과는 `out/oracles/`에서 확인합니다.

## 운영 자동화와 Keeper

[Rust Keeper 실행 안내](../crates/keepers/README.md) · [TTL 설정과 복원 절차](../crates/keepers/examples/README.md)

- `radius-keepers storage`는 지정한 RPC에서 코드·인스턴스·영구 키의 TTL을 검사함
- `radius-keepers fee`와 `radius-keepers liquidation`은 Standalone 마켓의 보류 수수료와 청산 가능 포지션을 확인함
- 세 작업 모두 조회 전용이 기본임. `--execute`로 거래 제출을 허용하며 `--watch 60`으로 60초 간격의 반복 실행을 설정함
- `make test-keepers`로 Rust 단위 테스트와 마켓 WASM 통합 테스트를 실행함

[현재 구현·호출 흐름](../docs/protocol-implementation.ko.html) · [과거 Notion 사용 설명서](https://app.notion.com/p/40f0727039a6812395fce0d9957973fb)

## Stellar Testnet assets

- `config/testnet-wisdomtree.json`에서 Circle USDC와 프런트엔드의 USDM1을 현금 자산으로, WisdomTree Sandbox WTGXX를 담보로 사용함
- 이 배포를 프론트에서 조회하려면 `out/wtgxx-sandbox-kyc/deployment/state.json` 경로를 frontend의 `STELLAR_TESTNET_STATE_PATH`로 지정함
- 프런트엔드의 `STELLAR_TESTNET_USDM1_ISSUER`를 자산 프로필의 `usdm1.issuer`와 일치시킴
- 배포 명령은 기존 KYC 배포를 보유한 환경에서만 사용함. 신규 환경은 검증할 Testnet 주소록을 먼저 준비함

```bash
# 활성 주소록과 Testnet 정책을 조회함
node scripts/console/testnet-assets.mjs check

# RCASH 기반 KYC 배포를 전환할 때만 사용함
node scripts/console/testnet-assets.mjs plan
node scripts/console/testnet-assets.mjs apply
```

- `plan`은 Testnet 네트워크, 코드별 발행자와 SAC, 기존 PermissionAdapter의 updater, 기존 WASM 해시와 생성자 인자를 검사함
- `apply`는 `out/console/keys.json`의 issuer로 서명함. 기존 Testnet WASM이 원장에 남아 있어야 함. 사용자 지갑의 신뢰선, KYC 기록, 잔액은 변경하지 않음
- 기존 PermissionAdapter를 유지하고 새 MarketFactory, MarketRegistry, ParticipantRegistry, RepoRouter, CollateralVaultFactory, ProtocolConfig, FixedPriceAdapter를 배포함
- 최소 원금은 각 0.1, 이자 기준은 ACT/360, 최대 기간은 365일, 최대 APR은 100%, 깊이별 LTV 상한은 92%, 91%, 90%임
- 기존 주소록은 `out/testnet-assets/previous-state.json`에 보관함. 진행 내역은 `out/testnet-assets/state.json`에 기록하고 검증 후에만 활성 주소록을 교체함
- 중단 후 같은 명령으로 재개할 수 있음. 미확정 거래는 해시로 재조회함. 이미 전환된 주소록에서는 재배포 없이 검증함
- `assetPoliciesVerified`는 자산 등록과 정책 검증 결과임. 실제 시장 개설에는 유효한 WTGXX NAV 정책과 참여자별 자격이 필요함. 이 명령은 NAV를 임의 설정하거나 `ready`를 활성화하지 않음

### Testnet 지갑 승인 조회

프런트엔드와 같은 형식의 `STELLAR_TESTNET_ACCOUNTS` 환경 변수에 공개 주소를 설정한 뒤 실행함

```bash
# STELLAR_TESTNET_ACCOUNTS 예시 형식 [{"role":"alice","address":"G..."}]
node scripts/console/check-wallets.mjs
```

- USDC, USDM1, WTGXX의 잔액, 신뢰선과 발행자 승인을 읽기 전용으로 조회함
- `Approved`는 Horizon과 SAC에서 확인한 온체인 보유 승인 상태임. WisdomTree 포털 내부 승인 상태는 별도임
- `KYC`, `Eligible`, `CanEnter`는 위 Testnet 주소록과 Radius 컨트랙트가 필요함. 조회할 수 없는 값은 `?`로 표시함
