//! Panic hook helpers.

/// Installs a default panic hook that logs to stderr.
pub fn init_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        eprintln!("rusty-jio panic: {info}");
    }));
}
