//! Storage abstractions, key/cache helpers, and an in-memory backend for `rusty-jio`.

pub mod access;
pub mod cache;
pub mod db;
pub mod disk;
pub mod errors;
pub mod item;
pub mod key;
pub mod registry;
pub mod set_access;
pub mod utils;
pub mod writer;

pub use db::{BatchOp, KeyValueStore, MemoryStore, WriteBatch};
pub use disk::DiskStore;
pub use errors::DbError;
