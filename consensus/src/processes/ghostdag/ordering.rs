use std::cmp::Ordering;

use jio_consensus_core::BlueWorkType;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

use crate::{
    errors::ConsensusError,
    model::{
        services::reachability::ReachabilityService,
        stores::{
            ghostdag::GhostdagStoreReader, headers::HeaderStoreReader,
            relations::RelationsStoreReader,
        },
    },
};

use super::protocol::GhostdagManager;

#[derive(Eq, Clone, Serialize, Deserialize)]
pub struct SortableBlock {
    pub hash: Hash,
    pub blue_work: BlueWorkType,
}

impl SortableBlock {
    pub fn new(hash: Hash, blue_work: BlueWorkType) -> Self {
        Self { hash, blue_work }
    }
}

impl PartialEq for SortableBlock {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

impl PartialOrd for SortableBlock {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SortableBlock {
    fn cmp(&self, other: &Self) -> Ordering {
        self.blue_work
            .cmp(&other.blue_work)
            .then_with(|| self.hash.cmp(&other.hash))
    }
}

impl<T: GhostdagStoreReader, S: RelationsStoreReader, U: ReachabilityService, V: HeaderStoreReader>
    GhostdagManager<T, S, U, V>
{
    pub fn sort_blocks(
        &self,
        blocks: impl IntoIterator<Item = Hash>,
    ) -> Result<Vec<Hash>, ConsensusError> {
        let mut keyed: Vec<SortableBlock> = Vec::new();
        for hash in blocks {
            let blue_work = self.ghostdag_store.get_blue_work(hash)?;
            keyed.push(SortableBlock { hash, blue_work });
        }
        keyed.sort_unstable();
        Ok(keyed.into_iter().map(|b| b.hash).collect())
    }
}
