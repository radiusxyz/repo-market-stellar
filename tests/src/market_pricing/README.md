# 마켓과 가격 책정 검증

저장소 루트에서 `make test-market-pricing`을 실행하면 이 디렉터리의 통합 테스트를 실행함
아래 번호는 트랜치 1 체크리스트와 같음. 단위 테스트는 `make test-unit`으로 별도 실행함
차입자 고정은 [RepoRouter](../repo_router/) 테스트에서 검증함

| 번호 | 완료 기준 | 대표 테스트 | 확인 범위와 남은 작업 |
| --- | --- | --- | --- |
| 01 | 거래 쌍별 마켓과 대여 볼트 | 단위 · [`deploys_real_wasm_pair_and_registers_provenance`](../../../contracts/market_factory/src/test.rs#L158)<br>[`first_successful_borrower_is_sticky_and_failed_open_rolls_back`](../repo_router/opening.rs#L256) | 마켓과 대여 볼트가 함께 배포됨. 차입자를 미지정하면 최초 차입 성공 시 고정됨 |
| 02 | 차입 전 예상 P2와 개설 시 확정액 | [`same_maturity_one_second_apart`](usdc_p2.rs#L122), [WASM 개설 이벤트](../repo_router/opening.rs) | 개설 시각에 따른 확정액과 만기 실납부액을 대조함. 추가 차입의 예상 P2는 기존 채무를 포함한 총액임 |
| 03 | 금리·만기·차입 LTV 고정 | [`protocol_config_wasm_snapshots_policy_and_adapter_per_market`](market_creation.rs#L75)<br>[`creation_apr_limit_and_distinct_designated_borrower`](market_creation.rs#L353) | 전역 정책이 바뀌어도 기존 마켓의 설정이 유지됨 |
| 04 | 청산 조건 고정 | [`maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled`](repayment.rs#L160) | [LLTV 범위와 생성 후 조회](market_creation.rs#L585)는 검증됨. 청산 할인·유예·우선 기간의 고정과 상속은 `market_factory` 단위 테스트에서 검증함. 통지 기간 설정은 미구현 |
| 05 | ACT/360·ACT/365 이자와 수수료 | [두 기준의 단일·추가 차입 및 정산](usdc_p2.rs#L134)<br>[`configured_day_basis_applies_to_open_and_maturity_repayment`](repayment.rs#L232) | 금리·기간·일수 기준 40개 조합에서 실납부액, 수수료 수령액, 최종 환매액을 대조함. 기존 마켓은 생성 당시 일수 기준을 유지함 |
| 06 | 대여자 지분과 현금 환매 | [`open_and_repay_reconcile_cash_receivables_shares_and_collateral`](wasm_scenarios.rs#L19)<br>[`matured_repayment_returns_collateral_and_redeems_all_lender_shares`](repayment.rs#L67) | 차입·상환 전후 현금과 채권을 대조하고 최종 환매 후 장부 현금과 지분 발행량이 모두 0인지 확인함 |
| 07 | 이자·수수료·지분 반올림 | [수수료 경계값과 볼트 환산](rounding.rs), [수수료율 고정](repayment.rs#L480), [전액 환매 후 잔액](../../../contracts/lending_vault/src/test.rs#L967) | 차입 이자는 올림, 이자에 부과하는 프로토콜 수수료는 내림함. 예치와 부분 환매는 내림, 발행과 부분 인출은 올림함. 최종 환매 시 순현금 전액을 지급함 |

### 03 차입 LTV 경계값 검증

- [최소 1bp](market_creation.rs#L308)와 [상한 직전 9,199bp](market_creation.rs#L313)는 각각 독립된 WASM 테스트에서 생성 후 저장된 LTV와 마켓·대여 볼트 양방향 등록을 확인함
- [범위 밖 요청](market_creation.rs#L319)은 `InvalidConfig` 오류와 등록 건수 유지를 검사함
- 2026-12-24 Stellar Testnet에서 모의 USDC·WTGXX 마켓의 1단계 상한 92%, LLTV 95%를 기준으로 검증함
- [0.01%](https://horizon-testnet.stellar.org/transactions/45d4b552fe57261a447cfc68171f594208f99145b0aacb0e645916e7d6c9d9a8) · [80%](https://horizon-testnet.stellar.org/transactions/2eddd2e15813c1497a0dc3f3a98d146d602394a210420c73d1d6b9f65a22dfe3) · [91.99%](https://horizon-testnet.stellar.org/transactions/a8f866c9a9f2044b742c9423bdd1d928f61931edb746754f69f3ab758a133e7c) · [92%](https://horizon-testnet.stellar.org/transactions/e23b222da56e9c5b190627af9495a304e5dd729817ed5d7aa35ec056883518a3)로 마켓을 생성해 등록 건수가 2개에서 6개로 증가함. 각 거래의 설정값과 볼트 연결을 재조회함
- 0%, 92.01%, 95%, 100.01%는 원장 6,412,538 기준 RPC 시뮬레이션에서 모두 `InvalidConfig #101`로 거절되어 제출하지 않음

### 현재 만기 상환 정책

- [만기 경계 테스트](repayment.rs#L160)에서 만기 1초 전 상환은 `NotMatured`로 거절되고 납부자 잔액과 약정 채무가 유지됨
- 만기 정각부터 제3자를 포함한 납부자가 P2 전액을 상환할 수 있음. 만기 이후 이자는 증가하지 않으며 상환하면 해당 마켓의 담보 할당이 해제됨

### Remaining Jobs

- [ ] **08 중도 상환 도입 여부 검토** — 도입하는 경우에만 발생 이자 계산 시점과 해당 대여자의 공동 승인 요건을 정의함. 현행 만기 상환의 완료 기준에서는 제외함
- [ ] **09 실제 NAV 피드 연동 및 장애 검증** — [#47](https://github.com/radiusxyz/repo-market-stellar/issues/47)에서 WTGXX 담보 NAV 출처와 갱신 주기를 확인한 뒤 Testnet 어댑터의 USD 환산값, 최신성, 하한 및 장애 시 동작을 검증함. [로컬 테스트](pricing.rs#L383)는 모의 피드로 예치 차단과 만기 상환을 확인함


## 02 · 05 — USDC 소수점 7자리 기준 P2 검증

- 로컬 WASM에서 테스트 SAC의 `decimals() == 7`을 확인하고 원금 9,000 USDC를 최소 단위 90,000,000,000으로 입력함
- 연 12%, ACT/360, 동일 만기에서 개설 시각만 1초 다르게 설정함. 원금과 이자를 최소 단위로 계산하며 이자만 마지막에 한 번 올림함

| 개설 시 남은 시간 | 확정 P2 및 만기 실납부액 (USDC) | 최소 단위 |
| --- | ---: | ---: |
| 30일 1초 | 9,090.0000348 | 90,900,000,348 |
| 30일 | 9,090.0000000 | 90,900,000,000 |
| 차이 | 0.0000348 | 348 |

- Stellar의 `RepoRouter.open`은 서명한 만기를 검사함. `RepoMarket.open_position`은 차입 실행 시 원장 시각으로 P2를 계산해 `position.due`에 기록함
- [개설 이벤트 검사](../repo_router/opening.rs)에서 첫 차입과 추가 차입마다 마켓·보유자·이번 원금·누적 P2·만기가 일치하는 이벤트 한 건을 대조함
- `make test-opening`으로 실행함. 브라우저의 RPC 견적 추출과 실제 지갑 서명은 검증 범위에서 제외함
- EVM의 [`MarketLens.previewBorrow`](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/MarketLens.sol#L173-L181)는 조회 시각으로 예상 채무를 계산함. [`borrow`](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/modules/MarketBorrowing.sol#L51-L65)는 실제 차입 시각을 반영함

### [#68](https://github.com/radiusxyz/repo-market-stellar/issues/68) · 금리 정밀도와 만기 정산

- APR은 퍼센트 기준 소수 둘째 자리까지 지원함. 1bp는 0.01%p이며 연 5.25%는 정수 525로 저장함. 생성 시 `1 <= apr <= max_apr`을 요구함
- 외부 연이율을 WAD로 받는 경우 정확히 `10^14`로 나누어떨어져야 정수 bps로 변환 가능함. 연 5.001%처럼 반올림이 필요한 입력은 거절하는 기준임. 컨트랙트는 기존 bps 단위를 유지하므로 ABI·저장소 변환이 필요 없음
- [신규 배포 기본값](../../../scripts/deploy_steps.sh)은 USDC·USDM1 모두 ACT/365 Fixed임. 관리자는 대여 자산별로 ACT/360도 선택할 수 있음. 기존 마켓은 생성 당시 기준을 유지함
- 기간 1·7·30·365일, 연 0.01·1·5.25·12·100%를 두 기준에서 검증함. 추가 차입은 각 원금에 만기까지 남은 초를 곱해 합산한 뒤 이자를 한 번만 올림함
- 아래 금액은 모의 USDC 단위임. 만기 30일, 연 5.25%, 시험용 프로토콜 수수료율은 이자의 10%임. 단일 차입은 9,000 전액을 첫날 빌리고, 분할 차입은 6,000을 먼저 빌린 뒤 10일 1초 후 3,000을 더 빌림

| 차입 | 기준 | 만기 이자 | 차입자 상환액 | 프로토콜 수수료 | 대여자 환매액 |
|---|---|---:|---:|---:|---:|
| 단일 | ACT/360 | 39.3750000 | 9,039.3750000 | 3.9375000 | 9,035.4375000 |
| 단일 | ACT/365 | 38.8356165 | 9,038.8356165 | 3.8835616 | 9,034.9520549 |
| 분할 | ACT/360 | 34.9999950 | 9,034.9999950 | 3.4999995 | 9,031.4999955 |
| 분할 | ACT/365 | 34.5205430 | 9,034.5205430 | 3.4520543 | 9,031.0684887 |

두 기준 모두 수수료는 올림한 이자에서 계산해 최소 단위로 내림함. 전량 환매 후 대여 볼트의 현금 장부, 실제 SAC 잔액, 지분 발행량이 모두 0인지 확인함

## 07 — 이자, 수수료 및 볼트 환산

[EVM repo-market의 이자 계산](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/libraries/InterestMath.sol#L39-L60)과 [수수료 정책](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/core/MarketLogic.sol#L392-L396)을 따름

| 적용 시점 | 계산 대상 | 처리 |
| --- | --- | --- |
| 개설 및 추가 차입 | 개별 포지션의 이자 | 전체 이자를 한 번 올려 원금과 합산해 P2에 기록함 |
| 상환 전 LendingVault 평가 | 현재까지 발생한 전체 이자 및 수수료 | 전체 이자를 내림하고 해당 이자에 대한 수수료도 내림함 |
| 만기 상환 | `(실제 상환액 − 원금) × fee_bps ÷ 10,000` | 최소 단위로 내림함. 0이면 이체를 생략하고 양수이면 전송 실패 시 상환 전체를 원복함 |
| 예치 / 부분 환매 | 받는 지분 / 받는 현금 | 내림함 |
| 발행 / 부분 인출 | 납입할 현금 / 소각할 지분 | 올림함 |
| 채무 정산 후 전량 환매 / 전액 인출 | 수수료 차감 후 장부 현금 / 실제 발행 지분 | 일반 환산의 가상 수량을 제외해 현금과 지분을 모두 0으로 정산함 |

**수수료 지급 실패 시 검증 범위**

- [SAC 승인 철회](repayment.rs#L544) 시 상환이 취소되고 채무·할당·잔액이 유지됨. 승인 복원 후 다시 상환하면 수수료가 한 번만 지급됨
- [현금 신뢰선이 없는 G 계정](repayment.rs#L758)도 수령자로 지정해 마켓을 만들고 차입할 수 있음. 양수 수수료 지급이 막히면 기존 마켓은 `ProtocolConfig.set_fee` 변경 후에도 상환되지 않음
- 두 마켓을 같은 배치에서 상환하면 한 곳의 실패로 앞선 상환도 취소됨. 정상 마켓은 단독 거래로 정산 가능함

7자리 테스트 SAC에서 이자 90 USDC에 1bp를 적용하면 수수료 0.0090000 USDC를 지급하고 대여 볼트에 순이자 89.9910000 USDC가 남음

| 이자 (USDC) | 수수료 (1bp, USDC) |
| ---: | ---: |
| 0.0009999 | 0.0000000 |
| 0.0010000 | 0.0000001 |
| 0.0010001 | 0.0000001 |

- [볼트 환산 테스트](rounding.rs#L82)는 [EVM LendingVault](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/core/LendingVault.sol#L106-L114)가 사용하는 [ERC-4626의 반올림 방향](https://github.com/OpenZeppelin/openzeppelin-contracts/blob/5fd1781b1454fd1ef8e722282f86f9293cacf256/contracts/token/ERC20/extensions/ERC4626.sol#L174-L191)을 검증함
- 나머지가 없는 경우와 있는 경우 모두 예상량, 실행 반환값, 대여자 현금과 지분 잔액, 총 지분 발행량을 독립 계산값과 대조함
- `cargo test --locked --offline -p radius-integration-tests --lib market_pricing::rounding`으로 실행함

## Testnet 개설 조건으로 만기 상환 재현

[원장 6375140의 개설 거래](https://stellar.expert/explorer/testnet/tx/da9271b26595c1db07261566c661a0197bb41dbed48fcdc5fb4bc90e34b7afbc)에서 차입 조건과 P2를 가져와 [로컬 WASM 테스트](repayment.rs)에서 대조함
테스트 SAC와 SDK의 `set_timestamp()`를 사용함. 실제 Testnet의 시각과 포지션은 변경하지 않음

```sh
make protocol-build
cargo test --locked --offline -p radius-integration-tests --lib testnet_terms_replayed_locally_at_exact_maturity
```

| 검사 시점 | 기대 결과 |
|---|---|
| 개설 | 담보 100, 원금 80, 연 12%, ACT/360, 잔여 86,330초 기준 P2가 80.0266451임 |
| 만기 1초 전 | `NotMatured`로 상환을 거절하고 현금, 포지션, 담보 할당을 유지함 |
| 만기 정각 | `repay` 호출로 전액 상환 후 채무와 할당이 0이 됨. 차입자가 담보 100을 인출함 |
| 환매 후 | 대여자가 100.0266451을 수령하고 장부 현금과 잔여 지분은 모두 0임. 중복 상환은 `NoDebt`로 거절됨 |

## 추가 검증 파일

- [pricing_parity.rs](pricing_parity.rs)에서 NAV 유효 기간, 이자 인식, 지분 정밀도를 검증함
- [provider_tests.rs](provider_tests.rs)에서 외부 가격 피드의 응답 형식과 오류 처리를 대역으로 검증함
- [nav_governance.rs](nav_governance.rs)와 [registry_nav.rs](registry_nav.rs)에서 가격 출처 변경 권한과 마켓 등록 시 NAV 설정을 검증함
- [redeem_acceptance.rs](redeem_acceptance.rs)에서 환매 권한과 현금 전송 실패 시 복원을 검증함

## USDC–WTGXX 파일럿

- [로컬 WASM 시나리오](usdc_wtgxx.rs)에서 소수점 7자리 테스트 SAC 두 개로 alice의 현금·담보 각 20개와 bob의 현금 40개를 재현함
- bob이 10 USDC를 공급함. 차입자 KYC와 볼트 승인이 각각 없을 때 개설이 취소되고 잔액·할당·포지션이 유지되는지 검사함
- 승인 후 10 WTGXX를 담보로 8 USDC를 빌림. 만기 1초 전 상환 거절과 30일 만기 8.08 USDC 상환, 담보 전액 회수, 대여 지분 환매를 확인함
- 발행자 승인과 서명은 모의 처리함. 실제 Testnet 거래와 WisdomTree 연동은 별도 검증 대상임

```sh
cargo test --locked -p radius-integration-tests --lib usdc_wtgxx
```

### 차입 가능 기간과 마감 · #79

- [차입 마감 WASM 테스트](borrow_window.rs)에서 기초 마켓 입력 범위, 늦게 생성한 재담보 마켓의 상속·상한, 동일 조건의 중복 생성 거절을 확인함
- 마감 1초 전·정각·1초 후의 최초·추가 차입을 단일 호출과 배치에서 대조함. 거절 시 잔액·할당·채무와 차입자 지정이 유지되어야 함
- 마감 후 담보 보충과 만기 정각 제3자 상환, [하위 마켓 마감 후 상위 마켓 차입](../repo_router/rehypothecation.rs)을 검증함
- [공개 Testnet 마감·상환·최종 환매 기록](borrow_window.md)에서 실제 서명 거래와 거절 시뮬레이션을 구분함

### 마켓 조회와 지연 상환 · #84

- [조회와 실행 대조 테스트](query_parity.rs)에서 공개 목록, 재담보 단계, 추가 차입과 만기 후 미상환 상태를 검증함
- [검증 결과와 배포 호환성](query_parity.md)에 정상·지연 상환의 단계별 잔액과 Frontend 및 기존 Testnet 대조 결과를 기록함

### 만기 경계와 정산 검증 · #63

- [마켓 생성·최초 차입 최소액·만기 전후 1초 검사](maturity_matrix.rs)
- [공개 Testnet 만기 상환 검증 범위 #63](https://github.com/radiusxyz/repo-market-stellar/issues/63)
