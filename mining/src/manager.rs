use crate::block_template::{BlockTemplate, BlockTemplateBuilder};
use crate::errors::{MiningError, MiningResult};
use crate::mempool::{InsertionResult, Mempool, MempoolConfig};
use consensus::consensus::Consensus;
use consensus_core::api::ConsensusApi;
use consensus_core::block::Block;
use consensus_core::config::constants::consensus::LEGACY_COINBASE_MATURITY;
use consensus_core::mass::TxMassCalculator;
use consensus_core::trusted::ExternalGhostdagData;
use consensus_core::tx::{ScriptPublicKey, Transaction};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct MiningManager {
    consensus: Arc<Consensus>,
    mempool: Arc<Mempool>,
    template_builder: BlockTemplateBuilder,
}

impl MiningManager {
    pub fn new(consensus: Arc<Consensus>, mempool_config: MempoolConfig) -> Self {
        let mass_calculator = TxMassCalculator::new(1, 10, 1000);
        let coinbase_maturity = LEGACY_COINBASE_MATURITY;
        let mempool = Arc::new(Mempool::new(
            mempool_config,
            mass_calculator,
            coinbase_maturity,
        ));
        let template_builder = BlockTemplateBuilder::new(consensus.clone(), mempool.clone());

        Self {
            consensus,
            mempool,
            template_builder,
        }
    }

    pub fn consensus(&self) -> &Arc<Consensus> {
        &self.consensus
    }

    pub fn mempool(&self) -> &Arc<Mempool> {
        &self.mempool
    }

    /// Generates a new block template with selected mempool transactions and a coinbase transaction.
    pub fn get_block_template(
        &self,
        miner_script_public_key: ScriptPublicKey,
        extra_data: Vec<u8>,
    ) -> MiningResult<BlockTemplate> {
        self.template_builder
            .build_block_template(miner_script_public_key, extra_data)
            .map_err(MiningError::BlockTemplate)
    }

    /// Validates and submits a newly solved block into consensus, then evicts confirmed transactions
    /// from the mempool and re-evaluates unblocked orphans.
    pub fn submit_block(&self, block: Block) -> MiningResult<ExternalGhostdagData> {
        futures::executor::block_on(
            self.consensus.validate_and_insert_block(block.clone(), true),
        )
        .map_err(|e| MiningError::Consensus(e.to_string()))?;

        // Evict confirmed transactions from mempool
        let virtual_stores = self.consensus.virtual_stores().read();
        let utxo_view = &virtual_stores.utxo_set;
        self.mempool.handle_new_block_transactions(
            &block,
            utxo_view,
            block.header.daa_score,
            block.header.timestamp,
        );

        let ghostdag_data = self
            .consensus
            .get_ghostdag_data(block.header.hash)
            .map_err(|e| MiningError::Consensus(e.to_string()))?;

        Ok(ghostdag_data)
    }

    /// Validates and inserts an unconfirmed transaction into the mempool.
    pub fn validate_and_insert_transaction(
        &self,
        tx: Arc<Transaction>,
    ) -> MiningResult<InsertionResult> {
        let virtual_stores = self.consensus.virtual_stores().read();
        let utxo_view = &virtual_stores.utxo_set;

        let tips = self.consensus.get_tips();
        let current_daa_score = if let Some(tip) = tips.first() {
            self.consensus
                .get_header(*tip)
                .map(|h| h.daa_score)
                .unwrap_or(0)
        } else {
            0
        };

        let current_timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        self.mempool
            .validate_and_insert_transaction(tx, utxo_view, current_daa_score, current_timestamp)
            .map_err(MiningError::Mempool)
    }
}
