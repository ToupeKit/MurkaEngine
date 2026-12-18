//! MurkaPL engine bindings (milestone M5 part B, `docs/engine-api.md`): the VM runs the
//! game's scripts through [`ScriptHooks`], an implementation of [`FrameHooks`].
//!
//! - The VM's host type is the [`World`]: native functions get `&mut World`, and the
//!   bindings keep their own state in [`World::script`] ([`ScriptState`]).
//! - Engine classes `GameObject`, `Text` and `Camera` are native classes; script classes
//!   extend them (`GameObject` by default). A node's VM object is its handle
//!   (`NodeId::to_bits`); at most one VM object exists per node (the *identity*), rooted
//!   while the node lives.
//! - Engine modules (`create`, `destroy`, `find`, `load`, `save`, `scene`, `game`, `screen`,
//!   `draw`, `camera`, ...) are singleton native objects. Parts of later milestones answer
//!   with "not available yet (M…)" errors.
//! - [`Game`] puts an [`Engine`] and the hooks together: start, frames, touches and keys
//!   (M8), presses injected by object name (tests) and the error policy of
//!   `ARCHITECTURE.md` §6.4.

mod anim;
pub(crate) mod check;
pub(crate) mod docs;
mod group;
mod hooks;
mod joystick;
mod loader;
mod modules;
mod objects;
mod save;
mod scroll;
mod shake;
mod sound;
mod values;

use murka_i18n::t;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use murka_lang::{FiberId, NativeClassId, OutputSink, RootHandle, Value, Vm};

use crate::draw::{DrawCmd, DrawList};
use crate::engine::{Engine, EngineError, FrameHooks, World};
use crate::input::{Finger, PointerId, RawInput, TouchPhase, TouchPos};
use crate::tree::NodeId;
use crate::value::Color;
use crate::vfs::{ResPath, Vfs};

pub use check::{CheckDiagnostic, CheckReport, NameUses, check_project, project_name_uses};
pub use hooks::ScriptHooks;
pub use loader::VfsLoader;
pub(crate) use shake::reserved_name_problem;

/// The project files with one of `extensions`, sorted (hidden folders are skipped).
pub fn list_project_files(vfs: &dyn crate::vfs::Vfs, extensions: &[&str]) -> Vec<String> {
    loader::list_files(vfs, extensions)
        .into_iter()
        .map(|p| p.as_str().to_owned())
        .collect()
}

use save::SaveStore;
use values::Slab;

/// Bits of the VM's callback mask (`murka_lang::CALLBACK_NAMES` order).
pub(crate) mod callback {
    pub const READY: u32 = 1 << 0;
    pub const UPDATE: u32 = 1 << 1;
    pub const PHYSICS_UPDATE: u32 = 1 << 2;
    pub const DRAW: u32 = 1 << 3;
    pub const INPUT: u32 = 1 << 4;
    pub const PRESSED: u32 = 1 << 5;
    pub const HOLD: u32 = 1 << 6;
    pub const RELEASED: u32 = 1 << 7;
    pub const COLLISION: u32 = 1 << 8;
}

/// The native classes registered in the VM.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeIds {
    pub game_object: NativeClassId,
    pub text: NativeClassId,
    pub camera: NativeClassId,
    /// `Scroll` objects and their `scroll` part (`docs/m15.1.md` §6).
    pub scroll: NativeClassId,
    pub scroll_position: NativeClassId,
    /// `Joystick` objects and their `knob` and `direction` parts (`docs/m15.1.md` §8).
    pub joystick: NativeClassId,
    pub joystick_knob: NativeClassId,
    pub joystick_direction: NativeClassId,
    pub texture: NativeClassId,
    pub font: NativeClassId,
    pub color: NativeClassId,
    pub body: NativeClassId,
    pub ground_check: NativeClassId,
    pub camera_limit: NativeClassId,
    pub is_touching: NativeClassId,
    pub event: NativeClassId,
    pub touch: NativeClassId,
    pub maker: NativeClassId,
    pub class_factory: NativeClassId,
    pub shape_factory: NativeClassId,
    pub sound: NativeClassId,
    pub animation: NativeClassId,
    /// `load.collision` values and `obj.collision` parts (M14.1).
    pub collision: NativeClassId,
    /// `create.Group` values (`docs/m16.md` §6).
    pub group: NativeClassId,
}

/// The VM object of a node, rooted while the node lives.
pub(crate) struct ObjEntry {
    pub root: RootHandle,
    /// The script class (`None` for objects without a script class).
    pub class: Option<Value>,
    /// The class's callback mask (which engine callbacks it defines).
    pub mask: u32,
}

/// Most `every` timers running at once (`docs/murkapl.md` §7.7). A class-body `every` starts
/// a timer for each object of the class; when its runs create objects of the same class,
/// the timers multiply each frame and would freeze the game. Normal games have far fewer.
pub(crate) const MAX_TIMERS: usize = 10_000;

/// An `every` timer started by a script, until the hooks give it its first due time.
pub(crate) struct NewTimer {
    /// The fiber owner of the code that started it: an object or the scene root.
    pub owner: u64,
    /// Seconds of game time between runs (finite, greater than 0).
    pub interval: f64,
    /// The body: a function without parameters that returns `true` to stop the timer.
    pub body: RootHandle,
}

/// What a running smooth change (`engine-api.md` §8) changes.
pub(crate) enum TweenTarget {
    /// An engine property of a node (`x`, `color`, `texture.scale`, `color.r`).
    Node(NodeId),
    /// A number field of a script object (kept alive while the change runs).
    Field(RootHandle, NodeId),
}

pub(crate) struct Tween {
    pub target: TweenTarget,
    pub property: String,
    pub from: Vec<f64>,
    pub to: Vec<f64>,
    pub duration: f64,
    pub elapsed: f64,
    /// A field that held a whole number changes in whole steps (an `int` lock keeps fitting).
    pub whole: bool,
}

impl Tween {
    pub(crate) fn node(&self) -> NodeId {
        match self.target {
            TweenTarget::Node(id) | TweenTarget::Field(_, id) => id,
        }
    }
}

/// `draw()` state: drawings are collected while a `draw()` callback runs.
#[derive(Default)]
pub(crate) struct DrawState {
    pub active: bool,
    /// `draw.fixed`: every `draw()` call starts with `false`.
    pub fixed: bool,
    pub items: Vec<(bool, DrawCmd)>,
}

/// What an event object (`event` in handlers and `input(event)`) describes.
#[derive(Default)]
pub(crate) struct EventData {
    pub object: Option<NodeId>,
    pub other: Option<NodeId>,
    /// The finger (`event.touch`, and `event.x`/`y`/`id`).
    pub touch: Option<Finger>,
    /// `event.type` of `input(event)`: "down", "move", "up", "key".
    pub kind: Option<&'static str>,
    /// `event.key` of a key event.
    pub key: Option<String>,
    /// `event.scrolled`: `released` because a scroll took the finger.
    pub scrolled: bool,
}

/// The bindings' part of the [`World`].
#[derive(Default)]
pub struct ScriptState {
    pub(crate) ids: Option<NativeIds>,
    /// The identity of every node that has a VM object.
    pub(crate) objects: HashMap<NodeId, ObjEntry>,
    /// Names of destroyed objects whose VM objects may still be used (for "object 'X' was
    /// destroyed"); an entry goes when its VM object is collected.
    pub(crate) graveyard: HashMap<u64, String>,
    /// A `.mscn` node that the next script-class construction takes over instead of
    /// creating a new node.
    pub(crate) adopt: Option<NodeId>,
    pub(crate) textures: Vec<ResPath>,
    pub(crate) fonts: Vec<ResPath>,
    /// Files of `load.collision` values (a value's handle is the index).
    pub(crate) collisions: Vec<ResPath>,
    pub(crate) colors: Slab<Color>,
    pub(crate) events: Slab<EventData>,
    /// Fingers of `touch[i]` and `event.touch` (a snapshot each).
    pub(crate) touches: Slab<Finger>,
    /// Class names reached through `create.class.<Name>` (a maker's handle is the index).
    pub(crate) makers: Vec<String>,
    pub(crate) tweens: Vec<Tween>,
    /// Fibers that a native started and that wait now (`ready()` of an object made by
    /// `create.class`), with their seconds, until the hooks schedule them.
    pub(crate) started_waits: Vec<(FiberId, f64)>,
    /// `every` timers started since the hooks last looked (`docs/m16.md` §5.4).
    pub(crate) new_timers: Vec<NewTimer>,
    /// `every` timers the hooks run now (kept in step by the hooks), for the cap
    /// [`MAX_TIMERS`].
    pub(crate) timer_count: usize,
    pub(crate) draw: DrawState,
    pub(crate) saves: SaveStore,
    /// Errors and warnings for the runner's log.
    pub(crate) log: Vec<String>,
    /// Out-of-range values set by scripts are errors (editor and desktop runs, which stop
    /// on errors) instead of being clamped (exported games), `engine-api.md` §4.3.
    pub(crate) strict_ranges: bool,
    /// Scene script paths and their scenes (scene scripts are not shared between scenes).
    pub(crate) scene_scripts: HashMap<String, String>,
}

/// How a game runs.
#[derive(Clone, Debug)]
pub struct GameConfig {
    /// Editor runs and desktop `murka run` stop at the first uncaught script error; exported
    /// games log it and go on (`ARCHITECTURE.md` §6.4, decision D9).
    pub stop_on_error: bool,
    /// Per script call or fiber resume (5 s in editor runs, none in exported games, D10).
    pub script_timeout: Option<Duration>,
    /// Where `save.data` keeps its file; `None` keeps saves in memory only.
    pub save_dir: Option<PathBuf>,
    /// Seed of the `random` module (tests); `None` seeds from the clock.
    pub random_seed: Option<u64>,
    /// Collect garbage on every allocation (tests of the bindings' rooting).
    pub gc_stress: bool,
    /// Where the default font (Noto Sans) comes from: found on disk by default (desktop,
    /// tests), read from the APK's assets by the Android host.
    pub default_font: crate::text::DefaultFont,
    /// Draw the outlines of the physics bodies over the game (`murka run
    /// --debug-physics`); [`Game::set_physics_debug`] switches it while the game runs.
    pub physics_debug: bool,
}

impl Default for GameConfig {
    fn default() -> Self {
        GameConfig {
            stop_on_error: true,
            script_timeout: Some(Duration::from_secs(5)),
            save_dir: None,
            random_seed: None,
            gc_stress: false,
            default_font: crate::text::DefaultFont::Search,
            physics_debug: false,
        }
    }
}

/// Why a game cannot go on.
#[derive(Debug)]
pub enum GameError {
    Engine(EngineError),
    /// The project's scripts have compile errors (rendered with positions).
    Compile(String),
    /// An uncaught script error stopped the game (rendered with the trace).
    Script(String),
}

impl GameError {
    /// The full message with `file:line:col` positions.
    pub fn render(&self) -> String {
        match self {
            GameError::Engine(e) => e.render(),
            GameError::Compile(text) | GameError::Script(text) => text.clone(),
        }
    }
}

impl fmt::Display for GameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GameError::Engine(e) => write!(f, "{e}"),
            GameError::Compile(_) => f.write_str(&t!(CoreGameScriptsHaveErrors)),
            GameError::Script(_) => f.write_str(&t!(CoreGameScriptErrorStopped)),
        }
    }
}

impl std::error::Error for GameError {}

impl From<EngineError> for GameError {
    fn from(e: EngineError) -> Self {
        GameError::Engine(e)
    }
}

/// A game with scripts: the engine plus the MurkaPL bindings.
pub struct Game {
    pub engine: Engine,
    pub hooks: ScriptHooks,
}

impl Game {
    /// Opens a project (reads `project.mproj`, sets up the VM). Nothing runs yet.
    pub fn open(vfs: Box<dyn Vfs>, config: GameConfig) -> Result<Game, GameError> {
        let (mut engine, warnings) = Engine::open(vfs)?;
        engine
            .world
            .text
            .set_default_font(config.default_font.clone());
        let sources = {
            let mut sources = murka_lang::SourceMap::new();
            let text = engine
                .world
                .vfs()
                .read_to_string(&ResPath::new(crate::manifest::MANIFEST_FILE).map_err(|e| {
                    GameError::Engine(EngineError::NoManifest(std::io::Error::other(e)))
                })?)
                .unwrap_or_default();
            sources.add(crate::manifest::MANIFEST_FILE, text);
            sources
        };
        if !warnings.is_empty() {
            let text = murka_lang::render_diagnostics(&warnings, &sources);
            engine.world.script.log.push(text);
        }
        engine.world.physics.debug_draw = config.physics_debug;
        let hooks = ScriptHooks::new(&mut engine.world, &config);
        Ok(Game { engine, hooks })
    }

    /// Draws the outlines of the physics bodies over the game from the next frame on.
    pub fn set_physics_debug(&mut self, on: bool) {
        self.engine.world.physics.debug_draw = on;
    }

    pub fn physics_debug(&self) -> bool {
        self.engine.world.physics.debug_draw
    }

    /// The mixer, for a host with an audio device: it renders it from the device's
    /// callback ([`murka_audio::Mixer::render`]). Without this call the game renders it
    /// into nothing each frame (a null output: tests, `--headless`, no sound device).
    pub fn take_mixer(&mut self) -> Option<murka_audio::Mixer> {
        self.engine.world.audio.take_mixer()
    }

    /// Gives the mixer back when the device could not be used.
    pub fn return_mixer(&mut self, mixer: murka_audio::Mixer) {
        self.engine.world.audio.return_mixer(mixer);
    }

    /// The app went to the background (or came back): sounds pause where they are.
    pub fn set_audio_paused(&mut self, paused: bool) {
        self.engine.world.audio.set_output_paused(paused);
    }

    /// Where `print` writes (stdout by default).
    pub fn set_output(&mut self, output: Box<dyn OutputSink>) {
        self.hooks.vm.set_output(output);
    }

    /// Compiles every script of the project, then starts the main scene. A project with a
    /// compile error anywhere does not start.
    pub fn start(&mut self) -> Result<(), GameError> {
        self.hooks
            .compile_all(&mut self.engine.world)
            .map_err(GameError::Compile)?;
        self.engine.start(&mut self.hooks)?;
        self.after_call()
    }

    /// Runs one frame of `dt` seconds.
    pub fn frame(&mut self, dt: f64) -> Result<&DrawList, GameError> {
        if let Some(error) = self.hooks.failure() {
            return Err(GameError::Script(error.to_owned()));
        }
        self.engine.frame(dt, &mut self.hooks)?;
        self.after_call()?;
        Ok(self.engine.draw_list())
    }

    fn after_call(&mut self) -> Result<(), GameError> {
        self.hooks.vm.flush_output();
        let warnings = self.engine.world.take_warnings();
        self.engine.world.script.log.extend(warnings);
        match self.hooks.failure() {
            Some(error) => Err(GameError::Script(error.to_owned())),
            None => Ok(()),
        }
    }

    /// A touch in surface pixels (origin top-left, y down), as Android and the desktop
    /// window report it. It is handled in the next frame's input phase.
    pub fn touch(&mut self, phase: TouchPhase, id: PointerId, x: f64, y: f64) {
        self.engine
            .world
            .input
            .touch(phase, id, TouchPos::Surface([x, y]));
    }

    /// A touch in screen coordinates (game pixels, origin at the screen center, y up: where
    /// `fixed` objects are, and the world with the camera at rest). For tests and
    /// `murka run --input`.
    pub fn touch_at(&mut self, phase: TouchPhase, id: PointerId, x: f64, y: f64) {
        self.engine
            .world
            .input
            .touch(phase, id, TouchPos::Screen([x, y]));
    }

    /// A key went down (`"back"`, `"left"`, `"space"`, ...); handled in the next frame.
    /// `"back"` also runs the scripts' `func back()` (`engine-api.md` §22.3).
    pub fn key(&mut self, name: &str) {
        self.engine.world.input.push(RawInput::Key(name.to_owned()));
    }

    /// Whether the game defines a `func back()` that Back would run now (top level of the
    /// current scene's script or of an imported file; a class's `back` does not count).
    /// The editor run uses it: without one Back returns to the editor.
    pub fn has_back_handler(&self) -> bool {
        !self.hooks.back_handlers(&self.engine.world).is_empty()
    }

    /// A finger goes down on the (oldest) object named `name`, without hit testing: `pressed`
    /// handlers run in the next frame's input phase and `hold` handlers run every physics
    /// step until [`Game::release`]. `event.touch` is `nil` (for tests).
    pub fn press(&mut self, name: &str) {
        self.hooks.inject(hooks::Injected::Press(name.to_owned()));
    }

    /// The finger on `name` lifts: `released` handlers run in the next frame.
    pub fn release(&mut self, name: &str) {
        self.hooks.inject(hooks::Injected::Release(name.to_owned()));
    }

    /// [`Game::press`] and [`Game::release`] in the same frame.
    pub fn tap(&mut self, name: &str) {
        self.press(name);
        self.release(name);
    }

    /// Errors and warnings logged since the last call (rendered).
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.engine.world.script.log)
    }

    /// Uncaught script errors so far (in a game that goes on after errors, all of them).
    pub fn error_count(&self) -> usize {
        self.hooks.error_count()
    }

    /// `game.exit` was called.
    pub fn exit_requested(&self) -> bool {
        self.engine.world.exit_requested()
    }

    pub fn world(&self) -> &World {
        &self.engine.world
    }

    /// The VM object of the (oldest) object named `name` in the current scene.
    pub fn object(&mut self, name: &str) -> Option<Value> {
        let id = modules::find_object(&self.engine.world, name)?;
        objects::object_value(&mut self.hooks.vm, &mut self.engine.world, id).ok()
    }

    pub fn vm(&mut self) -> &mut Vm<World> {
        &mut self.hooks.vm
    }

    /// The text snapshot of the last frame's `DrawList`.
    pub fn snapshot(&self) -> String {
        self.engine.draw_list().snapshot(&self.engine.world.tree)
    }

    /// Where `save.data` keeps its file, for hosts that choose the place after opening the
    /// project (the desktop window uses the manifest's package). Call it before
    /// [`Game::start`]; `None` keeps saves in memory.
    pub fn set_save_dir(&mut self, dir: Option<PathBuf>) {
        self.engine.world.script.saves = SaveStore::new(dir);
    }

    /// Writes pending saves now (the frame loop also does this at the end of each frame).
    pub fn flush_saves(&mut self) -> Result<(), String> {
        self.engine.world.script.saves.flush()
    }
}

// `Game` drives the engine with its own hooks; keep the trait object path checked.
const _: fn(&mut ScriptHooks) -> &mut dyn FrameHooks = |h| h;
