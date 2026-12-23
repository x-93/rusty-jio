//! Core RPC traits, error types, wire models, conversions, and notification types for `rusty-jio`.

pub mod api;
pub mod convert;
pub mod error;
pub mod model;
pub mod notify;

pub use api::rpc::RpcApi;
pub use error::{RpcError, RpcResult};
