//! Verified Jupiter Perps `Custody` on-chain state adapter.
//!
//! All offsets, discriminators, scaling constants, debt adjustments, and ceiling rounding rules
//! in this module are verified directly against:
//! 1. Live mainnet Jupiter Perps IDL (`PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`),
//! 2. Official `jup-ag/docs` (`perps/custody-account.mdx` & `perps/position-account.mdx`),
//! 3. Live mainnet SOL (`7xS2gz2bTp3fwCC7knJvUWTEU9Tycczu6VhJYKgi1wdz`) and
//!    USDC (`G18jKKXQwBbrHeiK3C9MRXhkHsLHf7XgCSisykV46EZa`) Custody account bytes,
//! 4. Single-step Custody state transitions and real paid `fundingFeeUsd` events on mainnet
//!    with 0 micro-USDC reconciliation error.
//!
//! ### Derived Byte Offsets Table (`Custody`, Borsh serialized size = 1117B, SOL/USDC alloc = 2000B)
//! | Field                                          | Type       | Offset | End  | Size |
//! |------------------------------------------------|------------|--------|------|------|
//! | `discriminator` (`sha256("account:Custody")`)  | `[u8; 8]`  | 0      | 8    | 8    |
//! | `pool`                                         | `Pubkey`   | 8      | 40   | 32   |
//! | `mint`                                         | `Pubkey`   | 40     | 72   | 32   |
//! | `token_account`                                | `Pubkey`   | 72     | 104  | 32   |
//! | `decimals`                                     | `u8`       | 104    | 105  | 1    |
//! | `is_stable`                                    | `bool`     | 105    | 106  | 1    |
//! | `oracle` (`OracleParams`)                      | `struct`   | 106    | 151  | 45   |
//! | `pricing` (`PricingParams`)                    | `struct`   | 151    | 199  | 48   |
//! | `permissions` (`Permissions`)                  | `struct`   | 199    | 206  | 7    |
//! | `target_ratio_bps`                             | `u64`      | 206    | 214  | 8    |
//! | `assets.fees_reserves`                         | `u64`      | 214    | 222  | 8    |
//! | `assets.owned`                                 | `u64`      | 222    | 230  | 8    |
//! | `assets.locked`                                | `u64`      | 230    | 238  | 8    |
//! | `assets.guaranteed_usd`                        | `u64`      | 238    | 246  | 8    |
//! | `assets.global_short_sizes`                    | `u64`      | 246    | 254  | 8    |
//! | `assets.global_short_average_prices`           | `u64`      | 254    | 262  | 8    |
//! | `funding_rate_state.cumulative_interest_rate`  | `[u8; 16]` | 262    | 278  | 16   |
//! | `funding_rate_state.last_update`               | `i64`      | 278    | 286  | 8    |
//! | `funding_rate_state.hourly_funding_dbps`       | `u64`      | 286    | 294  | 8    |
//! | `bump`..`doves_oracle`                         | `misc`     | 294    | 352  | 58   |
//! | `jump_rate_state.min_rate_bps`                 | `u64`      | 352    | 360  | 8    |
//! | `jump_rate_state.max_rate_bps`                 | `u64`      | 360    | 368  | 8    |
//! | `jump_rate_state.target_rate_bps`              | `u64`      | 368    | 376  | 8    |
//! | `jump_rate_state.target_utilization_rate`      | `u64`      | 376    | 384  | 8    |
//! | `doves_ag_oracle`..`borrows_funding_rate`      | `misc`     | 384    | 1004 | 620  |
//! | `debt`                                         | `[u8; 16]` | 1004   | 1020 | 16   |
//! | `borrow_lend_interests_accured`                | `[u8; 16]` | 1020   | 1036 | 16   |
//! | `borrow_limit_in_token_amount`..`end`          | `misc`     | 1036   | 1117 | 81   |

use anchor_lang::prelude::*;
use crate::errors::ViseError;

/// Canonical mainnet Jupiter Perpetuals program ID (`PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu`).
pub const JUPITER_PERPETUALS_PROGRAM_ID: Pubkey =
    pubkey!("PERPHjGBqRHArX4DySjwM6UJHiR3sWAatqfdBS2qQJu");

/// Isolated companion devnet Custody byte-mirror program ID (`GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6`).
pub const VISE_CUSTODY_MIRROR_PROGRAM_ID: Pubkey =
    pubkey!("GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6");

/// Adapter version 1: Canonical mainnet Jupiter Perps `Custody`.
pub const ADAPTER_JUPITER_MAINNET: u8 = 1;

/// Adapter version 2: Isolated devnet `vise-custody-mirror` account (mirrors exact Custody byte layout).
pub const ADAPTER_DEVNET_MIRROR: u8 = 2;

/// `sha256("account:Custody")[..8]` = `01b830515d833f91`.
pub const CUSTODY_DISCRIMINATOR: [u8; 8] = [0x01, 0xb8, 0x30, 0x51, 0x5d, 0x83, 0x3f, 0x91];

/// Exact Borsh-serialized byte length of `Custody` (including 8-byte Anchor discriminator).
pub const CUSTODY_SERIALIZED_LEN: usize = 1117;

/// Standard allocated account length of SOL/ETH/BTC/USDC/USDT Custodies on mainnet (`2000` bytes).
pub const CUSTODY_STANDARD_ALLOC_LEN: usize = 2000;

// Derived byte offsets within `Custody` account data:
pub const OFFSET_DISCRIMINATOR: usize = 0;
pub const OFFSET_POOL: usize = 8;
pub const OFFSET_MINT: usize = 40;
pub const OFFSET_ASSETS_OWNED: usize = 222;
pub const OFFSET_ASSETS_LOCKED: usize = 230;
pub const OFFSET_CUMULATIVE_INTEREST_RATE: usize = 262;
pub const OFFSET_LAST_UPDATE: usize = 278;
pub const OFFSET_HOURLY_FUNDING_DBPS: usize = 286;
pub const OFFSET_JUMP_MIN_RATE_BPS: usize = 352;
pub const OFFSET_JUMP_MAX_RATE_BPS: usize = 360;
pub const OFFSET_JUMP_TARGET_RATE_BPS: usize = 368;
pub const OFFSET_JUMP_TARGET_UTILIZATION_RATE: usize = 376;
pub const OFFSET_DEBT: usize = 1004;
pub const OFFSET_BORROW_LEND_INTERESTS_ACCRUED: usize = 1020;

/// Fixed rate & utilization scaling factor (`10^9`) in Jupiter Perps.
pub const RATE_POWER: u128 = 1_000_000_000;

/// Borrow-lend debt scaling factor (`10^9`) in Jupiter Perps.
pub const DEBT_POWER: u128 = 1_000_000_000;

/// Basis-point scaling factor (`10^4`).
pub const BPS_POWER: u128 = 10_000;

/// Hours per 365-day year (`24 * 365 = 8,760`).
pub const HOURS_IN_YEAR: u128 = 8_760;

/// Seconds per hour (`3,600`).
pub const SECS_PER_HOUR: u128 = 3_600;

/// Alignment-safe parsed view of the borrow-rate fields inside a Jupiter Perps `Custody` account.
/// Stores all 128-bit quantities as raw `[u8; 16]` little-endian byte arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustodyRateSnapshot {
    pub pool: Pubkey,
    pub mint: Pubkey,
    pub assets_owned: u64,
    pub assets_locked: u64,
    pub cumulative_interest_rate_le: [u8; 16],
    pub last_update: i64,
    pub hourly_funding_dbps: u64,
    pub min_rate_bps: u64,
    pub max_rate_bps: u64,
    pub target_rate_bps: u64,
    pub target_utilization_rate: u64,
    pub debt_le: [u8; 16],
    pub borrow_lend_interests_accrued_le: [u8; 16],
}

impl CustodyRateSnapshot {
    #[inline]
    pub fn cumulative_interest_rate(&self) -> u128 {
        decode_u128_le(&self.cumulative_interest_rate_le)
    }

    #[inline]
    pub fn debt(&self) -> u128 {
        decode_u128_le(&self.debt_le)
    }

    #[inline]
    pub fn borrow_lend_interests_accrued(&self) -> u128 {
        decode_u128_le(&self.borrow_lend_interests_accrued_le)
    }
}

/// Decodes a 16-byte little-endian array into a native `u128`.
#[inline]
pub fn decode_u128_le(bytes: &[u8; 16]) -> u128 {
    u128::from_le_bytes(*bytes)
}

/// Encodes a native `u128` into a 16-byte little-endian array.
#[inline]
pub fn encode_u128_le(val: u128) -> [u8; 16] {
    val.to_le_bytes()
}

/// Overflow-safe ceiling integer division `ceil(num / denom)` matching Jupiter Perps' `divCeil`.
#[inline]
pub fn div_ceil_u128(num: u128, denom: u128) -> Result<u128> {
    require!(denom > 0, ViseError::MathOverflow);
    if num == 0 {
        return Ok(0);
    }
    Ok(((num - 1) / denom) + 1)
}

#[inline]
fn read_u64_le(data: &[u8], offset: usize) -> u64 {
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&data[offset..offset + 8]);
    u64::from_le_bytes(buf)
}

#[inline]
fn read_i64_le(data: &[u8], offset: usize) -> i64 {
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&data[offset..offset + 8]);
    i64::from_le_bytes(buf)
}

#[inline]
fn read_bytes16(data: &[u8], offset: usize) -> [u8; 16] {
    let mut buf = [0u8; 16];
    buf.copy_from_slice(&data[offset..offset + 16]);
    buf
}

#[inline]
fn read_pubkey(data: &[u8], offset: usize) -> Pubkey {
    let mut buf = [0u8; 32];
    buf.copy_from_slice(&data[offset..offset + 32]);
    Pubkey::new_from_array(buf)
}

/// Enforces canonical program ownership according to `adapter_version` and parses Custody bytes.
pub fn read_and_validate_custody(
    custody_info: &AccountInfo,
    adapter_version: u8,
) -> Result<CustodyRateSnapshot> {
    let expected_owner = match adapter_version {
        ADAPTER_JUPITER_MAINNET => JUPITER_PERPETUALS_PROGRAM_ID,
        ADAPTER_DEVNET_MIRROR => VISE_CUSTODY_MIRROR_PROGRAM_ID,
        _ => return err!(ViseError::UnsupportedAdapterVersion),
    };

    require_keys_eq!(
        *custody_info.owner,
        expected_owner,
        ViseError::InvalidCustodyOwner
    );

    let data = custody_info.try_borrow_data()?;
    parse_custody_bytes(&data)
}

/// Validates discriminator, byte length, jump-rate curve invariants, and `hourlyFundingDbps == 0`,
/// returning an alignment-safe [`CustodyRateSnapshot`].
pub fn parse_custody_bytes(data: &[u8]) -> Result<CustodyRateSnapshot> {
    require!(
        data.len() >= CUSTODY_SERIALIZED_LEN,
        ViseError::InvalidCustodyDataLen
    );
    require!(
        data[OFFSET_DISCRIMINATOR..OFFSET_DISCRIMINATOR + 8] == CUSTODY_DISCRIMINATOR,
        ViseError::InvalidCustodyDiscriminator
    );

    let hourly_funding_dbps = read_u64_le(data, OFFSET_HOURLY_FUNDING_DBPS);
    // Addendum A2: Jump-rate path is primary; verify hourlyFundingDbps == 0 and guard if non-zero.
    require!(
        hourly_funding_dbps == 0,
        ViseError::UnsupportedLinearFundingMode
    );

    let last_update = read_i64_le(data, OFFSET_LAST_UPDATE);
    require!(last_update >= 0, ViseError::InvalidCustodyTimestamp);

    let min_rate_bps = read_u64_le(data, OFFSET_JUMP_MIN_RATE_BPS);
    let max_rate_bps = read_u64_le(data, OFFSET_JUMP_MAX_RATE_BPS);
    let target_rate_bps = read_u64_le(data, OFFSET_JUMP_TARGET_RATE_BPS);
    let target_utilization_rate = read_u64_le(data, OFFSET_JUMP_TARGET_UTILIZATION_RATE);

    require!(
        min_rate_bps <= target_rate_bps
            && target_rate_bps <= max_rate_bps
            && (target_utilization_rate as u128) <= RATE_POWER,
        ViseError::InvalidJumpRateParams
    );

    Ok(CustodyRateSnapshot {
        pool: read_pubkey(data, OFFSET_POOL),
        mint: read_pubkey(data, OFFSET_MINT),
        assets_owned: read_u64_le(data, OFFSET_ASSETS_OWNED),
        assets_locked: read_u64_le(data, OFFSET_ASSETS_LOCKED),
        cumulative_interest_rate_le: read_bytes16(data, OFFSET_CUMULATIVE_INTEREST_RATE),
        last_update,
        hourly_funding_dbps,
        min_rate_bps,
        max_rate_bps,
        target_rate_bps,
        target_utilization_rate,
        debt_le: read_bytes16(data, OFFSET_DEBT),
        borrow_lend_interests_accrued_le: read_bytes16(
            data,
            OFFSET_BORROW_LEND_INTERESTS_ACCRUED,
        ),
    })
}

/// Computes Jupiter Perps' instantaneous hourly borrow rate (scaled by `RATE_POWER = 10^9`)
/// along the Custody's piecewise-linear jump-rate curve, incorporating active borrow-lend `debt`.
pub fn compute_hourly_borrow_rate(snapshot: &CustodyRateSnapshot) -> Result<u128> {
    require!(
        snapshot.hourly_funding_dbps == 0,
        ViseError::UnsupportedLinearFundingMode
    );

    let net_debt_raw = snapshot
        .debt()
        .saturating_sub(snapshot.borrow_lend_interests_accrued());
    let debt_tokens = div_ceil_u128(net_debt_raw, DEBT_POWER)?;

    let owned = (snapshot.assets_owned as u128)
        .checked_add(debt_tokens)
        .ok_or(ViseError::MathOverflow)?;
    let locked = (snapshot.assets_locked as u128)
        .checked_add(debt_tokens)
        .ok_or(ViseError::MathOverflow)?;

    let utilization_rate = if owned > 0 && locked > 0 {
        locked
            .checked_mul(RATE_POWER)
            .ok_or(ViseError::MathOverflow)?
            / owned
    } else {
        0
    };

    let min_bps = snapshot.min_rate_bps as u128;
    let max_bps = snapshot.max_rate_bps as u128;
    let target_bps = snapshot.target_rate_bps as u128;
    let target_util = snapshot.target_utilization_rate as u128;

    let yearly_rate = if utilization_rate <= target_util {
        let slope_bps = if target_util == 0 {
            0
        } else {
            let rate_span = target_bps
                .checked_sub(min_bps)
                .ok_or(ViseError::InvalidJumpRateParams)?;
            let num = rate_span
                .checked_mul(utilization_rate)
                .ok_or(ViseError::MathOverflow)?;
            div_ceil_u128(num, target_util)?
        };
        slope_bps
            .checked_add(min_bps)
            .ok_or(ViseError::MathOverflow)?
            .checked_mul(RATE_POWER)
            .ok_or(ViseError::MathOverflow)?
            / BPS_POWER
    } else {
        let rate_diff = max_bps.saturating_sub(target_bps);
        let util_diff = utilization_rate.saturating_sub(target_util);
        let denom = RATE_POWER
            .checked_sub(target_util)
            .ok_or(ViseError::InvalidJumpRateParams)?;
        require!(denom > 0, ViseError::InvalidJumpRateParams);

        let num = rate_diff
            .checked_mul(util_diff)
            .ok_or(ViseError::MathOverflow)?;
        let slope_bps = div_ceil_u128(num, denom)?;
        slope_bps
            .checked_add(target_bps)
            .ok_or(ViseError::MathOverflow)?
            .checked_mul(RATE_POWER)
            .ok_or(ViseError::MathOverflow)?
            / BPS_POWER
    };

    Ok(yearly_rate / HOURS_IN_YEAR)
}

/// Evaluates the cumulative interest rate at `target_ts`:
/// - If `snapshot.last_update <= target_ts`: extrapolates forward to `target_ts` along the
///   Custody's jump-rate curve using Jupiter's `divCeil(hourly_rate * dt, 3600)` rule (`drift_secs = 0`).
///   Note that matching Jupiter's `getCurrentFundingRate`, if `snapshot.assets_owned == 0`,
///   no funding accrues over the interval.
/// - If `snapshot.last_update > target_ts`: never rewinds the accumulator; returns the observed
///   `cumulative_interest_rate` and records `drift_secs = (last_update - target_ts) as u64`.
pub fn extrapolate_to_timestamp(
    snapshot: &CustodyRateSnapshot,
    target_ts: i64,
) -> Result<(u128, u64)> {
    let base_rate = snapshot.cumulative_interest_rate();

    if snapshot.last_update > target_ts {
        let drift_secs = (snapshot.last_update - target_ts)
            .try_into()
            .map_err(|_| error!(ViseError::MathOverflow))?;
        return Ok((base_rate, drift_secs));
    }

    if snapshot.last_update == target_ts || snapshot.assets_owned == 0 {
        return Ok((base_rate, 0));
    }

    let dt: u128 = (target_ts - snapshot.last_update)
        .try_into()
        .map_err(|_| error!(ViseError::MathOverflow))?;
    let hourly_rate = compute_hourly_borrow_rate(snapshot)?;
    let numer = hourly_rate
        .checked_mul(dt)
        .ok_or(ViseError::MathOverflow)?;
    let delta = div_ceil_u128(numer, SECS_PER_HOUR)?;
    let extrapolated = base_rate
        .checked_add(delta)
        .ok_or(ViseError::MathOverflow)?;

    Ok((extrapolated, 0))
}

/// Computes uncapped realized borrow cost in micro-USDC (`10^-6` USDC) for `notional_micro_usdc`
/// using Jupiter Perps' exact ceiling division `divCeil(delta_rate * notional_micro_usdc, RATE_POWER)`.
pub fn compute_uncapped_borrow_cost_u128(
    opening_rate: u128,
    closing_rate: u128,
    notional_micro_usdc: u64,
) -> Result<u128> {
    require!(
        closing_rate >= opening_rate,
        ViseError::AccumulatorRegression
    );
    let delta_rate = closing_rate - opening_rate;
    let prod = delta_rate
        .checked_mul(notional_micro_usdc as u128)
        .ok_or(ViseError::MathOverflow)?;
    div_ceil_u128(prod, RATE_POWER)
}

/// Computes settled `(payout_long, payout_short)` in micro-USDC satisfying exact zero-sum
/// conservation `payout_long + payout_short == r_max` across every possible rate outcome.
pub fn compute_settled_payouts(
    opening_rate: u128,
    closing_rate: u128,
    notional_micro_usdc: u64,
    r_max: u64,
) -> Result<(u64, u64)> {
    let uncapped = compute_uncapped_borrow_cost_u128(opening_rate, closing_rate, notional_micro_usdc)?;
    let payout_long = uncapped.min(r_max as u128) as u64;
    let payout_short = r_max
        .checked_sub(payout_long)
        .ok_or(ViseError::MathOverflow)?;
    Ok((payout_long, payout_short))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOL_MAINNET_BYTES: &[u8] =
        include_bytes!("../../../../data/fixtures/sol_custody_mainnet.bin");
    const USDC_MAINNET_BYTES: &[u8] =
        include_bytes!("../../../../data/fixtures/usdc_custody_mainnet.bin");

    #[test]
    fn parses_live_mainnet_sol_and_usdc_custody_fixtures() {
        assert_eq!(SOL_MAINNET_BYTES.len(), CUSTODY_STANDARD_ALLOC_LEN);
        assert_eq!(USDC_MAINNET_BYTES.len(), CUSTODY_STANDARD_ALLOC_LEN);

        let sol = parse_custody_bytes(SOL_MAINNET_BYTES).expect("valid SOL Custody");
        assert_eq!(
            sol.pool,
            pubkey!("5BUwFW4nRbftYTDMbgxykoFWqWHPzahFSNAaaaJtVKsq")
        );
        assert_eq!(
            sol.mint,
            pubkey!("So11111111111111111111111111111111111111112")
        );
        assert_eq!(sol.assets_owned, 4_693_572_352_697_198);
        assert_eq!(sol.assets_locked, 461_593_959_662_319);
        assert_eq!(sol.cumulative_interest_rate(), 1_088_424_140);
        assert_eq!(sol.last_update, 1_796_135_311);
        assert_eq!(sol.hourly_funding_dbps, 0);
        assert_eq!(sol.min_rate_bps, 1_000);
        assert_eq!(sol.max_rate_bps, 15_000);
        assert_eq!(sol.target_rate_bps, 3_500);
        assert_eq!(sol.target_utilization_rate, 800_000_000);
        assert_eq!(sol.debt(), 0);
        assert_eq!(sol.borrow_lend_interests_accrued(), 0);

        let usdc = parse_custody_bytes(USDC_MAINNET_BYTES).expect("valid USDC Custody");
        assert_eq!(
            usdc.pool,
            pubkey!("5BUwFW4nRbftYTDMbgxykoFWqWHPzahFSNAaaaJtVKsq")
        );
        assert_eq!(
            usdc.mint,
            pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v")
        );
        assert_eq!(usdc.assets_owned, 93_578_508_594_774);
        assert_eq!(usdc.assets_locked, 13_388_518_086_565);
        assert_eq!(usdc.cumulative_interest_rate(), 255_537_858);
        assert_eq!(usdc.last_update, 1_796_135_316);
        assert_eq!(usdc.hourly_funding_dbps, 0);
        assert_eq!(usdc.min_rate_bps, 0);
        assert_eq!(usdc.max_rate_bps, 1_500);
        assert_eq!(usdc.target_rate_bps, 850);
        assert_eq!(usdc.target_utilization_rate, 900_000_000);
        assert_eq!(usdc.debt(), 101_890_096_810_536_454_924_007);
        assert_eq!(usdc.borrow_lend_interests_accrued(), 146_765_927_330_972_521);
    }

    #[test]
    fn reconciles_live_mainnet_single_step_custody_transitions_with_zero_error() {
        // Verified against 3 consecutive live mainnet SOL Custody updates:
        // Transition 1: dt=5s (1796135780 -> 1796135785), actual cumRate 1088426126 -> 1088426147
        let mut s1 = parse_custody_bytes(SOL_MAINNET_BYTES).unwrap();
        s1.assets_owned = 4_693_599_431_650_350;
        s1.assets_locked = 451_991_567_629_103;
        s1.cumulative_interest_rate_le = encode_u128_le(1_088_426_126);
        s1.last_update = 1_796_135_780;
        let (pred1, drift1) = extrapolate_to_timestamp(&s1, 1_796_135_785).unwrap();
        assert_eq!(drift1, 0);
        assert_eq!(pred1, 1_088_426_147);

        // Transition 2: dt=4s (1796135785 -> 1796135789), actual cumRate 1088426147 -> 1088426164
        let mut s2 = s1;
        s2.assets_owned = 4_693_599_931_650_350;
        s2.cumulative_interest_rate_le = encode_u128_le(1_088_426_147);
        s2.last_update = 1_796_135_785;
        let (pred2, drift2) = extrapolate_to_timestamp(&s2, 1_796_135_789).unwrap();
        assert_eq!(drift2, 0);
        assert_eq!(pred2, 1_088_426_164);

        // Transition 3: dt=3s (1796135789 -> 1796135792), actual cumRate 1088426164 -> 1088426177
        let mut s3 = s2;
        s3.assets_owned = 4_693_599_880_666_477;
        s3.assets_locked = 452_061_550_550_618;
        s3.cumulative_interest_rate_le = encode_u128_le(1_088_426_164);
        s3.last_update = 1_796_135_789;
        let (pred3, drift3) = extrapolate_to_timestamp(&s3, 1_796_135_792).unwrap();
        assert_eq!(drift3, 0);
        assert_eq!(pred3, 1_088_426_177);
    }

    #[test]
    fn reconciles_real_mainnet_position_paid_funding_fees_to_zero_micro_usdc() {
        // Real mainnet tx 5DLYRhJxh6ShrBrgP2wU7sTzc7EaiobCp82iyFptzxJgi14Y4FEzUJfUWNwoTt2pUc8b4D7uAU7V2LNtsqJACNAW
        // Position GtEbykrwLsDYhCGGdC6DUSjfYZdRPcAUMAoH3VYvRQVh:
        // preSizeUsd = 27_724_215_589, delta_cum_rate = 125 (30s interval), actual fundingFeeUsd = 3466 uUSDC
        let fee_30s =
            compute_uncapped_borrow_cost_u128(1_088_428_883, 1_088_429_008, 27_724_215_589)
                .unwrap();
        assert_eq!(fee_30s, 3_466);

        // Real mainnet tx 4DjwZQgoWRisPqRNDVke217AZqRLk8rHBMPqv4KGFtcMGMeZBxrgpf4Yx3nkeZ1CSoC6rikChtBAbvGqkGEvV8EA
        // preSizeUsd = 27_724_215_589, delta_cum_rate = 3810 (900s interval), actual fundingFeeUsd = 105_630 uUSDC
        let fee_900s =
            compute_uncapped_borrow_cost_u128(1_088_425_073, 1_088_428_883, 27_724_215_589)
                .unwrap();
        assert_eq!(fee_900s, 105_630);
    }

    #[test]
    fn handles_kink_above_target_utilization_and_late_settlement_drift() {
        let mut s = parse_custody_bytes(SOL_MAINNET_BYTES).unwrap();
        // Force 90% utilization (> 80% target_utilization_rate):
        // target=3500 bps, max=15000 bps -> halfway between 80% and 100% => 3500 + 5750 = 9250 bps (92.5% APR)
        s.assets_owned = 1_000_000_000;
        s.assets_locked = 900_000_000;
        let hr = compute_hourly_borrow_rate(&s).unwrap();
        // yearly_rate = 9250 * 1e9 / 10000 = 925_000_000; hourly = floor(925_000_000 / 8760) = 105_593
        assert_eq!(hr, 105_593);

        // Late settlement: last_update is 12 seconds AFTER target_ts -> no rewind, records drift_secs = 12
        let target_ts = s.last_update - 12;
        let (rate, drift) = extrapolate_to_timestamp(&s, target_ts).unwrap();
        assert_eq!(rate, s.cumulative_interest_rate());
        assert_eq!(drift, 12);
    }

    #[test]
    fn guards_nonzero_hourly_funding_dbps_and_bad_discriminator_or_len() {
        let mut bad_linear = SOL_MAINNET_BYTES.to_vec();
        bad_linear[OFFSET_HOURLY_FUNDING_DBPS..OFFSET_HOURLY_FUNDING_DBPS + 8]
            .copy_from_slice(&10u64.to_le_bytes());
        assert!(parse_custody_bytes(&bad_linear).is_err());

        let mut bad_disc = SOL_MAINNET_BYTES.to_vec();
        bad_disc[0] ^= 0xff;
        assert!(parse_custody_bytes(&bad_disc).is_err());

        let truncated = &SOL_MAINNET_BYTES[..CUSTODY_SERIALIZED_LEN - 1];
        assert!(parse_custody_bytes(truncated).is_err());
    }

    #[test]
    fn enforces_owner_check_per_adapter_version() {
        let mut data = SOL_MAINNET_BYTES.to_vec();
        let key = Pubkey::new_unique();
        let wrong_owner = Pubkey::new_unique();
        let mut lamports = 1_000_000u64;

        let wrong_info = AccountInfo::new(
            &key,
            false,
            false,
            &mut lamports,
            &mut data,
            &wrong_owner,
            false,
            0,
        );
        assert!(read_and_validate_custody(&wrong_info, ADAPTER_JUPITER_MAINNET).is_err());
        assert!(read_and_validate_custody(&wrong_info, ADAPTER_DEVNET_MIRROR).is_err());

        let mut data_m = SOL_MAINNET_BYTES.to_vec();
        let mut lamports_m = 1_000_000u64;
        let jup_owner = JUPITER_PERPETUALS_PROGRAM_ID;
        let ok_mainnet = AccountInfo::new(
            &key,
            false,
            false,
            &mut lamports_m,
            &mut data_m,
            &jup_owner,
            false,
            0,
        );
        assert!(read_and_validate_custody(&ok_mainnet, ADAPTER_JUPITER_MAINNET).is_ok());
        assert!(read_and_validate_custody(&ok_mainnet, ADAPTER_DEVNET_MIRROR).is_err());

        let mut data_d = USDC_MAINNET_BYTES.to_vec();
        let mut lamports_d = 1_000_000u64;
        let mirror_owner = VISE_CUSTODY_MIRROR_PROGRAM_ID;
        let ok_mirror = AccountInfo::new(
            &key,
            false,
            false,
            &mut lamports_d,
            &mut data_d,
            &mirror_owner,
            false,
            0,
        );
        assert!(read_and_validate_custody(&ok_mirror, ADAPTER_DEVNET_MIRROR).is_ok());
        assert!(read_and_validate_custody(&ok_mirror, ADAPTER_JUPITER_MAINNET).is_err());
    }

    #[test]
    fn zero_sum_settled_payouts_across_all_regimes() {
        let r_max = 1_500_000u64; // $1.50 on $100 notional (150 bps)
        let notional = 100_000_000u64; // $100.00

        // Zero accrual
        let (l0, s0) = compute_settled_payouts(1_000_000, 1_000_000, notional, r_max).unwrap();
        assert_eq!((l0, s0), (0, r_max));

        // Worked example: 1.00% realized (delta_rate = 10_000_000 -> $1.00 = 1_000_000 uUSDC)
        let (l1, s1) =
            compute_settled_payouts(1_000_000, 11_000_000, notional, r_max).unwrap();
        assert_eq!((l1, s1), (1_000_000, 500_000));
        assert_eq!(l1 + s1, r_max);

        // Cap-breaching tail event: 2.00% realized -> clamps cleanly to r_max
        let (l2, s2) =
            compute_settled_payouts(1_000_000, 21_000_000, notional, r_max).unwrap();
        assert_eq!((l2, s2), (r_max, 0));
        assert_eq!(l2 + s2, r_max);

        // Huge u64-exceeding uncapped spike still clamps cleanly to r_max without overflow
        let (l3, s3) =
            compute_settled_payouts(0, 1_000_000_000_000_000_000_000, notional, r_max).unwrap();
        assert_eq!((l3, s3), (r_max, 0));
    }
}
