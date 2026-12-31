# radius-stellar

Fixed-term repo markets on Stellar, built with Rust and Soroban smart contracts.

A lender supplies cash to one borrower until a fixed maturity. The borrower pledges collateral, such as WTGXX, and draws cash at a fixed APR. The lender receives shares in the market's lending vault and can pledge those shares to borrow in another market.

The local sandbox uses mock USDC, USDM1 and WTGXX. The [Stellar Testnet asset deployment](#stellar-testnet-assets) registers USDC and USDM1 for lending and WTGXX as collateral.

## Background

The EVM version of [repo-market](https://github.com/radiusxyz/repo-market) uses the Ethereum Vault Connector (EVC) to coordinate a draw. On Stellar, [`RepoRouter`](contracts/repo_router/src/contract.rs) coordinates the draw and schedules the final collateral checks. Two rules explain the call order.

- **No cross-contract reentry.** The [Soroban host](https://docs.rs/soroban-env-host/latest/src/soroban_env_host/host/frame.rs.html#1150-1181) rejects `A → B → A` while the first invocation of A is active, even if the second call only reads state. Once A returns, the same transaction can call it again.
- **One operation per smart contract transaction.** A [Stellar contract invocation](https://developers.stellar.org/docs/learn/fundamentals/transactions/operations-and-transactions) uses a single `InvokeHostFunction` operation. That operation can make many nested calls.

| Design choice | repo-market (EVM) | radius-stellar (Soroban) |
|---|---|---|
| Schedule a check | [`borrow`](https://github.com/radiusxyz/repo-market/blob/6acd39b2970518b07f6bade1cbc3ade40a59b0b7/src/market/modules/MarketBorrowing.sol#L51-L72) calls back into the active EVC to request a check. The market guards `borrow` itself with `nonReentrant`. | The router collects affected markets before and after the draw. Each vault call returns before the router asks a market to read that vault. |
| Combine actions | The EVC runs [`checkAccountStatus`](https://github.com/radiusxyz/repo-market/blob/6acd39b2970518b07f6bade1cbc3ade40a59b0b7/src/market/Market.sol#L186-L201) at the end of a call or batch. | `RepoRouter.open` bundles a draw into one invocation. For custom sequences, `RepoRouter.batch` accepts 1–16 supported actions. The router sets this limit. |
| Authorize a draw | The market borrows on behalf of the account identified by the EVC. | Both [`lock`](contracts/collateral_vault/src/contract.rs#L255-L266) and [`open_position`](contracts/repo_market/src/contract.rs) use `require_auth` to verify the configured router and the holder. |

## Architecture

The lender funds the lending vault. The borrower pledges assets in a separate collateral vault and draws cash through the router. The market tracks the debt and releases the pledge once a payer settles it in full at or after maturity.

[Lender view](#lender-view) · [Borrower view](#borrower-view) · [One draw, in call order](#one-draw-in-call-order)

![One repo market from creation to repayment. MarketFactory creates an entry in the shared RepoMarket and deploys a dedicated LendingVault. RepoRouter coordinates the borrower’s collateral vault and the market. LendingVault pays the borrower directly.](.github/diagrams/architecture.svg)

**How to read the three maps**

| Arrow | Meaning | Direction |
|---|---|---|
| Solid blue | Contract call | Caller to the contract that executes the named function |
| Dashed purple | Contract deployment | Factory to the contract it creates |
| Solid green | Asset transfer | Sender to recipient of cash or collateral |

Each map spans several transactions. A green arrow from `LendingVault` to the borrower shows payment of the loan principal. It does not imply a callback into the borrower.

- **Markets.** Each approved `MarketFactory` deploys one shared `RepoMarket` per code version. Each market has a separate persistent entry, keyed by ID, and its own `LendingVault` for cash and shares. `MarketRegistry` records the factory, engine and vault for that ID.
- **Collateral.** `CollateralVaultFactory` deploys one vault per owner and collateral asset. A vault can lock separate portions of its shares for different markets.
- **Router.** `RepoRouter` can deposit collateral, lock shares, draw cash and check every affected position in one transaction. If any check fails, the entire transaction rolls back.
- **Config.** `ProtocolConfig` sets lending policies, collateral profiles and loan-to-value (LTV) limits by depth. The factory copies the applicable terms into each new market. Changing the defaults leaves existing terms in place.
- **Shared services.** `ParticipantRegistry` checks who may enter. `PriceAdapter` values WTGXX in the market’s cash asset using the same mock feed as the NAV check. `NavOracle` supplies the net asset value (NAV) used to decide whether deposits and draws can proceed.

### Lender view

The lender interacts directly with [`LendingVault`](contracts/lending_vault/src/contract.rs) to fund the market and redeem shares. The vault requires the configured engine’s authorization and a matching market ID to pay out or settle a debt.

![The lender creates a market through MarketFactory and deposits cash into LendingVault. RepoMarket directs the vault to pay the borrower and collect repayment.](.github/diagrams/architecture-lender.svg)

- **Fund before maturity.** The designated lender uses `deposit` to specify cash or `mint` to specify the desired `rlVault` shares. The vault checks the share recipient and the NAV range.
- **Recover cash.** Use `withdraw` for a cash amount or `redeem` for a share count. Idle cash can be withdrawn before maturity. Check `max_withdraw` or `max_redeem` first because outstanding loans can limit liquidity.

### Borrower view

The borrower holds collateral in a [`CollateralVault`](contracts/collateral_vault/src/contract.rs) and uses [`RepoRouter`](contracts/repo_router/src/contract.rs) to borrow against it. The vault tracks which `rcVAULT` shares are free and which are locked for each market.

![The borrower uses RepoRouter to pledge collateral and draw cash. Full repayment releases this market’s lock. A separate router withdrawal returns the collateral to the borrower.](.github/diagrams/architecture-borrower.svg)

- **Prepare and draw.** Reuse the vault for this owner and asset, or call `CollateralVaultFactory.deploy` once. `RepoRouter.open` can deposit assets, lock shares and draw cash in one transaction. Use `top_up` to add collateral without borrowing more.
- **Release the pledge.** At or after maturity, any payer can call `RepoMarket.repay` for the full debt. The market unlocks only its own allocation. The assets stay in the vault.
- **Recover collateral.** Use `RepoRouter.withdraw` for an asset amount or `RepoRouter.redeem` for a share count. Only free shares can be used. The router checks all affected markets before the exit commits. Both take a market with that collateral. `withdraw_free` and `redeem_free` take the collateral asset instead, so they also work before any such market is registered.

### One draw, in call order

![RepoRouter.open locks collateral, opens the position, syncs the vault and checks affected markets. Each step returns before the next begins.](.github/diagrams/call-order.svg)

For a draw with new collateral, `CollateralVault.lock` has already returned when `RepoMarket.open_position` reads `CollateralVault.allocation`. After the market returns, the router syncs the vault and calls [`check_account_status`](contracts/repo_router/src/validation.rs) for each affected market. If any check fails, the lock, debt and cash transfer all roll back together.

## How a market works

![Market lifecycle](.github/diagrams/market-lifecycle.svg)

- **Create.** The lender authorizes `MarketFactory.create_market(request)`. The request can name a borrower. Otherwise, the first successful draw fixes the borrower for the life of the market.
- **Fund.** Only the designated lender can deposit cash into `LendingVault`. Each deposit issues `rlVault` shares to that lender.
- **Draw.** The borrower prepares a collateral vault and calls `RepoRouter.open`. The first draw must meet both the minimum principal and the minimum fraction of available cash. Later draws can reuse locked collateral or add more. Both initial and additional draws require the ledger time to be strictly earlier than `config(market_id).borrow_closes_at`.
- **Accrue interest.** New deployments use ACT/365 Fixed for USDC and USDM1. The administrator can select ACT/360 per lending asset. Each market keeps the basis it had at creation. Each draw earns simple interest from its own draw time to maturity. `debtOf(market_id, account)` reports debt accrued so far. `position(market_id, account).due` gives the full amount due at maturity.
- **Repay.** At the exact maturity timestamp, deposits close, interest stops and full repayment opens. Any payer can authorize `RepoMarket.repay(market_id, account, payer)`. Early and partial repayment are unsupported.
- **Exit.** Repayment clears the position and unlocks that market's collateral. The borrower can then withdraw the released assets. The lender can redeem vault shares for available cash, including interest net of protocol fees.

Each market fixes its protocol fee rate and recipient at creation. Changes to `ProtocolConfig.set_fee` apply only to future markets. Repayment and liquidation pay any nonzero fee to the original recipient. If the transfer fails, the entire transaction reverts. The debt and collateral lock remain in place. Restore the recipient’s ability to receive the cash asset before resubmitting the original transaction. A zero fee skips the transfer. [Recipient checks and recovery](contracts/protocol_config/README.md#수수료-지급과-장애-대응) · [Testnet trustline checks](tests/src/wallet_check/README.md)

### Market terms

The [creation request](packages/repo_types/src/lib.rs) has eleven fields. `MarketFactory.create_market` returns `(market_id, lending_vault)`. The ID has the Stellar address format and serves as a storage key. Resolve the callable address with `MarketFactory.market_engine(market_id)` or `market_info(market_id).engine` before invoking the engine. Pass the same ID as the first argument to market operations and use it to filter events.

**Deployment compatibility.** This ABI requires a fresh deployment of the connected contracts and updated client bindings. Existing deployments keep their original ABI and balances. New code versions leave earlier markets on their original engine. The [isolation tests](tests/src/singleton.rs) cover cross-market authorization and the [TTL tests](tests/src/ttl.rs) cover independent renewal and restoration.

| Fields | How to set them |
|---|---|
| `lender`, `designated_borrower` | Supply the lender address. Leave the borrower unset for an open first draw. |
| `asset`, `collateral`, `collateral_market` | Choose a listed cash SAC and collateral. For a base asset, leave the lower market unset. For lending shares, name their issuing market. |
| `maturity` | The lender selects a future Unix timestamp in seconds for a base market. A re-pledge must match the lower market's maturity. The remaining term must fit `max_term` in both cases. |
| `apr` | The lender chooses a rate for each market from 1 through `max_apr` in whole basis points. For example, 7.25% is 725 bps. |
| `borrow_ltv`, `min_first_draw_bps` | Use 1–10,000 basis points. The borrow LTV must fit the limit for this asset and depth and stay below the LLTV. |
| `borrow_window` | For a base market, specify 1 to `maturity - grace_period - creation_time` seconds, inclusive. For a re-pledge, pass 0 to inherit the original duration. |
| `grace_period` | On a base market, set the seconds between maturity and the opening of liquidation for nonpayment, within the configured bounds. On a re-pledge market, pass 0 to inherit the lower market's value. |

The factory uses the creation ledger timestamp to set `borrow_closes_at = min(creation_time + borrow_window, maturity - grace_period)`. Each re-pledge starts its own clock. Creation fails if no time remains. Funding or drawing later never extends the cutoff. Collateral top-ups stay available after it. The same grace period (600 to 2,592,000 seconds, subject to policy) sets the minimum gap before maturity and the delay before nonpayment liquidation. Legacy deployments retain their original maturity cutoff.

The administrator sets the [term and APR limits](contracts/protocol_config/README.md#최대-만기-기간) in `ProtocolConfig`. The deployment scripts start with 365 days and 10,000 bps (100% APR). The lender signs the chosen terms. The frontend checks the current limits before signing, and `MarketFactory` checks them again at creation. Later changes to either limit leave existing maturities, rates and repayment obligations intact.

The administrator sets `liquidation_ltv` and `liquidation_discount_bps` together in `ProtocolConfig.set_collateral`. The LLTV must exceed every configured borrow limit for the collateral. The LLTV plus the discount cannot exceed 10,000 bps. Omit `liquidation_ltv` from market creation requests.

Each base market fixes the profile's LLTV and discount plus the protocol's lender priority period at creation. A re-pledge inherits these terms from the lower market even after a policy change. The current depth-specific borrow limit still applies. `liquidation_opens_at()` returns maturity plus the grace period, and `public_liquidation_opens_at()` adds the lender priority period. Repayment still opens at maturity.

### Borrow limit and NAV

A draw succeeds only if the **debt due at maturity** is strictly below the borrow limit. The market keeps the price ratio through the comparison, with LTV in basis points.

```text
debt_due × 10,000 < quoted_collateral_value × borrow_ltv_bps
```

For example, at $1 per token, the local adapter values 1,000 mock WTGXX at 1,000 mock USDC. At 92% LTV, the limit is 920 USDC. A 900 USDC draw at 6% APR for 30 days on ACT/365 Fixed owes 904.4383562 USDC at maturity and passes this check. A debt of exactly 920 USDC fails.

- **Valuation.** The default adapter converts WTGXX to cash using the ratio of WTGXX/USD to the cash asset’s USD price. The mock feed initializes USDC and USDM1 at $1 each and updates them independently. For pledged shares, the market adds available cash to the smaller of the lower market’s net accrued receivable and collateral value. It applies the vault’s virtual asset and share offsets before valuing the pledged fraction.
- **NAV range.** New mock deployments require WTGXX NAV between $0.95 and $1.02 inclusive for deposits, share mints and every draw. Observations may be at most 72 hours old. A missing, future-dated, stale or out-of-range NAV blocks new funding and makes `max_deposit` and `max_mint` return zero. During a NAV outage, borrowers can still repay at maturity and lenders can still [withdraw or redeem](contracts/lending_vault/README.md#진입출구) subject to the usual liquidity and authorization checks.
- **Valuation bounds.** The mock adapter accepts $0.80–$1.02 for WTGXX and $0.98–$1.02 for each cash asset. A missing, stale or out-of-range price blocks draws and liquidations that require it. Repayment and maturity settlement fully covered by lower-vault cash remain available. [Price policy and recovery](contracts/price_adapter/README.md)
- **Source changes.** The owner can propose a source, wait for the configured delay, approve it and activate it. All markets using that `NavOracle` then read the new source while retaining their own NAV limits. This does not switch the feed pinned in each market’s price adapter. Check that both sources stay aligned before activating a change.

## Vaults and shares

![Two funded positions. Ben lends to Alice in market 1 and pledges his lending shares to borrow from Cara in market 2.](.github/diagrams/vaults-and-shares.svg)

- **Collateral shares (`rcVAULT`).** The owner receives non-transferable shares for deposits. Locking shares allocates collateral to a market. Only free shares can be withdrawn or redeemed. A net shortfall burns free shares first. Only the excess reduces the value of pledged shares in proportion to their allocations.
- **Lending shares (`rlVault`).** A share represents a proportional claim on accounted cash plus accrued debt, less fees. Redemptions depend on available cash. An unpaid loan can leave the vault short of cash even when its shares have value.
- **Collateral chain.** The base market has depth 1. Ben can deposit his market 1 lending shares into his own collateral vault and pledge them in market 2. The next market must use the same lending asset, router and maturity, inherit the base NAV policy and set a strictly lower borrow LTV. The maximum depth is 3.

| Amount | Decimals | Example |
|---|---|---|
| Stellar asset | 7 | 1 USDC = `10000000` units |
| Lending shares | 13 | 1 `rlVault` = `10000000000000` units |
| Collateral shares | Underlying decimals + 6 | 13 for WTGXX, 19 for pledged `rlVault` |

Use `withdraw` to specify the amount of underlying assets to receive. Use `redeem` to specify the number of shares to burn.

## Eligibility and KYC

- **Cash lenders.** Only the designated lender can fund a market. On every level, the lender needs authorization for the market's cash asset (USDC or USDM1) to create the market, fund it and receive its shares. Lending requires neither WTGXX authorization nor a Radius KYC/KYB record. After full repayment, the lender can redeem the shares for cash including repo interest net of protocol fees.
- **Collateral recipients.** Lending grants no right to receive WTGXX directly. A liquidation recipient taking WTGXX must have WTGXX SAC authorization and a valid collateral approval record.
- **Borrowers.** The factory checks a designated borrower at creation. Each draw requires authorization from the base collateral SAC and a current KYC/KYB record in `PermissionAdapter`. This also applies when a lender uses shares as collateral in another market.
- **New openings.** `can_lend` and `can_borrow` both enforce the openings pause. The legacy `can_enter` retains the borrower checks.

![Borrower eligibility and the openings pause](.github/diagrams/eligibility.svg)

- **Issuer authorization.** The Stellar Asset Contract (SAC) exposes `authorized(participant)`. For a wallet holding an issuer-controlled asset, creating a trustline and obtaining the issuer's approval are separate steps.
- **Radius approval.** The designated updater records KYC approval for a participant and base SAC in `PermissionAdapter`. Both `is_address_whitelisted` and the compatibility method `is_approved` return false for missing, revoked or expired records.
- **Existing debt.** A pause or expired KYC record does not prevent collateral top-ups or repayment. The issuer's transfer restrictions still apply to any asset movement.

A wallet marked Approved in WisdomTree Connect does not establish either on-chain result by itself. See [PermissionAdapter](contracts/permission_adapter/README.md) for the read-only query and [the Sandbox checklist](https://github.com/radiusxyz/repo-market-stellar/issues/65) for integration progress.

## Liquidation

**Liquidation eligibility is evaluated per market.** After an issuer clawback, anyone can call `RepoRouter.sync_and_assess(holder, collateral)`. It syncs the vault, absorbs the shortfall with free collateral and checks all allocations if a loss remains. The SAC does not call the router automatically.

- `RepoMarket.liquidation_status(market_id, holder)` compares P2 with the current allocation value in cash units. The position crosses its LLTV when `P2 × 10,000 > collateral_value × liquidation_ltv`. Equality stays within the threshold. Outstanding debt with zero allocated collateral qualifies.
- A failed market evaluation returns an unavailable entry in the router report. Retry with `assess_vault` after prices recover or if the vault was already synced. An empty report from `sync_and_assess` means no new allocation loss triggered a check.
- The [two-market test](tests/src/vault_connector/clawback.rs) covers separate thresholds, debt preservation and full collateral loss.

**Direct liquidation runs through the router.** Read the fixed threshold from `MarketConfig.params.liquidation_ltv` for the market being assessed. For example, after a profile change from 95% to 94%, a new base market uses 94% while a new re-pledge of the original market’s shares inherits 95%.

1. Read `RepoMarket.position_health(market_id, holder)` for both limits and health factors. Call `RepoRouter.liquidation_precheck(market, request)` before requesting a signature. Only `Ready(quote)` can proceed. `Blocked(reason, quote)` includes a quote for diagnosis. `Rejected(reason)` has no quote. If the reason is `CheckFailed`, check the data sources before retrying.
2. The liquidator authorizes `RepoRouter.liquidate(market, request)` with a recipient, maximum cash, maximum shares and minimum collateral receipt. The router verifies the market and the market recalculates the quote. Margin breaches bypass lender priority. For nonpayment, the lender can act after the grace period and eligible third parties after the priority period.
3. Withdraw available lower-vault cash first. Cover the balance with current-market shares and cash. Transfer collateral only up to the allocation, pay any protocol fee, release the remainder and close the position atomically.

An exhausted allocation still requires full payment. The legacy market entry points `liquidate` and `settle_exhausted` remain disabled. See the [local settlement tests and accounting examples](tests/src/liquidation/README.md). These changes require a fresh deployment. See the [external Keeper integration guide](contracts/repo_router/README.md#외부-keeper-연결) for the request, response and reason codes.

## Contracts

| Folder | Contents |
|---|---|
| [`market_factory`](contracts/market_factory/), [`market_registry`](contracts/market_registry/) | Market ID registration, versioned engine and vault deployment, factory approval and share provenance |
| [`repo_market`](contracts/repo_market/) | Borrower selection, debt, maturity, repayment and protocol fee calculation |
| [`repo_router`](contracts/repo_router/) | Atomic draws, top-ups, collateral exits and batches of up to 16 actions |
| [`collateral_vault_factory`](contracts/collateral_vault_factory/), [`collateral_vault`](contracts/collateral_vault/) | Owner and asset lookup, custody, share accounting and market allocations |
| [`lending_vault`](contracts/lending_vault/) | Cash, loan receivables, lending shares, withdrawals and immediate fee payment |
| [`protocol_config`](contracts/protocol_config/) | Asset listings, day-count conventions, limits and fee policy |
| [`participant_registry`](contracts/participant_registry/), [`permission_adapter`](contracts/permission_adapter/) | Entry checks, issuer authorization and expiring KYC records |
| [`fixed_price_adapter`](contracts/fixed_price_adapter/) | Optional fixed-ratio valuation for legacy markets and regression tests |
| [`price_adapter`](contracts/price_adapter/) | Default collateral and liquidation valuation from the shared SEP-40 price feed |
| [`nav_oracle`](contracts/nav_oracle/), [`price_feed_adapter`](contracts/price_feed_adapter/) | NAV source selection and SEP-40 USD feed validation |
| [`repo_types`](packages/repo_types/), [`tests`](tests/) | Shared types, contract clients, arithmetic and cross-contract tests |

Every contract folder uses the same source layout. `lib.rs` only declares the modules. `contract.rs` holds the contract type and all entry points. `storage.rs` holds the keys, stored types and TTL constants. `errors.rs` names the contract's error type, which is either its own codes or the shared protocol errors from [`repo_types`](packages/repo_types/src/lib.rs). `events.rs` and `dependencies.rs` hold the events and the clients of other contracts where a contract has them. Larger contracts add feature modules such as `accounting.rs`, `liquidation.rs` and `valuation.rs`. Unit tests stay in `test.rs`.

The standard build produces 14 protocol WASMs and the [mock price feed](mocks/integration_price/) used in integration tests. The default deployment uses 13 protocol WASMs, including [`price_adapter`](contracts/price_adapter/), and rebuilds the mock feed. It omits the optional fixed-ratio adapter.

New deployments support [restricted upgrades](tests/src/upgrades.rs). Only `PermissionAdapter` and `NavOracle` can replace their code after at least 24 hours. Changes to shared adapters can affect existing markets. `MarketFactory` selects a versioned code pair for new markets. Existing markets and vaults keep their code.

## Keepers

The contracts extend storage TTL when they are used, and six of them expose a permissionless `keep_alive` entry point. Entries and code that nobody touches still need an off-chain keeper to extend or restore them. Liquidation also requires a submitted transaction.

The keeper (`radius-keepers`) is no longer part of this repository. It moved to the operator repository `repo-market-operator-stellar`, which is private. The contract side is covered here by the [TTL tests](tests/src/ttl.rs).

## Build and test

Install Rust through rustup, Stellar CLI 30.0.1, Make, jq, curl and shasum. The [toolchain file](rust-toolchain.toml) selects Rust 1.91.1 and the `wasm32v1-none` target.

`make build`, `make test` and the deployment scripts require Stellar CLI 30.0.1. The CLI embeds its version in each WASM file, so changing versions changes the hashes.

```bash
git clone https://github.com/radiusxyz/repo-market-stellar.git
cd repo-market-stellar
```

Each contract has its own Cargo manifest. Fetch the test dependencies on a fresh checkout because the test runner uses Cargo's offline mode.

```bash
cargo fetch --locked
make build
```

```bash
make test

# Offline checks for WASM interfaces and Testnet asset addresses
make test-deployment
```

`make test` and `make protocol-test` build the WASMs and run `cargo test --workspace --locked --offline`. This includes the protocol contracts, Rust integration tests, wallet CLI and IntegrationPrice mock. The Rust test path leaves the reports unchanged.

### Targeted tests

| Command | Checks |
|---|---|
| `make test-wasm` | End-to-end calls across compiled Soroban contracts |
| `make test-auth` | Required signatures and rejected authorization paths |
| `make test-accounting` | Principal, interest, cash, shares and collateral allocations |
| `make test-rollback` | State restoration when a transaction fails |
| `make test-properties` | Randomized vault operations and arithmetic invariants |

## Deploy

### Stellar Local

Use [repo-market-sandbox-stellar](https://github.com/radiusxyz/repo-market-sandbox-stellar/blob/main/docs/stellar-local.md) alongside this checkout. It runs Stellar Quickstart in Docker and needs Docker, `jq`, `curl` and `shasum`.

From the `radius-stellar` root, build the contracts and check the deployment tools.

```bash
make build
bash scripts/DEPLOY_LOCAL.sh --check
git clone https://github.com/radiusxyz/repo-market-sandbox-stellar.git ../repo-market-sandbox-stellar
cd ../repo-market-sandbox-stellar
cargo build --release
```

```bash
sb=./target/release/repo-market-sandbox-stellar
profile=profiles/stellar-local.yaml

"$sb" --profile "$profile" doctor
"$sb" --profile "$profile" start
"$sb" --profile "$profile" ready && "$sb" --profile "$profile" test all
"$sb" --profile "$profile" stop
```

The sandbox starts the node and calls [`DEPLOY_LOCAL.sh`](scripts/DEPLOY_LOCAL.sh). The script verifies the standalone network, funds development accounts, issues mock assets and applies lending, collateral and NAV policies. The local demo keys are publicly reproducible. Never fund them on a public network.

The sandbox keeps the v2 address book in `.sandbox/stellar-local/deployment/state.json` and the deployment journal in the adjacent `steps.json`. Run `start` again to resume an interrupted deployment. `stop` preserves the ledger and deployment files.

### Stellar Testnet with mock assets

[repo-market-sandbox-stellar](https://github.com/radiusxyz/repo-market-sandbox-stellar/blob/main/docs/stellar-testnet.md) deploys the contracts to Testnet with [`DEPLOY_TESTNET.sh`](scripts/DEPLOY_TESTNET.sh), keeps the public address book in git and starts [repo-market-frontend-stellar](https://github.com/radiusxyz/repo-market-frontend-stellar) with that address book. The deployer issues mock USDC, USDM1 and WTGXX, and the policies are those of the local deployment. From `repo-market-sandbox-stellar`:

```bash
sb=./target/release/repo-market-sandbox-stellar
profile=profiles/stellar-testnet.yaml

# Deploy only when setting up a new environment
"$sb" --profile "$profile" deploy
"$sb" --profile "$profile" start --frontend
```

### Stellar Testnet assets

The Sandbox profile selects the asset mode. Its public address book records each issuer under `issuers` and the corresponding Stellar Asset Contract (SAC) under `contracts`. The frontend and the sandbox must resolve the same three contract IDs.

| Address book key | Role | Issuer source |
|---|---|---|
| `contracts.cash` | USDC lending | [Circle Testnet](https://developers.circle.com/stablecoins/usdc-contract-addresses) |
| `contracts.usdm1` | USDM1 lending | Sandbox address book field `issuers.usdm1`. Publisher affiliation is unverified. |
| `contracts.collateral` | WTGXX collateral | [WisdomTree Connect Sandbox](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=sandbox) |

In Sandbox, select `profiles/stellar-testnet-wisdomtree.yaml` to use the [external-asset deployment](https://github.com/radiusxyz/repo-market-sandbox-stellar/blob/main/deployments/stellar-testnet-wisdomtree.json). This profile sets `STELLAR_TESTNET_ASSETS=wisdomtree` and disables `--fund`. The deployment script reads the three issuers and SACs from that public address book and validates them before signing. NAV and collateral valuation still use mock prices, even for external assets.

**Market readiness.** The Sandbox address book's `ready` flag describes deployment status. Borrowing requires issuer authorization for the borrower and the collateral vault, as well as a separate borrower approval in Radius.

### Testnet CLI

Use the [read-only Rust tool](tests/src/wallet_check/main.rs) to compare Horizon balances and trustlines with SAC authorization. Pass one or more public account addresses or set `STELLAR_TESTNET_ACCOUNTS`. Set `RADIUS_WALLET_BOOK` to an external-asset Testnet address book to check Radius eligibility. See the [wallet check guide](tests/src/wallet_check/README.md) for output fields and address book selection.

```bash
cargo run --locked --bin wallet-check -- "$PUBLIC_ADDRESS"
```

Run `make test-deployment` to test WASM interfaces and SAC validation with generated test issuers. Run `cargo run --locked --bin wallet-check -- --check-assets` to check the Sandbox address book offline. Both commands use `../repo-market-sandbox-stellar/deployments/stellar-testnet-wisdomtree.json` by default. Set `RADIUS_ASSET_BOOK` to an absolute path for a different checkout. Building contracts and running the tests require no Sandbox checkout.

A single [mock price update](scripts/README.md#nav-가격) changes both the NAV range check and collateral valuation in new default deployments. For example, at $0.83 per WTGXX, 100 WTGXX backs 83 USDC or 83 USDM1. The $0.95 floor blocks new entry. Liquidation eligibility depends on the debt and the market’s LLTV. Settlement requires a separate transaction. Existing markets keep their configured adapters.

## Documentation

- [Interactive implementation status and transaction flows](docs/visualizations/radius-stellar-browser.html#status) (Korean, open locally). The [test inventory](docs/visualizations/radius-stellar-browser.html#repository/generator) is a saved snapshot. Run `make test` for current results.
- [Original design and processing flows](https://carpal-coin-287.notion.site/Stellar-v0-0-1-4210727039a6806084a8e902dfc6b1a8) · [Deployment walkthrough](https://app.notion.com/p/40f0727039a6812395fce0d9957973fb) · [Maturity and liquidation roadmap](https://github.com/radiusxyz/repo-market-stellar/issues/63)

## Dependencies

Soroban SDK 30.1.0 and [OpenZeppelin Stellar Contracts](https://github.com/OpenZeppelin/stellar-contracts/tree/bb10b0a51dd331e6cacb6adf7bf87b706e413a12/packages/tokens). OpenZeppelin has not published a release for Soroban SDK 30, so [Cargo.toml](Cargo.toml) pins the upstream commit `bb10b0a`, which is later than release 0.8.0.

## License

[Apache-2.0](LICENSE). LendingVault links OpenZeppelin Stellar Contracts, which is released under the [MIT license](https://github.com/OpenZeppelin/stellar-contracts/blob/bb10b0a51dd331e6cacb6adf7bf87b706e413a12/LICENSE). The original Hello World example was based on [stellar/soroban-examples](https://github.com/stellar/soroban-examples).
