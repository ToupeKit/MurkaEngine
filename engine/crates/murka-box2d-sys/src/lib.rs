//! Vendored Box2D v3 C sources and raw `extern "C"` bindings.
//!
//! No safe API lives here; that is `murka-physics`. The C sources and pre-generated bindings
//! are added in milestone M10. Empty skeleton (milestone M0).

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
