# 재담보 3단계 검증 · 2026-12-30

[통합 테스트](rehypothecation.rs) · [Router 최종 검사](../../../contracts/repo_router/src/validation.rs) · [재담보 시각화](../../../docs/visualizations/radius-stellar-browser.html#chain)

## 적용 기준

- R01 · 파일럿은 기존 차입 한도 92% → 85% → 78%와 LLTV 95%를 유지함. 7%p 간격을 모든 배포에 강제하지 않음
- R02 · 차입은 P2가 한도 미만일 때만 허용함. 담보 부족 청산은 LLTV 초과 시에만 가능함
- R03 · 가격 하락과 클로백을 따로 재현함. 현금이 남은 볼트에서는 회수 가능한 순채권에만 담보 가치 상한을 적용함
- R04 · 최대 3단계이며 하위 지분의 발행 볼트·마켓·엔진과 깊이를 확인함. [잘못된 만기와 4단계 거절](../market_pricing/market_creation.rs)도 함께 검증함
- R05~R07 · C가 한도 미만이어도 B 또는 A가 한도 이상이거나 기초 담보 볼트의 승인이 유효하지 않으면 차입을 막음. 정상 무채무에서만 상위로 현금 평가액을 반환함
- R08~R09 · 단일 개설과 일괄 실행이 동일한 최종 검사를 거침. C 추가 차입 뒤 같은 배치에서 A 담보를 보충하면 최종 상태를 사용함. 부족한 보충은 전체 원복됨
- R10 · 동시 부실 시 기초 마켓부터 재평가하는 것을 운영 기준으로 제안함. A 정산으로 C가 회복될 수 있음. 실행 순서를 강제하지 않으며 각 거래 직전에 견적을 다시 확인함
- R11 · C에 잠긴 B 지분을 B 청산에 쓸 수 없음. C 상환·인출 배치가 끝난 뒤 별도 청산에서 지갑의 가용 지분만 사용함. 수수료 전송 실패 후 하위 부분 환매까지 원복되는지 확인함
- R12 · 공개 Stellar Testnet에서 만기와 청산을 별도 체인으로 검증함. 모의 USDC·WTGXX, 발행자 승인, KYC/KYB 기록과 가격 피드를 사용함. 외부 발행사 및 공유 앱 배포 검증은 제외함

## R01 · 파일럿 한도 비교

- 담보 평가액 10,000에 각 한도보다 1bp 낮은 P2를 적용함. 같은 비율로 하락한다고 가정한 민감도 비교이며 실제 지분 가치 전파는 R03에서 따로 검증함
- 가격이 10% 하락하고 회수 지연 중 3% 더 하락하면 평가액은 8,730임. 매각 비용 2%를 추가로 가정한 순회수액은 8,555.4임. 비용은 온체인 LLTV 판정과 구분함

| 단계별 차입 LTV | A·B·C의 P2 | 평가액 15% 하락 시 LLTV 초과 | 순회수액 8,555.4보다 큰 P2 |
|---|---|---|---|
| 92%·91%·90% | 9,199 · 9,099 · 8,999 | A·B·C | A·B·C |
| 92%·88%·84% | 9,199 · 8,799 · 8,399 | A·B·C | A·B |
| 92%·85%·78% | 9,199 · 8,499 · 7,799 | A·B | A |

단계별 간격을 늘려도 A의 최초 차입 한도는 같음. 실제 가격 변동·회수 기간·유동성 자료로 외부 자산의 한도를 확정하는 작업은 이번 모의 실험에 포함되지 않음

## #89 · 재담보 청산과 정산 순서

[정산 테스트](rehypothecation/settlement.rs)에서 Rust 테스트가 Keeper의 조회와 실행 요청을 담당함. 로컬 SDK 원장에서 실제 Router·Market·Vault WASM과 내장 SAC를 호출하고 서명 승인을 모의함

| 검증 상황 | 확인하는 결과 |
|---|---|
| B 지분 일부를 C에 예치 | B 지분 20,000 중 지갑에 있는 2,000만 소각하고 차액을 현금으로 받음 |
| C 상환 후 인출 전 | 잠금이 풀려도 C 담보 볼트에 남은 B 지분은 청산에 쓰지 못함 |
| C 상환·인출 후 닫힌 포지션에 다시 잠금 | 배치 최종 검사에서 거절하고 실행 전 원장과 일치함. 상환과 인출이 확정된 후에만 B 지분으로 납부할 수 있음 |
| 만기 전 담보 부족 | 세 마켓 모두 청산 가능해도 A 정산 직후 B·C를 다시 조회해 회복된 마켓은 건너뜀 |
| 만기 유예 종료 후 | 각 거래 직전에 약정 대여자 기준으로 청산 가능 여부를 확인함. 이미 정산한 채무에 대한 재상환과 재청산은 모두 거절됨 |

만기 시나리오는 아래 순서로 실행함. 마지막 두 경우에는 남은 A를 상환해 전체 환매까지 확인함

- A 상환 → B 청산 → C 청산
- C 상환 → B 청산 → A 청산
- B 청산 → C 상환 → A 상환
- B 상환 → C 청산 → A 상환

각 단계에서 SAC 잔액과 대여 볼트 현금, 지분 공급량, 채무, 담보 할당, 발생 수수료와 수령액을 대조함. 현금 최소 단위 기준 A 수수료는 0, B와 C는 각 7임. 담보 인출과 최종 환매 후 각 볼트의 현금·담보 잔액과 지분 공급량이 0인지 확인함

실제 Operator Server의 실시간 감시, Keeper 지갑 서명, RPC 제출, 재시도와 공개 Testnet 종합 검증은 [#132](https://github.com/radiusxyz/repo-market-stellar/issues/132)에서 추적함

## 재현 방법

```sh
make protocol-build
cargo test --locked -p radius-integration-tests --lib repo_router::rehypothecation -- --nocapture --test-threads=1
```

위 명령은 WASM 통합 테스트를 실행함. 아래 표는 별도 Testnet 배포의 실행 기록이며 원장 번호를 누르면 거래를 확인할 수 있음

## Testnet 배포

- RepoRouter `CBI5CTQ4F2GSBXMEEQSIEGRA3UDIYAS7EFW3NO7KOQ34PFWQQWVOO2W7`
- Router WASM `503a1cb8ae77edeeb93395836e892806a212de5b514065be671665264d71e9f0`
- RepoMarket 공유 엔진 `CC36D4GQZD2GJZVBUPK66JFEBJLHXDULGYZH7MHXNRXFAXDUKWQFRSQD`
- 수수료 수령자 `GD6TWTM5W6ZWZXUGD4ZSRLXGPLV76GJQOLI6I7LMEANV2BDRDVQUTIGZ`
- 거래 57건의 해시, 원장 번호, 성공 여부, 네트워크 수수료와 결과 XDR을 Horizon과 RPC에서 대조함. 이 중 1건은 수수료 전송 실패를 의도한 거래임

| 체인 | 마켓 ID | LendingVault | CollateralVault | 생성 | 개설 |
|---|---|---|---|---|---|
| MA | `CBLIL5LZDHD7Y3B5BVYIDVZKZI3QYCQOEDQBPE2GIUMB23WM54BBO7ZK` | `CDQHDRW2HIY76S7ANE3IYXCSTBZA4DI22C7LKD2BKXEU7P4GNN37TGMS` | `CCASRQ4DWFQRP6TONFENF5Z3MOPI6W3JUJQH5AV7FJOK3EHHTQRUPES3` | [6517902](https://horizon-testnet.stellar.org/transactions/55f4df4ff0552415c91381fdbc497328c6a82d051c315b6aaa426418dd7747a6) | [6517904](https://horizon-testnet.stellar.org/transactions/2bcb8aa3a6c55618b168f5890b8c9769cae2414f8921465b180e5c0b991df525) |
| MB | `CCPYGP36X6A4GX2FSVJCONNVF3HOBGGDJ3ZRMEG6XFN3UI3J53INES3X` | `CBFKCBCB74H3AP3XZY6HE5UPOHVTN23O7PPQD2C3M5CJ5GJU2CIQIIDF` | `CCA2TD4X5YQD5G62CEPQOJZ4NPWUMYDTGUCOP7ZSZV5TIHJUS3VUOXLD` | [6517906](https://horizon-testnet.stellar.org/transactions/f46640a9120653e05ebeb1945d5bc05051dda72dffd447625da4c317237b9333) | [6517908](https://horizon-testnet.stellar.org/transactions/7c7f86493bb2155b5203a2187b754bd926f4e2e0f57488407b2d492b6dc62cc5) |
| MC | `CCOLIQUDGLKY6NB2Y7DPNEFOYMHTIRWM32G6PK3WHIO6V7T6IUC52AX4` | `CCEQNYYER3A3FLYCUDX2TTEDK6XTMPEQ26YQQ7F32EEP4IRSL36AOTVK` | `CDHSG66TKRIDVDDGQSHPE2L4N222POZO2CT4AKTH636WBCMOCTFRAIVJ` | [6517910](https://horizon-testnet.stellar.org/transactions/cd1aedd40ef6f767206a4a281f981ee39203191ef10787b40dae41e3fb743425) | [6517912](https://horizon-testnet.stellar.org/transactions/a572c04b132b8551e3adb34bd133793735475242cf282ab03307500f77d310df) |
| QA | `CAI4S4JN6RCPF37GRBFSAZZHD2FZZNTEYMGHUXPLT5LJQQSJTJLJMPDC` | `CADT2VTXEV7NEH6V5BZ7OUFFNRNNI72SJERY6WAZMIAHXW7ZXPTIJFDY` | `CCASRQ4DWFQRP6TONFENF5Z3MOPI6W3JUJQH5AV7FJOK3EHHTQRUPES3` | [6517969](https://horizon-testnet.stellar.org/transactions/18718ea29b00aaa491bd542ef2f8621e92aaea22fdb197d4758f6f93322b9a3b) | [6517971](https://horizon-testnet.stellar.org/transactions/02dbf67cd59c6b666152edce6368700232b3d23695323c17c9ef153780873d5a) |
| QB | `CAG4OM5LTBFU7UOTP3UXZNN7UEKGRAJ4OWXABQSXLCMBQNWB2SFYLYQQ` | `CANWNUWA24VBKPMHLVT6MHUCO2YNMRJRUMUEPBUA62MCYU47GQDJIJIO` | `CDVNUVAMQFSWTRXGEYGOIDUGJPSW2AK6USFFOYTT5CAV6JSBZY2UB3D2` | [6517973](https://horizon-testnet.stellar.org/transactions/1e3d6578d07db2fd84d10fa61540fb8eb5d8400ae8856a144c37a43886d01890) | [6517975](https://horizon-testnet.stellar.org/transactions/09be570c18c054ad8fc4278befc7320fafca3e3fcf90f579163509514f23c3cc) |
| QC | `CAQXAKNQTITT2VFDD35IMLQKGUJYOGIFPNV26RILAWUK5OUG4OWJBCLF` | `CDO4TU2GBFCFNBCCCKKTOTF3M2GARXQFI2EMQOWMY3MECK3Y5RK3NS7W` | `CAPX2KMYZFPZZZGUXTG66M2UCNW6V5BCI5OSNLFQOJJENPFL4SGYV4XG` | [6517977](https://horizon-testnet.stellar.org/transactions/79602e91fde1c49d891322a7033be9a2f5f233d310985844eb44ef6ad7bf496c) | [6517979](https://horizon-testnet.stellar.org/transactions/3f2cf712e8139c770ef65ba9a5792c88b0a759ae9921a698a258de86f4e7a3ea) |

## M · 만기 상환

- A에 100 WTGXX, B에 A 지분 90개, C에 B 지분 75개를 잠금. B는 최초 현금 75를 모두 대출해 [6517921](https://horizon-testnet.stellar.org/transactions/74b8f6e35ac89bddc8d3948b90b683721878e6d05f3bd5e6e942ad252c6dcddc)에서 1 USDC를 추가 공급한 뒤 승인 조건을 따로 검사함
- A 볼트 [6517914](https://horizon-testnet.stellar.org/transactions/fd29a9c5f192010ba02d04597c3a8b4a39ab9e379d2376f0d5292b3437902b92) 승인 철회, [6517923](https://horizon-testnet.stellar.org/transactions/f413aaa91164ba63bb186de4f3559b4b80fa0c7ae573bff65bb1cc7ac608cce9) 복원. B·C 추가 차입 거절은 RPC 시뮬레이션에서 #103으로 확인함
- [6517924](https://horizon-testnet.stellar.org/transactions/110caa1ba8117f12171da2b5c7225597be3363fcd6aa8898ec309cd8e58d50a6) 가격 0.7999999에서 B·C 평가 #209, [6517925](https://horizon-testnet.stellar.org/transactions/40517dd5ca138ab9a63340a4ce80fa4257d70476e5e210867bb672163fda2f0b) 가격 0.97에서 C 추가 차입 #108을 각각 시뮬레이션으로 확인함. [6517927](https://horizon-testnet.stellar.org/transactions/6cc4d440ac9f89df91ff7df12c5c47772896b0ba4a6e0e74c2413bd72d196ecd) A에 3 WTGXX 보충 후 [6517928](https://horizon-testnet.stellar.org/transactions/72e9ef12450904a93965431117d913b027d7a3638980955da64295fed1d02e07) C에서 0.001 USDC를 추가 차입함
- [6517954](https://horizon-testnet.stellar.org/transactions/7c06e190fd91474c993609456e8c09eb03b3bdab96f124aec3d00e3484d14cc2) 수령자 동결 후 [6517955](https://horizon-testnet.stellar.org/transactions/ba0a48c4b0ce9e03cb9a591821d2cc989555ccb5bb66d468a83860e3e8a194d5) C 상환 실패. pay_fee에서 balance is deauthorized, 계약 쓰기 0건. 원장 6517952와 6517955에서 세 마켓의 채무·할당·지분·대여 현금·차입자 현금과 수령자 잔액이 같음. [6517957](https://horizon-testnet.stellar.org/transactions/3c0839e46213174bfe9de2dcbdd758ae6e647743c3b0ccbda25787d5b98a242c) 승인 복원 후 정상 지급함

| 마켓 | 공급 USDC | 원금 | 상환 P2 | 수수료 | 환매 USDC | 상환 | 담보 인출 | 환매 |
|---|---:|---:|---:|---:|---:|---|---|---|
| MA | 90 | 90.0000000 | 90.0000834 | 0.0000083 | 90.0000751 | [6517958](https://horizon-testnet.stellar.org/transactions/1dcab9ac51696a2e4a8bbbd24d7e9a20fd5686cafef06abd763cf32399332e15) | [6517962](https://horizon-testnet.stellar.org/transactions/54e6011b77d4e719a690b24d78bec715e9f66d89a498f38c009bf80fdf234b0e) | [6517967](https://horizon-testnet.stellar.org/transactions/cde0e52c6ecd1962a3cfa1c0300dfad7ef9075b3d498e20635c7e2986b4d1566) |
| MB | 76 | 75.0000000 | 75.0000637 | 0.0000063 | 76.0000574 | [6517960](https://horizon-testnet.stellar.org/transactions/924a313c8da5d90600dbc594703422c9addcac640ddf08243cec71fed2abdefa) | [6517963](https://horizon-testnet.stellar.org/transactions/865d3fd63ff490e535add017bb6b00322359fab8deca5b41809c07912611c33d) | [6517966](https://horizon-testnet.stellar.org/transactions/ca0b15e7e215917cfbf88ac5f8a44f2c055ffa4de2a42482bc69c4bbf14f7bdc) |
| MC | 60 | 57.0010000 | 57.0010440 | 0.0000044 | 60.0000396 | [6517961](https://horizon-testnet.stellar.org/transactions/40606395c14623d5f2c5e8096035ecf900ed0e2976f27ce43edff488e0a02eb3) | [6517964](https://horizon-testnet.stellar.org/transactions/ac8d1555d3fde5a8782948ffb5e8f0844fd24a81479d438ce0c215be3ca0e5b9) | [6517965](https://horizon-testnet.stellar.org/transactions/9a7be4ce5b3b4069aded54b2b99a83f009b9a4720ffc4e31da5e39c92afeb3df) |

원장 6517967에서 누적 수수료 0.0000190 USDC를 확인함. 세 마켓 중복 상환 시뮬레이션은 #124로 거절됨

## Q · 클로백과 청산

- [6517981](https://horizon-testnet.stellar.org/transactions/291cd846ab3aced9cb8fa87b60252df7cc8c881dbae2e725156f344740a02ac9) 60 WTGXX 회수 후 [6517982](https://horizon-testnet.stellar.org/transactions/b20ad431a78021a713b50c0ca04cd78cdb5472b72e5cf3035e030e88b653cb2a) 장부 동기화. 세 단계 모두 LLTV 초과를 확인함
- 각 청산 직전 다시 평가함. C를 정산해도 A·B, B를 정산해도 A의 채무가 유지됨. 각 단계의 중복 청산 시뮬레이션은 #124로 거절됨
- 각 단계의 대여 현금이 이미 지급돼 하위 유휴 현금은 0임. 테스트 청산인이 전액을 납부했으며 수령한 담보의 평가액이 상환액보다 작을 수 있음. 실제 시장에서의 청산 유인은 별도 검토 대상임

| 마켓 | 청산 납부 USDC | 수수료 | 수령 담보 | 환매 USDC | 청산 | 환매 |
|---|---:|---:|---:|---:|---|---|
| QC | 57.0003838 | 0.0000383 | 75.0000000000000 B 지분 | 60.0003455 | [6517984](https://horizon-testnet.stellar.org/transactions/fe14f36de9e9c3fbec0b99b7e66ff99f908446542678b8dd7b94b348076ba15a) | [6517994](https://horizon-testnet.stellar.org/transactions/f61353fffb70bd5d98dc8acc7bc63c0dac3b7ffa8d50d8cdf05a9f04ed798e72) |
| QB | 75.0005108 | 0.0000510 | 90.0000000000000 A 지분 | 75.0004598 | [6517986](https://horizon-testnet.stellar.org/transactions/832a661e54387e834dd80db41318fabf2053970e64ddf071df51155d89864a9f) | [6517993](https://horizon-testnet.stellar.org/transactions/740f17a0ad6828ba1ccc757a4db1c9f9ef1a78e75147f80bf342886daa92cd65) |
| QA | 90.0006198 | 0.0000619 | 40.0000000 WTGXX | 90.0005579 | [6517988](https://horizon-testnet.stellar.org/transactions/3a1fb2e5e4f33b10d8650272be4bee26d98c75edf58e36275f682f51093f6ab5) | [6517991](https://horizon-testnet.stellar.org/transactions/606b64baf780b61ba21ba0716969a8e67e097357089a0091cb5e119832b59c38) |

원장 6517994에서 두 체인의 누적 수수료는 0.0001702 USDC임. 각 체인의 최종 환매 직후 세 마켓 모두 미상환액·할당·지분 공급량·대여 볼트 현금이 0임

### 청산 전후 장부

클로백 후 담보 평가액은 A 40.0000000, B 40.0000000, C 40.0000001 USDC임. 동일한 기초 담보에 연결돼 있어 세 금액을 더해 회수 가능액으로 사용할 수 없음

| 조회 원장 | A 채무 | B 채무 | C 채무 |
|---|---:|---:|---:|
| 6517979 | 90.0006198 | 75.0005108 | 57.0003838 |
| 6517985 | 90.0006198 | 75.0005108 | 0.0000000 |
| 6517987 | 90.0006198 | 0.0000000 | 0.0000000 |
| 6517989 | 0.0000000 | 0.0000000 | 0.0000000 |

세 거래의 `liquidated` 이벤트에서 지급액·이전 담보·청산 사유와 마켓별 회계상 손실 0을 확인함. `fee_paid` 수령자와 금액이 일치함. A에서 청산인은 90.0006198 USDC를 지급하고 40 WTGXX를 받음. 가격 1.00에서 해당 거래만 보면 수령 가치가 지급액보다 50.0006198 USDC 작음

## 단계별 자원

공개 Testnet RPC 영수증의 core_metrics 실측값임. 2026-12-30 Testnet 설정의 거래당 한도는 명령 400,000,000개, 메모리 41,943,040바이트, 전체 접근 키 400개, 쓰기 200개, 디스크 읽기 200,000바이트, 쓰기 132,096바이트임

| 호출 | 명령 수 | 메모리 B | 읽기 / 쓰기 건 | 읽기 / 쓰기 B | 수수료 XLM |
|---|---:|---:|---:|---:|---:|
| MAOpen | 27,885,364 (7.0%) | 10,489,641 (25.0%) | 45 / 11 | 384 / 3696 | 0.0351342 |
| MBOpen | 56,276,978 (14.1%) | 16,924,255 (40.4%) | 63 / 11 | 384 / 3676 | 0.0456285 |
| MCOpen | 82,095,623 (20.5%) | 22,667,520 (54.0%) | 75 / 11 | 384 / 3676 | 0.0466799 |
| recovered | 74,940,751 (18.7%) | 20,942,159 (49.9%) | 68 / 9 | 240 / 3384 | 0.0053384 |
| QAOpen | 27,907,753 (7.0%) | 10,481,102 (25.0%) | 44 / 11 | 240 / 3696 | 0.0176392 |
| QBOpen | 56,294,988 (14.1%) | 16,924,255 (40.4%) | 63 / 11 | 384 / 3676 | 0.0456521 |
| QCOpen | 82,094,740 (20.5%) | 22,667,520 (54.0%) | 75 / 11 | 384 / 3676 | 0.0467045 |
| QCLiquidate | 52,133,905 (13.0%) | 18,083,696 (43.1%) | 65 / 10 | 356 / 3044 | 0.0087010 |
| QBLiquidate | 44,188,917 (11.0%) | 16,385,831 (39.1%) | 54 / 10 | 356 / 3044 | 0.0082386 |
| QALiquidate | 26,702,679 (6.7%) | 11,430,901 (27.3%) | 40 / 10 | 356 / 3064 | 0.0046724 |

WASM 표본에서는 C 추가 차입과 A 보충을 묶은 배치가 명령 90,268,481개(22.6%), 메모리 24,766,514바이트(59.0%)를 사용함. 모든 가능한 배치의 최댓값을 보장하지 않음
