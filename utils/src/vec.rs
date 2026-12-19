//! Vector utility helpers.

/// Extension trait for `Vec` deduplication and sizing.
pub trait VecExtensions<T> {
    /// Moves all elements from `other` into `self`, returning `self`.
    fn with_appended(self, other: &mut Self) -> Self;
}

impl<T> VecExtensions<T> for Vec<T> {
    fn with_appended(mut self, other: &mut Self) -> Self {
        self.append(other);
        self
    }
}
