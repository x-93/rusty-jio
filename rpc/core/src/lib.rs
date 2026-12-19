//! Core RPC traits, error types, and wire models for `rusty-jio`.

pub mod api {
    pub mod rpc;
}
pub mod error;
pub mod model;

pub use api::rpc::RpcApi;
pub use error::{RpcError, RpcResult};
