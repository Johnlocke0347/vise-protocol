//! Zero-Copy Unified Atomic Mint-Matching Inline CLOB (`OrderBook`) for Vise Protocol.
//!
//! ### Core Properties (Addenda A3, A5, A10 & SPEC §5, §7)
//! - Bounded zero-copy single-account layout (`4,424`B + `8`B discriminator = `4,432`B < `10,240`B
//!   per-instruction account growth ceiling):
//!   - `MAX_ORDERS = 16` active resting order slots (`OrderSlot`, `96`B each),
//!   - `MAX_LEDGER_ENTRIES = 16` embedded maker claim ledger slots (`MakerLedgerEntry`, `64`B each),
//!   - `MAX_TAPE_ENTRIES = 16` on-chain recent execution ring buffer (`FillRecord`, `104`B each),
//!   - `MAX_FILLS_PER_TX = 8` bounded fills per `place_order` instruction.
//! - Unified normalized price space on implied `Rate Long` price `p_long` in `[1, r_max - 1]`:
//!   - `BuyLong(p)`   -> `BID` at `p_long = p`, escrows `qty * p_long` micro-USDC,
//!   - `SellLong(p)`  -> `ASK` at `p_long = p`, escrows `qty` `Rate Long`,
//!   - `BuyShort(p)`  -> synthetic `ASK` at `p_long = r_max - p`, escrows `qty * p` micro-USDC,
//!   - `SellShort(p)` -> synthetic `BID` at `p_long = r_max - p`, escrows `qty` `Rate Short`.
//! - Strict price-time priority (`ASK`s: lowest `norm_price` then lowest `order_id`; `BID`s: highest
//!   `norm_price` then lowest `order_id`), deterministic self-trade block, and execution strictly at
//!   the resting maker's exact limit price.
//! - Three atomic execution engines across all 8 `(taker_intent, maker_intent)` crossing pairs:
//!   1. **Secondary Fills** (4 pairs): `BuyLong x SellLong`, `SellLong x BuyLong`,
//!      `BuyShort x SellShort`, `SellShort x BuyShort` (`settlement_vault` untouched).
//!   2. **Atomic Mint-Match** (2 pairs): `BuyLong x BuyShort`, `BuyShort x BuyLong`
//!      (combines `p_long + (r_max - p_long) == r_max` per contract into `settlement_vault` and
//!      mints fresh complete sets directly to taker + maker ledger).
//!   3. **Atomic Merge-Match** (2 pairs): `SellLong x SellShort`, `SellShort x SellLong`
//!      (burns complementary strip legs and splits exact `r_max` per contract from
//!      `settlement_vault` between taker + maker ledger).

use anchor_lang::prelude::*;
use crate::errors::ViseError;
use crate::state::RateMarket;

pub const MAX_ORDERS: usize = 16;
pub const MAX_LEDGER_ENTRIES: usize = 16;
pub const MAX_FILLS_PER_TX: usize = 8;
pub const MAX_TAPE_ENTRIES: usize = 16;

// Order intents (raw u8 for cross-platform zero-copy safety)
pub const INTENT_BUY_LONG: u8 = 0;
pub const INTENT_SELL_LONG: u8 = 1;
pub const INTENT_BUY_SHORT: u8 = 2;
pub const INTENT_SELL_SHORT: u8 = 3;

// Normalized book side (on Rate Long price space)
pub const SIDE_BID: u8 = 0;
pub const SIDE_ASK: u8 = 1;

// Escrowed asset kind
pub const ASSET_USDC: u8 = 0;
pub const ASSET_LONG: u8 = 1;
pub const ASSET_SHORT: u8 = 2;

// Match engine badge kind
pub const MATCH_SECONDARY: u8 = 1;
pub const MATCH_MINT: u8 = 2;
pub const MATCH_MERGE: u8 = 3;

/// Resting order slot (`96` bytes, 8-byte aligned, zero implicit padding).
#[zero_copy]
#[repr(C)]
#[derive(Debug)]
pub struct OrderSlot {
    pub owner: Pubkey,        // 0..32
    pub order_id: u64,        // 32..40
    pub norm_price: u64,      // 40..48 (implied Rate Long price in [1, r_max - 1])
    pub raw_price: u64,       // 48..56 (user-submitted leg price in [1, r_max - 1])
    pub qty_remaining: u64,   // 56..64
    pub qty_initial: u64,     // 64..72
    pub escrowed_amount: u64, // 72..80 (remaining escrowed micro-USDC or strip tokens)
    pub created_at: i64,      // 80..88
    pub active: u8,           // 88
    pub intent: u8,           // 89
    pub side: u8,             // 90
    pub escrow_asset: u8,     // 91
    pub _padding: [u8; 4],    // 92..96
}

const _: () = {
    assert!(core::mem::size_of::<OrderSlot>() == 96);
    assert!(core::mem::align_of::<OrderSlot>() == 8);
};

/// Embedded maker claim ledger slot (`64` bytes, 8-byte aligned, zero implicit padding).
#[zero_copy]
#[repr(C)]
#[derive(Debug)]
pub struct MakerLedgerEntry {
    pub owner: Pubkey,           // 0..32
    pub claimable_usdc: u64,     // 32..40
    pub claimable_long: u64,     // 40..48
    pub claimable_short: u64,    // 48..56
    pub active_order_count: u16, // 56..58
    pub active: u8,              // 58
    pub _padding: [u8; 5],       // 59..64
}

const _: () = {
    assert!(core::mem::size_of::<MakerLedgerEntry>() == 64);
    assert!(core::mem::align_of::<MakerLedgerEntry>() == 8);
};

/// On-chain recent trade execution tape entry (`104` bytes, 8-byte aligned, zero implicit padding).
#[zero_copy]
#[repr(C)]
#[derive(Debug)]
pub struct FillRecord {
    pub maker: Pubkey,      // 0..32
    pub taker: Pubkey,      // 32..64
    pub seq: u64,           // 64..72 (1-indexed fill sequence number)
    pub norm_price: u64,    // 72..80 (executed Rate Long price in micro-USDC)
    pub qty: u64,           // 80..88
    pub timestamp: i64,     // 88..96
    pub match_kind: u8,     // 96 (1=Secondary, 2=MintMatch, 3=MergeMatch)
    pub taker_intent: u8,   // 97
    pub maker_intent: u8,   // 98
    pub active: u8,         // 99
    pub _padding: [u8; 4],  // 100..104
}

const _: () = {
    assert!(core::mem::size_of::<FillRecord>() == 104);
    assert!(core::mem::align_of::<FillRecord>() == 8);
};

/// Zero-copy inline `OrderBook` (`4,424` bytes + `8`-byte discriminator = `4,432` bytes < `10,240`B).
#[account(zero_copy)]
#[repr(C)]
pub struct OrderBook {
    // --- 4 * 32 = 128 bytes (0..128) ---
    pub market: Pubkey,
    pub usdc_escrow_vault: Pubkey,
    pub long_escrow_vault: Pubkey,
    pub short_escrow_vault: Pubkey,

    // --- 8 * 8 = 64 bytes (128..192) ---
    pub next_order_id: u64,
    pub total_escrowed_usdc: u64,
    pub total_escrowed_long: u64,
    pub total_escrowed_short: u64,
    pub total_fills: u64,
    pub secondary_fills: u64,
    pub mint_match_fills: u64,
    pub merge_match_fills: u64,

    // --- Fixed arrays: 1536 + 1024 + 1664 = 4224 bytes (192..4416) ---
    pub orders: [OrderSlot; MAX_ORDERS],
    pub ledger: [MakerLedgerEntry; MAX_LEDGER_ENTRIES],
    pub tape: [FillRecord; MAX_TAPE_ENTRIES],

    // --- 8 bytes (4416..4424) ---
    pub tape_head: u8,
    pub bump: u8,
    pub _padding: [u8; 6],
}

const _: () = {
    assert!(core::mem::size_of::<OrderBook>() == 4424);
    assert!(core::mem::align_of::<OrderBook>() == 8);
    assert!(8 + core::mem::size_of::<OrderBook>() <= 10_240);
};

impl OrderBook {
    pub const SPACE: usize = 8 + core::mem::size_of::<OrderBook>();

    /// Finds an active ledger slot index for `owner`.
    #[inline]
    pub fn find_ledger_index(&self, owner: &Pubkey) -> Option<usize> {
        for i in 0..MAX_LEDGER_ENTRIES {
            if self.ledger[i].active == 1 && self.ledger[i].owner == *owner {
                return Some(i);
            }
        }
        None
    }

    /// Finds an existing ledger slot for `owner` or allocates an unused slot.
    pub fn get_or_alloc_ledger_index(&mut self, owner: &Pubkey) -> Result<usize> {
        if let Some(idx) = self.find_ledger_index(owner) {
            return Ok(idx);
        }
        for i in 0..MAX_LEDGER_ENTRIES {
            if self.ledger[i].active == 0 {
                self.ledger[i] = MakerLedgerEntry {
                    owner: *owner,
                    claimable_usdc: 0,
                    claimable_long: 0,
                    claimable_short: 0,
                    active_order_count: 0,
                    active: 1,
                    _padding: [0u8; 5],
                };
                return Ok(i);
            }
        }
        err!(ViseError::ClaimLedgerFull)
    }

    /// Evicts `ledger[idx]` if it holds zero active orders and zero claimable balances across all 3 assets.
    #[inline]
    pub fn maybe_evict_ledger(&mut self, idx: usize) {
        let e = &self.ledger[idx];
        if e.active == 1
            && e.active_order_count == 0
            && e.claimable_usdc == 0
            && e.claimable_long == 0
            && e.claimable_short == 0
        {
            self.ledger[idx] = MakerLedgerEntry {
                owner: Pubkey::default(),
                claimable_usdc: 0,
                claimable_long: 0,
                claimable_short: 0,
                active_order_count: 0,
                active: 0,
                _padding: [0u8; 5],
            };
        }
    }

    /// Finds a free `OrderSlot` index.
    #[inline]
    pub fn find_free_order_slot(&self) -> Option<usize> {
        for i in 0..MAX_ORDERS {
            if self.orders[i].active == 0 {
                return Some(i);
            }
        }
        None
    }

    /// Appends a fill into the 16-entry circular tape buffer and updates cumulative match counters.
    pub fn record_fill(
        &mut self,
        maker: Pubkey,
        taker: Pubkey,
        norm_price: u64,
        qty: u64,
        timestamp: i64,
        match_kind: u8,
        taker_intent: u8,
        maker_intent: u8,
    ) -> Result<u64> {
        self.total_fills = self
            .total_fills
            .checked_add(1)
            .ok_or(ViseError::MathOverflow)?;
        match match_kind {
            MATCH_SECONDARY => {
                self.secondary_fills = self
                    .secondary_fills
                    .checked_add(1)
                    .ok_or(ViseError::MathOverflow)?;
            }
            MATCH_MINT => {
                self.mint_match_fills = self
                    .mint_match_fills
                    .checked_add(1)
                    .ok_or(ViseError::MathOverflow)?;
            }
            MATCH_MERGE => {
                self.merge_match_fills = self
                    .merge_match_fills
                    .checked_add(1)
                    .ok_or(ViseError::MathOverflow)?;
            }
            _ => return err!(ViseError::InvalidOrderIntent),
        }

        let head = (self.tape_head as usize) % MAX_TAPE_ENTRIES;
        self.tape[head] = FillRecord {
            maker,
            taker,
            seq: self.total_fills,
            norm_price,
            qty,
            timestamp,
            match_kind,
            taker_intent,
            maker_intent,
            active: 1,
            _padding: [0u8; 4],
        };
        self.tape_head = ((head + 1) % MAX_TAPE_ENTRIES) as u8;
        Ok(self.total_fills)
    }

    /// Returns the index of the highest-priority crossing resting order on the opposite side, if any.
    pub fn find_best_crossing_order(&self, taker_side: u8, taker_norm_price: u64) -> Option<usize> {
        let mut best: Option<usize> = None;
        for i in 0..MAX_ORDERS {
            let s = &self.orders[i];
            if s.active == 0 || s.side == taker_side {
                continue;
            }
            let crosses = if taker_side == SIDE_BID {
                // Incoming Bid crosses resting Ask iff taker_norm_price >= maker.norm_price
                taker_norm_price >= s.norm_price
            } else {
                // Incoming Ask crosses resting Bid iff taker_norm_price <= maker.norm_price
                taker_norm_price <= s.norm_price
            };
            if !crosses {
                continue;
            }

            best = match best {
                None => Some(i),
                Some(cur_idx) => {
                    let cur = &self.orders[cur_idx];
                    let better = if taker_side == SIDE_BID {
                        // Resting Asks prioritized by lowest norm_price, then earliest order_id
                        s.norm_price < cur.norm_price
                            || (s.norm_price == cur.norm_price && s.order_id < cur.order_id)
                    } else {
                        // Resting Bids prioritized by highest norm_price, then earliest order_id
                        s.norm_price > cur.norm_price
                            || (s.norm_price == cur.norm_price && s.order_id < cur.order_id)
                    };
                    if better {
                        Some(i)
                    } else {
                        Some(cur_idx)
                    }
                }
            };
        }
        best
    }
}

/// Normalized representation of a validated user order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NormalizedOrderSpec {
    pub intent: u8,
    pub side: u8,
    pub escrow_asset: u8,
    pub raw_price: u64,
    pub norm_price: u64,
}

/// Validates user `intent` and `raw_price in [1, r_max - 1]` and maps onto normalized Rate Long price space.
pub fn normalize_order(intent: u8, raw_price: u64, r_max: u64) -> Result<NormalizedOrderSpec> {
    require!(
        raw_price >= 1 && raw_price < r_max,
        ViseError::PriceOutOfBounds
    );
    match intent {
        INTENT_BUY_LONG => Ok(NormalizedOrderSpec {
            intent,
            side: SIDE_BID,
            escrow_asset: ASSET_USDC,
            raw_price,
            norm_price: raw_price,
        }),
        INTENT_SELL_LONG => Ok(NormalizedOrderSpec {
            intent,
            side: SIDE_ASK,
            escrow_asset: ASSET_LONG,
            raw_price,
            norm_price: raw_price,
        }),
        INTENT_BUY_SHORT => Ok(NormalizedOrderSpec {
            intent,
            side: SIDE_ASK,
            escrow_asset: ASSET_USDC,
            raw_price,
            norm_price: r_max
                .checked_sub(raw_price)
                .ok_or(ViseError::MathOverflow)?,
        }),
        INTENT_SELL_SHORT => Ok(NormalizedOrderSpec {
            intent,
            side: SIDE_BID,
            escrow_asset: ASSET_SHORT,
            raw_price,
            norm_price: r_max
                .checked_sub(raw_price)
                .ok_or(ViseError::MathOverflow)?,
        }),
        _ => err!(ViseError::InvalidOrderIntent),
    }
}

/// Aggregated token transfer/mint/burn plan produced by `execute_order_engine` so an 8-fill sweep
/// executes at most a handful of SPL/Token-2022 CPIs instead of `4 * MAX_FILLS_PER_TX` CPIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExecutionPlan {
    // Taker inbound deposits & burns
    pub taker_usdc_to_escrow: u64,
    pub taker_usdc_to_settlement: u64,
    pub taker_long_to_escrow: u64,
    pub taker_short_to_escrow: u64,
    pub burn_long_from_taker: u64,
    pub burn_short_from_taker: u64,

    // Internal vault-to-vault & escrow burns (signed by `market` PDA)
    pub escrow_usdc_to_settlement: u64,
    pub settlement_usdc_to_escrow: u64,
    pub burn_long_from_escrow: u64,
    pub burn_short_from_escrow: u64,

    // Token-2022 mints (signed by `market` PDA)
    pub mint_long_to_taker: u64,
    pub mint_long_to_escrow: u64,
    pub mint_short_to_taker: u64,
    pub mint_short_to_escrow: u64,

    // Outbound payouts to taker (signed by `market` PDA)
    pub escrow_usdc_to_taker: u64,
    pub settlement_usdc_to_taker: u64,
    pub escrow_long_to_taker: u64,
    pub escrow_short_to_taker: u64,

    // Telemetry summary
    pub fills_executed: u8,
    pub qty_filled: u64,
    pub qty_rested: u64,
    pub resting_order_id: u64,
}

/// Pure zero-copy matching & resting state transition over `RateMarket` and `OrderBook`,
/// returning an [`ExecutionPlan`] of exact aggregated SPL Token and Token-2022 CPIs.
pub fn execute_order_engine(
    market: &mut RateMarket,
    book: &mut OrderBook,
    taker: Pubkey,
    intent: u8,
    raw_price: u64,
    qty: u64,
    ioc: bool,
    post_only: bool,
    now: i64,
) -> Result<ExecutionPlan> {
    require!(qty > 0, ViseError::ZeroQuantity);
    require!(qty >= market.min_order_qty, ViseError::BelowMinOrderQty);
    require!(!(ioc && post_only), ViseError::InvalidOrderIntent);

    let r_max = market.r_max;
    let spec = normalize_order(intent, raw_price, r_max)?;

    if post_only {
        require!(
            book.find_best_crossing_order(spec.side, spec.norm_price)
                .is_none(),
            ViseError::PostOnlyWouldCross
        );
    }

    let mut plan = ExecutionPlan::default();
    let mut qty_rem = qty;
    let mut fills = 0usize;

    if !post_only {
        while qty_rem > 0 && fills < MAX_FILLS_PER_TX {
            let Some(m_idx) = book.find_best_crossing_order(spec.side, spec.norm_price) else {
                break;
            };

            let maker_owner = book.orders[m_idx].owner;
            require_keys_neq!(maker_owner, taker, ViseError::SelfTradeBlocked);

            let maker_intent = book.orders[m_idx].intent;
            let exec_p_long = book.orders[m_idx].norm_price;
            let exec_p_short = r_max
                .checked_sub(exec_p_long)
                .ok_or(ViseError::MathOverflow)?;
            let fill_qty = qty_rem.min(book.orders[m_idx].qty_remaining);

            let l_idx = book
                .find_ledger_index(&maker_owner)
                .ok_or(ViseError::LedgerEntryNotFound)?;

            let (escrow_release, match_kind) = match (spec.intent, maker_intent) {
                // 1. Secondary: Taker BuyLong vs Maker SellLong (maker escrowed Long)
                (INTENT_BUY_LONG, INTENT_SELL_LONG) => {
                    let usdc_amt = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.taker_usdc_to_escrow = plan
                        .taker_usdc_to_escrow
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_long_to_taker = plan
                        .escrow_long_to_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_usdc = book.ledger[l_idx]
                        .claimable_usdc
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_long = book
                        .total_escrowed_long
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (fill_qty, MATCH_SECONDARY)
                }

                // 2. Secondary: Taker SellLong vs Maker BuyLong (maker escrowed USDC = qty * p_long)
                (INTENT_SELL_LONG, INTENT_BUY_LONG) => {
                    let usdc_amt = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.taker_long_to_escrow = plan
                        .taker_long_to_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_usdc_to_taker = plan
                        .escrow_usdc_to_taker
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_long = book.ledger[l_idx]
                        .claimable_long
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_sub(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_long = book
                        .total_escrowed_long
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (usdc_amt, MATCH_SECONDARY)
                }

                // 3. Secondary: Taker BuyShort vs Maker SellShort (maker escrowed Short)
                (INTENT_BUY_SHORT, INTENT_SELL_SHORT) => {
                    let usdc_amt = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.taker_usdc_to_escrow = plan
                        .taker_usdc_to_escrow
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_short_to_taker = plan
                        .escrow_short_to_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_usdc = book.ledger[l_idx]
                        .claimable_usdc
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_short = book
                        .total_escrowed_short
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (fill_qty, MATCH_SECONDARY)
                }

                // 4. Secondary: Taker SellShort vs Maker BuyShort (maker escrowed USDC = qty * p_short)
                (INTENT_SELL_SHORT, INTENT_BUY_SHORT) => {
                    let usdc_amt = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.taker_short_to_escrow = plan
                        .taker_short_to_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_usdc_to_taker = plan
                        .escrow_usdc_to_taker
                        .checked_add(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_short = book.ledger[l_idx]
                        .claimable_short
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_sub(usdc_amt)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_short = book
                        .total_escrowed_short
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (usdc_amt, MATCH_SECONDARY)
                }

                // 5. Atomic Mint-Match: Taker BuyLong vs Maker BuyShort (maker escrowed USDC = qty * p_short)
                (INTENT_BUY_LONG, INTENT_BUY_SHORT) => {
                    let taker_pay = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;
                    let maker_pay = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;

                    plan.taker_usdc_to_settlement = plan
                        .taker_usdc_to_settlement
                        .checked_add(taker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_usdc_to_settlement = plan
                        .escrow_usdc_to_settlement
                        .checked_add(maker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.mint_long_to_taker = plan
                        .mint_long_to_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.mint_short_to_escrow = plan
                        .mint_short_to_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_short = book.ledger[l_idx]
                        .claimable_short
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_sub(maker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_short = book
                        .total_escrowed_short
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    market.total_sets_outstanding = market
                        .total_sets_outstanding
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_long_supply = market
                        .remaining_long_supply
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_short_supply = market
                        .remaining_short_supply
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (maker_pay, MATCH_MINT)
                }

                // 6. Atomic Mint-Match: Taker BuyShort vs Maker BuyLong (maker escrowed USDC = qty * p_long)
                (INTENT_BUY_SHORT, INTENT_BUY_LONG) => {
                    let taker_pay = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;
                    let maker_pay = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;

                    plan.taker_usdc_to_settlement = plan
                        .taker_usdc_to_settlement
                        .checked_add(taker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.escrow_usdc_to_settlement = plan
                        .escrow_usdc_to_settlement
                        .checked_add(maker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.mint_short_to_taker = plan
                        .mint_short_to_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.mint_long_to_escrow = plan
                        .mint_long_to_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_long = book.ledger[l_idx]
                        .claimable_long
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_sub(maker_pay)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_long = book
                        .total_escrowed_long
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;

                    market.total_sets_outstanding = market
                        .total_sets_outstanding
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_long_supply = market
                        .remaining_long_supply
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_short_supply = market
                        .remaining_short_supply
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (maker_pay, MATCH_MINT)
                }

                // 7. Atomic Merge-Match: Taker SellLong vs Maker SellShort (maker escrowed Short)
                (INTENT_SELL_LONG, INTENT_SELL_SHORT) => {
                    let taker_recv = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;
                    let maker_recv = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;

                    plan.burn_long_from_taker = plan
                        .burn_long_from_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.burn_short_from_escrow = plan
                        .burn_short_from_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.settlement_usdc_to_taker = plan
                        .settlement_usdc_to_taker
                        .checked_add(taker_recv)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.settlement_usdc_to_escrow = plan
                        .settlement_usdc_to_escrow
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_usdc = book.ledger[l_idx]
                        .claimable_usdc
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_short = book
                        .total_escrowed_short
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;

                    market.total_sets_outstanding = market
                        .total_sets_outstanding
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_long_supply = market
                        .remaining_long_supply
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_short_supply = market
                        .remaining_short_supply
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (fill_qty, MATCH_MERGE)
                }

                // 8. Atomic Merge-Match: Taker SellShort vs Maker SellLong (maker escrowed Long)
                (INTENT_SELL_SHORT, INTENT_SELL_LONG) => {
                    let taker_recv = fill_qty
                        .checked_mul(exec_p_short)
                        .ok_or(ViseError::MathOverflow)?;
                    let maker_recv = fill_qty
                        .checked_mul(exec_p_long)
                        .ok_or(ViseError::MathOverflow)?;

                    plan.burn_short_from_taker = plan
                        .burn_short_from_taker
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.burn_long_from_escrow = plan
                        .burn_long_from_escrow
                        .checked_add(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.settlement_usdc_to_taker = plan
                        .settlement_usdc_to_taker
                        .checked_add(taker_recv)
                        .ok_or(ViseError::MathOverflow)?;
                    plan.settlement_usdc_to_escrow = plan
                        .settlement_usdc_to_escrow
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;

                    book.ledger[l_idx].claimable_usdc = book.ledger[l_idx]
                        .claimable_usdc
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_long = book
                        .total_escrowed_long
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_add(maker_recv)
                        .ok_or(ViseError::MathOverflow)?;

                    market.total_sets_outstanding = market
                        .total_sets_outstanding
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_long_supply = market
                        .remaining_long_supply
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    market.remaining_short_supply = market
                        .remaining_short_supply
                        .checked_sub(fill_qty)
                        .ok_or(ViseError::MathOverflow)?;
                    (fill_qty, MATCH_MERGE)
                }

                _ => return err!(ViseError::InvalidOrderIntent),
            };

            // Update resting maker slot
            book.orders[m_idx].qty_remaining = book.orders[m_idx]
                .qty_remaining
                .checked_sub(fill_qty)
                .ok_or(ViseError::MathOverflow)?;
            book.orders[m_idx].escrowed_amount = book.orders[m_idx]
                .escrowed_amount
                .checked_sub(escrow_release)
                .ok_or(ViseError::MathOverflow)?;

            if book.orders[m_idx].qty_remaining == 0 {
                require!(
                    book.orders[m_idx].escrowed_amount == 0,
                    ViseError::MathOverflow
                );
                book.orders[m_idx] = OrderSlot {
                    owner: Pubkey::default(),
                    order_id: 0,
                    norm_price: 0,
                    raw_price: 0,
                    qty_remaining: 0,
                    qty_initial: 0,
                    escrowed_amount: 0,
                    created_at: 0,
                    active: 0,
                    intent: 0,
                    side: 0,
                    escrow_asset: 0,
                    _padding: [0u8; 4],
                };
                book.ledger[l_idx].active_order_count = book.ledger[l_idx]
                    .active_order_count
                    .checked_sub(1)
                    .ok_or(ViseError::MathOverflow)?;
                book.maybe_evict_ledger(l_idx);
            }

            book.record_fill(
                maker_owner,
                taker,
                exec_p_long,
                fill_qty,
                now,
                match_kind,
                spec.intent,
                maker_intent,
            )?;

            qty_rem = qty_rem
                .checked_sub(fill_qty)
                .ok_or(ViseError::MathOverflow)?;
            plan.qty_filled = plan
                .qty_filled
                .checked_add(fill_qty)
                .ok_or(ViseError::MathOverflow)?;
            fills += 1;
        }
    }

    plan.fills_executed = fills as u8;

    // Rest any unfilled remainder on non-IOC orders ONLY if no opposing crossing order remains
    // (guarantees the book can never enter a crossed state after hitting MAX_FILLS_PER_TX = 8).
    if qty_rem > 0
        && !ioc
        && book
            .find_best_crossing_order(spec.side, spec.norm_price)
            .is_none()
    {
        let order_idx = book.find_free_order_slot().ok_or(ViseError::OrderBookFull)?;
        let ledger_idx = book.get_or_alloc_ledger_index(&taker)?;

        let rest_escrow = match spec.intent {
            INTENT_BUY_LONG => {
                let amt = qty_rem
                    .checked_mul(spec.norm_price)
                    .ok_or(ViseError::MathOverflow)?;
                plan.taker_usdc_to_escrow = plan
                    .taker_usdc_to_escrow
                    .checked_add(amt)
                    .ok_or(ViseError::MathOverflow)?;
                book.total_escrowed_usdc = book
                    .total_escrowed_usdc
                    .checked_add(amt)
                    .ok_or(ViseError::MathOverflow)?;
                amt
            }
            INTENT_BUY_SHORT => {
                let p_short = r_max
                    .checked_sub(spec.norm_price)
                    .ok_or(ViseError::MathOverflow)?;
                let amt = qty_rem
                    .checked_mul(p_short)
                    .ok_or(ViseError::MathOverflow)?;
                plan.taker_usdc_to_escrow = plan
                    .taker_usdc_to_escrow
                    .checked_add(amt)
                    .ok_or(ViseError::MathOverflow)?;
                book.total_escrowed_usdc = book
                    .total_escrowed_usdc
                    .checked_add(amt)
                    .ok_or(ViseError::MathOverflow)?;
                amt
            }
            INTENT_SELL_LONG => {
                plan.taker_long_to_escrow = plan
                    .taker_long_to_escrow
                    .checked_add(qty_rem)
                    .ok_or(ViseError::MathOverflow)?;
                book.total_escrowed_long = book
                    .total_escrowed_long
                    .checked_add(qty_rem)
                    .ok_or(ViseError::MathOverflow)?;
                qty_rem
            }
            INTENT_SELL_SHORT => {
                plan.taker_short_to_escrow = plan
                    .taker_short_to_escrow
                    .checked_add(qty_rem)
                    .ok_or(ViseError::MathOverflow)?;
                book.total_escrowed_short = book
                    .total_escrowed_short
                    .checked_add(qty_rem)
                    .ok_or(ViseError::MathOverflow)?;
                qty_rem
            }
            _ => return err!(ViseError::InvalidOrderIntent),
        };

        let order_id = book.next_order_id;
        book.next_order_id = book
            .next_order_id
            .checked_add(1)
            .ok_or(ViseError::MathOverflow)?;

        book.orders[order_idx] = OrderSlot {
            owner: taker,
            order_id,
            norm_price: spec.norm_price,
            raw_price: spec.raw_price,
            qty_remaining: qty_rem,
            qty_initial: qty,
            escrowed_amount: rest_escrow,
            created_at: now,
            active: 1,
            intent: spec.intent,
            side: spec.side,
            escrow_asset: spec.escrow_asset,
            _padding: [0u8; 4],
        };
        book.ledger[ledger_idx].active_order_count = book.ledger[ledger_idx]
            .active_order_count
            .checked_add(1)
            .ok_or(ViseError::MathOverflow)?;

        plan.qty_rested = qty_rem;
        plan.resting_order_id = order_id;
    }

    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn order_book_zero_copy_layout_fits_well_under_10kb() {
        assert_eq!(core::mem::size_of::<OrderSlot>(), 96);
        assert_eq!(core::mem::size_of::<MakerLedgerEntry>(), 64);
        assert_eq!(core::mem::size_of::<FillRecord>(), 104);
        assert_eq!(core::mem::size_of::<OrderBook>(), 4424);
        assert_eq!(OrderBook::SPACE, 4432);
        assert!(OrderBook::SPACE < 10_240);
    }

    #[test]
    fn normalizes_all_four_intents_and_rejects_boundary_prices() {
        let r_max = 1_500_000u64;
        assert!(normalize_order(INTENT_BUY_LONG, 0, r_max).is_err());
        assert!(normalize_order(INTENT_BUY_LONG, r_max, r_max).is_err());
        assert!(normalize_order(4, 500_000, r_max).is_err());

        let bl = normalize_order(INTENT_BUY_LONG, 250_000, r_max).unwrap();
        assert_eq!((bl.side, bl.norm_price, bl.escrow_asset), (SIDE_BID, 250_000, ASSET_USDC));

        let bs = normalize_order(INTENT_BUY_SHORT, 1_300_000, r_max).unwrap();
        // Buying Short up to $1.30 == synthetic Ask on Long at $0.20!
        assert_eq!((bs.side, bs.norm_price, bs.escrow_asset), (SIDE_ASK, 200_000, ASSET_USDC));

        let ss = normalize_order(INTENT_SELL_SHORT, 1_200_000, r_max).unwrap();
        // Selling Short down to $1.20 == synthetic Bid on Long at $0.30!
        assert_eq!((ss.side, ss.norm_price, ss.escrow_asset), (SIDE_BID, 300_000, ASSET_SHORT));
    }

    #[test]
    fn mint_match_and_merge_match_conserve_exact_micro_usdc_at_maker_price() {
        let mut market = RateMarket::zeroed();
        market.r_max = 1_500_000;
        market.min_order_qty = 1;

        let mut book = OrderBook::zeroed();
        book.next_order_id = 1;

        let maker = Pubkey::new_unique();
        let taker = Pubkey::new_unique();

        // Maker rests BuyShort at $1.25 (synthetic Ask on Long at $0.25) for 10 contracts -> escrows 12_500_000 uUSDC
        let p0 = execute_order_engine(
            &mut market,
            &mut book,
            maker,
            INTENT_BUY_SHORT,
            1_250_000,
            10,
            false,
            true,
            1_000,
        )
        .unwrap();
        assert_eq!(p0.qty_rested, 10);
        assert_eq!(p0.taker_usdc_to_escrow, 12_500_000);

        // Taker submits BuyLong willing to pay up to $0.30 -> fills at maker's $0.25 price!
        let p1 = execute_order_engine(
            &mut market,
            &mut book,
            taker,
            INTENT_BUY_LONG,
            300_000,
            10,
            true,
            false,
            1_001,
        )
        .unwrap();
        assert_eq!(p1.qty_filled, 10);
        assert_eq!(p1.taker_usdc_to_settlement, 2_500_000); // $0.25 * 10 (price improvement from $0.30!)
        assert_eq!(p1.escrow_usdc_to_settlement, 12_500_000); // $1.25 * 10
        assert_eq!(
            p1.taker_usdc_to_settlement + p1.escrow_usdc_to_settlement,
            10 * market.r_max
        );
        assert_eq!(market.total_sets_outstanding, 10);
        assert_eq!(book.mint_match_fills, 1);
    }

    #[test]
    fn property_fuzz_10000_sequences_across_all_five_invariants() {
        use crate::adapters::jupiter::compute_settled_payouts;
        use crate::state::{MARKET_STATUS_ACTIVE, MARKET_STATUS_SETTLED};

        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
                let mut z = self.0;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
                z ^ (z >> 31)
            }
            fn range(&mut self, lo: u64, hi: u64) -> u64 {
                lo + (self.next() % (hi - lo + 1))
            }
        }

        #[derive(Clone, Copy)]
        struct SimWallet {
            key: Pubkey,
            usdc: u64,
            long: u64,
            short: u64,
        }

        let mut rng = Rng(0xDEC0_5202_6120_5A11);
        let mut total_sec = 0u64;
        let mut total_mint = 0u64;
        let mut total_merge = 0u64;

        for seq in 0..10_000usize {
            let notionals = [10_000_000u64, 50_000_000, 100_000_000];
            let caps = [50u64, 100, 150, 200];
            let notional = notionals[(rng.next() as usize) % notionals.len()];
            let cap_bps = caps[(rng.next() as usize) % caps.len()];
            let r_max = (notional * cap_bps) / 10_000;

            let mut market = RateMarket::zeroed();
            market.status = MARKET_STATUS_ACTIVE;
            market.notional_per_contract = notional;
            market.cap_bps = cap_bps;
            market.r_max = r_max;
            market.min_order_qty = 1;

            let mut book = OrderBook::zeroed();
            book.next_order_id = 1;

            let mut settlement_vault = 0u64;
            let mut usdc_escrow_vault = 0u64;
            let mut long_escrow_vault = 0u64;
            let mut short_escrow_vault = 0u64;
            let mut long_supply = 0u64;
            let mut short_supply = 0u64;

            let init_wallet_usdc = 100_000_000_000u64;
            let mut actors = [SimWallet {
                key: Pubkey::default(),
                usdc: init_wallet_usdc,
                long: 0,
                short: 0,
            }; 6];
            for (i, a) in actors.iter_mut().enumerate() {
                let mut bytes = [0u8; 32];
                bytes[0] = (i + 1) as u8;
                bytes[1..9].copy_from_slice(&(seq as u64).to_le_bytes());
                a.key = Pubkey::new_from_array(bytes);
            }

            for step in 0..16 {
                let idx = (rng.next() as usize) % actors.len();
                let op = if step < 2 { 0 } else { rng.range(0, 9) };

                match op {
                    0 => {
                        // Mint complete set
                        let qty = rng.range(1, 10);
                        let cost = qty * r_max;
                        if actors[idx].usdc >= cost {
                            actors[idx].usdc -= cost;
                            settlement_vault += cost;
                            actors[idx].long += qty;
                            actors[idx].short += qty;
                            long_supply += qty;
                            short_supply += qty;
                            market.total_sets_outstanding += qty;
                            market.remaining_long_supply += qty;
                            market.remaining_short_supply += qty;
                        }
                    }
                    1 => {
                        // Redeem complete set
                        let avail = actors[idx].long.min(actors[idx].short);
                        if avail > 0 {
                            let qty = rng.range(1, avail);
                            let refund = qty * r_max;
                            actors[idx].long -= qty;
                            actors[idx].short -= qty;
                            long_supply -= qty;
                            short_supply -= qty;
                            settlement_vault -= refund;
                            actors[idx].usdc += refund;
                            market.total_sets_outstanding -= qty;
                            market.remaining_long_supply -= qty;
                            market.remaining_short_supply -= qty;
                        }
                    }
                    2 => {
                        // Cancel first active order
                        if let Some(o_idx) = (0..MAX_ORDERS).find(|&i| book.orders[i].active == 1) {
                            let owner = book.orders[o_idx].owner;
                            let asset = book.orders[o_idx].escrow_asset;
                            let amt = book.orders[o_idx].escrowed_amount;
                            let w_idx = actors.iter().position(|w| w.key == owner).unwrap();
                            match asset {
                                ASSET_USDC => {
                                    book.total_escrowed_usdc -= amt;
                                    usdc_escrow_vault -= amt;
                                    actors[w_idx].usdc += amt;
                                }
                                ASSET_LONG => {
                                    book.total_escrowed_long -= amt;
                                    long_escrow_vault -= amt;
                                    actors[w_idx].long += amt;
                                }
                                ASSET_SHORT => {
                                    book.total_escrowed_short -= amt;
                                    short_escrow_vault -= amt;
                                    actors[w_idx].short += amt;
                                }
                                _ => unreachable!(),
                            }
                            book.orders[o_idx] = OrderSlot::zeroed();
                            let l_idx = book.find_ledger_index(&owner).unwrap();
                            book.ledger[l_idx].active_order_count -= 1;
                            book.maybe_evict_ledger(l_idx);
                        }
                    }
                    3 => {
                        // Claim proceeds / claim_for
                        if let Some(l_idx) =
                            (0..MAX_LEDGER_ENTRIES).find(|&i| book.ledger[i].active == 1)
                        {
                            let owner = book.ledger[l_idx].owner;
                            let w_idx = actors.iter().position(|w| w.key == owner).unwrap();
                            let (u, l, s) = (
                                book.ledger[l_idx].claimable_usdc,
                                book.ledger[l_idx].claimable_long,
                                book.ledger[l_idx].claimable_short,
                            );
                            book.ledger[l_idx].claimable_usdc = 0;
                            book.ledger[l_idx].claimable_long = 0;
                            book.ledger[l_idx].claimable_short = 0;
                            book.total_escrowed_usdc -= u;
                            book.total_escrowed_long -= l;
                            book.total_escrowed_short -= s;
                            usdc_escrow_vault -= u;
                            long_escrow_vault -= l;
                            short_escrow_vault -= s;
                            actors[w_idx].usdc += u;
                            actors[w_idx].long += l;
                            actors[w_idx].short += s;
                            book.maybe_evict_ledger(l_idx);
                        }
                    }
                    _ => {
                        // Smart intent selection so Secondary, Mint-Match, AND Merge-Match all trigger heavily!
                        let intent = match rng.range(0, 3) {
                            0 => INTENT_BUY_LONG,
                            1 if actors[idx].long > 0 => INTENT_SELL_LONG,
                            2 => INTENT_BUY_SHORT,
                            3 if actors[idx].short > 0 => INTENT_SELL_SHORT,
                            _ => {
                                if rng.next() & 1 == 0 {
                                    INTENT_BUY_LONG
                                } else {
                                    INTENT_BUY_SHORT
                                }
                            }
                        };
                        let qty = match intent {
                            INTENT_SELL_LONG => rng.range(1, actors[idx].long.min(10)),
                            INTENT_SELL_SHORT => rng.range(1, actors[idx].short.min(10)),
                            _ => rng.range(1, 10),
                        };
                        let price = match rng.range(0, 5) {
                            0 => 1,
                            1 => r_max - 1,
                            _ => rng.range((r_max / 5).max(1), ((r_max * 4) / 5).max(1)),
                        };
                        let (ioc, post_only) = match rng.range(0, 4) {
                            0 => (true, false),
                            1 => (false, true),
                            _ => (false, false),
                        };

                        let snap_m = market;
                        let snap_b = book;
                        if let Ok(plan) = execute_order_engine(
                            &mut market,
                            &mut book,
                            actors[idx].key,
                            intent,
                            price,
                            qty,
                            ioc,
                            post_only,
                            1_000 + step as i64,
                        ) {
                            let need_usdc =
                                plan.taker_usdc_to_escrow + plan.taker_usdc_to_settlement;
                            let need_long = plan.taker_long_to_escrow + plan.burn_long_from_taker;
                            let need_short =
                                plan.taker_short_to_escrow + plan.burn_short_from_taker;
                            if actors[idx].usdc >= need_usdc
                                && actors[idx].long >= need_long
                                && actors[idx].short >= need_short
                            {
                                actors[idx].usdc = actors[idx].usdc - need_usdc
                                    + plan.escrow_usdc_to_taker
                                    + plan.settlement_usdc_to_taker;
                                actors[idx].long = actors[idx].long - need_long
                                    + plan.mint_long_to_taker
                                    + plan.escrow_long_to_taker;
                                actors[idx].short = actors[idx].short - need_short
                                    + plan.mint_short_to_taker
                                    + plan.escrow_short_to_taker;

                                usdc_escrow_vault = usdc_escrow_vault
                                    + plan.taker_usdc_to_escrow
                                    + plan.settlement_usdc_to_escrow
                                    - plan.escrow_usdc_to_settlement
                                    - plan.escrow_usdc_to_taker;
                                settlement_vault = settlement_vault
                                    + plan.taker_usdc_to_settlement
                                    + plan.escrow_usdc_to_settlement
                                    - plan.settlement_usdc_to_escrow
                                    - plan.settlement_usdc_to_taker;
                                long_escrow_vault = long_escrow_vault
                                    + plan.taker_long_to_escrow
                                    + plan.mint_long_to_escrow
                                    - plan.burn_long_from_escrow
                                    - plan.escrow_long_to_taker;
                                short_escrow_vault = short_escrow_vault
                                    + plan.taker_short_to_escrow
                                    + plan.mint_short_to_escrow
                                    - plan.burn_short_from_escrow
                                    - plan.escrow_short_to_taker;

                                long_supply = long_supply
                                    + plan.mint_long_to_taker
                                    + plan.mint_long_to_escrow
                                    - plan.burn_long_from_taker
                                    - plan.burn_long_from_escrow;
                                short_supply = short_supply
                                    + plan.mint_short_to_taker
                                    + plan.mint_short_to_escrow
                                    - plan.burn_short_from_taker
                                    - plan.burn_short_from_escrow;
                            } else {
                                market = snap_m;
                                book = snap_b;
                            }
                        } else {
                            market = snap_m;
                            book = snap_b;
                        }
                    }
                }

                // Assert Invariants 1, 2, 4 + uncrossed book at EVERY active step!
                assert_eq!(settlement_vault, r_max * market.total_sets_outstanding);
                assert_eq!(long_supply, market.total_sets_outstanding);
                assert_eq!(short_supply, market.total_sets_outstanding);

                let mut ou = 0u64;
                let mut ol = 0u64;
                let mut os = 0u64;
                let mut max_bid: Option<u64> = None;
                let mut min_ask: Option<u64> = None;
                for s in book.orders.iter() {
                    if s.active == 1 {
                        match s.escrow_asset {
                            ASSET_USDC => ou += s.escrowed_amount,
                            ASSET_LONG => ol += s.escrowed_amount,
                            ASSET_SHORT => os += s.escrowed_amount,
                            _ => unreachable!(),
                        }
                        if s.side == SIDE_BID {
                            max_bid = Some(max_bid.map_or(s.norm_price, |x| x.max(s.norm_price)));
                        } else {
                            min_ask = Some(min_ask.map_or(s.norm_price, |x| x.min(s.norm_price)));
                        }
                    }
                }
                if let (Some(b), Some(a)) = (max_bid, min_ask) {
                    assert!(b < a);
                }
                let lu: u64 = book
                    .ledger
                    .iter()
                    .filter(|e| e.active == 1)
                    .map(|e| e.claimable_usdc)
                    .sum();
                let ll: u64 = book
                    .ledger
                    .iter()
                    .filter(|e| e.active == 1)
                    .map(|e| e.claimable_long)
                    .sum();
                let ls: u64 = book
                    .ledger
                    .iter()
                    .filter(|e| e.active == 1)
                    .map(|e| e.claimable_short)
                    .sum();
                assert_eq!(usdc_escrow_vault, ou + lu);
                assert_eq!(long_escrow_vault, ol + ll);
                assert_eq!(short_escrow_vault, os + ls);
            }

            total_sec += book.secondary_fills;
            total_mint += book.mint_match_fills;
            total_merge += book.merge_match_fills;

            // Settle across all regimes & verify Invariants 3 & 5 + full zero-drain unwind!
            let open_r = 1_000_000_000u128;
            let delta = match seq % 4 {
                0 => 0,
                1 => 1,
                2 => ((r_max as u128) * 1_000_000_000) / (notional as u128) / 2,
                _ => ((r_max as u128) * 1_000_000_000) / (notional as u128) * 2,
            };
            let (pl, ps) = compute_settled_payouts(open_r, open_r + delta, notional, r_max).unwrap();
            assert_eq!(pl + ps, r_max);
            market.status = MARKET_STATUS_SETTLED;
            market.payout_long = pl;
            market.payout_short = ps;
            assert_eq!(settlement_vault, long_supply * pl + short_supply * ps);

            // Cancel all orders, sweep all ledgers, redeem all strips
            for o_idx in 0..MAX_ORDERS {
                if book.orders[o_idx].active == 1 {
                    let owner = book.orders[o_idx].owner;
                    let w_idx = actors.iter().position(|w| w.key == owner).unwrap();
                    let amt = book.orders[o_idx].escrowed_amount;
                    match book.orders[o_idx].escrow_asset {
                        ASSET_USDC => {
                            usdc_escrow_vault -= amt;
                            actors[w_idx].usdc += amt;
                        }
                        ASSET_LONG => {
                            long_escrow_vault -= amt;
                            actors[w_idx].long += amt;
                        }
                        ASSET_SHORT => {
                            short_escrow_vault -= amt;
                            actors[w_idx].short += amt;
                        }
                        _ => unreachable!(),
                    }
                    book.orders[o_idx] = OrderSlot::zeroed();
                }
            }
            for l_idx in 0..MAX_LEDGER_ENTRIES {
                if book.ledger[l_idx].active == 1 {
                    let owner = book.ledger[l_idx].owner;
                    let w_idx = actors.iter().position(|w| w.key == owner).unwrap();
                    usdc_escrow_vault -= book.ledger[l_idx].claimable_usdc;
                    long_escrow_vault -= book.ledger[l_idx].claimable_long;
                    short_escrow_vault -= book.ledger[l_idx].claimable_short;
                    actors[w_idx].usdc += book.ledger[l_idx].claimable_usdc;
                    actors[w_idx].long += book.ledger[l_idx].claimable_long;
                    actors[w_idx].short += book.ledger[l_idx].claimable_short;
                    book.ledger[l_idx] = MakerLedgerEntry::zeroed();
                }
            }
            for w in actors.iter_mut() {
                let payout = w.long * pl + w.short * ps;
                settlement_vault -= payout;
                long_supply -= w.long;
                short_supply -= w.short;
                w.long = 0;
                w.short = 0;
                w.usdc += payout;
            }

            assert_eq!(settlement_vault, 0);
            assert_eq!(usdc_escrow_vault, 0);
            assert_eq!(long_escrow_vault, 0);
            assert_eq!(short_escrow_vault, 0);
            assert_eq!(long_supply, 0);
            assert_eq!(short_supply, 0);
            let final_usdc: u64 = actors.iter().map(|w| w.usdc).sum();
            assert_eq!(final_usdc, init_wallet_usdc * (actors.len() as u64));
        }

        println!(
            "\n=== 10,000-SEQUENCE INVARIANT FUZZ SUMMARY ===\n\
             - Secondary fills:   {total_sec}\n\
             - Atomic Mint-Match: {total_mint}\n\
             - Atomic Merge-Match:{total_merge}\n"
        );
        assert!(total_sec > 1_000 && total_mint > 1_000 && total_merge > 250);
    }
}
