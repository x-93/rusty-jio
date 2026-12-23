//! Consensus internal service registry.

use std::sync::Arc;

use jio_database::db::KeyValueStore;

use crate::consensus::storage::ConsensusStorage;
use crate::model::services::reachability::ReachabilityService;
use crate::model::services::relations::RelationsService;
use crate::model::services::statuses::StatusesService;

/// Bundled consensus services shared across pipeline stages.
#[derive(Debug, Clone)]
pub struct ConsensusServices<S: KeyValueStore> {
    pub reachability: ReachabilityService<S>,
    pub relations: RelationsService<S>,
    pub statuses: StatusesService<S>,
}

impl<S: KeyValueStore> ConsensusServices<S> {
    /// Builds [`ConsensusServices`] backed by `storage`.
    pub fn new(storage: &ConsensusStorage<S>) -> Self {
        Self {
            reachability: ReachabilityService::new(Arc::clone(&storage.reachability)),
            relations: RelationsService::new(Arc::clone(&storage.relations)),
            statuses: StatusesService::new(Arc::clone(&storage.statuses)),
        }
    }
}
