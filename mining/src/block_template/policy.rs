pub const MAX_COINBASE_PAYLOAD_SIZE: usize = 150;
pub const BASE_BLOCK_SUBSIDY: u64 = 500_000_000; // 50 JIO base reward (in sompis/subunits)
pub const SUBSIDY_HALVING_INTERVAL_DAA: u64 = 2641 * 365; // ~1 year in DAA units

/// Calculates the block subsidy (mining reward) for a given DAA score.
pub fn calc_block_subsidy(daa_score: u64) -> u64 {
    let halvings = daa_score / SUBSIDY_HALVING_INTERVAL_DAA;
    if halvings >= 64 {
        return 0;
    }
    BASE_BLOCK_SUBSIDY >> halvings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calc_block_subsidy() {
        assert_eq!(calc_block_subsidy(0), BASE_BLOCK_SUBSIDY);
        assert_eq!(
            calc_block_subsidy(SUBSIDY_HALVING_INTERVAL_DAA),
            BASE_BLOCK_SUBSIDY / 2
        );
        assert_eq!(
            calc_block_subsidy(SUBSIDY_HALVING_INTERVAL_DAA * 2),
            BASE_BLOCK_SUBSIDY / 4
        );
        assert_eq!(calc_block_subsidy(SUBSIDY_HALVING_INTERVAL_DAA * 64), 0);
    }
}
