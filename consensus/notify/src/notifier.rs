//! Consensus notifier broadcasting state transitions to registered collectors.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use jio_utils::channel::bounded;

use crate::collector::{ChannelCollector, NotificationCollector};
use crate::connection::ConsensusNotificationConnection;
use crate::notification::Notification;

pub struct ConsensusNotifier {
    next_id: AtomicU64,
    channel_capacity: usize,
    collectors: Mutex<Vec<(u64, Box<dyn NotificationCollector>)>>,
}

impl Default for ConsensusNotifier {
    fn default() -> Self {
        Self::new(256)
    }
}

impl ConsensusNotifier {
    pub fn new(channel_capacity: usize) -> Self {
        Self {
            next_id: AtomicU64::new(1),
            channel_capacity: channel_capacity.max(16),
            collectors: Mutex::new(Vec::new()),
        }
    }

    pub fn subscribe(&self) -> ConsensusNotificationConnection {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = bounded(self.channel_capacity);
        if let Ok(mut guard) = self.collectors.lock() {
            guard.push((id, Box::new(ChannelCollector::new(tx))));
        }
        ConsensusNotificationConnection { id, receiver: rx }
    }

    pub fn unsubscribe(&self, id: u64) {
        if let Ok(mut guard) = self.collectors.lock() {
            guard.retain(|(cid, _)| *cid != id);
        }
    }

    pub fn notify(&self, notification: Notification) {
        if let Ok(guard) = self.collectors.lock() {
            for (_, collector) in guard.iter() {
                collector.collect(notification.clone());
            }
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.collectors.lock() {
            guard.clear();
        }
    }
}
