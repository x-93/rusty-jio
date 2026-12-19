//! Reference wrapper abstractions.

/// Wrapper holding either an owned or borrowed slice reference.
#[derive(Debug)]
pub enum Refs<'a, T> {
    /// Borrowed slice.
    Borrowed(&'a [T]),
    /// Owned vector.
    Owned(Vec<T>),
}

impl<T> Refs<'_, T> {
    /// Returns a slice view.
    pub fn as_slice(&self) -> &[T] {
        match self {
            Self::Borrowed(s) => s,
            Self::Owned(v) => v.as_slice(),
        }
    }
}
