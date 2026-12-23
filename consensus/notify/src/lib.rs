//! Consensus event notifications and collector traits for `rusty-jio`.

pub mod collector;
pub mod connection;
pub mod notification;
pub mod notifier;
pub mod root;
pub mod service;

#[cfg(test)]
mod tests {
    use jio_consensus_core::Hash;

    use crate::notification::Notification;
    use crate::notifier::ConsensusNotifier;

    #[test]
    fn consensus_notifier_broadcasts_and_unsubscribes() {
        let notifier = ConsensusNotifier::new(16);
        let conn = notifier.subscribe();
        let hash = Hash::from_u64_word(7);
        notifier.notify(Notification::BlockAdded { hash });
        assert_eq!(
            conn.receiver.try_recv().unwrap(),
            Notification::BlockAdded { hash }
        );
        notifier.unsubscribe(conn.id);
        notifier.notify(Notification::NewBlockTemplate);
        assert!(conn.receiver.try_recv().is_err());
    }
}
