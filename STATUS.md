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

## Gate 2 — Core Protocol (In Progress)
- **Gate Start (`date -u`):** `2026-12-01T14:53:47Z` (`102.10h` remaining)
