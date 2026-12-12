//! OpenGL ES 3.0 / GL 3.3 renderer (`docs/ARCHITECTURE.md` §7): shaders, batching, textures.
//!
//! It only consumes a [`murka_core::DrawList`]; there is no game logic here. [`batch`] turns
//! the list into quads and draw batches without GL (unit-tested), [`Renderer`] owns the GL
//! objects of one context. The same code runs on desktop GL 3.3 core and on GL ES 3.0
//! (Android, `murka run --gles`): only the shader header differs.
//!
//! After a lost context (Android, M7) the renderer is dropped without [`Renderer::destroy`]
//! and a new one is made; the texture store queues every picture again, and the glyph atlas
//! every page (M9, from its CPU copy).

pub mod batch;
mod renderer;

pub use renderer::{RenderError, Renderer};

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
    }
}
