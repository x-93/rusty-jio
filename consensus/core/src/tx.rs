//! Consensus transaction, outpoint, input, output, and UTXO entry types.

pub mod script_public_key;

pub use script_public_key::ScriptPublicKey;

/// Script byte buffer type.
pub type ScriptVec = Vec<u8>;

use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_utils::mem_size::MemSizeEstimator;
use serde::{Deserialize, Serialize};

use crate::constants::{TX_VERSION, UNACCEPTED_DAA_SCORE};
use crate::errors::tx::TxError;
use crate::hashing;
use crate::subnets::SubnetworkId;

/// Unique non-malleable transaction identifier.
pub type TransactionId = Hash;

/// Identifies a specific output of an earlier transaction.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct TransactionOutpoint {
    /// Identifier of the transaction producing the output.
    pub transaction_id: TransactionId,
    /// Zero-based index into the producing transaction's outputs.
    pub index: u32,
}

impl TransactionOutpoint {
    /// Creates a new [`TransactionOutpoint`].
    pub const fn new(transaction_id: TransactionId, index: u32) -> Self {
        Self {
            transaction_id,
            index,
        }
    }

    /// Returns `true` if this outpoint is the null coinbase/sentinel outpoint.
    pub fn is_null(&self) -> bool {
        self.transaction_id == Hash::ZERO && self.index == u32::MAX
    }
}

impl fmt::Display for TransactionOutpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.transaction_id, self.index)
    }
}

/// An input spending a previous [`TransactionOutpoint`].
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct TransactionInput {
    /// Referenced unspent output.
    pub previous_outpoint: TransactionOutpoint,
    /// Unlocking signature script bytes (including PQ/hybrid signatures).
    pub signature_script: Vec<u8>,
    /// Sequence number for relative lock-time / RBF semantics.
    pub sequence: u64,
    /// Declared number of signature operations evaluated by this input.
    pub sig_op_count: u8,
}

impl TransactionInput {
    /// Creates a new [`TransactionInput`].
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

impl MemSizeEstimator for TransactionInput {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.signature_script.capacity()
    }
}

/// An output locking value in sompi under a versioned [`ScriptPublicKey`].
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct TransactionOutput {
    /// Output value in sompi.
    pub value: u64,
    /// Locking script public key.
    pub script_public_key: ScriptPublicKey,
}

impl TransactionOutput {
    /// Creates a new [`TransactionOutput`].
    pub fn new(value: u64, script_public_key: ScriptPublicKey) -> Self {
        Self {
            value,
            script_public_key,
        }
    }
}

impl MemSizeEstimator for TransactionOutput {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.script_public_key.script.capacity()
    }
}

/// Unspent transaction output entry stored in the UTXO set and validation views.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct UtxoEntry {
    /// Value in sompi.
    pub amount: u64,
    /// Locking script public key.
    pub script_public_key: ScriptPublicKey,
    /// DAA score of the accepting block (or [`UNACCEPTED_DAA_SCORE`] if mempool-only).
    pub block_daa_score: u64,
    /// Whether this output originated from a coinbase transaction.
    pub is_coinbase: bool,
}

impl UtxoEntry {
    /// Creates a new [`UtxoEntry`].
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

    /// Returns `true` if the entry was created by an unaccepted (e.g. mempool) transaction.
    pub const fn is_unaccepted(&self) -> bool {
        self.block_daa_score == UNACCEPTED_DAA_SCORE
    }
}

impl MemSizeEstimator for UtxoEntry {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.script_public_key.script.capacity()
    }
}

/// Consensus BlockDAG transaction with cached non-malleable [`TransactionId`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    /// Transaction format version.
    pub version: u16,
    /// Transaction inputs.
    pub inputs: Vec<TransactionInput>,
    /// Transaction outputs.
    pub outputs: Vec<TransactionOutput>,
    /// Absolute lock-time (DAA score or millisecond timestamp).
    pub lock_time: u64,
    /// Target subnetwork identifier.
    pub subnetwork_id: SubnetworkId,
    /// Optional subnetwork gas limit.
    pub gas: u64,
    /// Optional subnetwork or coinbase payload bytes.
    pub payload: Vec<u8>,
    /// Cached non-malleable transaction identifier.
    id: TransactionId,
}

impl Default for Transaction {
    fn default() -> Self {
        Self::new(
            TX_VERSION,
            Vec::new(),
            Vec::new(),
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        )
    }
}

impl Transaction {
    /// Constructs a finalized [`Transaction`] and computes its cached [`TransactionId`].
    pub fn new(
        version: u16,
        inputs: Vec<TransactionInput>,
        outputs: Vec<TransactionOutput>,
        lock_time: u64,
        subnetwork_id: SubnetworkId,
        gas: u64,
        payload: Vec<u8>,
    ) -> Self {
        let mut tx = Self::new_non_finalized(
            version,
            inputs,
            outputs,
            lock_time,
            subnetwork_id,
            gas,
            payload,
        );
        tx.finalize();
        tx
    }

    /// Constructs a [`Transaction`] without immediately computing [`Self::id`].
    pub fn new_non_finalized(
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
            id: Hash::ZERO,
        }
    }

    /// Recomputes and caches the canonical non-malleable [`TransactionId`].
    pub fn finalize(&mut self) {
        self.id = hashing::tx::id(self);
    }

    /// Returns the cached [`TransactionId`].
    pub const fn id(&self) -> TransactionId {
        self.id
    }

    /// Returns `true` if this transaction belongs to [`SubnetworkId::COINBASE`].
    pub fn is_coinbase(&self) -> bool {
        self.subnetwork_id == SubnetworkId::COINBASE
    }
}

impl MemSizeEstimator for Transaction {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>()
            + self
                .inputs
                .iter()
                .map(MemSizeEstimator::estimate_mem_bytes)
                .sum::<usize>()
            + self
                .outputs
                .iter()
                .map(MemSizeEstimator::estimate_mem_bytes)
                .sum::<usize>()
            + self.payload.capacity()
    }
}

/// Trait implemented by transactions paired with resolved spent [`UtxoEntry`] records.
pub trait VerifiableTransaction {
    /// Returns the underlying [`Transaction`].
    fn tx(&self) -> &Transaction;

    /// Returns resolved UTXO entries aligned 1:1 with `self.tx().inputs`.
    fn entries(&self) -> &[UtxoEntry];

    /// Returns the `(input, utxo_entry)` pair at `index`, if present.
    fn populated_input(&self, index: usize) -> Option<(&TransactionInput, &UtxoEntry)> {
        let input = self.tx().inputs.get(index)?;
        let entry = self.entries().get(index)?;
        Some((input, entry))
    }

    /// Returns the cached [`TransactionId`].
    fn id(&self) -> TransactionId {
        self.tx().id()
    }

    /// Returns `true` if the underlying transaction is coinbase.
    fn is_coinbase(&self) -> bool {
        self.tx().is_coinbase()
    }
}

/// Immutable transaction paired with validated 1:1 spent [`UtxoEntry`] values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopulatedTransaction<'a> {
    tx: &'a Transaction,
    entries: Vec<UtxoEntry>,
}

impl<'a> PopulatedTransaction<'a> {
    /// Pairs `tx` with `entries`, failing closed if input/entry counts differ.
    pub fn try_new(tx: &'a Transaction, entries: Vec<UtxoEntry>) -> Result<Self, TxError> {
        if tx.inputs.len() != entries.len() {
            return Err(TxError::MismatchedInputEntries);
        }
        Ok(Self { tx, entries })
    }
}

impl VerifiableTransaction for PopulatedTransaction<'_> {
    fn tx(&self) -> &Transaction {
        self.tx
    }

    fn entries(&self) -> &[UtxoEntry] {
        &self.entries
    }
}

/// Mutable transaction paired with optional UTXO entries for signing or validation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MutableTransaction {
    /// Underlying transaction being constructed or signed.
    pub tx: Transaction,
    /// Optional resolved UTXO entry for each input slot.
    pub entries: Vec<Option<UtxoEntry>>,
}

impl MutableTransaction {
    /// Wraps `tx` with `None` UTXO entry slots sized to `tx.inputs.len()`.
    pub fn from_tx(tx: Transaction) -> Self {
        let len = tx.inputs.len();
        Self {
            tx,
            entries: vec![None; len],
        }
    }

    /// Wraps `tx` with explicit `entries`.
    pub fn with_entries(tx: Transaction, entries: Vec<Option<UtxoEntry>>) -> Result<Self, TxError> {
        if tx.inputs.len() != entries.len() {
            return Err(TxError::MismatchedInputEntries);
        }
        Ok(Self { tx, entries })
    }

    /// Returns `true` when every input has a populated [`UtxoEntry`].
    pub fn is_verifiable(&self) -> bool {
        self.entries.len() == self.tx.inputs.len() && self.entries.iter().all(Option::is_some)
    }

    /// Converts into a [`PopulatedTransaction`] if all input UTXO entries are populated.
    pub fn as_verifiable(&self) -> Option<PopulatedTransaction<'_>> {
        if !self.is_verifiable() {
            return None;
        }
        let resolved: Vec<UtxoEntry> = self.entries.iter().filter_map(Clone::clone).collect();
        PopulatedTransaction::try_new(&self.tx, resolved).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_id_ignores_signature_script_malleability() {
        let outpoint = TransactionOutpoint::new(Hash::from_u64_word(7), 0);
        let input_a = TransactionInput::new(outpoint, vec![1, 2, 3], 0, 1);
        let input_b = TransactionInput::new(outpoint, vec![9, 9, 9, 9], 0, 2);
        let output = TransactionOutput::new(50_000, ScriptPublicKey::new(0, vec![0xaa; 34]));

        let tx_a = Transaction::new(
            TX_VERSION,
            vec![input_a],
            vec![output.clone()],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );
        let tx_b = Transaction::new(
            TX_VERSION,
            vec![input_b],
            vec![output],
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        assert_eq!(tx_a.id(), tx_b.id());
        assert_ne!(hashing::tx::hash(&tx_a), hashing::tx::hash(&tx_b));
    }

    #[test]
    fn populated_transaction_enforces_input_entry_alignment() {
        let outpoint = TransactionOutpoint::new(Hash::from_u64_word(1), 0);
        let tx = Transaction::new(
            TX_VERSION,
            vec![TransactionInput::new(outpoint, Vec::new(), 0, 1)],
            Vec::new(),
            0,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        );

        assert_eq!(
            PopulatedTransaction::try_new(&tx, Vec::new()),
            Err(TxError::MismatchedInputEntries)
        );

        let entry = UtxoEntry::new(100, ScriptPublicKey::default(), UNACCEPTED_DAA_SCORE, false);
        assert!(entry.is_unaccepted());
        let pop = PopulatedTransaction::try_new(&tx, vec![entry]).expect("valid populated tx");
        assert!(pop.populated_input(0).is_some());
        assert!(pop.populated_input(1).is_none());
    }
}
