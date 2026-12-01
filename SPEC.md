# Vise Protocol — Complete Technical and Economic Specification

Vise is a zero-liquidation, fully collateralized perpetual borrow-rate strip primitive built natively on Solana. It converts Jupiter Perps' unpredictable variable hourly borrow fees into fixed-rate, fixed-term, composable Token-2022 instruments settled directly against Jupiter Perps' live on-chain custody state—with zero external price oracles, zero borrowing, zero liquidation engines, and provable micro-USDC solvency by construction.

## 1. The Structural Market Failure Vise Solves

Perpetual futures on Solana generate hundreds of millions of dollars in daily volume, anchored by Jupiter Perps and its liquidity pool (JLP). Unlike order-book perpetuals that exchange peer-to-peer funding payments between longs and shorts, Jupiter Perps charges traders a one-way variable hourly borrow fee paid directly to the JLP pool based on real-time asset utilization.

This architecture creates an unhedged two-sided exposure across the entire Solana perps ecosystem:
 * For Perpetual Traders: Opening a multi-day leveraged SOL, ETH, or BTC position exposes the trader to unbudgetable carry costs. During calm utilization periods, hourly borrow fees sit near roughly 12% annualized; during directional squeezes or high pool utilization, hourly borrow rates surge dramatically and continuously drain position margin. Traders have no native way to lock in their financing cost upfront.
 * For JLP Holders and Yield Desks: JLP holders receive the majority share of Jupiter Perps' borrow and trading fees, making them structurally long variable borrow-rate revenue. When utilization drops, their yield compresses unpredictably, and they have no on-chain instrument to sell upside rate spikes in exchange for guaranteed fixed upfront yield.

Elsewhere in DeFi, Pendle's Boros strips off-chain centralized exchange funding rates on EVM chains using external oracle feeds, while Solana's Exponent strips staking and lending yields from protocols like Jito and Kamino. No protocol on Solana strips native perpetual borrow rates directly off on-chain perp program state. Because Vise settles by deserializing Jupiter Perps' live Solana custody accounts directly inside its own smart contract, the underlying state variable exists exclusively on Solana—making the primitive structurally Solana-native rather than an EVM port.

## 2. Core Financial Primitive and Economic Mechanics

Vise strips a single time-bounded epoch of a Jupiter Perps custody's realized borrow rate into two complementary, fully collateralized Token-2022 assets: Rate Long and Rate Short.

### Complete-Set Collateralization and Contract Scaling
 * Every market defines a fixed epoch duration (for example, 7 days or 30 days), a fixed notional per contract (for example, $100 of perpetual position notional per 1 contract), and a tenor-calibrated rate cap expressed in basis points of notional.
 * Rate caps are matched tightly to epoch length to avoid idle over-collateralization: a 7-day market uses a cap around 100 to 200 basis points (roughly 52% to 104% annualized), while a 30-day market uses 500 to 800 basis points.
 * Both strip tokens use zero decimals, meaning one raw token equals exactly one whole contract. At market initialization, the protocol enforces strict integer divisibility so that the maximum USDC payout per contract—called R-max, equal to notional per contract multiplied by the cap percentage—is an exact whole number of micro-USDC with zero rounding remainder.
 * A complete set consists of one Rate Long token and one Rate Short token, minted strictly by depositing exact R-max USDC into a segregated settlement vault. Because full worst-case collateral is locked upfront before any strip exists, liquidations and bad debt are mathematically impossible.

### Exact Payoffs and Two-Sided Symmetry
At epoch expiry, Vise reads the realized change in Jupiter Perps' cumulative interest rate over the epoch and computes the exact realized borrow cost per contract using Jupiter's own accrual math.
 * Rate Long (Floating-Rate Receiver / Borrow-Cost Hedge): Redeems for the lesser of the realized borrow cost and R-max. Its value rises one-for-one as Jupiter borrow rates climb, up to the cap.
 * Rate Short (Fixed-Rate Leg / Cap Complement): Redeems for R-max minus the Rate Long payout. Its value rises when utilization stays low and drops to zero only if realized borrow fees hit or exceed the cap.
 * Zero-Sum Identity: Across every possible rate outcome—whether zero utilization or extreme saturation—the Rate Long payout plus the Rate Short payout equals R-max down to the exact single micro-USDC.

### Concrete Worked Example (Exact Fixed-Rate Symmetry)
Suppose a market covers a 7-day SOL borrow-rate epoch with $100 notional per contract and a 150 basis point cap (roughly 78.2% annualized). R-max is $1.50 per contract. Suppose the market prices Rate Long at $0.25 per contract (implying roughly 13.0% annualized borrow cost) and Rate Short at $1.25 per contract.
 * The Trader (Hedging a $10,000 Jupiter SOL Long): The trader buys 100 Rate Long contracts for $25 upfront.
   * If utilization spikes and 7-day borrow fees hit 1.00% ($100 paid to Jupiter): The trader's 100 Rate Long tokens redeem for $100. Net financing cost is $100 paid to Jupiter minus $100 strip payout plus $25 upfront cost, leaving an exact net cost of $25.
   * If utilization drops and 7-day borrow fees fall to 0.15% ($15 paid to Jupiter): The trader's 100 Rate Long tokens redeem for $15. Net financing cost is $15 paid to Jupiter minus $15 strip payout plus $25 upfront cost, leaving the exact same net cost of $25.
   * If an extreme tail event drives 7-day fees to 2.00% ($200 paid to Jupiter): Rate Long hits its ceiling and pays $150, capping the trader's net cost at $75 instead of $200—providing bounded crash protection without ever exposing anyone to margin calls.
 * The JLP Holder (Locking Fixed Yield on $10,000 of Underlying Borrow-Fee Exposure): The JLP holder buys 100 Rate Short contracts for $125 upfront (economically identical to minting 100 complete sets for $150 and selling the 100 Rate Long legs for $25).
   * Under the 1.00% spike scenario: The holder earns $100 from Jupiter borrow fees plus $50 from Rate Short redemption minus $125 upfront outlay, locking in exact net revenue of +$25.
   * Under the 0.15% quiet scenario: The holder earns $15 from Jupiter borrow fees plus $135 from Rate Short redemption minus $125 upfront outlay, locking in the exact same net revenue of +$25.
Across the entire uncapped range from zero to R-max, both sides convert variable rate noise into an exact, locked-in fixed dollar figure.

## 3. Direct On-Chain State Ingestion and Anti-Lookback Settlement

Vise does not use Pyth, Switchboard, Chainlink, UMA, or any centralized resolver. Settlement reads Jupiter Perps' own on-chain Custody account directly inside the settlement transaction.

### Verified Accrual Math (Zero Guesswork)
Jupiter Perps stores a linear, additive cumulative interest accumulator alongside a last-update timestamp and either a linear hourly rate parameter or a utilization-driven jump-rate curve. A trader's borrow fee over an interval is proportional to the difference in this cumulative accumulator multiplied by position size, divided by Jupiter's fixed rate scaling power (rounded up in Jupiter's favor).
Before a single line of market logic is finalized, the protocol mandates a strict mainnet verification gate: pulling live mainnet SOL, ETH, and BTC Custody accounts and Jupiter's official interface definition to confirm the exact account discriminator, byte layout, rate scaling power, and active curve mode, then reconciling Vise's calculated cost directly against real historical mainnet custody snapshots and paid position fees.
In production, the Custody adapter strictly enforces that the supplied Custody account is owned by the canonical mainnet Jupiter Perps program and matches the exact expected discriminator and byte length. For interactive devnet demonstrations—where Jupiter's active high-utilization pools do not run—the protocol supports an explicitly separated devnet mirror source flag pointing to a tiny isolated companion program that mirrors real mainnet Custody bytes onto devnet without ever weakening mainnet ownership checks. The adapter flag also reserves clean extension slots for Drift and Phoenix funding accumulators post-hackathon without making premature claims today.

### Solving the Lazy-Update Lookback Problem
Jupiter Perps updates a Custody account's cumulative interest rate lazily whenever a trade or liquidity action touches that Custody. Because active SOL/ETH/BTC custodies update every few seconds on mainnet, an unguarded settlement function creates two timing vulnerabilities: snapshotting too early before an epoch begins, or calling settlement late after the Custody has already accrued past the epoch end (since an accumulator cannot be rewound backward in time).
Vise neutralizes both flaws through a three-layer timing protocol:
 * Zero Pre-Epoch Drift: Every market activates immediately at initialization, setting the epoch start timestamp to the current on-chain clock and extrapolating the opening cumulative rate right up to that exact second.
 * Exact Forward Extrapolation at Expiry: Once the on-chain clock reaches or passes the epoch end timestamp, anyone can call settlement permissionlessly. If the Custody's last-update timestamp is at or before the epoch end, Vise executes Jupiter's exact utilization-curve extrapolation forward to the precise epoch end second—achieving zero seconds of timing drift.
 * Transparent Drift Recording and Keeper Bounty: If high mainnet traffic pushed the Custody's last-update timestamp past the epoch end before settlement landed, Vise never pretends to rewind the rate; it settles at the observed accumulator and permanently records the exact settlement drift in seconds on-chain for full auditability. To keep drift near zero in practice, the market creator pre-funds a small SOL keeper bounty inside the market account at creation. Whichever permissionless keeper settles within a strict 60-second freshness window automatically claims the SOL bounty; if missed, the bounty refunds cleanly to the creator.

## 4. On-Chain Account Topology and Vault Segregation

Vise's on-chain architecture is built around zero-copy memory efficiency, strict separation of duties, and zero redundant accounts.
 * Market State Account: Derived deterministically from the target Custody address and epoch start timestamp. It stores market parameters, opening and closing 128-bit cumulative rates, outstanding complete-set counts, settled payouts, keeper bounty parameters, and transparent drift telemetry. Crucially, the market account serves directly as its own program-derived signer authority across all mints and vaults, eliminating extra authority accounts.
 * Strict Cross-Platform Memory Safety: All high-throughput state accounts use strict fixed-size, zero-copy memory layouts with fields ordered from largest to smallest alignment and explicit padding bytes. To prevent silent binary mismatches between 64-bit host test environments and Solana's runtime (which align 128-bit integers differently), all 128-bit rate accumulators are stored as raw 16-byte little-endian arrays and decoded explicitly during arithmetic. State flags and order types are stored as raw single-byte integers rather than language-level enums.
 * Segregated Settlement Vault: A program-owned standard SPL Token USDC account derived from the market address. It holds exclusively complete-set collateral backing active or settled strip tokens. Order-book bids, asks, and maker proceeds never enter or touch this vault except during atomic complete-set minting or merging.
 * Composable Token-2022 Position Mints: Rate Long and Rate Short are created as native Token-2022 mints with the market account as sole mint authority and no freeze authority, allowing external lending protocols, aggregators, or structured vaults to hold and compose them permissionlessly. Every instruction maintains strict separation between standard SPL Token (for USDC collateral) and Token-2022 (for strip tokens).
 * Inline Zero-Copy Order Book and Escrow Vaults: Each market owns a single bounded order-book account sized cleanly under Solana's 10-kilobyte single-transaction allocation ceiling, containing 64 active order slots and a 64-slot embedded maker claim ledger, paired with three dedicated CLOB escrow vaults (one for USDC, one for Rate Long tokens, and one for Rate Short tokens).

## 5. The Unified Atomic Mint-Matching Inline CLOB

Pairing Rate Long directly against Rate Short on a traditional swap pool or order book creates broken quoting math (the odds ratio explodes toward infinity near the cap and toward zero near the floor) and forces USDC traders to mint complete sets manually just to dump the unwanted leg.
Vise replaces this with a unified, USDC-native, crankless inline CLOB operating inside a single normalized price space—every order is mapped onto the implied Rate Long price in micro-USDC, strictly bounded between 1 micro-USDC and R-max minus 1.

### Unified Normalization and Order Priority
Traders can submit any of four intuitive USDC-native intents: Buy Long, Sell Long, Buy Short, or Sell Short, optionally flagged as immediate-or-cancel or post-only.
 * Buy Long and Sell Long quote directly at their Rate Long price.
 * Buy Short and Sell Short quote in their native Rate Short price, which the engine converts to the equivalent normalized Rate Long price by subtracting the Short quote from R-max.
 * The Ask Side unifies resting Sell Long orders and synthetic Buy Short orders, prioritized by lowest normalized price first and earliest order ID on ties.
 * The Bid Side unifies resting Buy Long orders and synthetic Sell Short orders, prioritized by highest normalized price first and earliest order ID on ties.
 * Every match executes strictly at the resting maker's exact limit price, giving takers full price improvement while preventing any rounding surplus from leaking into vaults. Self-trades against one's own resting orders are deterministically blocked.

### Zero-Race Embedded Maker Claim Ledger
In naive on-chain order books, executing fills directly into resting makers' wallets requires passing every maker's token account into the taker's transaction—meaning any sub-second change to the top of the book causes the taker's transaction to fail. Vise eliminates this race condition by crediting every maker's filled USDC or strip tokens directly into an embedded claim ledger inside the order-book account. Takers never pass maker accounts, matching is atomic and race-free, and makers sweep all accumulated proceeds across all three assets in a single claim transaction.
Before any resting order is inserted into the book, the program guarantees that the owner already holds or can allocate a ledger slot—making it mathematically impossible for a future fill to fail due to a full ledger. Once a maker claims all balances down to zero and holds no active resting orders, their ledger slot automatically evicts to free space for new participants.

### Three Atomic Execution Engines Across All Eight Match Combinations
Whenever an incoming order crosses the opposing side (capped at a bounded maximum of 16 fills per transaction to guarantee compute-budget safety), the matching engine routes each fill through one of three exact settlement paths:
 * Secondary Fills (4 combinations):
   * Buy Long hitting Sell Long, Sell Long hitting Buy Long, Buy Short hitting Sell Short, and Sell Short hitting Buy Short.
   * Existing strip tokens and USDC swap directly between the taker and the CLOB escrow vaults, crediting the resting maker's claim ledger. Total strips in circulation and the segregated settlement vault remain completely untouched.
 * Atomic Mint-Matches (2 combinations):
   * Buy Long hitting resting Buy Short, and Buy Short hitting resting Buy Long.
   * Because the two buyers' normalized prices cross, the taker's incoming USDC plus the maker's escrowed USDC sum to exact R-max per filled contract. Both slices transfer atomically into the segregated settlement vault, the market increments total sets outstanding, the taker receives their freshly minted leg immediately, and the maker's newly minted complementary leg enters CLOB escrow credited to their ledger. Neither party ever needs to mint a complete set manually—two opposite USDC directional traders create fresh hedged open interest in a single slot.
 * Atomic Merge-Matches (2 combinations):
   * Sell Long hitting resting Sell Short, and Sell Short hitting resting Sell Long.
   * The taker's incoming strip tokens and the maker's escrowed complementary strip tokens are burned simultaneously, total sets outstanding decrements, and exact R-max per filled contract exits the segregated settlement vault—split with zero dust between the taker's wallet and the maker's USDC claim ledger. Two holders exiting opposite sides unwind open interest cleanly into USDC in a single slot.
Any unfilled remainder on a non-IOC order escrows its exact required USDC or strip tokens into the corresponding CLOB escrow vault and rests on the book. Crucially, order cancellation and proceeds claiming remain permanently unlocked even after market settlement, ensuring resting maker collateral and filled strip tokens can never be trapped inside the CLOB after expiry.

## 6. Complete Protocol Lifecycle

 * Market Initialization: Creator specifies the Jupiter Custody account, epoch duration, notional per contract, basis-point cap, and SOL keeper bounty. Vise validates integer divisibility, verifies the Custody account, snapshots the live extrapolated cumulative interest rate, creates all segregated vaults, Token-2022 mints, and the inline order book, and activates the epoch immediately.
 * Active Trading and Complete-Set Operations: While active and prior to expiry, arbitrageurs and institutions can mint or redeem complete sets directly against the settlement vault at exact R-max, while directional traders and JLP hedgers trade natively in USDC via the unified CLOB using Secondary Fills, Atomic Mint-Matches, and Atomic Merge-Matches.
 * Permissionless Settlement: At or after epoch expiry, any wallet or keeper bot triggers settlement. Vise reads the live Custody account, extrapolates to the exact expiry timestamp if eligible (or records transparent drift if already passed), locks in exact integer payouts for Rate Long and Rate Short, transitions the market permanently to settled state (rejecting any new mints or orders), and pays the SOL bounty to the timely settler.
 * Post-Settlement Unwind and Redemption: Makers with resting orders cancel them and claim any unfilled escrowed assets or filled proceeds. Every Rate Long and Rate Short holder redeems their tokens against the segregated settlement vault for exact settled USDC. Even if one leg settles to zero USDC payout, holders can still call redemption to cleanly burn worthless tokens down to zero total supply without triggering zero-transfer failures.

## 7. The Five Exact Solvency and Conservation Invariants

Vise's security model relies on five strict integer equalities—not approximations—proven continuously across every instruction path via property-based fuzz testing over 10,000+ randomized multi-actor sequences covering all eight match paths, partial fills, cancellations, claims, settlement, and final redemptions:
 * Pre-Settlement Settlement Vault Exactness: While a market is active, the settlement USDC vault balance equals R-max multiplied by total sets outstanding down to the exact single micro-USDC.
 * Pre-Settlement Supply Exactness: While a market is active, total minted supply of Rate Long equals total minted supply of Rate Short, and both equal total sets outstanding.
 * Post-Settlement Vault Exactness: Once settled, the settlement USDC vault balance equals remaining Rate Long supply multiplied by Rate Long payout, plus remaining Rate Short supply multiplied by Rate Short payout—draining cleanly to exact zero once all strips redeem.
 * CLOB Escrow Conservation: At every moment (both active and settled), each of the three CLOB escrow vaults holds an exact balance equal to the sum of all active resting orders escrowed in that asset plus the sum of all unclaimed balances for that asset across the embedded maker ledger.
 * Zero-Sum Settlement Conservation: Under every conceivable input—zero rate change, normal utilization, extreme cap-breaching spikes, or boundary integer inputs—Rate Long payout plus Rate Short payout equals R-max identically.

Adversarial tests explicitly verify rejection of zero-quantity orders, out-of-bounds limit prices, arithmetic overflow attempts, forged Custody owners, mismatched SPL versus Token-2022 program accounts, early or duplicate settlement calls, and worst-case 16-fill sweep compute usage.

## 8. Off-Chain Infrastructure and Institutional User Experience

To operate as a complete end-to-end trading system rather than an isolated smart contract, Vise pairs the core Anchor protocol with three lightweight off-chain services and an institutional trading terminal:
 * Live Mainnet Telemetry Service: Continuously polls live Solana mainnet Jupiter Perps SOL, ETH, and BTC Custody accounts to compute real-time hourly and annualized borrow APR, pool utilization percentages, cumulative rate deltas, and update freshness—and mirrors live mainnet snapshots into the isolated devnet demo mirror.
 * Permissionless Keeper Service: Monitors all active Vise epochs and executes settlement on-slot at expiry to capture the SOL keeper bounty and keep settlement drift at zero.
 * Reference Quoter Service: Reads live Jupiter borrow rates and historical volatility to stream realistic two-sided USDC bids across Rate Long and Rate Short on live markets, enabling immediate Atomic Mint-Matching on day one.
 * Institutional Terminal Interface: Designed as a crisp, dark-mode DeFi execution screen rather than a retail betting app, featuring four integrated modules:
   * Live Mainnet Jupiter Telemetry Bar: Real-time SOL, ETH, and BTC borrow APR, utilization, and live accumulator values pulled directly from mainnet.
   * Dual-Persona One-Click Trade Ticket: A "Cap Perp Borrow Cost" tab (which can auto-detect a connected wallet's live mainnet Jupiter Perps exposure, calculate exact Rate Long contracts needed, and plot unhedged variable borrow cost against Vise-capped fixed cost) alongside a "Lock Fixed JLP Yield" tab (displaying implied fixed yield and breakeven borrow APR for Rate Short buyers) and an advanced Complete-Set Mint/Redeem tab.
   * Unified Order Book and Atomic Match Tape: Quotes every bid and ask simultaneously in USDC price and implied annualized borrow APR, tagging live trade executions with clear badges distinguishing Secondary Fills, Atomic Mint-Matches, and Atomic Merge-Matches.
   * Live On-Chain Solvency Proof Panel: Reads live settlement vault balances, Token-2022 supplies, and CLOB escrow totals directly from chain, displaying real-time verification of all four live balance invariants alongside clickable explorer links.

## 9. Honest Constraints and Engineering Trade-Offs

A credible financial primitive states its exact boundaries upfront rather than papering over them:
 * Bounded Tail Protection Is Deliberate: If Jupiter Perps borrow rates surge past the epoch cap R-max, Rate Long stops reimbursing additional borrow cost above that ceiling. This bounded payoff is the exact mathematical trade-off that eliminates margin requirements, liquidation cascades, and protocol bad debt.
 * No Magical Rewind on Missed Settlement: If every keeper fails to settle a market before a busy mainnet Custody updates past expiry, the on-chain accumulator cannot be rolled backward. Vise handles this honestly via the SOL keeper incentive and explicit on-chain recording of exact drift seconds rather than introducing a centralized admin override.
 * Bounded Inline Book Capacity: Capping the single-account inline order book at 64 resting orders and 64 active maker ledgers keeps creation simple, deterministic, and fast under Solana's 10-kilobyte allocation ceiling. Scaling to hundreds of concurrent makers post-hackathon simply moves the book onto larger sharded or zero-copy realloc accounts without altering the settlement vault or Token-2022 strip primitive.
 * Focused Buyer Persona: Borrow-rate hedging is initially a tool for active multi-day Jupiter Perps traders, basis desks, and yield-sensitive JLP holders rather than casual 5-minute retail gamblers. Commercial viability rests on solving a real, recurring P&L leak on Solana's largest perp liquidity pool with zero trust assumptions and clean composability across the wider DeFi stack.

## 10. Empirical Mainnet Verification & Binding Addenda Patch (Gate 1)

Following empirical verification against live Solana mainnet-beta accounts (`PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`) and official `jup-ag/docs`, the following verified specifications supersede any conflicting text above:

1. **Canonical Program & Custody Layout**:
   - Mainnet Program ID: `PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`
   - `Custody` Discriminator (`0..8`): `01b830515d833f91` (`sha256("account:Custody")[..8]`)
   - Borsh serialized `Custody` length: `1117` bytes (allocated `2000` bytes on SOL/ETH/BTC/USDC/USDT Custodies; `1128` bytes on JupUSD Custody).
   - Verified byte offsets: `assets.owned` (`222..230`, `u64`), `assets.locked` (`230..238`, `u64`), `fundingRateState.cumulativeInterestRate` (`262..278`, `u128` LE), `fundingRateState.lastUpdate` (`278..286`, `i64`), `fundingRateState.hourlyFundingDbps` (`286..294`, `u64`), `jumpRateState` (`minRateBps` `352..360`, `maxRateBps` `360..368`, `targetRateBps` `368..376`, `targetUtilizationRate` `376..384`), `debt` (`1004..1020`, `u128` LE), `borrowLendInterestsAccured` (`1020..1036`, `u128` LE).
   - Scaling constants: `RATE_POWER = DEBT_POWER = 1_000_000_000` (`10^9`), `BPS_POWER = 10_000`, `HOURS_IN_YEAR = 8_760`.
   - Active Borrow-Lend Debt Adjustment: Utilization uses `theoretically_owned = assets.owned + div_ceil(saturating_sub(debt, borrowLendInterestsAccured), 10^9)` and `total_locked = assets.locked + div_ceil(saturating_sub(debt, borrowLendInterestsAccured), 10^9)`.
   - Rounding: Ceiling division (`div_ceil`) on jump-rate slope, `hourly_rate * dt / 3600`, and `delta_cum_rate * notional / 10^9`; floor division on `utilization`, `yearly_rate`, and `yearly_rate / 8760`. Reconciled against live mainnet single-step Custody updates and paid `fundingFeeUsd` events with `0` micro-USDC error.
   - Curve Mode Guard: All 6 mainnet Custodies have `hourlyFundingDbps == 0`; Vise explicitly rejects `hourlyFundingDbps != 0`.
2. **Collateral Custody Scope (Addendum A1)**:
   - A position's borrow fee is governed by `position.collateralCustody.fundingRateState.cumulativeInterestRate`. A SOL-Custody market covers `SOL-collateral longs`; a USDC-Custody market covers `USDC-collateral shorts` only (never USDT/JupUSD shorts).
3. **Bounded OrderBook & Market Parameters (Addenda A3, A4, A5)**:
   - `MAX_ORDERS = 16`, `MAX_LEDGER_ENTRIES = 16`, `MAX_FILLS_PER_TX = 8`.
   - `RateMarket` includes `min_order_qty: u64`, `adapter_version: u8`, `max_drift_secs: u64`, and `late_settled: u8`.
   - Keeper bounty decays linearly: `100%` if `settlement_drift_secs <= 30`, `0%` at `>= 180`, remainder refunded to creator. Markets settle at epoch end within recorded drift (never claimed "exact").
   - Permissionless `claim_for(owner)` sweeps maker proceeds to the maker's own token accounts and evicts empty zero-order ledger slots.
4. **JLP Framing & Fee Split (Addendum A6)**:
   - Live mainnet `Pool` (`5BUwFW4nRbftYTDMbgxykoFWqWHPzahFSNAaaaJtVKsq`) `fees.protocolShareBps = 2500` (25% protocol / 75% JLP pool), matching `jup-ag/docs`. Rate Short is strictly an approximate borrow-fee beta hedge with disclosed basis risk, never an exact JLP yield lock.
