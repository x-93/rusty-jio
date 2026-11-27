use super::config::MempoolConfig;
use consensus::processes::transaction_validator::TransactionValidator;
use consensus_core::mass::TxMassCalculator;
use consensus_core::utxo::UtxoView;

pub struct MempoolValidationContext<'a, V: UtxoView> {
    pub consensus_utxo_view: &'a V,
    pub mass_calculator: &'a TxMassCalculator,
    pub transaction_validator: &'a TransactionValidator,
    pub config: &'a MempoolConfig,
    pub current_daa_score: u64,
    pub current_timestamp: u64,
    pub coinbase_maturity: u64,
}

impl<'a, V: UtxoView> MempoolValidationContext<'a, V> {
    pub fn new(
        consensus_utxo_view: &'a V,
        mass_calculator: &'a TxMassCalculator,
        transaction_validator: &'a TransactionValidator,
        config: &'a MempoolConfig,
        current_daa_score: u64,
        current_timestamp: u64,
        coinbase_maturity: u64,
    ) -> Self {
        Self {
            consensus_utxo_view,
            mass_calculator,
            transaction_validator,
            config,
            current_daa_score,
            current_timestamp,
            coinbase_maturity,
        }
    }
}
