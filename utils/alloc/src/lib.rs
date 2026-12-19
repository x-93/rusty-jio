//! Allocator configuration and memory accounting helpers for `rusty-jio`.

/// Returns the active allocator name.
pub const fn allocator_name() -> &'static str {
    "system"
}
