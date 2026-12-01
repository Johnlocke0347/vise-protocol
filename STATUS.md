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

## Gate 1 — Jupiter Custody Adapter (In Progress)
- **Gate Start (`date -u`):** `2026-12-01T14:22:50Z` (`102.62h` remaining)
