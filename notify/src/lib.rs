//! Scoped event notification bus for `rusty-jio`.

pub mod notifier;
pub mod scope;

pub use notifier::{ListenerId, NotificationHub};
pub use scope::Scope;
