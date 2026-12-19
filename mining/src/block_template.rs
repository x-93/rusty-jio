//! Block template builder assembling coinbase + fee-sorted mempool transactions.

use jio_consensus_core::BlueWorkType;
use jio_consensus_core::block::Block;
use jio_consensus_core::coinbase::{CoinbaseData, CoinbasePayloadData};
use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
use jio_consensus_core::hashing;
use jio_consensus_core::header::Header;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::{Transaction, TransactionOutput};
use jio_hashes::Hash;
use jio_merkle::calc_merkle_root;
use jio_mining_errors::BlockTemplateError;

use crate::mempool::Mempool;

/// Inputs required to construct a candidate mining [`Block`] template.
#[derive(Debug, Clone)]
pub struct BlockTemplateRequest {
    /// Direct DAG parent hashes.
    pub parents: Vec<Hash>,
    /// Block timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Target compact difficulty `bits`.
    pub bits: u32,
    /// Block DAA score.
    pub daa_score: u64,
    /// Accumulated blue work.
    pub blue_work: BlueWorkType,
    /// Accumulated blue score.
    pub blue_score: u64,
    /// Active pruning point hash.
    pub pruning_point: Hash,
    /// Current QuHash UTXO commitment.
    pub utxo_commitment: Hash,
    /// Base block subsidy in sompi (excluding tx fees).
    pub base_subsidy: u64,
    /// Miner reward destination and extra data.
    pub coinbase_data: CoinbaseData,
    /// Maximum block mass budget.
    pub max_block_mass: u64,
}

/// Builds a finalized candidate [`Block`] template from [`Mempool`] and [`BlockTemplateRequest`].
pub fn build_block_template(
    mempool: &Mempool,
    req: &BlockTemplateRequest,
) -> Result<Block, BlockTemplateError> {
    if req.parents.is_empty() {
        return Err(BlockTemplateError::MissingParents);
    }

    let (selected_txs, total_fees) = mempool.select_transactions(req.max_block_mass);
    let total_reward = req.base_subsidy.saturating_add(total_fees);

    let coinbase_meta = CoinbasePayloadData {
        blue_score: req.blue_score,
        subsidy: total_reward,
        miner_data: req.coinbase_data.clone(),
    };
    let payload = coinbase_meta.serialize_payload()?;
    let coinbase_outputs = if total_reward > 0 {
        vec![TransactionOutput::new(
            total_reward,
            req.coinbase_data.script_public_key.clone(),
        )]
    } else {
        Vec::new()
    };
    let coinbase_tx = Transaction::new(
        TX_VERSION,
        Vec::new(),
        coinbase_outputs,
        0,
        SubnetworkId::COINBASE,
        0,
        payload,
    );

    let mut txs = Vec::with_capacity(1 + selected_txs.len());
    txs.push(coinbase_tx);
    txs.extend(selected_txs);

    let tx_hashes: Vec<Hash> = txs.iter().map(hashing::tx::hash).collect();
    let hash_merkle_root = calc_merkle_root(&tx_hashes);

    let header = Header::new_finalized(
        BLOCK_VERSION,
        vec![req.parents.clone()],
        hash_merkle_root,
        Hash::ZERO,
        req.utxo_commitment,
        req.timestamp_ms,
        req.bits,
        0,
        req.daa_score,
        req.blue_work,
        req.blue_score,
        req.pruning_point,
    );

    Ok(Block::new(header, txs))
}
