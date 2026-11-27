pub trait OptionExtensions<T> {
    fn is_none_or<P>(&self, predicate: P) -> bool
    where
        P: FnOnce(&T) -> bool;

    fn has_value_and<P>(&self, predicate: P) -> bool
    where
        P: FnOnce(&T) -> bool;
}

impl<T> OptionExtensions<T> for Option<T> {
    #[inline]
    fn is_none_or<P>(&self, predicate: P) -> bool
    where
        P: FnOnce(&T) -> bool,
    {
        match self {
            Some(x) => predicate(x),
            None => true,
        }
    }

    #[inline]
    fn has_value_and<P>(&self, predicate: P) -> bool
    where
        P: FnOnce(&T) -> bool,
    {
        match self {
            Some(x) => predicate(x),
            None => false,
        }
    }
}
