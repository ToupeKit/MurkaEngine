//! `libmurka.so`, the native library of the Android player and editor: JNI entry points,
//! AAudio output, APK asset VFS, GL function loader and logcat logging.
//!
//! It only adapts Android to `murka-runtime`; engine logic lives elsewhere. Empty skeleton
//! (milestone M0): no JNI functions are exported yet.

// Keeps the dependency edges of ARCHITECTURE.md §4.2 in place until real code uses them.
use murka_audio as _;
use murka_core as _;
use murka_runtime as _;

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

    // All workspace crates share one version; a mismatch means a stale or foreign dependency.
    #[test]
    fn dependencies_share_workspace_version() {
        assert_eq!(murka_runtime::VERSION, VERSION);
        assert_eq!(murka_core::VERSION, VERSION);
        assert_eq!(murka_audio::VERSION, VERSION);
    }
}
