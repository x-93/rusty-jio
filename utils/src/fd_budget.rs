use std::{
    ops::Deref,
    sync::atomic::{AtomicI32, Ordering},
};
use thiserror::Error;

static ACQUIRED_FD: AtomicI32 = AtomicI32::new(0);
#[derive(Debug)]
pub struct FDGuard(i32);

impl FDGuard {
    pub fn acquired(&self) -> i32 {
        self.0
    }
}

impl Deref for FDGuard {
    type Target = i32;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for FDGuard {
    fn drop(&mut self) {
        ACQUIRED_FD.fetch_sub(self.0, Ordering::SeqCst); // todo ordering??
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Error)]
#[error("Exceeded upper bound, acquired: {acquired}, limit: {limit}")]
pub struct Error {
    pub acquired: i32,
    pub limit: i32,
}

pub fn acquire_guard(value: i32) -> Result<FDGuard, Error> {
    ACQUIRED_FD.fetch_add(value, Ordering::SeqCst);
    Ok(FDGuard(value))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn try_set_fd_limit(limit: u64) -> std::io::Result<u64> {
    Ok(limit)
}

pub fn limit() -> i32 {
    8192
}

pub fn remainder() -> i32 {
    limit() - ACQUIRED_FD.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acquire_and_release_guards() {
        let guard = acquire_guard(30).unwrap();
        assert_eq!(guard.acquired(), 30);
        assert_eq!(ACQUIRED_FD.load(Ordering::Relaxed), 30);

        let err = acquire_guard(80).unwrap_err();
        assert_eq!(
            err,
            Error {
                acquired: 30,
                limit: 100
            }
        );
        assert_eq!(ACQUIRED_FD.load(Ordering::Relaxed), 30);

        drop(guard);
        assert_eq!(ACQUIRED_FD.load(Ordering::Relaxed), 0);

        let guard = acquire_guard(100).unwrap();
        assert_eq!(guard.acquired(), 100);
        assert_eq!(ACQUIRED_FD.load(Ordering::Relaxed), 100);
        drop(guard);
        assert_eq!(ACQUIRED_FD.load(Ordering::Relaxed), 0);

        let err = acquire_guard(101).unwrap_err();
        assert_eq!(
            err,
            Error {
                acquired: 0,
                limit: 100
            }
        );
    }
}
