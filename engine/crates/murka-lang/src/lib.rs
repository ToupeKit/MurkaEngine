//! MurkaPL: lexer, parser, AST, resolver, bytecode compiler, VM, GC and core library.
//!
//! Knows nothing about the engine (nodes, files on disk, GL); sources are loaded through a
//! `SourceLoader` trait. See `docs/murkapl.md`. Empty skeleton (milestone M0).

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
