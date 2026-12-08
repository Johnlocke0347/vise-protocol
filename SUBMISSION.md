# Vise: lock your Jupiter Perps borrow fee

**Live terminal:** [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app) | **Demo video:** [https://youtu.be/zNyqMzB6wVg](https://youtu.be/zNyqMzB6wVg)

## Real user and problem

Jupiter Perps charges leveraged traders a one-way floating hourly borrow fee (`10%` floor → `35%` at `80%` kink → `150%` max on SOL Custody), making multi-day carry unpredictable. Vise strips fixed epochs into 100% pre-collateralized Token-2022 tokens: **leveraged traders hold `Rate Long`** (reimbursed up to `R_max` to budget carry), while **JLP holders / yield desks hold `Rate Short`** (an approximate borrow-fee beta hedge with disclosed basis risk; JLP earns `75%` of fees, `protocolShareBps = 2500`). Zero liquidation applies strictly to Vise strips; your underlying Jupiter Perps position can still be liquidated. **Next:** Phoenix and Drift funding-rate markets (planned, not built).

## Working end-to-end demo

**Browser flow (two app clicks plus wallet approvals):**
1. Open [https://vise-protocol.vercel.app](https://vise-protocol.vercel.app).
2. Switch Phantom to Devnet (`Settings, Developer Settings, Testnet Mode`; Solflare Devnet also supported) and connect.
3. Click **`Get 1,000 Test USDC (Devnet)`** (mint `82WHxUfJ...jCJZ`, isolated `faucet-authority` `JDDHWuCB...unB6`; drips `0.025` Devnet SOL for `< 0.01`-SOL wallets).
4. Under **`Cap Borrow Cost`**, click **`Buy 2 Rate Long`** and approve to execute a live **Atomic Mint-Match**; verify the **`MINT-MATCH`** tape badge and **`ALL INVARIANTS EXACT`** in **Live On-Chain Solvency Proof**.

**Devnet proofs (`18/18` unique finalized manifest txs; see [README §6](README.md#6-live-solana-devnet-deployments--verified-tx-hashes)):**
- Active 14d SOL (`300 bps` / `$3.00`, Dec 8–22): [CxPF...ABm5](https://solscan.io/account/CxPFWHcLNKTeFPYyiKVbebyto7i4gX979nDX5UGiABm5?cluster=devnet) ([Init 3nzX...u4TBV](https://solscan.io/tx/3nzXKUvyrHrUkrK4rEJG66EgRghb9kFUosWk8zZ8kt39h8SiPtDHDQoMPMREFd5UfpkGtJQK47kLZcGDSHFu4TBV?cluster=devnet)) · Active 14d USDC (`60 bps` / `$0.60`): [o15q...EtLk](https://solscan.io/account/o15q51zGNTjSN7omGU7RUu3mH3wMGN5QhtS8zysEtLk?cluster=devnet) ([Init 2hEn...JY5HE](https://solscan.io/tx/2hEnc5uarSXtoLePfXyYszfpLtWRCfik7JuwCykNDnRvvhhMXxcrXz8uJo771t7c7TSFygJ7h62PcrYGHWiJY5HE?cluster=devnet))
- Settled & drained 40s demo (`7m68...wuyb`): [Settle 34hW...UkqW](https://solscan.io/tx/34hWxU6XqWq1anGeGmWXoh456pXb4NHAHYfhahktYxMq9r7XkjkbH1JGaAxzJJ636Jt8KFehPk9UJhdy3e99UkqW?cluster=devnet) → [Drain Short 4SHf...yXDz](https://solscan.io/tx/4SHfm9ADWTVePfGwCN5bcHQ2WrkwWJRCBF638Jp5xuvoCV3gpxhKxXBbk7Afg2Y2Qm4bMStuRY6YV34Ubp8ZyXDz?cluster=devnet) → [Drain Long 2Y5D...452j](https://solscan.io/tx/2Y5DhagiD6km8dMD6pryxUDZj49znusSiXuuH2befHWdpNpuGyMUcS8DM8fddAYSRDUoTBtp4gqv5A7wCzx9452j?cluster=devnet)
- Live browser Atomic Mint-Match (2 contracts @ `$0.5187`): [3Pyc...x2uz](https://solscan.io/tx/3PycCUuFPVnAG8QVVLnpnLj2mge3VfhVC2puo4VcRL6rUVt9EDihdWT6uRpzHS9NFxdSxHaVQnsnFM3vnM4Gx2uz?cluster=devnet)

**CLI reproduction:** `pnpm build:sbf` → `cargo test` → `pnpm test:svm`

## Why Solana

Vise deserializes Jupiter Perps' live `Custody` account bytes inside `settle()` (Devnet: isolated Custody byte mirror, `adapter_version = 2`; `adapter_version = 1` parses canonical mainnet bytes, reconciled to `0` uUSDC error, mainnet activation subject to security audit) with zero external oracles. Segregated SPL USDC vaults back zero-decimal Token-2022 strips, while batched CPIs (`ExecutionPlan`) execute 8-fill sweeps across 8 makers in `25.3k–35.2k` CU. Permissionless keepers settle at expiry via `SYSVAR_CLOCK` for a linearly decaying SOL bounty.

## Execution quality

- **Mainnet Reconciliation:** `0` uUSDC error using `div_ceil` and active borrow-lend `debt` adjustment against live `Custody` transitions and paid `fundingFeeUsd` events.
- **Invariants & Fuzzing:** All 5 integer solvency invariants verified across `1,000` randomized sequences executing the compiled SBF binary in LiteSVM + `10,000` Rust engine sequences (exact `0` vault drain).
- **Compute & Proofs:** `25,349`–`35,236` CU 8-fill sweeps across 8 makers; full proofs in [docs/VERIFICATION.md](docs/VERIFICATION.md).

## What's new in this hackathon

Hackathon start date unverified. All **27 commits** carry git author dates from **2026-12-01 to 2026-12-08 UTC**, none before Dec 1: Dec 1 built the Custody parser, `0`-uUSDC reconciliation, core `vise` + mirror programs, inline CLOB, fuzz/adversarial suites, and Devnet services; Dec 2 shipped the Next.js terminal, Playwright E2E, Jump-Rate panel, and isolated faucet; Dec 7–8 added RPC batching, `docs/VERIFICATION.md`, fresh Test USDC mint/faucet isolation, active Dec 8–22 14d markets, and `scripts/record-demo.ts`.
