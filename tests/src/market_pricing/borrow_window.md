# 차입 마감과 만기 상환 검증 · [#79](https://github.com/radiusxyz/repo-market-stellar/issues/79)

2026년 12월 30일 공개 Stellar Testnet에서 모의 USDC·WTGXX로 검증함. 시각은 모두 한국 시간(KST)임

## 마켓별 마감

| 마켓 | 생성 원장 시각 | 요청한 `borrow_window` | 적용 기간 | 차입 마감 | 만기 |
| --- | --- | ---: | ---: | --- | --- |
| A · WTGXX 담보 | 16:50:27 | 110초 | 110초 | 16:52:17 | 17:03:22 |
| B · A의 대여 지분 담보 | 16:50:47 | 0초 | 110초 | 16:52:37 | 17:03:22 |

- A의 최초 차입은 생성 10초 후에 실행함. 입금과 차입 시각은 마감을 변경하지 않음
- B는 A의 기간을 상속하고 자체 생성 시각부터 계산함. B는 생성과 조건 조회까지만 검증함
- 두 마켓 모두 유예 기간이 600초이므로 마감은 16:53:22을 넘을 수 없음
- 신규 ABI에서 기간을 지정하고, 기존 마켓은 종전 배포본과 조건을 유지함

## 거절 및 원복 검증

| 검증 방법 | 조건 | 결과 |
| --- | --- | --- |
| RPC 시뮬레이션 · 원장 6,518,672 | 기초 마켓에 0초 또는 허용 기간 초과 입력 | `InvalidConfig` (101) |
| RPC 시뮬레이션 · 원장 6,518,676 | 재담보 마켓에 0이 아닌 기간 입력 | `InvalidConfig` (101) |
| RPC 시뮬레이션 · 원장 6,518,696 | 마감 후 추가 차입 및 예치·잠금·차입 배치 | `BorrowWindowClosed` (132) |
| RPC 시뮬레이션 · 원장 6,518,696 | 마감 후 만기 전 제3자 상환 | `NotMatured` (123) |
| RPC 시뮬레이션 · 원장 6,518,708 | 만기까지 유예 기간만 남은 시점의 재담보 마켓 생성 | `InvalidConfig` (101) |

- 시뮬레이션 전후 장부와 잔액을 대조함. 거절된 요청은 제출하지 않아 거래 해시가 없음
- [WASM 통합 테스트](borrow_window.rs)에서 원장 시각을 마감 1초 전·정각·1초 후로 고정해 최초·추가 차입을 단일 호출과 배치로 각각 실행함. 거절 시 담보·현금·채무·차입자 지정 원복 및 만기 정각 상환을 확인함
- 재현 명령은 저장소 루트에서 `make protocol-test`임. 아래 공개 원장 거래는 별도로 실행함

## 공개 원장 정산

- A의 원금은 9 USDC, P2는 9.0000111 USDC임. 차입 마감 후 담보를 12에서 13 WTGXX로 보충해도 P2는 유지됨
- 만기 10초 후 제3자가 P2를 납부함. 차입자가 13 WTGXX를 회수하고 대여자는 12.0000111 USDC를 환매함
- 원장 6,518,832에서 포지션 부재, 미상환액·담보 할당·담보 볼트 잔액·대여 볼트 현금·지분 총공급량 0을 확인함
- 원장 6,518,769 및 6,518,835 조회 시점의 Horizon 지갑 잔액 차이로 납부·회수·환매 수량을 별도 대조함
- 아래 원장 번호는 Horizon 거래로 연결됨. 거래별 해시, 서명 계정, 시각, 수수료와 RPC 성공 결과를 확인함

| 시각 | 실행한 거래 | 원장 |
| --- | --- | ---: |
| 16:50:17 | 담보 볼트 배포 | [6,518,671](https://horizon-testnet.stellar.org/transactions/cfe40862b717396e854f5b08d578a9bdc49b63f66393d6322ec038980d06c866) |
| 16:50:22 | 모의 차입 자격 설정 | [6,518,672](https://horizon-testnet.stellar.org/transactions/914b9c5e50be57e8ceb8b5efb084088db9cb1308bb94a7ed7930df9b67768bf4) |
| 16:50:27 | A 생성 | [6,518,673](https://horizon-testnet.stellar.org/transactions/1ea8917c5e7c63d2f60552a6126878846a8775f9133fa1c41004471bcbb6cbf5) |
| 16:50:32 | 12 USDC 공급 | [6,518,674](https://horizon-testnet.stellar.org/transactions/d6e4f78a77d29c44c24663096ad61e69bdfa0811a4db381348ecaed89086b97b) |
| 16:50:37 | 12 WTGXX 잠금 및 8 USDC 차입 | [6,518,675](https://horizon-testnet.stellar.org/transactions/6c9cd04c65bc3f97084664873458ffbd213b4e6f119b52ad42da867ae6272486) |
| 16:50:42 | 1 USDC 추가 차입 | [6,518,676](https://horizon-testnet.stellar.org/transactions/ae6ea7feb8181ba75014c8ffe64d698c2f47196ecb65a738755e9ab4f4bf74e4) |
| 16:50:47 | B 생성 | [6,518,677](https://horizon-testnet.stellar.org/transactions/82dd302701bcec9111a0a154093c6a8087e97239891faf299461af32e34eea13) |
| 16:50:52 | 납부 계정에 P2 이체 | [6,518,678](https://horizon-testnet.stellar.org/transactions/1b265d346681ae7d3dc3ed2c8cdd03949983345e6bd44dcd5fcf190faa16b96d) |
| 16:52:27 | 1 WTGXX 보충 | [6,518,697](https://horizon-testnet.stellar.org/transactions/bc1a189e13d254b79e2af69113935f90e6d82f5b4a0663e4453822f1fb43d148) |
| 17:03:32 | 제3자 전액 상환 | [6,518,830](https://horizon-testnet.stellar.org/transactions/27cb2fcab303c327f8254dfea88554eac61ccb917cc97105d29dda030e3a7cf4) |
| 17:03:37 | 차입자 담보 회수 | [6,518,831](https://horizon-testnet.stellar.org/transactions/95c36f9420fe75debf7d50ca943dfa59d31d7db02110d0c4190fccc5aa4c9916) |
| 17:03:42 | 대여자 최종 환매 | [6,518,832](https://horizon-testnet.stellar.org/transactions/ce651ccb2733706d80f02f0002ac198661bca9a3ea9dc12482fd75416b35d7ea) |

## 배포와 앱 연결

- [Sandbox 주소록](https://github.com/radiusxyz/repo-market-sandbox-stellar/blob/9a992c93965218bf0f11d79686143c0b97722b0f/deployments/stellar-testnet.json)의 14개 항목을 검증함. 동적으로 만든 공유 엔진과 각 볼트의 WASM 해시도 대조함
- [Frontend #37](https://github.com/radiusxyz/repo-market-frontend-stellar/pull/37)에서 신·구 ABI를 판별하고 300초 요청을 시뮬레이션함. 브라우저에서 두 마켓의 마감 및 만기를 확인함
- 테스트 계정으로 서명함. 실제 지갑 팝업 및 외부 발행사 승인 절차는 검증 범위에서 제외함

| 구분 | 식별자 |
| --- | --- |
| MarketFactory | `CBNFU5ZC6QSWHO5N5OZLRXIWCSJUVHFBGWWZXLGY3SHQONYCHT6TYOMX` |
| RepoRouter | `CCNHR7JYUHHD34S6KEBHKEVO4LE3M6A2RF4M7ISBEB667NSPBTAJW3RV` |
| RepoMarket 공유 엔진 | `CBABBH2OACZK6RIQDMSU3JOGMQEY565FY3AL6QXSVXZXEXLDWFH35JRX` |
| A 마켓 ID | `CBO2OBKW4Z7PCOZNX2Q5T5TILNP6ZOPYI4XI2ZIMDWUUR6H3KQICUHWJ` |
| B 마켓 ID | `CD5EWV6FMWRWOOFEAGN3ANUEY6AI6UUUYPXIARGDKV4KVIXKHJXSPD6C` |
| A LendingVault | `CDMN3D2MUWEAKIV7URJA76T3LKTC4V3SQZUD3O57VDNZCTK4UKS45BND` |
| B LendingVault | `CC36JGOEBJC6F5XLQYV7MAX35N5TUQ4LKIXASOMKAHRTCGODYOIOX6V2` |
| 차입자 CollateralVault | `CCKX67REYSZ4M6KV43I53WFBBJCVW3TFRFJEBTKHCKJUPCJYXMNAEWN6` |
