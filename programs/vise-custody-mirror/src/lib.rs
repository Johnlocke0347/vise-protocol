use anchor_lang::prelude::*;

declare_id!("GnDJWi6zpfxQeDtp98Mr57UzuAvDtZDqUCVHK7Jia3H6");

#[program]
pub mod vise_custody_mirror {
    use super::*;

    pub fn noop(_ctx: Context<Noop>) -> Result<()> {
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Noop {}
