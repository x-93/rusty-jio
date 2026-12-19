//! Slice conversion traits.

/// Borrowed slice abstraction.
pub trait AsSlice<T> {
    /// Returns the items as a slice.
    fn as_slice(&self) -> &[T];
}

impl<T> AsSlice<T> for Vec<T> {
    fn as_slice(&self) -> &[T] {
        self.as_slice()
    }
}
