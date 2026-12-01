# Vise Protocol — Build Status

**Deadline:** 2026-12-05 21:00:00 UTC (target completion >= 3h early: 2026-12-05 18:00:00 UTC)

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

## Gate 3 — Inline Atomic Mint-Matching CLOB (In Progress)
- **Gate Start (`date -u`):** `2026-12-01T19:08:35Z` (`97.86h` remaining)

