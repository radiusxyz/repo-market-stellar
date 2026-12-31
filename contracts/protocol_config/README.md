# ProtocolConfig

관리자 승인으로 공통·자산별 정책을 저장합니다. MarketFactory가 시장 생성 시 조회하고 MarketConfig에 값을 고정합니다.

- 공통: `max_term`(초), `max_apr`(bps), `fee_bps`, `fee_recipient`, `max_rehypothecation_depth`(1~3), `min_grace_period`·`max_grace_period`(초), `lender_priority_period`(초), 설정 `revision`
- 대출 SAC별: `min_debt`(토큰 최소 단위), `day_count_basis`(360 또는 365: ACT/365 Fixed)
- 기초 담보 SAC별: `CollateralProfile { collateral_vault_factory, price_adapter, participants, liquidation_ltv, liquidation_discount_bps }`. 할인은 1~1,500bps
- 기초 담보·깊이별: `borrow_ltv` 상한(bps). 운영값은 관리자가 명시적으로 등록합니다.
- 기초 담보별: `NavPolicy { adapter, floor, ceiling }`. 온체인 NAV 어댑터 주소와 USD 7자리 범위를 저장함. 등록 시 `0 < floor < ceiling`을 요구함

## 배포 연결

1. ProtocolConfig를 관리자와 최대 깊이로 배포합니다.
2. 실제 SAC, PriceAdapter, ParticipantRegistry, CollateralVaultFactory 주소를 등록합니다.
3. 현금 정책과 깊이별 LTV를 등록합니다. PriceAdapter와 같은 SEP-40 USD 피드에 PriceFeedAdapter를 연결하고 NavOracle을 배포한 뒤 `set_nav_policy`로 등록합니다.
4. MarketFactory 생성자에 ProtocolConfig 주소를 전달합니다. 기존 `adapter`, `max_depth` 인자는 제거했습니다.
5. `create_market(MarketParams)`가 Config를 조회해 Market과 LendingVault를 배포합니다.

마켓 생성 시 `MarketParams`에 다음 11개 필드를 지정함

- `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `borrow_ltv`, `min_first_draw_bps`, `borrow_window`, `grace_period`
- [차입 기간과 상속 규칙](../market_factory/README.md#차입-마감-계산)은 마켓 생성 시 고정함
- `MarketRequest`는 Rust 타입 별칭임

선택한 borrow_ltv는 Config 상한 이하이어야 합니다. min_first_draw_bps는 1~10,000으로, 지급 직전 현금 대비 첫 차입 원금 하한을 올림 계산합니다. 어댑터·일수 기준은 Config에서 조회하여 내부 MarketTerms에 결합합니다. API가 변경되었으므로 기존 배포 주소를 그대로 업그레이드하는 방식은 지원하지 않습니다.

Factory의 기초 담보 등록 목록도 유지합니다. Profile의 Registry·VaultFactory는 현재 Factory에 연결된 주소와 같아야 합니다. PriceAdapter의 자산별 피드 매핑은 생성자에서 설정하며, 가격 평가는 실제 대출 시 수행합니다. 생성 중 quote 호출은 Adapter가 Factory를 다시 조회하므로 사용하지 않습니다.

설정 변경·삭제는 이후 시장 생성에 적용됩니다. 이미 생성된 시장의 어댑터·LTV·최소 채무 등은 변경되지 않습니다. 정책 revision도 배포 주소 계산에 포함하므로 설정 변경 뒤 같은 요청으로 별도 시장을 생성할 수 있습니다.

기초 시장은 NAV 정책이 없으면 생성할 수 없습니다. 재담보 시장은 하위 LendingVault의 NAV 정책을 상속합니다. 예치·mint와 첫 차입·추가 차입 시 모든 단계에서 가격 유효성·최신성·상하한을 검사하고, 실패하면 해당 진입을 거부합니다. 상환·인출·환매에는 이 NAV 검사를 적용하지 않습니다. 담보 평가용 FixedPriceAdapter는 별도로 유지합니다. 실제 운영 피드 주소와 지원 자산 매핑은 아직 확정하지 않았습니다.

## 현재 적용 범위

- `min_debt`: 첫 차입 원금 하한을 검사합니다. 추가 차입에는 재적용하지 않습니다. 별도 최소 지급 원금 `min_principal`은 제거했습니다.
- 상환은 만기 이후 전액 상환만 지원합니다. min_debt는 첫 차입 원금에 적용하며 부분 상환·부분 청산은 지원하지 않습니다.
- 수수료 정책은 마켓 생성 시 고정됩니다. 상환 시 Market이 이자 수수료를 계산하고 LendingVault가 수령자에게 즉시 전송합니다.
- 최대 깊이는 기존 구현 한도인 3까지 지원합니다.
- instance·persistent 접근 시 TTL을 연장합니다. `keep_alive(asset)`와 별도 운영 저장소의 Storage Keeper로 미사용 정책도 관리할 수 있습니다. 실제 배포 목록과 주기 실행 설정은 별도입니다.

## 수수료 지급과 장애 대응

| 적용 시점 | 검사와 상태 변화 |
|---|---|
| 현금 등록 | 최대 16개 현금 SAC를 등록함. 기본 수령자가 있으면 새 자산에 대한 수령 자격을 검사함 |
| 관리자 `set_fee(fee_bps, recipient)` | 0~10,000 bps를 허용하며 양수이면 주소가 필수임. 주소 지정 전 현금 자산을 등록함. 등록된 모든 현금의 SAC 승인을 확인하고 해당 발행자 주소는 거절함 |
| 마켓 생성 | 양수 요율이면 Factory가 해당 자산의 수령 자격과 발행자 여부를 다시 검사함. 마켓 ID별로 요율과 수령 주소를 함께 고정함 |
| 이후 설정 변경 | 변경 후 생성한 마켓에만 적용함. `set_fee(0, None)`은 신규 마켓의 기본 요율을 0으로 설정하고 기본 수령 주소를 비움 |
| 상환·청산 | 수수료가 양수이면 LendingVault가 약정한 주소로 지급함. 지급 실패 시 거래 전체를 취소함 |

1. 마켓의 `config().protocol_policy`에서 수령자와 요율을 확인함. G 주소는 [지갑 조회 도구](../../tests/src/wallet_check/README.md)로 신뢰선 잔여 한도를 점검함. C 주소는 SAC 승인과 실제 정산 시뮬레이션을 확인함
2. 지급 실패 시 마켓 ID, 거래 해시, 원장 번호, 수수료, 채무와 담보 잠금 상태를 기록하고 운영 담당자에게 알림
3. 원래 수령자의 신뢰선, 발행자 승인 또는 잔여 한도를 복원함. 복원이 불가능하면 해당 마켓의 양수 수수료 정산이 계속 차단되므로 관리자와 발행자에게 이관함. 신규 마켓의 기본값을 바꿔도 기존 마켓의 지급처는 유지됨
4. 원래 거래의 실패를 확인한 뒤 상환·청산을 다시 시뮬레이션하고 서명해 제출함. 성공 시 `FeePaid`와 지급액, 채무, 잠금 해제, 환매액을 대조함

[WASM 회귀 테스트](../../tests/src/market_pricing/fee_recipient.rs)에서 모의 USDC·USDM1의 수령 승인, 발행자 거절, 기존 약정 유지와 정산 재시도를 검증함

## 테스트

```sh
# 관리자 권한·자산 정책·오류·정책 삭제·수수료 설정·TTL: 단위 테스트
make test-protocol-config

# 최신 WASM 빌드 후 Config와 Factory 배포·TTL 연동
make protocol-build
CARGO_TARGET_DIR=target cargo test --manifest-path tests/Cargo.toml --locked --offline protocol_config_

# 전체 회귀 검증과 보고서 갱신
make protocol-test
```

테스트에는 한국어로 검증 목적과 기대 결과를 설명했습니다. Soroban 테스트 환경 실행 검증이며 Testnet/Mainnet 배포 검증은 아닙니다.

## 최대 만기 기간

- [#80](https://github.com/radiusxyz/repo-market-stellar/issues/80)에서 장기 약정의 허용 범위를 관리할 수 있도록 `max_term`을 유지하기로 결정함
- 관리자만 `set_max_term(seconds)`로 양수인 상한을 정함. 초기값 0은 미설정 상태이며 [배포 스크립트](../../scripts/deploy_steps.sh)는 31,536,000초(365일)로 설정함
- 대여자가 기초 마켓의 만기 시각을 선택함. 재담보 마켓은 하위 마켓의 만기와 일치해야 함
- `MarketFactory`는 생성 원장 시각을 기준으로 `0 < maturity - created_at <= max_term`을 검사함. 유예 기간을 제외하고 차입할 수 있는 시간도 남아 있어야 함
- 상한을 낮춰도 기존 마켓의 만기와 상환 시점은 유지됨. 이후 새 재담보 마켓을 만들 때는 하위 마켓의 남은 기간이 변경된 상한 이내여야 함

## 담보별 청산 기준 LLTV

- 관리자가 `set_collateral(asset, profile)`로 담보별 `liquidation_ltv`와 할인율을 함께 설정함
- LLTV는 양수이며 1~3단계에 등록된 모든 차입 상한보다 커야 함. 할인율은 1~1,500bps이며 LLTV와의 합은 10,000bps 이하여야 함
- `set_borrow_ltv`로 단계별 차입 상한을 변경할 때도 LLTV 미만인지 검사함
- 성공하면 정책 버전이 증가하고 `ConfigChanged`를 발행함. 잘못된 입력은 기존 설정과 버전을 유지함
- 신규 기초 마켓은 생성 시점의 프로필을 사용함. 기존 마켓과 그 지분으로 만드는 재담보 마켓은 원래 LLTV와 할인율을 유지함
- 신규 배포에서는 `collateral_profile(asset)`로 LLTV를 조회함. 별도 상한 조회·설정 함수는 제거함. 필드가 누락된 구형 프로필은 거절함

## 청산 기한

- `set_grace_period_bounds(min, max)`: 기초 마켓이 고를 수 있는 유예 기간 범위. `600초 <= min <= max <= 30일`이어야 하며, 초기값 0에서는 기초 마켓을 만들 수 없음
- `set_lender_priority_period(period)`: 유예 종료 후 대여자만 만기 청산할 수 있는 기간. 0~30일이며 0이면 우선 기간이 없음
- 두 함수는 관리자만 호출할 수 있고 새 기초 마켓에만 적용함. 재담보 마켓은 하위 마켓 값을 상속함

## 이자 기준과 정산 단위

- 신규 Local·Testnet 배포 시 USDC와 USDM1은 ACT/365 Fixed를 사용함. 윤년에도 1년을 365일로 계산함
- 관리자는 `set_lending_asset`으로 자산별 `day_count_basis`를 365 또는 360으로 지정함. 변경 이후 생성하는 마켓에 적용하며 기존 마켓의 추가 차입도 원래 기준을 따름
- APR은 퍼센트 기준 소수 둘째 자리까지 입력함. 5.25%는 525bps로 저장함
- 각 차입 원금에 만기까지 남은 초를 곱해 합산한 뒤 이자 전체를 현금 최소 단위로 한 번 올림함. 프로토콜 수수료는 이 이자에 수수료율을 곱한 뒤 현금 최소 단위로 내림함
- 소수점 7자리 현금의 최소 단위는 0.0000001임. [9,000 USDC · 연 5.25% · 30일 예시](../../tests/src/market_pricing/README.md)에서 ACT/365의 이자 38.835616438…은 38.8356165가 됨. 수수료율을 10%로 가정하면 3.88356165에서 3.8835616을 지급함

## 최대 금리

- 대여자가 금리를 선택하면서도 과도한 금리 입력을 생성 단계에서 제한할 수 있도록 `max_apr`을 유지함
- 관리자만 `set_max_apr(bps)`로 양수인 상한을 정함. 초기값 0은 미설정 상태이며 배포 스크립트는 10,000bps(연 100%)로 설정함
- 기초·재담보 마켓 모두 대여자가 APR을 선택함. 프런트엔드에서 연 7.25%를 입력하면 생성 요청에 725bps를 전달함
- 두 상한 중 하나라도 미설정이면 신규 마켓을 만들 수 없음. 프런트엔드는 서명 전에 한도를 조회하고 Factory는 생성 시점에 `0 < apr <= max_apr`과 기간 상한을 다시 검사함
- [WASM 회귀 테스트](../../tests/src/market_pricing/market_creation.rs)에서 상한을 21일·연 6%로 낮춘 뒤에도 기존 30일·연 12% 마켓의 원금 9,000과 이자 90이 그대로 정산됨

지정 차입자가 대여자와 동일 주소이면 생성을 거부함. 여러 주소의 공통 owner 판별은 지원하지 않음
