use std::future::Future;
use std::sync::Arc;
use std::thread::JoinHandle;
use thiserror::Error;
use crate::core::Core;

#[derive(Error, Debug)]
pub enum ServiceError {
    #[error("Service {0} failed to start: {1}")]
    StartFailure(&'static str, String),

    #[error("Service {0} failed to stop: {1}")]
    StopFailure(&'static str, String),

    #[error("Service {0} already running")]
    AlreadyRunning(&'static str),

    #[error("Service {0} is not running")]
    NotRunning(&'static str),
}

/// The sync lifecycle trait implemented by node services.
pub trait Service: Send + Sync + 'static {
    fn ident(self: Arc<Self>) -> &'static str;
    fn start(self: Arc<Self>, core: Arc<Core>) -> Vec<JoinHandle<()>>;
    fn stop(self: Arc<Self>);
}

/// The lifecycle trait implemented by all long-running async node services.
pub trait AsyncService: Send + Sync + 'static {
    /// Human-readable identifier for logging and metrics.
    fn ident(&self) -> &'static str;

    /// Initiates service operations asynchronously.
    fn start(&self) -> impl Future<Output = Result<(), ServiceError>> + Send;

    /// Initiates graceful shutdown and waits for in-flight tasks to unwind.
    fn stop(&self) -> impl Future<Output = Result<(), ServiceError>> + Send;
}
