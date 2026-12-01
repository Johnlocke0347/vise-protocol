use anchor_lang::prelude::*;

#[error_code]
pub enum ViseError {
    #[msg("Unsupported custody adapter version")]
    UnsupportedAdapterVersion,
    #[msg("Custody account owner does not match canonical program for selected adapter")]
    InvalidCustodyOwner,
    #[msg("Custody account data length is shorter than serialized Custody layout")]
    InvalidCustodyDataLen,
    #[msg("Custody account 8-byte discriminator mismatch")]
    InvalidCustodyDiscriminator,
    #[msg("Linear hourlyFundingDbps mode is non-zero; Vise requires jump-rate custody mode")]
    UnsupportedLinearFundingMode,
    #[msg("Invalid jump-rate curve parameters on Custody account")]
    InvalidJumpRateParams,
    #[msg("Custody last_update timestamp is invalid")]
    InvalidCustodyTimestamp,
    #[msg("Cumulative interest rate regressed below opening snapshot")]
    AccumulatorRegression,
    #[msg("Checked integer arithmetic overflow or division by zero")]
    MathOverflow,
}
