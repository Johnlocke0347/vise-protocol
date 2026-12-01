# Vise Protocol

**Fixed-rate, fixed-term perpetual borrow-rate strips on Solana, settled directly against Jupiter Perps Custody state.**

> Status: Active hackathon build. Full documentation, worked examples, verified mainnet offsets, devnet addresses, invariants, and disclosures will be populated through Gates 1–6.

## Overview

Vise strips a time-bounded epoch of a Jupiter Perps collateral Custody's `fundingRateState.cumulativeInterestRate` accumulator into two complementary, fully collateralized zero-decimal Token-2022 assets:
- **Rate Long**: Floating-rate receiver / borrow-cost cap up to `R_max`.
- **Rate Short**: Fixed-rate leg / cap complement (`R_max - payout_long`).

## Workspace Layout

- `programs/vise` — Core Vise Protocol Anchor program (Custody adapter, complete-set vault, settlement, unified inline CLOB).
- `programs/vise-custody-mirror` — Isolated devnet Custody byte-mirror companion program for devnet demonstrations.
- `tests/` — Rust & TypeScript integration, invariant fuzzing, adversarial, and compute-unit benchmark suites.
- `scripts/` — Mainnet telemetry, permissionless settlement keeper, and transparent bootstrap reference quoter.
- `app/` — Dark-mode execution terminal with live on-chain solvency verification.
- `data/` — Mainnet Custody fixtures and cached historical borrow-rate series.
- `SPEC.md` — Technical specification.
- `DECISIONS.md` — Empirical verification and engineering decision log.
- `STATUS.md` — Gate-by-gate execution status and timestamps.

## Key Disclosures (Summary)

- **Zero-liquidation scope**: Zero-liquidation applies strictly to Vise positions (fully collateralized upfront by `R_max` USDC per contract). A trader's underlying Jupiter Perps position remains subject to Jupiter's own margin and liquidation rules prior to Vise epoch settlement.
- **Fixed-notional & fixed-duration**: Vise strips hedge a fixed notional over a fixed epoch window (`[epoch_start, epoch_end]`).
- **Custody-specific accumulators**: Each market tracks a single Jupiter Perps collateral Custody's `fundingRateState.cumulativeInterestRate` (e.g., `SOL-collateral longs`). A USDC-custody market covers only USDC-collateral shorts, not all shorts.
- **Settlement timing**: Markets settle permissionlessly at or after `epoch_end`, extrapolating forward when `last_update <= epoch_end` and recording exact `settlement_drift_secs` on-chain otherwise ("settled at epoch end within recorded drift", flagged as late-settled if drift exceeds threshold).
- **JLP basis risk**: Rate Short provides an approximate borrow-fee beta hedge for JLP holders with disclosed basis risk (utilization changes, pool AUM shifts, trading/liquidation fees, and multi-asset pool composition), never an exact JLP yield lock.
- **Bootstrap quoter**: Off-chain reference quotes are a transparent bootstrap market maker, not organic third-party liquidity.
- **Account contention & 10KB growth ceiling**: Each market uses a single bounded inline `OrderBook` account (16 resting orders, 16 maker claim ledger slots), which represents a write-lock contention point per market and respects Solana's 10KB per-instruction account growth limit.
