//! Virtual processor pipeline stage.

pub mod errors;
#[cfg(test)]
pub mod test_block_builder;
#[cfg(test)]
pub mod tests;
pub mod utxo_validation;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, RwLock};

use jio_consensus_core::BlueWorkType;
use jio_consensus_core::block::Block;
use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::tx::{Transaction, TransactionOutpoint, UtxoEntry};
use jio_consensus_core::utxo::utxo_diff::UtxoDiff;
use jio_consensus_core::utxo::utxo_view::ComposedUtxoView;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::{Hash, blake3};
use jio_quhash::quhash384::hash_element;
use jio_quhash::{Digest384, QuHash384, QuHash384BatchUndo, QuHash384Error};

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use crate::model::stores::utxo_set::DbUtxoSetStore;
use crate::model::stores::virtual_state::VirtualState;
use crate::model::stores::{
    PersistedQuHash384Opening, VirtualTransition, commit_virtual_transition,
};
use crate::pipeline::virtual_processor::errors::VirtualProcessorError;
use crate::pipeline::virtual_processor::utxo_validation::resolve_mergeset_utxos_with_block_scores;
use crate::processes::coinbase::{calc_block_subsidy, validate_coinbase_transaction};
use crate::processes::difficulty::calc_next_difficulty_bits;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::past_median_time::calc_past_median_time;
use crate::processes::reachability::inquirer::ReachabilityInquirer;
use crate::processes::window::collect_dag_daa_and_pmt_windows;

/// Key in `utxo_diffs` storing the virtual mergeset tail diff applied above `virtual_selected_parent`.
/// Real block hashes cannot equal `Hash::ZERO` (and genesis hash is non-zero).
const VIRTUAL_TAIL_DIFF_KEY: Hash = Hash::ZERO;

/// BLAKE3 `derive_key` domain separator folding a 48-byte `QuHash384` commitment into 32 bytes.
const QUHASH384_COMMIT32_DOMAIN: &str = "rusty-jio.quhash384.commit32.v1";

/// Maximum number of selected-parent-chain [`QuHash384BatchUndo`] entries retained in memory.
///
/// Reorgs and sibling arrivals within this depth roll back and replay in `O(|reorg_diff|)`
/// time and memory with **zero** `QuHash384::clone()` calls.
pub const MAX_QUHASH384_UNDO_BLOCKS: usize = 64;

/// Single live [`QuHash384`] state paired with bounded `O(|diff|)` undo history.
///
/// Replaces `64 × O(|U|)` full-state checkpoint clones:
/// - `virtual_state` holds `state(vsp_block)` with the active virtual tail diff applied.
/// - `tail_undo` reverts `virtual_state` back to `state(vsp_block)` in `O(|tail_diff|)`.
/// - `chain_undos` stores per-block undo records along the active selected-parent chain
///   (stepping `block -> selected_parent(block)` in `O(|block_diff|)`), bounded by
///   [`MAX_QUHASH384_UNDO_BLOCKS`].
#[derive(Debug, Clone)]
pub struct VirtualQuHashState {
    /// Single live `QuHash384` commitment state (`state(vsp_block)` with tail diff applied).
    pub virtual_state: QuHash384,
    /// Active selected-parent block hash that `tail_undo` rolls back to.
    pub vsp_block: Hash,
    /// Undo batch reverting the active virtual mergeset tail diff back to `state(vsp_block)`.
    tail_undo: QuHash384BatchUndo,
    /// Bounded FIFO history of `(block_hash, undo_to_selected_parent)` along the active
    /// selected-parent chain (`back().0 == vsp_block` when non-empty).
    chain_undos: VecDeque<(Hash, QuHash384BatchUndo)>,
}

impl Default for VirtualQuHashState {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualQuHashState {
    /// Creates an empty [`VirtualQuHashState`] anchored at the empty `QuHash384` genesis state.
    pub fn new() -> Self {
        Self {
            virtual_state: QuHash384::new(),
            vsp_block: Hash::ZERO,
            tail_undo: Vec::new(),
            chain_undos: VecDeque::new(),
        }
    }

    /// Initializes from a one-time startup-seeded [`QuHash384`] state (legacy DB without opening).
    pub fn from_seeded(virtual_state: QuHash384) -> Self {
        Self {
            virtual_state,
            vsp_block: Hash::ZERO,
            tail_undo: Vec::new(),
            chain_undos: VecDeque::new(),
        }
    }

    /// Initializes from a verified persisted [`QuHash384`] state and its exact `tail_undo`.
    pub fn from_restored(
        virtual_state: QuHash384,
        vsp_block: Hash,
        tail_undo: QuHash384BatchUndo,
    ) -> Self {
        Self {
            virtual_state,
            vsp_block,
            tail_undo,
            chain_undos: VecDeque::new(),
        }
    }

    /// Returns the number of retained per-block undo entries (`<= MAX_QUHASH384_UNDO_BLOCKS`).
    pub fn undo_len(&self) -> usize {
        self.chain_undos.len()
    }

    fn can_unwind(&self, old_vsp: Hash, genesis: Hash, removed_steps: &[Hash]) -> bool {
        let same_origin = (old_vsp == Hash::ZERO || old_vsp == genesis)
            && (self.vsp_block == Hash::ZERO || self.vsp_block == genesis);
        if self.vsp_block != old_vsp && !same_origin {
            return false;
        }
        if removed_steps.len() > self.chain_undos.len() {
            return false;
        }
        for (idx, &expected) in removed_steps.iter().enumerate() {
            let Some(pos) = self.chain_undos.len().checked_sub(idx + 1) else {
                return false;
            };
            if self.chain_undos.get(pos).map(|(h, _)| *h) != Some(expected) {
                return false;
            }
        }
        true
    }

    fn push_chain_undo(&mut self, hash: Hash, genesis: Hash, undo: QuHash384BatchUndo) {
        if hash == Hash::ZERO || hash == genesis {
            return;
        }
        if self.chain_undos.len() >= MAX_QUHASH384_UNDO_BLOCKS {
            self.chain_undos.pop_front();
        }
        self.chain_undos.push_back((hash, undo));
    }
}

/// Candidate block metadata used for deterministic virtual parent selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualParentCandidate {
    /// Block hash of the candidate tip.
    pub hash: Hash,
    /// Cumulative blue work of the candidate tip.
    pub blue_work: BlueWorkType,
    /// Estimated additional mergeset size contributed by selecting this candidate.
    pub mergeset_size: u64,
    /// `true` if the candidate is invalid or outside the active pruning point future.
    pub is_pruned_or_invalid: bool,
}

/// Deterministically selects virtual parent hashes from `candidates`.
///
/// Deduplicates by hash, removes pruned/invalid entries, sorts descending by
/// `(blue_work, hash)` so the output is completely independent of input order,
/// always selects the heaviest valid candidate as `selected_parent`, and adds
/// additional candidates up to `max_block_parents` while cumulative mergeset
/// size stays within `mergeset_size_limit`.
pub fn pick_virtual_parents_ordered(
    candidates: &[VirtualParentCandidate],
    max_block_parents: usize,
    mergeset_size_limit: u64,
) -> Vec<Hash> {
    if max_block_parents == 0 {
        return Vec::new();
    }

    let mut seen = HashSet::with_capacity(candidates.len());
    let mut eligible: Vec<VirtualParentCandidate> = candidates
        .iter()
        .copied()
        .filter(|c| !c.is_pruned_or_invalid && seen.insert(c.hash))
        .collect();

    eligible.sort_unstable_by(|a, b| {
        b.blue_work
            .cmp(&a.blue_work)
            .then_with(|| b.hash.cmp(&a.hash))
    });

    let Some(first) = eligible.first().copied() else {
        return Vec::new();
    };

    let mut selected = Vec::with_capacity(eligible.len().min(max_block_parents));
    selected.push(first.hash);
    let mut accumulated_mergeset = 0_u64;

    for cand in eligible.into_iter().skip(1) {
        if selected.len() >= max_block_parents {
            break;
        }
        let next_mergeset = accumulated_mergeset.saturating_add(cand.mergeset_size);
        if next_mergeset > mergeset_size_limit {
            continue;
        }
        accumulated_mergeset = next_mergeset;
        selected.push(cand.hash);
    }

    selected
}

/// Selects bounded, deterministic virtual parents from `tips` using consensus stores.
///
/// Checks invalid status and pruning-point ancestry, sorts candidates descending by
/// `(blue_work, hash)`, caps count at `params.max_block_parents`, and enforces
/// `params.mergeset_size_limit` via incremental mergeset traversal relative to the
/// selected parent.
pub fn select_virtual_parents<S: KeyValueStore>(
    storage: &ConsensusStorage<S>,
    tips: &[Hash],
    params: &Params,
    pruning_point: Hash,
) -> Result<Vec<Hash>, VirtualProcessorError> {
    let max_parents = usize::from(params.max_block_parents);
    if max_parents == 0 {
        return Err(VirtualProcessorError::InvalidVirtualParents);
    }

    let check_pruning = pruning_point != Hash::ZERO && pruning_point != params.genesis.hash;
    let inquirer = ReachabilityInquirer::new(&storage.reachability);

    let mut seen = HashSet::with_capacity(tips.len());
    let mut candidates = Vec::with_capacity(tips.len());
    for &tip in tips {
        if !seen.insert(tip) {
            continue;
        }
        if matches!(storage.statuses.get(tip)?, Some(BlockStatus::StatusInvalid)) {
            continue;
        }
        if check_pruning && !inquirer.is_dag_ancestor_of(pruning_point, tip)? {
            continue;
        }
        let Some(gd) = storage.ghostdag.get(tip)? else {
            continue;
        };
        candidates.push((tip, gd.blue_work));
    }

    candidates.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let Some(&(selected_parent, _)) = candidates.first() else {
        return Err(VirtualProcessorError::InvalidVirtualParents);
    };

    let mut selected = Vec::with_capacity(candidates.len().min(max_parents));
    selected.push(selected_parent);

    let mergeset_limit = params.mergeset_size_limit;
    let mut merged: HashSet<Hash> = HashSet::new();
    let mut past_of_sp: HashSet<Hash> = HashSet::new();

    for &(cand, _) in candidates.iter().skip(1) {
        if selected.len() >= max_parents {
            break;
        }
        if merged.contains(&cand) || past_of_sp.contains(&cand) {
            continue;
        }
        if try_add_mergeset_candidate(
            storage,
            &inquirer,
            selected_parent,
            cand,
            mergeset_limit,
            &mut merged,
            &mut past_of_sp,
        )? {
            selected.push(cand);
        }
    }

    Ok(selected)
}

fn try_add_mergeset_candidate<S: KeyValueStore>(
    storage: &ConsensusStorage<S>,
    inquirer: &ReachabilityInquirer<'_, S>,
    selected_parent: Hash,
    candidate: Hash,
    mergeset_size_limit: u64,
    merged: &mut HashSet<Hash>,
    past_of_sp: &mut HashSet<Hash>,
) -> Result<bool, VirtualProcessorError> {
    if inquirer.is_dag_ancestor_of(candidate, selected_parent)? {
        past_of_sp.insert(candidate);
        return Ok(false);
    }

    let mut added: Vec<Hash> = Vec::new();
    let mut added_set: HashSet<Hash> = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back(candidate);
    added.push(candidate);
    added_set.insert(candidate);

    if (merged.len() as u64).saturating_add(added.len() as u64) > mergeset_size_limit {
        return Ok(false);
    }

    while let Some(current) = queue.pop_front() {
        let parents = storage.relations.get_parents(current)?;
        for parent in parents {
            if parent == selected_parent
                || merged.contains(&parent)
                || past_of_sp.contains(&parent)
                || added_set.contains(&parent)
            {
                continue;
            }
            if inquirer.is_dag_ancestor_of(parent, selected_parent)? {
                past_of_sp.insert(parent);
                continue;
            }
            if (merged.len() as u64).saturating_add(added.len() as u64 + 1) > mergeset_size_limit {
                return Ok(false);
            }
            added_set.insert(parent);
            added.push(parent);
            queue.push_back(parent);
        }
    }

    for hash in added {
        merged.insert(hash);
    }
    Ok(true)
}

/// Computes the selected-parent chain diff from `old_tip` to `new_tip`.
///
/// Returns `(removed, added)` where:
/// - `removed` lists blocks strictly above the fork point in rollback order (`old_tip -> ...`).
/// - `added` lists blocks strictly above the fork point in apply order (`... -> new_tip`).
pub fn compute_selected_chain_diff<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    old_tip: Hash,
    new_tip: Hash,
) -> Result<(Vec<Hash>, Vec<Hash>), VirtualProcessorError> {
    if old_tip == new_tip {
        return Ok((Vec::new(), Vec::new()));
    }

    let mut a = old_tip;
    let mut b = new_tip;
    let mut removed = Vec::new();
    let mut added = Vec::new();
    let mut seen_a = HashSet::new();
    let mut seen_b = HashSet::new();
    if a != Hash::ZERO {
        seen_a.insert(a);
    }
    if b != Hash::ZERO {
        seen_b.insert(b);
    }

    let fork = loop {
        if a == b {
            break a;
        }
        if a != Hash::ZERO && seen_b.contains(&a) {
            break a;
        }
        if b != Hash::ZERO && seen_a.contains(&b) {
            break b;
        }
        if a == Hash::ZERO && b == Hash::ZERO {
            break Hash::ZERO;
        }

        let a_score = if a == Hash::ZERO {
            None
        } else {
            Some(ghostdag.get(a)?.map_or(0, |gd| gd.blue_score))
        };
        let b_score = if b == Hash::ZERO {
            None
        } else {
            Some(ghostdag.get(b)?.map_or(0, |gd| gd.blue_score))
        };

        match (a_score, b_score) {
            (Some(sa), Some(sb)) if sa > sb => {
                removed.push(a);
                a = next_selected_parent(ghostdag, a)?;
                if a != Hash::ZERO && !seen_a.insert(a) {
                    return Err(VirtualProcessorError::CycleDetected(a));
                }
            }
            (Some(sa), Some(sb)) if sb > sa => {
                added.push(b);
                b = next_selected_parent(ghostdag, b)?;
                if b != Hash::ZERO && !seen_b.insert(b) {
                    return Err(VirtualProcessorError::CycleDetected(b));
                }
            }
            (Some(_), Some(_)) => {
                removed.push(a);
                a = next_selected_parent(ghostdag, a)?;
                if a != Hash::ZERO && !seen_a.insert(a) {
                    return Err(VirtualProcessorError::CycleDetected(a));
                }
                added.push(b);
                b = next_selected_parent(ghostdag, b)?;
                if b != Hash::ZERO && !seen_b.insert(b) {
                    return Err(VirtualProcessorError::CycleDetected(b));
                }
            }
            (Some(_), None) => {
                removed.push(a);
                a = next_selected_parent(ghostdag, a)?;
                if a != Hash::ZERO && !seen_a.insert(a) {
                    return Err(VirtualProcessorError::CycleDetected(a));
                }
            }
            (None, Some(_)) => {
                added.push(b);
                b = next_selected_parent(ghostdag, b)?;
                if b != Hash::ZERO && !seen_b.insert(b) {
                    return Err(VirtualProcessorError::CycleDetected(b));
                }
            }
            (None, None) => break Hash::ZERO,
        }
    };

    // Trim any blocks walked past the fork point when equal-score lockstep overshot.
    if let Some(pos) = removed.iter().position(|&h| h == fork) {
        removed.truncate(pos);
    }
    if let Some(pos) = added.iter().position(|&h| h == fork) {
        added.truncate(pos);
    }
    added.reverse();

    Ok((removed, added))
}

fn next_selected_parent<S: KeyValueStore>(
    ghostdag: &DbGhostdagStore<S>,
    hash: Hash,
) -> Result<Hash, VirtualProcessorError> {
    Ok(ghostdag
        .get(hash)?
        .map_or(Hash::ZERO, |gd| gd.selected_parent))
}

/// Returns the canonical GHOSTDAG mergeset excluding `selected_parent` (blues then reds).
fn mergeset_without_selected_parent(gd: &GhostdagData) -> Vec<Hash> {
    let mut seen = HashSet::with_capacity(gd.mergeset_size());
    seen.insert(gd.selected_parent);
    let mut out = Vec::with_capacity(gd.mergeset_size());
    for &h in gd.mergeset_blues.iter().chain(gd.mergeset_reds.iter()) {
        if h != Hash::ZERO && seen.insert(h) {
            out.push(h);
        }
    }
    out
}

/// Folds a 48-byte [`Digest384`] `QuHash384` commitment into a 32-byte block/state [`Hash`]
/// via domain-separated BLAKE3, keeping header and wire formats unchanged.
pub fn quhash384_commit32(digest: &Digest384) -> Hash {
    let mut hasher = blake3::Hasher::new_derive_key(QUHASH384_COMMIT32_DOMAIN);
    hasher.update(digest);
    Hash::from_bytes(*hasher.finalize().as_bytes())
}

/// Encodes `(outpoint, entry)` into the canonical byte layout hashed by [`QuHash384`].
///
/// Field order:
/// - `outpoint.transaction_id` (32 bytes)
/// - `outpoint.index` (`u32` LE)
/// - `entry.amount` (`u64` LE)
/// - `entry.block_daa_score` (`u64` LE)
/// - `entry.is_coinbase` (`u8`: `0` or `1`)
/// - `entry.script_public_key.version` (`u16` LE)
/// - `script.len()` (`u32` LE)
/// - `script` bytes
pub fn encode_utxo_for_quhash384(outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Vec<u8> {
    let script = entry.script_public_key.script();
    let script_len = u32::try_from(script.len()).unwrap_or(u32::MAX);
    let mut buf = Vec::with_capacity(32 + 4 + 8 + 8 + 1 + 2 + 4 + script.len());
    buf.extend_from_slice(outpoint.transaction_id.as_ref());
    buf.extend_from_slice(&outpoint.index.to_le_bytes());
    buf.extend_from_slice(&entry.amount.to_le_bytes());
    buf.extend_from_slice(&entry.block_daa_score.to_le_bytes());
    buf.push(u8::from(entry.is_coinbase));
    buf.extend_from_slice(&entry.script_public_key.version.to_le_bytes());
    buf.extend_from_slice(&script_len.to_le_bytes());
    buf.extend_from_slice(script);
    buf
}

fn cmp_outpoint(a: &TransactionOutpoint, b: &TransactionOutpoint) -> std::cmp::Ordering {
    a.transaction_id
        .cmp(&b.transaction_id)
        .then_with(|| a.index.cmp(&b.index))
}

/// Applies `diff` to `qh` in Paper §6.1 deterministic canonical order, returning a
/// [`QuHash384BatchUndo`] for strictly `O(|diff|)` zero-hash rollback:
/// 1. Net removals (skipping identical `(outpoint, entry)` no-op pairs), sorted ascending by
///    `(outpoint.transaction_id, outpoint.index)`.
/// 2. Net additions, sorted ascending by `(outpoint.transaction_id, outpoint.index)`.
///
/// If an error occurs midway, already-applied entries in this call are rolled back before
/// returning `Err`.
pub fn apply_utxo_diff_to_quhash384_with_undo(
    qh: &mut QuHash384,
    diff: &UtxoDiff,
) -> Result<QuHash384BatchUndo, QuHash384Error> {
    let mut removals: Vec<(&TransactionOutpoint, &UtxoEntry)> = diff
        .remove
        .iter()
        .filter(|(op, entry)| diff.add.get(*op) != Some(*entry))
        .collect();
    let mut additions: Vec<(&TransactionOutpoint, &UtxoEntry)> = diff
        .add
        .iter()
        .filter(|(op, entry)| diff.remove.get(*op) != Some(*entry))
        .collect();

    removals.sort_unstable_by(|(a, _), (b, _)| cmp_outpoint(a, b));
    additions.sort_unstable_by(|(a, _), (b, _)| cmp_outpoint(a, b));

    let mut batch_undo = Vec::with_capacity(removals.len().saturating_add(additions.len()));
    for (outpoint, entry) in removals {
        let digest = hash_element(&encode_utxo_for_quhash384(outpoint, entry));
        match qh.remove_digest_with_undo(&digest) {
            Ok((_c, undo)) => batch_undo.push(undo),
            Err(err) => {
                let _ = qh.rollback_batch(batch_undo);
                return Err(err);
            }
        }
    }
    for (outpoint, entry) in additions {
        let digest = hash_element(&encode_utxo_for_quhash384(outpoint, entry));
        match qh.insert_digest_with_undo(digest) {
            Ok((_c, undo)) => batch_undo.push(undo),
            Err(err) => {
                let _ = qh.rollback_batch(batch_undo);
                return Err(err);
            }
        }
    }
    Ok(batch_undo)
}

/// Applies `diff` to `qh` in Paper §6.1 deterministic canonical order (discarding undo data).
pub fn apply_utxo_diff_to_quhash384(
    qh: &mut QuHash384,
    diff: &UtxoDiff,
) -> Result<(), QuHash384Error> {
    apply_utxo_diff_to_quhash384_with_undo(qh, diff).map(|_| ())
}

fn restore_previous_quhash_state(
    qh: &mut VirtualQuHashState,
    saved_vsp_block: Hash,
    genesis: Hash,
    applied_tail_undo: QuHash384BatchUndo,
    applied_added: Vec<(Hash, QuHash384BatchUndo)>,
    removed_diffs: &[(Hash, UtxoDiff)],
    old_tail_diff: &UtxoDiff,
) -> Result<(), QuHash384Error> {
    if !applied_tail_undo.is_empty() {
        qh.virtual_state.rollback_batch(applied_tail_undo)?;
    }
    for (_h, undo) in applied_added.into_iter().rev() {
        qh.virtual_state.rollback_batch(undo)?;
    }
    for (h, diff) in removed_diffs.iter().rev() {
        let undo = apply_utxo_diff_to_quhash384_with_undo(&mut qh.virtual_state, diff)?;
        qh.push_chain_undo(*h, genesis, undo);
    }
    let tail_undo = apply_utxo_diff_to_quhash384_with_undo(&mut qh.virtual_state, old_tail_diff)?;
    qh.vsp_block = saved_vsp_block;
    qh.tail_undo = tail_undo;
    Ok(())
}

/// Seeds a [`QuHash384`] state from `entries` sorted ascending by `(transaction_id, index)`.
pub fn seed_quhash384_from_entries(
    mut entries: Vec<(TransactionOutpoint, UtxoEntry)>,
) -> Result<QuHash384, QuHash384Error> {
    entries.sort_unstable_by(|(a, _), (b, _)| cmp_outpoint(a, b));
    let mut qh = QuHash384::new();
    for (outpoint, entry) in &entries {
        let digest = hash_element(&encode_utxo_for_quhash384(outpoint, entry));
        qh.insert_digest(digest)?;
    }
    Ok(qh)
}

/// Seeds a [`QuHash384`] state once from a persisted [`DbUtxoSetStore`] at startup.
///
/// Inserts live UTXOs sorted ascending by `(outpoint.transaction_id, outpoint.index)`.
pub fn seed_quhash384_from_utxo_set<S: KeyValueStore>(
    utxo_set: &DbUtxoSetStore<S>,
) -> Result<QuHash384, DbError> {
    let entries = utxo_set.entries()?;
    seed_quhash384_from_entries(entries).map_err(|err| DbError::Backend(err.to_string()))
}

/// Resolves UTXO transitions, updates [`QuHash384`] canonically, and advances [`VirtualState`].
pub struct VirtualProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
    quhash: &'a RwLock<VirtualQuHashState>,
}

impl<'a, S: KeyValueStore> VirtualProcessor<'a, S> {
    pub const fn new(
        storage: &'a ConsensusStorage<S>,
        params: &'a Params,
        quhash: &'a RwLock<VirtualQuHashState>,
    ) -> Self {
        Self {
            storage,
            params,
            quhash,
        }
    }

    /// Resolves `block`'s mergeset UTXO diff relative to its selected parent, validates coinbase,
    /// selects bounded deterministic virtual parents, applies any reorg rollback/apply to
    /// `utxo_set` & `quhash`, and returns the authoritative updated [`VirtualState`].
    pub fn process_block(
        &self,
        block: &Block,
        ghostdag_data: &GhostdagData,
    ) -> Result<VirtualState, ConsensusError> {
        self.process_block_with_pruning_point(block, ghostdag_data, self.params.genesis.hash)
    }

    /// Same as [`Self::process_block`], filtering virtual parent candidates against `pruning_point`.
    pub fn process_block_with_pruning_point(
        &self,
        block: &Block,
        ghostdag_data: &GhostdagData,
        pruning_point: Hash,
    ) -> Result<VirtualState, ConsensusError> {
        let hash = block.header.hash;
        let parents = block.header.direct_parents();
        let old_vs = self.storage.virtual_state.get()?.unwrap_or_default();
        let old_vsp = old_vs.ghostdag_data.selected_parent;
        let old_virtual_mergeset = mergeset_without_selected_parent(&old_vs.ghostdag_data);
        let old_tail_diff = self
            .storage
            .utxo_diffs
            .get(VIRTUAL_TAIL_DIFF_KEY)?
            .unwrap_or_default();

        // 1. Compute base diff from the currently persisted virtual UTXO set to `block`'s selected parent.
        let base_to_block_sp = self.diff_from_virtual_to_chain_block(
            old_vsp,
            &old_tail_diff,
            ghostdag_data.selected_parent,
        )?;

        // 2. Resolve `block`'s canonical mergeset (mergeset blues \ {sp}, reds, then `block`) in memory.
        //    Derive past-median-time deterministically from `ghostdag_data.selected_parent` (never from
        //    the arrival-order-dependent `old_vs.past_median_time`).
        let block_sp = ghostdag_data.selected_parent;
        let block_sp_daa = if block_sp == Hash::ZERO {
            0
        } else {
            self.storage
                .headers
                .get_compact(block_sp)?
                .ok_or(VirtualProcessorError::MissingBlockData(block_sp))?
                .daa_score
        };
        let block_pmt = self.compute_past_median_time(block_sp, block_sp_daa)?;

        let mut block_mergeset_hashes = mergeset_without_selected_parent(ghostdag_data);
        block_mergeset_hashes.retain(|&h| h != hash && h != self.params.genesis.hash);
        let mut block_mergeset_owned: Vec<(Hash, Vec<Transaction>, u64)> =
            Vec::with_capacity(block_mergeset_hashes.len() + 1);
        for h in block_mergeset_hashes {
            let txs = self
                .storage
                .block_txs
                .get(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?;
            let daa = self
                .storage
                .headers
                .get_compact(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?
                .daa_score;
            block_mergeset_owned.push((h, txs, daa));
        }
        block_mergeset_owned.push((hash, block.transactions.clone(), block.header.daa_score));

        let block_mergeset_refs: Vec<(Hash, &[Transaction], u64)> = block_mergeset_owned
            .iter()
            .map(|(h, txs, daa)| (*h, txs.as_slice(), *daa))
            .collect();
        let block_base_view = ComposedUtxoView::new(&*self.storage.utxo_set, &base_to_block_sp);
        let resolution = match resolve_mergeset_utxos_with_block_scores(
            &block_base_view,
            &block_mergeset_refs,
            block_pmt,
            self.params.coinbase_maturity,
        ) {
            Ok(res) => res,
            Err(err) => {
                if err.is_validation_error() {
                    let _ = self.storage.statuses.set(hash, BlockStatus::StatusInvalid);
                }
                return Err(err.into());
            }
        };

        if let Some(coinbase_tx) = block.transactions.first() {
            let max_reward = calc_block_subsidy(self.params, block.header.daa_score)
                .saturating_add(resolution.total_fees);
            if let Err(err) =
                validate_coinbase_transaction(coinbase_tx, block.header.blue_score, max_reward)
            {
                let _ = self.storage.statuses.set(hash, BlockStatus::StatusInvalid);
                return Err(ConsensusError::Core(ConsensusCoreError::Coinbase(err)));
            }
        }

        // Persist per-block diff & acceptance data (relative to `ghostdag_data.selected_parent`)
        // without touching the live virtual `utxo_set` or `quhash`.
        self.storage
            .utxo_diffs
            .insert(hash, &resolution.utxo_diff)?;
        self.storage
            .acceptance_data
            .insert(hash, &resolution.acceptance_data)?;
        self.storage
            .statuses
            .set(hash, BlockStatus::StatusUTXOValid)?;

        // 3. Update active tips and pick bounded, deterministic virtual parents.
        let current_tips = self.storage.tips.add_tip(hash, parents)?;
        let virtual_parents =
            select_virtual_parents(self.storage, &current_tips, self.params, pruning_point)?;

        let virtual_gd = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.storage.ghostdag),
            Arc::clone(&self.storage.relations),
            Arc::clone(&self.storage.headers),
            Arc::clone(&self.storage.reachability),
        )
        .ghostdag(&virtual_parents)?;

        let new_vsp = virtual_gd.selected_parent;
        let new_virtual_mergeset = mergeset_without_selected_parent(&virtual_gd);

        // 4. Side-chain isolation: if neither `virtual_selected_parent` nor the canonical virtual
        // mergeset changed, do NOT mutate `utxo_set` or `quhash`.
        if new_vsp == old_vsp && new_virtual_mergeset == old_virtual_mergeset {
            let next_vs = VirtualState {
                parents: virtual_parents,
                daa_score: old_vs.daa_score,
                bits: old_vs.bits,
                past_median_time: old_vs.past_median_time,
                ghostdag_data: virtual_gd,
                utxo_commitment: old_vs.utxo_commitment,
            };
            self.storage.virtual_state.set(&next_vs)?;
            return Ok(next_vs);
        }

        // 5. Reorg / virtual transition: roll back old tail + removed chain blocks, apply added
        // chain blocks up to `new_vsp`, then resolve the new virtual mergeset tail in GHOSTDAG order.
        let chain_delta_diff =
            self.diff_from_virtual_to_chain_block(old_vsp, &old_tail_diff, new_vsp)?;

        let (virtual_daa, virtual_bits, virtual_pmt) =
            self.compute_virtual_window_state(new_vsp, &old_vs)?;

        let mut tail_owned: Vec<(Hash, Vec<Transaction>, u64)> =
            Vec::with_capacity(new_virtual_mergeset.len());
        for &h in &new_virtual_mergeset {
            if h == self.params.genesis.hash {
                continue;
            }
            let txs = self
                .storage
                .block_txs
                .get(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?;
            let daa = self
                .storage
                .headers
                .get_compact(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?
                .daa_score;
            tail_owned.push((h, txs, daa));
        }
        let tail_refs: Vec<(Hash, &[Transaction], u64)> = tail_owned
            .iter()
            .map(|(h, txs, daa)| (*h, txs.as_slice(), *daa))
            .collect();
        let new_vsp_view = ComposedUtxoView::new(&*self.storage.utxo_set, &chain_delta_diff);
        let tail_resolution = resolve_mergeset_utxos_with_block_scores(
            &new_vsp_view,
            &tail_refs,
            virtual_pmt,
            self.params.coinbase_maturity,
        )?;
        let new_tail_diff = tail_resolution.utxo_diff;
        let net_virtual_diff = chain_delta_diff
            .with_diff(&new_tail_diff)
            .map_err(VirtualProcessorError::from)?;

        let tail_diff_opt = if new_tail_diff.add.is_empty() && new_tail_diff.remove.is_empty() {
            None
        } else {
            Some(&new_tail_diff)
        };
        let genesis = self.params.genesis.hash;

        // Compute canonical paper-spec QuHash384 commitment using a single live state +
        // bounded O(|diff|) `QuHash384BatchUndo` history (zero `QuHash384::clone()` on the hot path).
        // Guarantees identical `QuHash384` queues across arrival orders (`[A, B]` vs `[B, A]`)
        // and reorgs within `MAX_QUHASH384_UNDO_BLOCKS`.
        let (removed_raw, added_raw) =
            compute_selected_chain_diff(&self.storage.ghostdag, old_vsp, new_vsp)?;
        let removed_steps: Vec<Hash> = removed_raw
            .into_iter()
            .filter(|&h| h != Hash::ZERO && h != genesis)
            .collect();
        let added_steps: Vec<Hash> = added_raw
            .into_iter()
            .filter(|&h| h != Hash::ZERO && h != genesis)
            .collect();

        // Pre-load diffs BEFORE mutating the live `QuHash384` state.
        let mut added_diffs: Vec<(Hash, UtxoDiff)> = Vec::with_capacity(added_steps.len());
        for &h in &added_steps {
            let diff = self
                .storage
                .utxo_diffs
                .get(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?;
            added_diffs.push((h, diff));
        }

        let mut qh_guard = self.quhash.write().map_err(|_| DbError::LockPoisoned)?;
        let can_unwind = qh_guard.can_unwind(old_vsp, genesis, &removed_steps);

        if can_unwind {
            // Pre-load removed diffs strictly for rollback restoration if `commit_virtual_transition` fails.
            let mut removed_diffs: Vec<(Hash, UtxoDiff)> = Vec::with_capacity(removed_steps.len());
            for &h in &removed_steps {
                let diff = self
                    .storage
                    .utxo_diffs
                    .get(h)?
                    .ok_or(VirtualProcessorError::MissingBlockData(h))?;
                removed_diffs.push((h, diff));
            }

            let saved_vsp_block = qh_guard.vsp_block;
            let saved_tail_undo = std::mem::take(&mut qh_guard.tail_undo);

            // 1. Roll back active virtual tail diff back to `state(old_vsp)` (O(|tail_diff|), 0 hashes).
            if let Err(err) = qh_guard.virtual_state.rollback_batch(saved_tail_undo) {
                return Err(
                    VirtualProcessorError::Database(DbError::Backend(err.to_string())).into(),
                );
            }

            // 2. Pop and roll back `removed_steps` (`old_vsp -> ... -> fork`, O(|removed_diffs|), 0 hashes).
            let mut popped_count = 0_usize;
            for &h in &removed_steps {
                if let Some((popped_hash, undo)) = qh_guard.chain_undos.pop_back() {
                    if popped_hash != h {
                        qh_guard.chain_undos.push_back((popped_hash, undo));
                        let _ = restore_previous_quhash_state(
                            &mut qh_guard,
                            saved_vsp_block,
                            genesis,
                            Vec::new(),
                            Vec::new(),
                            removed_diffs.get(..popped_count).unwrap_or(&[]),
                            &old_tail_diff,
                        );
                        return Err(VirtualProcessorError::Database(DbError::Backend(
                            "quhash384 undo stack hash mismatch".to_string(),
                        ))
                        .into());
                    }
                    if let Err(err) = qh_guard.virtual_state.rollback_batch(undo) {
                        let _ = restore_previous_quhash_state(
                            &mut qh_guard,
                            saved_vsp_block,
                            genesis,
                            Vec::new(),
                            Vec::new(),
                            removed_diffs.get(..popped_count).unwrap_or(&[]),
                            &old_tail_diff,
                        );
                        return Err(
                            VirtualProcessorError::Database(DbError::Backend(err.to_string()))
                                .into(),
                        );
                    }
                    popped_count = popped_count.saturating_add(1);
                }
            }

            // 3. Apply `added_steps` forward in Paper §6.1 order, recording per-block undo batches.
            let mut applied_added: Vec<(Hash, QuHash384BatchUndo)> =
                Vec::with_capacity(added_diffs.len());
            for (h, diff) in &added_diffs {
                match apply_utxo_diff_to_quhash384_with_undo(&mut qh_guard.virtual_state, diff) {
                    Ok(undo) => applied_added.push((*h, undo)),
                    Err(err) => {
                        let _ = restore_previous_quhash_state(
                            &mut qh_guard,
                            saved_vsp_block,
                            genesis,
                            Vec::new(),
                            applied_added,
                            &removed_diffs,
                            &old_tail_diff,
                        );
                        return Err(
                            VirtualProcessorError::Database(DbError::Backend(err.to_string()))
                                .into(),
                        );
                    }
                }
            }

            // Snapshot `vsp_checkpoint` opening only when `tail_diff` is non-empty (zero clones).
            let vsp_checkpoint = if tail_diff_opt.is_some() {
                Some((
                    qh_guard.virtual_state.commitment(),
                    qh_guard.virtual_state.open(),
                ))
            } else {
                None
            };

            // 4. Apply `new_tail_diff` forward with undo.
            let applied_tail_undo = match apply_utxo_diff_to_quhash384_with_undo(
                &mut qh_guard.virtual_state,
                &new_tail_diff,
            ) {
                Ok(undo) => undo,
                Err(err) => {
                    let _ = restore_previous_quhash_state(
                        &mut qh_guard,
                        saved_vsp_block,
                        genesis,
                        Vec::new(),
                        applied_added,
                        &removed_diffs,
                        &old_tail_diff,
                    );
                    return Err(
                        VirtualProcessorError::Database(DbError::Backend(err.to_string())).into(),
                    );
                }
            };

            let next_digest = qh_guard.virtual_state.commitment();
            let new_commitment = quhash384_commit32(&next_digest);
            let persisted_opening = PersistedQuHash384Opening {
                digest: next_digest,
                opening: qh_guard.virtual_state.open(),
                vsp_checkpoint,
            };
            let next_vs = VirtualState {
                parents: virtual_parents,
                daa_score: virtual_daa,
                bits: virtual_bits,
                past_median_time: virtual_pmt,
                ghostdag_data: virtual_gd,
                utxo_commitment: new_commitment,
            };

            // 5. Commit all virtual stores atomically in a single `WriteBatch`; on error,
            //    revert live `QuHash384` cleanly back to the exact prior state.
            if let Err(db_err) = commit_virtual_transition(
                self.storage.store.as_ref(),
                &self.storage.utxo_set,
                &self.storage.utxo_diffs,
                &self.storage.utxo_commitments,
                &self.storage.virtual_state,
                &VirtualTransition {
                    net_virtual_diff: &net_virtual_diff,
                    tail_diff_key: VIRTUAL_TAIL_DIFF_KEY,
                    tail_diff: tail_diff_opt,
                    commitment_block: new_vsp,
                    utxo_commitment: new_commitment,
                    next_virtual_state: &next_vs,
                    quhash384_opening: Some(&persisted_opening),
                },
            ) {
                let _ = restore_previous_quhash_state(
                    &mut qh_guard,
                    saved_vsp_block,
                    genesis,
                    applied_tail_undo,
                    applied_added,
                    &removed_diffs,
                    &old_tail_diff,
                );
                return Err(db_err.into());
            }

            qh_guard.vsp_block = new_vsp;
            qh_guard.tail_undo = applied_tail_undo;
            for (h, undo) in applied_added {
                qh_guard.push_chain_undo(h, genesis, undo);
            }
            return Ok(next_vs);
        }

        // Fallback (legacy DB without opening, post-restart without vsp undo history, or reorg
        // deeper than MAX_QUHASH384_UNDO_BLOCKS): rebuild canonical sorted `QuHash384` for
        // `new_vsp` before touching live `qh_guard`.
        drop(qh_guard);
        let mut live_map: HashMap<TransactionOutpoint, UtxoEntry> =
            self.storage.utxo_set.entries()?.into_iter().collect();
        for op in chain_delta_diff.remove.keys() {
            live_map.remove(op);
        }
        for (op, entry) in &chain_delta_diff.add {
            live_map.insert(*op, entry.clone());
        }
        let mut rebuilt =
            seed_quhash384_from_entries(live_map.into_iter().collect()).map_err(|err| {
                VirtualProcessorError::Database(DbError::Backend(err.to_string()))
            })?;
        let vsp_checkpoint = if tail_diff_opt.is_some() {
            Some((rebuilt.commitment(), rebuilt.open()))
        } else {
            None
        };
        let tail_undo = apply_utxo_diff_to_quhash384_with_undo(&mut rebuilt, &new_tail_diff)
            .map_err(|err| VirtualProcessorError::Database(DbError::Backend(err.to_string())))?;
        let next_digest = rebuilt.commitment();
        let new_commitment = quhash384_commit32(&next_digest);
        let persisted_opening = PersistedQuHash384Opening {
            digest: next_digest,
            opening: rebuilt.open(),
            vsp_checkpoint,
        };
        let next_vs = VirtualState {
            parents: virtual_parents,
            daa_score: virtual_daa,
            bits: virtual_bits,
            past_median_time: virtual_pmt,
            ghostdag_data: virtual_gd,
            utxo_commitment: new_commitment,
        };
        commit_virtual_transition(
            self.storage.store.as_ref(),
            &self.storage.utxo_set,
            &self.storage.utxo_diffs,
            &self.storage.utxo_commitments,
            &self.storage.virtual_state,
            &VirtualTransition {
                net_virtual_diff: &net_virtual_diff,
                tail_diff_key: VIRTUAL_TAIL_DIFF_KEY,
                tail_diff: tail_diff_opt,
                commitment_block: new_vsp,
                utxo_commitment: new_commitment,
                next_virtual_state: &next_vs,
                quhash384_opening: Some(&persisted_opening),
            },
        )?;

        let mut qh = self.quhash.write().map_err(|_| DbError::LockPoisoned)?;
        qh.virtual_state = rebuilt;
        qh.vsp_block = new_vsp;
        qh.tail_undo = tail_undo;
        qh.chain_undos.clear();

        Ok(next_vs)
    }

    /// Computes past-median-time deterministically from `tip`'s selected-parent chain.
    fn compute_past_median_time(
        &self,
        tip: Hash,
        daa_score: u64,
    ) -> Result<u64, VirtualProcessorError> {
        if tip == Hash::ZERO {
            return Ok(self.params.genesis.timestamp);
        }
        let pmt_len = self.params.past_median_time_window_size(daa_score).max(1);
        let samples = collect_dag_daa_and_pmt_windows(
            &self.storage.headers,
            &self.storage.ghostdag,
            tip,
            0,
            pmt_len,
        )?;
        Ok(calc_past_median_time(
            &samples.pmt_timestamps,
            self.params.genesis.timestamp,
        ))
    }

    /// Computes `(daa_score, next_bits, past_median_time)` deterministically from `new_vsp`.
    fn compute_virtual_window_state(
        &self,
        new_vsp: Hash,
        old_vs: &VirtualState,
    ) -> Result<(u64, u32, u64), VirtualProcessorError> {
        if new_vsp == Hash::ZERO {
            return Ok((old_vs.daa_score, old_vs.bits, self.params.genesis.timestamp));
        }
        let vsp_compact = self
            .storage
            .headers
            .get_compact(new_vsp)?
            .ok_or(VirtualProcessorError::MissingBlockData(new_vsp))?;
        let pmt_len = self
            .params
            .past_median_time_window_size(vsp_compact.daa_score)
            .max(1);
        let daa_len = self
            .params
            .difficulty_window_size(vsp_compact.daa_score)
            .max(1);
        let samples = collect_dag_daa_and_pmt_windows(
            &self.storage.headers,
            &self.storage.ghostdag,
            new_vsp,
            daa_len,
            pmt_len,
        )?;
        let virtual_pmt =
            calc_past_median_time(&samples.pmt_timestamps, self.params.genesis.timestamp);
        let daa_count = samples
            .daa_timestamps
            .len()
            .min(samples.daa_targets.len())
            .min(daa_len);
        let virtual_bits = if daa_count >= 2 {
            let ts_slice = samples.daa_timestamps.get(..daa_count).unwrap_or(&[]);
            let tgt_slice = samples.daa_targets.get(..daa_count).unwrap_or(&[]);
            calc_next_difficulty_bits(
                ts_slice,
                tgt_slice,
                self.params.target_time_per_block,
                self.params.max_difficulty_target,
            )
            .unwrap_or(vsp_compact.bits)
        } else {
            vsp_compact.bits
        };
        Ok((vsp_compact.daa_score, virtual_bits, virtual_pmt))
    }

    /// Computes the net [`UtxoDiff`] transforming the currently persisted virtual `utxo_set`
    /// (`state(old_vsp) ⊕ old_tail_diff`) into `state(target_chain_block)`.
    fn diff_from_virtual_to_chain_block(
        &self,
        old_vsp: Hash,
        old_tail_diff: &UtxoDiff,
        target_chain_block: Hash,
    ) -> Result<UtxoDiff, VirtualProcessorError> {
        let genesis = self.params.genesis.hash;
        let (removed, added) =
            compute_selected_chain_diff(&self.storage.ghostdag, old_vsp, target_chain_block)?;

        let mut delta = old_tail_diff.reversed();
        for h in removed {
            if h == genesis || h == Hash::ZERO {
                continue;
            }
            let diff = self
                .storage
                .utxo_diffs
                .get(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?;
            delta.remove_diff_in_place(&diff)?;
        }
        for h in added {
            if h == genesis || h == Hash::ZERO {
                continue;
            }
            let diff = self
                .storage
                .utxo_diffs
                .get(h)?
                .ok_or(VirtualProcessorError::MissingBlockData(h))?;
            delta.with_diff_in_place(&diff)?;
        }
        Ok(delta)
    }
}
