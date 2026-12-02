# Vise Protocol

**Zero-liquidation, fully collateralized perpetual borrow-rate strips on Solana — settled directly against Jupiter Perps' live on-chain `Custody` state.**

- **Zero External Oracles:** No Pyth, Switchboard, Chainlink, or centralized resolver. `vise` deserializes Jupiter Perps' live on-chain `Custody` account directly inside the settlement instruction.
- **Zero Liquidation Inside Vise:** Every strip pair (`1 Rate Long` + `1 Rate Short`) is 100% pre-collateralized in a segregated SPL Token USDC settlement vault by exact `R_max` micro-USDC before a single Token-2022 strip can exist.
- **Unified Atomic Mint-Matching Inline CLOB:** Directional USDC traders (`Buy Long` vs `Buy Short`) match directly in a single normalized Rate Long price space `[1, R_max - 1]`, atomically minting fresh complete sets into the settlement vault in one transaction (**`25.3k–35.2k` CU for 8 fills** across 8 distinct makers).
- **Empirically Reconciled to `0` Micro-USDC:** Verified against live Solana mainnet Jupiter Perps `Custody` byte layouts, active borrow-lend `debt` adjustments, single-step Custody updates, and real paid mainnet `fundingFeeUsd` events with **0 micro-USDC error**.
- **Devnet Demo vs. Mainnet Scope:** The live interactive Devnet demo runs on the isolated `vise-custody-mirror` byte-mirror (`adapter_version = 2`, mirroring live mainnet Custody state onto Devnet) with a 6-decimal Devnet Test USDC mint. **Mainnet-beta is currently read-only telemetry and reconciliation** (`adapter_version = 1` targets canonical mainnet Jupiter Perps Custodies directly).

---

## 1. The Structural Problem & Mechanism

Jupiter Perps charges leveraged traders a one-way variable hourly borrow fee paid to the JLP pool (`75%` JLP / `25%` protocol, verified from `jup-ag/docs` and live mainnet `Pool` bytes `protocolShareBps = 2500`) driven by a piecewise-linear utilization jump-rate curve:
- **Perpetual Traders** opening multi-day leveraged positions face unbudgetable carry drag whenever pool utilization spikes toward the curve kink (`80%` utilization on SOL Custody, scaling up to `150%` APR at `100%` utilization).
- **JLP Holders & Yield Desks** earn variable borrow-fee revenue alongside trading/liquidation fees and price exposure, with no native Solana-native derivative to trade the borrow-rate leg independently.

**How Vise Works:**
1. A Vise market is keyed deterministically by `(custody, epoch_start_seed)` and reads a single Jupiter Perps collateral `Custody` accumulator (`fundingRateState.cumulativeInterestRate`).
2. Each market specifies a fixed epoch duration, a fixed notional per contract (`$100`), and a basis-point rate cap (`cap_bps`), enforcing strict integer divisibility so `R_max = (notional_per_contract * cap_bps) / 10_000` is an exact whole number of micro-USDC (`>= 2`).
3. Depositing exact `qty * R_max` micro-USDC into the market's segregated SPL Token `settlement_vault` mints `qty` zero-decimal **Token-2022 `Rate Long`** tokens and `qty` zero-decimal **Token-2022 `Rate Short`** tokens (sole mint authority = `market` PDA, `freeze_authority = None`).
4. Rather than forcing traders to manually mint complete sets and dump the unwanted leg, Vise's unified inline CLOB maps all four intents (`BuyLong`, `SellLong`, `BuyShort`, `SellShort`) onto the implied `Rate Long` price `p_long in [1, R_max - 1]` and routes every crossing fill through one of three atomic engines:
   - **Atomic Mint-Match** (`BuyLong` × `BuyShort`): combines `p_long + (R_max - p_long) = R_max` per contract into `settlement_vault` and mints fresh strips directly to taker + maker ledger.
   - **Atomic Merge-Match** (`SellLong` × `SellShort`): burns opposing strips and releases exact `R_max` per contract from `settlement_vault` to taker + maker ledger.
   - **Secondary Fills** (`BuyLong` × `SellLong`, `BuyShort` × `SellShort`, etc.): swaps existing strips and USDC strictly inside CLOB escrow without touching `settlement_vault`.
5. At or after `epoch_end`, anyone can call permissionless `settle()`. Vise reads the live `Custody` account, extrapolates forward to `epoch_end` when `last_update <= epoch_end` (or records exact `settlement_drift_secs` without rewinding when `last_update > epoch_end`), pays a linearly decaying SOL keeper bounty (`100%` at `<= 30s`, `0%` at `>= 180s`, remainder refunded to creator), and locks exact zero-sum payoffs:
   - `payout_long = min(ceil((closing_rate - opening_rate) * notional / 10^9), R_max)`
   - `payout_short = R_max - payout_long`

---

## 2. Concrete Worked Example (Exact Numbers)

Consider the flagship **7-day `SOL-collateral longs`** market (`SOL Custody` `fundingRateState.cumulativeInterestRate`, verified mainnet floor `minRateBps = 1000` = `10.0%` APR ⇒ `~0.19%` minimum over 7 days):
- **Notional per contract:** `$100.00` (`100,000,000` micro-USDC)
- **7-day borrow-rate cap:** `150 bps` (`1.50%` over 7 days ≈ `78.21%` annualized)
- **Exact collateral ceiling (`R_max`):** `$100.00 × 150 / 10,000 = $1.50` (`1,500,000` micro-USDC) per contract
- **Hypothetical CLOB execution:** `Rate Long` trades at **`$0.25`** (`250,000` uUSDC, implying `13.04%` annualized borrow APR) and `Rate Short` trades at **`$1.25`** (`1,250,000` uUSDC) via an **Atomic Mint-Match** (`$0.25 + $1.25 = $1.50` exact into `settlement_vault`).

### Side A — Perpetual Trader Hedging a `$10,000` Jupiter SOL-Collateral Long (`100` Contracts × `$100` Notional)
The trader buys **`100` Rate Long** contracts (`100 × $100 = $10,000` fixed hedged notional) at `$0.25`/strip = **`$25.00`** upfront:

| 7-Day Realized SOL Borrow Rate | Per-Strip Payout (`$100` Notional) | Paid to Jupiter (`$10,000` Position) | Vise Rate Long Payout (`100` Strips = `$10,000`) | Net 7-Day Financing Cost (`Jupiter - Vise + $25`) |
| --- | ---: | ---: | ---: | ---: |
| **0.20% (Near-Floor Quiet Market, ~10.43% APR)** | `$0.20` (`0.20% × $100`) | `$20.00` (`0.20% × $10k`) | `$20.00` (`100 × $0.20`) | **`$25.00` (exact fixed carry)** |
| **1.00% (Utilization Spike, ~52.14% APR)** | `$1.00` (`1.00% × $100`) | `$100.00` (`1.00% × $10k`) | `$100.00` (`100 × $1.00`) | **`$25.00` (exact fixed carry)** |
| **1.50% (Exact Cap Hit, ~78.21% APR)** | `$1.50` (`R_max`) | `$150.00` (`1.50% × $10k`) | `$150.00` (`100 × $1.50`) | **`$25.00` (exact fixed carry)** |
| **2.00% (Tail Cap Breach, ~104.29% APR)** | `$1.50` (capped at `R_max`) | `$200.00` (`2.00% × $10k`) | `$150.00` (`100 × $1.50`) | **`$75.00`** (`$125.00` saved vs `$200` unhedged, zero Vise liquidation) |

### Side B — Rate Short Buyer (`100` Contracts × `$100` = `$10,000` Notional, Approximate Borrow-Fee Beta Hedge for JLP)
A participant buys **`100` Rate Short** contracts (`$10,000` notional) at `$1.25`/strip = **`$125.00`** upfront (economically identical to minting `100` complete sets for `$150.00` and selling `100` Rate Long for `$25.00`):

| 7-Day Realized SOL Borrow Rate | Per-Strip Short Payout (`R_max - P_long`) | Vise Rate Short Payout (`100` Strips = `$10,000`) | Vise Strip P&L (`Payout - $125`) | Approximate JLP Borrow-Fee Offset (with Basis Risk) |
| --- | ---: | ---: | ---: | --- |
| **0.20% (Near-Floor Quiet Market, ~10.43% APR)** | `$1.30` (`$1.50 - $0.20`) | `$130.00` (`100 × $1.30`) | **`+$5.00`** | Offsets near-floor variable SOL borrow-fee revenue |
| **1.00% (Utilization Spike, ~52.14% APR)** | `$0.50` (`$1.50 - $1.00`) | `$50.00` (`100 × $0.50`) | **`-$75.00`** | Offset by higher realized SOL borrow fees earned by JLP |
| **1.50%+ (Cap Hit / Breach)** | `$0.00` (clean zero-payout burn) | `$0.00` (`100 × $0.00`) | **`-$125.00`** (max loss fixed) | Zero liquidation; capped downside at upfront `$125.00` |

> **Important JLP Framing (Addendum A6):** Rate Short is an **approximate borrow-fee beta hedge with disclosed basis risk** — never an exact JLP yield lock. Live JLP returns also depend on trading/liquidation fees, pool AUM changes, multi-asset utilization across SOL/ETH/BTC/USDC/USDT, and the verified `75%` JLP / `25%` protocol fee split (`protocolShareBps = 2500`).

---

## 3. Verified Gate 1 Jupiter Perps `Custody` Layout & Mainnet Reconciliation

All offsets, scaling factors, borrow-lend debt adjustments, and ceiling rounding rules in [`programs/vise/src/adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs) were empirically derived from the live mainnet IDL (`anchor idl fetch PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`), `jup-ag/docs`, and raw mainnet `Custody` account bytes saved under `data/fixtures/`.

### Verified `Custody` Byte Offsets (`Borsh len = 1,117`B, SOL/USDC allocated `2,000`B)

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
| `debt` | `[u8; 16]` LE (`u128`) | `1004` | `1020` | Active borrow-lend debt (`$101.89M` on live USDC Custody!) |
| `borrowLendInterestsAccured` | `[u8; 16]` LE (`u128`) | `1020` | `1036` | Subtracted before `debt_tokens = div_ceil(debt - accrued, 10^9)` |

### Exact Mainnet Reconciliation Proof (`0` Micro-USDC Error)

Full JSON evidence: [`data/fixtures/reconciliation_report.json`](data/fixtures/reconciliation_report.json).

1. **Single-Step Mainnet Custody Extrapolations (`div_ceil` on slope and interval accrual):**
   - SOL Custody (`dt = 5s`, `4s`, `3s`): `1088426126 -> 1088426147 -> 1088426164 -> 1088426177` — **`0` accumulator units error, `0` micro-USDC error**.
   - USDC Custody with `$101.89M` active borrow-lend `debt` (`dt = 2s`): `255539215 -> 255539219` — **`0` accumulator units error, `0` micro-USDC error**.
2. **Real Mainnet Paid `fundingFeeUsd` Position Events (Position `GtEbykrwLsDYhCGGdC6DUSjfYZdRPcAUMAoH3VYvRQVh`, `preSizeUsd = 27,724,215,589`):**
   - `5DLYRhJxh6ShrBrgP2wU7sTzc7EaiobCp82iyFptzxJgi14Y4FEzUJfUWNwoTt2pUc8b4D7uAU7V2LNtsqJACNAW` (`30s`, `Δ = 125`): actual **`3,466` uUSDC** vs computed **`3,466` uUSDC** (`floor` would be `3,465`, confirming `div_ceil`), **error = `0` uUSDC**.
   - `4DjwZQgoWRisPqRNDVke217AZqRLk8rHBMPqv4KGFtcMGMeZBxrgpf4Yx3nkeZ1CSoC6rikChtBAbvGqkGEvV8EA` (`900s`, `Δ = 3,810`): actual **`105,630` uUSDC** vs computed **`105,630` uUSDC** (`floor` would be `105,629`), **error = `0` uUSDC**.
3. **30-Day Cached History (`data/sol_borrow_history_30d.json`):** ByKaranteli `/api/public/jupiter?base=SOL&days=30` responded `HTTP 401 key_required`; Gate 1 fallback scanned **349,885** live mainnet SOL-collateral `Position` accounts (**2,514** unique on-chain anchors) to cache **720** real hourly points (`min 12.87%`, `max 14.46%`, `mean 13.54%` APR).

---

## 4. Architecture

```text
programs/
├── vise/                         # Core Anchor program (J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK)
│   └── src/
│       ├── adapters/jupiter.rs   # Verified Custody parser, jump-rate curve + debt adjustment, payouts
│       ├── state.rs              # Zero-copy RateMarket (440B), R_max check, linear bounty decay
│       ├── clob.rs               # Zero-copy OrderBook (4,432B < 10KB), 16 orders/ledgers/tape, ExecutionPlan
│       ├── errors.rs             # Explicit ViseError codes
│       └── lib.rs                # 11 instructions (market, complete-set, settle, redeem, CLOB, claim_for)
└── vise-custody-mirror/          # Isolated Devnet Custody byte-mirror (GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6)

scripts/
├── rpc.ts                        # Helius / public RPC resolver with exponential retry (never logs secrets)
├── telemetry.ts                  # Mainnet SOL/USDC Custody APR + utilization + devnet mirror sync
├── extract-jump-curves.ts        # Extracts verified JumpRateState curves from mainnet Custody fixtures
├── quoter.ts                     # Transparent programmatic bootstrap quoter (Addendum A7)
├── keeper.ts                     # Permissionless expiry monitor reading SYSVAR_CLOCK_PUBKEY
├── deploy-devnet-markets.ts      # Deploys flagship + fast demo + USDC markets & verifies full drain
├── roll-judging-markets.ts       # Rolls 14-day judging-window markets (pnpm roll:judging) with deep quotes
└── faucet-usdc.ts                # Devnet 6-decimal test USDC mint CLI helper

app/                              # Standalone Vercel-ready Next.js 14 + React 18 + Wallet Adapter terminal
├── .env.example                  # Required Vercel / local environment variables template
├── src/
│   ├── app/api/
│   │   ├── faucet-usdc/route.ts  # Rate-limited 1-click Devnet Test USDC faucet for Phantom/Solflare judges
│   │   ├── telemetry/route.ts    # 10s server-cached live mainnet Jupiter Perps telemetry
│   │   └── rpc/devnet/route.ts   # Server-side Devnet RPC proxy (keeps RPC keys off browser bundles)
│   ├── components/
│   │   ├── SqueezePainChart.tsx  # Two-view Carry Regime & Jump-Curve Risk panel (On-Chain Curve + 30d Calm)
│   │   ├── ViseTerminal.tsx      # 3-module institutional dark terminal (Ticket + CLOB + Live Solvency Proof)
│   │   └── WalletRootProvider.tsx# Phantom/Solflare/Wallet Standard (burner dead-code-eliminated in prod)
│   └── data/jump_rate_curves.json# Exact piecewise-linear curves extracted from mainnet SOL & USDC fixtures
└── e2e/browser-mint-match.spec.ts# Headless Chromium Playwright E2E (Jump Curve + Faucet + Mint-Match)
```

- **Strict Cross-Platform Zero-Copy Layouts:** `RateMarket` (`432`B + `8`B = `440`B) and `OrderBook` (`4,424`B + `8`B = `4,432`B) enforce compile-time `size_of` / `align_of` assertions, store `u128` accumulators as explicit `[u8; 16]` LE arrays, and use raw `u8` flags with explicit padding.
- **Strict SPL Token vs Token-2022 Segregation:** Collateral (`settlement_vault`, `usdc_escrow_vault`) is strictly standard SPL Token (`Tokenkeg...`), while strip mints (`long_mint`, `short_mint`) and strip escrows (`long_escrow_vault`, `short_escrow_vault`) are strictly zero-decimal Token-2022 (`TokenzQd...`).
- **Strict Adapter Isolation:** `adapter_version = 1` enforces `custody.owner == PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu` (mainnet Jupiter Perps); `adapter_version = 2` enforces `custody.owner == GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6` (isolated devnet byte-mirror). Mainnet markets can never read devnet mirror accounts.
- **Carry Regime & Jump-Curve Risk Panel:** Defaults to the exact on-chain Jupiter `JumpRateState` piecewise-linear curve extracted from mainnet fixtures (**SOL Custody:** `10%` floor → `35%` at `80%` kink → `150%` max; **USDC Custody:** `0%` floor → `8.5%` at `90%` kink → `15%` max), plotting live utilization, target kink, Vise fixed strip APR, and Vise epoch cap ceiling — alongside an honest **30d Realized Carry (Calm Regime)** toggle (`12.87%`–`14.46%` APR) showing why Rate Long protection is inexpensive to lock in before utilization crosses the kink.
- **1-Click Devnet Test USDC Faucet (+ 0.025 SOL Gas Drip) for Judges:** Judges connecting Phantom or Solflare on Devnet (even with a fresh `0`-SOL, `0`-USDC wallet) can click **`Get 1,000 Test USDC (Devnet)`** directly in the Execution Ticket. `/api/faucet-usdc` validates the recipient `PublicKey`, enforces a **stateless on-chain balance guard** (refuses wallets whose Test USDC ATA already holds `>= 1,000` Test USDC), enforces per-wallet (`1/60s`) and per-IP (`10/hr`) rate limits, refuses Solana mainnet-beta by both RPC URL check and on-chain genesis hash verification, enforces strict Devnet mint binding (`3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno`), mints a fixed `1,000` Test USDC server-side using the dedicated **`faucet-authority`** keypair (`6X9V9B2W...NaNg`, never `deployer.json`), and—when the recipient holds `< 0.01` Devnet SOL and `FAUCET_SOL_DRIP_ENABLED !== "false"`—includes a **`0.025` Devnet SOL** gas drip in the same transaction (skipping the drip gracefully with a `https://faucet.solana.com` fallback notice if faucet authority balance falls below `0.5` SOL).
- **Stale Telemetry & Devnet Cluster Guardrails:** Mainnet Custody telemetry (`/api/telemetry`) is read-only and cached for 10s; if mainnet RPC is unreachable, the terminal displays a visible **`STALE DATA · <UTC timestamp>`** badge on the cached snapshot. For `0`-SOL wallets, the ticket explains that the faucet also sends `0.025` Devnet SOL, prompts *"Switch Phantom to Devnet (Settings > Developer Settings > Testnet Mode)"*, and links `https://faucet.solana.com` if the SOL drip is unavailable.

---

## 5. Five Exact Solvency Invariants, Fuzzing & Compute-Unit Benchmarks

Every instruction transition is verified against five strict integer equalities (zero dust, zero rounding leakage):

1. **Pre-Settlement Vault Exactness:** `settlement_vault.amount == R_max * total_sets_outstanding`
2. **Pre-Settlement Supply Symmetry:** `long_mint.supply == short_mint.supply == total_sets_outstanding`
3. **Post-Settlement Vault Exactness:** `settlement_vault.amount == remaining_long * payout_long + remaining_short * payout_short` (draining to exact `0`)
4. **CLOB Escrow Conservation (Active & Settled):** Each of the 3 CLOB escrow vaults (`USDC`, `Rate Long`, `Rate Short`) equals `sum(active_orders_escrowed) + sum(embedded_maker_claim_ledgers)`
5. **Zero-Sum Settlement Conservation:** `payout_long + payout_short == R_max` across zero, boundary (`1` uUSDC, `R_max - 1`), normal, exact-cap, and cap-breaching outcomes

### Verified Test Suite Results
- **Unit + 10,000-Sequence Multi-Actor Invariant Fuzz (`cargo test`):** `15/15` passed (`5,073` Secondary + `11,550` Atomic Mint-Match + `367` Atomic Merge-Match = `16,990` fills; all 4 vaults and both mints drained to `0`; `0` micro-USDC actor conservation drift).
- **Full On-Chain SBF `LiteSVM` Suite (`pnpm test:svm`):** `7/7` passed:
  - Cloned real mainnet SOL Custody full lifecycle draining `settlement_vault` to exact `0`
  - Zero-sum & zero-payout burn tests across 6 rate regimes
  - Devnet mirror end-to-end + `105s` midpoint `50%` linear bounty decay + `200s` `late_settled`
  - All 8 `(taker_intent, maker_intent)` CLOB crossing pairs + post-settlement `cancel_order` / `claim_proceeds` / full 4-vault drain to `0`
  - Adversarial suite (zero qty, `< min_order_qty`, bad prices `0 / R_max / u64::MAX`, `u64` overflow, forged Custody owner, SPL vs Token-2022 mismatch, early/duplicate settle, `OrderBookFull`, and `MAX_LEDGER_ENTRIES = 16` ledger-slot squatting defeated via auto-eviction & permissionless `claim_for`)
  - **1,000 Full On-Chain SBF `LiteSVM` Randomized Multi-Actor Sequences:** all 5 invariants + exact `0` vault drain + `0` micro-USDC leak verified at 100% of steps (`45` Secondary + `459` Mint-Match + `1` Merge-Match)
- **Verified 8-Fill SBF Compute Unit Benchmark (`25.3k–35.2k` CU for 8 fills; `MAX_FILLS_PER_TX = 8`, 8 distinct maker wallets, CPIs batched outside matching loop via `ExecutionPlan`):**
  - **8-Fill Secondary Sweep:** **`25,349` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)
  - **8-Fill Atomic Mint-Match Sweep:** **`35,177` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)
  - **8-Fill Atomic Merge-Match Sweep:** **`35,236` CU** (`fills=8`, `distinct_makers_credited=8`, `remaining_orders=0`)
  - *(All `< 18%` of Solana's default `200,000` CU transaction budget.)*

### How to Run All Tests Locally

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

### Vercel Deployment & Judging-Window Rollover (Submission: Dec 8, 2026 21:00 UTC · Judging: Dec 9–15, 2026)

`app/` is self-contained with zero workspace package dependencies and zero production filesystem reads outside `app/`:

1. **Isolated Devnet Faucet Authority (Already Rotated on Devnet):** SPL mint authority of `3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno` was transferred from `deployer.json` to dedicated throwaway key `6X9V9B2W6h8k5KT6DkvKdrerufs9mwPLZi8X7KiJNaNg` (`keypairs/faucet-authority.json`, gitignored, funded with `3` Devnet SOL; tx [`348ZG9eP...fUnx86i` ↗](https://solscan.io/tx/348ZG9eP3iK1No8iszxsLWyVXbciAqsYyChkzrmnmWjC53W83NE1r4sRsR6w95SrvFPNQT4vwRQWvKwfXfUnx86i?cluster=devnet)). Scripts default to `MINT_AUTHORITY_KEYPAIR_PATH=keypairs/faucet-authority.json` and never use `deployer.json` for minting.
2. **Import `Johnlocke0347/vise-protocol` in Vercel** and set **Root Directory** to `app` (Next.js preset auto-detected; `pnpm install && pnpm build`).
3. **Set Server-Side Environment Variables in Vercel** (see [`app/.env.example`](app/.env.example)):
   - `MAINNET_RPC_URL` — Mainnet Solana RPC URL (Helius recommended; falls back to `api.mainnet-beta.solana.com`)
   - `DEVNET_RPC_URL` — Devnet Solana RPC URL (Helius recommended; falls back to `api.devnet.solana.com`)
   - `TEST_USDC_MINT_AUTHORITY_KEYPAIR` — Dedicated **`keypairs/faucet-authority.json`** keypair (`6X9V9B2W...NaNg`, JSON byte array or base58 string, **never** `deployer.json`, **never** prefix with `NEXT_PUBLIC_`)
   - `FAUCET_SOL_DRIP_ENABLED` — Optional (`true` by default; set `"false"` to disable the `0.025` Devnet SOL drip)
   - Leave `NEXT_PUBLIC_DEVNET_BURNER` **unset** in production so the Playwright burner adapter is dead-code-eliminated from all client bundles.
4. **Roll Fresh 14-Day Markets Before Judging (Dec 6–7):** Run `pnpm roll:judging --dry-run` to preview, then `pnpm roll:judging` to deploy fresh 14-day `SOL-collateral longs` (`cap_bps=300`, `R_max=$3.00`, `~78.21%` APR cap) and `USDC-collateral shorts` (`cap_bps=60`, `R_max=$0.60`, `~15.64%` APR cap tightly matched to the verified `15.0%` mainnet USDC curve max) markets with deep 8-level bootstrap quotes covering the entire **Dec 9–15, 2026** judging window, atomically updating `data/devnet_markets.json` and `app/src/data/devnet_markets.json` and printing paste-ready Section 6 market-table rows before pushing to trigger a Vercel redeploy.

---

## 6. Live Solana Devnet Deployments & Verified Tx Hashes

All **`19/19` unique Devnet transactions** recorded in `data/devnet_markets.json` (plus program deploy, mint-authority rotation, and browser E2E transactions listed below) are verified `finalized` with `err: null` on Solana Devnet:

### Deployed Programs & Shared Infrastructure
| Component | Devnet Address | Solscan Devnet Link |
| --- | --- | --- |
| **`vise` Core Program** | `J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK` | [Solscan ↗](https://solscan.io/account/J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK?cluster=devnet) |
| **`vise-custody-mirror` Program** | `GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6` | [Solscan ↗](https://solscan.io/account/GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6?cluster=devnet) |
| **Devnet 6-Dec Test USDC Mint** | `3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno` | [Solscan ↗](https://solscan.io/token/3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno?cluster=devnet) |
| **Devnet Faucet Mint Authority** | `6X9V9B2W6h8k5KT6DkvKdrerufs9mwPLZi8X7KiJNaNg` | [Solscan ↗](https://solscan.io/account/6X9V9B2W6h8k5KT6DkvKdrerufs9mwPLZi8X7KiJNaNg?cluster=devnet) |
| **SOL Custody Mirror PDA** | `3bxR1Nud5gsaPNFpnzLxe68GwWXNmNVT5JYgBrhmXg6a` | [Solscan ↗](https://solscan.io/account/3bxR1Nud5gsaPNFpnzLxe68GwWXNmNVT5JYgBrhmXg6a?cluster=devnet) |
| **USDC Custody Mirror PDA** | `4Spvc9JFXiHFzcefsoqiMy6gXrNvqdKzcajYv4RnvrMV` | [Solscan ↗](https://solscan.io/account/4Spvc9JFXiHFzcefsoqiMy6gXrNvqdKzcajYv4RnvrMV?cluster=devnet) |
| **Reference Bootstrap Quoter** | `3gtsELmjDFWSfJbJjFGpgZ5ndYQAuN7UuY74giVHyHZ3` | [Solscan ↗](https://solscan.io/account/3gtsELmjDFWSfJbJjFGpgZ5ndYQAuN7UuY74giVHyHZ3?cluster=devnet) |
| **Permissionless Keeper** | `Ffdw2vYKWZCezq12X4MekxsXxzXVXu6Zveequw6nbUAH` | [Solscan ↗](https://solscan.io/account/Ffdw2vYKWZCezq12X4MekxsXxzXVXu6Zveequw6nbUAH?cluster=devnet) |

### Deployed Devnet Markets
| Market | Accumulator Scope | RateMarket PDA | OrderBook PDA | Cap / `R_max` |
| --- | --- | --- | --- | --- |
| **Flagship 7-Day `SOL-collateral longs`** | SOL Custody `cumulativeInterestRate` | [`6VYr...Hxyp` ↗](https://solscan.io/account/6VYrC4xPsQLvBoRBVpKY3tf6utL1C1nADhhSVKeFHxyp?cluster=devnet) | [`CD2i...yUvV` ↗](https://solscan.io/account/CD2iXPErvxqkUyu99SxDFTabWSgVzzL227zRvU9HyUvV?cluster=devnet) | `150 bps` / `$1.50` |
| **40s Fast Demo `SOL-collateral longs` (Settled & Drained to `0`)** | SOL Custody `cumulativeInterestRate` | [`7m68...wuyb` ↗](https://solscan.io/account/7m68rH8uFB42uW3PkPCTHzznetAWXf2y3fSTBSxewuyb?cluster=devnet) | [`EBEK...paJT` ↗](https://solscan.io/account/EBEKnkN1UJ9dAxZZZgcqphCTfEZyu73EoJCA6nbNpaJT?cluster=devnet) | `150 bps` / `$1.50` |
| **7-Day `USDC-collateral shorts`** *(ahead-of-schedule A8)* | USDC Custody `cumulativeInterestRate` (USDC-collateral shorts only) | [`2Yzn...zFDp` ↗](https://solscan.io/account/2Yzn24PtuigFfH1WYqnAMd7PxxnPNyobH4KVfJevzFDp?cluster=devnet) | [`9BF8...iR6b` ↗](https://solscan.io/account/9BF8UPyQkH5XJ25B5nN6WYDGt5QRpP9pZn448qXTiR6b?cluster=devnet) | `50 bps` / `$0.50` |

### Key Verified Devnet Transaction Signatures (`err: null`)
- **`vise` CLOB Upgrade Deploy:** [`2Bjp5q4e...wQssWi` ↗](https://solscan.io/tx/2Bjp5q4ez7afgPaduywhZVRWQUf2tX9oZ8GEKW7G6mFzsjJNWTGRRUcaxNMLDdLSsJgikgjCRguMKwqNmewQssWi?cluster=devnet)
- **`vise_custody_mirror` Deploy:** [`3TBXBgAU...XKNRu` ↗](https://solscan.io/tx/3TBXBgAUhjWPgjK4HjjzGBuGwJkamKpTRmivFoZXjmGBerenSEKY6bgfCt17BKWpYobsJWwNSRiqdQLL2xmXKNRu?cluster=devnet)
- **Test USDC Mint Authority Rotation (`deployer` → `faucet-authority`):** [`348ZG9eP...fUnx86i` ↗](https://solscan.io/tx/348ZG9eP3iK1No8iszxsLWyVXbciAqsYyChkzrmnmWjC53W83NE1r4sRsR6w95SrvFPNQT4vwRQWvKwfXfUnx86i?cluster=devnet)
- **Fresh 0-SOL / 0-USDC Browser 1-Click Faucet (`+1,000` Test USDC + `0.025` SOL Drip, real `faucet-authority`):** [`34cLd4Qw...aeTBH7` ↗](https://solscan.io/tx/34cLd4QwwLZCgqz583RiHMMBoRCeCUgUvRFifdNZ2T71oF1Ndm2sC3AQ7jV2jAGGt9mHhSEJEQEVCpBPRhaeTBH7?cluster=devnet)
- **Fresh-Wallet Browser Atomic Mint-Match (Playwright E2E, Flagship 7d, 3 contracts):** [`4jWFpiwW...ck1Dax1i` ↗](https://solscan.io/tx/4jWFpiwWY4fEZXrzVzCm4tdSPxouhSa4PwhSCLA5vvpSUD4gQhH8Xgf8sj9ocXQbwj7GaGwriCrGG5buck1Dax1i?cluster=devnet)
- **Script Atomic Mint-Match (Flagship 7d, 5 contracts):** [`zLHZzjtY...Fmh5F6` ↗](https://solscan.io/tx/zLHZzjtYZTAoCDKxbaPcXYjCFL41qCeE79xf4YYSiaMHCXgrrsRVMk1yrQP4tTxucthB7JPxfhSsMPPtdFmh5F6?cluster=devnet)
- **Script Secondary Fill (Flagship 7d, 2 contracts):** [`3bYCMbx2...2h5fk` ↗](https://solscan.io/tx/3bYCMbx2fMURhjEbDx1gJV2YAng4NYPUNSppLYSsxkPbTNdY2ASe4bPGbz5nHJJkXNcsuMMFFsu8n2uisdQ2h5fk?cluster=devnet)
- **Fast Demo Atomic Mint-Match (10 contracts):** [`2DGRnsnp...FmA9sj` ↗](https://solscan.io/tx/2DGRnsnp46qEk64bPpRRAkuPrTWdSYSTKBvf8NkVLJ7fG6PcQdqkSoB88rmuMZcPMUVMTg2RiYnH4KJ2C1FmA9sj?cluster=devnet)
- **Fast Demo Permissionless Keeper Settlement (`drift = 0s`, `100%` bounty paid):** [`34hWxU6X...9UkqW` ↗](https://solscan.io/tx/34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW?cluster=devnet)
- **Fast Demo Unwind & Redeem Short (draining escrow & short supply to `0`):** [`4SHfm9AD...ZyXDz` ↗](https://solscan.io/tx/4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz?cluster=devnet)
- **Fast Demo Redeem Long (draining `settlement_vault` & long supply to exact `0`):** [`2Y5Dhagi...9452j` ↗](https://solscan.io/tx/2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j?cluster=devnet)

---

## 7. Mandatory Disclosures & Honest Engineering Trade-Offs (A1, A4, A6, A7, A10)

1. **Zero-Liquidation Scope (Addendum A10):** Zero-liquidation applies strictly to Vise strip positions (which are 100% pre-collateralized by `R_max` micro-USDC upfront). **The user's underlying Jupiter Perps position can still be liquidated on Jupiter before Vise epoch settlement payout.**
2. **Fixed Notional & Fixed Duration (Addendum A10):** Vise hedges cover a fixed USD notional (`$100` per contract) over a fixed epoch window (`[epoch_start, epoch_end]`) capped at `R_max`. If a trader scales, closes early, or gets liquidated on Jupiter, the strip payout still tracks the full epoch's realized borrow rate up to `R_max`.
3. **Custody-Keyed Accumulator Naming (Addendum A1):** Each market reads a single Jupiter Perps collateral `Custody` accumulator (`fundingRateState.cumulativeInterestRate`). `SOL-collateral longs` reads SOL Custody; `USDC-collateral shorts` reads USDC Custody and covers **USDC-collateral shorts only** (never USDT or JupUSD shorts).
4. **Settlement Within Recorded Drift & Decaying Bounty (Addendum A4):** Jupiter Perps updates Custody accumulators lazily and cannot be rewound. Vise extrapolates forward to `epoch_end` when `last_update <= epoch_end` (`drift = 0s`), and otherwise settles at the observed accumulator while recording exact `settlement_drift_secs` on-chain ("**settled at epoch end within recorded drift**", never claimed "exact"). Markets exceeding `max_drift_secs` are explicitly flagged `late_settled = 1` in on-chain state and UI. Keeper bounty decays linearly from `100%` (`drift <= 30s`) to `0%` (`drift >= 180s`), with the remainder automatically refunded to `creator`.
5. **JLP Approximate Beta Hedge & Basis Risk (Addendum A6):** Rate Short is an **approximate borrow-fee beta hedge with disclosed basis risk**, never an exact JLP yield lock. Mainnet `Pool` `fees.protocolShareBps = 2500` (`75%` JLP / `25%` protocol) is verified from `jup-ag/docs` and live mainnet bytes.
6. **Transparent Reference Bootstrap Quoter (Addendum A7):** Resting quotes from `3gtsELmjDFWSfJbJjFGpgZ5ndYQAuN7UuY74giVHyHZ3` (labeled `BOOTSTRAP` in the terminal) are a transparent programmatic bootstrap market maker seeded from live mainnet APR, **not organic third-party liquidity**.
7. **Single Order-Book Contention & 10KB Per-Instruction Growth Limit (Addendum A10):** Each market uses a single inline `OrderBook` account (`4,432`B, `MAX_ORDERS = 16`, `MAX_LEDGER_ENTRIES = 16`, `MAX_FILLS_PER_TX = 8`). This single account is a **per-market write-lock contention point** under high concurrency, and the `10KB` (`10,240`B) figure refers specifically to **Solana's per-instruction account growth limit** (not a hard maximum Solana account size).
8. **Devnet Demonstration Infrastructure:** Because Jupiter Perps' active high-utilization pools run on mainnet-beta and Circle's devnet USDC mint is non-mintable, Devnet demonstrations use the isolated `vise-custody-mirror` (`adapter_version = 2`) and a 6-decimal SPL Token devnet test collateral mint (`3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno`).

---

## 8. Cuts, Unreconciled Items & Roadmap

- **Protocol Cuts:** **None.** Every Gate 0–6 requirement — including all 8 CLOB match combinations (Mint-Match, Merge-Match, Secondary), permissionless `claim_for`, `1,000` SBF + `10,000` engine fuzzing, adversarial tests, 8-fill CU benchmarks, live Devnet settlement/drain, Playwright browser Mint-Match E2E, and the ahead-of-schedule `USDC-collateral shorts` market — shipped intact.
- **Unreconciled Items:** **None.** All Jupiter Perps jump-rate math, borrow-lend debt adjustments, and ceiling divisions reconciled against live mainnet Custody updates and paid `fundingFeeUsd` events with `0` micro-USDC error.
- **Post-Hackathon Roadmap:**
  1. Mainnet-beta security audit & activation of `adapter_version = 1` directly against canonical mainnet Jupiter Perps SOL/USDC/ETH/BTC Custodies with real Circle USDC.
  2. Sharded / `realloc`-backed order book or Phoenix/OpenBook-v2 liquidity routing to eliminate single-account write-lock contention above 16 resting makers.
  3. Rolling auto-compound vault wrappers for Token-2022 `Rate Long` & `Rate Short` strips, plus Drift/Phoenix funding-rate adapters via `adapter_version >= 3`.
