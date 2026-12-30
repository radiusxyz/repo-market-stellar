# 마켓 조회와 만기 정산 검증 · [#84](https://github.com/radiusxyz/repo-market-stellar/issues/84)

2026-12-30 · v0.0.3 · 모의 USDC / WTGXX

**마감은 차입 가능 여부를 바꾸고, 만기는 상환을 허용함. 미상환 채무와 담보 잠금은 실제 정산에 성공해야 해제됨**

| 대상 | 기준 | 확인한 범위 |
| --- | --- | --- |
| 로컬 WASM | 컨트랙트 `d51071e`에서 최초 검증, `7dfa191`에서 재검증 · [통합 테스트](query_parity.rs) | 독립된 SDK 원장에 7자리 SAC 두 개를 등록함. 승인·서명은 테스트 환경을 사용함. 마감과 만기의 초 단위 경계, 청산 가능 시각을 넘긴 연체 후 정산을 검증함 |
| Frontend | [8182603](https://github.com/radiusxyz/repo-market-frontend-stellar/commit/8182603f994291b1e0e84ccb168fff0865f6f8a9) | 실제 목록 필터와 견적 함수, Chromium에서 기존 Testnet 마켓 두 개의 상세 화면을 확인함 |
| 공개 Testnet | [#79의 57d6f7b 배포와 서명 거래](borrow_window.md) | 기존 A·B의 만기 후 상태를 읽기 전용으로 재조회함. 신규 서명 거래와 실제 발행사 검증은 제외함 |

## 조회 순서

1. `MarketRegistry.market_count`와 `markets_slice`로 등록 목록을 읽고 `record(market)`에서 Factory, 공유 엔진, LendingVault를 확인함. 마감된 마켓도 등록 목록에 남음
2. 엔진의 `config(market)`에서 `params.collateral_market`, `depth`, `params.maturity`, `borrow_closes_at`을 조회함. 마켓 ID는 공유 엔진 호출의 첫 인자임
3. 지갑과 담보 자산으로 `CollateralVaultFactory.vault_address`와 `vault_of`를 대조함. 실제 잠금량은 해당 볼트의 `allocation(market)`에서 읽음
4. `borrower`는 지정된 계정 또는 최초 차입자임. 상환 뒤에도 남을 수 있음. 활성 포지션은 `position(market, holder)`, 현재 발생 채무는 `debtOf`, 약정 P2는 `position.due`에서 확인함
5. `isMatured`와 포지션 존재 여부를 함께 확인함. 포지션이 없을 때 미개설·상환·청산 이력을 구분하려면 거래 또는 이벤트도 대조함. 조회 오류를 0으로 간주하지 않음

| 표시 | 깊이 | 하위 마켓 | 맡기는 자산 | 차입 LTV |
| --- | ---: | --- | --- | ---: |
| A | 1 | 없음 | WTGXX 역할의 SAC | 92% |
| B | 2 | A | A의 LendingVault 지분 | 88% |
| C | 3 | B | B의 LendingVault 지분 | 84% |

위 표는 로컬 검증 예시임. 동일한 엔진을 사용하는 세 마켓에서 Registry의 하위 마켓 ID·지분 출처·깊이와 엔진 설정을 대조함. 4%p 간격은 테스트 입력값임

## 공개 목록과 차입 실행

[Frontend 공개 제안 필터](https://github.com/radiusxyz/repo-market-frontend-stellar/blob/8182603f994291b1e0e84ccb168fff0865f6f8a9/src/features/markets/all-markets.ts)는 지정 차입자와 최초 차입자가 없고, 원장 시각이 마감·만기보다 이르며, 사용 가능한 현금이 양수이고 최소 채무 이상일 때만 참임. 사용자별 자격·가격·담보 한도·최소 최초 차입액은 실행 시 다시 검사함

| 조건 | 공개 제안 | 동일 조건의 실행 결과 |
| --- | --- | --- |
| 미지정, 마감 1초 전 | 표시 | 최초 차입 성공 |
| 미지정, 마감 정각 및 1초 후 | 제외 | 최초 차입 거절, `BorrowWindowClosed` (132) |
| 차입자가 정해짐, 마감 전 | 제외 | 기존 차입자는 같은 볼트에서 추가 차입 성공 |
| 기존 차입자, 마감 정각 | 제외 | 추가 차입 거절 (132), 채무·잔액 유지 |
| 마감부터 만기 직전 | 제외 | 담보 보충 가능, 조기 상환 거절 (123) |
| 만기 이후 | 제외 | 차입 거절 (105), 미상환 포지션 전액 상환 가능 |

- 8회 조회한 원장 시각·마감·만기·현금·최소 채무·차입자 지정 여부를 Frontend의 `isOpenOffer`에 전달해 결과가 모두 일치함을 확인함
- [견적 계산](https://github.com/radiusxyz/repo-market-frontend-stellar/blob/8182603f994291b1e0e84ccb168fff0865f6f8a9/src/features/borrow/interest.ts)과 WASM에서 연 12%, ACT/360, 30일간 800 USDC의 최초 P2는 808임. 15일 뒤 100을 추가 차입하면 현재 채무는 904, 합산 P2는 908.5임. 실제 P2는 각 차입이 실행된 원장 시각에 따라 결정됨
- 두 차입 모두 예측 주소와 배포 주소가 일치하고 같은 담보 볼트에 1,000 WTGXX가 잠김. 추가 차입 시 호출자가 임의 볼트 주소를 전달할 수 없음

## 정상 상환과 만기 미상환

추가 차입 견적 사례와 독립적으로 각각 800 USDC를 차입함. 프로토콜 수수료는 0이고 현금·담보는 소수 7자리, 대여 지분은 13자리임. 금액은 사람이 읽는 토큰 단위로 표시함

| 단계 | 대여 볼트 현금 | 미상환 P2 | 담보 볼트 잔액 | 잠금량 | 대여 지분 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 대여자 예치 | 1,000 | 0 | 0 | 0 | 1,000 |
| 최초 차입 | 200 | 808 | 1,000 | 1,000 | 1,000 |
| 만기 정각, 납부 전 | 200 | 808 | 1,000 | 1,000 | 1,000 |
| 지연 사례만 · 만기 2일 1초 후 | 200 | 808 | 1,000 | 1,000 | 1,000 |
| 제3자 전액 상환 | 1,008 | 0 | 1,000 | 0 | 1,000 |
| 담보 인출 | 1,008 | 0 | 0 | 0 | 1,000 |
| 최종 환매 | 0 | 0 | 0 | 0 | 0 |

- 정상 사례는 만기 정각, 지연 사례는 만기 2일 1초 후에 제3자가 808을 납부함. 두 경우 모두 차입자는 담보 1,000을 회수하고 대여자는 1,008을 수령함
- 만기 1초 후, 유예 종료 1초 전·정각, 공개 청산 개시 1초 후까지 채무·할당·현금·지분이 유지됨. 이 기간에 담보 인출과 전 지분 환매는 거절됨
- 유예 종료 전에는 청산 견적을 거절함 (113). 대여자가 만기 하루 뒤부터 만기 미상환 사유로 견적을 조회해도 자산은 이동하지 않음. 청산 실행 전에 상환했기 때문에 지연 상환이 가능했음
- 두 경로 모두 중복 상환은 `NoDebt` (124)로 거절됨

## 배포와 호환성

- [생성 요청 12개 필드](../../../contracts/market_factory/README.md#차입-마감-계산)에는 `borrow_window`를 포함함. 기초 마켓은 양수, 재담보는 0을 넣어 하위 기간을 상속함. `borrow_closes_at`은 생성 시 계산하는 조회값임
- [배포 스크립트](../../../scripts/deploy_steps.sh) 순서는 SAC 준비 → WASM 업로드와 주소 계산 → MarketRegistry·ProtocolConfig → PermissionAdapter·ParticipantRegistry → RepoRouter·CollateralVaultFactory → IntegrationPrice·PriceFeedAdapter·PriceAdapter·NavOracle → MarketFactory → 정책 설정과 Factory 등록임
- [Sandbox 주소록 14개 및 해시](https://github.com/radiusxyz/repo-market-sandbox-stellar/blob/9a992c93965218bf0f11d79686143c0b97722b0f/deployments/stellar-testnet.json)와 [A·B ID, 공유 엔진 및 각 볼트 주소](borrow_window.md#배포와-앱-연결)는 #79 기준임
- #84에서는 테스트와 문서만 추가하므로 기존 #79 배포로 마감·만기 조회를 재현할 수 있음. #79 이전 배포에 마감 필드가 없으면 기존 만기를 적용함
- #130은 수수료 수령자 검사, 이벤트의 마켓 ID 토픽, 내부 장부 필드를 변경함. #79 주소록의 해시와 최신 빌드가 다름. [#130 배포](https://horizon-testnet.stellar.org/transactions/cad751fb8a02a25cc6b80648ad838ff37103918d6b3502679731464b037678f2)와 [#82 배포](https://horizon-testnet.stellar.org/transactions/fd4c3c253034dfec13acd3cc225cb6ed27cffc503aec9c68a5c589859092e1f7) 후에도 기존 A·B의 기록은 #79 주소록의 원래 엔진에서 조회함

### 기존 Testnet 조회 결과

원장 6,519,233에서 조회하고 6,520,280에서 같은 상태를 재확인함. Frontend 상세 화면에서도 2026년 12월 30일 한국 시간의 마감과 만기, 현금·미상환액을 확인함

| 마켓 | 마감 | 만기 | 현금 / 미상환액 | 구분 근거 |
| --- | --- | --- | --- | --- |
| A | 16:52:17 | 17:03:22 | 0 / 0 USDC | 최초 차입자 기록 유지, 포지션 없음, 채무·할당·지분 0 및 [상환 거래](https://horizon-testnet.stellar.org/transactions/27cb2fcab303c327f8254dfea88554eac61ccb917cc97105d29dda030e3a7cf4) 확인 |
| B | 16:52:37 | 17:03:22 | 0 / 0 USDC | A 지분을 담보로 지정한 깊이 2 마켓, 차입자 미지정, 기존 검증에서 생성만 실행함 |

## 검사 결과

- #82 반영 후 `7dfa191`에서 #84 테스트 5건을 다시 실행해 모두 통과함. [Frontend 1fa4783](https://github.com/radiusxyz/repo-market-frontend-stellar/commit/1fa4783df62cc7016bda33b69962728d6c25ea9c)과 공개 제안 조회 8건, 최초·추가 차입 P2와 발생 채무를 대조해 일치를 확인함

### 최초 검증 기록

- `make protocol-test` 425건 통과, 실패·무시 0건. 통합 테스트 245건에 이번 5건이 포함됨
- Frontend `npm test` 70개 파일 463건 통과. 별도 대조에서 공개 제안 8회와 최초·추가 차입 견적이 일치함
- Rust 포맷 검사 및 통합 테스트 패키지의 Clippy 경고 검사 통과

## 재현

저장소 루트에서 실행함. 최초 명령은 테스트에 필요한 WASM도 빌드함

```sh
make protocol-test
cargo test --locked --offline -p radius-integration-tests --lib market_pricing::query_parity -- --nocapture
```

기존 `scripts/console`은 제거됐으므로 별도 Frontend 저장소에서 `npm test`를 실행함. 위 Rust 테스트가 출력한 `offer` 행의 필드를 같은 시각의 `isOpenOffer`에 전달해 비교함. 공개 Testnet 재조회는 해당 배포본과 네트워크 상태에 의존함
