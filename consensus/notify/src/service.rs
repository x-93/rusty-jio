//! `jio-core::Service` wrapper for [`ConsensusNotifier`].

use std::sync::Arc;

use jio_core::CoreError;
use jio_core::service::Service;

use crate::notifier::ConsensusNotifier;

pub struct ConsensusNotifyService {
    notifier: Arc<ConsensusNotifier>,
}

impl ConsensusNotifyService {
    pub fn new(notifier: Arc<ConsensusNotifier>) -> Self {
        Self { notifier }
    }

    pub fn notifier(&self) -> &Arc<ConsensusNotifier> {
        &self.notifier
    }
}

impl Service for ConsensusNotifyService {
    fn name(&self) -> &'static str {
        "consensus-notify"
    }

    fn start(&mut self) -> Result<(), CoreError> {
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CoreError> {
        self.notifier.clear();
        Ok(())
    }
}
