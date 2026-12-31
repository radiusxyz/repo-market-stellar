# RepoMarket

P1·P2, 현재 발생 채무와 만기 이후 전액 상환을 관리합니다. 담보 청산은 등록된 RepoRouter를 거쳐 실행함

[구현 구조 HTML](../../docs/visualizations/radius-stellar-browser.html#contracts) · [통합 테스트](../../tests/README.md)

## 공통 엔진과 마켓 ID

- Factory와 코드 버전마다 RepoMarket 한 개를 배포함. 같은 버전의 마켓은 실행 코드와 호출 주소를 공유함
- `MarketFactory.create_market`이 반환하는 첫 값은 주소 형식의 마켓 ID임. `market_info(id).engine`으로 호출 주소를 찾고 메서드의 첫 인자로 ID를 전달함
- Factory만 `create(market, config)`를 실행할 수 있으며 기존 ID 재등록을 거절함
- 대여 볼트는 고정된 ID와 엔진 권한을 모두 요구함. 담보 볼트는 등록된 엔진의 권한과 해당 ID의 담보 자산·할당 한도를 검사함
- 같은 엔진의 하위 마켓은 내부 함수로 평가함. 다른 버전은 등록된 하위 엔진에 ID를 넘겨 조회함
- 같은 엔진이 여러 마켓의 실행 권한을 가지므로, 공통 로직의 결함은 같은 버전 전체에 영향을 줄 수 있음. [권한 분리 테스트](../../tests/src/singleton.rs)로 서명과 볼트 연결을 확인함

## 공개 인터페이스

- `open_position(market, holder, collateral, principal)`
- `repay(market, account, payer)`
- `check_position(market, holder)`
- `check_account_status(market, holder)` — 채무가 없으면 가격 조회 없이 통과
- `check_margin(market, holder)`
- `position_health(market, holder)`, `settle_direct(market, request)`
- `liquidation_precheck(market, request)`는 엔진에서 견적과 거절 사유를 계산함. 앱에서는 마켓 등록·볼트 검증과 조회 실패 처리를 포함한 [RepoRouter](../repo_router/README.md#직접-청산)를 호출함
- `debtOf(market, account), position(market, account)`
- `isMatured(market)` — 현재 시각이 만기 이상인지 조회
- `navAboveFloor(market)` — 저장된 기초 NAV 정책의 현재 충족 여부 조회
- `settle_exhausted(market, holder)`

기초 담보 마켓은 매번 `open_position`에서 차입자의 자격과 Factory가 등록한 담보 볼트의 SAC 승인을 독립적으로 확인함
사전 예치된 담보로 차입하거나 추가 잠금 없이 원금을 늘릴 때도 같은 조건을 적용함
볼트가 미승인이거나 조회가 실패하면 채무와 최초 차입자를 기록하기 전에 거절함

개설은 Router와 보유자의 승인을 요구함. 만기 상환은 납부자 승인으로 가능하며 제3자도 납부할 수 있음

## 검증

```sh
make protocol-test
```

`tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
공용 계약까지 WASM으로 연결한 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../../packages/repo_types/src/lib.rs)를 참고하세요.

## 마켓별 장부와 저장 수명

- 공통 Instance에는 Factory 주소를 저장함. 시장별로 독립된 LendingVault를 배포함
- Persistent의 `Key::Market(id)` 하나에 약정, 최초 차입자와 대출 장부를 기록함. 전액 정산 시 활성 장부만 비우고 약정과 차입자 지정은 유지함
- 일반 호출은 기본 연장 규칙을 사용함. 운영자가 `keep_alive(market, holder)`를 제출하면 활성 차입자 주소를 대조한 뒤 잔여 수명 100,000개 원장 이하에서 만기까지 남은 시간에 7일을 더한 기간을 목표로 연장함
- 5초당 원장 하나로 올림 계산하고 네트워크 상한을 적용함. 만기 후에도 채무가 남으면 500,000개 원장을 목표로 연장함. 실제 원장 속도에 따라 만료 원장을 계속 점검해야 함
- 수명 연장은 상환일·청산 기한·참여 자격을 변경하지 않음. 별도 운영자가 코드·볼트·등록 정보도 관리해야 함
- 기존 마켓에는 업그레이드 함수가 없으며 자동 이관되지 않음. 종전 배포의 인스턴스와 포지션별 영속 키 3개는 기존 방식으로 유지함

[마켓 구조와 비용 비교](../../docs/visualizations/radius-stellar-browser.html#singleton) · [수명 연장 및 복원 테스트](../../tests/src/ttl.rs)

`MarketTerms.year_basis_days`는 ProtocolConfig의 대출 자산별 `day_count_basis`에서 읽은 360 또는 365를 저장합니다. ACT/360 또는 ACT/365 Fixed의 초 단위 단리와 최소 단위 올림을 개시·발생 이자 정산에 공통 적용합니다. 365는 윤년에도 분모를 365일로 유지하며 ACT/ACT가 아닙니다. Config·Factory·Market 등록·공통 계산 함수에서 360/365 이외의 기준을 거부합니다. 생성 입력과 저장 구조 변경으로 기존 ABI와 호환되지 않습니다. 기존 배포의 동작은 자동 변경되지 않습니다.


## 만기와 청산 시점

- `isMatured(market)`는 `ledger.timestamp() >= maturity`를 반환합니다. 조회는 상태 전환이나 별도 부도 기록을 만들지 않습니다.
- `config(market).params.borrow_window`는 약정 기간(초), `config(market).borrow_closes_at`은 최초·추가 차입이 닫히는 Unix 시각임
- `open_position`은 마감 정각부터 만기 직전까지 `BorrowWindowClosed`(132)로 단일·배치 차입을 거절함. 담보 보충은 가능함
- 만기부터 차입 오류는 `Maturity`(105)이며 LendingVault 예치·mint와 이자 누적이 중단됨. 이때부터 제3자도 전액 상환할 수 있음
- `liquidation_opens_at(market)`은 만기 + 유예 기간, `public_liquidation_opens_at(market)`은 여기에 대여자 우선 기간을 더한 시각을 반환함. 청산 실행은 Router를 경유하며 상환은 만기에 열림
- MaturityController, `default_at`, `declare_default`, `mark_default`는 제거했습니다. Ethereum `main`의 `07dd265`도 별도 부도 선언을 상환 전제조건으로 사용하지 않습니다.
- `check_margin`은 담보 부족만 알리며 보충 기한이나 부도 상태를 만들지 않습니다.
- `liquidation_threshold(market, holder)`는 생성 시 고정한 마켓 LLTV를 bps로 반환함
- `liquidation_status(market, holder)`는 P2, 현재 할당의 현금 가치, LTV와 LLTV, 청산 대상 여부를 반환함
- 판정은 `P2 × 10,000 > 담보 가치 × liquidation_ltv`를 사용함. 동률은 초과에 포함하지 않으며 표시용 LTV만 1bp 단위로 올림함
- 채무가 없으면 대상에서 제외함. 채무가 있는데 할당량이 0이면 LTV는 정의되지 않고 청산 대상이 됨. 양수 할당의 가격을 확인할 수 없으면 판정을 보류함
- [직접 청산](../../tests/src/liquidation/README.md)은 Router 승인과 청산자 승인을 함께 검사함. 기존 `liquidate` 및 `settle_exhausted` 호출은 계속 거절함
- MarketParams에 `liquidation_ltv`·`grace_period`, MarketTerms에 `lender_priority_period`·`liquidation_discount_bps` 추가, MarketConfig.controller와 Position.default_at 제거로 ABI·저장 구조가 변경되었습니다. 기존 배포를 자동 업그레이드하지 않고 새 계약을 배포해야 합니다.

## 공개 마켓의 차입자 고정

`designated_borrower = None`이면 첫 성공 차입자를 해당 마켓의 영속 키에 고정함 `borrower(market)`는 개시 전 None, 이후 해당 주소를 반환합니다. 지정 차입자가 있으면 처음부터 지정 주소를 반환합니다.

다른 주소의 개시는 Ineligible로 거절합니다. 지급·Router 최종 검사가 실패하면 고정도 롤백되며, 성공 이후 상환해도 고정은 풀리지 않습니다. 차입 마감 전 동일 주소의 추가 차입을 허용함. 최초 차입 시각인 `Position.opened`는 마감 계산에 사용하지 않음

## 차입 NAV 검사

첫 차입과 추가 차입 모두 원금 지급 전에 `navAboveFloor(market)`와 같은 검사를 실행합니다.

```text
RepoMarket.open_position
  → LendingVault.nav_policy()
  → PriceFeedAdapter.get_price()
  → 유효한 최신 가격에 대해 floor ≤ NAV ≤ ceiling
```

가격 누락·조회 실패·미래 시각·허용 시간 초과 또는 floor 미만·ceiling 초과이면 `NavUnavailable`로 거부하고 같은 거래의 담보 예치·잠금·상태 변경도 취소합니다. 공개 `navAboveFloor(market)` 조회는 가격 검사가 실패하면 false를 반환합니다. 모든 재담보 단계는 최하단에서 상속한 정책을 사용하며 하위 Market을 재귀 호출하지 않습니다.

이 검사는 신규 위험을 만드는 진입 조건입니다. 건전성 검사·상환·담보 보충·출금에는 NAV 게이트를 적용하지 않습니다. 남은 채무의 건전성은 마켓에 지정한 가격 어댑터와 엄격한 LTV 비교로 검사합니다. 신규 기본 배포는 NAV와 같은 피드로 담보를 환산하며, 가격이 만료되면 가격이 필요한 청산도 갱신 전까지 거절합니다.

## 채무 조회

`debtOf(market, account)`는 원금 + 현재까지 발생한 이자를 반환합니다. 이자는 만기까지만 계산하며 미차입·전액 상환 후에는 0입니다. ACT/360·365와 추가 차입의 가중 시작 시각을 적용하고 이자는 올림합니다. 만기 약정액은 `position(market, account).due`에 유지하며, 상환 후 포지션은 None입니다. 현재 채무 조회가 조기 상환을 허용하는 것은 아닙니다.

LV 총자산 평가는 자체 원금·가중 개시 시각으로 현재 발생 총채무를 내림 계산하고 발생 이자 수수료를 차감합니다. 차입자의 `debtOf`·만기 상환액 올림과 LV의 총자산 평가 내림은 용도가 다릅니다. Market으로 역호출하지 않으며 직접 기부는 지분 가치에 포함하지 않습니다.

## 상환(Repay)

Ethereum [repo-market v0.0.2](https://github.com/radiusxyz/repo-market/blob/v0.0.2/src/market/Market.sol#L325-L335)와 동일하게 만기 정각부터 전액 상환만 허용함. `repay(market, account, payer)`는 납부자 승인으로 약정액 P2를 정산하며 제3자도 납부할 수 있음

- **Ethereum과 차이**: 현재 비교 기준 `07dd265`의 `repay(market, account)`는 `_msgSender()`로 납부자를 확인합니다. Stellar는 `payer` 주소를 명시하고 `payer.require_auth()`로 승인합니다. 차입자 account의 승인은 필요 없습니다.
- 상환과 청산은 먼저 성공한 거래가 포지션을 삭제하므로 두 번째 거래는 채무를 다시 정산할 수 없음
- 만기 이전은 `NotMatured`, 채무가 없으면 `NoDebt`로 거부합니다.
- 금액 인자가 없고 부분 상환은 지원하지 않습니다.
- Registry 자격·NAV 검사를 하지 않습니다. 단, 현금 토큰 자체의 송금 제한은 우회하지 않습니다.
- payer의 승인된 토큰 transfer로 수납하므로 별도 approve는 필요 없습니다. 잔액 부족·송금 실패 시 전체 거래가 취소됩니다.
- 수납·포지션 삭제·잠금 해제 완료 후 `Repaid(market, holder, payer, amount)` → `PositionClosed(market, account)` 순서로 발행합니다. 후속 배치 실패 시 성공 이벤트도 취소됩니다. 종료 이벤트는 담보 인출 완료를 뜻하지 않습니다.
- 포지션과 이자 계산 보조 데이터를 삭제하고 LV 청구권을 정산한 뒤 담보 배정을 해제합니다. 담보 인출은 Router 경유로 수행하며 남은 관련 채무의 건전성을 검사합니다.
- Router 배치 `Repay(market)`은 기존대로 배치 holder의 본인 상환입니다. 대리 상환은 Market을 직접 호출합니다.

## 수수료 정산

- 수수료율과 수령 주소는 같은 마켓의 생성 시점 설정을 사용함. 정산 시 Factory나 ProtocolConfig에서 지급처를 조회하지 않음
- 상환·청산에서 이자 × `fee_bps` ÷ 10,000을 내림해 수수료를 계산함. 0이면 전송을 생략함
- 양수이면 마켓 생성 때 고정한 `fee_recipient`에게 즉시 지급하고 `FeePaid`를 발행함. 대여 볼트 자체를 수령자로 지정한 경우 정산을 거절함
- 수수료 전송이나 후속 배치가 실패하면 정산 거래 전체가 취소됨. 채무와 담보 잠금이 유지되며 지급 이벤트도 남지 않음
- 수령자의 신뢰선 또는 발행자 승인이 복원될 때까지 양수 수수료가 있는 정산이 막힐 수 있음. 복원 후 원래 상환·청산 거래를 다시 제출해야 함

## Future TODO


- [ ] 중도 상환 도입 여부는 향후 검토함. 도입 시 대여자 공동 승인과 발생 이자 정산 기준 시각을 결정함. 현재 만기 전에는 공동 승인 여부와 관계없이 상환을 거절함

## 건전성 경계

최종 검사는 Ethereum처럼 `P2 × 10000 < 담보 가치 × borrow_ltv`일 때만 통과합니다. 동률은 거부합니다. U256 교차 곱으로 i128 금액의 곱셈 오버플로와 LTV 내림 오차를 피합니다. 출금 후 실패하면 같은 배치의 상환·잠금 해제·전송·성공 이벤트가 모두 취소됩니다.

## 연결 계약 배포 변경

Factory는 LendingVault에 `LendingTerms { apr, year_basis_days, fee_bps }`를 전달합니다. LV의 내부 현금·발생 채무 저장 구조와 지분 정밀도(현금 7자리 + offset 6 = 13자리)가 변경되므로 신규 배포·바인딩 갱신이 필요합니다. 기존 배포를 자동 업그레이드하지 않습니다.
