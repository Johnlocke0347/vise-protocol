# Vise Protocol — Engineering Decisions & Verification Log

All architectural decisions, empirical mainnet verifications (Addendum A9), fallbacks (Rule R3), and scope adjustments (Rule R4) are logged here chronologically.

## Gate 0 — Toolchain & Workspace Setup
- **D0.1 — Environment & Toolchain:** Running on native Linux x86_64 (`Ubuntu 24.04`, Rust `1.100.0`, Node `v22.23.5`, `pnpm 12.21.0`). Installing Agave/Solana CLI (`v4.4.x`, matching Solana mainnet-beta `4.4.2` and devnet `4.5.0-beta.0`) alongside `avm` and Anchor `0.32.3` (`anchor-lang` / `anchor-spl` `0.32.3` with built-in `spl-token` and `spl-token-2022` support).
- **D0.2 — RPC & Keypair Hygiene:** Configured shared RPC resolution to prefer `HELIUS_API_KEY` / custom `.env` endpoints when present and fall back to public `https://api.mainnet-beta.solana.com` and `https://api.devnet.solana.com` with exponential retry/backoff. Added `.env`, `keypairs/`, `target/`, and `node_modules/` to `.gitignore`. Keypairs (`deployer.json`, `quoter.json`, `keeper.json`) live strictly inside `./keypairs/` and are never overwritten once generated.
- **D0.3 — Solana Platform-Tools MSRV Compatibility:** Agave `4.4.2` / Anchor `0.32.3` compiles SBF programs using `platform-tools v1.51.1` (Cargo `1.84.0`). Set `rust-version = "1.84"` on workspace program crates and generated `Cargo.lock` with `--config 'resolver.incompatible-rust-versions="fallback"'` plus `blake3 = 1.5.5` so zero `edition2024` crates enter `Cargo.lock` and plain `anchor build` works deterministically.
