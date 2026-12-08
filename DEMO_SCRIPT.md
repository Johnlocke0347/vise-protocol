# Vise Protocol — Hackathon Demo Video Script (2m 45s)

**Target Length:** 2 minutes 45 seconds (~375 spoken words at steady institutional pacing)  
**Pre-Recording Checklist:**
1. Open the Vise Terminal (`https://vise-protocol.vercel.app` or `http://localhost:3100` via `scripts/record-demo.ts`) at `1920×1080` (100% browser zoom, dark mode).
2. Confirm the active **14-Day Judging Flagship** tab (`SOL-collateral longs`, market `56U6...FbJC`, `300 bps` / `$3.00` `R_max`, active **Dec 8–22, 2026**) is selected.
3. For manual Phantom recording, switch Phantom to **Solana Devnet** (`Settings > Developer Settings > Testnet Mode`). For automated recording (`scripts/record-demo.ts`), the fresh throwaway recorder wallet is pre-funded with `0.05` Devnet SOL for transaction fees before recording starts; the 1-click faucet is clicked live in the UI to mint `1,000` Test USDC (`5cub98Js...35y4`).
4. Have a second browser tab ready on Solscan Devnet (`https://solscan.io/?cluster=devnet`) to click straight into the confirmed on-chain transaction.

---

### [0:00 – 0:28] Hook & On-Chain Jump-Rate Curve Risk (Screen: Top Telemetry Bar + Bottom Carry Regime & Jump-Curve Risk Panel)
**Visual:** Start on the Vise terminal showing the live Mainnet Jupiter Perps telemetry strip at the top (`SOL-Collateral Longs` APR & utilization) and the default **On-Chain Jump-Rate Curve** view at the bottom—pointing out the live utilization dot, the **80% utilization kink (`35%` → `150%` APR)**, **Vise's Fixed Strip APR**, and **Vise's Epoch Cap Ceiling**. Briefly click **`30d Realized Carry (Calm Regime)`** (`12.87%–14.46%` APR) and toggle back to the Jump-Rate Curve.

> **Narration:**  
> "Unlike peer-to-peer perp funding, Jupiter Perps charges leveraged traders a one-way floating hourly borrow fee driven by this on-chain piecewise-linear jump-rate curve—extracted directly from mainnet SOL Custody bytes. Below 80% utilization, rates sit calmly around 13% APR, as our 30-day realized mainnet series shows. Cross the 80% kink, and borrow costs rocket from 35% toward 150% APR.  
> **Vise** lets traders lock in cheap Rate Long protection *during* calm carry regimes—stripping a fixed 14-day epoch of Jupiter's on-chain Custody accumulator into two fully collateralized, zero-decimal Token-2022 assets: **Rate Long** and **Rate Short**."

---

### [0:28 – 0:55] Zero Oracles, Direct Custody State & Exact 14-Day Worked Example (Screen: Market Bar + Solvency Panel)
**Visual:** Highlight the Market Bar (`SOL-collateral longs`, `$100` notional, `300 bps` cap, `$3.00` `R_max`, active **Dec 8–22, 2026**) and point to the Custody Mirror (`3bxR...Xg6a`) & RateMarket (`56U6...FbJC`) Solscan links.

> **Narration:**  
> "Vise uses **zero external oracles** and **zero liquidations inside Vise**. Every contract locks exact `R_max` inside a segregated SPL USDC settlement vault before any strip exists.  
> On our live 14-day judging flagship (`$3.00` cap / `300 bps` per `$100` notional), buying 100 Rate Longs (`$10,000` notional) at an illustrative `$0.50` per strip—`$50` upfront at `13.04%` implied APR—caps your 14-day carry up to `$300`, or `78.2%` APR at `87.52%` sustained SOL utilization, keeping your net 14-day financing cost locked at exact `$50`. And our Rust Custody adapter isn't guessed—we reconciled every byte offset, active borrow-lend `debt` adjustment, and `div_ceil` rule against live mainnet Jupiter Custodies and real paid `fundingFeeUsd` transactions with **zero micro-USDC error**."

---

### [0:55 – 1:48] Live Devnet Trade: 1-Click Faucet + Atomic Mint-Match (Screen: Connect Wallet -> 1-Click Faucet -> Trade Ticket -> Unified Book -> Solvency Panel)
**Visual:**  
1. Connect the Devnet wallet in the terminal.  
2. Click **`Get 1,000 Test USDC (Devnet)`**—show the single-tx confirmation minting `1,000` Test USDC (`5cub98Js...35y4`, backed by the isolated `faucet-authority` keypair `EbvbK5qM...tTZH`) and the wallet balance jumping by `+$1,000.00`.  
3. Point to the **Unified Normalized Order Book** showing `ASK (BuyShort)` tagged **`BOOTSTRAP`** (explicitly noting it is a transparent programmatic bootstrap quoter, not organic liquidity).  
4. Under **`Cap Borrow Cost`**, enter **`2`** contracts, click **`Cross Best Quote`**, and click **`Buy 2 Rate Long`**. Approve the transaction.  
5. As soon as the green confirmation banner appears, point directly to:
   - **`On-Chain Execution Tape`**: new **`MINT-MATCH`** badge row.
   - **`Live On-Chain Solvency Proof`**: `Complete Sets Outstanding` increments by **`+2`**, `Segregated Settlement Vault` increments by exact `2 × $3.00 = $6.00`, and all applicable invariants read **`EXACT (0 ERR)`**.

> **Narration:**  
> "Let's trade live on Solana Devnet. Clicking **`Get 1,000 Test USDC (Devnet)`** right in the ticket mints 1,000 Devnet Test USDC from our isolated faucet authority in a single transaction.  
> On the unified CLOB, our transparent bootstrap quoter is resting a USDC `Buy Short` order—rendered as a synthetic Ask on Rate Long. Neither side manually mints complete sets.  
> I'll buy 2 Rate Longs across that quote. In a single atomic transaction—clocking just 25.3k to 35.2k compute units across 8 distinct makers thanks to batched CPIs via `ExecutionPlan`—Vise routes both sides' USDC into the settlement vault, mints 2 Token-2022 Longs directly to our wallet, and credits 2 Shorts to the maker's embedded claim ledger.  
> Look at the tape: **`MINT-MATCH`**. And on the right, the Live Solvency Proof panel updates from Devnet RPC with every invariant reading **`EXACT (0 ERR)`**."

---

### [1:48 – 2:20] Anti-Lookback Settlement & Exact Zero Drain (Screen: Click "SOL-collateral longs · Settled Demo" Tab)
**Visual:** Click the **`SOL-collateral longs · Settled Demo`** (`7m68...wuyb`) market tab. Point to:
- `SETTLED (drift 0s)`
- `Segregated Settlement Vault: 0.000000 USDC`
- All 5 invariants showing `EXACT (0 ERR)` (`0 == 0` vault drain, `17 + 1499983 = 1500000 == R_max`).

> **Narration:**  
> "Now let's switch to our settled 40-second Devnet demo market (`7m68...wuyb`). Because Jupiter updates Custody accumulators lazily, Vise never pretends to rewind time: at expiry, a permissionless keeper settles within recorded drift—earning a linearly decaying SOL bounty—extrapolating forward when `last_update <= epoch_end` or flagging `late_settled` if drift exceeds threshold.  
> After our keeper settled this market at zero seconds drift (`17` micro-USDC to Long, `1,499,983` to Short) and both sides redeemed, all four vaults and both Token-2022 supplies drained cleanly to **`0.000000 USDC`**—exact zero."

---

### [2:20 – 2:45] Security, Honest Boundaries & Close (Screen: Solscan Devnet Link / Terminal Overview)
**Visual:** Click the Solscan Devnet link on the confirmation banner (showing confirmed on-chain tx), then return to the terminal overview.

> **Narration:**  
> "We verified this with 1,000 full on-chain SBF `LiteSVM` fuzz sequences plus 10,000 engine fuzz sequences proving all five invariants with zero micro-USDC leakage, plus adversarial tests defeating ledger-slot squatting via permissionless `claim_for`.  
> We're explicit about boundaries too: zero-liquidation applies to Vise strips—not your underlying Jupiter perp margin—and Rate Short is an approximate borrow-fee beta hedge for JLP with disclosed basis risk.  
> Vise brings native, zero-oracle perpetual borrow-rate strips to Solana. Thank you."
