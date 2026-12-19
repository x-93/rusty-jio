//! Counting semaphore primitive with RAII permit guards.

use std::sync::atomic::{AtomicUsize, Ordering};

/// RAII permit guard that automatically releases a [`Semaphore`] permit on drop.
#[derive(Debug)]
pub struct SemaphorePermit<'a> {
    sem: &'a Semaphore,
}

impl Drop for SemaphorePermit<'_> {
    fn drop(&mut self) {
        self.sem.release();
    }
}

/// Minimal non-blocking counting semaphore.
#[derive(Debug)]
pub struct Semaphore {
    permits: AtomicUsize,
}

impl Semaphore {
    /// Creates a new semaphore with `permits` available permits.
    pub const fn new(permits: usize) -> Self {
        Self {
            permits: AtomicUsize::new(permits),
        }
    }

    /// Attempts to acquire one permit without blocking.
    pub fn try_acquire(&self) -> bool {
        let mut current = self.permits.load(Ordering::Relaxed);
        while let Some(next) = current.checked_sub(1) {
            match self.permits.compare_exchange_weak(
                current,
                next,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
        false
    }

    /// Attempts to acquire an RAII [`SemaphorePermit`] without blocking.
    pub fn try_acquire_permit(&self) -> Option<SemaphorePermit<'_>> {
        self.try_acquire().then_some(SemaphorePermit { sem: self })
    }

    /// Releases one permit back to the semaphore.
    pub fn release(&self) {
        self.permits.fetch_add(1, Ordering::Release);
    }

    /// Returns the number of currently available permits.
    pub fn available_permits(&self) -> usize {
        self.permits.load(Ordering::Relaxed)
    }
}
