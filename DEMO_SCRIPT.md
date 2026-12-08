# Vise Protocol — Hackathon Demo Video Script (~1m 55s)

**Published video:** [https://youtu.be/zNyqMzB6wVg](https://youtu.be/zNyqMzB6wVg) · **Live terminal:** https://vise-protocol.vercel.app · **Recorder:** `scripts/record-demo.ts` (fresh throwaway Devnet wallet; no Playwright re-run needed for this script)

**Pre-recording checklist:** terminal at `1920×1080` (dark mode); active **14d Flagship** tab selected (`SOL-collateral longs`, market `CxPF...ABm5`, `300 bps` / `$3.00` `R_max`, Dec 8–22, 2026); Devnet Test USDC mint `82WHxUfJ...XjCJZ`.

---

### [0:00–0:25] Hook: on-chain jump-rate curve (Top Telemetry Bar + Jump-Curve Panel)
**Visual:** Jump-Rate curve with the `80%` utilization kink (`35%` → `150%` APR), Vise's fixed strip APR and epoch cap ceiling; toggle `30d Realized Carry (Calm Regime)`, then back.

> "Jupiter Perps charges leveraged traders a one-way floating hourly borrow fee from an on-chain jump-rate curve. Below the 80% kink it's calm; above it, rates climb from 35% toward 150% APR. Vise strips a fixed 14-day epoch of that Custody accumulator into two fully collateralized Token-2022 assets: Rate Long and Rate Short."

### [0:25–1:10] Live Devnet trade: faucet + Atomic Mint-Match (Connect Wallet → Faucet → Ticket → Tape → Solvency Panel)
**Visual:** Connect wallet; click **`Get 1,000 Test USDC (Devnet)`** (balance `+$1,000.00`); under **`Cap Borrow Cost`** enter **`2`**, **`Cross Best Quote`**, **`Buy 2 Rate Long`** at **`$0.5187`** against the transparent `BOOTSTRAP` quoter; point to the **`MINT-MATCH`** tape row and the Solvency Proof (`Complete Sets Outstanding` `+2`, `Segregated Settlement Vault` `+$6.00` = `2 × $3.00`, invariants `EXACT (0 ERR)`); open the finalized Solscan Devnet tx [`3Pyc...x2uz`](https://solscan.io/tx/3PycCUuFPVnAG8QVVLnpnLj2mge3VfhVC2puo4VcRL6rUVt9EDihdWT6uRpzHS9NFxdSxHaVQnsnFM3vnM4Gx2uz?cluster=devnet).

> "One click mints 1,000 Devnet Test USDC. I buy 2 Rate Longs at 50 and a half cents against the bootstrap quoter, a programmatic quoter, not organic liquidity. One atomic transaction mints the strips and funds the vault by exactly 6 dollars; the solvency panel reads exact, and the transaction is finalized on Solscan."

### [1:10–1:30] 14d USDC-collateral shorts market (`o15q...EtLk`)
**Visual:** Click the USDC shorts tab: `$0.60 (60 bps)` cap, and the `15.0%` Jupiter USDC ceiling.

> "The second 14-day market covers USDC-collateral shorts, capped at 60 basis points, just above Jupiter's 15% USDC ceiling by design."

### [1:30–1:48] Settled and drained 40s demo (`7m68...wuyb`)
**Visual:** Click the settled demo tab: `SETTLED (drift 0s)`, `Segregated Settlement Vault: 0.000000 USDC`, `17 + 1,499,983 = 1,500,000 = R_max`.

> "A keeper settled this 40-second market at zero drift. Both sides redeemed, and every vault and strip supply drained to exactly zero."

### [1:48–1:55] Proofs & honest boundaries
**Visual:** Terminal overview, then `docs/VERIFICATION.md`.

> "Proofs are in docs/VERIFICATION.md: 1,000 randomized sequences executing the compiled SBF binary in LiteSVM plus 10,000 Rust engine sequences, verifying all five integer solvency invariants. On Devnet, settle() reads the isolated Custody byte mirror; the mainnet adapter is reconciled to zero micro-USDC error, with mainnet activation subject to security audit. Zero-liquidation applies to Vise strips, not your Jupiter margin."

---

**Worked example (README reference, not narrated):** on the 14d flagship (`$3.00` cap / `300 bps` per `$100`), `100` Rate Longs (`$10,000` notional) at an illustrative `$0.50` cost `$50` upfront and cap 14-day carry at `$300`. The `$50` net financing cost is fixed *only while realized 14-day borrow fees remain within the `$300` (`R_max`) payout ceiling; above that ceiling, excess borrow cost remains exposed*.
