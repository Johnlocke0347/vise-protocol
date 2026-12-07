# Vise: lock your Jupiter Perps borrow fee

## What's new in this hackathon

Official hackathon start date: start date unverified (not stated in repo). All **13 commits** carry git author dates from **2026-12-01 to 2026-12-07 UTC** (none predate Dec 1, 2026):
- **Dec 1 (Protocol & Mainnet Verification):** `09729f4` workspace/toolchain; `0f9dd83` Custody parser, `0`-uUSDC mainnet reconciliation, 30d history; `774552b` core `vise` + `vise-custody-mirror` & Devnet deploy; `bfbde3f` inline CLOB, 5-invariant fuzz, adversarial suite, CU benchmarks; `92d629a` Devnet markets, telemetry, quoter, `SYSVAR_CLOCK` keeper.
- **Dec 2 (Terminal & Hardening):** `bbe55e8`, `eb26915`, `ce47ac0` Next.js terminal, Playwright E2E, docs; `42211a0`, `f8be604`, `2ced28a` Jump-Rate panel, `faucet-authority` isolation + `0.025` SOL drip, stale telemetry badge, `60 bps` USDC rollover cap.
- **Dec 7 (Judging Rollover & RPC Batching):** `f0f4f9d` 14-day judging markets (SOL `300 bps`, USDC `60 bps`); `3d87ec0` batched `getMultipleAccountsInfo` RPC reads + 429 fallback.

## Real user and problem

Jupiter Perps charges leveraged traders a one-way floating hourly borrow fee (`10%` floor → `35%` at `80%` kink → `150%` max on SOL Custody), making multi-day carry unpredictable. Vise strips fixed epochs into fully pre-collateralized Token-2022 tokens: **leveraged traders hold `Rate Long`** (reimbursed up to `R_max` to budget carry), while **JLP holders / yield desks hold `Rate Short`** (an approximate borrow-fee beta hedge with disclosed basis risk; JLP earns `75%` of fees, `protocolShareBps = 2500`). Zero liquidation applies strictly to Vise strips; your underlying Jupiter Perps position can still be liquidated. **Next:** Phoenix and Drift funding-rate markets (planned, not built).

## Working end-to-end demo

**Browser flow (two app clicks plus wallet approvals):**
1. Open [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app).
2. Switch Phantom to Devnet (`Settings, Developer Settings, Testnet Mode`; Solflare Devnet also supported) and connect.
3. Click **`Get 1,000 Test USDC (Devnet)`** (drips `0.025` Devnet SOL for `< 0.01`-SOL wallets).
4. Under **`Cap Borrow Cost`**, click **`Buy 2 Rate Long`** and approve to execute a live **Atomic Mint-Match**; verify the **`MINT-MATCH`** tape badge and **`ALL INVARIANTS EXACT`** in the **Live On-Chain Solvency Proof** panel.

**Devnet proofs (`18/18` unique finalized manifest txs; see [README §6](README.md#6-live-solana-devnet-deployments--verified-tx-hashes)):**
- Live 14d SOL (`300 bps` / `$3.00`, Dec 7–21): [`39q8...tm51`](https://solscan.io/account/39q8N4GaRsZRqxBXC6n4VyCjnE4BwhuQsPs6mHgJtm51?cluster=devnet) · Live 14d USDC (`60 bps` / `$0.60`): [`J7U4...rBzX`](https://solscan.io/account/J7U4HWYNdWSybiG1XmXnXKDeTKNcpuRoSVaujxMMrBzX?cluster=devnet)
- Settled & drained 40s demo (`7m68...wuyb`): [Settle `34hW...UkqW`](https://solscan.io/tx/34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW?cluster=devnet) → [Drain Short `4SHf...yXDz`](https://solscan.io/tx/4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz?cluster=devnet) → [Drain Long `2Y5D...452j`](https://solscan.io/tx/2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j?cluster=devnet)

**CLI reproduction (3 commands):** `pnpm build:sbf` → `cargo test` → `pnpm test:svm`

## Why Solana

Vise deserializes Jupiter Perps' live `Custody` account bytes directly inside `settle()` with zero external oracles. Segregated SPL USDC vaults back zero-decimal Token-2022 strips, while batched CPIs (`ExecutionPlan`) execute 8-fill sweeps across 8 makers in `25.3k–35.2k` CU. Permissionless keepers settle at expiry for a linearly decaying SOL bounty.

## Execution quality

- **Mainnet Reconciliation:** `0` uUSDC error using `div_ceil` and active borrow-lend `debt` adjustment against live `Custody` transitions and paid `fundingFeeUsd` events.
- **Invariants & Fuzzing:** All 5 integer solvency invariants verified across `10,000` engine + `1,000` SBF `LiteSVM` sequences (exact `0` vault drain).
- **Compute & Zero-Oracle Settlement:** `25,349`–`35,236` CU 8-fill sweeps across 8 makers; full proofs in [`docs/VERIFICATION.md`](docs/VERIFICATION.md).
