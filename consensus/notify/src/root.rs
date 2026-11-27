use crate::notification::Notification;
use async_channel::Sender;
use jio_notify::error::Error as NotificationError;
use jio_notify::notifier::Notify;

pub struct ConsensusNotificationRoot {
    sender: Sender<Notification>,
}

impl ConsensusNotificationRoot {
    pub fn new(sender: Sender<Notification>) -> Self {
        Self { sender }
    }

    pub fn sender(&self) -> &Sender<Notification> {
        &self.sender
    }
}

impl Notify<Notification> for ConsensusNotificationRoot {
    fn notify(&self, notification: Notification) -> Result<(), NotificationError> {
        self.sender
            .try_send(notification)
            .map_err(|_| NotificationError::ChannelClosed)
    }
}
