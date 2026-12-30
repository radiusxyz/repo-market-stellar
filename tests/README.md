# Rust 통합 테스트

각 디렉터리의 README에서 완료 기준 번호, 대표 테스트 함수, 검증 결과의 범위를 대조할 수 있음
둘 이상의 계약을 거치는 테스트는 주된 검증 대상에 한 번만 배치하고 다른 영역에서는 링크로 연결함

| 산출물 | 저장소 루트 실행 명령 | 세부 실행 명령 |
| --- | --- | --- |
| [Vault Connector](src/vault_connector/) | `make test-vault-connector` | `make test-shared-vault` |
| [RepoRouter와 참여 자격](src/repo_router/) | `make test-repo-router` | `make test-opening`, `make test-permissions` |
| [공유 엔진과 ID별 권한](src/singleton.rs) | `make test-integration` | `cargo test --locked -p radius-integration-tests test::singleton::` |
| [마켓별 수명·복원](src/ttl.rs) | `make test-integration` | `cargo test --locked -p radius-integration-tests test::ttl::` |
| [마켓과 가격 책정](src/market_pricing/) | `make test-market-pricing` | `make test-market-creation`, `make test-pricing`, `make test-repayment` |

- `make test-integration`은 WASM을 빌드한 뒤 전체 통합 테스트를 실행함
- `make test-wasm`은 각 디렉터리의 `wasm_scenarios.rs`만 실행함
- `make test-vault-checklist`는 Vault Connector 통합 테스트와 담보 볼트·팩토리 단위 테스트를 함께 실행함
- `make test-unit`은 계약별 단위 테스트와 공통 계산 테스트를 실행함
- [test.rs](src/test.rs)에서 공통 원장과 계정을 준비하고 [snapshot.rs](src/snapshot.rs)에서 실패 전후의 자산과 포지션을 비교함
- 로컬 SDK에서 승인과 원장 시각을 구성하므로 실제 지갑 서명이나 공개 Testnet 연동은 별도 검증이 필요함

## Testnet과 공유하는 검증

| 검증 범위 | Rust 테스트 | 실행 방법 |
| --- | --- | --- |
| 참여 자격·개설 승인·최초 및 추가 차입 이벤트 | [repo_router](src/repo_router/) | `make test-repo-router` |
| NAV·가격 환산·만기 경계·수수료·환매 | [market_pricing](src/market_pricing/) | `make test-market-pricing` |
| 볼트 승인 철회와 복원·할당·클로백 | [vault_connector](src/vault_connector/) | `make test-vault-connector` |
| 코드 교체 권한과 WASM 진입점 | [upgrades.rs](src/upgrades.rs) | `make test-integration` |
| WASM 생성자와 공개 함수의 인자 순서 | [testnet/abi.rs](src/testnet/abi.rs) | `make test-deployment` |
| 발행자별 Testnet SAC 주소 검증 및 불일치 거절 | [testnet/mod.rs](src/testnet/mod.rs) | `make test-deployment` |

- 테스트 발행자 3개로 SAC 주소를 계산해 배포 스크립트의 사전 검사와 대조함. 실제 Sandbox 외부 자산 주소록은 `cargo run --locked --bin wallet-check -- --check-assets`로 검증함
- 두 배포 검사는 `make test`와 `make test-integration`에도 포함됨. 공개 원장에 연결하지 않음
- [지갑 조회](src/wallet_check/)는 이 패키지의 `wallet-check` 바이너리로 실행함
- `cargo run --locked --bin wallet-check -- "$PUBLIC_ADDRESS"`는 공개 Testnet에서 신뢰선과 SAC 승인을 대조함. 주소록이 있으면 Radius 참여 자격도 조회함
- `cargo test --locked --offline --bin wallet-check`는 지갑 조회 기능의 단위 테스트만 실행함. 공개 원장에 연결하지 않음
- 이전 콘솔의 서명 대역·초안 재사용·견적 파싱·화면용 수량 표시는 계약 테스트에서 제외함
- [TTL 통합 테스트](src/ttl.rs)에서 13자리 지분 복원 후 수수료 지급 실패 시 상환 원복, 승인 복원 후 상환·환매를 검증함. 기존 공개 Testnet의 복원 기록은 별도 사례임

## 테스트 하나만 실행하기

저장소 루트에서 `make protocol-build`로 WASM을 준비한 뒤 실행함
다른 사례는 첫 명령의 목록에서 함수 경로를 찾아 두 번째 명령의 `--exact` 뒤에 지정함

```sh
cargo test -p radius-integration-tests --locked --offline -- --list
cargo test -p radius-integration-tests --locked --offline -- --exact test::vault_connector::shared_vault::distinct_lenders_repay_only_a
```
