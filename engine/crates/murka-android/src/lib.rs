//! `libmurka.so`, the native library of the Android player (and later the editor): JNI entry
//! points, APK asset VFS, GL function loader and logcat logging (`docs/ARCHITECTURE.md` §13).
//! AAudio output arrives with sound (M11).
//!
//! It only adapts Android to `murka-runtime`; engine logic lives elsewhere. The modules
//! `assets`, `host` and `logcat` are platform-independent (and tested on the desktop);
//! `android` holds the JNI and NDK code and only exists in Android builds.

// Keeps the dependency edge of ARCHITECTURE.md §4.2 until the AAudio backend (M11) uses it.
use murka_audio as _;

pub mod assets;
pub mod host;
pub mod logcat;

#[cfg(target_os = "android")]
pub mod android;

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
