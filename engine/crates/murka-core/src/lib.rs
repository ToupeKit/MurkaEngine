//! MurkaEngine core: `Engine` game loop, scene tree and nodes, class registry, `.mscn`
//! scenes, project manifest, VFS, resources, input model, save data, MurkaPL bindings and
//! `DrawList` production.
//!
//! Contains no GL calls, windowing, JNI or device audio, so it runs headless in tests.
//! Empty skeleton (milestone M0).

// Keeps the dependency edges of ARCHITECTURE.md §4.2 in place until real code uses them.
use murka_audio as _;
use murka_lang as _;
use murka_physics as _;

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
        assert_eq!(murka_lang::VERSION, VERSION);
        assert_eq!(murka_physics::VERSION, VERSION);
        assert_eq!(murka_audio::VERSION, VERSION);
    }
}
