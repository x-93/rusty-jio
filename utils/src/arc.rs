//! `Arc` convenience helpers.

use std::sync::Arc;

/// Extension trait for `Arc` conversion ergonomics.
pub trait ArcExtensions<T> {
    /// Clones the inner value if uniquely owned, or clones via `T::clone`.
    fn unwrap_or_clone(self) -> T;
}

impl<T: Clone> ArcExtensions<T> for Arc<T> {
    fn unwrap_or_clone(self) -> T {
        Arc::unwrap_or_clone(self)
    }
}
