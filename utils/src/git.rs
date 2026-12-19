//! Build-time git metadata helpers.

/// Returns the short git commit identifier if embedded at build time.
pub fn short_version() -> &'static str {
    option_env!("VERGEN_GIT_SHA").unwrap_or("unknown")
}
