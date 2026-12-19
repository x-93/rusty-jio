//! Consensus notifier dispatcher.

use crate::notification::Notification;

/// Dispatches consensus notifications to registered subscribers.
#[derive(Debug, Default)]
pub struct Notifier {
    emitted: usize,
}

impl Notifier {
    /// Records an emitted notification.
    pub fn notify(&mut self, _notification: Notification) {
        self.emitted += 1;
    }

    /// Returns total notifications emitted.
    pub const fn emitted(&self) -> usize {
        self.emitted
    }
}
