//! Async/background task service trait.

use crate::core::CoreError;

/// Managed background task service contract.
pub trait AsyncService: Send + Sync {
    /// Task service name.
    fn ident(&self) -> &'static str;

    /// Initializes the task service.
    fn init(&mut self) -> Result<(), CoreError>;
}
