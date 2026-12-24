//! Reference wrapper abstractions.

use std::ops::Deref;
use std::sync::Arc;

/// Wrapper holding a borrowed reference, an [`Arc`], or an owned value.
#[derive(Debug, Clone)]
pub enum Refs<'a, T> {
    /// Borrowed reference.
    Ref(&'a T),
    /// Shared [`Arc`] reference.
    Arc(Arc<T>),
    /// Owned value.
    Owned(T),
}

impl<T> Deref for Refs<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Ref(r) => r,
            Self::Arc(a) => a,
            Self::Owned(v) => v,
        }
    }
}

impl<'a, T> From<&'a T> for Refs<'a, T> {
    fn from(value: &'a T) -> Self {
        Self::Ref(value)
    }
}

impl<T> From<Arc<T>> for Refs<'_, T> {
    fn from(value: Arc<T>) -> Self {
        Self::Arc(value)
    }
}

impl<T> From<T> for Refs<'_, T> {
    fn from(value: T) -> Self {
        Self::Owned(value)
    }
}
