//! Cooperative worker thread runtime bound to a [`ShutdownSignal`].

use std::thread::{self, JoinHandle};

use crate::core::CoreError;
use crate::signals::ShutdownSignal;

/// Lightweight worker-thread runtime that tracks spawned threads and joins them on shutdown.
#[derive(Debug, Default)]
pub struct TaskRuntime {
    shutdown: ShutdownSignal,
    handles: Vec<JoinHandle<()>>,
}

impl TaskRuntime {
    /// Creates a new [`TaskRuntime`] sharing `shutdown`.
    pub fn new(shutdown: ShutdownSignal) -> Self {
        Self {
            shutdown,
            handles: Vec::new(),
        }
    }

    /// Returns a clone of the runtime's [`ShutdownSignal`].
    pub fn shutdown_signal(&self) -> ShutdownSignal {
        self.shutdown.clone()
    }

    /// Spawns a named worker thread receiving a clone of [`ShutdownSignal`].
    pub fn spawn<F>(&mut self, name: &str, f: F) -> Result<(), CoreError>
    where
        F: FnOnce(ShutdownSignal) + Send + 'static,
    {
        let signal = self.shutdown.clone();
        let handle = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || f(signal))
            .map_err(|err| CoreError::ServiceFailed {
                service: name.to_string(),
                reason: err.to_string(),
            })?;
        self.handles.push(handle);
        Ok(())
    }

    /// Signals shutdown and joins all spawned worker threads.
    pub fn shutdown_and_join(self) {
        self.shutdown.trigger();
        for handle in self.handles {
            let _ = handle.join();
        }
    }
}
