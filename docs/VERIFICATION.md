# Vise Protocol — Verification, Reconciliation & Benchmarks

Back to [`README.md`](../README.md) · [`SUBMISSION.md`](../SUBMISSION.md)

---

## 1. Verified Jupiter Perps `Custody` Byte Offsets

All offsets, scaling factors, borrow-lend debt adjustments, and ceiling rounding rules in [`programs/vise/src/adapters/jupiter.rs`](../programs/vise/src/adapters/jupiter.rs) were empirically derived from the live mainnet IDL (`anchor idl fetch PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`), `jup-ag/docs`, and raw mainnet `Custody` account bytes saved under [`data/fixtures/`](../data/fixtures/reconciliation_report.json).

**`Custody` Account Layout (`Borsh len = 1,117`B, SOL/USDC allocated `2,000`B):**

| Field | Type | Byte Offset | End | Verified Mainnet Observation |
| --- | --- | ---: | ---: | --- |
| `discriminator` (`sha256("account:Custody")[..8]`) | `[u8; 8]` | `0` | `8` | `01b830515d833f91` |
| `pool` | `Pubkey` | `8` | `40` | `5BUwFW4nRbftYTDMbgxykoFWqWHPzahFSNAaaaJtVKsq` (`protocolShareBps = 2500`) |
| `mint` | `Pubkey` | `40` | `72` | SOL `So111...112` / USDC `EPjFW...t1v` |
| `assets.owned` | `u64` LE | `222` | `230` | Active Custody pool owned tokens |
| `assets.locked` | `u64` LE | `230` | `238` | Active Custody pool locked tokens |
| `fundingRateState.cumulativeInterestRate` | `[u8; 16]` LE (`u128`) | `262` | `278` | Scaled by `RATE_POWER = 10^9` |
| `fundingRateState.lastUpdate` | `i64` LE | `278` | `286` | Unix timestamp of last lazy accumulator update |
| `fundingRateState.hourlyFundingDbps` | `u64` LE | `286` | `294` | `0` on all 6 mainnet Custodies (guarded in `parse_custody_bytes`) |
| `jumpRateState.minRateBps` | `u64` LE | `352` | `360` | SOL: `1000` (`10%`) · USDC: `0` (`0%`) |
| `jumpRateState.maxRateBps` | `u64` LE | `360` | `368` | SOL: `15000` (`150%`) · USDC: `1500` (`15%`) |
| `jumpRateState.targetRateBps` | `u64` LE | `368` | `376` | SOL: `3500` (`35%`) · USDC: `850` (`8.5%`) |
| `jumpRateState.targetUtilizationRate` | `u64` LE | `376` | `384` | SOL: `800_000_000` (`80%`) · USDC: `900_000_000` (`90%`) |
| `debt` | `[u8; 16]` LE (`u128`) | `1004` | `1020` | Active borrow-lend debt (`$101.89M` on live USDC Custody) |
| `borrowLendInterestsAccured` | `[u8; 16]` LE (`u128`) | `1020` | `1036` | Subtracted before `debt_tokens = div_ceil(debt - accrued, 10^9)` |

---

## 2. Exact Mainnet Reconciliation Proof (`0` Micro-USDC Error)

Full JSON evidence: [`data/fixtures/reconciliation_report.json`](../data/fixtures/reconciliation_report.json).

1. **Single-Step Mainnet Custody Extrapolations (`div_ceil` on slope and interval accrual):**
   - SOL Custody (`dt = 5s`, `4s`, `3s`): `1088426126 -> 1088426147 -> 1088426164 -> 1088426177` — **`0` accumulator units error, `0` micro-USDC error**.
   - USDC Custody with `$101.89M` active borrow-lend `debt` (`dt = 2s`): `255539215 -> 255539219` — **`0` accumulator units error, `0` micro-USDC error**.
2. **Real Mainnet Paid `fundingFeeUsd` Position Events (Position `GtEbykrwLsDYhCGGdC6DUSjfYZdRPcAUMAoH3VYvRQVh`, `preSizeUsd = 27,724,215,589`):**
   - [`5DLYRhJx...JACNAW` ↗](https://solscan.io/tx/5DLYRhJxh6ShrBrgP2wU7sTzc7EaiobCp82iyFptzxJgi14Y4FEzUJfUWNwoTt2pUc8b4D7uAU7V2LNtsqJACNAW) (`30s`, `Δ = 125`): actual **`3,466` uUSDC** vs computed **`3,466` uUSDC** (`floor` would be `3,465`, confirming `div_ceil`), **error = `0` uUSDC**.
   - [`4DjwZQgo...EvV8EA` ↗](https://solscan.io/tx/4DjwZQgoWRisPqRNDVke217AZqRLk8rHBMPqv4KGFtcMGMeZBxrgpf4Yx3nkeZ1CSoC6rikChtBAbvGqkGEvV8EA) (`900s`, `Δ = 3,810`): actual **`105,630` uUSDC** vs computed **`105,630` uUSDC** (`floor` would be `105,629`), **error = `0` uUSDC**.
3. **30-Day Cached History ([`data/sol_borrow_history_30d.json`](../data/sol_borrow_history_30d.json)):** ByKaranteli `/api/public/jupiter?base=SOL&days=30` responded `HTTP 401 key_required`; Gate 1 fallback scanned **349,885** live mainnet SOL-collateral `Position` accounts (**2,514** unique on-chain anchors) to cache **720** real hourly points (`min 12.87%`, `max 14.46%`, `mean 13.54%` APR).

---

## 3. Five Exact Solvency Invariants

Every instruction transition is verified against five strict integer equalities (zero dust, zero rounding leakage):

1. **Pre-Settlement Vault Exactness:** `settlement_vault.amount == R_max * total_sets_outstanding`
2. **Pre-Settlement Supply Symmetry:** `long_mint.supply == short_mint.supply == total_sets_outstanding`
3. **Post-Settlement Vault Exactness:** `settlement_vault.amount == remaining_long * payout_long + remaining_short * payout_short` (draining to exact `0`)
4. **CLOB Escrow Conservation (Active & Settled):** Each of the 3 CLOB escrow vaults (`USDC`, `Rate Long`, `Rate Short`) equals `sum(active_orders_escrowed) + sum(embedded_maker_claim_ledgers)`
5. **Zero-Sum Settlement Conservation:** `payout_long + payout_short == R_max` across zero, boundary (`1` uUSDC, `R_max - 1`), normal, exact-cap, and cap-breaching outcomes

---

## 4. Verified Test Suite, Fuzzing & Adversarial Results

- **Unit + 10,000-Sequence Multi-Actor Invariant Fuzz (`cargo test`):** `15/15` passed (`5,073` Secondary + `11,550` Atomic Mint-Match + `367` Atomic Merge-Match = `16,990` fills; all 4 vaults and both mints drained to `0`; `0` micro-USDC actor conservation drift).
- **Compiled-SBF `LiteSVM` Suite (`pnpm test:svm`):** `7/7` passed:
  - Cloned real mainnet SOL Custody full lifecycle draining `settlement_vault` to exact `0`
  - Zero-sum & zero-payout burn tests across 6 rate regimes
  - Devnet mirror end-to-end + `105s` midpoint `50%` linear bounty decay + `200s` `late_settled`
  - All 8 `(taker_intent, maker_intent)` CLOB crossing pairs + post-settlement `cancel_order` / `claim_proceeds` / full 4-vault drain to `0`
  - Adversarial suite (zero qty, `< min_order_qty`, bad prices `0 / R_max / u64::MAX`, `u64` overflow, forged Custody owner, SPL vs Token-2022 mismatch, early/duplicate settle, `OrderBookFull`, and `MAX_LEDGER_ENTRIES = 16` ledger-slot squatting defeated via auto-eviction & permissionless `claim_for`)
  - **1,000 Randomized Multi-Actor Sequences Executing the Compiled SBF Binary in `LiteSVM`:** all 5 invariants + exact `0` vault drain + `0` micro-USDC leak verified at 100% of steps (`45` Secondary + `459` Mint-Match + `1` Merge-Match)

---

## 5. 8-Fill SBF Compute-Unit Benchmarks

Measured in `LiteSVM` on compiled `vise.so` (`MAX_FILLS_PER_TX = 8`, 8 distinct maker wallets, CPIs batched outside the matching loop via `ExecutionPlan`):

- **8-Fill Secondary Sweep:** **`25,349` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)
- **8-Fill Atomic Mint-Match Sweep:** **`35,177` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)
- **8-Fill Atomic Merge-Match Sweep:** **`35,236` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)

*(at most `~17.6%` of Solana's `200,000` CU default per-instruction allocation (`1.4M` CU max per transaction).)*

---

## 6. How to Run All Tests Locally

```bash
# 1. Build SBF v0 binaries (required for LiteSVM + Devnet compatibility)
pnpm build:sbf

# 2. Run Rust unit tests + 10,000-sequence invariant fuzz
cargo test -- --nocapture

# 3. Run full compiled-SBF LiteSVM lifecycle, adversarial, CU benchmark & 1,000-sequence fuzz
pnpm test:svm -- --nocapture

# 4. Standard production Next.js build (burner wallet strictly dead-code-eliminated)
pnpm --filter vise-app build

# 5. Playwright Chromium Devnet E2E (fresh 0-SOL/0-USDC wallet using real faucet-authority.json)
NEXT_PUBLIC_DEVNET_BURNER=true pnpm --filter vise-app build
TEST_USDC_MINT_AUTHORITY_KEYPAIR="$(cat keypairs/faucet-authority.json)" pnpm --filter vise-app test:e2e
```
