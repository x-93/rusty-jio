use std::sync::mpsc;

use crate::api::notifications::Notification;

/// Unbounded notification channel sender/receiver pair for RPC subscribers.
pub fn notification_channel() -> (mpsc::Sender<Notification>, mpsc::Receiver<Notification>) {
    mpsc::channel()
}
