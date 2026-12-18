//! MurkaEngine core: `Engine` game loop, scene tree and nodes, class registry, `.mscn`
//! scenes, project manifest, VFS, resources, input model, save data, MurkaPL bindings and
//! `DrawList` production.
//!
//! Contains no GL calls, windowing, JNI or device audio, so it runs headless in tests.
//!
//! Milestone M5 part A (this code): [`vfs`] (project files), [`format`] (value syntax,
//! `.mscn`, flat documents), [`manifest`] (`project.mproj`), [`classdb`] (class registry),
//! [`node`] and [`tree`] (scene tree), [`scene`] (loading and instantiating scenes),
//! [`draw`] (`DrawList`) and [`engine`] (frame loop and scene switching, with
//! [`engine::FrameHooks`] where the MurkaPL bindings plug in). Part B: [`script`], the
//! MurkaPL engine bindings ([`Game`], [`ScriptHooks`], [`check_project`]). M6: [`texture`]
//! (PNG/JPEG decoding and the texture store) and [`view`] (stretch modes, camera limits).
//! M8: [`input`] (touches, keys, hit testing). M9: [`text`] (fonts, layout, glyph atlas).
//! M10: [`physics`] (the Box2D world of a scene, bodies of objects, `move`/`jump`).
//! M11: [`audio`] (loaded sounds, volumes, fades, the mixer's controller). M12:
//! [`animation`] (frame animations).

pub mod animation;
pub mod audio;
pub mod classdb;
pub mod collision;
pub mod draw;
pub mod engine;
pub mod format;
pub mod group;
pub mod input;
pub mod joystick;
pub mod json;
pub mod manifest;
pub mod node;
pub mod physics;
pub mod scene;
pub mod scenecode;
pub mod script;
pub mod scroll;
pub mod shake;
pub mod text;
pub mod texture;
pub mod tree;
pub mod value;
pub mod vfs;
pub mod view;

pub use audio::AudioState;
pub use classdb::{ClassId, ClassRegistry, PropValue};
pub use draw::{DrawCmd, DrawList};
pub use engine::{DeviceInfo, Engine, EngineError, FrameHooks, NoHooks, World};
pub use input::{InputEvent, PointerId, RawInput, TouchPhase, TouchPos};
pub use manifest::Manifest;
/// The script output sink of [`Game::set_output`] (hosts implement it).
pub use murka_lang::OutputSink;
pub use node::NodeKind;
pub use script::{
    CheckDiagnostic, CheckReport, Game, GameConfig, GameError, ScriptHooks, check_project,
};
pub use text::{CoverageUpload, DefaultFont, FontData, TextSystem};
pub use texture::{TextureId, TextureInfo, TextureStore, TextureUpload};
pub use tree::{NodeId, SceneTree};
pub use value::{Color, DataValue};
pub use vfs::{DirVfs, MemoryVfs, OverlayVfs, ResPath, Vfs};
pub use view::{ViewFit, fit};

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
