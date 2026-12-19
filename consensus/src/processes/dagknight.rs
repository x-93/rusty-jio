//! DAGKNIGHT parameterless consensus ordering (Minimal k Majority Cluster).
//!
//! Instead of locking the network to a fixed worst-case `k` parameter, DAGKNIGHT
//! scans the live DAG topology for the smallest `k` whose `k`-cluster captures a
//! strict majority (>50%) of mergeset/window work, adapting automatically to real
//! network propagation latency without hard forks.

use jio_consensus_core::{BlueWorkType, KType};
use jio_database::db::KeyValueStore;
use jio_hashes::Hash;
use jio_math::Uint192;

use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use crate::model::stores::reachability::DbReachabilityStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::processes::ghostdag::protocol::GhostdagManager;

/// Adaptive DAGKNIGHT ordering engine over consensus stores.
#[derive(Debug)]
pub struct DagKnightManager<'a, S: KeyValueStore> {
    ghostdag: GhostdagManager<'a, S>,
}

impl<'a, S: KeyValueStore> DagKnightManager<'a, S> {
    /// Creates a [`DagKnightManager`] backed by `relations`, `reachability`, and `ghostdag` stores.
    pub const fn new(
        relations: &'a DbRelationsStore<S>,
        reachability: &'a DbReachabilityStore<S>,
        ghostdag: &'a DbGhostdagStore<S>,
    ) -> Self {
        Self {
            ghostdag: GhostdagManager::new(relations, reachability, ghostdag),
        }
    }

    /// Computes DAGKNIGHT ordering by finding the minimal `k <= max_k` whose blue cluster
    /// captures a strict majority of the mergeset block count / work.
    pub fn order_block(
        &self,
        parents: &[Hash],
        max_k: KType,
        block_work: BlueWorkType,
    ) -> Result<(KType, GhostdagData), ConsensusError> {
        if parents.is_empty() {
            let mut genesis = GhostdagManager::<S>::genesis_data();
            genesis.dagknight_k = Some(0);
            return Ok((0, genesis));
        }

        let mut last_data = None;
        for k in 0..=max_k {
            let mut data = self.ghostdag.ghostdag(parents, k, block_work)?;
            let blues = data.mergeset_blues.len();
            let reds = data.mergeset_reds.len();
            let total = blues + reds;
            // Minimal k where blues capture strict majority (>50%) of the mergeset.
            if blues * 2 > total {
                data.dagknight_k = Some(k);
                return Ok((k, data));
            }
            last_data = Some(data);
        }

        let mut fallback = last_data.unwrap_or_else(|| GhostdagData {
            blue_score: 0,
            blue_work: Uint192::ZERO,
            selected_parent: Hash::ZERO,
            mergeset_blues: Vec::new(),
            mergeset_reds: Vec::new(),
            blues_anticone_sizes: Vec::new(),
            dagknight_k: Some(max_k),
        });
        fallback.dagknight_k = Some(max_k);
        Ok((max_k, fallback))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use jio_database::cache::CachePolicy;
    use jio_database::db::MemoryStore;

    use super::*;
    use crate::processes::reachability::tree::ReachabilityTree;

    #[test]
    fn dagknight_adapts_k_from_zero_on_linear_chain_to_higher_on_parallel_tips() {
        let db = Arc::new(MemoryStore::new());
        let relations = DbRelationsStore::new(Arc::clone(&db), CachePolicy::default());
        let reachability = DbReachabilityStore::new(Arc::clone(&db), CachePolicy::default());
        let ghostdag = DbGhostdagStore::new(db, CachePolicy::default());

        let tree = ReachabilityTree::new(&reachability);
        let dk = DagKnightManager::new(&relations, &reachability, &ghostdag);

        let g = Hash::from_u64_word(1);
        tree.init_origin(g).expect("origin");
        relations.insert(g, &[]).expect("rel g");
        ghostdag
            .insert(g, &GhostdagManager::<MemoryStore>::genesis_data())
            .expect("gd g");

        // Linear child: k = 0 captures 100% majority.
        let a = Hash::from_u64_word(2);
        let (k_a, gd_a) = dk.order_block(&[g], 18, Uint192::ONE).expect("order a");
        assert_eq!(k_a, 0);
        assert_eq!(gd_a.dagknight_k, Some(0));
        assert_eq!(gd_a.blue_score, 1);
        tree.add_dag_block(a, gd_a.selected_parent, &[])
            .expect("reach a");
        relations.insert(a, &[g]).expect("rel a");
        ghostdag.insert(a, &gd_a).expect("gd a");

        // Create 3 parallel tips off genesis (b, c, d) competing alongside a.
        let mut tips = vec![a];
        for i in 3_u64..=5 {
            let tip = Hash::from_u64_word(i);
            let (_, gd_tip) = dk.order_block(&[g], 18, Uint192::ONE).expect("order tip");
            tree.add_dag_block(tip, gd_tip.selected_parent, &[])
                .expect("reach tip");
            relations.insert(tip, &[g]).expect("rel tip");
            ghostdag.insert(tip, &gd_tip).expect("gd tip");
            tips.push(tip);
        }

        // Merging 4 parallel tips requires k >= 2 for strict majority (> 2 of 4 tips).
        let (k_merge, gd_merge) = dk
            .order_block(&tips, 18, Uint192::ONE)
            .expect("order merge");
        assert!(k_merge >= 2);
        assert_eq!(gd_merge.dagknight_k, Some(k_merge));
        assert!(gd_merge.mergeset_blues.len() * 2 > tips.len());
    }
}
