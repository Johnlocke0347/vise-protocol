use anchor_lang::prelude::*;

pub mod adapters;
pub mod errors;

declare_id!("J7Kq9jGTqRTd5DhT7FRc4Gf49S3gNZjN5T9Kej4h1KoK");

#[program]
pub mod vise {
    use super::*;

    pub fn noop(_ctx: Context<Noop>) -> Result<()> {
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Noop {}
