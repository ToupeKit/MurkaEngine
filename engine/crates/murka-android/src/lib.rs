//! `libmurka.so`, the native library of the Android player and the editor: JNI entry points,
//! APK asset VFS, GL function loader and logcat logging (`docs/ARCHITECTURE.md` §13).
//! AAudio output (M11). M13.2: editor functions ([`editor`]), the run log of editor runs
//! ([`run_log`]) and the structured stop error ([`error_report`]). M15: game export and
//! keystores for the editor ([`export`], `docs/export.md` §13.1).
//!
//! It only adapts Android to `murka-runtime`; engine logic lives elsewhere. The modules
//! `assets`, `editor`, `error_report`, `export`, `host`, `logcat` and `run_log` are
//! platform-independent (and tested on the desktop); `android` holds the JNI and NDK code
//! and only exists in Android builds.

pub mod assets;
pub mod editor;
pub mod error_report;
pub mod export;
pub mod host;
pub mod logcat;
pub mod run_log;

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
