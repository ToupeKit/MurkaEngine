//! Audio decoding, `Mixer` (a pure function from commands to samples), command and event
//! queues, and music streaming.
//!
//! Contains no device output; AAudio and cpal backends live in the platform crates and call
//! `Mixer::render`. Empty skeleton (milestone M0).

/// Version of this crate (shared by the whole workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_triple() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }
}
