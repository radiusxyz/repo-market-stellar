# RepoRouter

개시의 자격·만기·예치·잠금·시장 개시·최종 담보 검사를 한 트랜잭션에 실행합니다.

[구현 구조 HTML](../../docs/visualizations/radius-stellar-browser.html#contracts) · [통합 테스트와 완료 기준](../../tests/src/repo_router/README.md)

## 공개 인터페이스

- `market`은 Factory에서 반환한 논리 ID임. Router가 등록된 공통 엔진 주소를 조회하고 약정과 대여 볼트 연결을 검사함
- `open(holder, market, deposit_amount, collateral, principal, maturity)`
- `top_up(holder, market, deposit_amount, amount)`
- `withdraw(holder, market, amount)`

- 개설 거래는 보유자가 `open` 호출과 하위 예치·잠금·차입을 함께 승인함. 사전 예치한 자유 담보를 사용할 때는 `deposit_amount`에 0을 전달할 수 있음
- 최초 및 추가 차입에는 [차입자 자격](../participant_registry/README.md)을 적용함. 현금 대여자 자격은 담보 차입에 사용할 수 없음
- 기초 SAC 담보는 Market이 지급 전에 볼트 승인을 검사하고, Router가 최종 한도 검사 후 차입자와 볼트의 자격을 다시 확인함. 지분 자체에는 SAC 승인을 적용하지 않음
- `top_up`은 미등록 마켓에 `UnknownMarket`, 상환할 포지션이 없으면 `NoPosition`, 포지션이 있으나 담보 볼트를 찾지 못하면 `NoCollateral`을 반환함
- 개설 중지나 가격 조회 실패 중에도 기존 채무의 보충과 만기 상환이 가능함. 담보가 동결된 상태에서는 상환을 먼저 실행하고 전송 승인 복원 후 인출함. 둘을 같은 배치로 묶으면 인출 실패 시 상환까지 취소됨

## 재담보 차입의 최종 검사

- A는 기초 담보, B는 A의 대여 지분, C는 B의 대여 지분을 담보로 사용함
- `open`과 `batch`에서 차입이 발생하면 모든 볼트 호출이 끝난 뒤 현재 마켓과 하위 마켓을 검사함. C → B → A 순으로 등록된 지분 발행 볼트, 마켓 ID와 엔진을 대조함
- 채무가 남은 단계마다 만기 상환액(P2)이 담보 평가액 × 차입 LTV **미만**이어야 함. 기초 담보까지 도달하면 그 담보를 보유한 볼트의 SAC 승인도 확인함
- 정상 무채무면 현금만 평가하고 더 내려가지 않음. 조회 오류나 장부 불일치는 차입을 거절하고 해당 거래의 상태 변경을 전부 취소함
- 상환·보충만 하는 거래에는 신규 차입 검사를 적용하지 않음. 청산은 각 마켓의 조건을 실행 시점에 다시 확인함

[재담보 검증 항목과 측정 결과](../../tests/src/repo_router/rehypothecation.md) · [단계별 판정 예시](../../docs/visualizations/radius-stellar-browser.html#chain)

## 예치와 잠금의 결합

- `open`과 `top_up`에서 두 수량이 같은 양수이면 볼트의 `deposit_and_lock(market, amount)`을 호출함
- 배치에서는 같은 마켓과 수량의 `Deposit` 바로 다음에 `Lock`이 올 때만 결합함. 다른 작업이 끼거나 금액이 다르면 각각 처리함
- 개설 시 예치 후 실제 할당액을 조회해 한도를 검사함. 보충은 일부 부족이 남아도 가능함
- Router 외부 인자는 유지됨. 새 Router와 담보 볼트 코드를 함께 배포하고 서명 전에 변경된 하위 호출을 다시 시뮬레이션해야 함

## 검증

```sh
make protocol-test
```

`tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
로컬 WASM 검증과 실제 지갑·발행자 연동 검증은 별도로 진행함
공통 오류 코드는 [repo_types](../../packages/repo_types/src/lib.rs)를 참고하세요.

Router는 Factory, Registry, CollateralVaultFactory 주소를 인스턴스에 저장함. 거래마다 [담보 소유자의 승인](../participant_registry/README.md)을 확인하며 청산은 청산자의 승인을 확인함
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

## 사용자 구성 배치

`batch(holder, actions: Vec<BatchAction>)`는 1~16개의 작업을 순서대로 실행합니다.
모든 수량은 토큰 최소 단위이며, 주소는 등록된 시장 주소입니다.

| 작업 | 의미 |
| --- | --- |
| `Deposit(market, amount)` | 해당 시장의 담보 자산을 본인의 Vault 자유 잔고에 예치 |
| `Lock(market, amount)` | 자유 잔고를 해당 시장에 할당 |
| `Open(market, principal, maturity)` | 이미 할당한 담보로 대출 개시 |
| `Repay(market)` | 본인의 잔여 채무 전액을 본인이 상환 |
| `Withdraw(market, amount)` | 본인의 Vault 자유 잔고를 인출 |

개시 예: `[Deposit(M1, 10000), Lock(M1, 10000), Open(M1, 9000, maturity)]`.
상환·인출 예: `[Repay(M1), Withdraw(M1, 10000)]`.
담보 보충 예: `[Deposit(M1, 100), Lock(M1, 100)]`.

- holder는 전체 작업 목록과 하위 호출을 포함한 승인 트리에 서명합니다.
  Vault 소유자·자산·Factory 등록 시장·Router 바인딩을 검증하고,
  각 계약의 기존 승인 및 SAC 제한도 유지합니다.
- 신규 개시는 pause·자격·만기를 검사합니다. 상환·부분 보충·자유 잔고 인출은
  openings pause와 독립적입니다. 부도 포지션에 대한 추가 Lock은 금지합니다.
- 출금은 Router.withdraw 또는 batch의 Withdraw를 사용합니다. CV 직접 출금은 고정 Router 승인 없이는 거부합니다.
- `withdraw_free(holder, collateral, amount)`와 `redeem_free(holder, collateral, shares)`는 마켓 대신 담보 자산으로 볼트를 찾음. 그 담보를 쓰는 마켓이 등록되지 않았어도 자유 담보를 인출할 수 있음. 볼트에 배정이 있으면 `withdraw`와 같은 최종 검사를 적용하고, 없으면 자격과 가격을 조회하지 않음. `batch`에는 이 작업을 추가하지 않음
- 변경 전후 CV 배정 목록과 요청 마켓의 합집합을 검사합니다. 출금·신규/추가 차입이 있으면 기존 미상환 포지션도 check_account_status 실패 시 전체 취소합니다.
- 최종 자격 검사는 이번 배치에서 `Open`을 실행한 기초 담보 볼트별로 한 번 수행함. 승인 철회나 조회 실패 시 앞서 지급된 현금, 할당, 채무와 최초 차입자 지정이 함께 취소됨. 상환과 잠금 해제에는 개설 자격 검사를 적용하지 않음
- 모든 CV 호출이 종료된 뒤 Router → Market → CV 조회 순으로 검사하여 재진입을 피합니다.
- 포지션 없음·채무 0은 가격 조회 없이 통과합니다. 채무가 있는 경우 가격 오류도 출금·차입 거래를 거부합니다.
- 상환·보충만 있는 거래는 가격 검사를 하지 않습니다. 보충 후 부족이 남아도 허용하며 별도 check_margin 호출로 부족 여부를 점검합니다. 보충+출금은 강제 검사 대상입니다.
- 이 검사는 해당 거래가 접근한 CV에 연결된 마켓을 대상으로 하며 사용자의 모든 CV를 전역으로 검사하지 않습니다.
- 포지션 없는 Lock만 남기는 배치는 거부합니다. 잠긴 담보는 Withdraw로 인출할 수
  없으며 상환 후 해제되어야 합니다. 중간 호출이나 최종 검사 실패는 전체를 롤백합니다.
- Radius의 지원 작업만 조합합니다. 외부 임의 계약 호출·타인 대신 상환·LendingVault
  현금 예치/지분 환매·중간 권한 검사 연기는 이 인터페이스의 범위가 아닙니다.
- 로컬 전체 WASM 통합 테스트로 검증했습니다. 기존 배포에는 자동 반영되지 않으며
  새로운 Router를 사용하는 배포 구성이 필요합니다. 16개 제한은 네트워크 자원 한도
  내 실행을 보장하지 않으므로 실제 서명 전 시뮬레이션이 필요합니다.

## 클로백 후 공유 볼트 평가

1. 발행자가 SAC 잔액을 회수한 뒤 누구나 `sync_and_assess(holder, collateral)`를 호출할 수 있음. SAC 자동 콜백은 없음
2. Router가 Factory에서 정식 볼트를 조회하고 `recorded_free()`와 `sync_balance()`로 장부의 순부족액과 자유 담보 부담액을 계산함
3. 할당 손실이 있을 때만 볼트 호출을 마친 뒤 등록된 마켓별 `liquidation_status(holder)`를 조회함. 볼트가 마켓을 역호출하지 않음
4. 반환값 `VaultAssessment`의 `shortfall`은 전체 부족액, `free_loss`는 자유 담보 부담액, `allocation_loss`는 초과 손실임
5. `markets`의 키는 마켓 ID임. 빈 맵은 이번 정산에서 할당 손실이 없어 평가를 생략했다는 의미임. 개별 값이 `None`이면 해당 마켓은 미평가 상태임
6. 이미 잔액을 동기화했거나 가격이 복구된 경우 `assess_vault(holder, collateral)`로 현재 할당 전체를 다시 평가함

[두 대여자의 LLTV 비교](../../tests/src/vault_connector/clawback.rs#L57) · [10개 마켓 평가](../../tests/src/vault_connector/limits.rs#L7)

## 직접 청산

- `liquidation_precheck(market, request)`는 서명 없이 현재 청산 사유와 예상 정산액, 첫 번째 거절 사유를 조회함
- `Ready(quote)`일 때만 실행을 검토함. `Blocked(reason, quote)`는 견적은 있지만 청산할 수 없는 상태임. `Rejected(reason)`에는 견적이 없음
- Keeper는 `Blocked` 또는 `Rejected`를 받으면 거래를 제출하지 않음. `CheckFailed`는 가격·승인 등 조회 장애를 확인한 뒤 다시 조회함
- `liquidate(market, request)`에서 청산자 승인을 받고 등록 주소와 납부 조건을 다시 확인함
- 신규 차입 중지와 독립적으로 실행함. 청산은 단일 호출이며 기존 `batch`에 추가하지 않음
- [서명 한도, 환산식 및 검증 결과](../../tests/src/liquidation/README.md)

### 외부 Keeper 연결

```text
Frontend ─┐
Sandbox ──┼── RepoRouter.liquidation_precheck(market, request)
Keeper ───┘        ├─ Ready(quote)           → 한도·잔액·손실 확인 → 서명 → RepoRouter.liquidate
                   ├─ Blocked(reason, quote) → 제출 보류 → 조건 변경 시 재조회
                   └─ Rejected(reason)       → 제출 중단 → 요청·배포·조회 오류 확인
```

- 배포 주소록의 `repo_router` C 주소에서 호출함. `market`은 Factory가 반환한 마켓 ID임. 같은 엔진을 쓰는 마켓도 ID는 각각 다름
- `holder`는 차입자, `liquidator`는 납부와 실행을 승인하는 계정, `recipient`는 담보를 받을 주소임. 조회만 하는 Keeper에 청산자의 서명 권한은 필요하지 않음
- 아래 예시는 현금 최대 90 USDC, 대여 지분 사용량 0, 수령할 담보 최소 91 WTGXX로 설정함. 주소는 실제 배포값으로 교체함

```json
{
  "market": "<market_id>",
  "request": {
    "holder": "<borrower>",
    "liquidator": "<payer>",
    "recipient": "<receiver>",
    "max_cash": "900000000",
    "max_shares": "0",
    "min_seized": "910000000"
  }
}
```

| 결과 | Stellar SDK의 `tag`와 `values` | Stellar CLI의 JSON 형태 |
|---|---|---|
| 실행 검토 | `Ready` · `[quote]` | `{"Ready": quote}` |
| 실행 보류 | `Blocked` · `[8, quote]` | `{"Blocked": [8, quote]}` |
| 요청 확인 | `Rejected` · `[16]` | `{"Rejected": 16}` |

- Rust에서 RPC 결과 XDR을 직접 읽으면 `ScVal::Vec`의 첫 값이 상태 심볼이고 이후 값이 위 표의 `values` 순서임. 사유 코드는 `u32`, 금액은 최소 단위 `i128`임. JSON에서는 금액을 문자열로 보존하고 JS SDK에서는 `bigint`를 사용함
- 견적의 `trigger`는 담보 부족 시 `Margin`, 만기 미상환 시 `Maturity`임. 채무가 없거나 청산 조건 미충족 시 `Blocked`에 `None`과 0으로 채운 견적이 포함됨
- `due = lower_cash + share_payment + cash`임. `lower_shares`는 하위 마켓 지분, `shares_burned`는 청산자가 납부하는 현재 마켓 지분임. `seized`는 실제 수령할 담보 수량임. 현금과 WTGXX는 소수점 7자리, 대여 지분과 재담보로 받는 지분은 13자리임
- `Ready`여도 실제 잔액과 수익성이 보장되지 않음. 담보 소진 시 `seized = 0`일 수 있음. Keeper는 운영 한도를 적용한 최종 요청으로 다시 조회하고 청산자가 승인한 한도 안에서만 제출함
- RPC 오류, 알 수 없는 상태, 응답 누락 시 서명하지 않음. 제출 후에는 거래 해시로 결과를 확인한 뒤 재시도 여부를 결정함

| 사유 코드 | 확인할 조건 |
|---|---|
| 1–5 | 마켓 ID, 볼트 존재 및 등록, 음수 한도, 자기 청산 여부 |
| 6–8 | 채무 없음, 청산 조건 미충족, 대여자 우선 기간 |
| 9–13 | 수령 주소, 납부자·대여 볼트·수령자·담보 볼트의 자격 |
| 14–15 | 현금 한도 초과, 최소 수령량 미달 |
| 16 | 가격·승인·장부 조회 실패 등으로 판정할 수 없음 |

[요청·견적과 사유 코드 정의](../../packages/repo_types/src/lib.rs) · [서명 없는 조회 및 실행 대조 테스트](../../tests/src/liquidation/precheck.rs)
