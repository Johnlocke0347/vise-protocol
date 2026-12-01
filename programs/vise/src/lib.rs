use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, Transfer as SystemTransfer};
use anchor_spl::token::{self, Mint as SplMint, Token, TokenAccount as SplTokenAccount, Transfer as SplTransfer};
use anchor_spl::token_2022::{self, Burn as Token2022Burn, MintTo as Token2022MintTo, Token2022};
use anchor_spl::token_interface::{Mint as InterfaceMint, TokenAccount as InterfaceTokenAccount};

pub mod adapters;
pub mod errors;
pub mod state;

use adapters::jupiter::{
    compute_settled_payouts, extrapolate_to_timestamp, read_and_validate_custody,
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
