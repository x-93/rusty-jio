//! Service lifecycle contract.

use crate::core::CoreError;

/// Lifecycle contract for managed node subsystems.
pub trait Service {
    /// Human-readable service identifier.
    fn name(&self) -> &'static str;

    /// Starts the service.
    fn start(&mut self) -> Result<(), CoreError>;

    /// Stops the service cleanly.
    fn stop(&mut self) -> Result<(), CoreError>;
}
