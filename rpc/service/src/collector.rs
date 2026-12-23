use std::sync::Arc;

use jio_notify::notifier::NotificationHub;

/// Collects and exposes node notification streams for RPC subscribers.
pub struct RpcNotificationCollector {
    hub: Arc<NotificationHub>,
}

impl RpcNotificationCollector {
    pub fn new(hub: Arc<NotificationHub>) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &Arc<NotificationHub> {
        &self.hub
    }
}
