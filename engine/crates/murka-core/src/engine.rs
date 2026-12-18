//! The headless engine: the frame loop (`docs/engine-api.md` §17, `docs/ARCHITECTURE.md`
//! §6.3) and scene switching (§15).
//!
//! The engine owns a [`World`] (tree, registry, `game` settings, scenes) and runs the frame
//! phases. Everything scripts do plugs in through [`FrameHooks`]: the MurkaPL bindings
//! implement it to call `update`, `hold`, event handlers, resume fibers and run `draw()`.
//! Physics (M10) and audio (M11) plug into the marked places of [`Engine::frame`].
//!
//! Time rules:
//!
//! - `dt` is the real frame time, at most [`MAX_FRAME_DT`] (no giant steps after a hitch).
//! - Physics runs in fixed steps of `1 / physics.tickRate` from an accumulator; at most
//!   [`MAX_FIXED_STEPS`] per frame, after which the rest is dropped (slow down instead of
//!   spiralling).
//! - `game.timeScale` scales the time of phases 2–4 (fixed steps happen more or less often,
//!   each with the same fixed `dt`; `update` gets `dt * timeScale`).
//! - Objects with a body are drawn between their poses before and after the last fixed
//!   step, `accumulator / fixed_dt` of the way (render interpolation, `crate::physics`), so
//!   they move evenly although a frame may run no step or two. Scripts see the real
//!   values; a camera that follows an object follows where it is drawn.
//! - `game.paused` skips phases 2–4 except the `hold` handlers: while paused the fixed-step
//!   clock runs on unscaled real time and each step only runs `hold`, so a "resume" button
//!   held down keeps working at the same rate.

use murka_i18n::t;
use std::fmt;
use std::io;
use std::rc::Rc;

use murka_lang::{Diagnostic, Severity, SourceMap, render_diagnostics};

use crate::animation::AnimationLibrary;
use crate::audio::AudioState;
use crate::classdb::ClassRegistry;
use crate::collision::CollisionStore;
use crate::draw::{
    DrawCmd, DrawColor, DrawHooks, DrawItem, DrawList, DrawOptions, DrawSink, Space,
    build_draw_list_opts, shown_position,
};
use crate::input::{InputState, ViewMapping};
use crate::joystick::JoystickSystem;
use crate::manifest::{GameDefaults, MANIFEST_FILE, Manifest, Orientation};
use crate::node::{NodeKind, ObjectData, Shape, TextData};
use crate::physics::{ScenePhysics, ShapeSource, shape_source};
use crate::scene::{InstantiateOptions, SceneError, SceneLibrary, instantiate};
use crate::script::ScriptState;
use crate::scroll::ScrollSystem;
use crate::shake::ShakeState;
use crate::text::TextSystem;
use crate::texture::TextureStore;
use crate::tree::{NodeId, SceneRunId, SceneTree, TreeError};
use crate::value::Color;
use crate::vfs::{ResPath, Vfs};
use crate::view::{CameraLimits, clamp_camera, fit};

/// The longest frame time the loop accepts, in seconds.
pub const MAX_FRAME_DT: f64 = 0.1;
/// The largest effective `timeScale`; larger values (and infinity) are capped, NaN counts as 0.
pub const MAX_TIME_SCALE: f64 = 100.0;
/// Most fixed steps per frame.
pub const MAX_FIXED_STEPS: u32 = 5;
/// Slack for float error in the accumulator, so 60 frames of 1/60 s give 60 steps.
const STEP_EPSILON: f64 = 1e-9;

/// The `game` module's state (`engine-api.md` §6.11).
#[derive(Clone, Debug, PartialEq)]
pub struct GameSettings {
    /// World gravity in percent.
    pub gravity: f64,
    pub paused: bool,
    /// Used through [`GameSettings::effective_time_scale`] (never negative, finite, capped).
    pub time_scale: f64,
    /// 0 = no limit (applied by the platform runner).
    pub fps_limit: u32,
    pub multitouch: bool,
}

impl GameSettings {
    pub fn from_defaults(d: &GameDefaults) -> Self {
        GameSettings {
            gravity: d.gravity,
            paused: false,
            time_scale: d.time_scale.max(0.0),
            fps_limit: d.fps_limit,
            multitouch: d.multitouch,
        }
    }

    /// `time_scale` limited to `0..=MAX_TIME_SCALE`; NaN is 0.
    pub fn effective_time_scale(&self) -> f64 {
        if self.time_scale.is_nan() {
            0.0
        } else {
            self.time_scale.clamp(0.0, MAX_TIME_SCALE)
        }
    }
}

/// The screen the game is shown on (`screen` module, `engine-api.md` §6.9).
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenInfo {
    /// The surface (window or phone screen) in real pixels.
    pub surface: [u32; 2],
    /// The visible game area in game pixels (after the stretch mode).
    pub visible: [f64; 2],
    /// Physical dots per inch (from the device in M7; 160 is Android's baseline density).
    pub dpi: f64,
}

/// The device a game runs on (`device` and `hardware` modules, `engine-api.md` §6.10).
/// Hosts fill it in (`murka-android` from `android.os.Build`, `murka-cli` from `/proc`);
/// unknown values stay empty (`ram_mb` 0).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// `device.model`, e.g. "Pixel 7".
    pub model: String,
    /// `device.manufacturer`, e.g. "Google".
    pub manufacturer: String,
    /// `device.os`: "Android" or "Linux".
    pub os: String,
    /// `device.osVersion`, e.g. "14".
    pub os_version: String,
    /// `hardware.cpu`, e.g. "Tensor G2".
    pub cpu: String,
    /// `hardware.gpu`: OpenGL's `GL_RENDERER` once a context exists.
    pub gpu: String,
    /// `hardware.ram`: total memory in MB.
    pub ram_mb: u64,
}

/// The baseline density of `screen.dpi` until a platform reports the real one.
pub const DEFAULT_DPI: f64 = 160.0;

/// NaN and infinity become 0 (the engine never stores a non-finite number in a node).
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The running scene.
#[derive(Clone, Debug, PartialEq)]
pub struct CurrentScene {
    pub name: String,
    pub run: SceneRunId,
    /// The scene root (a plain `Node`); objects are its children.
    pub root: NodeId,
    /// The scene script; the bindings run it fresh on every start.
    pub script: Option<ResPath>,
}

#[derive(Clone, Debug, PartialEq)]
enum SceneRequest {
    Switch(String),
    Restart,
}

/// Errors of the engine that stop a game (shown on the error screen by the runner).
#[derive(Debug)]
pub enum EngineError {
    /// `project.mproj` could not be read.
    NoManifest(io::Error),
    /// `project.mproj` has errors.
    Manifest {
        sources: SourceMap,
        diagnostics: Vec<Diagnostic>,
    },
    /// No scene with this name in the manifest.
    UnknownScene(String),
    /// A scene could not be started; `message` is rendered with positions.
    Scene {
        scene: String,
        message: String,
    },
    /// An object operation needs a running scene.
    NoScene,
    Tree(TreeError),
}

impl EngineError {
    /// A readable message (with `file:line:col` positions where there are any).
    pub fn render(&self) -> String {
        match self {
            EngineError::Manifest {
                sources,
                diagnostics,
            } => render_diagnostics(diagnostics, sources),
            other => format!("{other}\n"),
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::NoManifest(e) => f.write_str(&t!(
                CoreEngineCannotReadManifest,
                file = MANIFEST_FILE,
                error = e.to_string()
            )),
            EngineError::Manifest { diagnostics, .. } => f.write_str(&t!(
                CoreEngineManifestErrors,
                file = MANIFEST_FILE,
                count = diagnostics.len()
            )),
            EngineError::UnknownScene(name) => {
                f.write_str(&t!(CoreEngineUnknownScene, name = name))
            }
            EngineError::Scene { scene, message } => f.write_str(&t!(
                CoreEngineCannotStartScene,
                scene = scene,
                message = message
            )),
            EngineError::NoScene => f.write_str(&t!(CoreEngineNoScene)),
            EngineError::Tree(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Why [`World::create_picture`] failed.
#[derive(Debug)]
pub enum PictureError {
    Engine(EngineError),
    /// The picture cannot be read (rendered message).
    Picture(String),
}

impl From<TreeError> for EngineError {
    fn from(e: TreeError) -> Self {
        EngineError::Tree(e)
    }
}

/// Everything the game logic works on. Hooks get `&mut World`.
pub struct World {
    pub registry: ClassRegistry,
    pub tree: SceneTree,
    pub game: GameSettings,
    /// State of the MurkaPL bindings (identity of script objects, tweens, drawings, saves);
    /// empty and unused in a game without scripts.
    pub script: ScriptState,
    /// Decoded pictures (`load.texture`, textures of objects placed in scenes).
    pub textures: TextureStore,
    /// Fonts, text layout and the glyph atlas (`Text` objects, `load.font`).
    pub text: TextSystem,
    pub screen: ScreenInfo,
    /// What the game runs on (`device` and `hardware` modules); the host fills it in.
    pub device: DeviceInfo,
    /// Touches and keys (`touch` module, `pressed`/`hold`/`released`, `input(event)`).
    pub input: InputState,
    /// The Box2D world of the running scene and the bodies of its objects.
    pub physics: ScenePhysics,
    /// Scrolls of the scene and the fingers they watch (`crate::scroll`).
    pub scroll: ScrollSystem,
    /// Joysticks that hold a finger (`crate::joystick`).
    pub joysticks: JoystickSystem,
    /// Groups of objects of the running scene (`crate::group`, `docs/m16.md` §6).
    pub groups: crate::group::Groups,
    /// Collision files and traced pictures of the run (M14.1), shared by every object.
    pub collisions: CollisionStore,
    /// Objects already warned about their body (rounding of an outline, no picture to
    /// trace), so the console says it once.
    body_warnings: std::collections::HashSet<(NodeId, &'static str)>,
    /// Loaded sounds, volumes and the mixer's controller (`audio` module, M11).
    pub audio: AudioState,
    /// Frame animations made with `create.Animation` (M12), for the whole game run.
    pub animations: AnimationLibrary,
    manifest: Manifest,
    vfs: Rc<dyn Vfs>,
    library: SceneLibrary,
    current: Option<CurrentScene>,
    pending: Option<SceneRequest>,
    exit_requested: bool,
    options: InstantiateOptions,
    /// Rendered warnings (unknown properties, unresolved overrides, ...) for the log.
    warnings: Vec<String>,
    /// Shakes started so far (gives each one its own seed) and whether any may still run (the
    /// per-frame scan is skipped otherwise).
    shakes_started: u64,
    shakes_running: bool,
}

impl World {
    /// Takes the warnings collected since the last call (the runner logs them).
    pub fn take_warnings(&mut self) -> Vec<String> {
        let mut warnings = std::mem::take(&mut self.warnings);
        warnings.extend(self.audio.take_warnings());
        warnings
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The design size in effect on the current surface: the manifest's, turned with the
    /// phone for auto-orientation games ([`crate::manifest::DisplaySettings::design_size`]).
    pub fn design_size(&self) -> [u32; 2] {
        self.manifest.display.design_size(self.screen.surface)
    }

    /// `screen.orientation`: the orientation the game is shown in now (never `Auto`).
    pub fn orientation(&self) -> Orientation {
        self.manifest
            .display
            .current_orientation(self.screen.surface)
    }

    pub fn vfs(&self) -> &dyn Vfs {
        self.vfs.as_ref()
    }

    /// A shared handle to the project files (the MurkaPL source loader reads through it).
    pub fn vfs_rc(&self) -> Rc<dyn Vfs> {
        Rc::clone(&self.vfs)
    }

    /// Parsed scenes and their texts (for diagnostics).
    pub fn library(&self) -> &SceneLibrary {
        &self.library
    }

    pub fn current_scene(&self) -> Option<&CurrentScene> {
        self.current.as_ref()
    }

    /// `scene.switch(name)`: leaves the current scene at the end of this frame.
    pub fn switch_scene(&mut self, name: &str) -> Result<(), EngineError> {
        if self.manifest.scene(name).is_none() {
            return Err(EngineError::UnknownScene(name.to_owned()));
        }
        self.pending = Some(SceneRequest::Switch(name.to_owned()));
        Ok(())
    }

    /// `scene.reload()`: starts the current scene again at the end of this frame.
    pub fn reload_scene(&mut self) -> Result<(), EngineError> {
        let name = self
            .current
            .as_ref()
            .ok_or(EngineError::NoScene)?
            .name
            .clone();
        self.switch_scene(&name)
    }

    /// `game.restart`: back to the main scene with fresh settings (and fresh globals, in
    /// the bindings), at the end of this frame.
    pub fn restart(&mut self) {
        self.pending = Some(SceneRequest::Restart);
    }

    /// `game.exit`.
    pub fn exit(&mut self) {
        self.exit_requested = true;
    }

    pub fn exit_requested(&self) -> bool {
        self.exit_requested
    }

    /// `scene.preload(name)`: parses the scene's file and decodes the pictures and fonts of
    /// its objects now, so the switch is faster (`engine-api.md` §15.2). The objects
    /// themselves are made fresh when the scene starts (a scene always starts fresh, E7).
    /// A picture or font that cannot be read is left for the switch to report.
    pub fn preload_scene(&mut self, name: &str) -> Result<(), EngineError> {
        let entry = self
            .manifest
            .scene(name)
            .ok_or_else(|| EngineError::UnknownScene(name.to_owned()))?;
        let Some(file) = entry.file.clone() else {
            return Ok(());
        };
        let scene_error = |e: SceneError, library: &SceneLibrary| EngineError::Scene {
            scene: name.to_owned(),
            message: e.render(library.sources()),
        };
        self.library
            .load(self.vfs.as_ref(), &file)
            .map_err(|e| scene_error(e, &self.library))?;
        // Instantiated into a scratch tree (instances and `$resources` resolved as in a real
        // start) only to learn which files the objects use.
        let mut scratch = SceneTree::new();
        let options = InstantiateOptions {
            missing_resource: Severity::Warning,
        };
        let made = instantiate(
            &mut scratch,
            &self.registry,
            &mut self.library,
            self.vfs.as_ref(),
            &file,
            options,
        )
        .map_err(|e| scene_error(e, &self.library))?;
        let mut pictures = Vec::new();
        let mut fonts = Vec::new();
        let mut outlines = Vec::new();
        let mut files = Vec::new();
        let entered = scratch.set_root(made.root)?;
        for id in entered {
            let Some(kind) = scratch.get(id).map(|n| &n.kind) else {
                continue;
            };
            if let NodeKind::Text(_, t) = kind {
                fonts.extend(t.font.clone());
            }
            if let Some(o) = kind.object() {
                pictures.extend(o.texture.clone());
                // The outlines and collision files of physics objects, so the first step
                // after the switch does not trace (`docs/collision-editor.md` §4.3).
                if let Some(body) = crate::physics::kind_of(o) {
                    match shape_source(o, body) {
                        ShapeSource::Outline(p) => outlines.push(p.clone()),
                        ShapeSource::File(p) => files.push(p.clone()),
                        ShapeSource::Plain | ShapeSource::NoPicture => {}
                    }
                }
            }
        }
        drop(scratch);
        for path in pictures {
            let _ = self.textures.load(self.vfs.as_ref(), &path);
        }
        for path in fonts {
            let _ = self.text.load_font(self.vfs.as_ref(), &path);
        }
        for path in outlines {
            let _ = self.collisions.trace(self.vfs.as_ref(), &path);
        }
        for path in files {
            let _ = self.collisions.load(self.vfs.as_ref(), &path);
        }
        Ok(())
    }

    /// Moves every playing frame animation on by `dt` seconds (the ANIMATE phase) and shows
    /// the new frames.
    pub fn advance_animations(&mut self, dt: f64) {
        let playing = self
            .tree
            .find_all(|_, n| n.kind.object().is_some_and(|o| o.animation.is_playing()));
        for id in playing {
            let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) else {
                continue;
            };
            let Some(frames) = o
                .animation
                .current
                .as_deref()
                .and_then(|name| self.animations.frames(name))
            else {
                continue;
            };
            if let Some(frame) = o.animation.advance(dt, frames.len()) {
                let path = frames[frame].clone();
                self.show_frame(id, &path);
            }
        }
    }

    /// Starts (or replaces) a shake of object `id`, or of the camera node `id`; `None`
    /// stops it (`docs/m15.1.md` §5). Returns false when `id` is neither.
    pub fn set_shake(&mut self, id: NodeId, shake: Option<(f64, f64, f64)>) -> bool {
        let seed = self.shakes_started.wrapping_add(1);
        let state = shake.map(|(magnitude, frequency, seconds)| {
            ShakeState::new(magnitude, frequency, seconds, seed)
        });
        let slot = match self.tree.get_mut(id).map(|n| &mut n.kind) {
            Some(NodeKind::Camera(c)) => &mut c.shake,
            Some(
                NodeKind::GameObject(o)
                | NodeKind::Text(o, _)
                | NodeKind::Scroll(o, _)
                | NodeKind::Joystick(o, _),
            ) => &mut o.shake,
            _ => return false,
        };
        if state.is_some() {
            self.shakes_started = seed;
            self.shakes_running = true;
        }
        *slot = state;
        true
    }

    /// Moves every running shake on by `dt` game seconds and drops the finished ones (the
    /// ANIMATE phase: follows `game.timeScale`, not run while paused).
    pub fn advance_shakes(&mut self, dt: f64) {
        if !self.shakes_running {
            return;
        }
        let mut any = false;
        for id in self.tree.tree_order() {
            let Some(node) = self.tree.get_mut(id) else {
                continue;
            };
            let slot = match &mut node.kind {
                NodeKind::Camera(c) => &mut c.shake,
                NodeKind::GameObject(o)
                | NodeKind::Text(o, _)
                | NodeKind::Scroll(o, _)
                | NodeKind::Joystick(o, _) => &mut o.shake,
                NodeKind::Node => continue,
            };
            if let Some(shake) = slot {
                if shake.advance(dt) {
                    any = true;
                } else {
                    *slot = None;
                }
            }
        }
        self.shakes_running = any;
    }

    /// Shows a picture of an animation on an object (its `texture`, decoded already by
    /// `create.Animation`; a picture that cannot be decoded is reported once).
    /// Shows the first frame of an animation that starts: an outline body is built from
    /// it, and the next frames do not rebuild the body (68a).
    pub fn show_first_frame(&mut self, id: NodeId, path: &ResPath) {
        self.show_frame(id, path);
        if let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            o.body_picture = Some(path.clone());
        }
    }

    pub fn show_frame(&mut self, id: NodeId, path: &ResPath) {
        let info = match self.textures.load(self.vfs.as_ref(), path) {
            Ok(info) => Some(info),
            Err(message) => {
                self.warnings.push(format!("warning: {message}\n"));
                None
            }
        };
        if let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            o.texture = Some(path.clone());
            o.texture_id = info.map(|i| i.id);
            o.texture_size = info.map(|i| [f64::from(i.width), f64::from(i.height)]);
        }
    }

    /// `scene.unload(name)`: forgets a preloaded scene.
    pub fn unload_scene(&mut self, name: &str) {
        if let Some(file) = self.manifest.scene(name).and_then(|s| s.file.clone()) {
            self.library.forget(&file);
        }
    }

    /// The surface changed size: recomputes the visible game area (`screen.width`/`height`)
    /// and, for auto-orientation games, the orientation and the design size in effect.
    pub fn set_surface_size(&mut self, width: u32, height: u32) {
        self.screen.surface = [width, height];
        let view = fit(
            self.design_size(),
            [width, height],
            self.manifest.display.stretch,
        );
        self.screen.visible = view.visible;
    }

    /// Surface pixels ↔ game coordinates for the surface, the stretch mode and the camera
    /// that was drawn last.
    pub fn view_mapping(&self) -> ViewMapping {
        ViewMapping::new(
            self.design_size(),
            self.screen.surface,
            self.manifest.display.stretch,
            self.input.camera(),
        )
    }

    /// The device's density (M7; desktop keeps the default).
    pub fn set_dpi(&mut self, dpi: f64) {
        if dpi.is_finite() && dpi > 0.0 {
            self.screen.dpi = dpi;
        }
    }

    /// Decodes the texture of an object (if it has one that is not decoded yet) and records
    /// its id and size. Objects without a texture lose their texture data.
    pub fn resolve_texture(&mut self, id: NodeId) -> Result<(), String> {
        self.resolve_object_texture(id)?;
        self.resolve_knob_texture(id)
    }

    fn resolve_object_texture(&mut self, id: NodeId) -> Result<(), String> {
        let Some(o) = self.tree.get(id).and_then(|n| n.kind.object()) else {
            return Ok(());
        };
        let path = match (&o.texture, o.texture_id) {
            (Some(_), Some(_)) => return Ok(()),
            (Some(path), None) => path.clone(),
            (None, _) => {
                if let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
                    o.texture_id = None;
                    o.texture_size = None;
                }
                return Ok(());
            }
        };
        let info = self.textures.load(self.vfs.as_ref(), &path)?;
        if let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            o.texture_id = Some(info.id);
            o.texture_size = Some([f64::from(info.width), f64::from(info.height)]);
        }
        Ok(())
    }

    /// Reads the collision file of an object (if it has one that was not read yet). A broken
    /// file is an error with the line of the problem.
    pub fn resolve_collision(&mut self, id: NodeId) -> Result<(), String> {
        let Some(path) = self
            .tree
            .get(id)
            .and_then(|n| n.kind.object())
            .and_then(|o| o.collision.clone())
        else {
            return Ok(());
        };
        if self.collisions.has_file(&path) {
            return Ok(());
        }
        self.collisions
            .load(self.vfs.as_ref(), &path)
            .map(|_| ())
            .map_err(|e| e.message)
    }

    /// Loads or traces what the body of `id` is made of before physics builds it, and says
    /// once per object (or picture) when it cannot be what was asked
    /// (`docs/collision-editor.md` §3.4).
    pub fn prepare_body(&mut self, id: NodeId) {
        let Some(node) = self.tree.get(id) else {
            return;
        };
        let Some(o) = node.kind.object() else {
            return;
        };
        let Some(kind) = crate::physics::kind_of(o) else {
            return;
        };
        let name = node.name().to_owned();
        let rounded = o.rounding > 0.0 || o.body_rounding > 0.0;
        let source = match shape_source(o, kind) {
            ShapeSource::File(p) => Some((true, p.clone())),
            ShapeSource::Outline(p) => Some((false, p.clone())),
            ShapeSource::NoPicture => {
                self.warn_body(id, "no picture", || t!(CoreBodyNoPicture, name = name));
                None
            }
            ShapeSource::Plain => None,
        };
        match source {
            Some((true, path)) => {
                if !self.collisions.has_file(&path) {
                    if let Err(e) = self.collisions.load(self.vfs.as_ref(), &path) {
                        let message = t!(CoreBodyRectangle, problem = e.message, name = name);
                        self.warnings.push(format!("warning: {message}\n"));
                    }
                }
            }
            Some((false, path)) => {
                if !self.collisions.has_trace(&path) {
                    if let Err(e) = self.collisions.trace(self.vfs.as_ref(), &path) {
                        let message = if self.collisions.trace_too_big(&path) {
                            t!(CoreBodyRectangleTip, problem = e, name = name)
                        } else {
                            t!(CoreBodyRectangle, problem = e, name = name)
                        };
                        self.warnings.push(format!("warning: {message}\n"));
                    }
                }
                if rounded {
                    self.warn_body(id, "rounding", || t!(CoreBodyRounding, name = name));
                }
            }
            None => {}
        }
    }

    fn warn_body(&mut self, id: NodeId, what: &'static str, message: impl FnOnce() -> String) {
        if self.body_warnings.insert((id, what)) {
            self.warnings.push(format!("warning: {}\n", message()));
        }
    }

    /// [`World::prepare_body`] of every physics object (before each physics sync).
    fn prepare_bodies(&mut self) {
        let ids = self
            .tree
            .find_all(|_, n| n.kind.object().is_some_and(|o| o.body_type.is_some()));
        for id in ids {
            self.prepare_body(id);
        }
    }

    /// Decodes the textures that are set but not decoded yet (set through paths that cannot
    /// decode, like `.mscn` values). A picture that cannot be decoded is reported once.
    fn resolve_pending_textures(&mut self) {
        let pending = self.tree.find_all(|_, n| {
            let knob = matches!(&n.kind, NodeKind::Joystick(_, j)
                if j.knob_texture.is_some() && j.knob_texture_id.is_none());
            knob || n
                .kind
                .object()
                .is_some_and(|o| o.texture.is_some() && o.texture_id.is_none())
        });
        for id in pending {
            let pictures = match self.tree.get(id).map(|n| &n.kind) {
                Some(NodeKind::Joystick(o, j)) => [o.texture.as_ref(), j.knob_texture.as_ref()],
                Some(kind) => [kind.object().and_then(|o| o.texture.as_ref()), None],
                None => [None, None],
            };
            let first_failure = pictures
                .iter()
                .flatten()
                .any(|p| !self.textures.has_failed(p));
            if let Err(message) = self.resolve_texture(id) {
                if first_failure {
                    self.warnings.push(format!("warning: {message}\n"));
                }
            }
        }
    }

    /// Measures the text of a `Text` object (if it changed since the last time), loading its
    /// font first. A font that cannot be loaded is an error (the text is measured with the
    /// default font meanwhile); a missing default font is a warning, once.
    pub fn resolve_text(&mut self, id: NodeId) -> Result<(), String> {
        let Some(NodeKind::Text(o, t)) = self.tree.get(id).map(|n| &n.kind) else {
            return Ok(());
        };
        if o.text_size.is_some() {
            return Ok(());
        }
        let (path, text) = (t.font.clone(), t.text.clone());
        let mut result = Ok(());
        let font = match &path {
            Some(path) => match self.text.load_font(self.vfs.as_ref(), path) {
                Ok(font) => Some(font),
                Err(message) => {
                    result = Err(message);
                    self.text.default_font()
                }
            },
            None => self.text.default_font(),
        };
        if let Some(warning) = self.text.take_missing_font_warning() {
            self.warnings.push(warning);
        }
        let size = self.text.measure(font, &text);
        if let Some(o) = self.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            o.text_size = Some(size);
        }
        result
    }

    /// Measures the texts that changed without being measured (set through paths that do
    /// not measure, like `.mscn` values). A font that cannot be loaded is reported once.
    fn resolve_pending_texts(&mut self) {
        let pending = self
            .tree
            .find_all(|_, n| matches!(&n.kind, NodeKind::Text(o, _) if o.text_size.is_none()));
        for id in pending {
            let first_failure = match self.tree.get(id).map(|n| &n.kind) {
                Some(NodeKind::Text(_, t)) => {
                    t.font.as_ref().is_some_and(|p| !self.text.has_failed(p))
                }
                _ => false,
            };
            if let Err(message) = self.resolve_text(id) {
                if first_failure {
                    self.warnings.push(format!("warning: {message}\n"));
                }
            }
        }
    }

    /// Real pixels per game pixel on the current surface (the larger of both axes).
    pub fn pixels_per_unit(&self) -> f64 {
        let view = fit(
            self.design_size(),
            self.screen.surface,
            self.manifest.display.stretch,
        );
        let per_axis = |pixels: i32, visible: f64| {
            if visible > 0.0 {
                f64::from(pixels.max(0)) / visible
            } else {
                1.0
            }
        };
        let ppu = per_axis(view.viewport[2], view.visible[0])
            .max(per_axis(view.viewport[3], view.visible[1]));
        if ppu.is_finite() && ppu > 0.0 {
            ppu
        } else {
            1.0
        }
    }

    /// Lays out the texts of a built list and puts their glyphs into the atlas.
    fn prepare_texts(&mut self, list: &mut DrawList) {
        let ppu = self.pixels_per_unit();
        let warnings = self
            .text
            .prepare(self.vfs.as_ref(), &mut self.textures, list, ppu);
        self.warnings.extend(warnings);
    }

    /// A new GL context has no textures: queue every picture and every atlas page again.
    /// Returns the pictures that could not be decoded again.
    pub fn requeue_textures(&mut self) -> Vec<String> {
        self.text.requeue_all();
        let vfs = Rc::clone(&self.vfs);
        self.textures.requeue_all(vfs.as_ref())
    }

    /// The scene's camera: the first `Camera` node in tree order.
    pub fn camera(&self) -> Option<NodeId> {
        self.tree
            .find_by_class(&self.registry, ClassRegistry::CAMERA)
            .into_iter()
            .next()
    }

    /// Moves the camera after the object it follows (`camera.follow`, with `smooth`,
    /// `offset` and `limit`). A destroyed object stops the following. With `dt` 0 a smooth
    /// camera stays where it is and an instant one snaps to its goal. It follows where the
    /// object is drawn (between physics steps), so the object does not shake on the screen.
    pub(crate) fn update_camera(&mut self, dt: f64) {
        let Some(cam_id) = self.camera() else { return };
        let Some(NodeKind::Camera(c)) = self.tree.get(cam_id).map(|n| &n.kind) else {
            return;
        };
        let Some(target_id) = c.follow else { return };
        let alive = self.tree.get(target_id).is_some_and(|n| n.is_in_tree());
        let target = if alive {
            shown_position(&self.tree, target_id, &self.physics.shown_poses(&self.tree))
        } else {
            None
        };
        let visible = self.screen.visible;
        let Some(NodeKind::Camera(c)) = self.tree.get_mut(cam_id).map(|n| &mut n.kind) else {
            return;
        };
        let Some([tx, ty]) = target else {
            c.follow = None;
            return;
        };
        let goal = clamp_camera(
            [tx + c.offset[0], ty + c.offset[1]],
            c.zoom,
            visible,
            &camera_limits(c),
        );
        if c.smooth > 0.0 && c.smooth.is_finite() {
            // `smooth` is about the seconds the camera needs to catch up: after that time
            // 95% of the way is done (e^-3 ≈ 5%), independent of the frame rate.
            let k = 1.0 - (-3.0 * dt / c.smooth).exp();
            c.x += (goal[0] - c.x) * k;
            c.y += (goal[1] - c.y) * k;
        } else {
            c.x = goal[0];
            c.y = goal[1];
        }
    }

    /// One fixed physics step: bodies follow the objects, Box2D steps, moved bodies write
    /// back (`crate::physics`). The `collision` handlers run after it.
    pub(crate) fn step_physics(&mut self, dt: f64) {
        self.prepare_bodies();
        self.physics
            .sync(&self.tree, self.game.gravity, &self.collisions);
        self.physics.step(&mut self.tree, dt);
        if let Some(message) = self.physics.take_failure() {
            self.warnings.push(format!("warning: {message}\n"));
        }
    }

    /// Adds a detached node to the current scene (as the newest object, drawn on top).
    /// Returns the nodes that entered the tree, children first (for `ready()`). An object
    /// that a scroll's `objects` names joins that scroll at once.
    pub fn add_object(&mut self, id: NodeId) -> Result<Vec<NodeId>, EngineError> {
        let root = self.current.as_ref().ok_or(EngineError::NoScene)?.root;
        let entered = self.tree.add_child(root, id)?;
        self.join_scrolls(id);
        Ok(entered)
    }

    /// Creates an object in the current scene.
    pub fn create_object(&mut self, name: &str, kind: NodeKind) -> Result<NodeId, EngineError> {
        if self.current.is_none() {
            return Err(EngineError::NoScene);
        }
        let id = self.tree.create(name, kind)?;
        self.add_object(id)?;
        Ok(id)
    }

    /// `create.Square(name, x, y, width, height)`.
    pub fn create_square(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> Result<NodeId, EngineError> {
        let o = ObjectData {
            x: finite_or_zero(x),
            y: finite_or_zero(y),
            size: Some([finite_or_zero(w).max(0.0), finite_or_zero(h).max(0.0)]),
            shape: Some(Shape::Square),
            ..ObjectData::default()
        };
        self.create_object(name, NodeKind::GameObject(o))
    }

    /// `create.Circle(name, x, y, radius)`.
    pub fn create_circle(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        radius: f64,
    ) -> Result<NodeId, EngineError> {
        let d = (finite_or_zero(radius) * 2.0).max(0.0);
        let o = ObjectData {
            x: finite_or_zero(x),
            y: finite_or_zero(y),
            size: Some([d, d]),
            shape: Some(Shape::Circle),
            ..ObjectData::default()
        };
        self.create_object(name, NodeKind::GameObject(o))
    }

    /// `create.Text(name, x, y, scale, color, text)`.
    pub fn create_text(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        scale: f64,
        color: Color,
        text: &str,
    ) -> Result<NodeId, EngineError> {
        let o = ObjectData {
            x: finite_or_zero(x),
            y: finite_or_zero(y),
            scale: finite_or_zero(scale),
            color: color.clamped(),
            ..ObjectData::default()
        };
        let t = TextData {
            text: text.to_owned(),
            font: None,
        };
        let id = self.create_object(name, NodeKind::Text(o, t))?;
        // Measured now, so `size` and touches are right on the next line; the default font
        // cannot fail with an error (a missing one is a warning).
        let _ = self.resolve_text(id);
        Ok(id)
    }

    /// `create.Picture(name, x, y, path [, width, height])` (`engine-api.md` §22.10): an
    /// object showing the picture, without a shape; `size` `None` = the picture's size. The
    /// picture is decoded now (a broken one is an error of this call).
    pub fn create_picture(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        path: &ResPath,
        size: Option<[f64; 2]>,
    ) -> Result<NodeId, PictureError> {
        if self.current.is_none() {
            return Err(PictureError::Engine(EngineError::NoScene));
        }
        let info = self
            .textures
            .load(self.vfs.as_ref(), path)
            .map_err(PictureError::Picture)?;
        let o = ObjectData {
            x: finite_or_zero(x),
            y: finite_or_zero(y),
            size: size.map(|[w, h]| [finite_or_zero(w).max(0.0), finite_or_zero(h).max(0.0)]),
            texture: Some(path.clone()),
            body_picture: Some(path.clone()),
            texture_id: Some(info.id),
            texture_size: Some([f64::from(info.width), f64::from(info.height)]),
            ..ObjectData::default()
        };
        self.create_object(name, NodeKind::GameObject(o))
            .map_err(PictureError::Engine)
    }

    /// `destroy.all()`: every object of the current scene (at the end of the frame).
    pub fn destroy_all(&mut self) {
        let Some(root) = self.current.as_ref().map(|c| c.root) else {
            return;
        };
        let children: Vec<NodeId> = self.tree.children(root).collect();
        for c in children {
            self.tree.destroy(c);
        }
    }
}

fn camera_limits(c: &crate::node::CameraData) -> CameraLimits {
    CameraLimits {
        left: c.limit_left,
        right: c.limit_right,
        top: c.limit_top,
        bottom: c.limit_bottom,
    }
}

/// Where the script layer plugs into the frame. All methods are optional.
pub trait FrameHooks {
    /// Phase 1: this frame's events are in `world.input` (already mapped): `pressed`/
    /// `released` handlers, `input(event)`. Runs while paused too.
    fn input(&mut self, _world: &mut World) {}
    /// Phase 2, every fixed step (also while paused): `hold` handlers.
    fn hold(&mut self, _world: &mut World, _dt: f64) {}
    /// Phase 2, every fixed step when not paused: `physicsUpdate(dt)`.
    fn physics_update(&mut self, _world: &mut World, _dt: f64) {}
    /// Phase 2, after the physics step: `collision` handlers (M10).
    fn collisions(&mut self, _world: &mut World) {}
    /// Phase 3: animations, smooth changes, waking fibers (`wait`).
    fn animate(&mut self, _world: &mut World, _dt: f64) {}
    /// Phase 4: `update(dt)`, the scene script first, then objects in tree order.
    fn update(&mut self, _world: &mut World, _dt: f64) {}
    /// Phase 5: these nodes were freed (drop their script instances, cancel their fibers).
    fn nodes_freed(&mut self, _world: &mut World, _freed: &[NodeId]) {}
    /// Phase 5: the scene is about to end (its nodes are freed right after).
    fn scene_ending(&mut self, _world: &mut World, _scene: &CurrentScene) {}
    /// A scene started: `entered` are its nodes in post-order (run `ready()`), then the
    /// scene script runs (see [`World::current_scene`]).
    fn scene_started(&mut self, _world: &mut World, _entered: &[NodeId]) {}
    /// `game.restart`: reset globals before the main scene starts again.
    fn game_restarting(&mut self, _world: &mut World) {}
    /// Phase 5, last: write saves.
    fn end_of_frame(&mut self, _world: &mut World) {}
    /// Phase 6.
    fn collect_garbage(&mut self, _world: &mut World) {}
    /// Phase 7, before the list is built: run the `draw()` callbacks (they may read the
    /// whole world; their drawings are added by [`FrameHooks::draw_object`] and
    /// [`FrameHooks::draw_scene`]).
    fn prepare_draw(&mut self, _world: &mut World) {}
    /// Phase 7: an object's `draw()`.
    fn draw_object(&mut self, _tree: &SceneTree, _node: NodeId, _sink: &mut DrawSink<'_>) {}
    /// Phase 7: the scene script's `draw()`.
    fn draw_scene(&mut self, _tree: &SceneTree, _sink: &mut DrawSink<'_>) {}
}

/// A game without scripts.
pub struct NoHooks;

impl FrameHooks for NoHooks {}

struct DrawAdapter<'a>(&'a mut dyn FrameHooks);

impl DrawHooks for DrawAdapter<'_> {
    fn draw_object(&mut self, tree: &SceneTree, node: NodeId, sink: &mut DrawSink<'_>) {
        self.0.draw_object(tree, node, sink);
    }
    fn draw_scene(&mut self, tree: &SceneTree, sink: &mut DrawSink<'_>) {
        self.0.draw_scene(tree, sink);
    }
}

/// What the last frame did (for tests and the debug overlay).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// The clamped real frame time.
    pub dt: f64,
    /// The `dt` given to `update` (0 while paused).
    pub scaled_dt: f64,
    pub fixed_steps: u32,
    /// The step limit was hit and the remaining time was dropped.
    pub dropped_time: bool,
    pub paused: bool,
}

/// The headless engine.
pub struct Engine {
    pub world: World,
    accumulator: f64,
    frames: u64,
    physics_steps: u64,
    stats: FrameStats,
    draw_list: DrawList,
    /// How frames are drawn (the scene editor's preview sets [`DrawOptions::editor_preview`]).
    draw_options: DrawOptions,
}

impl Engine {
    /// Opens a project: reads and checks `project.mproj`. Returns the manifest warnings.
    pub fn open(vfs: Box<dyn Vfs>) -> Result<(Engine, Vec<Diagnostic>), EngineError> {
        let path = ResPath::new(MANIFEST_FILE)
            .map_err(|e| EngineError::NoManifest(io::Error::other(e)))?;
        let text = vfs.read_to_string(&path).map_err(EngineError::NoManifest)?;
        let mut sources = SourceMap::new();
        let id = sources.add(MANIFEST_FILE, text.clone());
        let (manifest, warnings) =
            Manifest::parse(id, &text).map_err(|diagnostics| EngineError::Manifest {
                sources,
                diagnostics,
            })?;
        Ok((Engine::new(manifest, vfs), warnings))
    }

    /// An engine for an already parsed manifest. No scene runs until [`Engine::start`].
    pub fn new(manifest: Manifest, vfs: Box<dyn Vfs>) -> Engine {
        let draw_list = DrawList {
            clear_color: DrawColor::from_color(manifest.rendering.clear_color, 1.0),
            design_size: [manifest.display.width, manifest.display.height],
            stretch: manifest.display.stretch,
            filter: manifest.rendering.default_filter,
            ..DrawList::default()
        };
        let screen = ScreenInfo {
            surface: [manifest.display.width, manifest.display.height],
            visible: [
                f64::from(manifest.display.width),
                f64::from(manifest.display.height),
            ],
            dpi: DEFAULT_DPI,
        };
        Engine {
            world: World {
                registry: ClassRegistry::builtin(),
                tree: SceneTree::new(),
                game: GameSettings::from_defaults(&manifest.game),
                script: ScriptState::default(),
                textures: TextureStore::new(),
                text: TextSystem::new(),
                screen,
                device: DeviceInfo::default(),
                input: InputState::default(),
                physics: ScenePhysics::new(manifest.physics.pixels_per_meter),
                scroll: ScrollSystem::default(),
                joysticks: JoystickSystem::default(),
                groups: crate::group::Groups::default(),
                collisions: CollisionStore::new(),
                body_warnings: std::collections::HashSet::new(),
                audio: AudioState::new(),
                animations: AnimationLibrary::new(),
                manifest,
                vfs: Rc::from(vfs),
                library: SceneLibrary::new(),
                current: None,
                pending: None,
                exit_requested: false,
                options: InstantiateOptions::default(),
                warnings: Vec::new(),
                shakes_started: 0,
                shakes_running: false,
            },
            accumulator: 0.0,
            frames: 0,
            physics_steps: 0,
            stats: FrameStats::default(),
            draw_list,
            draw_options: DrawOptions::default(),
        }
    }

    /// How the next frames are drawn (the scene editor's preview draws hidden joysticks
    /// as ghosts, `docs/m15.1.md` §11).
    pub fn set_draw_options(&mut self, options: DrawOptions) {
        self.draw_options = options;
    }

    /// How strict scene loading is (the editor turns missing files into warnings).
    pub fn set_instantiate_options(&mut self, options: InstantiateOptions) {
        self.world.options = options;
    }

    /// Starts the main scene.
    pub fn start(&mut self, hooks: &mut dyn FrameHooks) -> Result<(), EngineError> {
        let main = self.world.manifest.main_scene.clone();
        self.start_scene(&main, hooks)
    }

    pub fn fixed_dt(&self) -> f64 {
        1.0 / f64::from(self.world.manifest.physics.tick_rate.max(1))
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Fixed physics steps taken so far (the Box2D step plugs in there in M10).
    pub fn physics_steps(&self) -> u64 {
        self.physics_steps
    }

    pub fn last_frame(&self) -> &FrameStats {
        &self.stats
    }

    pub fn draw_list(&self) -> &DrawList {
        &self.draw_list
    }

    /// The surface changed size ([`World::set_surface_size`]). The last `DrawList` takes the
    /// design size in effect at once, so a frame drawn before the next update (a stopped
    /// game after a rotation) still fits the new surface.
    pub fn set_surface_size(&mut self, width: u32, height: u32) {
        self.world.set_surface_size(width, height);
        self.draw_list.design_size = self.world.design_size();
    }

    /// Ends the current scene (if any) and starts `name` at once.
    fn start_scene(&mut self, name: &str, hooks: &mut dyn FrameHooks) -> Result<(), EngineError> {
        let entry = self
            .world
            .manifest
            .scene(name)
            .cloned()
            .ok_or_else(|| EngineError::UnknownScene(name.to_owned()))?;
        if let Some(old) = self.world.current.take() {
            hooks.scene_ending(&mut self.world, &old);
            let freed = self.world.tree.free_run(old.run);
            if !freed.is_empty() {
                hooks.nodes_freed(&mut self.world, &freed);
            }
        }
        self.accumulator = 0.0;
        // Every scene has its own physics world (`ARCHITECTURE.md` §8.3).
        self.world.physics.reset();
        let run = self.world.tree.begin_run();
        let w = &mut self.world;
        let root = match &entry.file {
            Some(file) => {
                let scene_error = |e: SceneError, library: &SceneLibrary| EngineError::Scene {
                    scene: name.to_owned(),
                    message: e.render(library.sources()),
                };
                let made = instantiate(
                    &mut w.tree,
                    &w.registry,
                    &mut w.library,
                    w.vfs.as_ref(),
                    file,
                    w.options,
                )
                .map_err(|e| scene_error(e, &w.library))?;
                for warning in &made.warnings {
                    w.warnings.push(warning.render(w.library.sources()));
                }
                let is_plain_node = w
                    .tree
                    .get(made.root)
                    .is_some_and(|n| n.class() == ClassRegistry::NODE);
                if !is_plain_node {
                    let _ = w.tree.discard(made.root);
                    return Err(EngineError::Scene {
                        scene: name.to_owned(),
                        message: format!(
                            "{}\n",
                            t!(CoreEngineSceneRootNotNode, file = file.as_str())
                        ),
                    });
                }
                made.root
            }
            None => w.tree.create(name, NodeKind::Node)?,
        };
        let entered = w.tree.set_root(root)?;
        // Pictures and fonts of placed objects are loaded now, so `ready()` sees their sizes.
        for &id in &entered {
            let resolved = w
                .resolve_texture(id)
                .and_then(|()| w.resolve_text(id))
                .and_then(|()| w.resolve_collision(id));
            if let Err(message) = resolved {
                if w.options.missing_resource == Severity::Error {
                    let _ = w.tree.clear_root();
                    let _ = w.tree.free_run(run);
                    return Err(EngineError::Scene {
                        scene: name.to_owned(),
                        message: format!("{message}\n"),
                    });
                }
                w.warnings.push(format!("warning: {message}\n"));
            }
        }
        // Outlines and collision files of placed physics objects, so the first step does
        // not trace (a few ms per picture, once per run).
        for &id in &entered {
            w.prepare_body(id);
        }
        // Joysticks of the last scene are gone (their fingers press nothing here).
        w.joysticks.clear();
        // Groups belong to the scene they were made in (`docs/m16.md` §6.5).
        w.groups.clear();
        // Scrolls placed in the scene take their objects before any script runs.
        for problem in w.start_scene_scrolls(&entered) {
            w.warnings.push(format!("warning: {problem}\n"));
        }
        w.current = Some(CurrentScene {
            name: name.to_owned(),
            run,
            root,
            script: entry.script.clone(),
        });
        hooks.scene_started(&mut self.world, &entered);
        // `camera.x`/`y` are right in the first `update` when the scene script follows an
        // object (and then sets the offset, zoom or limits).
        self.world.update_camera(0.0);
        Ok(())
    }

    /// Runs one frame of `real_dt` seconds and returns what to draw.
    pub fn frame(
        &mut self,
        real_dt: f64,
        hooks: &mut dyn FrameHooks,
    ) -> Result<&DrawList, EngineError> {
        let dt = if real_dt.is_finite() {
            real_dt.clamp(0.0, MAX_FRAME_DT)
        } else {
            0.0
        };
        let fixed_dt = self.fixed_dt();
        self.frames += 1;

        // 1. INPUT
        let mapping = self.world.view_mapping();
        let multitouch = self.world.game.multitouch;
        self.world.input.process(&mapping, multitouch);
        hooks.input(&mut self.world);

        // 2. PHYSICS (fixed steps)
        let scale = self.world.game.effective_time_scale();
        let advance = if self.world.game.paused {
            dt
        } else {
            dt * scale
        };
        self.accumulator += advance;
        let mut steps = 0;
        let mut dropped = false;
        while self.accumulator + STEP_EPSILON >= fixed_dt {
            if steps == MAX_FIXED_STEPS {
                self.accumulator = 0.0;
                dropped = true;
                break;
            }
            hooks.hold(&mut self.world, fixed_dt);
            if !self.world.game.paused {
                hooks.physics_update(&mut self.world, fixed_dt);
                self.world.step_physics(fixed_dt);
                self.physics_steps += 1;
                hooks.collisions(&mut self.world);
            }
            self.accumulator = (self.accumulator - fixed_dt).max(0.0);
            steps += 1;
        }
        // Physics objects are drawn this far between the last step's start and end.
        self.world
            .physics
            .set_render_alpha(self.accumulator / fixed_dt);

        // 3. ANIMATE and 4. UPDATE
        let paused = self.world.game.paused;
        let scaled_dt = if paused {
            0.0
        } else {
            dt * self.world.game.effective_time_scale()
        };
        if !paused {
            self.world.advance_animations(scaled_dt);
            self.world.advance_shakes(scaled_dt);
            hooks.animate(&mut self.world, scaled_dt);
            self.world.audio.advance_fades(scaled_dt);
            hooks.update(&mut self.world, scaled_dt);
        }

        // 5. FLUSH: destroyed objects, scene change, saves.
        let freed = self.world.tree.flush();
        if !freed.is_empty() {
            self.world.groups.prune(&self.world.tree);
            self.world.physics.forget(&freed);
            hooks.nodes_freed(&mut self.world, &freed);
        }
        match self.world.pending.take() {
            Some(SceneRequest::Switch(name)) => self.start_scene(&name, hooks)?,
            Some(SceneRequest::Restart) => {
                hooks.game_restarting(&mut self.world);
                self.world.audio.restart();
                self.world.game = GameSettings::from_defaults(&self.world.manifest.game);
                self.world.audio.set_game_paused(self.world.game.paused);
                self.start(hooks)?;
            }
            None => {}
        }
        hooks.end_of_frame(&mut self.world);
        // Sounds go on across scene switches; the null output (no device) and the mixer's
        // events follow real time. `game.paused` pauses them (set at once by the script
        // property; this catches every other way it changes).
        self.world.audio.set_game_paused(self.world.game.paused);
        self.world.audio.end_frame(dt);

        // 6. GC
        hooks.collect_garbage(&mut self.world);

        // While paused nothing steps, but the accumulator still runs (for `hold`): draw
        // the objects where they are, so they stand still and resume from there.
        if self.world.game.paused {
            self.world.physics.snap();
        }
        // Scrolls take new members, keep inside their range and fling (in real time, so a
        // list still scrolls while the game is paused).
        self.world.step_scrolls(dt);
        // The camera follows after everything moved this frame.
        self.world.update_camera(scaled_dt);
        self.world.resolve_pending_textures();
        self.world.resolve_pending_texts();

        // 7. DRAW
        self.stats = FrameStats {
            dt,
            scaled_dt,
            fixed_steps: steps,
            dropped_time: dropped,
            paused,
        };
        hooks.prepare_draw(&mut self.world);
        // Auto-orientation games: the design size turns with the phone.
        self.draw_list.design_size = self.world.design_size();
        let poses = self.world.physics.shown_poses(&self.world.tree);
        build_draw_list_opts(
            &self.world.tree,
            &mut DrawAdapter(hooks),
            &mut self.draw_list,
            &poses,
            self.draw_options,
        );
        self.apply_camera_limits();
        self.apply_camera_shake();
        self.world.prepare_texts(&mut self.draw_list);
        if self.world.physics.debug_draw {
            self.add_physics_outlines();
        }
        // Touches of the next frame map through what this frame shows.
        self.world.input.set_camera(self.draw_list.camera);
        Ok(&self.draw_list)
    }

    /// `murka run --debug-physics`: the outline of every body, on top of everything, as
    /// lines in world space (2 screen pixels wide at any zoom).
    fn add_physics_outlines(&mut self) {
        let zoom = f64::from(self.draw_list.camera.zoom);
        let width = if zoom > 0.0 { (2.0 / zoom) as f32 } else { 2.0 };
        for line in self.world.physics.debug_lines() {
            let c = line.color;
            let color = DrawColor {
                r: ((c >> 16) & 0xff) as f32 / 255.0,
                g: ((c >> 8) & 0xff) as f32 / 255.0,
                b: (c & 0xff) as f32 / 255.0,
                a: 1.0,
            };
            self.draw_list.items.push(DrawItem {
                space: Space::World,
                node: None,
                cmd: DrawCmd::Line {
                    from: [line.from[0] as f32, line.from[1] as f32],
                    to: [line.to[0] as f32, line.to[1] as f32],
                    width,
                    color,
                },
            });
        }
    }

    /// `camera.shake`: the view is moved after the limits, so it still shakes at an edge.
    /// `camera.x`/`y` keep their values. The offset is in screen pixels, so it looks the
    /// same at any zoom.
    fn apply_camera_shake(&mut self) {
        let w = &self.world;
        let Some(NodeKind::Camera(c)) = w.camera().and_then(|id| w.tree.get(id)).map(|n| &n.kind)
        else {
            return;
        };
        let Some(shake) = &c.shake else { return };
        let [dx, dy] = shake.offset();
        let view = &mut self.draw_list.camera;
        let zoom = f64::from(view.zoom);
        if zoom > 0.0 {
            view.x += (dx / zoom) as f32;
            view.y += (dy / zoom) as f32;
        }
    }

    /// The camera never shows beyond `camera.limit` (also when it is not following).
    fn apply_camera_limits(&mut self) {
        let w = &self.world;
        let Some(NodeKind::Camera(c)) = w.camera().and_then(|id| w.tree.get(id)).map(|n| &n.kind)
        else {
            return;
        };
        let view = &mut self.draw_list.camera;
        let [x, y] = clamp_camera(
            [f64::from(view.x), f64::from(view.y)],
            f64::from(view.zoom),
            w.screen.visible,
            &camera_limits(c),
        );
        view.x = x as f32;
        view.y = y as f32;
    }
}
