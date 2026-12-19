//! Option extension utilities.

/// Extension helpers for [`Option`].
pub trait OptionExtensions<T> {
    /// Returns `true` if `None` or predicate holds.
    fn is_none_or_matches(&self, f: impl FnOnce(&T) -> bool) -> bool;
}

impl<T> OptionExtensions<T> for Option<T> {
    fn is_none_or_matches(&self, f: impl FnOnce(&T) -> bool) -> bool {
        match self {
            None => true,
            Some(v) => f(v),
        }
    }
}
