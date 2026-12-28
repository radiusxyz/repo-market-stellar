# 설정 파일

스크립트가 읽는 네트워크별 설정만 보관함. 파일 이름의 앞부분이 네트워크 또는 내용을 나타냄

| 파일 | 내용 | 읽는 곳 |
| --- | --- | --- |
| [testnet-integration.json](testnet-integration.json) | 통합 검증 환경의 컨트랙트 주소와 실행 코드 해시 | `scripts/testnet/` |
| [testnet-wisdomtree.json](testnet-wisdomtree.json) | Testnet의 Circle USDC, USDM1, WisdomTree Sandbox WTGXX 발행자와 SAC 주소 | `scripts/DEPLOY_TESTNET.sh`, `scripts/console/` |
| [oracles-testnet.json](oracles-testnet.json) | Testnet 가격 피드 설정 | `scripts/oracle_profiles.py`, `scripts/probe_oracles.py`, `scripts/check_repo_feeds.mjs`, `scripts/verify_protocol.py`, `scripts/render_protocol_html.py` |
| [oracles-mainnet.json](oracles-mainnet.json) | Mainnet 가격 피드 설정 | Testnet 설정과 같음 |

- Keeper 설정 예시와 운영 안내는 [crates/keepers/examples](../crates/keepers/examples/README.md)에 있음
- Testnet 실행 기록은 [docs/testnet-records](../docs/testnet-records)에 있음
- WisdomTree가 공개한 자산 주소 목록은 [docs/reference](../docs/reference)에 있음

## Stellar Testnet 배포 구조

| 환경 | 주소록 | 용도 |
| --- | --- | --- |
| 공유 앱 | [Sandbox 주소록](https://github.com/radiusxyz/repo-market-sandbox/blob/main/deployments/stellar-testnet.json) | 기존 모의 자산과 고정가 1:1 유지 |
| 통합 검증 | [testnet-integration.json](testnet-integration.json) | 만기·수수료, 자격·NAV, 담보 가격 하락과 청산에 동일한 Router·Factory 사용 |

- 주소록은 배포된 인스턴스와 실행 코드 해시를 구분함. 두 배포의 실행 코드 버전은 서로 다름
- 각 환경에서 MarketFactory가 마켓별 RepoMarket과 LendingVault를 생성함. CollateralVault는 소유자·담보별로 공유함
- 모의 발행자와 SAC가 다르므로 한 환경에서 받은 자산과 승인은 다른 환경으로 이전되지 않음
- [이전 NAV·자격 배포 기록](../docs/testnet-records/v002-mock-nav-kyc.json)은 과거 거래 대조용임. 기존 Keeper의 복원 대상도 유지함

### 현재 연결 확인

- 저장소 루트에서 `npm run testnet:status`로 공개 원장을 조회함. 키와 서명이 필요하지 않음
- 공유 주소록은 기본적으로 `../repo-market-sandbox/deployments/stellar-testnet.json`을 읽음. 다른 위치에서는 `RADIUS_SHARED_BOOK`에 원본 파일 경로를 지정함
- [실행기](../scripts/README.md#testnet-도구)는 통합 주소록과 다른 배포자 또는 이전 실행 기록이 감지되면 중단함
- `sampleAccounts`는 상태 조회용 공개 주소임. KYC와 자산별 신뢰선은 독립적으로 확인함

### 신규 마켓의 가격과 자격

| 검사 | 데이터 경로 | 변경 범위 |
| --- | --- | --- |
| 차입자 자격 | ParticipantRegistry → PermissionAdapter 및 WTGXX SAC | 차입자별 모의 승인과 보유 승인 |
| 신규 진입 하한 | NavOracle → LocalNav | NAV가 0.95 USD 미만이면 신규 진입 거절 |
| 담보 환산 | PriceAdapter → IntegrationPrice | 모의 WTGXX 가격 조정. USDC·USDM1은 각각 1 USD |

- 모의 피드는 7자리 정수로 가격을 기록함. 전용 관리자만 `set_price` 호출 가능함
- 1 USD는 `10000000`, 0.83 USD는 `8300000`임. 갱신 후 24시간을 초과하면 가격 조회가 거절됨
- 가격 변경은 같은 피드를 사용하는 모든 마켓에 적용됨. 진행 중인 다른 거래를 먼저 확인하고 시나리오 간 기준 가격을 복원함. 자동 갱신은 설정하지 않음
- 기존 마켓 A·B·C의 FixedPriceAdapter는 유지됨. 새 설정은 이후 생성하는 WTGXX 기초 마켓에 적용됨

### 2026-12-28 공개 Testnet 변경 기록

| 원장 | 작업 | 거래 해시 |
| --- | --- | --- |
| 6480040 | upload integration_price | `063841a6a36fe90ac9d2d8329fc48a946a955669194fc0a30a766a87cb21bec1` |
| 6480041 | deploy integration_price | `577ad7dd5bf46b889f6ebad3d1d0df205c4d058b32ca644d614f268f6ef8d1dd` |
| 6480042 | upload price_adapter | `095d623be4a7b80c4216499efd9bd9636a7adc31eb7cb1b68243814869a910ee` |
| 6480043 | deploy price_adapter | `fe5b5fb1758df0a5c098b378b06e8d122cdd3c3c0dd8e440c47d85937b9326a0` |
| 6480044 | set_collateral | `c72e32705f61e0e4f284e62fb25a39c4de66a7ebe9208ee9559b5d2d3b0a5d95` |

- 원장 6,480,050에서 공유 앱 13개와 통합 환경 15개의 실행 코드·SAC 연결을 확인함. 기존 마켓 3개의 미상환액은 모두 0임
- 원장 6,480,060에서 차입자를 지정하지 않은 모의 USDC 마켓 생성 시뮬레이션에 새 가격 어댑터가 포함됨. 시뮬레이션 결과는 원장에 제출하지 않음
- 예시 차입자의 WTGXX SAC 보유 승인은 유효하고 모의 KYC는 비활성임. 원장 6,480,071에서 대여자의 USDC 신뢰선은 존재하고 USDM1 신뢰선은 없음을 확인함
- 두 현금 자산의 가격을 조회했으며 신규 마켓에서의 차입·상환·청산은 이번 설정 변경에 포함하지 않음

### 배포 재현

- `make protocol-build` 후 `CARGO_TARGET_DIR="$PWD/target/protocol" stellar contract build --manifest-path mocks/integration_price/Cargo.toml --out-dir artifacts`로 모의 피드를 빌드함
- `scripts/testnet/configure.mjs`는 통합 주소록에 고정한 배포와 WASM만 허용함. 최초 구성에는 비공개 환경 변수 `STELLAR_INTEGRATION_KEY`와 Testnet XLM이 필요함
- 동일 설정으로 다시 실행하면 새 거래 없이 연결 상태만 대조함. 피드의 가격 또는 자격을 갱신하지 않음
