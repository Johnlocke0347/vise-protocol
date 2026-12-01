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

    // Core Market & Settlement errors (Gate 2)
    #[msg("Invalid market configuration parameters")]
    InvalidMarketParams,
    #[msg("R_max = notional_per_contract * cap_bps / 10_000 must be an exact whole micro-USDC >= 2")]
    RMaxNotExactInteger,
    #[msg("Collateral mint must be a 6-decimal SPL Token mint")]
    InvalidCollateralDecimals,
    #[msg("epoch_start_seed is too far from current on-chain clock")]
    EpochSeedOutOfSync,
    #[msg("Quantity must be strictly greater than zero")]
    ZeroQuantity,
    #[msg("Market is no longer active or epoch has already expired")]
    MarketExpiredOrSettled,
    #[msg("Market has already been settled")]
    MarketAlreadySettled,
    #[msg("Cannot settle market prior to epoch_end timestamp")]
    SettlementTooEarly,
    #[msg("Market must be settled before redeeming individual strips")]
    MarketNotSettled,
    #[msg("Account does not match RateMarket configuration")]
    MarketAccountMismatch,
    #[msg("Insufficient lamports in RateMarket to preserve rent exemption")]
    InsufficientRentReserve,

    // CLOB errors (Gate 3)
    #[msg("Order book already initialized for this market")]
    OrderBookAlreadyInitialized,
    #[msg("Order book not initialized for this market")]
    OrderBookNotInitialized,
    #[msg("Invalid order intent or flags")]
    InvalidOrderIntent,
    #[msg("Limit price must be strictly within [1, r_max - 1]")]
    PriceOutOfBounds,
    #[msg("Order quantity is below market min_order_qty")]
    BelowMinOrderQty,
    #[msg("Post-only order would immediately cross resting liquidity")]
    PostOnlyWouldCross,
    #[msg("Self-trade against own resting order is blocked")]
    SelfTradeBlocked,
    #[msg("Inline order book is at maximum active order capacity (16)")]
    OrderBookFull,
    #[msg("Embedded maker claim ledger is at maximum capacity (16)")]
    ClaimLedgerFull,
    #[msg("Resting order not found")]
    OrderNotFound,
    #[msg("Caller is not the owner of the resting order")]
    UnauthorizedOrderCancel,
    #[msg("No ledger entry found for specified maker")]
    LedgerEntryNotFound,
}
