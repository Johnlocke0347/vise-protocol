use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, Transfer as SystemTransfer};
use anchor_spl::token::{self, Mint as SplMint, Token, TokenAccount as SplTokenAccount, Transfer as SplTransfer};
use anchor_spl::token_2022::{
    self, Burn as Token2022Burn, MintTo as Token2022MintTo, Token2022,
    TransferChecked as Token2022TransferChecked,
};
use anchor_spl::token_interface::{Mint as InterfaceMint, TokenAccount as InterfaceTokenAccount};

pub mod adapters;
pub mod clob;
pub mod errors;
pub mod state;

use adapters::jupiter::{
    compute_settled_payouts, extrapolate_to_timestamp, read_and_validate_custody,
};
use clob::{
    execute_order_engine, OrderBook, OrderSlot, ASSET_LONG, ASSET_SHORT, ASSET_USDC, MAX_ORDERS,
};
use errors::ViseError;
use state::{
    compute_exact_r_max, compute_keeper_bounty_split, RateMarket, MARKET_STATUS_ACTIVE,
    MARKET_STATUS_SETTLED, MAX_EPOCH_SEED_SKEW_SECS, USDC_DECIMALS,
};

declare_id!("J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK");

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct InitializeMarketParams {
    pub epoch_start_seed: i64,
    pub epoch_duration_secs: i64,
    pub notional_per_contract: u64,
    pub cap_bps: u64,
    pub min_order_qty: u64,
    pub max_drift_secs: u64,
    pub keeper_bounty_lamports: u64,
    pub adapter_version: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct PlaceOrderParams {
    pub intent: u8,
    pub price: u64,
    pub qty: u64,
    pub ioc: bool,
    pub post_only: bool,
}

#[program]
pub mod vise {
    use super::*;

    /// Initializes a new `RateMarket` keyed by `(custody, epoch_start_seed)`, validates `R_max`
    /// exact micro-USDC divisibility, snapshots the extrapolated Custody cumulative interest rate
    /// at the live on-chain clock, creates the segregated SPL Token USDC `settlement_vault` and
    /// zero-decimal Token-2022 `long_mint` & `short_mint` (sole mint authority = `market` PDA,
    /// freeze authority = `None`), and escrows the SOL keeper bounty inside `market`.
    pub fn initialize_market(
        ctx: Context<InitializeMarket>,
        params: InitializeMarketParams,
    ) -> Result<()> {
        require!(
            params.epoch_duration_secs > 0
                && params.min_order_qty > 0
                && params.max_drift_secs > 0,
            ViseError::InvalidMarketParams
        );
        require!(
            ctx.accounts.usdc_mint.decimals == USDC_DECIMALS,
            ViseError::InvalidCollateralDecimals
        );

        let r_max = compute_exact_r_max(params.notional_per_contract, params.cap_bps)?;

        let clock = Clock::get()?;
        let now = clock.unix_timestamp;
        require!(
            now.abs_diff(params.epoch_start_seed) <= MAX_EPOCH_SEED_SKEW_SECS,
            ViseError::EpochSeedOutOfSync
        );

        let epoch_end = now
            .checked_add(params.epoch_duration_secs)
            .ok_or(ViseError::MathOverflow)?;

        // Validate Custody owner, discriminator, length, and jump-rate mode, then extrapolate to `now`.
        let custody_snapshot =
            read_and_validate_custody(&ctx.accounts.custody, params.adapter_version)?;
        let (opening_rate, _init_drift) = extrapolate_to_timestamp(&custody_snapshot, now)?;

        // Escrow SOL keeper bounty inside `market` PDA on top of rent-exempt balance.
        if params.keeper_bounty_lamports > 0 {
            system_program::transfer(
                CpiContext::new(
                    ctx.accounts.system_program.to_account_info(),
                    SystemTransfer {
                        from: ctx.accounts.creator.to_account_info(),
                        to: ctx.accounts.market.to_account_info(),
                    },
                ),
                params.keeper_bounty_lamports,
            )?;
        }

        let market_key = ctx.accounts.market.key();
        let (expected_order_book, _) =
            Pubkey::find_program_address(&[b"order_book", market_key.as_ref()], ctx.program_id);

        let mut market = ctx.accounts.market.load_init()?;
        market.creator = ctx.accounts.creator.key();
        market.custody = ctx.accounts.custody.key();
        market.usdc_mint = ctx.accounts.usdc_mint.key();
        market.settlement_vault = ctx.accounts.settlement_vault.key();
        market.long_mint = ctx.accounts.long_mint.key();
        market.short_mint = ctx.accounts.short_mint.key();
        market.order_book = expected_order_book;

        market.epoch_start_seed = params.epoch_start_seed;
        market.epoch_start = now;
        market.epoch_end = epoch_end;
        market.settled_at = 0;
        market.custody_last_update_at_init = custody_snapshot.last_update;
        market.custody_last_update_at_settle = 0;
        market.notional_per_contract = params.notional_per_contract;
        market.cap_bps = params.cap_bps;
        market.r_max = r_max;
        market.min_order_qty = params.min_order_qty;
        market.max_drift_secs = params.max_drift_secs;
        market.total_sets_outstanding = 0;
        market.remaining_long_supply = 0;
        market.remaining_short_supply = 0;
        market.payout_long = 0;
        market.payout_short = 0;
        market.keeper_bounty_lamports = params.keeper_bounty_lamports;
        market.keeper_bounty_paid = 0;
        market.creator_bounty_refunded = 0;
        market.settlement_drift_secs = 0;
        market.settlement_lag_secs = 0;

        market.set_opening_rate(opening_rate);
        market.set_closing_rate(0);

        market.status = MARKET_STATUS_ACTIVE;
        market.adapter_version = params.adapter_version;
        market.late_settled = 0;
        market.bump = ctx.bumps.market;
        market.order_book_initialized = 0;
        market._padding = [0u8; 3];

        Ok(())
    }

    /// Deposits exact `qty * r_max` micro-USDC into the segregated `settlement_vault` (SPL Token)
    /// and mints `qty` zero-decimal `Rate Long` and `qty` `Rate Short` tokens (Token-2022).
    pub fn mint_complete_set(ctx: Context<MintCompleteSet>, qty: u64) -> Result<()> {
        require!(qty > 0, ViseError::ZeroQuantity);

        let (r_max, custody_key, seed_bytes, bump) = {
            let mut market = ctx.accounts.market.load_mut()?;
            let now = Clock::get()?.unix_timestamp;
            require!(
                market.status == MARKET_STATUS_ACTIVE && now < market.epoch_end,
                ViseError::MarketExpiredOrSettled
            );

            market.total_sets_outstanding = market
                .total_sets_outstanding
                .checked_add(qty)
                .ok_or(ViseError::MathOverflow)?;
            market.remaining_long_supply = market
                .remaining_long_supply
                .checked_add(qty)
                .ok_or(ViseError::MathOverflow)?;
            market.remaining_short_supply = market
                .remaining_short_supply
                .checked_add(qty)
                .ok_or(ViseError::MathOverflow)?;

            (
                market.r_max,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        let deposit_usdc = qty
            .checked_mul(r_max)
            .ok_or(ViseError::MathOverflow)?;

        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                SplTransfer {
                    from: ctx.accounts.user_usdc.to_account_info(),
                    to: ctx.accounts.settlement_vault.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            deposit_usdc,
        )?;

        let signer_seeds: &[&[&[u8]]] =
            &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];

        token_2022::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022MintTo {
                    mint: ctx.accounts.long_mint.to_account_info(),
                    to: ctx.accounts.user_long.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                signer_seeds,
            ),
            qty,
        )?;

        token_2022::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022MintTo {
                    mint: ctx.accounts.short_mint.to_account_info(),
                    to: ctx.accounts.user_short.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                signer_seeds,
            ),
            qty,
        )?;

        Ok(())
    }

    /// Burns `qty` `Rate Long` and `qty` `Rate Short` tokens (Token-2022) prior to expiry and
    /// returns exact `qty * r_max` micro-USDC from `settlement_vault` (SPL Token).
    pub fn redeem_complete_set(ctx: Context<RedeemCompleteSet>, qty: u64) -> Result<()> {
        require!(qty > 0, ViseError::ZeroQuantity);

        let (r_max, custody_key, seed_bytes, bump) = {
            let mut market = ctx.accounts.market.load_mut()?;
            let now = Clock::get()?.unix_timestamp;
            require!(
                market.status == MARKET_STATUS_ACTIVE && now < market.epoch_end,
                ViseError::MarketExpiredOrSettled
            );

            market.total_sets_outstanding = market
                .total_sets_outstanding
                .checked_sub(qty)
                .ok_or(ViseError::MathOverflow)?;
            market.remaining_long_supply = market
                .remaining_long_supply
                .checked_sub(qty)
                .ok_or(ViseError::MathOverflow)?;
            market.remaining_short_supply = market
                .remaining_short_supply
                .checked_sub(qty)
                .ok_or(ViseError::MathOverflow)?;

            (
                market.r_max,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        token_2022::burn(
            CpiContext::new(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022Burn {
                    mint: ctx.accounts.long_mint.to_account_info(),
                    from: ctx.accounts.user_long.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            qty,
        )?;

        token_2022::burn(
            CpiContext::new(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022Burn {
                    mint: ctx.accounts.short_mint.to_account_info(),
                    from: ctx.accounts.user_short.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            qty,
        )?;

        let payout_usdc = qty
            .checked_mul(r_max)
            .ok_or(ViseError::MathOverflow)?;

        let signer_seeds: &[&[&[u8]]] =
            &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];

        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                SplTransfer {
                    from: ctx.accounts.settlement_vault.to_account_info(),
                    to: ctx.accounts.user_usdc.to_account_info(),
                    authority: ctx.accounts.market.to_account_info(),
                },
                signer_seeds,
            ),
            payout_usdc,
        )?;

        Ok(())
    }

    /// Permissionless settlement at or after `epoch_end`.
    /// - Extrapolates forward to `epoch_end` when `custody.last_update <= epoch_end` (`drift_secs = 0`).
    /// - Records exact `settlement_drift_secs = (custody.last_update - epoch_end)` without rewinding
    ///   when `custody.last_update > epoch_end`, setting `late_settled = 1` if above `max_drift_secs`.
    /// - Locks exact zero-sum `(payout_long, payout_short)` (`payout_long + payout_short == r_max`).
    /// - Distributes linearly decaying SOL keeper bounty (`100%` at `<= 30s`, `0%` at `>= 180s`,
    ///   remainder refunded to `creator`).
    pub fn settle(ctx: Context<Settle>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;

        let (keeper_share, creator_refund) = {
            let mut market = ctx.accounts.market.load_mut()?;
            require!(
                market.status == MARKET_STATUS_ACTIVE,
                ViseError::MarketAlreadySettled
            );
            require!(now >= market.epoch_end, ViseError::SettlementTooEarly);
            require_keys_eq!(
                ctx.accounts.custody.key(),
                market.custody,
                ViseError::MarketAccountMismatch
            );
            require_keys_eq!(
                ctx.accounts.creator.key(),
                market.creator,
                ViseError::MarketAccountMismatch
            );

            let snapshot =
                read_and_validate_custody(&ctx.accounts.custody, market.adapter_version)?;
            let (closing_rate, drift_secs) =
                extrapolate_to_timestamp(&snapshot, market.epoch_end)?;

            let opening_rate = market.opening_rate();
            let (payout_long, payout_short) = compute_settled_payouts(
                opening_rate,
                closing_rate,
                market.notional_per_contract,
                market.r_max,
            )?;

            let lag_secs: u64 = (now - market.epoch_end)
                .try_into()
                .map_err(|_| error!(ViseError::MathOverflow))?;
            let (keeper_share, creator_refund) =
                compute_keeper_bounty_split(market.keeper_bounty_lamports, drift_secs)?;

            market.status = MARKET_STATUS_SETTLED;
            market.settled_at = now;
            market.custody_last_update_at_settle = snapshot.last_update;
            market.set_closing_rate(closing_rate);
            market.payout_long = payout_long;
            market.payout_short = payout_short;
            market.settlement_drift_secs = drift_secs;
            market.settlement_lag_secs = lag_secs;
            market.late_settled = if drift_secs > market.max_drift_secs {
                1
            } else {
                0
            };
            market.keeper_bounty_paid = keeper_share;
            market.creator_bounty_refunded = creator_refund;

            (keeper_share, creator_refund)
        };

        let total_bounty_out = keeper_share
            .checked_add(creator_refund)
            .ok_or(ViseError::MathOverflow)?;

        if total_bounty_out > 0 {
            let market_info = ctx.accounts.market.to_account_info();
            let min_rent = Rent::get()?.minimum_balance(market_info.data_len());
            let current_lamports = market_info.lamports();
            let remaining_lamports = current_lamports
                .checked_sub(total_bounty_out)
                .ok_or(ViseError::InsufficientRentReserve)?;
            require!(
                remaining_lamports >= min_rent,
                ViseError::InsufficientRentReserve
            );

            **market_info.try_borrow_mut_lamports()? = remaining_lamports;

            if keeper_share > 0 {
                let settler_info = ctx.accounts.settler.to_account_info();
                let next_settler = settler_info
                    .lamports()
                    .checked_add(keeper_share)
                    .ok_or(ViseError::MathOverflow)?;
                **settler_info.try_borrow_mut_lamports()? = next_settler;
            }
            if creator_refund > 0 {
                let creator_info = ctx.accounts.creator.to_account_info();
                let next_creator = creator_info
                    .lamports()
                    .checked_add(creator_refund)
                    .ok_or(ViseError::MathOverflow)?;
                **creator_info.try_borrow_mut_lamports()? = next_creator;
            }
        }

        Ok(())
    }

    /// Post-settlement redemption of `Rate Long` tokens. Cleanly burns tokens even if `payout_long == 0`.
    pub fn redeem_long(ctx: Context<RedeemLong>, qty: u64) -> Result<()> {
        require!(qty > 0, ViseError::ZeroQuantity);

        let (payout_per_token, custody_key, seed_bytes, bump) = {
            let mut market = ctx.accounts.market.load_mut()?;
            require!(
                market.status == MARKET_STATUS_SETTLED,
                ViseError::MarketNotSettled
            );
            market.remaining_long_supply = market
                .remaining_long_supply
                .checked_sub(qty)
                .ok_or(ViseError::MathOverflow)?;
            (
                market.payout_long,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        token_2022::burn(
            CpiContext::new(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022Burn {
                    mint: ctx.accounts.long_mint.to_account_info(),
                    from: ctx.accounts.user_long.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            qty,
        )?;

        let total_payout = qty
            .checked_mul(payout_per_token)
            .ok_or(ViseError::MathOverflow)?;

        if total_payout > 0 {
            let signer_seeds: &[&[&[u8]]] =
                &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.settlement_vault.to_account_info(),
                        to: ctx.accounts.user_usdc.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                total_payout,
            )?;
        }

        Ok(())
    }

    /// Post-settlement redemption of `Rate Short` tokens. Cleanly burns tokens even if `payout_short == 0`.
    pub fn redeem_short(ctx: Context<RedeemShort>, qty: u64) -> Result<()> {
        require!(qty > 0, ViseError::ZeroQuantity);

        let (payout_per_token, custody_key, seed_bytes, bump) = {
            let mut market = ctx.accounts.market.load_mut()?;
            require!(
                market.status == MARKET_STATUS_SETTLED,
                ViseError::MarketNotSettled
            );
            market.remaining_short_supply = market
                .remaining_short_supply
                .checked_sub(qty)
                .ok_or(ViseError::MathOverflow)?;
            (
                market.payout_short,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        token_2022::burn(
            CpiContext::new(
                ctx.accounts.token_2022_program.to_account_info(),
                Token2022Burn {
                    mint: ctx.accounts.short_mint.to_account_info(),
                    from: ctx.accounts.user_short.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            qty,
        )?;

        let total_payout = qty
            .checked_mul(payout_per_token)
            .ok_or(ViseError::MathOverflow)?;

        if total_payout > 0 {
            let signer_seeds: &[&[&[u8]]] =
                &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.settlement_vault.to_account_info(),
                        to: ctx.accounts.user_usdc.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                total_payout,
            )?;
        }

        Ok(())
    }

    /// Initializes the bounded zero-copy inline `OrderBook` (`4,432`B < `10,240`B) and its three
    /// dedicated escrow vaults (`usdc_escrow_vault` SPL Token; `long_escrow_vault` &
    /// `short_escrow_vault` Token-2022), all under sole authority of the `market` PDA.
    pub fn initialize_order_book(ctx: Context<InitializeOrderBook>) -> Result<()> {
        let mut market = ctx.accounts.market.load_mut()?;
        require!(
            market.status == MARKET_STATUS_ACTIVE,
            ViseError::MarketExpiredOrSettled
        );
        require!(
            market.order_book_initialized == 0,
            ViseError::OrderBookAlreadyInitialized
        );
        require_keys_eq!(
            ctx.accounts.order_book.key(),
            market.order_book,
            ViseError::MarketAccountMismatch
        );
        market.order_book_initialized = 1;

        let mut book = ctx.accounts.order_book.load_init()?;
        book.market = ctx.accounts.market.key();
        book.usdc_escrow_vault = ctx.accounts.usdc_escrow_vault.key();
        book.long_escrow_vault = ctx.accounts.long_escrow_vault.key();
        book.short_escrow_vault = ctx.accounts.short_escrow_vault.key();
        book.next_order_id = 1;
        book.total_escrowed_usdc = 0;
        book.total_escrowed_long = 0;
        book.total_escrowed_short = 0;
        book.total_fills = 0;
        book.secondary_fills = 0;
        book.mint_match_fills = 0;
        book.merge_match_fills = 0;
        book.tape_head = 0;
        book.bump = ctx.bumps.order_book;
        book._padding = [0u8; 6];

        Ok(())
    }

    /// Submits a normalized limit/IOC/post-only order across any of the four intents
    /// (`BuyLong`, `SellLong`, `BuyShort`, `SellShort`), executing up to `MAX_FILLS_PER_TX = 8`
    /// maker-price fills across Secondary, Atomic Mint-Match, and Atomic Merge-Match engines,
    /// and resting any uncrossed non-IOC remainder in CLOB escrow.
    pub fn place_order(ctx: Context<PlaceOrder>, params: PlaceOrderParams) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let taker_key = ctx.accounts.taker.key();
        let market_key = ctx.accounts.market.key();

        let (plan, custody_key, seed_bytes, bump) = {
            let mut market = ctx.accounts.market.load_mut()?;
            require!(
                market.status == MARKET_STATUS_ACTIVE && now < market.epoch_end,
                ViseError::MarketExpiredOrSettled
            );
            require!(
                market.order_book_initialized == 1,
                ViseError::OrderBookNotInitialized
            );

            let mut book = ctx.accounts.order_book.load_mut()?;
            require_keys_eq!(book.market, market_key, ViseError::MarketAccountMismatch);

            let plan = execute_order_engine(
                &mut market,
                &mut book,
                taker_key,
                params.intent,
                params.price,
                params.qty,
                params.ioc,
                params.post_only,
                now,
            )?;

            (
                plan,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        let signer_seeds: &[&[&[u8]]] =
            &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];

        // 1. Taker inbound deposits & burns
        if plan.taker_usdc_to_escrow > 0 {
            token::transfer(
                CpiContext::new(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.taker_usdc.to_account_info(),
                        to: ctx.accounts.usdc_escrow_vault.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.taker_usdc_to_escrow,
            )?;
        }
        if plan.taker_usdc_to_settlement > 0 {
            token::transfer(
                CpiContext::new(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.taker_usdc.to_account_info(),
                        to: ctx.accounts.settlement_vault.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.taker_usdc_to_settlement,
            )?;
        }
        if plan.taker_long_to_escrow > 0 {
            token_2022::transfer_checked(
                CpiContext::new(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022TransferChecked {
                        from: ctx.accounts.taker_long.to_account_info(),
                        mint: ctx.accounts.long_mint.to_account_info(),
                        to: ctx.accounts.long_escrow_vault.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.taker_long_to_escrow,
                0,
            )?;
        }
        if plan.taker_short_to_escrow > 0 {
            token_2022::transfer_checked(
                CpiContext::new(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022TransferChecked {
                        from: ctx.accounts.taker_short.to_account_info(),
                        mint: ctx.accounts.short_mint.to_account_info(),
                        to: ctx.accounts.short_escrow_vault.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.taker_short_to_escrow,
                0,
            )?;
        }
        if plan.burn_long_from_taker > 0 {
            token_2022::burn(
                CpiContext::new(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022Burn {
                        mint: ctx.accounts.long_mint.to_account_info(),
                        from: ctx.accounts.taker_long.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.burn_long_from_taker,
            )?;
        }
        if plan.burn_short_from_taker > 0 {
            token_2022::burn(
                CpiContext::new(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022Burn {
                        mint: ctx.accounts.short_mint.to_account_info(),
                        from: ctx.accounts.taker_short.to_account_info(),
                        authority: ctx.accounts.taker.to_account_info(),
                    },
                ),
                plan.burn_short_from_taker,
            )?;
        }

        // 2. Internal vault-to-vault transfers & escrow burns (Mint-Match & Merge-Match)
        if plan.escrow_usdc_to_settlement > 0 {
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.usdc_escrow_vault.to_account_info(),
                        to: ctx.accounts.settlement_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.escrow_usdc_to_settlement,
            )?;
        }
        if plan.settlement_usdc_to_escrow > 0 {
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.settlement_vault.to_account_info(),
                        to: ctx.accounts.usdc_escrow_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.settlement_usdc_to_escrow,
            )?;
        }
        if plan.burn_long_from_escrow > 0 {
            token_2022::burn(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022Burn {
                        mint: ctx.accounts.long_mint.to_account_info(),
                        from: ctx.accounts.long_escrow_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.burn_long_from_escrow,
            )?;
        }
        if plan.burn_short_from_escrow > 0 {
            token_2022::burn(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022Burn {
                        mint: ctx.accounts.short_mint.to_account_info(),
                        from: ctx.accounts.short_escrow_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.burn_short_from_escrow,
            )?;
        }

        // 3. Atomic Mint-Match Token-2022 mints
        if plan.mint_long_to_taker > 0 {
            token_2022::mint_to(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022MintTo {
                        mint: ctx.accounts.long_mint.to_account_info(),
                        to: ctx.accounts.taker_long.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.mint_long_to_taker,
            )?;
        }
        if plan.mint_long_to_escrow > 0 {
            token_2022::mint_to(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022MintTo {
                        mint: ctx.accounts.long_mint.to_account_info(),
                        to: ctx.accounts.long_escrow_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.mint_long_to_escrow,
            )?;
        }
        if plan.mint_short_to_taker > 0 {
            token_2022::mint_to(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022MintTo {
                        mint: ctx.accounts.short_mint.to_account_info(),
                        to: ctx.accounts.taker_short.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.mint_short_to_taker,
            )?;
        }
        if plan.mint_short_to_escrow > 0 {
            token_2022::mint_to(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022MintTo {
                        mint: ctx.accounts.short_mint.to_account_info(),
                        to: ctx.accounts.short_escrow_vault.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.mint_short_to_escrow,
            )?;
        }

        // 4. Outbound payouts to Taker
        if plan.escrow_usdc_to_taker > 0 {
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.usdc_escrow_vault.to_account_info(),
                        to: ctx.accounts.taker_usdc.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.escrow_usdc_to_taker,
            )?;
        }
        if plan.settlement_usdc_to_taker > 0 {
            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    SplTransfer {
                        from: ctx.accounts.settlement_vault.to_account_info(),
                        to: ctx.accounts.taker_usdc.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.settlement_usdc_to_taker,
            )?;
        }
        if plan.escrow_long_to_taker > 0 {
            token_2022::transfer_checked(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022TransferChecked {
                        from: ctx.accounts.long_escrow_vault.to_account_info(),
                        mint: ctx.accounts.long_mint.to_account_info(),
                        to: ctx.accounts.taker_long.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.escrow_long_to_taker,
                0,
            )?;
        }
        if plan.escrow_short_to_taker > 0 {
            token_2022::transfer_checked(
                CpiContext::new_with_signer(
                    ctx.accounts.token_2022_program.to_account_info(),
                    Token2022TransferChecked {
                        from: ctx.accounts.short_escrow_vault.to_account_info(),
                        mint: ctx.accounts.short_mint.to_account_info(),
                        to: ctx.accounts.taker_short.to_account_info(),
                        authority: ctx.accounts.market.to_account_info(),
                    },
                    signer_seeds,
                ),
                plan.escrow_short_to_taker,
                0,
            )?;
        }

        Ok(())
    }

    /// Cancels a resting order by `order_id` and refunds its exact remaining escrowed USDC or strip
    /// tokens. Permanently unlocked both BEFORE and AFTER market settlement so maker funds can
    /// never be trapped after expiry, and immediately evicts zero-balance zero-order ledger slots.
    pub fn cancel_order(ctx: Context<CancelOrder>, order_id: u64) -> Result<()> {
        let owner_key = ctx.accounts.owner.key();
        let market_key = ctx.accounts.market.key();

        let (escrow_asset, refund_amount, custody_key, seed_bytes, bump) = {
            let market = ctx.accounts.market.load()?;
            require!(
                market.status == MARKET_STATUS_ACTIVE || market.status == MARKET_STATUS_SETTLED,
                ViseError::MarketExpiredOrSettled
            );
            require!(
                market.order_book_initialized == 1,
                ViseError::OrderBookNotInitialized
            );

            let mut book = ctx.accounts.order_book.load_mut()?;
            require_keys_eq!(book.market, market_key, ViseError::MarketAccountMismatch);

            let mut found_idx: Option<usize> = None;
            for i in 0..MAX_ORDERS {
                if book.orders[i].active == 1 && book.orders[i].order_id == order_id {
                    found_idx = Some(i);
                    break;
                }
            }
            let o_idx = found_idx.ok_or(ViseError::OrderNotFound)?;
            require_keys_eq!(
                book.orders[o_idx].owner,
                owner_key,
                ViseError::UnauthorizedOrderCancel
            );

            let escrow_asset = book.orders[o_idx].escrow_asset;
            let refund_amount = book.orders[o_idx].escrowed_amount;

            match escrow_asset {
                ASSET_USDC => {
                    book.total_escrowed_usdc = book
                        .total_escrowed_usdc
                        .checked_sub(refund_amount)
                        .ok_or(ViseError::MathOverflow)?;
                }
                ASSET_LONG => {
                    book.total_escrowed_long = book
                        .total_escrowed_long
                        .checked_sub(refund_amount)
                        .ok_or(ViseError::MathOverflow)?;
                }
                ASSET_SHORT => {
                    book.total_escrowed_short = book
                        .total_escrowed_short
                        .checked_sub(refund_amount)
                        .ok_or(ViseError::MathOverflow)?;
                }
                _ => return err!(ViseError::InvalidOrderIntent),
            }

            book.orders[o_idx] = OrderSlot {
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

            let l_idx = book
                .find_ledger_index(&owner_key)
                .ok_or(ViseError::LedgerEntryNotFound)?;
            book.ledger[l_idx].active_order_count = book.ledger[l_idx]
                .active_order_count
                .checked_sub(1)
                .ok_or(ViseError::MathOverflow)?;
            book.maybe_evict_ledger(l_idx);

            (
                escrow_asset,
                refund_amount,
                market.custody,
                market.epoch_start_seed.to_le_bytes(),
                market.bump,
            )
        };

        if refund_amount > 0 {
            let signer_seeds: &[&[&[u8]]] =
                &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];
            match escrow_asset {
                ASSET_USDC => {
                    token::transfer(
                        CpiContext::new_with_signer(
                            ctx.accounts.token_program.to_account_info(),
                            SplTransfer {
                                from: ctx.accounts.usdc_escrow_vault.to_account_info(),
                                to: ctx.accounts.owner_usdc.to_account_info(),
                                authority: ctx.accounts.market.to_account_info(),
                            },
                            signer_seeds,
                        ),
                        refund_amount,
                    )?;
                }
                ASSET_LONG => {
                    token_2022::transfer_checked(
                        CpiContext::new_with_signer(
                            ctx.accounts.token_2022_program.to_account_info(),
                            Token2022TransferChecked {
                                from: ctx.accounts.long_escrow_vault.to_account_info(),
                                mint: ctx.accounts.long_mint.to_account_info(),
                                to: ctx.accounts.owner_long.to_account_info(),
                                authority: ctx.accounts.market.to_account_info(),
                            },
                            signer_seeds,
                        ),
                        refund_amount,
                        0,
                    )?;
                }
                ASSET_SHORT => {
                    token_2022::transfer_checked(
                        CpiContext::new_with_signer(
                            ctx.accounts.token_2022_program.to_account_info(),
                            Token2022TransferChecked {
                                from: ctx.accounts.short_escrow_vault.to_account_info(),
                                mint: ctx.accounts.short_mint.to_account_info(),
                                to: ctx.accounts.owner_short.to_account_info(),
                                authority: ctx.accounts.market.to_account_info(),
                            },
                            signer_seeds,
                        ),
                        refund_amount,
                        0,
                    )?;
                }
                _ => return err!(ViseError::InvalidOrderIntent),
            }
        }

        Ok(())
    }

    /// Maker-signed sweep of all accumulated USDC, `Rate Long`, and `Rate Short` proceeds in the
    /// embedded claim ledger, evicting the ledger slot if `active_order_count == 0`.
    /// Permanently unlocked both before and after market settlement.
    pub fn claim_proceeds(ctx: Context<ClaimProceeds>) -> Result<()> {
        sweep_maker_ledger(
            ctx.accounts.owner.key(),
            &ctx.accounts.market,
            &ctx.accounts.order_book,
            &ctx.accounts.long_mint,
            &ctx.accounts.short_mint,
            &ctx.accounts.usdc_escrow_vault,
            &ctx.accounts.long_escrow_vault,
            &ctx.accounts.short_escrow_vault,
            &ctx.accounts.owner_usdc,
            &ctx.accounts.owner_long,
            &ctx.accounts.owner_short,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )
    }

    /// Permissionless sweep (`claim_for(owner)`, Addendum A5) of `owner`'s accumulated proceeds
    /// strictly into `owner`'s own verified token accounts, freeing squatted zero-order ledger slots.
    pub fn claim_for(ctx: Context<ClaimFor>) -> Result<()> {
        sweep_maker_ledger(
            ctx.accounts.owner.key(),
            &ctx.accounts.market,
            &ctx.accounts.order_book,
            &ctx.accounts.long_mint,
            &ctx.accounts.short_mint,
            &ctx.accounts.usdc_escrow_vault,
            &ctx.accounts.long_escrow_vault,
            &ctx.accounts.short_escrow_vault,
            &ctx.accounts.owner_usdc,
            &ctx.accounts.owner_long,
            &ctx.accounts.owner_short,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn sweep_maker_ledger<'info>(
    owner_key: Pubkey,
    market_loader: &AccountLoader<'info, RateMarket>,
    order_book_loader: &AccountLoader<'info, OrderBook>,
    long_mint: &InterfaceAccount<'info, InterfaceMint>,
    short_mint: &InterfaceAccount<'info, InterfaceMint>,
    usdc_escrow_vault: &Account<'info, SplTokenAccount>,
    long_escrow_vault: &InterfaceAccount<'info, InterfaceTokenAccount>,
    short_escrow_vault: &InterfaceAccount<'info, InterfaceTokenAccount>,
    owner_usdc: &Account<'info, SplTokenAccount>,
    owner_long: &InterfaceAccount<'info, InterfaceTokenAccount>,
    owner_short: &InterfaceAccount<'info, InterfaceTokenAccount>,
    token_program: &Program<'info, Token>,
    token_2022_program: &Program<'info, Token2022>,
) -> Result<()> {
    let market_key = market_loader.key();

    let (u_amt, l_amt, s_amt, custody_key, seed_bytes, bump) = {
        let market = market_loader.load()?;
        require!(
            market.status == MARKET_STATUS_ACTIVE || market.status == MARKET_STATUS_SETTLED,
            ViseError::MarketExpiredOrSettled
        );
        require!(
            market.order_book_initialized == 1,
            ViseError::OrderBookNotInitialized
        );

        let mut book = order_book_loader.load_mut()?;
        require_keys_eq!(book.market, market_key, ViseError::MarketAccountMismatch);

        let l_idx = book
            .find_ledger_index(&owner_key)
            .ok_or(ViseError::LedgerEntryNotFound)?;

        let u_amt = book.ledger[l_idx].claimable_usdc;
        let l_amt = book.ledger[l_idx].claimable_long;
        let s_amt = book.ledger[l_idx].claimable_short;

        book.ledger[l_idx].claimable_usdc = 0;
        book.ledger[l_idx].claimable_long = 0;
        book.ledger[l_idx].claimable_short = 0;

        book.total_escrowed_usdc = book
            .total_escrowed_usdc
            .checked_sub(u_amt)
            .ok_or(ViseError::MathOverflow)?;
        book.total_escrowed_long = book
            .total_escrowed_long
            .checked_sub(l_amt)
            .ok_or(ViseError::MathOverflow)?;
        book.total_escrowed_short = book
            .total_escrowed_short
            .checked_sub(s_amt)
            .ok_or(ViseError::MathOverflow)?;

        book.maybe_evict_ledger(l_idx);

        (
            u_amt,
            l_amt,
            s_amt,
            market.custody,
            market.epoch_start_seed.to_le_bytes(),
            market.bump,
        )
    };

    let signer_seeds: &[&[&[u8]]] = &[&[b"market", custody_key.as_ref(), &seed_bytes, &[bump]]];

    if u_amt > 0 {
        token::transfer(
            CpiContext::new_with_signer(
                token_program.to_account_info(),
                SplTransfer {
                    from: usdc_escrow_vault.to_account_info(),
                    to: owner_usdc.to_account_info(),
                    authority: market_loader.to_account_info(),
                },
                signer_seeds,
            ),
            u_amt,
        )?;
    }
    if l_amt > 0 {
        token_2022::transfer_checked(
            CpiContext::new_with_signer(
                token_2022_program.to_account_info(),
                Token2022TransferChecked {
                    from: long_escrow_vault.to_account_info(),
                    mint: long_mint.to_account_info(),
                    to: owner_long.to_account_info(),
                    authority: market_loader.to_account_info(),
                },
                signer_seeds,
            ),
            l_amt,
            0,
        )?;
    }
    if s_amt > 0 {
        token_2022::transfer_checked(
            CpiContext::new_with_signer(
                token_2022_program.to_account_info(),
                Token2022TransferChecked {
                    from: short_escrow_vault.to_account_info(),
                    mint: short_mint.to_account_info(),
                    to: owner_short.to_account_info(),
                    authority: market_loader.to_account_info(),
                },
                signer_seeds,
            ),
            s_amt,
            0,
        )?;
    }

    Ok(())
}

#[derive(Accounts)]
#[instruction(params: InitializeMarketParams)]
pub struct InitializeMarket<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,

    /// CHECK: Verified via `read_and_validate_custody` against `params.adapter_version`.
    pub custody: UncheckedAccount<'info>,

    #[account(
        init,
        payer = creator,
        space = RateMarket::SPACE,
        seeds = [b"market", custody.key().as_ref(), &params.epoch_start_seed.to_le_bytes()],
        bump
    )]
    pub market: AccountLoader<'info, RateMarket>,

    pub usdc_mint: Box<Account<'info, SplMint>>,

    #[account(
        init,
        payer = creator,
        seeds = [b"settlement_vault", market.key().as_ref()],
        bump,
        token::mint = usdc_mint,
        token::authority = market,
        token::token_program = token_program
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        init,
        payer = creator,
        seeds = [b"long_mint", market.key().as_ref()],
        bump,
        mint::decimals = 0,
        mint::authority = market,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        init,
        payer = creator,
        seeds = [b"short_mint", market.key().as_ref()],
        bump,
        mint::decimals = 0,
        mint::authority = market,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct MintCompleteSet<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.settlement_vault @ ViseError::MarketAccountMismatch
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = user
    )]
    pub user_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct RedeemCompleteSet<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.settlement_vault @ ViseError::MarketAccountMismatch
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = user
    )]
    pub user_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct Settle<'info> {
    #[account(mut)]
    pub settler: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    /// CHECK: Verified against `market.custody` and `read_and_validate_custody`.
    pub custody: UncheckedAccount<'info>,

    /// CHECK: Verified against `market.creator`; receives decayed keeper bounty refund.
    #[account(mut)]
    pub creator: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct RedeemLong<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.settlement_vault @ ViseError::MarketAccountMismatch
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = user
    )]
    pub user_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct RedeemShort<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.settlement_vault @ ViseError::MarketAccountMismatch
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = user
    )]
    pub user_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = user,
        token::token_program = token_2022_program
    )]
    pub user_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct InitializeOrderBook<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        init,
        payer = payer,
        space = OrderBook::SPACE,
        seeds = [b"order_book", market.key().as_ref()],
        bump
    )]
    pub order_book: AccountLoader<'info, OrderBook>,

    #[account(address = market.load()?.usdc_mint @ ViseError::MarketAccountMismatch)]
    pub usdc_mint: Box<Account<'info, SplMint>>,

    #[account(
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        init,
        payer = payer,
        seeds = [b"usdc_escrow_vault", market.key().as_ref()],
        bump,
        token::mint = usdc_mint,
        token::authority = market,
        token::token_program = token_program
    )]
    pub usdc_escrow_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        init,
        payer = payer,
        seeds = [b"long_escrow_vault", market.key().as_ref()],
        bump,
        token::mint = long_mint,
        token::authority = market,
        token::token_program = token_2022_program
    )]
    pub long_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        init,
        payer = payer,
        seeds = [b"short_escrow_vault", market.key().as_ref()],
        bump,
        token::mint = short_mint,
        token::authority = market,
        token::token_program = token_2022_program
    )]
    pub short_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct PlaceOrder<'info> {
    #[account(mut)]
    pub taker: Signer<'info>,

    #[account(mut)]
    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.order_book @ ViseError::MarketAccountMismatch
    )]
    pub order_book: AccountLoader<'info, OrderBook>,

    #[account(
        mut,
        address = market.load()?.settlement_vault @ ViseError::MarketAccountMismatch
    )]
    pub settlement_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = order_book.load()?.usdc_escrow_vault @ ViseError::MarketAccountMismatch
    )]
    pub usdc_escrow_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.long_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub long_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.short_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub short_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = taker
    )]
    pub taker_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = taker,
        token::token_program = token_2022_program
    )]
    pub taker_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = taker,
        token::token_program = token_2022_program
    )]
    pub taker_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct CancelOrder<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,

    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.order_book @ ViseError::MarketAccountMismatch
    )]
    pub order_book: AccountLoader<'info, OrderBook>,

    #[account(
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = order_book.load()?.usdc_escrow_vault @ ViseError::MarketAccountMismatch
    )]
    pub usdc_escrow_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.long_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub long_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.short_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub short_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = owner
    )]
    pub owner_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct ClaimProceeds<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,

    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.order_book @ ViseError::MarketAccountMismatch
    )]
    pub order_book: AccountLoader<'info, OrderBook>,

    #[account(
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = order_book.load()?.usdc_escrow_vault @ ViseError::MarketAccountMismatch
    )]
    pub usdc_escrow_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.long_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub long_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.short_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub short_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = owner
    )]
    pub owner_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

#[derive(Accounts)]
pub struct ClaimFor<'info> {
    #[account(mut)]
    pub caller: Signer<'info>,

    /// CHECK: Verified via `owner_*` token account authority constraints (`token::authority = owner`).
    pub owner: UncheckedAccount<'info>,

    pub market: AccountLoader<'info, RateMarket>,

    #[account(
        mut,
        address = market.load()?.order_book @ ViseError::MarketAccountMismatch
    )]
    pub order_book: AccountLoader<'info, OrderBook>,

    #[account(
        address = market.load()?.long_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub long_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        address = market.load()?.short_mint @ ViseError::MarketAccountMismatch,
        mint::token_program = token_2022_program
    )]
    pub short_mint: Box<InterfaceAccount<'info, InterfaceMint>>,

    #[account(
        mut,
        address = order_book.load()?.usdc_escrow_vault @ ViseError::MarketAccountMismatch
    )]
    pub usdc_escrow_vault: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.long_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub long_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        address = order_book.load()?.short_escrow_vault @ ViseError::MarketAccountMismatch,
        token::token_program = token_2022_program
    )]
    pub short_escrow_vault: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = market.load()?.usdc_mint,
        token::authority = owner
    )]
    pub owner_usdc: Box<Account<'info, SplTokenAccount>>,

    #[account(
        mut,
        token::mint = long_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_long: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    #[account(
        mut,
        token::mint = short_mint,
        token::authority = owner,
        token::token_program = token_2022_program
    )]
    pub owner_short: Box<InterfaceAccount<'info, InterfaceTokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}
