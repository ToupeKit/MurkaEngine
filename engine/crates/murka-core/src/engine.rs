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
//! - `game.paused` skips phases 2–4 except the `hold` handlers: while paused the fixed-step
//!   clock runs on unscaled real time and each step only runs `hold`, so a "resume" button
//!   held down keeps working at the same rate.

use std::fmt;
use std::io;
use std::rc::Rc;

use murka_lang::{Diagnostic, SourceMap, render_diagnostics};

use crate::classdb::ClassRegistry;
use crate::draw::{DrawColor, DrawHooks, DrawList, DrawSink, build_draw_list};
use crate::manifest::{GameDefaults, MANIFEST_FILE, Manifest};
use crate::node::{NodeKind, ObjectData, Shape, TextData};
use crate::scene::{InstantiateOptions, SceneError, SceneLibrary, instantiate};
use crate::script::ScriptState;
use crate::tree::{NodeId, SceneRunId, SceneTree, TreeError};
use crate::value::Color;
use crate::vfs::{ResPath, Vfs};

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
            EngineError::NoManifest(e) => write!(f, "cannot read {MANIFEST_FILE}: {e}"),
            EngineError::Manifest { diagnostics, .. } => {
                write!(f, "{MANIFEST_FILE} has {} error(s)", diagnostics.len())
            }
            EngineError::UnknownScene(name) => write!(f, "there is no scene named '{name}'"),
            EngineError::Scene { scene, message } => {
                write!(f, "cannot start scene '{scene}':\n{message}")
            }
            EngineError::NoScene => f.write_str("no scene is running"),
            EngineError::Tree(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EngineError {}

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
    manifest: Manifest,
    vfs: Rc<dyn Vfs>,
    library: SceneLibrary,
    current: Option<CurrentScene>,
    pending: Option<SceneRequest>,
    exit_requested: bool,
    options: InstantiateOptions,
    /// Rendered warnings (unknown properties, unresolved overrides, ...) for the log.
    warnings: Vec<String>,
}

impl World {
    /// Takes the warnings collected since the last call (the runner logs them).
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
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

    /// `scene.preload(name)`: parses the scene's file now so the switch is faster.
    pub fn preload_scene(&mut self, name: &str) -> Result<(), EngineError> {
        let entry = self
            .manifest
            .scene(name)
            .ok_or_else(|| EngineError::UnknownScene(name.to_owned()))?;
        if let Some(file) = entry.file.clone() {
            self.library
                .load(self.vfs.as_ref(), &file)
                .map_err(|e| EngineError::Scene {
                    scene: name.to_owned(),
                    message: e.render(self.library.sources()),
                })?;
        }
        Ok(())
    }

    /// `scene.unload(name)`: forgets a preloaded scene.
    pub fn unload_scene(&mut self, name: &str) {
        if let Some(file) = self.manifest.scene(name).and_then(|s| s.file.clone()) {
            self.library.forget(&file);
        }
    }

    /// Adds a detached node to the current scene (as the newest object, drawn on top).
    /// Returns the nodes that entered the tree, children first (for `ready()`).
    pub fn add_object(&mut self, id: NodeId) -> Result<Vec<NodeId>, EngineError> {
        let root = self.current.as_ref().ok_or(EngineError::NoScene)?.root;
        Ok(self.tree.add_child(root, id)?)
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
        self.create_object(name, NodeKind::Text(o, t))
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

/// Where the script layer plugs into the frame. All methods are optional.
pub trait FrameHooks {
    /// Phase 1: touch events → `pressed`/`released` handlers, `input(event)` (M8). Runs
    /// while paused too.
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
            ..DrawList::default()
        };
        Engine {
            world: World {
                registry: ClassRegistry::builtin(),
                tree: SceneTree::new(),
                game: GameSettings::from_defaults(&manifest.game),
                script: ScriptState::default(),
                manifest,
                vfs: Rc::from(vfs),
                library: SceneLibrary::new(),
                current: None,
                pending: None,
                exit_requested: false,
                options: InstantiateOptions::default(),
                warnings: Vec::new(),
            },
            accumulator: 0.0,
            frames: 0,
            physics_steps: 0,
            stats: FrameStats::default(),
            draw_list,
        }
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
                        message: format!("{file}: the root of a scene file must be a 'Node'\n"),
                    });
                }
                made.root
            }
            None => w.tree.create(name, NodeKind::Node)?,
        };
        let entered = w.tree.set_root(root)?;
        w.current = Some(CurrentScene {
            name: name.to_owned(),
            run,
            root,
            script: entry.script.clone(),
        });
        hooks.scene_started(&mut self.world, &entered);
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
                // M10: push script-moved bodies, step Box2D, pull transforms.
                self.physics_steps += 1;
                hooks.collisions(&mut self.world);
            }
            self.accumulator = (self.accumulator - fixed_dt).max(0.0);
            steps += 1;
        }

        // 3. ANIMATE and 4. UPDATE
        let paused = self.world.game.paused;
        let scaled_dt = if paused {
            0.0
        } else {
            dt * self.world.game.effective_time_scale()
        };
        if !paused {
            hooks.animate(&mut self.world, scaled_dt);
            hooks.update(&mut self.world, scaled_dt);
        }

        // 5. FLUSH: destroyed objects, scene change, saves.
        let freed = self.world.tree.flush();
        if !freed.is_empty() {
            hooks.nodes_freed(&mut self.world, &freed);
        }
        match self.world.pending.take() {
            Some(SceneRequest::Switch(name)) => self.start_scene(&name, hooks)?,
            Some(SceneRequest::Restart) => {
                hooks.game_restarting(&mut self.world);
                self.world.game = GameSettings::from_defaults(&self.world.manifest.game);
                self.start(hooks)?;
            }
            None => {}
        }
        hooks.end_of_frame(&mut self.world);

        // 6. GC
        hooks.collect_garbage(&mut self.world);

        // 7. DRAW
        self.stats = FrameStats {
            dt,
            scaled_dt,
            fixed_steps: steps,
            dropped_time: dropped,
            paused,
        };
        hooks.prepare_draw(&mut self.world);
        build_draw_list(
            &self.world.tree,
            &mut DrawAdapter(hooks),
            &mut self.draw_list,
        );
        Ok(&self.draw_list)
    }
}
