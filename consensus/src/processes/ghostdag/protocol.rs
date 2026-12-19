//! GHOSTDAG k-cluster coloring and blue score / blue work calculation.

use std::collections::HashMap;

use jio_consensus_core::{BlueWorkType, KType};
use jio_database::db::KeyValueStore;
use jio_hashes::Hash;
use jio_math::Uint192;

use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use crate::model::stores::reachability::DbReachabilityStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::processes::ghostdag::mergeset::collect_mergeset;
use crate::processes::ghostdag::ordering::SortableBlock;
use crate::processes::reachability::inquirer::ReachabilityInquirer;

/// Computes GHOSTDAG coloring and accumulated blue work over consensus stores.
#[derive(Debug)]
pub struct GhostdagManager<'a, S: KeyValueStore> {
    relations: &'a DbRelationsStore<S>,
    reachability: &'a DbReachabilityStore<S>,
    ghostdag: &'a DbGhostdagStore<S>,
}

impl<'a, S: KeyValueStore> GhostdagManager<'a, S> {
    /// Creates a [`GhostdagManager`] backed by `relations`, `reachability`, and `ghostdag` stores.
    pub const fn new(
        relations: &'a DbRelationsStore<S>,
        reachability: &'a DbReachabilityStore<S>,
        ghostdag: &'a DbGhostdagStore<S>,
    ) -> Self {
        Self {
            relations,
            reachability,
            ghostdag,
        }
    }

    /// Returns the canonical genesis [`GhostdagData`].
    pub fn genesis_data() -> GhostdagData {
        GhostdagData {
            blue_score: 0,
            blue_work: Uint192::ZERO,
            selected_parent: Hash::ZERO,
            mergeset_blues: Vec::new(),
            mergeset_reds: Vec::new(),
            blues_anticone_sizes: Vec::new(),
            dagknight_k: None,
        }
    }

    /// Selects the parent with highest `blue_work` (tie-breaking by highest `SortableBlock` hash).
    pub fn find_selected_parent(&self, parents: &[Hash]) -> Result<Hash, ConsensusError> {
        let mut best: Option<SortableBlock> = None;
        for &p in parents {
            let data = self
                .ghostdag
                .get(p)?
                .ok_or(ConsensusError::MissingParent(p))?;
            let candidate = SortableBlock::new(p, data.blue_work);
            if best.is_none_or(|b| candidate > b) {
                best = Some(candidate);
            }
        }
        best.map(|b| b.hash).ok_or_else(|| {
            jio_consensus_core::errors::consensus::ConsensusCoreError::MissingParents.into()
        })
    }

    /// Computes [`GhostdagData`] for a block with `parents`, `k`, and individual `block_work`.
    pub fn ghostdag(
        &self,
        parents: &[Hash],
        k: KType,
        block_work: BlueWorkType,
    ) -> Result<GhostdagData, ConsensusError> {
        if parents.is_empty() {
            return Ok(Self::genesis_data());
        }

        let selected_parent = self.find_selected_parent(parents)?;
        let sp_data = self
            .ghostdag
            .get(selected_parent)?
            .ok_or(ConsensusError::MissingParent(selected_parent))?;

        let mergeset = collect_mergeset(
            self.relations,
            self.reachability,
            self.ghostdag,
            selected_parent,
            parents,
        )?;

        let inquirer = ReachabilityInquirer::new(self.reachability);
        let mut mergeset_blues = vec![selected_parent];
        let mut mergeset_reds = Vec::new();
        let mut blue_anticones: HashMap<Hash, KType> = HashMap::new();
        blue_anticones.insert(selected_parent, 0);

        let mut blue_score = sp_data.blue_score.saturating_add(1);
        let mut blue_work = sp_data
            .blue_work
            .checked_add(block_work)
            .unwrap_or(Uint192([u64::MAX; 3]));

        for candidate in mergeset {
            let mut candidate_anticone: KType = 0;
            let mut anticone_peers = Vec::new();
            let mut is_blue = true;

            // Check anticone against current mergeset blues and selected chain window.
            for &blue in &mergeset_blues {
                if !inquirer.is_dag_ancestor_of(blue, candidate.hash)? {
                    candidate_anticone = candidate_anticone.saturating_add(1);
                    if candidate_anticone > k {
                        is_blue = false;
                        break;
                    }
                    let peer_anticone = blue_anticones.get(&blue).copied().unwrap_or(0);
                    if peer_anticone.saturating_add(1) > k {
                        is_blue = false;
                        break;
                    }
                    anticone_peers.push(blue);
                }
            }

            if is_blue {
                // Also verify candidate does not violate k against recent selected-chain blues.
                let mut chain_cursor = sp_data.selected_parent;
                let mut steps = 0_usize;
                let max_chain_scan = usize::from(k).saturating_mul(2).max(16);
                while chain_cursor != Hash::ZERO && steps < max_chain_scan {
                    if inquirer.is_dag_ancestor_of(chain_cursor, candidate.hash)? {
                        break;
                    }
                    candidate_anticone = candidate_anticone.saturating_add(1);
                    if candidate_anticone > k {
                        is_blue = false;
                        break;
                    }
                    let Some(cursor_data) = self.ghostdag.get(chain_cursor)? else {
                        break;
                    };
                    chain_cursor = cursor_data.selected_parent;
                    steps += 1;
                }
            }

            if is_blue {
                for peer in anticone_peers {
                    let count = blue_anticones.entry(peer).or_insert(0);
                    *count = count.saturating_add(1);
                }
                blue_anticones.insert(candidate.hash, candidate_anticone);
                mergeset_blues.push(candidate.hash);
                blue_score = blue_score.saturating_add(1);

                let cand_data = self
                    .ghostdag
                    .get(candidate.hash)?
                    .ok_or(ConsensusError::MissingParent(candidate.hash))?;
                let cand_delta = cand_data
                    .blue_work
                    .checked_sub(
                        self.ghostdag
                            .get(cand_data.selected_parent)?
                            .map_or(Uint192::ZERO, |p| p.blue_work),
                    )
                    .unwrap_or(Uint192::ONE);
                blue_work = blue_work
                    .checked_add(cand_delta)
                    .unwrap_or(Uint192([u64::MAX; 3]));
            } else {
                mergeset_reds.push(candidate.hash);
            }
        }

        let blues_anticone_sizes = mergeset_blues
            .iter()
            .map(|h| (*h, blue_anticones.get(h).copied().unwrap_or(0)))
            .collect();

        Ok(GhostdagData {
            blue_score,
            blue_work,
            selected_parent,
            mergeset_blues,
            mergeset_reds,
            blues_anticone_sizes,
            dagknight_k: None,
        })
    }
}
