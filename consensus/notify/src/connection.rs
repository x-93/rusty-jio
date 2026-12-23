//! Connection handle for subscribing to consensus notifications.

use jio_utils::channel::Receiver;

use crate::notification::Notification;

pub struct ConsensusNotificationConnection {
    pub id: u64,
    pub receiver: Receiver<Notification>,
}
