use super::errors::{BlockTemplateError, BlockTemplateResult};
use super::model::BlockTemplate;
use super::policy::{MAX_COINBASE_PAYLOAD_SIZE, calc_block_subsidy};
use super::selector::select_transactions_for_block;
use crate::mempool::Mempool;
use consensus::consensus::Consensus;
use consensus_core::api::ConsensusApi;
use consensus_core::block::Block;
use consensus_core::header::Header;
use consensus_core::merkle::calc_block_hash_merkle_root;
use consensus_core::subnets::SubnetworkId;
use consensus_core::tx::{ScriptPublicKey, Transaction, TransactionOutput};
use jio_hashes::Hash;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct BlockTemplateBuilder {
    consensus: Arc<Consensus>,
    mempool: Arc<Mempool>,
}

impl BlockTemplateBuilder {
    pub fn new(consensus: Arc<Consensus>, mempool: Arc<Mempool>) -> Self {
        Self { consensus, mempool }
    }

    pub fn build_block_template(
        &self,
        miner_script_public_key: ScriptPublicKey,
        extra_data: Vec<u8>,
    ) -> BlockTemplateResult<BlockTemplate> {
        let mut tips = self.consensus.get_tips();
        if tips.is_empty() {
            tips.push(self.consensus.params().genesis.hash);
        }

        // Elect selected parent (tip with highest blue score/work)
        let mut selected_parent = tips[0];
        let mut max_blue_score = 0u64;

        for tip in &tips {
            if let Ok(gd) = self.consensus.get_ghostdag_data(*tip) {
                if gd.blue_score >= max_blue_score {
                    max_blue_score = gd.blue_score;
                    selected_parent = *tip;
                }
            }
        }

        let selected_header = self.consensus.get_header(selected_parent).map_err(|e| {
            BlockTemplateError::ConsensusError(format!(
                "missing header for selected parent {selected_parent}: {e}"
            ))
        })?;

        let daa_score = selected_header.daa_score + 1;
        let blue_score = max_blue_score + 1;
        let blue_work = selected_header.blue_work;
        let bits = selected_header.bits;

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let timestamp = now_ms.max(selected_header.timestamp + 1000);

        // 1. Calculate subsidy
        let subsidy = calc_block_subsidy(daa_score);

        // 2. Select mempool transactions
        let reserved_coinbase_mass = 2000u64;
        let selection = select_transactions_for_block(
            &self.mempool,
            self.consensus.params().max_block_mass,
            reserved_coinbase_mass,
        );

        // 3. Assemble Coinbase Transaction (prefixed with DAA score for unique TxId across blocks)
        let total_reward = subsidy.saturating_add(selection.total_fees);
        let mut coinbase_payload = daa_score.to_le_bytes().to_vec();
        coinbase_payload.extend_from_slice(&extra_data);
        coinbase_payload.truncate(MAX_COINBASE_PAYLOAD_SIZE);

        let coinbase_output = TransactionOutput::new(total_reward, miner_script_public_key);
        let coinbase_tx = Transaction::new(
            1,
            Vec::new(),
            vec![coinbase_output],
            0,
            SubnetworkId::COINBASE,
            0,
            coinbase_payload,
        );

        // 4. Combine transactions
        let mut transactions = Vec::with_capacity(selection.transactions.len() + 1);
        transactions.push(coinbase_tx);
        for tx in selection.transactions {
            transactions.push((*tx).clone());
        }

        // 5. Calculate transaction Merkle root
        let hash_merkle_root = calc_block_hash_merkle_root(&transactions);

        // 6. Build Draft Header
        let header = Header::new_finalized(
            1,
            vec![tips],
            hash_merkle_root,
            Hash::default(),
            Hash::default(),
            timestamp,
            bits,
            0,
            daa_score,
            blue_work,
            blue_score,
            Hash::default(),
        );

        let block = Block::new(header, transactions);

        Ok(BlockTemplate {
            block,
            selected_parent_hash: selected_parent,
            blue_score,
            daa_score,
            bits,
            total_fees: selection.total_fees,
            total_mass: selection.total_mass,
            is_synced: true,
        })
    }
}
