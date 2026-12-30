# PriceAdapter

> 신규 Local·Testnet 기본 배포는 이 계약을 SEP-40 Oracle 모드로 연결함. NAV와 담보 평가는 같은 IntegrationPrice의 가격·시각·72시간 유효기간을 사용함.
> 가격에 따른 담보 평가와 가격 하락 청산은 이 계약을 연결한 [통합 테스트](../../tests/src/market_pricing/README.md)에서 검증함.
> 기존 고정가 마켓은 [FixedPriceAdapter](../fixed_price_adapter/README.md)를 유지함. 가격 만료 시 동적 평가를 고정값으로 대체하지 않음.

하나의 가격 어댑터 코드에서 **Fixed 또는 Oracle 모드**를 선택합니다.
모드·가격 정책·오라클 주소·자산 매핑은 생성자에서 고정되며 변경 API가 없습니다.
기존 FixedPriceAdapter를 대체하므로 기존 WASM과 생성자 ABI가 다릅니다.

## 생성자와 조회

`__constructor(config: AdapterConfig)`

```text
AdapterConfig { factory, mode }
mode = Fixed([FixedPrice { asset, price }, ...])
     | Oracle(OracleConfig {
         backend, network_id, feed, base, decimals, max_age,
         bindings: [FeedBinding { asset, feed_asset, min_price, max_price }, ...]
       })
```

- `Fixed`: 공통 기준 통화·정밀도의 양수 가격을 최대 16개 설정합니다. 가격 1과 1은 기존 1:1 동작입니다.
- `Oracle`: backend별 공식 인터페이스를 호출합니다. Sep40 backend는 `base()`, `decimals()`, `lastprice(asset)`를 사용합니다.
  하나의 제공자 backend에 담보·현금의 식별자를 각각 명시합니다. `Stellar(address)` 및 `Other(symbol)`를 지원합니다.
  매핑·기준 통화·정밀도는 자동 추정하지 않습니다.
- 중복 자산·빈 목록·0/음수 고정 가격·잘못된 feed 주소/메타데이터·max_age=0은 생성 시 거절합니다.
- 조회 `config()`는 현재 배포의 고정 설정을 반환합니다.

SEP-40 기준: https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0040.md
공식 제공자 계약의 Mainnet/Testnet ABI는 별도 증빙에 기록했습니다. WTGXX NAV/USDM1 피드 지원 여부는 아직 확인되지 않았습니다.
테스트의 MockFeed는 로컬 테스트 전용이며 운영용 오라클이 아닙니다.

## 평가

| 함수 | 동작 |
| --- | --- |
| quote(asset, cash, amount) | 담보 수량을 cash 최소 단위 가치로 환산, 내림 |
| amount_for_value(asset, cash, value) | 지급 가치에 대응하는 담보 수량, 내림 |

```text
현금 수량 = 담보 수량 × 담보 가격 × 10^현금 소수점
           ÷ (현금 가격 × 10^담보 소수점)
```

피드의 가격 정밀도는 공통이므로 비율에서 상쇄됩니다. 메타데이터가 배포 시 고정한
base/decimals와 달라지면 거절합니다. 토큰 소수점은 최대 18을 지원합니다.
checked U256로 곱하고 마지막에 한 번 나눕니다. 중간 계산이 U256 범위를 넘으면
최종 값이 작더라도 Arithmetic으로 거절합니다.

등록된 LendingVault 지분은 `convert_to_assets()`로 바로 아래 Vault의 현금 수량을
구한 뒤 해당 현금 자산 가격을 적용합니다. 청산 역변환은 `convert_to_shares()`로 내림합니다.
담보 체인을 재귀적으로 조회하거나 원본 담보 가격을 지분 가격으로 대신 쓰지 않습니다.

## #119 가격 범위와 만기 정산 결정

| 신규 모의 배포 | USD 범위 (양 끝 포함) | 적용 시점 |
| --- | --- | --- |
| WTGXX NAV | 0.95~1.02 | 현금 예치·지분 발행·최초 및 추가 차입 |
| WTGXX 평가 | 0.80~1.02 | 담보와 현금의 가격 비율 계산 전 |
| USDC 평가 | 0.98~1.02 | USDC를 사용하는 평가 |
| USDM1 평가 | 0.98~1.02 | USDM1을 사용하는 평가 |

- 위 값은 모의 시나리오용임. WTGXX 0.83·0.94에서 신규 진입은 막고 기존 포지션의 가격 하락을 평가함. 실제 외부 가격원을 쓰기 전에 자산별 유효 범위와 중단 시 대응 절차를 별도 검토해야 함
- 가격은 자산마다 `0 < min_price < max_price`로 설정함. `OracleConfig.decimals` 단위로 비교하므로 1.02는 7자리 피드에서 10,200,000이고 8자리에서 102,000,000임. NAV는 USD 7자리로 변환해 `floor ≤ NAV ≤ ceiling`을 적용함
- ProtocolConfig가 신규 기초 마켓의 어댑터와 NAV 정책을 지정함. 마켓별로 어댑터 주소와 NAV 정책을 고정하며 기존 마켓의 범위를 수정하는 경로는 없음. 새로운 구조체를 읽는 계약과 배포 스크립트를 함께 배포해야 함
- 환산에 쓰는 가격 하나라도 범위를 벗어나면 `PriceOutOfBounds(209)`로 거절함. 경계값 대체, 직전 가격 재사용, 고정가 전환은 하지 않음. 현금 가격 오류만으로는 NAV를 검사하는 대여 예치·지분 발행을 차단하지 않음
- 재담보의 경우 RepoMarket은 미상환 채무가 있는 하위 마켓의 건전성을 조회함. 기초 가격 오류가 2·3단계까지 전파되면 차입과 가격이 필요한 청산이 함께 원복됨
- 만기 미상환의 유예·우선 기간은 그대로 경과함. 압류량 산정에 가격이 필요할 때는 유효한 관측값이 돌아온 뒤 다시 견적을 내고 실행함. 하위 볼트의 현금으로 전액 충당할 수 있는 만기 정산과 약정액 상환은 가격 없이 가능함
- 운영 담당자가 발행사 공시와 가격원의 단위·시각·실제 가격을 대조함. 유효한 가격으로 회복되면 재시도하고 실제 가격이 계속 범위를 벗어나면 가격 의존 정산이 계속 중단됨. 관리자 강제 가격이나 우회 청산은 지원하지 않음
- 범위 내 잘못된 관측값은 탐지하지 못함. 변동성 자산과 EVM 정책은 이번 범위에서 제외함

[경계값·거래 원복·만기·재담보 테스트](../../tests/src/market_pricing/bounds.rs)

## 장애와 권한

- 미등록 매핑, None 가격, 0/음수 가격, timestamp=0, 미래 시각,
  now - timestamp > max_age, 메타데이터 변경은 모두 평가 실패입니다.
- 피드 호출 자체 실패도 전파합니다. Fixed로 자동 fallback하지 않습니다.
- quote/config는 공개 조회이며 관리자·가격 변경·모드 변경 함수가 없습니다.
- 신규 개시와 평가를 필요로 하는 마진 검사·청산은 가격 장애 시 실패합니다.
- 약정액 상환·지분 환매·자유 담보 인출에는 이 어댑터를 호출하지 않습니다.
- 현재 RepoMarket의 isMatured()와 만기 이후 전액 상환에는 가격 조회가 필요 없습니다. 별도 부도 선언과 만기 전 담보 부족 부도 정책은 사용하지 않습니다.

가격 범위를 변경하려면 새 PriceAdapter를 배포해 신규 기초 마켓에 적용함
공유 피드 제공자는 자체 업그레이드 권한을 가질 수 있으므로, 어댑터의 불변 주소가
외부 피드 코드·운영 정책의 불변성까지 보장하는 것은 아닙니다.

## 오류

InvalidConfig(200), UnsupportedPrice(201), MissingPrice(202), InvalidPrice(203),
StalePrice(204), FuturePrice(205), FeedMismatch(206), Arithmetic(207), WrongNetwork(208), PriceOutOfBounds(209).
Factory의 자산 출처 오류와 외부 피드 오류도 전파됩니다.

## 검증

```sh
make protocol-test
```

전체 WASM Fixed 경로, Oracle 모드의 실제 PriceAdapter WASM과 MockFeed,
양쪽 가격·지분 환산, 가격 오류, 장애 시 퇴장, 초기 설정 거절을 검증합니다.
[NAV 구조](../../docs/visualizations/radius-stellar-browser.html#nav)와 [가격 평가 테스트](../../tests/src/market_pricing/pricing.rs)에서 확인할 수 있음

## 공식 제공자와 두 네트워크

`OracleConfig`에 `backend`와 `network_id`가 추가되었습니다. 기존 설정 ABI와 다릅니다.
- backend: Sep40, Band, Dia, Chainlink, RedStone
- feed_asset: Stellar/Other(SEP-40), Band(Symbol), Dia(String), Chainlink(BytesN32), RedStone(String)

[제공자별 테스트](../../tests/src/market_pricing/provider_tests.rs)에서 가격 피드 호출과 오류 처리를 검증함
단일 피드 lastprice만 호출하는 구조를 제공자별 ABI로 확장했으며 기존 Fixed 모드도 유지합니다.
실제 WTGXX/USDM1 피드는 확인되지 않았습니다. 미설정 프로필은 배포 준비가 되지 않은 상태입니다.
