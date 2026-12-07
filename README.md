# Vise: lock your Jupiter Perps borrow fee

Jupiter Perps charges leveraged traders a floating hourly borrow fee driven by real-time pool utilization. Multi-day position holders cannot budget this carry cost when utilization surges past the jump-rate curve kink (`80%` utilization on SOL Custody, scaling from `35%` toward `150%` APR). **Vise** lets you lock or transfer that variable borrow cost over a fixed epoch via zero-liquidation `Rate Long` and `Rate Short` strips.

- **Zero External Oracles:** No Pyth, Switchboard, Chainlink, or centralized resolver — `vise` deserializes Jupiter Perps' live on-chain `Custody` account directly inside `settle()`, reconciled against mainnet `Custody` transitions and paid `fundingFeeUsd` events with **`0` micro-USDC error**.
- **Zero Liquidation Inside Vise:** Every strip pair (`1 Rate Long` + `1 Rate Short`) is 100% pre-collateralized in a segregated SPL Token USDC `settlement_vault` by exact `R_max` before any Token-2022 strip can exist — **zero liquidation applies strictly to Vise strips; your underlying Jupiter Perps position can still be liquidated on Jupiter before Vise epoch payout.**
- **One-Tx Atomic Mint-Matching Inline CLOB:** Directional USDC traders (`Buy Long` vs `Buy Short`) match directly in a single normalized `Rate Long` price space `[1, R_max - 1]`, atomically minting fresh complete sets into the settlement vault in one transaction (**`25,349–35,236` CU / `25.3k–35.2k` CU for 8 fills** across 8 distinct makers).
- **Live on Solana Devnet (2 Active 14-Day Judging Markets + 1 Settled Demo, `18/18` Unique Finalized Manifest Txs):** Active **Dec 7–21, 2026** for Dec 9–15 judging (`SOL-collateral longs` [`39q8...tm51`](https://solscan.io/account/39q8N4GaRsZRqxBXC6n4VyCjnE4BwhuQsPs6mHgJtm51?cluster=devnet) at `300 bps` / `$3.00`, `USDC-collateral shorts` [`J7U4...rBzX`](https://solscan.io/account/J7U4HWYNdWSybiG1XmXnXKDeTKNcpuRoSVaujxMMrBzX?cluster=devnet) at `60 bps` / `$0.60`), alongside the settled & drained 40s demo [`7m68...wuyb`](https://solscan.io/account/7m68rH8uFB42uW3PkPCTHzznetAWXf2y3fSTBSxewuyb?cluster=devnet) in [`data/devnet_markets.json`](data/devnet_markets.json). *(Devnet runs on isolated `vise-custody-mirror` byte-mirror `adapter_version = 2` with 6-decimal Devnet Test USDC; mainnet-beta is read-only telemetry and reconciliation via `adapter_version = 1`.)*

> **Next:** Phoenix and Drift funding-rate markets (planned post-hackathon extensions via `adapter_version >= 3`; not built yet).

**Live terminal:** [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app) | **Devnet txs:** [Section 6](#6-live-solana-devnet-deployments--verified-tx-hashes) | **Verification & proofs:** [docs/VERIFICATION.md](docs/VERIFICATION.md)

---

## Who Pays for This

Borrow-rate strips are **tail-risk and carry-budget insurance**, not a high-yield farm. Over the 720-hour mainnet snapshot cached in [`data/sol_borrow_history_30d.json`](data/sol_borrow_history_30d.json), SOL Custody borrow rates stayed calm (`min 12.87%`, `max 14.46%`, `mean 13.54%` APR), well below the `80%` utilization kink where carry spikes sharply.

### Cap Utilization & Epoch-Tenor Math (Derived from [`adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs) & [`SPEC.md`](SPEC.md))

From `compute_hourly_borrow_rate` in [`programs/vise/src/adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs#L264-L335) and `SPEC.md` §10, Jupiter Perps' piecewise-linear `JumpRateState` for SOL Custody (`minRateBps = 1000` / `10%`, `targetRateBps = 3500` / `35%` at `targetUtilizationRate = 800_000_000` / `80%`, `maxRateBps = 15000` / `150%` at `100%`) gives:
- **Below kink (`u <= 0.80`):** `rate(u) = 10 + ((35 - 10) / 0.80) * u = 10 + 31.25 * u` (% APR; on-chain integer math applies `div_ceil` on slope bps and floor on `/ 8760`).
- **Above kink (`u > 0.80`):** `rate(u) = 35 + ((150 - 35) / (1 - 0.80)) * (u - 0.80) = 35 + 575 * (u - 0.8)` (% APR).

Solving for the utilization where the **7-day `150 bps` cap** hits `R_max = $1.50`:
- `Cap = 150 bps * 365 / 7 = 1.50% * 365 / 7 = 78.214% APR` (`78.2143%`).
- `35 + 575 * (u - 0.8) = 78.2143` ⇒ `u - 0.8 = (78.2143 - 35) / 575 = 43.2143 / 575 = 0.075155` ⇒ **`u = 0.8752` (`87.52%`, ~`87.5%`)**.
- Because `settle()` reads the cumulative rate delta across the entire epoch, **`87.52%` is sustained utilization over the full epoch** (since it is the epoch-average rate that hits the cap), not a single brief spike.
- **14-day consistency check:** On the live 14-day `300 bps` SOL judging market (`R_max = $3.00`), `Cap = 300 bps * 365 / 14 = 3.00% * 365 / 14 = 78.214% APR` — solving the same curve yields the identical **`87.52%` (~`87.5%`) sustained utilization** over the full 14-day epoch.

**Epoch-tenor reconciliation:** [Section 2](#2-concrete-worked-example-exact-numbers) walks through a standard 7-day `150 bps` (`$1.50` `R_max`) epoch, while the live Devnet judging markets (active **Dec 7–21, 2026**) run 14-day epochs at the same `78.214%` (~`78.2%`) annualized SOL cap (`300 bps` / `$3.00` `R_max`) and a `60 bps` / `$0.60` `R_max` USDC cap (`60 bps * 365 / 14 = 15.64%` annualized, **just above Jupiter's `15.0%` USDC ceiling, by design**, satisfying integer `R_max` divisibility without idle over-collateralization).

**Historical utilization check:**
- **30-day history (`12.87%`–`14.46%` APR, mean `13.54%`):** Inverting the below-kink curve `u = (APR - 10) / 31.25` gives `9.2%`–`14.3%` utilization (mean `11.3%`) — **implied from realized rates assuming constant curve params, not measured**.
- **Longer history (whether SOL Custody ever reached `87.5%` utilization):** **not measured** (no longer historical dataset is present in the repo).

### Who Holds Which Strip (Verified Against [`SPEC.md`](SPEC.md) & [`adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs))

Both [`SPEC.md`](SPEC.md#2-core-financial-primitive-and-economic-mechanics) and `compute_settled_payouts` in [`programs/vise/src/adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs#L396-L408) agree without conflict:
- **Multi-day leveraged Jupiter Perps traders** hold **`Rate Long`** (`payout_long = min(ceil(delta_rate * notional / 10^9), R_max)`), receiving reimbursement as borrow fees rise up to `R_max` so multi-day carry is budgetable upfront.
- **JLP holders & yield desks** hold **`Rate Short`** (`payout_short = R_max - payout_long`), collecting upfront discount in exchange for capping upside borrow-fee participation — strictly an **approximate borrow-fee beta hedge with disclosed basis risk** (Addendum A6: JLP takes `75%` of pool fees via `protocolShareBps = 2500`, alongside trading/liquidation fees and multi-asset AUM exposure).

### Where's the yield?

Jupiter's borrow fee is one-way (traders pay JLP). Vise fixes only the cost leg while the yield leg (such as staking yield or JLP pool fees) still floats. For example, holding staked SOL long paired with a short SOL perp (USDC-collateralized) earns floating staking yield while paying Jupiter's floating borrow cost on the perp leg; buying `Rate Long` caps that borrow cost without fixing the staking leg. Fixing the borrow leg makes a delta-neutral carry's financing cost budgetable.

---

## Why Solana

Vise deserializes Jupiter Perps' live `Custody` account bytes directly inside `settle()` with zero external price oracles or off-chain resolvers. Strict separation between SPL Token USDC vaults and zero-decimal Token-2022 strip mints makes complete-set collateralization atomic and composable. Aggregating CPIs via `ExecutionPlan` executes 8-fill sweeps across 8 distinct makers in `25,349`–`35,236` CU (`< 18%` of Solana's default `200,000` CU budget). Anyone can trigger permissionless settlement via `SYSVAR_CLOCK` at expiry for a linearly decaying SOL keeper bounty.

---

## Built During the Hackathon

Official hackathon start date: **start date unverified** (not stated in the repo). Derived from `git log` using **git author dates**, all **13 commits** span **2026-12-01 to 2026-12-07 UTC** and **none predate Dec 1, 2026**:
- **Core Protocol, Mainnet Reconciliation & Devnet Services (`2026-12-01` UTC):** `09729f4` (Anchor workspace, toolchain, RPC helpers, wallets), `0f9dd83` (Jupiter `Custody` parser, mainnet fixtures, `0`-uUSDC reconciliation, 30d history cache), `774552b` (core `vise` program, `vise-custody-mirror`, lifecycle tests, Devnet deploy), `bfbde3f` (unified inline CLOB, 5-invariant fuzz, adversarial suite, CU benchmarks), `92d629a` (Devnet markets, telemetry, quoter, `SYSVAR_CLOCK` keeper).
- **Institutional Terminal & Hardening (`2026-12-02` UTC):** `bbe55e8`, `eb26915`, `ce47ac0` (Next.js terminal, Playwright Devnet Mint-Match E2E, submission package), `42211a0` (Jump-Rate curve panel, Devnet Test USDC faucet, Vercel readiness, judging rollover script), `f8be604` (`faucet-authority` key isolation, stateless `>= 1,000` guard, stale telemetry badge, `60 bps` USDC rollover cap), `2ced28a` (`0.025` SOL gas drip in faucet, 0-SOL UI hint, real `faucet-authority` E2E).
- **14-Day Judging Rollover & RPC Batching (`2026-12-07` UTC):** `f0f4f9d` (rolled live 14-day judging markets for Dec 9–15: SOL `300 bps`, USDC `60 bps`), `3d87ec0` (batched `getMultipleAccountsInfo` Devnet RPC reads, 429 fallback, app icon).

---

## 1. The Structural Problem & Mechanism

Jupiter Perps charges leveraged traders a one-way variable hourly borrow fee paid to the JLP pool (`75%` JLP / `25%` protocol, verified from `jup-ag/docs` and live mainnet `Pool` bytes `protocolShareBps = 2500`) driven by a piecewise-linear utilization jump-rate curve:
- **Perpetual Traders (`Rate Long` holders)** opening multi-day leveraged positions face unbudgetable carry drag whenever pool utilization spikes past the curve kink (`80%` utilization on SOL Custody, scaling toward `150%` APR at `100%` utilization).
- **JLP Holders & Yield Desks (`Rate Short` holders)** earn variable borrow-fee revenue alongside trading/liquidation fees and asset exposure, with no native instrument to transfer variable rate variance upfront.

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

> **Calm-Regime Outcome Flag:** Derived from the 30-day mean (`13.54%` APR × `7 / 365 = 0.2597%`, ≈ `0.26%`) at the README's `$0.25` (`13.04%` APR) / `$1.25` example quote — **not a live quote**. Because the `13.54%` 30-day mean exceeds the `$0.25` (`13.04%`) example quote, the calm-regime row yields a small **`+$0.97` Rate Long / `-$0.97` Rate Short** (≈ `±$1.00`) net strip P&L rather than `$0.00` breakeven, while Rate Long's net 7-day financing cost remains exact `$25.00`.

### Side A — Perpetual Trader Hedging a `$10,000` Jupiter SOL-Collateral Long (`100` Rate Longs × `$100` Notional)
The trader buys **`100` Rate Long** contracts (`100 × $100 = $10,000` fixed hedged notional) at `$0.25`/strip = **`$25.00`** upfront:

| 7-Day Realized SOL Borrow Rate | Per-Strip Payout (`$100` Notional) | Paid to Jupiter (`$10,000` Position) | Vise Rate Long Payout (`100` Strips = `$10,000`) | Net 7-Day Financing Cost (`Jupiter - Vise + $25`) |
| --- | ---: | ---: | ---: | ---: |
| **0.20% (Near-Floor Quiet Market, ~10.43% APR)** | `$0.20` (`0.20% × $100`) | `$20.00` (`0.20% × $10k`) | `$20.00` (`100 × $0.20`) | **`$25.00` (exact fixed carry)** |
| **0.2597% (~0.26%, 30d Mean `13.54%` APR — derived from the 30-day mean at the example quote, not a live quote)** | `$0.2597` (≈ `$0.26`) | `$25.97` (≈ `$26.00`) | `$25.97` (≈ `$26.00`, strip P&L `+$0.97` / `+$1.00`) | **`$25.00` (exact fixed carry)** |
| **1.00% (Utilization Spike, ~52.14% APR)** | `$1.00` (`1.00% × $100`) | `$100.00` (`1.00% × $10k`) | `$100.00` (`100 × $1.00`) | **`$25.00` (exact fixed carry)** |
| **1.50% (Exact Cap Hit, ~78.21% APR)** | `$1.50` (`R_max`) | `$150.00` (`1.50% × $10k`) | `$150.00` (`100 × $1.50`) | **`$25.00` (exact fixed carry)** |
| **2.00% (Tail Cap Breach, ~104.29% APR)** | `$1.50` (capped at `R_max`) | `$200.00` (`2.00% × $10k`) | `$150.00` (`100 × $1.50`) | **`$75.00`** (`$125.00` saved vs `$200` unhedged, zero Vise liquidation) |

### Side B — Rate Short Buyer (`100` Rate Shorts × `$100` = `$10,000` Notional, Approximate Borrow-Fee Beta Hedge for JLP)
A participant buys **`100` Rate Short** contracts (`$10,000` notional) at `$1.25`/strip = **`$125.00`** upfront (economically identical to minting `100` complete sets for `$150.00` and selling `100` Rate Long for `$25.00`):

| 7-Day Realized SOL Borrow Rate | Per-Strip Short Payout (`R_max - P_long`) | Vise Rate Short Payout (`100` Strips = `$10,000`) | Vise Strip P&L (`Payout - $125`) | Approximate JLP Borrow-Fee Offset (with Basis Risk) |
| --- | ---: | ---: | ---: | --- |
| **0.20% (Near-Floor Quiet Market, ~10.43% APR)** | `$1.30` (`$1.50 - $0.20`) | `$130.00` (`100 × $1.30`) | **`+$5.00`** | Offsets near-floor variable SOL borrow-fee revenue |
| **0.2597% (~0.26%, 30d Mean `13.54%` APR — derived from the 30-day mean at the example quote, not a live quote)** | `$1.2403` (≈ `$1.24`, `$1.50 - $0.2597`) | `$124.03` (≈ `$124.00`) | **`-$0.97`** (≈ `-$1.00`) | Near-breakeven offset vs `13.54%` mean SOL borrow fees |
| **1.00% (Utilization Spike, ~52.14% APR)** | `$0.50` (`$1.50 - $1.00`) | `$50.00` (`100 × $0.50`) | **`-$75.00`** | Offset by higher realized SOL borrow fees earned by JLP |
| **1.50%+ (Cap Hit / Breach)** | `$0.00` (clean zero-payout burn) | `$0.00` (`100 × $0.00`) | **`-$125.00`** (max loss fixed) | Zero liquidation; capped downside at upfront `$125.00` |

### 14-Day Judging-Epoch Equivalent (`300 bps` Cap, `R_max = $3.00`, Derived from the 30-Day Mean at the Example Quote, Not a Live Quote)
Scaling the same `$10,000` (`100` contracts) example quote to the live 14-day SOL epoch (`300 bps` / `R_max = $3.00`, keeping the exact same `13.04%` implied APR ⇒ `Rate Long = $0.50` / `$50.00` upfront, `Rate Short = $2.50` / `$250.00` upfront), the 30-day mean produces a 14-day rate of `13.54% × 14 / 365 = 0.5193%` (≈ `0.52%`):
- **Rate Long (`100` strips, `$50.00` upfront):** per-strip payout `$0.5193` (≈ `$0.52`), paid to Jupiter `$51.93` (≈ `$52.00`), Vise payout `$51.93` (≈ `$52.00`, strip P&L **`+$1.93`**, ≈ `+$2.00`), leaving an exact fixed 14-day financing cost of **`$50.00`**.
- **Rate Short (`100` strips, `$250.00` upfront):** per-strip payout `$2.4807` (≈ `$2.48`, `$3.00 - $0.5193`), Vise payout `$248.07` (≈ `$248.00`), strip P&L **`-$1.93`** (≈ `-$2.00`).

> **Important JLP Framing (Addendum A6):** Rate Short is an **approximate borrow-fee beta hedge with disclosed basis risk** — never an exact JLP yield lock. Live JLP returns also depend on trading/liquidation fees, pool AUM changes, multi-asset utilization across SOL/ETH/BTC/USDC/USDT, and the verified `75%` JLP / `25%` protocol fee split (`protocolShareBps = 2500`).

---

## 3. Verification, Solvency Invariants & Benchmarks (Summary)

- **Mainnet Custody Parser & `0` uUSDC Reconciliation:** [`adapters/jupiter.rs`](programs/vise/src/adapters/jupiter.rs) enforces canonical owner/discriminator (`01b830515d833f91`) and borrow-lend `debt` adjustments, reconciling live mainnet single-step SOL/USDC `Custody` transitions and real paid `fundingFeeUsd` position events with **`0` micro-USDC error**.
- **Five Exact Integer Solvency Invariants:** Verified continuously across **`10,000`** unit/engine fuzz sequences (`15/15` tests, `16,990` fills) and **`1,000`** full on-chain SBF `LiteSVM` multi-actor sequences (`7/7` suites, including adversarial ledger-squatting & zero-payout drain to exact `0`).
- **8-Fill SBF Compute-Unit Benchmarks (`MAX_FILLS_PER_TX = 8`, 8 distinct makers):** **`25,349` CU** (Secondary), **`35,177` CU** (Atomic Mint-Match), and **`35,236` CU** (Atomic Merge-Match) — all `< 18%` of Solana's `200,000` CU default transaction limit.
- **Full Byte-Offset Table, JSON Proofs & Local Test Commands:** Moved to **[`docs/VERIFICATION.md`](docs/VERIFICATION.md)**.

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
│   │   ├── faucet-usdc/route.ts  # Rate-limited Devnet Test USDC faucet (+ 0.025 SOL drip) for judges
│   │   ├── telemetry/route.ts    # 10s server-cached live mainnet Jupiter Perps telemetry
│   │   └── rpc/devnet/route.ts   # Batched getMultipleAccountsInfo Devnet RPC proxy + 429 fallback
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
- **Carry Regime & Jump-Curve Risk Panel:** Defaults to the exact on-chain Jupiter `JumpRateState` piecewise-linear curve extracted from mainnet fixtures (**SOL Custody:** `10%` floor → `35%` at `80%` kink → `150%` max; **USDC Custody:** `0%` floor → `8.5%` at `90%` kink → `15%` max), plotting live utilization, target kink, Vise fixed strip APR, and Vise epoch cap ceiling — alongside a **30d Realized Carry (Calm Regime)** toggle (`12.87%`–`14.46%` APR).
- **Devnet Test USDC Faucet (+ `0.025` SOL Gas Drip) for Judges:** Judges connecting Phantom or Solflare on Devnet (even with a fresh `0`-SOL, `0`-USDC wallet) can click **`Get 1,000 Test USDC (Devnet)`** directly in the Execution Ticket. `/api/faucet-usdc` validates the recipient `PublicKey`, enforces a **stateless on-chain balance guard** (refuses wallets already holding `>= 1,000` Test USDC), enforces per-wallet (`1/60s`) and per-IP (`10/hr`) rate limits, refuses Solana mainnet-beta by both RPC URL check and on-chain genesis hash verification, enforces strict Devnet mint binding (`3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno`), mints a fixed `1,000` Test USDC server-side using the dedicated **`faucet-authority`** keypair (`6X9V9B2W...NaNg`, never `deployer.json`), and—when the recipient holds `< 0.01` Devnet SOL and `FAUCET_SOL_DRIP_ENABLED !== "false"`—includes a **`0.025` Devnet SOL** gas drip in the same transaction (falling back to `https://faucet.solana.com` if faucet authority balance falls below `0.5` SOL).
- **Stale Telemetry & Devnet Cluster Guardrails:** Mainnet Custody telemetry (`/api/telemetry`) is read-only and cached for 10s; if mainnet RPC is unreachable, the terminal displays a visible **`STALE DATA · <UTC timestamp>`** badge on the cached snapshot. For `0`-SOL wallets, the ticket explains the `0.025` Devnet SOL drip, prompts **`Switch Phantom to Devnet (Settings, Developer Settings, Testnet Mode)`**, and links `https://faucet.solana.com` if the SOL drip is unavailable.

---

## 5. Interactive Devnet Demo & Deployment

### Live Browser Walkthrough (Two App Clicks Plus Wallet Approvals)
1. Open **[https://vise-protocol.vercel.app](https://vise-protocol.vercel.app)**.
2. **Switch Phantom to Devnet (Settings, Developer Settings, Testnet Mode)** (Solflare Devnet and Wallet Standard adapters are also supported) and connect via **Select Wallet** (approval).
3. Click **`Get 1,000 Test USDC (Devnet)`** — receives `1,000` Devnet Test USDC plus a `0.025` Devnet SOL gas drip for `< 0.01`-SOL wallets in a single transaction.
4. Under **`Cap Borrow Cost`** (`Buy Rate Long (Hedge)` is preselected, default `2` contracts, limit price auto-filled to best `BOOTSTRAP` ask), click **`Buy 2 Rate Long`** and approve in your wallet to execute a live **Atomic Mint-Match** — then inspect the new **`MINT-MATCH`** badge in `On-Chain Execution Tape` and **`ALL INVARIANTS EXACT`** in `3. Live On-Chain Solvency Proof`.

> **Local Tests & CLI Reproduction:** See [`docs/VERIFICATION.md#6-how-to-run-all-tests-locally`](docs/VERIFICATION.md#6-how-to-run-all-tests-locally).

### Vercel Deployment & Judging-Window Rollover (Submission: Dec 8, 2026 21:00 UTC · Judging: Dec 9–15, 2026)

`app/` is self-contained with zero workspace package dependencies and zero production filesystem reads outside `app/`:
1. **Isolated Devnet Faucet Authority (Rotated on Devnet):** SPL mint authority of `3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno` was transferred from `deployer.json` to dedicated key `6X9V9B2W6h8k5KT6DkvKdrerufs9mwPLZi8X7KiJNaNg` (`keypairs/faucet-authority.json`, gitignored, funded with `3` Devnet SOL; tx [`348ZG9eP...fUnx86i` ↗](https://solscan.io/tx/348ZG9eP3iK1No8iszxsLWyVXbciAqsYyChkzrmnmWjC53W83NE1r4sRsR6w95SrvFPNQT4vwRQWvKwfXfUnx86i?cluster=devnet)).
2. **Vercel Root Directory & Env Vars ([`app/.env.example`](app/.env.example)):** Root Directory = `app`; server-side `MAINNET_RPC_URL`, `DEVNET_RPC_URL`, `TEST_USDC_MINT_AUTHORITY_KEYPAIR`, optional `FAUCET_SOL_DRIP_ENABLED`; leave `NEXT_PUBLIC_DEVNET_BURNER` unset in production so the Playwright burner adapter is dead-code-eliminated.
3. **14-Day Judging Markets Deployed (`f0f4f9d`):** `pnpm roll:judging` deployed fresh 14-day `SOL-collateral longs` (`cap_bps=300`, `R_max=$3.00`, `78.21%` APR cap) and `USDC-collateral shorts` (`cap_bps=60`, `R_max=$0.60`, `15.64%` APR cap — **just above Jupiter's `15.0%` USDC ceiling, by design**) covering **Dec 7–21, 2026** across the Dec 9–15 judging window.

---

## 6. Live Solana Devnet Deployments & Verified Tx Hashes

All **`18/18` unique Devnet transactions** recorded in [`data/devnet_markets.json`](data/devnet_markets.json) (`19` JSON fields, since `fastDemoSol.settlementReport.txSignature` repeats `fastDemoSol.txSignatures.keeperSettle`) across **2 active 14-day judging markets and 1 settled & drained 40s demo market**, plus program deploy, mint-authority rotation, and prior browser/script Devnet txs listed below, are verified `finalized` with `err: null` on Solana Devnet:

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

### Live 14-Day Judging Markets (Active Dec 7–21, 2026)

| Market | Accumulator Scope | RateMarket PDA | OrderBook PDA | Cap / `R_max` |
| --- | --- | --- | --- | --- |
| **Flagship 14-Day `SOL-collateral longs`** | SOL Custody `cumulativeInterestRate` | [`39q8...tm51` ↗](https://solscan.io/account/39q8N4GaRsZRqxBXC6n4VyCjnE4BwhuQsPs6mHgJtm51?cluster=devnet) | [`HzTS...52Yp` ↗](https://solscan.io/account/HzTS3dinYeLZRyVujQkfysKekkBrb1YfXH1jWyzr52Yp?cluster=devnet) | `300 bps` / `$3.00` |
| **14-Day `USDC-collateral shorts`** *(ahead-of-schedule A8)* | USDC Custody `cumulativeInterestRate` (USDC-collateral shorts only) | [`J7U4...rBzX` ↗](https://solscan.io/account/J7U4HWYNdWSybiG1XmXnXKDeTKNcpuRoSVaujxMMrBzX?cluster=devnet) | [`3BkX...yNwc` ↗](https://solscan.io/account/3BkXXJuHgF7grtEXSuTBfCUxgfwPaHiC8wv465RyoNwc?cluster=devnet) | `60 bps` / `$0.60` |

- **SOL Custody Mirror Sync (`3bxR...Xg6a`):** [`3Rtee13D...MeV1tiw` ↗](https://solscan.io/tx/3Rtee13D1e2x7kHzf8fmrW8RUQq81dyDBcGNJjb3yqUouTm1wnBhMMSYHjRHkDZ2ZMxnMrou8Uk7uXFv6MeV1tiw?cluster=devnet)
- **USDC Custody Mirror Sync (`4Spv...vrMV`):** [`2pfPBSrp...8xSicY` ↗](https://solscan.io/tx/2pfPBSrpeJ9MLXE63XUbBQ62jdtRdVkpdvW88qRFzBGmBnY71Dtsm6btQ47pJ7RRCYNeqLyJSEg86awjB38xSicY?cluster=devnet)
- **Flagship 14-Day SOL (`39q8...tm51`):** [Init Market `2FhbPoE9...WMPKh` ↗](https://solscan.io/tx/2FhbPoE91HpkiTBT6aj3ogUcVXj43y4MHR9cYDBPubeMCNV31rfXXygohUsLNHmqfR8zDgVFfkToFynTP8RWMPKh?cluster=devnet) · [Init Book `5twB41Pn...EGBK9` ↗](https://solscan.io/tx/5twB41PndPksAh6Dd2zXrFxnTLHBoW72dEuAjFPkSF186HEKoESMU1H6AXkAn5XaccTmJmCP75fKoW8EEr2EGBK9?cluster=devnet) · [Quotes Batch 1 `2fchNtGq...gExBF` ↗](https://solscan.io/tx/2fchNtGqSJswbACaBfN2D7cG5bEsG9WwiNh5rswDk9BSZLKG4AJHdkBRpJdWDzGtvLLRk5hncGFckRBR7ZgExBF?cluster=devnet) · [Quotes Batch 2 `esG4JAvH...9m7ye` ↗](https://solscan.io/tx/esG4JAvHNSj7sRVVGmjpWk9UiazvpNgmNornW4Z2ReTAFoAhA85NUAH9qKhGS4m6GqQj5XBizfBBfg229V9m7ye?cluster=devnet)
- **14-Day USDC (`J7U4...rBzX`):** [Init Market `48EKzzxv...APBSSB` ↗](https://solscan.io/tx/48EKzzxv6wgmZDjKxXiwDwnkfat7o9dLqCoTj4rpQ1Pc6hJfqKwcjfogUxFPwrqPc9VM99GncNvkzcf7cLAPBSSB?cluster=devnet) · [Init Book `cpeetXGh...M3CN` ↗](https://solscan.io/tx/cpeetXGhuBut5fwYywxWu9MUcCuJ6DfM9ab3xeRzApzm5HqxeBSSzDZfuiHDrQjidtGNow4eaMDxycrNDfnM3CN?cluster=devnet) · [Quotes Batch 1 `2Jc5p2Zh...b3eVo` ↗](https://solscan.io/tx/2Jc5p2Zhfy8WS4Nsen8CMttxRAdDjKYB5e7XPVSYzEjavdmZp4X3UzxBY2B6u8rg6u8zB4hkQpYMG2vt8nWb3eVo?cluster=devnet) · [Quotes Batch 2 `237m4am3...JVKc1` ↗](https://solscan.io/tx/237m4am3r57Zbz1ydX7dWHUxtYLadKRyLFwB1kCLZPTPiENA5G4t6qPucKHEF5q6sRv92eYFYRuUigoLPJcJVKc1?cluster=devnet)

### Historical (settled/expired)

| Market | Status | RateMarket PDA | OrderBook PDA | Cap / `R_max` |
| --- | --- | --- | --- | --- |
| **40s Fast Demo `SOL-collateral longs`** | Settled (`drift = 0s`) & Drained to `0` | [`7m68...wuyb` ↗](https://solscan.io/account/7m68rH8uFB42uW3PkPCTHzznetAWXf2y3fSTBSxewuyb?cluster=devnet) | [`EBEK...paJT` ↗](https://solscan.io/account/EBEKnkN1UJ9dAxZZZgcqphCTfEZyu73EoJCA6nbNpaJT?cluster=devnet) | `150 bps` / `$1.50` |
| **Prior 7-Day `SOL-collateral longs` (Dec 1)** | Superseded by Dec 7 14d rollover | [`6VYr...Hxyp` ↗](https://solscan.io/account/6VYrC4xPsQLvBoRBVpKY3tf6utL1C1nADhhSVKeFHxyp?cluster=devnet) | [`CD2i...yUvV` ↗](https://solscan.io/account/CD2iXPErvxqkUyu99SxDFTabWSgVzzL227zRvU9HyUvV?cluster=devnet) | `150 bps` / `$1.50` |
| **Prior 7-Day `USDC-collateral shorts` (Dec 1)** | Superseded by Dec 7 14d rollover | [`2Yzn...zFDp` ↗](https://solscan.io/account/2Yzn24PtuigFfH1WYqnAMd7PxxnPNyobH4KVfJevzFDp?cluster=devnet) | [`9BF8...iR6b` ↗](https://solscan.io/account/9BF8UPyQkH5XJ25B5nN6WYDGt5QRpP9pZn448qXTiR6b?cluster=devnet) | `50 bps` / `$0.50` |

- **Fast Demo Settle → Drain Lifecycle (`7m68...wuyb`, `payout_long = 17` uUSDC, `payout_short = 1,499,983` uUSDC, all 4 vaults & both strip supplies drained to `0`):**
  - **Init Market:** [`5JNExTtq...MDHME7t` ↗](https://solscan.io/tx/5JNExTtqqAtkGcBNrGCeRte88szq8URg8GsWSami7sMbuth7bgbeHi7WTttqQrd6ndzottsAbAjuuGu9VmDHME7t?cluster=devnet) · **Init Book:** [`5HcQJit2...NA4iF1R` ↗](https://solscan.io/tx/5HcQJit29nhpGa3ya3VaKgDeEXsrnoGapsu1mswfvqtg46hxjp1i3Ukb4XCRupKn9oWc1CnTbMA1s9CccNA4iF1R?cluster=devnet) · **Bootstrap Quotes:** [`3ozebohs...fieR6q` ↗](https://solscan.io/tx/3ozebohsc61tChMMiNCBPT5cDQA4YmmuT8tt4UXzYpUANiArAcF1vfze282tzUqGwyLH6RgZNPtg8HwcUfieR6q?cluster=devnet)
  - **Atomic Mint-Match (10 contracts):** [`2DGRnsnp...FmA9sj` ↗](https://solscan.io/tx/2DGRnsnp46qEk64bPpRRAkuPrTWdSYSTKBvf8NkVLJ7fG6PcQdqkSoB88rmuMZcPMUVMTg2RiYnH4KJ2C1FmA9sj?cluster=devnet)
  - **Permissionless Keeper Settlement (`drift = 0s`, `100%` bounty paid):** [`34hWxU6X...9UkqW` ↗](https://solscan.io/tx/34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW?cluster=devnet)
  - **Unwind & Redeem Short (draining escrow & short supply to `0`):** [`4SHfm9AD...ZyXDz` ↗](https://solscan.io/tx/4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz?cluster=devnet)
  - **Redeem Long (draining `settlement_vault` & long supply to exact `0`):** [`2Y5Dhagi...9452j` ↗](https://solscan.io/tx/2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j?cluster=devnet)
- **Shared Deploy, Setup & Historical Dec 1–2 Browser / Script Txs:**
  - **`vise` CLOB Upgrade Deploy:** [`2Bjp5q4e...wQssWi` ↗](https://solscan.io/tx/2Bjp5q4ez7afgPaduywhZVRWQUf2tX9oZ8GEKW7G6mFzsjJNWTGRRUcaxNMLDdLSsJgikgjCRguMKwqNmewQssWi?cluster=devnet) · **`vise_custody_mirror` Deploy:** [`3TBXBgAU...XKNRu` ↗](https://solscan.io/tx/3TBXBgAUhjWPgjK4HjjzGBuGwJkamKpTRmivFoZXjmGBerenSEKY6bgfCt17BKWpYobsJWwNSRiqdQLL2xmXKNRu?cluster=devnet)
  - **Test USDC Mint Setup (`3L95...trno`):** [`4hRPwcjH...9or3x6` ↗](https://solscan.io/tx/4hRPwcjHncVsEcG9Z9rhGLCsknhHLTYWk945SVc2YpAk9F1d3EaQ8VMgicaiFs9ngFc2wdDtx6uHZYNPiS9or3x6?cluster=devnet) · **Mint Authority Rotation (`deployer` → `faucet-authority`):** [`348ZG9eP...fUnx86i` ↗](https://solscan.io/tx/348ZG9eP3iK1No8iszxsLWyVXbciAqsYyChkzrmnmWjC53W83NE1r4sRsR6w95SrvFPNQT4vwRQWvKwfXfUnx86i?cluster=devnet)
  - **Historical Dec 2 Fresh 0-SOL / 0-USDC Faucet (`+1,000` Test USDC + `0.025` SOL Drip):** [`34cLd4Qw...aeTBH7` ↗](https://solscan.io/tx/34cLd4QwwLZCgqz583RiHMMBoRCeCUgUvRFifdNZ2T71oF1Ndm2sC3AQ7jV2jAGGt9mHhSEJEQEVCpBPRhaeTBH7?cluster=devnet)
  - **Historical Dec 2 Browser Atomic Mint-Match (Playwright E2E, Prior 7d SOL, 3 contracts):** [`4jWFpiwW...ck1Dax1i` ↗](https://solscan.io/tx/4jWFpiwWY4fEZXrzVzCm4tdSPxouhSa4PwhSCLA5vvpSUD4gQhH8Xgf8sj9ocXQbwj7GaGwriCrGG5buck1Dax1i?cluster=devnet)
  - **Historical Dec 1 Script Atomic Mint-Match & Secondary Fill (Prior 7d SOL):** [`zLHZzjtY...Fmh5F6` ↗](https://solscan.io/tx/zLHZzjtYZTAoCDKxbaPcXYjCFL41qCeE79xf4YYSiaMHCXgrrsRVMk1yrQP4tTxucthB7JPxfhSsMPPtdFmh5F6?cluster=devnet) · [`3bYCMbx2...2h5fk` ↗](https://solscan.io/tx/3bYCMbx2fMURhjEbDx1gJV2YAng4NYPUNSppLYSsxkPbTNdY2ASe4bPGbz5nHJJkXNcsuMMFFsu8n2uisdQ2h5fk?cluster=devnet)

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
