//! Root notification dispatcher bridging consensus to downstream subscribers.

use std::sync::Arc;

use crate::notifier::ConsensusNotifier;

#[derive(Clone)]
pub struct ConsensusNotifyRoot {
    pub notifier: Arc<ConsensusNotifier>,
}

impl ConsensusNotifyRoot {
    pub fn new(capacity: usize) -> Self {
        Self {
            notifier: Arc::new(ConsensusNotifier::new(capacity)),
        }
    }
}
