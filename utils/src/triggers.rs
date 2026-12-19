//! One-shot and recurring synchronization triggers.

use std::sync::atomic::{AtomicBool, Ordering};

/// Thread-safe one-shot trigger flag.
#[derive(Debug, Default)]
pub struct SingleTrigger {
    triggered: AtomicBool,
}

impl SingleTrigger {
    /// Creates a new untriggered flag.
    pub const fn new() -> Self {
        Self {
            triggered: AtomicBool::new(false),
        }
    }

    /// Marks the trigger as fired; returns `true` on the first transition.
    pub fn trigger(&self) -> bool {
        !self.triggered.swap(true, Ordering::SeqCst)
    }

    /// Returns `true` if already triggered.
    pub fn is_triggered(&self) -> bool {
        self.triggered.load(Ordering::SeqCst)
    }
}
