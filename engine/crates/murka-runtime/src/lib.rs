//! Platform-agnostic game player: `Player` owns the `Engine` and the `Renderer`, frame
//! timing, pause/resume and surface lifecycle, plus the `Platform` trait that hosts implement.
//!
//! Uses no platform APIs (no JNI, no winit). Empty skeleton (milestone M0).

// Keeps the dependency edges of ARCHITECTURE.md §4.2 in place until real code uses them.
use murka_core as _;
use murka_render as _;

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
        assert_eq!(murka_core::VERSION, VERSION);
        assert_eq!(murka_render::VERSION, VERSION);
    }
}
