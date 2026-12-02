# Vise Protocol — Build Status

**Deadline:** 2026-12-08 21:00:00 UTC (Judging window: Dec 9–15, 2026)

---

## Gate 0 — Setup (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T13:56:55Z` (`103.05h` remaining)
- **Gate End (`date -u`):** `2026-12-01T14:22:50Z` (`102.62h` remaining)
- **Items:**
  - `SPEC.md` saved and verified: **PASS**
  - Toolchain (`rustc 1.100.0`, `solana-cli 4.4.2`, `avm 0.32.1`, `anchor-cli 0.32.3`, `node v22.23.5`, `pnpm 12.21.0`): **PASS**
  - Anchor workspace `vise` (`programs/vise`, `programs/vise-custody-mirror`, `adapters/jupiter.rs`, `tests/`, `app/`, `scripts/`, `data/`, `STATUS.md`, `DECISIONS.md`, `README.md`): **PASS**
  - `.gitignore` (`.env`, `env.txt`, `keypairs/`, `target/`, `node_modules/`) & Helius RPC `.env` integration: **PASS**
  - Keypairs (`deployer`: `DB97mEg5LCYnxb1HvDjbGgQqbkpvgfcCGErd72DXF6uu`, `quoter`: `3gtsELmjDFWSfJbJjFGpgZ5ndYQAuN7UuY74giVHyHZ3`, `keeper`: `Ffdw2vYKWZCezq12X4MekxsXxzXVXu6Zveequw6nbUAH`) funded (`8.999995` / `0.5000` / `0.5000` devnet SOL): **PASS**
  - `anchor build` (`target/deploy/vise.so`, `target/deploy/vise_custody_mirror.so`, IDLs & TS types): **PASS**
  - `cargo test` (workspace unit tests): **PASS**
- **Cuts:** None
- **Devnet Tx Hashes:**
  - Sub-wallet funding (`quoter` 0.5 SOL + `keeper` 0.5 SOL): `2Z3vpKAPWFTQqVPEb8tFzExAtoTndhkRJstsEodMRswJ8RrddBryrNcgZyB331hUz5FFD9PL9fGSarcxCYt76PRw`
- **Next Gate:** Gate 1 — Jupiter Custody adapter

---

## Gate 1 — Jupiter Custody Adapter (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T14:22:50Z` (`102.62h` remaining)
- **Gate End (`date -u`):** `2026-12-01T14:53:47Z` (`102.10h` remaining)
- **Items:**
  - Fetch official Jupiter Perps IDL (`PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`), `jup-ag/docs`, and live mainnet SOL & USDC Custody bytes (`data/fixtures/`): **PASS**
  - Derive exact Custody byte-offsets table (`discriminator=0..8`, `len=1117/2000`, `assets.owned=222`, `assets.locked=230`, `cumulativeInterestRate=262..278`, `lastUpdate=278..286`, `hourlyFundingDbps=286..294`, `jumpRateState=352..384`, `debt=1004..1020`, `borrowLendInterestsAccured=1020..1036`, `RATE_POWER=10^9`): **PASS**
  - Implement `programs/vise/src/adapters/jupiter.rs` (canonical owner check, discriminator + length check, `[u8; 16]` LE `u128`, jump-rate curve forward extrapolation, `hourlyFundingDbps == 0` guard, `divCeil` rounding): **PASS**
  - Verify collateral Custody -> position borrow rate mapping (`position.collateralCustody.fundingRateState.cumulativeInterestRate`) and JLP `protocolShareBps = 2500` (75% JLP / 25% protocol): **PASS**
  - Reconcile computed borrow cost against live mainnet single-step Custody transitions (SOL `dt=5s,4s,3s` -> `0` error; USDC `dt=2s` -> `0` error) and real paid `fundingFeeUsd` txs (`5DLYRhJx...` -> `3,466` uUSDC actual vs `3,466` computed, `0` uUSDC error; `4DjwZQgo...` -> `105,630` uUSDC actual vs `105,630` computed, `0` uUSDC error): **PASS**
  - Probe ByKaranteli `/api/public/jupiter?base=SOL&days=30` (responded HTTP `401 key_required`) and apply fallback caching 720 real on-chain hourly points (`349,885` mainnet positions scanned, `1,909` anchors in 30d window) to `data/sol_borrow_history_30d.json`: **PASS**
- **Cuts:** None
- **Mainnet Reference Tx Hashes (Reconciled):**
  - `5DLYRhJxh6ShrBrgP2wU7sTzc7EaiobCp82iyFptzxJgi14Y4FEzUJfUWNwoTt2pUc8b4D7uAU7V2LNtsqJACNAW` (`0` micro-USDC error)
  - `4DjwZQgoWRisPqRNDVke217AZqRLk8rHBMPqv4KGFtcMGMeZBxrgpf4Yx3nkeZ1CSoC6rikChtBAbvGqkGEvV8EA` (`0` micro-USDC error)
- **Next Gate:** Gate 2 — Core protocol

---

## Gate 2 — Core Protocol (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T14:53:47Z` (`102.10h` remaining)
- **Gate End (`date -u`):** `2026-12-01T19:08:35Z` (`97.86h` remaining)
- **Items:**
  - `RateMarket` zero-copy account (`432`B + `8`B discriminator = `440`B, alignment-safe `[u8; 16]` LE `u128` accumulators, explicit `_padding: [u8; 3]`, `min_order_qty: u64`, `adapter_version: u8`, `max_drift_secs: u64`, `late_settled: u8`): **PASS**
  - `initialize_market` (`R_max` exact micro-USDC integer divisibility check, opening rate extrapolated to live `Clock::unix_timestamp`, segregated SPL Token USDC `settlement_vault`, two zero-decimal Token-2022 mints with `market` PDA sole mint authority and `freeze_authority = None`, escrowed SOL keeper bounty): **PASS**
  - `mint_complete_set` & `redeem_complete_set` (exact `qty * r_max` micro-USDC collateralization & strict SPL vs Token-2022 separation): **PASS**
  - `settle` (permissionless at/after `epoch_end`, forward extrapolation when `custody.last_update <= epoch_end`, non-rewound `settlement_drift_secs` recording + `late_settled` flag when `last_update > epoch_end`, linear bounty decay `100% <= 30s` to `0% >= 180s` with creator refund): **PASS**
  - `redeem_long` & `redeem_short` (post-settlement redemption skipping 0-amount SPL transfers so zero-payout burns cleanly succeed down to 0 supply): **PASS**
  - Companion `vise-custody-mirror` devnet byte-mirror program (`initialize_mirror`, chunked `write_custody_bytes`, `update_rate_state`, strict owner isolation from `adapter_version = 1`): **PASS**
  - Tests (`cargo test` 11 unit tests + `tests/svm` 3 LiteSVM end-to-end tests: cloned mainnet SOL Custody full lifecycle draining `settlement_vault` to exact `0`, zero-sum conservation & zero-payout burn across zero/normal/cap-breaching/boundary regimes, and devnet mirror + midpoint `105s` 50% bounty decay + `200s` `late_settled` end-to-end): **PASS**
  - Devnet deployment (`vise` `J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK` & `vise_custody_mirror` `GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6`): **PASS**
- **Cuts:** None
- **Devnet Program IDs & Tx Hashes:**
  - `vise_custody_mirror` (`GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6`) deploy tx: `3TBXBgAUhjWPgjK4HjjzGBuGwJkamKpTRmivFoZXjmGBerenSEKY6bgfCt17BKWpYobsJWwNSRiqdQLL2xmXKNRu`
  - `vise` (`J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK`) deploy tx: `rjrQKobpuAgBGk4dEBkRjs6HZSkaYUmm4WfwZzSpd7RcpDyMUE9WqSNwctMgkV5BGMw46DRF3zsqLeHkY7mkZgv`
- **Next Gate:** Gate 3 — CLOB

---

## Gate 3 — Inline Atomic Mint-Matching CLOB (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T19:08:35Z` (`97.86h` remaining)
- **Gate End (`date -u`):** `2026-12-01T19:33:41Z` (`97.44h` remaining)
- **Items:**
  - Zero-copy `OrderBook` (`4,424`B + `8`B discriminator = `4,432`B < `10,240`B per-ix allocation limit; `MAX_ORDERS = 16`, `MAX_LEDGER_ENTRIES = 16`, `MAX_TAPE_ENTRIES = 16`, three segregated CLOB escrow vaults): **PASS**
  - Normalized pricing on implied `Rate Long` price in micro-USDC strictly bounded in `[1, r_max - 1]`, four intents (`BuyLong`, `SellLong`, `BuyShort`, `SellShort`), `IOC` and `post_only`, `min_order_qty`, deterministic self-trade block, maker-price execution, `MAX_FILLS_PER_TX = 8`: **PASS**
  - All three execution engines across all 8 match combinations (Atomic Mint-Match `2` pairs, Atomic Merge-Match `2` pairs, Secondary Fills `4` pairs): **PASS**
  - Embedded maker claim ledger + `claim_proceeds` + permissionless `claim_for(owner)` (Addendum A5) + `cancel_order` permanently unlocked before and after settlement: **PASS**
  - Property fuzz of all 5 exact solvency & conservation invariants (`1,000` full on-chain SBF `LiteSVM` multi-actor sequences + `10,000` fast multi-actor engine sequences = `16,990`+ verified fills, all 4 vaults & both mints draining to exact `0` with `0` micro-USDC leak): **PASS**
  - Adversarial suite (zero qty, `< min_order_qty`, bad prices `0 / r_max / u64::MAX`, `u64` overflow, forged Custody owner, SPL vs Token-2022 mismatch, early/duplicate settle, `OrderBookFull`, and `MAX_LEDGER_ENTRIES = 16` ledger-slot squatting defeated via auto-eviction & `claim_for`): **PASS**
  - 8-fill SBF Compute Unit benchmark (`LiteSVM` on compiled `vise.so` across 8 distinct makers): Secondary = `25,349` CU, Atomic Mint-Match = `35,177` CU, Atomic Merge-Match = `35,236` CU (`< 18%` of `200,000` default tx CU limit): **PASS**
- **Cuts:** None
- **Devnet Tx Hashes:**
  - `vise` (`J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK`) CLOB upgrade deploy tx: `2Bjp5q4ez7afgPaduywhZVRWQUf2tX9oZ8GEKW7G6mFzsjJNWTGRRUcaxNMLDdLSsJgikgjCRguMKwqNmewQssWi`
- **Next Gate:** Gate 4 — Devnet + off-chain services

---

## Gate 4 — Devnet + Off-Chain Services (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T19:33:41Z` (`97.44h` remaining)
- **Gate End (`date -u`):** `2026-12-01T19:47:45Z` (`97.20h` remaining)
- **Items:**
  - `scripts/telemetry.ts` (live mainnet Jupiter Perps SOL & USDC Custody APR, utilization, borrow-lend debt adjustment, freshness lag, and devnet `vise-custody-mirror` sync): **PASS** (`SOL-collateral longs APR = 13.13%, util = 9.99%`; `USDC-collateral shorts APR = 5.74%, util = 60.71%`)
  - `scripts/quoter.ts` (two-sided `BuyLong` + synthetic `BuyShort` programmatic quotes explicitly labeled `REFERENCE BOOTSTRAP QUOTER — NOT ORGANIC LIQUIDITY` per Addendum A7): **PASS**
  - `scripts/keeper.ts` (permissionless expiry monitor reading `SYSVAR_CLOCK_PUBKEY` and executing `settle()` within `<= 30s` freshness window): **PASS**
  - Flagship 7-Day `SOL-collateral longs` market deployed on devnet (`6VYrC4xPsQLvBoRBVpKY3tf6utL1C1nADhhSVKeFHxyp`, OrderBook `CD2iXPErvxqkUyu99SxDFTabWSgVzzL227zRvU9HyUvV`, `$100` notional, `150` bps cap, `R_max = $1.50`): **PASS**
  - Ahead-of-schedule 7-Day `USDC-collateral shorts` market deployed on devnet (`2Yzn24PtuigFfH1WYqnAMd7PxxnPNyobH4KVfJevzFDp`, OrderBook `9BF8UPyQkH5XJ25B5nN6WYDGt5QRpP9pZn448qXTiR6b`, `$100` notional, `50` bps cap, `R_max = $0.50`, Addendum A8): **PASS**
  - Real devnet Atomic Mint-Match via script (`zLHZzjtYZTAoCDKxbaPcXYjCFL41qCeE79xf4YYSiaMHCXgrrsRVMk1yrQP4tTxucthB7JPxfhSsMPPtdFmh5F6` on flagship + `2DGRnsnp46qEk64bPpRRAkuPrTWdSYSTKBvf8NkVLJ7fG6PcQdqkSoB88rmuMZcPMUVMTg2RiYnH4KJ2C1FmA9sj` on fast demo): **PASS**
  - Keeper settles fast demo market `7m68rH8uFB42uW3PkPCTHzznetAWXf2y3fSTBSxewuyb` at expiry (`settlement_drift_secs = 0`, `payout_long = 17` uUSDC, `payout_short = 1,499,983` uUSDC, `100%` bounty `10,000,000` lamports paid): **PASS**
  - Post-settlement redemptions drain all 4 demo vaults (`settlementVault = 0`, `usdcEscrow = 0`, `longEscrow = 0`, `shortEscrow = 0`) & both Token-2022 supplies (`0`, `0`) on devnet: **PASS**
- **Cuts:** None
- **Devnet Tx Hashes (`data/devnet_markets.json`):**
  - Devnet 6-dec Test USDC Mint (`3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno`): `4hRPwcjHncVsEcG9Z9rhGLCsknhHLTYWk945SVc2YpAk9F1d3EaQ8VMgicaiFs9ngFc2wdDtx6uHZYNPiS9or3x6`
  - Custody Mirror Syncs: SOL (`3bxR1Nud5gsaPNFpnzLxe68GwWXNmNVT5JYgBrhmXg6a`) `5N3eaKscf1EyfuzBfb3gtzb5W3xnLJ1KDFEee9E5bud1bKRdb8yL8TAtvVn4T5VX9VHsxoEtHsZemdP7cYQHpc5u` | USDC (`4Spvc9JFXiHFzcefsoqiMy6gXrNvqdKzcajYv4RnvrMV`) `2EveTuMyLtnE2rkNwepCBH4VcJb4wAtuFE17EPvehaNXEvDJsKuKz5RP8mSFjK9H5VBrfAwr5eqarM54svyBZr2B`
  - Flagship 7d `SOL-collateral longs` (`6VYrC4xPsQLvBoRBVpKY3tf6utL1C1nADhhSVKeFHxyp`): init `3yQ2gEU2xBiLmZCnYUhJNkAcA6SiaTXfKJ6kZGEouCBWANE1t1jVQzGUAatuXwsZuxqw3BoK6ei4284bXe1hcLd3` | book `5WJfsAPr9CFF3LCpXeAdYyLV7HrjAmNv2AHMZKVHKatFUNhn67RubtTHrgqE9sqgMfLm8bQstXH7TT6mZdH6C9XG` | Mint-Match `zLHZzjtYZTAoCDKxbaPcXYjCFL41qCeE79xf4YYSiaMHCXgrrsRVMk1yrQP4tTxucthB7JPxfhSsMPPtdFmh5F6` | Secondary `3bYCMbx2fMURhjEbDx1gJV2YAng4NYPUNSppLYSsxkPbTNdY2ASe4bPGbz5nHJJkXNcsuMMFFsu8n2uisdQ2h5fk` | Bootstrap Quotes `5VuLP85UGGg7W2Pf4WWcCNPSZ8sPHEHN3Tdhc2ATYRkGaw4BkZmtm5rBQfqzefCyQpCgTFkVi6dLbE1eebrzJ9qj`
  - Fast Demo `SOL-collateral longs` (`7m68rH8uFB42uW3PkPCTHzznetAWXf2y3fSTBSxewuyb`): init `5JNExTtqqAtkGcBNrGCeRte88szq8URg8GsWSami7sMbuth7bgbeHi7WTttqQrd6ndzottsAbAjuuGu9VmDHME7t` | Mint-Match `2DGRnsnp46qEk64bPpRRAkuPrTWdSYSTKBvf8NkVLJ7fG6PcQdqkSoB88rmuMZcPMUVMTg2RiYnH4KJ2C1FmA9sj` | Keeper Settle `34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW` | Redeem Short `4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz` | Redeem Long `2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j`
  - 7d `USDC-collateral shorts` (`2Yzn24PtuigFfH1WYqnAMd7PxxnPNyobH4KVfJevzFDp`): init `4WSy9sCAp2pzfc5nYPxyZhRmhcSUVna6N7w5gVMCSgChdn9HEuyun5UCZKiKUtHjQCo74sn1eTkEi43N8WXncFZ5` | book `zcfie5Mrw59bEcgXsjxNZfurvJuPDKNXKWaypBHESYbiTJMQpdKyQYmn5pxF11XaqF35qUVm9TezMk7kjmQ7Xkt` | Bootstrap Quotes `Gj4CaFoyiWJPz8v5qLWp1qDoz2ay93qWFHpyjPwHWrjKJWThaHew96XQRQrQHNtGgyxP6QMNMvaUNR8gboDaKps`
- **Next Gate:** Gate 5 — Frontend

---

## Gate 5 — Institutional Dark Terminal Frontend (`PASS`)
- **Gate Start (`date -u`):** `2026-12-01T19:47:45Z` (`97.20h` remaining)
- **Gate End (`date -u`):** `2026-12-02T04:01:52Z` (`88.97h` remaining)
- **Items:**
  - Next.js 14 + React 18 + Solana Wallet Adapter (`Phantom`, `Solflare`, Wallet Standard) institutional dark terminal in `app/` (`pnpm --filter vise-app build` exits `0` with zero TypeScript/build errors): **PASS**
  - Module 1 — Execution Ticket (`Cap Borrow Cost` / `Fixed-Rate Short` / `Mint / Redeem`, IOC & Post-Only flags, devnet test USDC faucet, and explicit A1/A6/A10 disclosures): **PASS**
  - Module 2 — Unified Normalized Order Book & On-Chain Execution Tape (`MINT-MATCH`, `MERGE-MATCH`, `SECONDARY` badges + Addendum A7 `BOOTSTRAP` quoter labeling): **PASS**
  - Module 3 — Live On-Chain Solvency Proof Panel verifying all 5 exact invariants against live Devnet SPL Token & Token-2022 accounts with clickable Solana Explorer links: **PASS**
  - Historical Squeeze Pain Chart (`app/src/components/SqueezePainChart.tsx`) rendered from cached 720-hour mainnet SOL Custody history (`data/sol_borrow_history_30d.json`) + interactive 7-day squeeze payoff toggle: **PASS**
  - Browser wallet executes real Devnet Atomic Mint-Match via Playwright Chromium E2E (`app/e2e/browser-mint-match.spec.ts`) and Live Solvency Panel updates from live Devnet RPC (`sets: 8 -> 11`, `settlement_vault: 12.000000 -> 16.500000 USDC`, `ALL INVARIANTS EXACT`): **PASS**
- **Cuts:** None
- **Devnet Tx Hashes (Browser Wallet E2E):**
  - Browser Wallet Atomic Mint-Match (3 contracts @ `$0.2818`, `slot 528538186`, `finalized`, `err: null`): `2wraVBRUhnp6dMHSprrWH4k2XN9NZpqFzHRhWKiVhaAvtfMsezSRBbLAEXMm7X8xz6nbdK8YPptQUfy3Wzx9Ai29`
- **Next Gate:** Gate 6 — Submission package

---

## Gate 6 — Submission Package (`PASS`)
- **Gate Start (`date -u`):** `2026-12-02T04:01:52Z` (`88.97h` remaining)
- **Gate End (`date -u`):** `2026-12-02T04:04:24Z` (`88.93h` remaining)
- **Items:**
  - Judge-ready `README.md` (problem, mechanism, exact `$100` / `150 bps` / `R_max = $1.50` worked example, verified Gate 1 byte table & `0` uUSDC reconciliation proof, architecture, 5 invariants + `1,000` SBF / `10,000` engine fuzz + `25,349`–`35,236` CU benchmark, clickable Solscan Devnet links for all programs/markets/txs, all mandatory disclosures A1/A4/A6/A7/A10, cuts/unreconciled status, roadmap): **PASS**
  - Tight 2m 45s hackathon video recording script (`DEMO_SCRIPT.md`): **PASS**
  - Final repository hygiene check (`git status` clean, zero secrets tracked, all Gates 0–6 pushed to `origin/main`): **PASS**
- **Cuts:** None
- **Unreconciled Items:** None
- **Next Gate:** Complete — Ready for Founder Demo Recording & Submission (`88.93h` before Dec 5 target)

---

## Pre-Submission Hardening Pass (`PASS`)
- **Pass Completed (`date -u`):** `2026-12-02T09:51:00Z` (`155.15h` before Dec 8 21:00 UTC deadline)
- **Scope Guard:** `programs/vise` (`J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK`) and `programs/vise-custody-mirror` (`GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6`) untouched (`git diff programs/` empty).
- **Items:**
  - **Task 1 — Carry Regime & Jump-Curve Risk Panel (`app/src/components/SqueezePainChart.tsx`, `scripts/extract-jump-curves.ts`, `app/src/data/jump_rate_curves.json`):** Extracted exact mainnet `JumpRateState` parameters (`offsets 352..384`) from verified fixtures (`SOL Custody`: `10%` floor → `35%` @ `80%` kink → `150%` max; `USDC Custody`: `0%` floor → `8.5%` @ `90%` kink → `15%` max). Default view plots piecewise-linear curve with live utilization dot, target kink, Vise implied fixed strip APR, and Vise epoch cap ceiling; toggle switches to honest **30d Realized Carry (Calm Regime)** (`12.87%`–`14.46%` APR): **PASS**
  - **Task 2 — 1-Click Devnet Test USDC Faucet (`app/src/app/api/faucet-usdc/route.ts`, `app/src/components/ViseTerminal.tsx`):** Server-side mint route validating recipient `PublicKey`, strict Devnet mint binding (`3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno`), rate limiting (`1/60s` per wallet, `10/hr` per IP), Vercel `TEST_USDC_MINT_AUTHORITY_KEYPAIR` env var (local dev fallback strictly gated on `NODE_ENV !== "production"`), prominent **`Get 1,000 Test USDC (Devnet)`** button in Execution Ticket: **PASS**
  - **Task 3 — Vercel & Production Hardening (`app/next.config.mjs`, `app/src/components/WalletRootProvider.tsx`, `app/src/app/api/telemetry/route.ts`, `app/src/app/api/rpc/devnet/route.ts`, `app/.env.example`):** `NEXT_PUBLIC_DEVNET_BURNER` defaults to `"false"` at build time; verified standard prod `next build` completely dead-code-eliminates `InjectedBrowserTestWalletAdapter` / `"Vise Browser Wallet"` from `app/.next/static/`; zero production filesystem reads outside `app/`; 10s server cache + `Cache-Control` on `/api/telemetry`: **PASS**
  - **Task 4 — Judging-Window 14-Day Rollover Script (`scripts/roll-judging-markets.ts`, `pnpm roll:judging`):** Typechecked cleanly and verified `--dry-run` against live mainnet telemetry (`SOL` 14d `cap_bps=300` / `$3.00`, `USDC` 14d `cap_bps=200` / `$2.00`, 8 deep levels × 60 contracts, atomic update of both `devnet_markets.json` files). Existing verified Devnet markets left intact for Dec 6–7 rollover: **PASS**
  - **Task 5 — Docs & Full Playwright Devnet E2E (`README.md`, `DEMO_SCRIPT.md`, `app/e2e/browser-mint-match.spec.ts`):** Zero `/home/antigravity` paths; deadline updated to **Dec 8, 2026 21:00 UTC** (judging Dec 9–15); Playwright Chromium E2E passed (`1 passed`, `0` console/page errors) verifying Jump-Rate Curve SVG + Calm Regime toggle + 1-Click Faucet via `TEST_USDC_MINT_AUTHORITY_KEYPAIR` + live Devnet Atomic Mint-Match + Solvency Panel (`sets: 11 -> 14`, `vault: 16.500000 -> 21.000000 USDC`, `ALL INVARIANTS EXACT`): **PASS**
- **Verified Hardening E2E Devnet Tx Hashes (`finalized`, `err: null`):**
  - **1-Click Devnet Test USDC Faucet (`/api/faucet-usdc`, `+1,000` Test USDC, `slot 528625019`):** `64CWUwxmr8zdqursEfV9LuaLqZJWZEeGVCjW3aYLwD3bvcU6Zen7AkNTcsA6V7U7Qn2xUH22Yw5F1PU4wHpF2Hnp`
  - **Browser Wallet Atomic Mint-Match (3 contracts @ `$0.2818`, `slot 528625025`):** `35Bk8FoMkpYchzvBKnVWmNSd7483J7n4cr5CKJtj2XLByHHVoJV4k64azP2WaEFyptzF6kz3TNefT8nSoAkTEwaj`

---

## Follow-Up Hardening Pass (`PASS`)
- **Pass Completed (`date -u`):** `2026-12-02T10:23:30Z`
- **Scope Guard:** `programs/` and mainnet reconciliation untouched.
- **Items:**
  - **1. Key Safety (`faucet-authority.json` isolation):** Added `loadMintAuthorityKeypair()` in `scripts/rpc.ts` (`MINT_AUTHORITY_KEYPAIR_PATH`, default `keypairs/faucet-authority.json`, never `deployer.json`); updated `scripts/faucet-usdc.ts`, `scripts/roll-judging-markets.ts`, `app/src/app/api/faucet-usdc/route.ts`, `app/e2e/browser-mint-match.spec.ts`, `app/.env.example`, `README.md`, and `DEMO_SCRIPT.md`; confirmed `keypairs/` is gitignored and `git log --all -- keypairs` is empty: **PASS**
  - **2. Faucet Route & Devnet UX:** Verified pubkey validation, per-wallet (`1/60s`) + per-IP (`10/hr`) limits, mainnet refusal (strengthened with Solana mainnet-beta genesis hash verification), fixed `1,000` Test USDC mint amount; added **stateless on-chain `>= 1,000` Test USDC balance guard** (HTTP `400` refusal verified in E2E) and Phantom Devnet switch hint (`Switch Phantom to Devnet (Settings > Developer Settings > Testnet Mode)`): **PASS**
  - **3. README Claims & Stale Telemetry Badge:** Fixed worked example `0.15%` row to `0.20%` (above verified `10.0%` APR / `~0.19%` 7d SOL floor); reconciled Devnet manifest tx count to exact `19/19` unique txs in `data/devnet_markets.json`; updated CU headline to `25.3k–35.2k` CU for 8 fills; added top-of-README Devnet custody-mirror vs. read-only mainnet reconciliation notice; added visible `STALE DATA · <UTC timestamp>` badge (`#telemetry-stale-badge`) on `/api/telemetry` fallback: **PASS**
  - **4. USDC 14-Day Rollover Economics:** Tightened `scripts/roll-judging-markets.ts` USDC-collateral shorts cap from `200 bps` (`$2.00` / `~52.14%` APR) to `60 bps` (`$0.60` / `~15.64%` APR, matching verified mainnet `15.0%` USDC curve max and exact `R_max` integer divisibility); `pnpm roll:judging --dry-run` green: **PASS**
  - **5. Full Verification:** `tsc --noEmit` on scripts, `pnpm roll:judging --dry-run`, standard prod `pnpm --filter vise-app build` (`PROD_BUNDLE_CLEAN`), and 2-test Playwright Devnet E2E (`2 passed`, `0` console errors): **PASS**
- **New Verified E2E Devnet Tx Hashes (fresh 0-USDC ephemeral browser wallet):**
  - **1-Click Devnet Faucet (`0.00 -> 1,000.00` Test USDC):** `4eEms75T5Nj8msegiWfRU7Wry1R295nr8xqdt1Nta9s6GK7j8MgwR4vY7v3ZjjNSf2cF8uj9yPA6oArFWUFcXwj8`
  - **Browser Atomic Mint-Match (3 contracts, `sets: 14 -> 17`, `vault: 21.000000 -> 25.500000 USDC`):** `2G8oNk4xerk4VAn3jrwRK4NHbT6R3Xy5KuLkMfSNbXntaukTZkk8rgo8wQT34Pq8CDvxawfFzhP8yqmzFX6fDBHS`

---

## Mint-Authority Rotation & SOL-Drip Hardening Pass (`PASS`)
- **Pass Completed (`date -u`):** `2026-12-02T13:38:30Z` (`151.36h` before Dec 8 21:00 UTC deadline)
- **Scope Guard:** `programs/`, program upgrade authorities, and mainnet reconciliation untouched; `keypairs/` gitignored and untracked.
- **Items:**
  - **Steps A–C — Dedicated `faucet-authority.json` Rotation:** Generated gitignored `keypairs/faucet-authority.json` (`6X9V9B2W6h8k5KT6DkvKdrerufs9mwPLZi8X7KiJNaNg`), funded with `3` Devnet SOL from `deployer` (tx `4oGcReJu...DSS5MgnV`), topped up `keeper` `+1.55` SOL from `deployer` after public `solana airdrop` rate-limited (tx `Mnti2qhP...c5Y3j9nY`; `deployer = 2.262 SOL`, `keeper = 2.045 SOL`), transferred SPL mint authority of `3L959FThiC1vprRJWdiwkSq4T95XzYibmB4qkiMctrno` via `spl-token authorize` (tx `348ZG9eP...fUnx86i`), verified via `spl-token display`: **PASS**
  - **Steps 1–2 — Same-Tx `0.025` SOL Gas Drip & 0-SOL UI Hint:** Added conditional `SystemProgram.transfer` (`0.025` SOL for `<0.01`-SOL wallets when `FAUCET_SOL_DRIP_ENABLED !== "false"` and authority `>= 0.5` SOL, gracefully skipping with clear fallback notice when `<0.5` SOL or disabled) in `app/src/app/api/faucet-usdc/route.ts`; updated `ViseTerminal.tsx` to inform 0-SOL wallets about the drip and link `https://faucet.solana.com` when unavailable: **PASS**
  - **Step 3 — Live 0-SOL / 0-USDC Fresh-Wallet E2E (Real `faucet-authority.json`):** Brand-new wallet with `0` lamports and `0` Test USDC clicked faucet once → received `0.025 SOL + 1,000 Test USDC` in 1 tx (`34cLd4Qw...aeTBH7`), verified stateless `>= 1,000` guard (`HTTP 400`), and executed live Devnet Atomic Mint-Match (`4jWFpiwW...ck1Dax1i`, `sets: 17 -> 20`, `vault: 25.500000 -> 30.000000 USDC`, `ALL INVARIANTS EXACT`, `0` console errors); Test 2 verified `STALE DATA` badge + SOL-drip unavailable `https://faucet.solana.com` link (`2 passed`): **PASS**
  - **Step 4 — README Worked Example & `roll:judging` Table Output:** Clarified per-strip (`$100`) vs 100-strip (`$10,000` position) payout columns in `README.md` Section 2 (`0.20% × $10,000 = $20.00 = 100 × $0.20`), aligned deadline/PDAs/counts across `README.md`/`STATUS.md`/`DEMO_SCRIPT.md`, and updated `scripts/roll-judging-markets.ts` to print paste-ready Section 6 market-table rows: **PASS**
- **Verified Devnet Tx Hashes (Real `faucet-authority`):**
  - **Mint Authority Rotation (`spl-token authorize`):** `348ZG9eP3iK1No8iszxsLWyVXbciAqsYyChkzrmnmWjC53W83NE1r4sRsR6w95SrvFPNQT4vwRQWvKwfXfUnx86i`
  - **Fresh 0-SOL / 0-USDC Faucet (`+1,000` Test USDC + `0.025` SOL Drip):** `34cLd4QwwLZCgqz583RiHMMBoRCeCUgUvRFifdNZ2T71oF1Ndm2sC3AQ7jV2jAGGt9mHhSEJEQEVCpBPRhaeTBH7`
  - **Fresh-Wallet Atomic Mint-Match (`3` contracts):** `4jWFpiwWY4fEZXrzVzCm4tdSPxouhSa4PwhSCLA5vvpSUD4gQhH8Xgf8sj9ocXQbwj7GaGwriCrGG5buck1Dax1i`




