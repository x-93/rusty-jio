//! Scoped notification hub and subscriber registry.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use jio_consensus_notify::notification::Notification;
use jio_utils::channel::{Receiver, Sender, bounded};

use crate::scope::Scope;

/// Unique subscriber identifier.
pub type ListenerId = u64;

#[derive(Debug)]
struct Subscriber {
    id: ListenerId,
    scope: Scope,
    sender: Sender<Notification>,
}

/// Thread-safe event broadcaster routing [`Notification`]s to matching [`Scope`] listeners.
#[derive(Debug, Default)]
pub struct NotificationHub {
    next_id: AtomicU64,
    subscribers: Mutex<Vec<Subscriber>>,
}

impl NotificationHub {
    /// Creates an empty [`NotificationHub`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a subscriber for `scope` with bounded queue `capacity`.
    pub fn subscribe(&self, scope: Scope, capacity: usize) -> (ListenerId, Receiver<Notification>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = bounded(capacity);
        if let Ok(mut guard) = self.subscribers.lock() {
            guard.push(Subscriber { id, scope, sender });
        }
        (id, receiver)
    }

    /// Removes subscriber `id`.
    pub fn unsubscribe(&self, id: ListenerId) {
        if let Ok(mut guard) = self.subscribers.lock() {
            guard.retain(|sub| sub.id != id);
        }
    }

    /// Broadcasts `notification` to all matching subscribers without blocking;
    /// drops closed subscribers automatically.
    pub fn notify(&self, scope: &Scope, notification: Notification) {
        if let Ok(mut guard) = self.subscribers.lock() {
            guard.retain(|sub| {
                if &sub.scope != scope {
                    return true;
                }
                !matches!(
                    sub.sender.try_send(notification.clone()),
                    Err(jio_utils::channel::ChannelError::Closed)
                )
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use jio_hashes::Hash;

    use super::*;

    #[test]
    fn hub_routes_scoped_notifications_and_unsubscribes() {
        let hub = NotificationHub::new();
        let (id1, rx1) = hub.subscribe(Scope::BlockAdded, 4);
        let (_id2, rx2) = hub.subscribe(Scope::VirtualDaaScoreChanged, 4);

        let note = Notification::BlockAdded {
            hash: Hash::from_u64_word(99),
        };
        hub.notify(&Scope::BlockAdded, note.clone());
        assert_eq!(rx1.try_recv(), Ok(note));
        assert!(rx2.try_recv().is_err());

        hub.unsubscribe(id1);
        hub.notify(
            &Scope::BlockAdded,
            Notification::BlockAdded {
                hash: Hash::from_u64_word(100),
            },
        );
        assert!(rx1.try_recv().is_err());
    }
}
