//! Alignment-safe, zero-copy state definitions for Vise Protocol.

use anchor_lang::prelude::*;
use crate::adapters::jupiter::{decode_u128_le, encode_u128_le, BPS_POWER};
use crate::errors::ViseError;

pub const MARKET_STATUS_UNINITIALIZED: u8 = 0;
pub const MARKET_STATUS_ACTIVE: u8 = 1;
pub const MARKET_STATUS_SETTLED: u8 = 2;

///Collateral mint decimals (micro-USDC = 6 decimals).
pub const USDC_DECIMALS: u8 = 6;

/// Maximum clock skew tolerated between `epoch_start_seed` and on-chain `Clock::unix_timestamp` (seconds).
pub const MAX_EPOCH_SEED_SKEW_SECS: u64 = 120;

/// Keeper bounty full-payout drift threshold (Addendum A4: 100% if `settlement_drift_secs <= 30`).
pub const BOUNTY_FULL_DRIFT_SECS: u64 = 30;

/// Keeper bounty zero-payout drift threshold (Addendum A4: 0% at `180s`, linear decay across `(30, 180)`).
pub const BOUNTY_ZERO_DRIFT_SECS: u64 = 180;

/// Zero-copy `RateMarket` account (`432` bytes + `8`-byte Anchor discriminator = `440` bytes).
///
/// Fields are ordered strictly from 32-byte pubkeys -> 8-byte integers -> 16-byte LE byte arrays ->
/// 1-byte flags + explicit `_padding: [u8; 3]`, ensuring zero implicit compiler padding and identical
/// layout across x86_64 host tests and SBF.
#[account(zero_copy)]
#[repr(C)]
pub struct RateMarket {
    // --- 7 * 32 = 224 bytes (offset 0..224) ---
    pub creator: Pubkey,
    pub custody: Pubkey,
    pub usdc_mint: Pubkey,
    pub settlement_vault: Pubkey,
    pub long_mint: Pubkey,
    pub short_mint: Pubkey,
    pub order_book: Pubkey,

    // --- 21 * 8 = 168 bytes (offset 224..392) ---
    pub epoch_start_seed: i64,
    pub epoch_start: i64,
    pub epoch_end: i64,
    pub settled_at: i64,
    pub custody_last_update_at_init: i64,
    pub custody_last_update_at_settle: i64,
    pub notional_per_contract: u64,
    pub cap_bps: u64,
    pub r_max: u64,
    pub min_order_qty: u64,
    pub max_drift_secs: u64,
    pub total_sets_outstanding: u64,
    pub remaining_long_supply: u64,
    pub remaining_short_supply: u64,
    pub payout_long: u64,
    pub payout_short: u64,
    pub keeper_bounty_lamports: u64,
    pub keeper_bounty_paid: u64,
    pub creator_bounty_refunded: u64,
    pub settlement_drift_secs: u64,
    pub settlement_lag_secs: u64,

    // --- 2 * 16 = 32 bytes (offset 392..424) ---
    pub opening_rate_le: [u8; 16],
    pub closing_rate_le: [u8; 16],

    // --- 8 bytes (offset 424..432) ---
    pub status: u8,
    pub adapter_version: u8,
    pub late_settled: u8,
    pub bump: u8,
    pub order_book_initialized: u8,
    pub _padding: [u8; 3],
}

const _: () = {
    assert!(core::mem::size_of::<RateMarket>() == 432);
    assert!(core::mem::align_of::<RateMarket>() == 8);
};

impl RateMarket {
    pub const SPACE: usize = 8 + core::mem::size_of::<RateMarket>();

    #[inline]
    pub fn opening_rate(&self) -> u128 {
        decode_u128_le(&self.opening_rate_le)
    }

    #[inline]
    pub fn set_opening_rate(&mut self, val: u128) {
        self.opening_rate_le = encode_u128_le(val);
    }

    #[inline]
    pub fn closing_rate(&self) -> u128 {
        decode_u128_le(&self.closing_rate_le)
    }

    #[inline]
    pub fn set_closing_rate(&mut self, val: u128) {
        self.closing_rate_le = encode_u128_le(val);
    }
}

/// Validates strict integer divisibility of `R_max = (notional_per_contract * cap_bps) / 10_000`
/// in micro-USDC (`>= 2` so normalized CLOB price space `[1, r_max - 1]` is always non-empty).
pub fn compute_exact_r_max(notional_per_contract: u64, cap_bps: u64) -> Result<u64> {
    require!(
        notional_per_contract > 0 && cap_bps > 0 && (cap_bps as u128) <= BPS_POWER,
        ViseError::InvalidMarketParams
    );
    let numer = (notional_per_contract as u128)
        .checked_mul(cap_bps as u128)
        .ok_or(ViseError::MathOverflow)?;
    require!(numer % BPS_POWER == 0, ViseError::RMaxNotExactInteger);

    let r_max_u128 = numer / BPS_POWER;
    require!(
        r_max_u128 >= 2 && r_max_u128 <= (u64::MAX as u128),
        ViseError::RMaxNotExactInteger
    );
    Ok(r_max_u128 as u64)
}

/// Computes linear keeper bounty decay per Addendum A4:
/// - `100%` to keeper if `settlement_drift_secs <= 30`,
/// - `0%` to keeper (`100%` refunded to creator) if `settlement_drift_secs >= 180`,
/// - Linear interpolation across `(30, 180)`, with exact conservation `keeper_share + creator_refund == bounty`.
pub fn compute_keeper_bounty_split(
    bounty_lamports: u64,
    settlement_drift_secs: u64,
) -> Result<(u64, u64)> {
    if bounty_lamports == 0 {
        return Ok((0, 0));
    }
    if settlement_drift_secs <= BOUNTY_FULL_DRIFT_SECS {
        return Ok((bounty_lamports, 0));
    }
    if settlement_drift_secs >= BOUNTY_ZERO_DRIFT_SECS {
        return Ok((0, bounty_lamports));
    }

    let window = (BOUNTY_ZERO_DRIFT_SECS - BOUNTY_FULL_DRIFT_SECS) as u128; // 150s
    let remaining = (BOUNTY_ZERO_DRIFT_SECS - settlement_drift_secs) as u128;
    let keeper_share = ((bounty_lamports as u128)
        .checked_mul(remaining)
        .ok_or(ViseError::MathOverflow)?
        / window) as u64;
    let creator_refund = bounty_lamports
        .checked_sub(keeper_share)
        .ok_or(ViseError::MathOverflow)?;
    Ok((keeper_share, creator_refund))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_market_layout_is_exact_and_aligned() {
        assert_eq!(core::mem::size_of::<RateMarket>(), 432);
        assert_eq!(core::mem::align_of::<RateMarket>(), 8);
        assert_eq!(RateMarket::SPACE, 440);
    }

    #[test]
    fn validates_exact_r_max_integer_divisibility() {
        // $100 notional (100_000_000 uUSDC) * 150 bps = $1.50 (1_500_000 uUSDC)
        assert_eq!(compute_exact_r_max(100_000_000, 150).unwrap(), 1_500_000);
        // Non-divisible remainder rejected
        assert!(compute_exact_r_max(1, 150).is_err());
        assert!(compute_exact_r_max(101, 33).is_err());
        // r_max < 2 rejected (needs non-empty [1, r_max - 1] price band)
        assert!(compute_exact_r_max(10_000, 1).is_err());
        assert_eq!(compute_exact_r_max(20_000, 1).unwrap(), 2);
    }

    #[test]
    fn linear_keeper_bounty_decay_conserves_lamports() {
        let bounty = 50_000_000u64; // 0.05 SOL
        assert_eq!(compute_keeper_bounty_split(bounty, 0).unwrap(), (bounty, 0));
        assert_eq!(compute_keeper_bounty_split(bounty, 30).unwrap(), (bounty, 0));
        // Midpoint 105s -> exact 50% / 50%
        assert_eq!(
            compute_keeper_bounty_split(bounty, 105).unwrap(),
            (25_000_000, 25_000_000)
        );
        assert_eq!(compute_keeper_bounty_split(bounty, 180).unwrap(), (0, bounty));
        assert_eq!(compute_keeper_bounty_split(bounty, 999).unwrap(), (0, bounty));

        // Exhaustive check across 0..=250s for odd prime bounty
        let odd_bounty = 12_345_679u64;
        for d in 0..=250 {
            let (k, c) = compute_keeper_bounty_split(odd_bounty, d).unwrap();
            assert_eq!(k + c, odd_bounty);
        }
    }
}
