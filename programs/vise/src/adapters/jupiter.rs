//! Jupiter Perps Custody state adapter (populated and verified from live mainnet bytes in Gate 1).

/// Adapter version 1: Jupiter Perps mainnet Custody (`fundingRateState.cumulativeInterestRate`).
pub const ADAPTER_JUPITER_MAINNET: u8 = 1;

/// Adapter version 2: Isolated devnet Custody byte-mirror (`vise-custody-mirror`).
pub const ADAPTER_DEVNET_MIRROR: u8 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_constants_distinct() {
        assert_ne!(ADAPTER_JUPITER_MAINNET, ADAPTER_DEVNET_MIRROR);
    }
}
