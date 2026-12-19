//! Notification collector trait.

use crate::notification::Notification;

/// Receives emitted consensus notifications.
pub trait Collector: Send + Sync {
    /// Handles a single consensus [`Notification`].
    fn collect(&self, notification: Notification);
}
