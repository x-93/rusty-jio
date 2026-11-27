#[derive(Debug, Clone)]
pub struct MempoolConfig {
    pub maximum_transaction_count: usize,
    pub maximum_transaction_mass: u64,
    pub minimum_relay_transaction_fee: u64,
    pub orphan_pool_size_limit: usize,
    pub accept_non_standard: bool,
}

impl Default for MempoolConfig {
    fn default() -> Self {
        Self {
            maximum_transaction_count: 50_000,
            maximum_transaction_mass: 10_000_000,
            minimum_relay_transaction_fee: 1_000,
            orphan_pool_size_limit: 1_000,
            accept_non_standard: false,
        }
    }
}
