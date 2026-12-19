//! Consensus cache policy builder.

use jio_database::cache::CachePolicy;

/// Builds default consensus cache policies.
pub fn default_cache_policy() -> CachePolicy {
    CachePolicy::default()
}
