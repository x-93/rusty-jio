use std::ops::Deref;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Refs<'a, T> {
    Ref(&'a T),
    Arc(Arc<T>),
}

impl<'a, T> From<&'a T> for Refs<'a, T> {
    fn from(r: &'a T) -> Self {
        Refs::Ref(r)
    }
}

impl<'a, T> From<Arc<T>> for Refs<'a, T> {
    fn from(a: Arc<T>) -> Self {
        Refs::Arc(a)
    }
}

impl<'a, T> Deref for Refs<'a, T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        match self {
            Refs::Ref(r) => r,
            Refs::Arc(a) => a.as_ref(),
        }
    }
}
