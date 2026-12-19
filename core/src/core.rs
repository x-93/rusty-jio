//! Core node configuration, error types, service orchestrator, and version metadata.

use std::fmt;
use std::path::PathBuf;

use crate::service::Service;
use crate::signals::ShutdownSignal;

/// Core runtime errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// A configuration field is invalid.
    InvalidConfig(&'static str),
    /// A service failed during lifecycle execution.
    ServiceFailed {
        /// Name of the failing service.
        service: String,
        /// Reason for failure.
        reason: String,
    },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
            Self::ServiceFailed { service, reason } => {
                write!(f, "service '{service}' failed: {reason}")
            }
        }
    }
}

impl std::error::Error for CoreError {}

/// Basic node runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreConfig {
    /// Logical network name (for example, `mainnet` or `testnet`).
    pub network_name: String,
    /// Directory used for persistent node state.
    pub data_dir: PathBuf,
}

impl CoreConfig {
    /// Validates basic runtime configuration invariants.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.network_name.trim().is_empty() {
            return Err(CoreError::InvalidConfig("network_name cannot be empty"));
        }
        Ok(())
    }
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            network_name: String::from("testnet"),
            data_dir: PathBuf::from(".rusty-jio"),
        }
    }
}

/// Manages ordered startup and reverse-order shutdown of node [`Service`] subsystems.
#[derive(Default)]
pub struct Core {
    config: CoreConfig,
    services: Vec<Box<dyn Service + Send + Sync>>,
    shutdown: ShutdownSignal,
    started_count: usize,
}

impl Core {
    /// Creates a new [`Core`] orchestrator after validating `config`.
    pub fn try_new(config: CoreConfig) -> Result<Self, CoreError> {
        config.validate()?;
        Ok(Self {
            config,
            services: Vec::new(),
            shutdown: ShutdownSignal::new(),
            started_count: 0,
        })
    }

    /// Returns the active [`CoreConfig`].
    pub const fn config(&self) -> &CoreConfig {
        &self.config
    }

    /// Returns a clone of the cooperative [`ShutdownSignal`].
    pub fn shutdown_signal(&self) -> ShutdownSignal {
        self.shutdown.clone()
    }

    /// Registers a managed [`Service`] in startup order.
    pub fn bind_service(&mut self, service: Box<dyn Service + Send + Sync>) {
        self.services.push(service);
    }

    /// Starts all registered services in registration order; rolls back already-started
    /// services in reverse order if any service fails to start.
    pub fn start(&mut self) -> Result<(), CoreError> {
        for idx in 0..self.services.len() {
            if let Err(err) = self.services[idx].start() {
                for rollback_idx in (0..idx).rev() {
                    let _ = self.services[rollback_idx].stop();
                }
                self.started_count = 0;
                return Err(err);
            }
            self.started_count = idx + 1;
        }
        Ok(())
    }

    /// Triggers shutdown and stops all started services in reverse (LIFO) order.
    pub fn stop(&mut self) -> Result<(), CoreError> {
        self.shutdown.trigger();
        let mut first_err: Option<CoreError> = None;
        for idx in (0..self.started_count).rev() {
            if let Err(err) = self.services[idx].stop()
                && first_err.is_none()
            {
                first_err = Some(err);
            }
        }
        self.started_count = 0;
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

/// Returns the crate version string.
pub const fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    struct MockService {
        name: &'static str,
        fail_start: bool,
        events: Arc<Mutex<Vec<String>>>,
    }

    impl Service for MockService {
        fn name(&self) -> &'static str {
            self.name
        }

        fn start(&mut self) -> Result<(), CoreError> {
            if self.fail_start {
                return Err(CoreError::ServiceFailed {
                    service: self.name.to_string(),
                    reason: String::from("injected failure"),
                });
            }
            self.events
                .lock()
                .expect("events")
                .push(format!("start:{}", self.name));
            Ok(())
        }

        fn stop(&mut self) -> Result<(), CoreError> {
            self.events
                .lock()
                .expect("events")
                .push(format!("stop:{}", self.name));
            Ok(())
        }
    }

    #[test]
    fn default_config_values() {
        let cfg = CoreConfig::default();
        assert_eq!(cfg.network_name, "testnet");
        assert_eq!(cfg.validate(), Ok(()));
        assert_ne!(version(), "");
    }

    #[test]
    fn rejects_empty_network_name() {
        let cfg = CoreConfig {
            network_name: String::from("   "),
            ..CoreConfig::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(CoreError::InvalidConfig("network_name cannot be empty"))
        );
    }

    #[test]
    fn core_starts_in_order_stops_in_reverse_and_rolls_back_on_error() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::try_new(CoreConfig::default()).expect("valid config");
        core.bind_service(Box::new(MockService {
            name: "db",
            fail_start: false,
            events: Arc::clone(&events),
        }));
        core.bind_service(Box::new(MockService {
            name: "consensus",
            fail_start: false,
            events: Arc::clone(&events),
        }));
        core.start().expect("start succeeds");
        core.stop().expect("stop succeeds");
        assert!(core.shutdown_signal().is_triggered());
        assert_eq!(
            *events.lock().expect("events"),
            vec!["start:db", "start:consensus", "stop:consensus", "stop:db"]
        );

        let rollback_events = Arc::new(Mutex::new(Vec::new()));
        let mut failing_core = Core::try_new(CoreConfig::default()).expect("valid config");
        failing_core.bind_service(Box::new(MockService {
            name: "db",
            fail_start: false,
            events: Arc::clone(&rollback_events),
        }));
        failing_core.bind_service(Box::new(MockService {
            name: "p2p",
            fail_start: true,
            events: Arc::clone(&rollback_events),
        }));
        assert!(failing_core.start().is_err());
        assert_eq!(
            *rollback_events.lock().expect("events"),
            vec!["start:db", "stop:db"]
        );
    }
}
