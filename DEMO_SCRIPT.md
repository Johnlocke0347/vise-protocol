# Vise Protocol — Hackathon Demo Video Script (2m 45s)

**Target Length:** 2 minutes 45 seconds (~375 spoken words at steady institutional pacing)  
**Pre-Recording Checklist:**
1. Open the Vise Terminal (Vercel production URL or `http://localhost:3000`) at `1920×1080` (100% browser zoom, dark mode).
2. Switch Phantom browser extension to **Solana Devnet** (`Settings > Developer Settings > Testnet Mode`). Even a fresh `0`-SOL Devnet wallet works out of the box—the 1-click faucet drips `0.025` Devnet SOL alongside `1,000` Test USDC.
3. Have a second browser tab ready on Solscan Devnet (`https://solscan.io/?cluster=devnet`) to click straight into the live transaction you execute.

---

### [0:00 – 0:28] Hook & On-Chain Jump-Rate Curve Risk (Screen: Top Telemetry Bar + Bottom Carry Regime & Jump-Curve Risk Panel)
**Visual:** Start on the Vise terminal showing the live Mainnet Jupiter Perps telemetry strip at the top (`SOL-Collateral Longs` APR & utilization) and the default **On-Chain Jump-Rate Curve** view at the bottom—pointing out the live utilization dot, the **80% utilization kink (`35%` → `150%` APR)**, **Vise's Fixed Strip APR**, and **Vise's Epoch Cap Ceiling**. Briefly click **`30d Realized Carry (Calm Regime)`** (`12.87%–14.46%` APR) and toggle back to the Jump-Rate Curve.

> **Narration:**  
> "Every day, hundreds of millions in Solana perp volume runs through Jupiter Perps. Unlike peer-to-peer funding, Jupiter charges traders a one-way variable hourly borrow fee driven by this on-chain piecewise-linear jump-rate curve—extracted directly from mainnet SOL Custody bytes. Below 80% utilization, rates sit calmly around 13% APR, as our 30-day realized mainnet series shows. Cross the 80% kink, and borrow costs rocket up to 150% APR.  
> **Vise** lets traders lock in cheap Rate Long protection *during* calm carry regimes—stripping a time-bounded epoch of Jupiter's on-chain Custody accumulator into two fully collateralized, zero-decimal Token-2022 assets: **Rate Long** and **Rate Short**."

---

### [0:28 – 0:55] Zero Oracles, Direct Custody State & Exact Worked Example (Screen: Market Bar + Solvency Panel)
**Visual:** Highlight the Market Bar (`SOL-collateral longs`, `$100` notional, cap bps, `R_max`) and point to the Custody Mirror & RateMarket Solscan links.

> **Narration:**  
> "Vise uses **zero external oracles** and **zero liquidations inside Vise**. Every contract locks exact `R_max` inside a segregated SPL USDC settlement vault before any strip exists.  
> On our 7-day flagship (`$1.50` cap per `$100` notional), buying 100 Rate Longs (`$10,000` notional) for `$25` locks your net carry at exact `$25` even if 7-day borrow costs jump to `$100`. And our Rust Custody adapter isn't guessed—we reconciled every byte offset, active borrow-lend `debt` adjustment, and `divCeil` rule against live mainnet Jupiter Custodies and real paid `fundingFeeUsd` transactions with **zero micro-USDC error**."

---

### [0:55 – 1:48] Live Devnet Phantom Trade: 1-Click Faucet + Atomic Mint-Match (Screen: Connect Phantom -> 1-Click Faucet -> Trade Ticket -> Unified Book -> Solvency Panel)
**Visual:**  
1. Click **Select Wallet** -> connect **Phantom** (Devnet).  
2. Click **`Get 1,000 Test USDC (Devnet)`**—show the single-tx confirmation minting `1,000` Test USDC (plus an automatic `0.025` Devnet SOL gas drip for `<0.01`-SOL wallets, backed by the dedicated `faucet-authority` keypair) and wallet balance jumping by `+$1,000.00`.  
3. Point to the **Unified Normalized Order Book** showing `ASK (BuyShort)` tagged **`BOOTSTRAP`** (explicitly noting it is a transparent programmatic bootstrap quoter, not organic liquidity).  
4. Under **`Cap Borrow Cost`**, enter **`2`** contracts, click **`Cross Best Quote`**, and click **`Buy 2 Rate Long`**. Approve in Phantom.  
5. As soon as the green confirmation banner appears, point directly to:
   - **`On-Chain Execution Tape`**: new **`MINT-MATCH`** badge row.
   - **`Live On-Chain Solvency Proof`**: `Complete Sets Outstanding` increments by **`+2`**, `Segregated Settlement Vault` increments by exact `2 × R_max`, and all applicable invariants read **`EXACT (0 ERR)`**.

> **Narration:**  
> "Let's trade live on Solana Devnet with Phantom. Any judge with a fresh zero-SOL, zero-USDC Devnet wallet can click **`Get 1,000 Test USDC (Devnet)`** right in the ticket to receive 1,000 Test USDC plus a 0.025 Devnet SOL gas drip in a single transaction.  
> On the unified CLOB, our transparent bootstrap quoter is resting a USDC `Buy Short` order—rendered as a synthetic Ask on Rate Long. Neither side manually mints complete sets.  
> I'll buy 2 Rate Longs across that quote. In a single atomic transaction—clocking just 25.3k to 35.2k compute units across 8 distinct makers thanks to batched CPIs via `ExecutionPlan`—Vise routes both sides' USDC into the settlement vault, mints 2 Token-2022 Longs directly to Phantom, and credits 2 Shorts to the maker's embedded claim ledger.  
> Look at the tape: **`MINT-MATCH`**. And on the right, the Live Solvency Proof panel updates from Devnet RPC with every invariant reading **`EXACT (0 ERR)`**."

---

### [1:48 – 2:20] Anti-Lookback Settlement & Exact Zero Drain (Screen: Click "SOL-collateral longs · Settled Demo" Tab)
**Visual:** Click the **`SOL-collateral longs · Settled Demo`** market tab. Point to:
- `SETTLED (drift 0s)`
- `Segregated Settlement Vault: 0.000000 USDC`
- All 5 invariants showing `EXACT (0 ERR)` (`0 == 0` vault drain, `17 + 1499983 = 1500000 == R_max`).

> **Narration:**  
> "Now let's switch to our settled 40-second Devnet demo market. Because Jupiter updates Custody accumulators lazily, Vise never pretends to rewind time: at expiry, a permissionless keeper settles within recorded drift—earning a linearly decaying SOL bounty—extrapolating forward when `last_update <= epoch_end` or flagging `late_settled` if drift exceeds threshold.  
> After our keeper settled this market at zero seconds drift and both sides redeemed, all four vaults and both Token-2022 supplies drained cleanly to **exact zero**."

---

### [2:20 – 2:45] Security, Honest Boundaries & Close (Screen: Solscan Devnet Link / Terminal Overview)
**Visual:** Click the Solscan Devnet link on the confirmation banner (showing confirmed on-chain tx), then return to the terminal overview.

> **Narration:**  
> "We verified this with 1,000 full on-chain SBF `LiteSVM` fuzz sequences plus 10,000 engine fuzz sequences proving all five invariants with zero micro-USDC leakage, plus adversarial tests defeating ledger-slot squatting via permissionless `claim_for`.  
> We're explicit about boundaries too: zero-liquidation applies to Vise strips—not your underlying Jupiter perp margin—and Rate Short is an approximate borrow-fee beta hedge for JLP with disclosed basis risk.  
> Vise brings native, zero-oracle perpetual borrow-rate strips to Solana. Thank you."
