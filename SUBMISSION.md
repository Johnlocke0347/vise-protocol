# Vise: lock your Jupiter Perps borrow fee

**Live terminal:** [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app) | **Demo video:** [TODO\_VIDEO\_LINK](https://www.google.com/search?q=TODO_VIDEO_LINK)

## Real user and problem

Jupiter Perps charges leveraged traders a one-way floating hourly borrow fee (`10%` floor → `35%` at `80%` kink → `150%` max on SOL Custody), making multi-day carry unpredictable. Vise strips fixed epochs into 100% pre-collateralized Token-2022 tokens: **leveraged traders hold `Rate Long`** (reimbursed up to `R_max` to budget carry), while **JLP holders / yield desks hold `Rate Short`** (an approximate borrow-fee beta hedge with disclosed basis risk; JLP earns `75%` of fees, `protocolShareBps = 2500`). Zero liquidation applies strictly to Vise strips; your underlying Jupiter Perps position can still be liquidated. **Next:** Phoenix and Drift funding-rate markets (planned, not built).

## Working end-to-end demo

**Browser flow (two app clicks plus wallet approvals):**
1. Open [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app).
2. Switch Phantom to Devnet (`Settings, Developer Settings, Testnet Mode`; Solflare Devnet also supported) and connect.
3. Click **`Get 1,000 Test USDC (Devnet)`** (mint `5cub98Js...35y4`, isolated `faucet-authority` `EbvbK5qM...tTZH`; drips `0.025` Devnet SOL for `< 0.01`-SOL wallets).
4. Under **`Cap Borrow Cost`**, click **`Buy 2 Rate Long`** and approve to execute a live **Atomic Mint-Match**; verify the **`MINT-MATCH`** tape badge and **`ALL INVARIANTS EXACT`** in **Live On-Chain Solvency Proof**.

**Devnet proofs (`18/18` unique finalized manifest txs; see [README §6](https://www.google.com/search?q=README.md%236-live-solana-devnet-deployments--verified-tx-hashes)):**
- Active 14d SOL (`300 bps` / `$3.00`, Dec 8–22): [56U6...FbJC](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Faccount%2F56U6dMCY9YLXd5JDK8pdMKdTfzjiXTWcbd1w62BDFbJC%3Fcluster%3Ddevnet) ([Init 2v5F...4j9qD](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Ftx%2F2v5Fsa19KN37SPgEC3aDUxnGH2S4Aovg7FsuCQL7125FTkrWFdShQZ9s2tDfV2uygKSvtZmjQp3qiodZz7T4j9qD%3Fcluster%3Ddevnet)) · Active 14d USDC (`60 bps` / `$0.60`): [8z8o...RvwW](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Faccount%2F8z8oGSQwtjbyGpooUerePjEjKgrFmtwWxWjqRvjzRvwW%3Fcluster%3Ddevnet) ([Init 24RJ...jp5WG](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Ftx%2F24RJPX1meEWi2zF32WmpNSGfaV3QBXhixoY6iTeYk66yEjZAcRoUJdfJsFmMz7EpGE1gdGn8agSi35oZT5Cjp5WG%3Fcluster%3Ddevnet))
- Settled & drained 40s demo (`7m68...wuyb`): [Settle 34hW...UkqW](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Ftx%2F34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW%3Fcluster%3Ddevnet) → [Drain Short 4SHf...yXDz](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Ftx%2F4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz%3Fcluster%3Ddevnet) → [Drain Long 2Y5D...452j](https://www.google.com/search?q=https%3A%2F%2Fsolscan.io%2Ftx%2F2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j%3Fcluster%3Ddevnet)

**CLI reproduction:** `pnpm build:sbf` → `cargo test` → `pnpm test:svm`

## Why Solana

Vise deserializes Jupiter Perps' live `Custody` account bytes directly inside `settle()` with zero external oracles. Segregated SPL USDC vaults back zero-decimal Token-2022 strips, while batched CPIs (`ExecutionPlan`) execute 8-fill sweeps across 8 makers in `25.3k–35.2k` CU. Permissionless keepers settle at expiry via `SYSVAR_CLOCK` for a linearly decaying SOL bounty.

## Execution quality

- **Mainnet Reconciliation:** `0` uUSDC error using `div_ceil` and active borrow-lend `debt` adjustment against live `Custody` transitions and paid `fundingFeeUsd` events.
- **Invariants & Fuzzing:** All 5 integer solvency invariants verified across `10,000` engine + `1,000` SBF `LiteSVM` sequences (exact `0` vault drain).
- **Compute & Proofs:** `25,349`–`35,236` CU 8-fill sweeps across 8 makers; full proofs in [docs/VERIFICATION.md](https://www.google.com/search?q=docs%2FVERIFICATION.md).

## What's new in this hackathon

Official hackathon start date unverified (not stated in repo). All **18 commits** carry git author dates from **2026-12-01 to 2026-12-08 UTC** (none predate Dec 1): Dec 1 (`09729f4`–`92d629a`) built the Custody parser, `0`-uUSDC reconciliation, core `vise` + mirror programs, inline CLOB, fuzz/adversarial suites, and Devnet services; Dec 2 (`bbe55e8`–`2ced28a`) shipped the Next.js terminal, Playwright E2E, Jump-Rate panel, and isolated faucet; Dec 7–8 (`f0f4f9d`–`9e015e8`) added RPC batching, `docs/VERIFICATION.md`, fresh Test USDC mint/faucet isolation, active Dec 8–22 14d judging markets, and `scripts/record-demo.ts`.
