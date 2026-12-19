//! Notification subscription scopes.

/// Subscription filter scope for node event listeners.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Notify on every accepted block.
    BlockAdded,
    /// Notify on virtual DAA score changes.
    VirtualDaaScoreChanged,
    /// Notify on virtual selected chain updates.
    VirtualChainChanged,
}
