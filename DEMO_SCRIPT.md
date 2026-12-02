# Vise Protocol — Hackathon Demo Video Script (2m 45s)

**Target Length:** 2 minutes 45 seconds (~370 spoken words at steady institutional pacing)  
**Pre-Recording Checklist:**
1. Open the Vise Terminal (`http://localhost:3000` or your Vercel URL) at `1920×1080` (100% browser zoom, dark mode).
2. Switch Phantom browser extension to **Solana Devnet** with ≥ `0.1` Devnet SOL.
3. Have a second browser tab ready on Solscan Devnet (`https://solscan.io/?cluster=devnet`) to click straight into the live transaction you execute.

---

### [0:00 – 0:25] Hook & The Structural Problem (Screen: Top Telemetry Bar + Bottom 30d Chart)
**Visual:** Start on the Vise terminal showing the live Mainnet Jupiter Perps telemetry strip at the top (`SOL-Collateral Longs` APR & utilization) and hover across the **30-day cached mainnet SOL Custody chart** at the bottom, then toggle **"7d Squeeze Carry Payoff"**.

> **Narration:**  
> "Every day, hundreds of millions in Solana perp volume runs through Jupiter Perps. Unlike peer-to-peer funding, Jupiter charges traders a one-way variable hourly borrow fee driven by pool utilization—which can spike from 13% to 150% APR during squeezes and silently drain margin.  
> **Vise** strips a time-bounded epoch of Jupiter Perps' on-chain Custody borrow accumulator into two fully collateralized, zero-decimal Token-2022 assets: **Rate Long**, which caps a trader's borrow cost up to `R_max`, and **Rate Short**, the exact cap complement."

---

### [0:25 – 0:55] Zero Oracles, Direct Custody State & Exact Worked Example (Screen: Market Bar + Solvency Panel)
**Visual:** Highlight the Market Bar (`SOL-collateral longs · 7d Flagship`, `$100` notional, `150 bps` cap, `R_max = $1.50`) and point to the Custody Mirror & RateMarket Explorer links.

> **Narration:**  
> "Vise uses **zero external oracles** and **zero liquidations inside Vise**. Every contract locks exact `R_max`—here, `$1.50` per `$100` of SOL-collateral long notional—inside a segregated SPL USDC settlement vault before any strip exists.  
> If you buy 100 Rate Long contracts for `$25` and 7-day borrow fees spike to 1% (`$100`), your strips pay `$100`, locking your net carry at exact `$25`. And our Rust Custody adapter isn't guessed—we verified every byte offset, borrow-lend debt adjustment, and `divCeil` rule against live mainnet Jupiter Custodies and real paid `fundingFeeUsd` transactions with **zero micro-USDC error**."

---

### [0:55 – 1:45] Live Devnet Browser-Wallet Atomic Mint-Match (Screen: Connect Phantom -> Trade Ticket -> Unified Book -> Solvency Panel)
**Visual:**  
1. Click **Select Wallet** -> connect **Phantom** (Devnet).  
2. If Test USDC is `0.00`, click **`+1,000 Test USDC`** (local devnet faucet).  
3. Point to the **Unified Normalized Order Book** showing `ASK (BuyShort)` tagged **`BOOTSTRAP`** (explicitly noting it is a transparent programmatic bootstrap quoter, not organic liquidity).  
4. Under **`Cap Borrow Cost`**, enter **`2`** contracts, click **`Cross Best Quote`**, and click **`Buy 2 Rate Long`**. Approve in Phantom.  
5. As soon as the green confirmation banner appears, point directly to:
   - **`On-Chain Execution Tape`**: new **`MINT-MATCH`** badge row.
   - **`Live On-Chain Solvency Proof`**: `Complete Sets Outstanding` increments by **`+2`**, `Segregated Settlement Vault` increments by exact **`+$3.000000 USDC`**, and all applicable invariants read **`EXACT (0 ERR)`**.

> **Narration:**  
> "Let's execute a live trade on Solana Devnet with Phantom. On the unified CLOB, the bootstrap quoter is resting a USDC `Buy Short` order—rendered as a synthetic Ask on Rate Long. Neither side needs to manually mint complete sets.  
> I'll buy 2 Rate Long contracts across that quote. In a single atomic transaction—clocking just 35,000 compute units even across 8 makers—Vise pulls my USDC and the maker's escrowed USDC into the settlement vault, mints 2 Token-2022 Longs directly to my wallet, and credits 2 Shorts to the maker's embedded claim ledger.  
> Look at the tape: tagged **`MINT-MATCH`**. And look at the Live Solvency Proof panel on the right: complete sets jumped by 2, the settlement vault increased by exact `$3.000000`, and every on-chain invariant verifies exact to the single micro-USDC."

---

### [1:45 – 2:20] Anti-Lookback Settlement & Exact Zero Drain (Screen: Click "SOL-collateral longs · Settled Demo" Tab)
**Visual:** Click the **`SOL-collateral longs · Settled Demo`** market tab. Point to:
- `SETTLED (drift 0s)`
- `Segregated Settlement Vault: 0.000000 USDC`
- All 5 invariants showing `EXACT (0 ERR)` (`0 == 0` vault drain, `17 + 1499983 = 1500000 == R_max`).

> **Narration:**  
> "Now let's switch to our settled 40-second Devnet demo market. Because Jupiter updates Custody accumulators lazily, Vise never pretends to rewind time: at expiry, a permissionless keeper settles within recorded drift—earning a linearly decaying SOL bounty—extrapolating forward when `last_update <= epoch_end` or flagging `late_settled` if drift exceeds threshold.  
> After our keeper settled this market at zero seconds drift and both sides redeemed, every single vault and Token-2022 supply drained cleanly to **exact zero**."

---

### [2:20 – 2:45] Security, Honest Boundaries & Close (Screen: Explorer Link / Repo Tests Slide)
**Visual:** Click the Devnet Explorer link on the confirmation banner (showing confirmed on-chain tx), then return to the terminal overview.

> **Narration:**  
> "We backed this with 1,000 full on-chain SBF `LiteSVM` fuzz sequences plus 10,000 engine fuzz sequences verifying all five invariants with zero micro-USDC leakage, plus adversarial tests including ledger-slot squatting defeated by permissionless `claim_for`.  
> We're upfront about boundaries too: zero-liquidation applies to Vise strips—not your underlying Jupiter perp margin—and Rate Short is an approximate borrow-fee beta hedge for JLP with disclosed basis risk.  
> Vise brings native, zero-oracle perpetual borrow-rate strips to Solana. Thank you."
