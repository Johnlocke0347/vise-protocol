//! Isolated Devnet Custody Byte-Mirror Program (`vise-custody-mirror`).
//!
//! Stores a faithful 2000-byte replica of a mainnet Jupiter Perps `Custody` account on devnet
//! (preserving the exact `01b830515d833f91` Custody discriminator at bytes `0..8` and all field
//! offsets `0..1117`) while keeping the mirror updater `authority` pubkey in trailing reserved
//! bytes `1968..2000`. Mainnet `vise` markets (`adapter_version = 1`) never accept accounts owned
//! by this program; only markets explicitly initialized with `adapter_version = 2` on devnet read
//! from it.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::{program::invoke_signed, system_instruction};

declare_id!("GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6");

pub const MIRROR_ACCOUNT_LEN: usize = 2000;
pub const MIRROR_USABLE_CUSTODY_END: usize = 1968;
pub const OFFSET_MIRROR_AUTHORITY: usize = 1968;

pub const CUSTODY_DISCRIMINATOR: [u8; 8] = [0x01, 0xb8, 0x30, 0x51, 0x5d, 0x83, 0x3f, 0x91];
pub const OFFSET_ASSETS_OWNED: usize = 222;
pub const OFFSET_ASSETS_LOCKED: usize = 230;
pub const OFFSET_CUMULATIVE_INTEREST_RATE: usize = 262;
pub const OFFSET_LAST_UPDATE: usize = 278;

#[error_code]
pub enum MirrorError {
    #[msg("Unauthorized mirror authority")]
    Unauthorized,
    #[msg("Mirror write range out of bounds")]
    OutOfBounds,
    #[msg("Mirror account has invalid length or Custody discriminator")]
    InvalidMirrorState,
}

#[program]
pub mod vise_custody_mirror {
    use super::*;

    /// Allocates a 2000-byte PDA `[b"custody_mirror", authority, canonical_custody]` owned by
    /// `vise-custody-mirror`, writes the canonical `Custody` 8-byte discriminator at `0..8`,
    /// and records `authority` at `1968..2000`.
    pub fn initialize_mirror(
        ctx: Context<InitializeMirror>,
        canonical_custody: Pubkey,
    ) -> Result<()> {
        let authority_key = ctx.accounts.authority.key();
        let mirror_info = ctx.accounts.mirror.to_account_info();

        let rent = Rent::get()?;
        let lamports = rent.minimum_balance(MIRROR_ACCOUNT_LEN);
        let bump = ctx.bumps.mirror;
        let seeds: &[&[u8]] = &[
            b"custody_mirror",
            authority_key.as_ref(),
            canonical_custody.as_ref(),
            &[bump],
        ];

        invoke_signed(
            &system_instruction::create_account(
                &authority_key,
                mirror_info.key,
                lamports,
                MIRROR_ACCOUNT_LEN as u64,
                ctx.program_id,
            ),
            &[
                ctx.accounts.authority.to_account_info(),
                mirror_info.clone(),
                ctx.accounts.system_program.to_account_info(),
            ],
            &[seeds],
        )?;

        let mut data = mirror_info.try_borrow_mut_data()?;
        data[0..8].copy_from_slice(&CUSTODY_DISCRIMINATOR);
        data[OFFSET_MIRROR_AUTHORITY..MIRROR_ACCOUNT_LEN]
            .copy_from_slice(authority_key.as_ref());
        Ok(())
    }

    /// Uploads raw Custody bytes in packet-safe chunks (`offset + chunk.len() <= 1968`).
    /// Enforces `authority` match and ensures bytes `0..8` always retain `CUSTODY_DISCRIMINATOR`.
    pub fn write_custody_bytes(
        ctx: Context<ModifyMirror>,
        offset: u16,
        chunk: Vec<u8>,
    ) -> Result<()> {
        let mirror_info = ctx.accounts.mirror.to_account_info();
        require_keys_eq!(*mirror_info.owner, crate::ID, MirrorError::InvalidMirrorState);

        let mut data = mirror_info.try_borrow_mut_data()?;
        require!(
            data.len() == MIRROR_ACCOUNT_LEN,
            MirrorError::InvalidMirrorState
        );

        let stored_auth =
            Pubkey::new_from_array(data[OFFSET_MIRROR_AUTHORITY..MIRROR_ACCOUNT_LEN].try_into().unwrap());
        require_keys_eq!(
            stored_auth,
            ctx.accounts.authority.key(),
            MirrorError::Unauthorized
        );

        let start = offset as usize;
        let end = start
            .checked_add(chunk.len())
            .ok_or(MirrorError::OutOfBounds)?;
        require!(end <= MIRROR_USABLE_CUSTODY_END, MirrorError::OutOfBounds);

        data[start..end].copy_from_slice(&chunk);
        require!(
            data[0..8] == CUSTODY_DISCRIMINATOR,
            MirrorError::InvalidMirrorState
        );
        Ok(())
    }

    /// Lightweight update for live telemetry mirroring or demo settlement progression.
    pub fn update_rate_state(
        ctx: Context<ModifyMirror>,
        cumulative_interest_rate_le: [u8; 16],
        last_update: i64,
        assets_owned: u64,
        assets_locked: u64,
    ) -> Result<()> {
        let mirror_info = ctx.accounts.mirror.to_account_info();
        require_keys_eq!(*mirror_info.owner, crate::ID, MirrorError::InvalidMirrorState);

        let mut data = mirror_info.try_borrow_mut_data()?;
        require!(
            data.len() == MIRROR_ACCOUNT_LEN && data[0..8] == CUSTODY_DISCRIMINATOR,
            MirrorError::InvalidMirrorState
        );

        let stored_auth =
            Pubkey::new_from_array(data[OFFSET_MIRROR_AUTHORITY..MIRROR_ACCOUNT_LEN].try_into().unwrap());
        require_keys_eq!(
            stored_auth,
            ctx.accounts.authority.key(),
            MirrorError::Unauthorized
        );

        data[OFFSET_ASSETS_OWNED..OFFSET_ASSETS_OWNED + 8]
            .copy_from_slice(&assets_owned.to_le_bytes());
        data[OFFSET_ASSETS_LOCKED..OFFSET_ASSETS_LOCKED + 8]
            .copy_from_slice(&assets_locked.to_le_bytes());
        data[OFFSET_CUMULATIVE_INTEREST_RATE..OFFSET_CUMULATIVE_INTEREST_RATE + 16]
            .copy_from_slice(&cumulative_interest_rate_le);
        data[OFFSET_LAST_UPDATE..OFFSET_LAST_UPDATE + 8]
            .copy_from_slice(&last_update.to_le_bytes());
        Ok(())
    }
}

#[derive(Accounts)]
#[instruction(canonical_custody: Pubkey)]
pub struct InitializeMirror<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,
    /// CHECK: Created via invoke_signed with deterministic seeds in handler so bytes 0..8 hold Custody discriminator.
    #[account(
        mut,
        seeds = [b"custody_mirror", authority.key().as_ref(), canonical_custody.as_ref()],
        bump
    )]
    pub mirror: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ModifyMirror<'info> {
    pub authority: Signer<'info>,
    /// CHECK: Owner, length, Custody discriminator, and stored authority verified inside instruction.
    #[account(mut)]
    pub mirror: UncheckedAccount<'info>,
}
