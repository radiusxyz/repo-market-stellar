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
| [build_protocol.sh](build_protocol.sh) | `make build`로 프로토콜 14종을 빌드함. 고정 환산 회귀 테스트용 `fixed_price_adapter`를 포함함 |
| [stellar_cli.sh](stellar_cli.sh) | 빌드와 배포에 사용할 Stellar CLI 버전을 확인함 |
| [DEPLOY_LOCAL.sh](DEPLOY_LOCAL.sh) | Sandbox의 Standalone 배포 진입점임 |
| [DEPLOY_TESTNET.sh](DEPLOY_TESTNET.sh) | Sandbox의 Testnet 배포 진입점임 |
| [deploy_steps.sh](deploy_steps.sh) | 두 환경의 배포 대상, 초기화 순서와 중단된 거래의 재개를 관리함 |

## 거래 제출 없이 확인하기

- `make test-deployment`로 WASM을 빌드하고 함수 인자와 테스트용 발행자에 대한 SAC 주소 검사를 확인함
- `bash scripts/DEPLOY_LOCAL.sh --check`와 `bash scripts/DEPLOY_TESTNET.sh --check`로 필수 도구와 WASM 파일을 확인함. ProtocolConfig의 담보 프로필에 LLTV가 없거나 MarketFactory의 생성 요청에 LLTV가 남아 있으면 배포 전에 중단함
- 기본 배포는 프로토콜 13종과 별도 빌드하는 모의 가격 피드 `mocks/integration_price`를 사용함. `fixed_price_adapter`는 기본 배포에서 제외함

## 담보별 청산 기준

- 신규 Local·Testnet 배포에서 WTGXX 담보 프로필에 LLTV 95%와 할인율 2%를 등록함. 단계별 차입 한도는 92%·85%·78%임
- Sandbox와 Frontend는 신규 배포의 `create_market` 요청에서 `liquidation_ltv`를 제외함. 기초 마켓의 예상값은 `collateral_profile`, 재담보는 하위 마켓의 `config`에서 조회함
- 구형 요청의 추가 LLTV 필드는 WASM에서 무시되므로 클라이언트가 표시한 값과 달라질 수 있음. 생성 후 해당 마켓의 `params.liquidation_ltv`로 확정값을 확인함
- 구형 배포는 해당 버전의 호출 형식을 유지함. 새 배포에 구형 주소록이나 배포 기록을 재사용하지 않음

## NAV 가격

신규 Local·Testnet 모두 같은 WTGXX/USD 관측값과 관측 시각을 사용함. WisdomTree 외부 자산 모드도 모의 가격을 사용함

```text
IntegrationPrice.set_price()
  ├─ PriceFeedAdapter → NavOracle → 대여 예치·지분 발행·차입 NAV 범위 검사
  └─ PriceAdapter → RepoMarket → 담보 평가·LLTV 비교·청산 견적과 정산
```

- 담보 평가액은 WTGXX 수량 × WTGXX/USD ÷ 현금 자산/USD로 계산함. 모의 USDC와 USDM1은 각각 1 USD에서 시작함
- NAV가 0.95~1.02 USD를 벗어나면 신규 진입을 거절함. 평가에는 WTGXX 0.80~1.02 USD, USDC·USDM1 각각 0.98~1.02 USD를 적용함. 청산은 별도 LLTV 조건을 충족한 뒤 Router로 실행해야 함
- 초기값은 1 USD임. 자산별로 초기 설정이나 마지막 갱신 후 259,200초까지 유효함. 이후 두 어댑터가 모두 오래된 가격을 거절함
- NAV 만료 시 신규 진입이 차단됨. 현금 가격만 만료되면 해당 현금으로 평가하는 차입과 가격 의존 청산이 차단됨. 만기 상환과 지분 환매는 가격 갱신 없이 가능함
- 신규 모의 배포에서 `state.json`의 `contracts.integration_price` 주소를 사용함. 피드 관리자 서명으로 자산별 관측값을 갱신함. 다른 자산의 시각은 유지됨

```sh
stellar contract invoke --network testnet --source "$ADMIN" --id "$FEED" -- set_price --price 10000000
stellar contract invoke --network testnet --source "$ADMIN" --id "$FEED" -- set_cash_price --code USDC --price 10000000
stellar contract invoke --network testnet --source "$ADMIN" --id "$FEED" -- set_cash_price --code USDM1 --price 10000000
```

- 기존 마켓은 생성 시 지정한 어댑터를 유지함. 고정가 마켓에 이 설정을 소급 적용하지 않음
- Local은 기존 고정가 주소록과 새 배포의 주소 목록이 달라 새 Standalone 원장이 필요함. Testnet은 빌드 해시가 달라 새 주소로 배포됨
- NavOracle의 활성 소스를 바꿀 때는 PriceAdapter가 참조하는 피드도 확인해야 함. PriceAdapter의 피드 주소는 생성 시 고정됨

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
