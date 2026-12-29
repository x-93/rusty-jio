//! Post-quantum QuHash queue commitment primitives for `rusty-jio`.

pub mod lthash;
pub mod queue;
pub mod quhash384;

pub use lthash::{LTHASH_BYTES, LTHASH_LANES, LtHash};
pub use queue::{QuHash, QuHashError, QuHashSnapshot, QueueSlot};
pub use quhash384::{
    Digest384, QUHASH384_CLEANUP_BUDGET, QUHASH384_DIGEST_BYTES, QuHash384, QuHash384BatchUndo,
    QuHash384Error, QuHash384Event, QuHash384Opening, QuHash384Undo, QuHash384UndoEvent,
};

/// Empty QuHash UTXO commitment placeholder (`ZERO_HASH`).
pub const EMPTY_QUHASH: jio_hashes::Hash = jio_hashes::ZERO_HASH;
