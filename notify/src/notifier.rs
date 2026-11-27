use crate::error::Error;

pub trait Notify<N> {
    fn notify(&self, notification: N) -> Result<(), Error>;
}
