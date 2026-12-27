//! Virtual processor pipeline stage.

pub mod errors;
#[cfg(test)]
pub mod test_block_builder;
#[cfg(test)]
pub mod tests;
pub mod utxo_validation;

use std::collections::{HashSet, VecDeque};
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
use jio_hashes::Hash;
use jio_quhash::LtHash;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use crate::model::stores::utxo_set::DbUtxoSetStore;
use crate::model::stores::virtual_state::VirtualState;
use crate::model::stores::{VirtualTransition, commit_virtual_transition};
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

/// Encodes `(outpoint, entry)` into the canonical byte layout hashed by [`LtHash`].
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
pub fn encode_utxo_for_lthash(outpoint: &TransactionOutpoint, entry: &UtxoEntry) -> Vec<u8> {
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

/// Applies `diff` to `lthash` incrementally in `O(|diff|)` time and `O(1)` extra space.
///
/// Because [`LtHash`] is commutative, associative, and exactly invertible modulo `2^16`,
/// the resulting state depends strictly on the live UTXO multiset and is independent
/// of block arrival order or reorg history.
pub fn apply_utxo_diff_to_lthash(lthash: &mut LtHash, diff: &UtxoDiff) {
    for (outpoint, entry) in &diff.remove {
        lthash.remove_bytes(&encode_utxo_for_lthash(outpoint, entry));
    }
    for (outpoint, entry) in &diff.add {
        lthash.add_bytes(&encode_utxo_for_lthash(outpoint, entry));
    }
}

/// Seeds an [`LtHash`] state once from a persisted [`DbUtxoSetStore`] at startup.
///
/// Never call this per block — use [`apply_utxo_diff_to_lthash`] on `net_virtual_diff`.
pub fn seed_lthash_from_utxo_set<S: KeyValueStore>(
    utxo_set: &DbUtxoSetStore<S>,
) -> Result<LtHash, DbError> {
    let mut lthash = LtHash::new();
    for (outpoint, entry) in utxo_set.entries()? {
        lthash.add_bytes(&encode_utxo_for_lthash(&outpoint, &entry));
    }
    Ok(lthash)
}

/// Resolves UTXO transitions, updates [`LtHash`] incrementally, and advances [`VirtualState`].
pub struct VirtualProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
    lthash: &'a RwLock<LtHash>,
}

impl<'a, S: KeyValueStore> VirtualProcessor<'a, S> {
    pub const fn new(
        storage: &'a ConsensusStorage<S>,
        params: &'a Params,
        lthash: &'a RwLock<LtHash>,
    ) -> Self {
        Self {
            storage,
            params,
            lthash,
        }
    }

    /// Resolves `block`'s mergeset UTXO diff relative to its selected parent, validates coinbase,
    /// selects bounded deterministic virtual parents, applies any reorg rollback/apply to
    /// `utxo_set` & `lthash`, and returns the authoritative updated [`VirtualState`].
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
        // without touching the live virtual `utxo_set` or `lthash`.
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
        // mergeset changed, do NOT mutate `utxo_set` or `lthash`.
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

        // Compute updated order-independent post-quantum LtHash strictly from `net_virtual_diff`
        // in O(|net_virtual_diff|) time and O(1) space (2,048 B stack clone) before mutating any
        // store or live lock. Never scan or sort the full `utxo_set` during block processing.
        let mut next_lthash = self
            .lthash
            .read()
            .map_err(|_| DbError::LockPoisoned)?
            .clone();
        apply_utxo_diff_to_lthash(&mut next_lthash, &net_virtual_diff);
        let new_commitment = Hash::from_bytes(next_lthash.digest());

        let next_vs = VirtualState {
            parents: virtual_parents,
            daa_score: virtual_daa,
            bits: virtual_bits,
            past_median_time: virtual_pmt,
            ghostdag_data: virtual_gd,
            utxo_commitment: new_commitment,
        };
        let tail_diff_opt = if new_tail_diff.add.is_empty() && new_tail_diff.remove.is_empty() {
            None
        } else {
            Some(&new_tail_diff)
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
            },
        )?;

        // Swap live `lthash` strictly after the single atomic WriteBatch succeeds.
        {
            let mut lh = self.lthash.write().map_err(|_| DbError::LockPoisoned)?;
            *lh = next_lthash;
        }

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
