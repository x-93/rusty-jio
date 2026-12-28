//! Post-quantum QuHash queue commitment primitives for `rusty-jio`.

pub mod lthash;
pub mod quhash384;
pub mod queue;

pub use lthash::{LTHASH_BYTES, LTHASH_LANES, LtHash};
pub use quhash384::{
    Digest384, QUHASH384_CLEANUP_BUDGET, QUHASH384_DIGEST_BYTES, QuHash384, QuHash384Error,
    QuHash384Event, QuHash384Opening,
};
pub use queue::{QuHash, QuHashError, QuHashSnapshot, QueueSlot};

/// Empty QuHash UTXO commitment placeholder (`ZERO_HASH`).
pub const EMPTY_QUHASH: jio_hashes::Hash = jio_hashes::ZERO_HASH;
