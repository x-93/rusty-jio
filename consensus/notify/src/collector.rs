//! Consensus notification collector trait and bounded channel collector.

use jio_utils::channel::Sender;

use crate::notification::Notification;

/// Receives consensus [`Notification`] events.
pub trait NotificationCollector: Send + Sync {
    fn collect(&self, notification: Notification);
}

/// Channel-backed [`NotificationCollector`].
pub struct ChannelCollector {
    sender: Sender<Notification>,
}

impl ChannelCollector {
    pub fn new(sender: Sender<Notification>) -> Self {
        Self { sender }
    }
}

impl NotificationCollector for ChannelCollector {
    fn collect(&self, notification: Notification) {
        let _ = self.sender.try_send(notification);
    }
}
