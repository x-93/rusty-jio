//! Dynamic `Any` downcasting helpers.

use std::any::Any;

/// Extension trait for downcasting trait objects.
pub trait AsAny: Any {
    /// Returns `&self` as `&dyn Any`.
    fn as_any(&self) -> &dyn Any;
}

impl<T: Any> AsAny for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
}
