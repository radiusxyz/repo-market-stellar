# MarketFactory

마켓 ID마다 공통 RepoMarket에 약정을 생성하고 전용 LendingVault를 배포함. 출처·재담보 깊이·하위 만기를 기록하고 검사함

[구현 구조 HTML](../../docs/visualizations/radius-stellar-browser.html#contracts) · [통합 테스트](../../tests/README.md)

## 신규 마켓 코드 관리

- [코드 변경 절차](../../tests/src/upgrades.rs)에 따라 `code_admin`이 신규 마켓과 대여 볼트의 WASM 조합을 제안함
- 24시간 이후 같은 조합을 활성화함. 기존 마켓과 볼트는 배포 당시 코드를 유지함
- `active_code()`는 현재 배포용 버전, `market_code(market)`은 생성 당시 버전을 반환함
- `create_market_at_version(request, version)`은 대여자가 지정한 버전과 활성 버전이 다르면 거절함

## 공개 인터페이스

- `create_market(request: MarketParams) → (market, lending_vault)`
- `market_engine(market)`은 이 Factory에서 생성한 마켓의 코드 버전으로 호출 주소를 계산함
- `market_asset_and_engine(market)`은 마켓의 담보 자산과 같은 방식으로 계산한 호출 주소를 함께 반환함. 담보 볼트가 잠금·해제·압류 때 한 번만 호출함
- `market`은 약정에서 계산한 주소 형식의 논리 ID이며 서명과 담보 할당에 사용함. 이 ID에 별도 컨트랙트를 배포하지 않음
- `depth_of(market)`
- `asset_config(asset)`
- `market_info(market)`
- `can_receive(asset, recipient)`

마켓 생성 시 대여자가 서명함. 수수료율이 양수이면 현금 SAC에서 수령 자격을 확인하고 소각을 방지하기 위해 현금 발행자 주소를 거절함. 수수료율과 수령 주소는 마켓별로 고정함

## 검증

```sh
make protocol-test
```

`tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
공용 계약까지 WASM으로 연결한 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../../packages/repo_types/src/lib.rs)를 참고하세요.

고정 설정과 기초 자산은 인스턴스에 저장함. 배포한 코드 버전과 대여 지분의 자산·대여자 정보는 영속 키에 저장함
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. Factory 자체의 코드는 고정됨

ProtocolConfig에서 가격 어댑터·차입 LTV·이자 기준 일수(360/365)·최소 채무를 읽어 시장 생성 시 고정합니다. [설정·연동 범위](../protocol_config/README.md)를 참고하세요.

차입 기간과 청산 조건은 생성 시 고정하며 이후 변경할 수 없음

| 조건 | 기초 마켓 | 재담보 마켓 |
|---|---|---|
| `borrow_window` | 1초 이상, `maturity - grace_period - 생성 시각` 이하 | 0을 입력해 하위 마켓의 원래 기간 상속 |
| `liquidation_ltv` | 담보 프로필 값. `borrow_ltv`보다 크고 할인과의 합이 10,000bps 이하 | 하위 마켓 값 상속 |
| `grace_period` | 요청값. ProtocolConfig의 유예 기간 범위 이내 | 0을 넘겨 하위 마켓 값 상속 |
| `lender_priority_period` | ProtocolConfig 값 | 하위 마켓 값 상속 |
| `liquidation_discount_bps` | 담보 프로필 값 | 하위 마켓 값 상속 |

- 기초 마켓을 만든 뒤 담보 정책이 바뀌어도 해당 마켓과 그 지분에서 이어지는 재담보의 LLTV·할인율은 유지함. 새 재담보의 차입 LTV에는 현재 단계별 상한과 하위 마켓보다 낮아야 한다는 조건을 함께 적용함
- 재담보 마켓에서 `borrow_window`와 `grace_period` 중 하나라도 0이 아니면 `InvalidConfig`로 거부함
- 유예 기간 범위가 설정되지 않으면 기초 마켓을 생성할 수 없음

### 차입 마감 계산

- `created_at`은 생성 거래가 실행되는 원장의 Unix 초이며 별도로 저장하지 않음
- 기초 마켓은 입력 범위를 벗어나면 거절함. 재담보 마켓은 `min(created_at + borrow_window, maturity - grace_period)`로 마감을 정하고 남는 기간이 없으면 생성을 거절함
- 예를 들어 만기 30일, 유예 1일, 차입 기간 20일인 A가 0일 차에 생성되면 20일 차에 마감함. 4일 차에 만든 B는 24일 차, 14일 차에 만든 C는 29일 차에 마감함
- `MarketTerms.borrow_window`는 마켓 ID 계산에 포함함. 원장 시각에 따라 달라지는 `MarketConfig.borrow_closes_at`은 ID 계산에서 제외하고 같은 마켓 영속 키에 저장함
- 신규 배포 시 생성 요청에 기간을 명시해야 함. 기존 배포는 최초·추가 차입을 만기까지 허용하던 기존 조건을 유지함

생성 입력 11개는 `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `borrow_ltv`, `min_first_draw_bps`, `borrow_window`, `grace_period`입니다. `apr`·비율은 bps, `maturity`는 Unix 초, `grace_period`는 초 단위 기간입니다. 기초 SAC 담보의 `collateral_market`은 None이며 LV 지분은 실제 발행 하위 마켓을 지정해야 합니다.

ProtocolConfig.max_term이 명시적으로 설정되어야 생성할 수 있습니다. 미래 만기와 최대 기간을 확인하고 RepoMarket·LendingVault에 같은 만기를 전달합니다. Factory 승인 확인 → 조건 검사 → 버전별 엔진 조회 또는 최초 배포 → 마켓 장부 생성 → LV 배포 → MarketRegistry.register 순서입니다. 등록 시 Factory 승인을 재확인하고 전체 거래 실패 시 배포도 취소합니다. Registry는 최초 bootstrap 이후 Factory 추가 승인에 제안·대기를 요구하고 승인 취소는 즉시 적용합니다.

MaturityController 연결, MarketConfig.controller, Position.default_at은 제거했습니다. `grace_period`는 만기 전 최소 간격과 만기 후 미상환 청산 유예에 함께 쓰며 전액 상환은 만기부터 가능함

차입 마감 필드가 추가된 ABI와 저장 구조를 사용하려면 신규 배포가 필요함
