# Testnet 지갑 조회

`radius-integration-tests` 패키지에 포함된 읽기 전용 도구임. 저장소 루트에서 실행함

```bash
cargo run --locked --bin wallet-check -- "$PUBLIC_ADDRESS"
```

- `PUBLIC_ADDRESS`에 G로 시작하는 공개 주소를 지정함. 여러 주소는 공백으로 구분함
- 주소 인자를 생략하면 `STELLAR_TESTNET_ACCOUNTS` 설정을 사용함
- Horizon과 Stellar CLI 시뮬레이션을 사용함. 서명과 거래 제출은 수행하지 않음
- WTGXX·USDC·USDM1별 잔액과 신뢰선을 읽고 발행자 정보로 계산한 SAC 주소를 설정과 비교함
- `approved`는 Horizon의 신뢰선 승인과 SAC의 `authorized` 결과를 대조한 값임. 잔액이 0이어도 승인은 유효할 수 있음
- 외부 자산 배포 주소록이 있으면 Radius의 자격과 개설 중지 상태를 조회함. `kyc`는 Radius에 기록된 값이며 WisdomTree 포털의 승인 상태는 확인할 수 없음
- 기본 주소록은 `../repo-market-sandbox-stellar/deployments/stellar-testnet-wisdomtree.json`임. 다른 경로는 `RADIUS_ASSET_BOOK`에 절대 경로로 지정함
- `cargo run --locked --bin wallet-check -- --check-assets`는 Stellar CLI로 SAC 주소를 계산해 주소록과 대조함. 지갑이나 네트워크 연결이 필요하지 않음
- 다른 배포본의 Radius 자격을 확인할 때 `RADIUS_WALLET_BOOK`으로 조회할 주소록을 지정함. 세 자산의 SAC가 일치해야 함

## 수수료 수령 한도 점검

```bash
cargo run --locked --bin wallet-check -- --fee-capacity USDC "$PUBLIC_ADDRESS" 0.0000001
cargo run --locked --bin wallet-check -- --fee-capacity USDM1 "$PUBLIC_ADDRESS" 9
```

- 마지막 인자는 예상 지급액임. 최대 소수점 7자리 양수만 허용함. 모의 배포에서는 `RADIUS_ASSET_BOOK`을 해당 배포의 `stellar-testnet.json`으로 지정함
- 현금 발행 계정을 거절하고 지정한 G 주소의 Horizon 신뢰선 승인과 SAC 승인을 대조함. 수령 가능량은 신뢰선 한도에서 현재 잔액과 매수 부채를 차감한 값임
- `available_units`와 `fee_units`는 최소 단위 문자열임. 승인 불일치·한도 부족·조회 실패 시 0이 아닌 코드로 종료함. 이 명령은 한 번만 조회하며 주소 변경이나 거래 제출을 하지 않음
