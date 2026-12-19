//! Core runtime abstractions, logging, signals, and task lifecycle for `rusty-jio`.

pub mod assert;
pub mod console;
pub mod core;
pub mod jiopad_env;
pub mod log;
pub mod panic;
pub mod service;
pub mod signals;
pub mod task;
pub mod time;

pub use core::{CoreConfig, CoreError, version};
pub use service::Service;
