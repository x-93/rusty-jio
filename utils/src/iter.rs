//! Iterator extension helpers.

/// Extension trait for iterators.
pub trait IterExtensions: Iterator + Sized {
    /// Collects items into a `Vec` with a known size hint.
    fn collect_vec(self) -> Vec<Self::Item> {
        self.collect()
    }
}

impl<I: Iterator> IterExtensions for I {}
