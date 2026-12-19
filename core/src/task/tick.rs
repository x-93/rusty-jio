//! Periodic tick helper respecting cooperative [`ShutdownSignal`].

use std::thread;
use std::time::{Duration, Instant};

use crate::signals::ShutdownSignal;

/// Sleeps up to `interval` in short increments, returning `false` early if `shutdown` triggers.
pub fn wait_interval_or_shutdown(interval: Duration, shutdown: &ShutdownSignal) -> bool {
    let deadline = Instant::now() + interval;
    while !shutdown.is_triggered() {
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let step = (deadline - now).min(Duration::from_millis(25));
        thread::sleep(step);
    }
    false
}
