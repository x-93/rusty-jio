//! Conversions between `jio-consensus-core` / `jio-rpc-core` types and `protowire` protobuf messages.

use std::str::FromStr;

use jio_consensus_core::BlueWorkType;
use jio_consensus_core::block::Block;
use jio_consensus_core::header::Header;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::{
    ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
};
use jio_hashes::Hash;
use jio_rpc_core::RpcError;
use jio_rpc_core::model::{
    RpcBlockVerboseData, RpcFeeEstimate, RpcMempoolEntry, RpcPeerInfo, RpcUtxosByAddressesEntry,
};
use jio_utils::hex::{ToHex, decode_hex, encode_hex};

use crate::{GrpcError, protowire};

pub fn rpc_error_to_proto(err: &RpcError) -> protowire::RpcError {
    protowire::RpcError {
        message: err.to_string(),
    }
}

pub fn parse_hash(s: &str, field: &str) -> Result<Hash, GrpcError> {
    if s.is_empty() {
        return Ok(Hash::ZERO);
    }
    Hash::from_str(s).map_err(|e| GrpcError::Codec(format!("invalid {field} hash '{s}': {e}")))
}

pub fn header_to_proto(h: &Header) -> protowire::RpcBlockHeader {
    protowire::RpcBlockHeader {
        version: u32::from(h.version),
        parents: h
            .parents_by_level
            .iter()
            .map(|level| protowire::RpcBlockLevelParents {
                parent_hashes: level.iter().map(ToString::to_string).collect(),
            })
            .collect(),
        hash_merkle_root: h.hash_merkle_root.to_string(),
        accepted_id_merkle_root: h.accepted_id_merkle_root.to_string(),
        utxo_commitment: h.utxo_commitment.to_string(),
        timestamp: h.timestamp as i64,
        bits: h.bits,
        nonce: h.nonce,
        daa_score: h.daa_score,
        blue_work: h.blue_work.to_hex(),
        pruning_point: h.pruning_point.to_string(),
        blue_score: h.blue_score,
    }
}

pub fn proto_to_header(p: &protowire::RpcBlockHeader) -> Result<Header, GrpcError> {
    let version = u16::try_from(p.version)
        .map_err(|_| GrpcError::Codec(format!("header version {} out of u16 range", p.version)))?;
    let mut parents_by_level = Vec::with_capacity(p.parents.len());
    for level in &p.parents {
        let mut hashes = Vec::with_capacity(level.parent_hashes.len());
        for h in &level.parent_hashes {
            hashes.push(parse_hash(h, "parent")?);
        }
        parents_by_level.push(hashes);
    }
    let hash_merkle_root = parse_hash(&p.hash_merkle_root, "hashMerkleRoot")?;
    let accepted_id_merkle_root = parse_hash(&p.accepted_id_merkle_root, "acceptedIdMerkleRoot")?;
    let utxo_commitment = parse_hash(&p.utxo_commitment, "utxoCommitment")?;
    let pruning_point = parse_hash(&p.pruning_point, "pruningPoint")?;
    let timestamp = u64::try_from(p.timestamp)
        .map_err(|_| GrpcError::Codec(format!("negative header timestamp {}", p.timestamp)))?;
    let blue_work = if p.blue_work.is_empty() {
        BlueWorkType::ZERO
    } else {
        BlueWorkType::from_hex(&p.blue_work)
            .map_err(|e| GrpcError::Codec(format!("invalid blueWork '{}': {e}", p.blue_work)))?
    };
    Ok(Header::new_finalized(
        version,
        parents_by_level,
        hash_merkle_root,
        accepted_id_merkle_root,
        utxo_commitment,
        timestamp,
        p.bits,
        p.nonce,
        p.daa_score,
        blue_work,
        p.blue_score,
        pruning_point,
    ))
}

pub fn tx_to_proto(
    tx: &Transaction,
    block_hash: Option<Hash>,
    block_time: Option<u64>,
) -> protowire::RpcTransaction {
    let tx_id = tx.id();
    let tx_hash = jio_consensus_core::hashing::tx::hash(tx);
    let mass = tx
        .inputs
        .iter()
        .map(|i| 150 + i.signature_script.len() as u64)
        .sum::<u64>()
        + tx.outputs
            .iter()
            .map(|o| 50 + o.script_public_key.script.len() as u64)
            .sum::<u64>()
        + tx.payload.len() as u64;
    protowire::RpcTransaction {
        version: u32::from(tx.version),
        inputs: tx
            .inputs
            .iter()
            .map(|inp| protowire::RpcTransactionInput {
                previous_outpoint: Some(protowire::RpcOutpoint {
                    transaction_id: inp.previous_outpoint.transaction_id.to_string(),
                    index: inp.previous_outpoint.index,
                }),
                signature_script: encode_hex(&inp.signature_script),
                sequence: inp.sequence,
                sig_op_count: u32::from(inp.sig_op_count),
                verbose_data: Some(protowire::RpcTransactionInputVerboseData {}),
            })
            .collect(),
        outputs: tx
            .outputs
            .iter()
            .map(|out| protowire::RpcTransactionOutput {
                amount: out.value,
                script_public_key: Some(protowire::RpcScriptPublicKey {
                    version: u32::from(out.script_public_key.version),
                    script_public_key: encode_hex(&out.script_public_key.script),
                }),
                verbose_data: None,
            })
            .collect(),
        lock_time: tx.lock_time,
        subnetwork_id: encode_hex(tx.subnetwork_id.as_ref()),
        gas: tx.gas,
        payload: encode_hex(&tx.payload),
        verbose_data: Some(protowire::RpcTransactionVerboseData {
            transaction_id: tx_id.to_string(),
            hash: tx_hash.to_string(),
            compute_mass: mass,
            block_hash: block_hash.map(|h| h.to_string()).unwrap_or_default(),
            block_time: block_time.unwrap_or(0),
        }),
        mass,
    }
}

pub fn proto_to_tx(p: &protowire::RpcTransaction) -> Result<Transaction, GrpcError> {
    let version = u16::try_from(p.version)
        .map_err(|_| GrpcError::Codec(format!("tx version {} out of u16 range", p.version)))?;
    let mut inputs = Vec::with_capacity(p.inputs.len());
    for inp in &p.inputs {
        let outpoint = inp
            .previous_outpoint
            .as_ref()
            .ok_or_else(|| GrpcError::Codec("missing previousOutpoint".into()))?;
        let tx_id = parse_hash(&outpoint.transaction_id, "previousOutpoint.transactionId")?;
        let sig_script = if inp.signature_script.is_empty() {
            Vec::new()
        } else {
            decode_hex(&inp.signature_script)
                .map_err(|e| GrpcError::Codec(format!("invalid signatureScript hex: {e}")))?
        };
        let sig_op_count = u8::try_from(inp.sig_op_count).map_err(|_| {
            GrpcError::Codec(format!("sigOpCount {} out of u8 range", inp.sig_op_count))
        })?;
        inputs.push(TransactionInput::new(
            TransactionOutpoint::new(tx_id, outpoint.index),
            sig_script,
            inp.sequence,
            sig_op_count,
        ));
    }

    let mut outputs = Vec::with_capacity(p.outputs.len());
    for out in &p.outputs {
        let spk = out
            .script_public_key
            .as_ref()
            .ok_or_else(|| GrpcError::Codec("missing scriptPublicKey".into()))?;
        let spk_version = u16::try_from(spk.version).map_err(|_| {
            GrpcError::Codec(format!("scriptPublicKey version {} out of u16", spk.version))
        })?;
        let script = if spk.script_public_key.is_empty() {
            Vec::new()
        } else {
            decode_hex(&spk.script_public_key)
                .map_err(|e| GrpcError::Codec(format!("invalid scriptPublicKey hex: {e}")))?
        };
        outputs.push(TransactionOutput::new(
            out.amount,
            ScriptPublicKey::new(spk_version, script),
        ));
    }

    let subnetwork_id = if p.subnetwork_id.is_empty() {
        SubnetworkId::NATIVE
    } else {
        SubnetworkId::from_str(&p.subnetwork_id).map_err(|e| {
            GrpcError::Codec(format!("invalid subnetworkId '{}': {e}", p.subnetwork_id))
        })?
    };

    let payload = if p.payload.is_empty() {
        Vec::new()
    } else {
        decode_hex(&p.payload)
            .map_err(|e| GrpcError::Codec(format!("invalid payload hex: {e}")))?
    };

    let tx = Transaction::new(
        version,
        inputs,
        outputs,
        p.lock_time,
        subnetwork_id,
        p.gas,
        payload,
    );
    Ok(tx)
}

pub fn block_to_proto(
    b: &Block,
    verbose: Option<&RpcBlockVerboseData>,
    difficulty: Option<f64>,
) -> protowire::RpcBlock {
    let block_hash = b.hash();
    let block_time = Some(b.header.timestamp);
    let tx_ids: Vec<String> = b
        .transactions
        .iter()
        .map(|t| t.id().to_string())
        .collect();
    let verbose_data = Some(protowire::RpcBlockVerboseData {
        hash: block_hash.to_string(),
        difficulty: difficulty.unwrap_or(0.0),
        selected_parent_hash: verbose
            .map(|v| v.selected_parent_hash.to_string())
            .unwrap_or_default(),
        transaction_ids: tx_ids,
        is_header_only: b.is_header_only(),
        blue_score: b.header.blue_score,
        children_hashes: verbose
            .map(|v| v.children_hashes.iter().map(ToString::to_string).collect())
            .unwrap_or_default(),
        merge_set_blues_hashes: verbose
            .map(|v| {
                v.merge_set_blues_hashes
                    .iter()
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        merge_set_reds_hashes: verbose
            .map(|v| {
                v.merge_set_reds_hashes
                    .iter()
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        is_chain_block: verbose.map(|v| v.is_chain_block).unwrap_or(false),
    });

    protowire::RpcBlock {
        header: Some(header_to_proto(&b.header)),
        transactions: b
            .transactions
            .iter()
            .map(|tx| tx_to_proto(tx, Some(block_hash), block_time))
            .collect(),
        verbose_data,
    }
}

pub fn proto_to_block(p: &protowire::RpcBlock) -> Result<Block, GrpcError> {
    let header_proto = p
        .header
        .as_ref()
        .ok_or_else(|| GrpcError::Codec("missing block header".into()))?;
    let header = proto_to_header(header_proto)?;
    let mut txs = Vec::with_capacity(p.transactions.len());
    for tx in &p.transactions {
        txs.push(proto_to_tx(tx)?);
    }
    Ok(Block::new(header, txs))
}

pub fn utxos_to_proto(entries: &[RpcUtxosByAddressesEntry]) -> Vec<protowire::RpcUtxosByAddressesEntry> {
    entries
        .iter()
        .map(|e| protowire::RpcUtxosByAddressesEntry {
            address: e.address.clone(),
            outpoint: Some(protowire::RpcOutpoint {
                transaction_id: e.outpoint.transaction_id.to_string(),
                index: e.outpoint.index,
            }),
            utxo_entry: Some(protowire::RpcUtxoEntry {
                amount: e.utxo_entry.amount,
                script_public_key: Some(protowire::RpcScriptPublicKey {
                    version: 0,
                    script_public_key: encode_hex(&e.utxo_entry.script_public_key),
                }),
                block_daa_score: e.utxo_entry.block_daa_score,
                is_coinbase: e.utxo_entry.is_coinbase,
            }),
        })
        .collect()
}

pub fn mempool_entry_to_proto(e: &RpcMempoolEntry) -> protowire::RpcMempoolEntry {
    protowire::RpcMempoolEntry {
        fee: e.fee,
        transaction: Some(tx_to_proto(&e.transaction, None, None)),
        is_orphan: e.is_orphan,
    }
}

pub fn peer_info_to_proto(p: &RpcPeerInfo) -> protowire::RpcConnectedPeerInfo {
    protowire::RpcConnectedPeerInfo {
        id: p.id.clone(),
        address: p.address.clone(),
        last_ping_duration: p.last_ping_duration as i64,
        is_outbound: p.is_outbound,
        time_offset: p.time_offset,
        user_agent: p.user_agent.clone(),
        disable_relay_tx: 0,
        subnetwork_id: 0,
        is_ibd_peer: p.is_ibd_peer,
        time_connected: p.time_connected as i64,
    }
}

pub fn fee_estimate_to_proto(est: &RpcFeeEstimate) -> protowire::RpcFeeEstimate {
    let bucket = |b: &jio_rpc_core::model::RpcFeerateBucket| protowire::RpcFeerateBucket {
        feerate: b.feerate as f64,
        estimated_seconds: b.estimated_seconds as f64,
    };
    protowire::RpcFeeEstimate {
        priority_bucket: Some(bucket(&est.priority_bucket)),
        normal_buckets: est.normal_buckets.iter().map(bucket).collect(),
        low_buckets: est.low_buckets.iter().map(bucket).collect(),
    }
}
