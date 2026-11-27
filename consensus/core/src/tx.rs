// tx.rs
//
// Core Transaction data models for rusty-jio.

pub mod script_public_key;
pub use script_public_key::{ScriptPublicKey, ScriptPublicKeyVersion, ScriptVec};
pub use smallvec::smallvec as scriptvec;

use crate::subnets::SubnetworkId;
use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::{Hash, HasherBase, TransactionHash, TransactionID};
use jio_utils::mem_size::MemSizeEstimator;
use serde::{Deserialize, Serialize};
use std::mem::size_of;
use std::sync::Arc;

/// Canonical transaction identifier (computed without signature scripts).
pub type TransactionId = Hash;

/// Transaction index type (for input/output indexing).
pub type TransactionIndexType = u32;

/// A reference to a specific output of a previous transaction.
#[derive(
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Debug,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub struct TransactionOutpoint {
    pub transaction_id: Hash,
    pub index: u32,
}

impl TransactionOutpoint {
    #[inline(always)]
    pub fn new(transaction_id: Hash, index: u32) -> Self {
        Self {
            transaction_id,
            index,
        }
    }
}

/// An input spending an existing UTXO.
#[derive(
    Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct TransactionInput {
    pub previous_outpoint: TransactionOutpoint,
    pub signature_script: Vec<u8>,
    pub sequence: u64,
    pub sig_op_count: u8,
}

impl TransactionInput {
    pub fn new(
        previous_outpoint: TransactionOutpoint,
        signature_script: Vec<u8>,
        sequence: u64,
        sig_op_count: u8,
    ) -> Self {
        Self {
            previous_outpoint,
            signature_script,
            sequence,
            sig_op_count,
        }
    }
}

/// A newly created output (UTXO).
#[derive(
    Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct TransactionOutput {
    pub value: u64,
    pub script_public_key: ScriptPublicKey,
}

impl TransactionOutput {
    #[inline(always)]
    pub fn new(value: u64, script_public_key: ScriptPublicKey) -> Self {
        Self {
            value,
            script_public_key,
        }
    }
}

/// A complete cryptocurrency transaction.
#[derive(
    Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct Transaction {
    pub version: u16,
    pub inputs: Vec<TransactionInput>,
    pub outputs: Vec<TransactionOutput>,
    pub lock_time: u64,
    pub subnetwork_id: SubnetworkId,
    pub gas: u64,
    pub payload: Vec<u8>,
}

impl Transaction {
    pub fn new(
        version: u16,
        inputs: Vec<TransactionInput>,
        outputs: Vec<TransactionOutput>,
        lock_time: u64,
        subnetwork_id: SubnetworkId,
        gas: u64,
        payload: Vec<u8>,
    ) -> Self {
        Self {
            version,
            inputs,
            outputs,
            lock_time,
            subnetwork_id,
            gas,
            payload,
        }
    }

    /// Computes the unique Transaction ID (Hash without signature scripts).
    pub fn id(&self) -> Hash {
        let mut hasher = TransactionID::new();
        hasher.update(self.version.to_le_bytes());
        hasher.update((self.inputs.len() as u64).to_le_bytes());
        for input in &self.inputs {
            hasher.update(input.previous_outpoint.transaction_id.as_bytes());
            hasher.update(input.previous_outpoint.index.to_le_bytes());
            hasher.update(input.sequence.to_le_bytes());
        }
        hasher.update((self.outputs.len() as u64).to_le_bytes());
        for output in &self.outputs {
            hasher.update(output.value.to_le_bytes());
            hasher.update(output.script_public_key.version.to_le_bytes());
            hasher.update(output.script_public_key.script.as_slice());
        }
        hasher.update(self.lock_time.to_le_bytes());
        hasher.update(self.subnetwork_id.0);
        hasher.update(self.gas.to_le_bytes());
        hasher.update(&self.payload);
        hasher.finalize()
    }

    /// Computes the full Transaction Hash (including signature scripts).
    pub fn hash(&self) -> Hash {
        let mut hasher = TransactionHash::new();
        hasher.update(self.id().as_bytes());
        for input in &self.inputs {
            hasher.update(&input.signature_script);
        }
        hasher.finalize()
    }

    /// Checks if this is a coinbase transaction (mining reward).
    #[inline(always)]
    pub fn is_coinbase(&self) -> bool {
        self.subnetwork_id.is_coinbase()
    }
}

/// Shared immutable transaction reference used throughout consensus pipelines.
pub type ArcTransaction = Arc<Transaction>;

/// UTXO entry representing an unspent transaction output in the DAG.
#[derive(
    Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct UtxoEntry {
    pub amount: u64,
    pub script_public_key: ScriptPublicKey,
    pub block_daa_score: u64,
    pub is_coinbase: bool,
}

impl UtxoEntry {
    pub fn new(
        amount: u64,
        script_public_key: ScriptPublicKey,
        block_daa_score: u64,
        is_coinbase: bool,
    ) -> Self {
        Self {
            amount,
            script_public_key,
            block_daa_score,
            is_coinbase,
        }
    }
}

impl MemSizeEstimator for TransactionOutpoint {
    #[inline(always)]
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>()
    }
}

impl MemSizeEstimator for TransactionInput {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.signature_script.capacity()
    }
}

impl MemSizeEstimator for TransactionOutput {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.script_public_key.script.len()
    }
}

impl MemSizeEstimator for Transaction {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>()
            + self
                .inputs
                .iter()
                .map(TransactionInput::estimate_mem_bytes)
                .sum::<usize>()
            + self
                .outputs
                .iter()
                .map(TransactionOutput::estimate_mem_bytes)
                .sum::<usize>()
            + self.payload.capacity()
    }
}

impl MemSizeEstimator for UtxoEntry {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.script_public_key.estimate_mem_bytes()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MutableTransaction {
    pub tx: Arc<Transaction>,
    pub entries: Vec<Option<UtxoEntry>>,
    pub calculated_fee: Option<u64>,
    pub calculated_mass: Option<u64>,
}

impl MutableTransaction {
    pub fn new(tx: Transaction) -> Self {
        let entries = vec![None; tx.inputs.len()];
        Self {
            tx: Arc::new(tx),
            entries,
            calculated_fee: None,
            calculated_mass: None,
        }
    }

    pub fn from_tx(tx: Arc<Transaction>) -> Self {
        let entries = vec![None; tx.inputs.len()];
        Self {
            tx,
            entries,
            calculated_fee: None,
            calculated_mass: None,
        }
    }

    pub fn id(&self) -> TransactionId {
        self.tx.id()
    }

    pub fn with_entries(tx: Transaction, entries: Vec<UtxoEntry>) -> Self {
        Self {
            tx: Arc::new(tx),
            entries: entries.into_iter().map(Some).collect(),
            calculated_fee: None,
            calculated_mass: None,
        }
    }

    pub fn as_verifiable(&self) -> &Self {
        self
    }
}

pub trait VerifiableTransaction: jio_txscript::TxScriptContext {
    fn tx(&self) -> &Transaction;
    fn id(&self) -> TransactionId {
        self.tx().id()
    }
    fn inputs(&self) -> &[TransactionInput] {
        &self.tx().inputs
    }
    fn outputs(&self) -> &[TransactionOutput] {
        &self.tx().outputs
    }
    fn populated_inputs<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a TransactionInput, &'a UtxoEntry)> + 'a>;
    fn entries<'a>(&'a self) -> Box<dyn Iterator<Item = &'a UtxoEntry> + 'a>;
}

impl<T: VerifiableTransaction + ?Sized> VerifiableTransaction for &T {
    fn tx(&self) -> &Transaction {
        (**self).tx()
    }
    fn id(&self) -> TransactionId {
        (**self).id()
    }
    fn inputs(&self) -> &[TransactionInput] {
        (**self).inputs()
    }
    fn outputs(&self) -> &[TransactionOutput] {
        (**self).outputs()
    }
    fn populated_inputs<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a TransactionInput, &'a UtxoEntry)> + 'a> {
        (**self).populated_inputs()
    }
    fn entries<'a>(&'a self) -> Box<dyn Iterator<Item = &'a UtxoEntry> + 'a> {
        (**self).entries()
    }
}

impl VerifiableTransaction for MutableTransaction {
    fn tx(&self) -> &Transaction {
        &self.tx
    }
    fn populated_inputs<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a TransactionInput, &'a UtxoEntry)> + 'a> {
        Box::new(
            self.tx
                .inputs
                .iter()
                .zip(self.entries.iter())
                .filter_map(|(i, e)| e.as_ref().map(|entry| (i, entry))),
        )
    }
    fn entries<'a>(&'a self) -> Box<dyn Iterator<Item = &'a UtxoEntry> + 'a> {
        Box::new(self.entries.iter().filter_map(|e| e.as_ref()))
    }
}

#[derive(Clone, Debug)]
pub struct PopulatedTransaction<'a> {
    pub tx: &'a Transaction,
    pub entries: Vec<UtxoEntry>,
}

impl<'a> PopulatedTransaction<'a> {
    pub fn new(tx: &'a Transaction, entries: Vec<UtxoEntry>) -> Self {
        Self { tx, entries }
    }
}

impl<'a> VerifiableTransaction for PopulatedTransaction<'a> {
    fn tx(&self) -> &Transaction {
        self.tx
    }
    fn populated_inputs<'b>(&'b self) -> Box<dyn Iterator<Item = (&'b TransactionInput, &'b UtxoEntry)> + 'b> {
        Box::new(self.tx.inputs.iter().zip(self.entries.iter()))
    }
    fn entries<'b>(&'b self) -> Box<dyn Iterator<Item = &'b UtxoEntry> + 'b> {
        Box::new(self.entries.iter())
    }
}

#[derive(Clone, Debug)]
pub struct ValidatedTransaction<'a> {
    pub tx: &'a Transaction,
    pub entries: Vec<UtxoEntry>,
    pub calculated_fee: u64,
}

impl<'a> ValidatedTransaction<'a> {
    pub fn new_coinbase(tx: &'a Transaction) -> Self {
        Self {
            tx,
            entries: Vec::new(),
            calculated_fee: 0,
        }
    }

    pub fn new(populated_tx: PopulatedTransaction<'a>, calculated_fee: u64) -> Self {
        Self {
            tx: populated_tx.tx,
            entries: populated_tx.entries,
            calculated_fee,
        }
    }

    pub fn id(&self) -> TransactionId {
        self.tx.id()
    }
}

impl<'a> VerifiableTransaction for ValidatedTransaction<'a> {
    fn tx(&self) -> &Transaction {
        self.tx
    }
    fn populated_inputs<'b>(&'b self) -> Box<dyn Iterator<Item = (&'b TransactionInput, &'b UtxoEntry)> + 'b> {
        Box::new(self.tx.inputs.iter().zip(self.entries.iter()))
    }
    fn entries<'b>(&'b self) -> Box<dyn Iterator<Item = &'b UtxoEntry> + 'b> {
        Box::new(self.entries.iter())
    }
}

impl jio_txscript::ExtractScriptData for TransactionInput {
    fn extract_signature_script(&self) -> &[u8] {
        &self.signature_script
    }
}

impl jio_txscript::ExtractScriptPubKey for UtxoEntry {
    fn extract_script_pub_key(&self) -> &[u8] {
        self.script_public_key.script()
    }
}

impl<'a> jio_txscript::TxScriptContext for PopulatedTransaction<'a> {
    fn compute_schnorr_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_schnorr_signature_hash(self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
    fn compute_ecdsa_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_ecdsa_signature_hash(self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
}

impl<'a> jio_txscript::TxScriptContext for ValidatedTransaction<'a> {
    fn compute_schnorr_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_schnorr_signature_hash(self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
    fn compute_ecdsa_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_ecdsa_signature_hash(self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
}


impl jio_txscript::TxScriptContext for MutableTransaction {
    fn compute_schnorr_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_schnorr_signature_hash(&self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
    fn compute_ecdsa_sighash(&self, input_idx: usize, hash_type: u8) -> jio_hashes::Hash {
        crate::sign::calc_ecdsa_signature_hash(&self.tx, input_idx, crate::sign::SigHashType::from_bits(hash_type))
    }
}
