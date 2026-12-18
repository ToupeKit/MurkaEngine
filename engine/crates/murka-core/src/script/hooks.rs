//! [`ScriptHooks`]: the frame loop's [`FrameHooks`] backed by the MurkaPL VM
//! (`docs/engine-api.md` §7, §9, §15, §17).
//!
//! - Every entry that may `wait` (the scene script's top level and its `ready()`, each
//!   object's `ready()`, each event handler call) runs on its own fiber. The owner of a
//!   fiber is its object (`NodeId::to_bits`) or the scene root, so destroying the object or
//!   ending the scene cancels it. Waiting fibers wake in the ANIMATE phase on a virtual clock
//!   that follows `game.timeScale` and stops while `game.paused`.
//! - `update`, `physicsUpdate` and `draw` are plain calls marked with `Vm::without_wait`.
//! - Errors follow `ARCHITECTURE.md` §6.4: logged with their trace; with `stop_on_error` the
//!   game stops at the first one, otherwise the failing call is skipped.

use murka_i18n::t;
use std::collections::{HashMap, HashSet};

use murka_lang::{
    FiberId, FiberOwner, FiberResult, RootHandle, ScriptError, Value, Vm, VmConfig,
    render_diagnostics,
};

use super::loader::VfsLoader;
use super::objects::{self, new_event_with, object_value, register_object};
use super::save::SaveStore;
use super::values::from_data;
use super::{DrawState, EventData, GameConfig, TweenTarget, callback, check, modules};
use crate::draw::{DrawCmd, DrawSink};
use crate::engine::{CurrentScene, FrameHooks, World};
use crate::input::{self, Finger, InputEvent, KEY_BACK, PointerId};
use crate::node::NodeKind;
use crate::tree::{NodeId, SceneTree, ScriptSpec};

const NO_WAIT_UPDATE: &str = "wait does not work in update(dt): it runs every frame and must \
    finish in that frame; start waiting code from ready() or an event handler";
const NO_WAIT_PHYSICS: &str = "wait does not work in physicsUpdate(dt): it runs every physics \
    step and must finish in that step; start waiting code from ready() or an event handler";
const NO_WAIT_DRAW: &str = "wait does not work in draw(): it runs every frame while the frame \
    is drawn";
const NO_WAIT_INPUT: &str = "wait does not work in input(event): it runs for every touch and \
    key; start waiting code from an event handler like func pressed(\"Name\")";

/// The press events: an object with a handler for one of them takes touches (§7.1).
const PRESS_EVENTS: [&str; 3] = ["pressed", "hold", "released"];
const PRESS_BITS: u32 = callback::PRESSED | callback::HOLD | callback::RELEASED;

/// Slack for float error of the virtual clock (60 frames of 1/60 s wake a `wait(1)`).
const CLOCK_EPSILON: f64 = 1e-9;

/// Most runs of one `every` timer in one frame (`docs/m16.md` §5.2): `every 1 ms` cannot
/// freeze the game; the runs it is behind beyond this are dropped.
const MAX_TIMER_RUNS: u32 = 10;

/// A running `every` timer (`docs/m16.md` §5.4).
struct Timer {
    /// Tells timers apart while runs add and remove timers.
    id: u64,
    /// Fiber owner: an object (`NodeId::to_bits`) or the scene root.
    owner: u64,
    interval: f64,
    /// Game time of the next run; advanced by `interval` each time, so it does not drift.
    due: f64,
    body: RootHandle,
    /// The fiber of the last run: while it waits, due runs are skipped (runs never overlap).
    fiber: Option<FiberId>,
    /// Due times handled in this frame, for the cap of [`MAX_TIMER_RUNS`].
    runs: u32,
}

/// Presses injected by object name (tests; no hit testing, no finger).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Injected {
    Press(String),
    Release(String),
}

/// The MurkaPL side of a running game.
pub struct ScriptHooks {
    pub(crate) vm: Vm<World>,
    stop_on_error: bool,
    /// Game time in seconds (scaled, not counting pauses).
    clock: f64,
    /// Suspended fibers and when they wake, in the order they started waiting.
    waiting: Vec<(FiberId, f64)>,
    /// `every` timers in the order they were made.
    timers: Vec<Timer>,
    next_timer: u64,
    /// The current scene script's module.
    scene_module: Option<RootHandle>,
    /// The scene script's top-level fiber, when it waited before defining `ready()`: the
    /// scene's `ready()` runs when that fiber finishes (`engine-api.md` §22.1).
    ready_after: Option<FiberId>,
    /// The error that stopped the game (rendered).
    failed: Option<String>,
    errors: usize,
    /// Names of objects an injected press is on ([`super::Game::press`]).
    held: Vec<String>,
    queue: Vec<Injected>,
    /// The object each finger is on (the one it pressed, until it lifts or slides off).
    on_objects: Vec<(PointerId, NodeId)>,
    /// `draw()` output of this frame, per object and for the scene.
    drawn: HashMap<NodeId, Vec<(bool, DrawCmd)>>,
    scene_drawn: Vec<(bool, DrawCmd)>,
}

impl ScriptHooks {
    /// A VM with the engine classes, modules and compile-time host information for the
    /// project in `world`.
    pub fn new(world: &mut World, config: &GameConfig) -> ScriptHooks {
        let mut vm: Vm<World> = Vm::new(VmConfig {
            script_timeout: config.script_timeout,
            random_seed: config.random_seed,
            gc: murka_lang::GcConfig {
                stress: config.gc_stress,
                ..murka_lang::GcConfig::default()
            },
            ..VmConfig::default()
        });
        vm.set_loader(Box::new(VfsLoader::new(world.vfs_rc())));
        let mut failed = None;
        match objects::register_classes(&mut vm) {
            Ok(ids) => world.script.ids = Some(ids),
            Err(e) => {
                failed = Some(format!(
                    "{}\n",
                    t!(CoreScriptInternalError, error = e.to_string())
                ))
            }
        }
        if failed.is_none() {
            if let Err(e) = modules::register_modules(&mut vm, world) {
                failed = Some(format!(
                    "{}\n",
                    t!(CoreScriptInternalError, error = e.to_string())
                ));
            }
        }
        check::configure_host(&mut vm, world);
        world.script.saves = SaveStore::new(config.save_dir.clone());
        world.script.strict_ranges = config.stop_on_error;
        world.script.scene_scripts = world
            .manifest()
            .scenes
            .iter()
            .filter_map(|s| Some((s.script.as_ref()?.as_str().to_owned(), s.name.clone())))
            .collect();
        ScriptHooks {
            vm,
            stop_on_error: config.stop_on_error,
            clock: 0.0,
            waiting: Vec::new(),
            timers: Vec::new(),
            next_timer: 0,
            scene_module: None,
            ready_after: None,
            failed,
            errors: 0,
            held: Vec::new(),
            queue: Vec::new(),
            on_objects: Vec::new(),
            drawn: HashMap::new(),
            scene_drawn: Vec::new(),
        }
    }

    /// The error that stopped the game, if any.
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn error_count(&self) -> usize {
        self.errors
    }

    /// Game time so far (follows `game.timeScale`, stops while paused).
    pub fn clock(&self) -> f64 {
        self.clock
    }

    /// Fibers waiting for their time.
    pub fn waiting_fibers(&self) -> usize {
        self.waiting.len()
    }

    /// Running `every` timers.
    pub fn timer_count(&self) -> usize {
        self.timers.len()
    }

    pub(crate) fn inject(&mut self, input: Injected) {
        self.queue.push(input);
    }

    fn running(&self) -> bool {
        self.failed.is_none()
    }

    /// Compiles every script of the project; the rendered errors if there are any.
    pub(crate) fn compile_all(&mut self, world: &mut World) -> Result<(), String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let result = check::compile_scripts(&mut self.vm, world);
        let warnings = self.vm.take_warnings();
        if !warnings.is_empty() {
            world
                .script
                .log
                .push(render_diagnostics(&warnings, self.vm.sources()));
        }
        if result.errors.is_empty() && result.problems.is_empty() {
            return Ok(());
        }
        let mut text = render_diagnostics(&result.errors, self.vm.sources());
        for p in result.problems {
            text.push_str(&format!("error: {p}\n"));
        }
        Err(text)
    }

    // ---- errors ----------------------------------------------------------------------------

    fn report(&mut self, w: &mut World, e: &ScriptError) {
        let text = e.render(self.vm.sources());
        self.report_text(w, text);
    }

    fn report_text(&mut self, w: &mut World, text: String) {
        let text = if text.ends_with('\n') {
            text
        } else {
            format!("{text}\n")
        };
        self.errors += 1;
        w.script.log.push(text.clone());
        if self.stop_on_error && self.failed.is_none() {
            self.failed = Some(text);
        }
    }

    // ---- fibers ----------------------------------------------------------------------------

    /// Schedules the fibers that natives started and that wait now (`create.class` runs
    /// `ready()` until its first `wait`).
    /// Also gives the `every` timers that scripts started their first due time: one
    /// interval from now (`docs/m16.md` §5.2).
    fn schedule_started(&mut self, w: &mut World) {
        for (id, seconds) in std::mem::take(&mut w.script.started_waits) {
            self.waiting.push((id, self.clock + seconds));
        }
        for timer in std::mem::take(&mut w.script.new_timers) {
            self.next_timer += 1;
            self.timers.push(Timer {
                id: self.next_timer,
                owner: timer.owner,
                interval: timer.interval,
                due: self.clock + timer.interval,
                body: timer.body,
                fiber: None,
                runs: 0,
            });
        }
        w.script.timer_count = self.timers.len();
    }

    fn resume(&mut self, w: &mut World, id: FiberId) {
        let result = self.vm.resume(w, id);
        self.schedule_started(w);
        // A run of an `every` body that returned `true`: its `break` (§5.4).
        if matches!(result, FiberResult::Finished(Value::Bool(true))) {
            self.remove_timers(w, |t| t.fiber == Some(id));
        }
        let ended = !matches!(result, FiberResult::Suspended(_));
        let cancelled = matches!(result, FiberResult::Cancelled);
        match result {
            FiberResult::Suspended(request) => {
                self.waiting.push((id, self.clock + request.seconds));
            }
            FiberResult::Failed(e) => self.report(w, &e),
            FiberResult::Finished(_) | FiberResult::Cancelled => {}
        }
        if ended && self.ready_after == Some(id) {
            self.ready_after = None;
            if !cancelled {
                self.run_scene_ready(w);
            }
        }
    }

    /// Runs the `every` timers due at or before game time `upto` in the order they were
    /// made, each once for every due time passed and at most [`MAX_TIMER_RUNS`] times in a
    /// frame (`docs/m16.md` §5.2). Each run is a fiber of the timer's owner; while the last
    /// run still waits, a due run is skipped. Timers that runs start now are not due before
    /// their first interval.
    fn run_timers(&mut self, w: &mut World, upto: f64) {
        let ids: Vec<u64> = self.timers.iter().map(|t| t.id).collect();
        for id in ids {
            loop {
                if !self.running() {
                    return;
                }
                // A run may stop this timer, destroy its owner or end the scene.
                let Some(timer) = self.timers.iter_mut().find(|t| t.id == id) else {
                    break;
                };
                if timer.due > upto {
                    break;
                }
                if timer.runs == MAX_TIMER_RUNS {
                    timer.due = self.clock + timer.interval;
                    break;
                }
                timer.runs += 1;
                timer.due += timer.interval;
                if timer.fiber.is_some_and(|f| self.vm.fiber_exists(f)) {
                    continue;
                }
                let body = self.vm.rooted(&timer.body);
                let fiber = self.vm.spawn_call(body, &[], FiberOwner(timer.owner));
                timer.fiber = Some(fiber);
                self.resume(w, fiber);
            }
        }
    }

    /// Removes the timers that `stop` picks; their waiting runs are cancelled.
    fn remove_timers(&mut self, w: &mut World, stop: impl Fn(&Timer) -> bool) {
        let (gone, kept): (Vec<Timer>, Vec<Timer>) = std::mem::take(&mut self.timers)
            .into_iter()
            .partition(|t| stop(t));
        self.timers = kept;
        for timer in gone {
            if let Some(f) = timer.fiber {
                self.vm.cancel_fiber(f);
            }
            self.vm.unroot(timer.body);
        }
        w.script.timer_count = self.timers.len();
    }

    /// Starts the scene script's `ready()` (if it defines one) on a fiber of the scene.
    fn run_scene_ready(&mut self, w: &mut World) {
        if !self.running() {
            return;
        }
        if let Some(f) = self.scene_callback("ready") {
            let id = self.vm.spawn_call(f, &[], FiberOwner(Self::scene_owner(w)));
            self.resume(w, id);
        }
    }

    fn spawn_method(
        &mut self,
        w: &mut World,
        object: Value,
        name: &str,
        args: &[Value],
        owner: u64,
    ) {
        let id = self.vm.spawn_method(object, name, args, FiberOwner(owner));
        self.resume(w, id);
    }

    /// A plain call where `wait` is an error with `message`.
    fn call_no_wait(
        &mut self,
        w: &mut World,
        message: &str,
        f: impl FnOnce(&mut Vm<World>, &mut World) -> Result<Value, ScriptError>,
    ) {
        let result = self.vm.without_wait(message, |vm| f(vm, w));
        self.schedule_started(w);
        if let Err(e) = result {
            self.report(w, &e);
        }
    }

    fn scene_owner(w: &World) -> u64 {
        w.current_scene().map_or(0, |s| s.root.to_bits())
    }

    /// A top-level function of the scene script (`update`, `draw`, `ready`, ...).
    fn scene_callback(&self, name: &str) -> Option<Value> {
        let module = self.vm.rooted(self.scene_module.as_ref()?);
        let f = self.vm.module_var(module, name)?;
        (!f.is_nil()).then_some(f)
    }

    /// `update(dt)` / `physicsUpdate(dt)`: the scene script first, then objects in tree
    /// order (over a snapshot; destroyed objects are skipped).
    fn run_callbacks(&mut self, w: &mut World, name: &str, bit: u32, dt: f64, message: &str) {
        if !self.running() {
            return;
        }
        let args = [Value::Float(dt)];
        if let Some(f) = self.scene_callback(name) {
            self.call_no_wait(w, message, |vm, w| vm.call(w, f, &args));
        }
        for id in w.tree.tree_order() {
            if !self.running() {
                return;
            }
            let Some(entry) = w.script.objects.get(&id) else {
                continue;
            };
            if entry.mask & bit == 0 || !w.tree.is_alive(id) {
                continue;
            }
            let object = self.vm.rooted(&entry.root);
            self.call_no_wait(w, message, |vm, w| vm.call_method(w, object, name, &args));
        }
    }

    // ---- scene start -----------------------------------------------------------------------

    /// Creates the script instance of a `.mscn` node (`ARCHITECTURE.md` §6.2): class body
    /// and `init()` on the existing node, then the scene's values, then the `fields`.
    fn attach(&mut self, w: &mut World, id: NodeId, spec: &ScriptSpec) -> Result<(), String> {
        let where_ = format!("'{}' ({})", w.tree.path_of(id), spec.path);
        let path = spec.path.as_str();
        let module = self
            .vm
            .load_module(w, path)
            .map_err(|e| e.render(self.vm.sources()))?;
        let index = self.vm.project_index();
        let in_file: Vec<String> = index
            .classes()
            .into_iter()
            .filter(|(_, p)| *p == path)
            .map(|(c, _)| c.to_owned())
            .collect();
        let class_name = match &spec.class {
            Some(c) if in_file.contains(c) => c.clone(),
            Some(c) => return Err(t!(CoreScriptNoClass, place = where_, class = c)),
            None => {
                let engine: Vec<&String> = in_file
                    .iter()
                    .filter(|c| {
                        self.vm
                            .module_var(module, c)
                            .and_then(|v| self.vm.class_native_base(v))
                            .is_some()
                    })
                    .collect();
                match engine.as_slice() {
                    [one] => (*one).clone(),
                    [] => return Err(t!(CoreScriptNoObjectClass, place = where_)),
                    _ => {
                        return Err(t!(CoreScriptSeveralClasses, place = where_));
                    }
                }
            }
        };
        let class = self
            .vm
            .module_var(module, &class_name)
            .ok_or_else(|| t!(CoreScriptClassMissing, place = where_, class = class_name))?;
        let before = w.tree.get(id).map(|n| n.kind.clone());
        w.script.adopt = Some(id);
        let made = self.vm.call(w, class, &[]);
        w.script.adopt = None;
        let object = made.map_err(|e| e.render(self.vm.sources()))?;
        if let Some(before) = before {
            restore_scene_values(w, id, &before);
        }
        for (name, data) in &spec.fields {
            let value = from_data(&mut self.vm, data)
                .map_err(|e| t!(CoreScriptWhereError, place = where_, error = e.message))?;
            self.vm.store_field(object, name, value).map_err(|e| {
                t!(
                    CoreScriptFieldError,
                    place = where_,
                    name = name,
                    error = e.message
                )
            })?;
        }
        register_object(&mut self.vm, w, id, object);
        Ok(())
    }

    // ---- events ----------------------------------------------------------------------------

    /// Runs the handlers of `event` for the (oldest) object named `name`.
    fn dispatch_name(&mut self, w: &mut World, event: &str, bit: u32, name: &str) {
        if let Some(target) = modules::find_object(w, name) {
            self.dispatch(w, event, bit, target, None);
        }
    }

    /// Runs the handlers of `event` for object `target`: its own callback method (`func
    /// pressed()` in its class), the file handlers `func pressed("name")` of its name, and
    /// the class handlers `func pressed("name")` of every object (`engine-api.md` §7.1).
    /// Objects sharing a name each react for themselves: `event.object` is `target`.
    fn dispatch(
        &mut self,
        w: &mut World,
        event: &str,
        bit: u32,
        target: NodeId,
        finger: Option<Finger>,
    ) {
        self.dispatch_with(w, event, bit, target, finger, false);
    }

    /// [`Self::dispatch`] with `event.scrolled` (a `released` because a scroll took the
    /// finger, `docs/m15.1.md` §6).
    fn dispatch_with(
        &mut self,
        w: &mut World,
        event: &str,
        bit: u32,
        target: NodeId,
        finger: Option<Finger>,
        scrolled: bool,
    ) {
        if !self.running() {
            return;
        }
        let Some(name) = w.tree.get(target).map(|n| n.name().to_owned()) else {
            return;
        };
        let name = name.as_str();
        let data = EventData {
            object: Some(target),
            touch: finger,
            scrolled,
            ..EventData::default()
        };
        let made = object_value(&mut self.vm, w, target)
            .and_then(|object| Ok((object, new_event_with(&mut self.vm, w, data)?)));
        let (object, ev) = match made {
            Ok(v) => v,
            Err(e) => return self.report_text(w, format!("runtime error: {}", e.message)),
        };
        let ev_root = self.vm.root(ev);
        let mask = w.script.objects.get(&target).map_or(0, |e| e.mask);
        if mask & bit != 0 {
            self.spawn_method(w, object, event, &[ev], target.to_bits());
        }
        let current = w
            .current_scene()
            .and_then(|s| s.script.as_ref())
            .map(|p| p.as_str().to_owned());
        // The filter is the object's name or a group it belongs to (`docs/m16.md` §6.6).
        let in_groups: Vec<String> = w
            .groups
            .groups_of(&w.tree, target)
            .map(str::to_owned)
            .collect();
        let matches = |h: &murka_lang::EventHandler| {
            h.decl.event == event
                && h.decl.filter == murka_lang::HandlerFilter::Name
                && h.decl
                    .filters
                    .first()
                    .is_some_and(|f| f == name || in_groups.contains(f))
        };
        for (path, module) in self.vm.loaded_modules() {
            let other_scene =
                w.script.scene_scripts.contains_key(&path) && current.as_deref() != Some(&path);
            if other_scene {
                continue;
            }
            for h in self.vm.module_handlers(module) {
                if !self.running() || !matches(&h) {
                    continue;
                }
                match self
                    .vm
                    .spawn_handler(&h, None, ev, FiberOwner(Self::scene_owner(w)))
                {
                    Ok(f) => self.resume(w, f),
                    Err(e) => self.report(w, &e),
                }
            }
        }
        for id in w.tree.tree_order() {
            let Some((class, root)) = w
                .script
                .objects
                .get(&id)
                .and_then(|e| Some((e.class?, self.vm.rooted(&e.root))))
            else {
                continue;
            };
            for h in self.vm.class_handlers(class) {
                if !self.running() || !matches(&h) || !w.tree.is_alive(id) {
                    continue;
                }
                match self
                    .vm
                    .spawn_handler(&h, Some(root), ev, FiberOwner(id.to_bits()))
                {
                    Ok(f) => self.resume(w, f),
                    Err(e) => self.report(w, &e),
                }
            }
        }
        self.vm.unroot(ev_root);
    }

    /// Does a `collision` handler's filter (a name, or a class with `.class`) match `id`?
    fn filter_matches(
        &self,
        w: &World,
        filter: murka_lang::HandlerFilter,
        text: &str,
        id: NodeId,
    ) -> bool {
        match filter {
            murka_lang::HandlerFilter::Name => w.groups.name_matches(&w.tree, id, text),
            murka_lang::HandlerFilter::Class => modules::is_of_class(&self.vm, w, id, text),
        }
    }

    /// The (object, other) orientations of a new contact `a`–`b` that a two-name (or
    /// one-name) handler runs for: `func collision("A", "B")` once, with `event.object`
    /// the `A`; `func collision("A")` once for every object of the pair named `A`.
    fn collision_orientations(
        &self,
        w: &World,
        h: &murka_lang::EventHandler,
        a: NodeId,
        b: NodeId,
    ) -> Vec<(NodeId, NodeId)> {
        let f = h.decl.filter;
        match h.decl.filters.as_slice() {
            [first] => [(a, b), (b, a)]
                .into_iter()
                .filter(|&(this, _)| self.filter_matches(w, f, first, this))
                .collect(),
            [first, second] => [(a, b), (b, a)]
                .into_iter()
                .find(|&(this, other)| {
                    self.filter_matches(w, f, first, this)
                        && self.filter_matches(w, f, second, other)
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Runs one collision handler for (`this`, `other`) on a fiber (`receiver`: the
    /// object a class handler runs for; `owner`: who owns the fiber).
    fn run_collision_handler(
        &mut self,
        w: &mut World,
        h: &murka_lang::EventHandler,
        receiver: Option<Value>,
        this: NodeId,
        other: NodeId,
        owner: u64,
    ) {
        if !self.running() || !w.tree.is_alive(this) || !w.tree.is_alive(other) {
            return;
        }
        let data = EventData {
            object: Some(this),
            other: Some(other),
            ..EventData::default()
        };
        let ev = match new_event_with(&mut self.vm, w, data) {
            Ok(v) => v,
            Err(e) => return self.report_text(w, format!("runtime error: {}", e.message)),
        };
        let root = self.vm.root(ev);
        match self.vm.spawn_handler(h, receiver, ev, FiberOwner(owner)) {
            Ok(f) => self.resume(w, f),
            Err(e) => self.report(w, &e),
        }
        self.vm.unroot(root);
    }

    /// The handlers of one new contact between `a` and `b` (`a` the older object,
    /// `engine-api.md` §7.1, §22.6): for each of the two objects (the older first), its
    /// class's `func collision(other)` / `func collision()` method and its one-name class
    /// handlers (`func collision("Enemy")`, `func collision.class("Enemy")`: this object
    /// touched that); then the handlers at the top level of the loaded files, in the order
    /// they are written; then two-name class handlers (`func collision("A", "B")` in a
    /// class), for every object of that class.
    fn dispatch_collision(&mut self, w: &mut World, a: NodeId, b: NodeId) {
        for (this, other) in [(a, b), (b, a)] {
            if !self.running() || !w.tree.is_alive(this) || !w.tree.is_alive(other) {
                continue;
            }
            let Some((class, mask, root)) = w
                .script
                .objects
                .get(&this)
                .map(|e| (e.class, e.mask, self.vm.rooted(&e.root)))
            else {
                continue;
            };
            if mask & callback::COLLISION != 0 {
                let params = class.and_then(|c| self.vm.method_params(c, "collision"));
                // `func collision()` has the hidden `event`; `func collision(other)` gets
                // the other object.
                let arg = if params.as_deref() == Some(&["event".to_owned()][..]) {
                    let data = EventData {
                        object: Some(this),
                        other: Some(other),
                        ..EventData::default()
                    };
                    new_event_with(&mut self.vm, w, data)
                } else {
                    object_value(&mut self.vm, w, other)
                };
                match arg {
                    Ok(arg) => {
                        self.spawn_method(w, root, "collision", &[arg], this.to_bits());
                    }
                    Err(e) => self.report_text(w, format!("runtime error: {}", e.message)),
                }
            }
            let Some(class) = class else { continue };
            for h in self.vm.class_handlers(class) {
                if h.decl.event != "collision" || h.decl.filters.len() != 1 {
                    continue;
                }
                if !w.tree.is_alive(this) || !w.tree.is_alive(other) {
                    break;
                }
                if self.filter_matches(w, h.decl.filter, &h.decl.filters[0], other) {
                    self.run_collision_handler(w, &h, Some(root), this, other, this.to_bits());
                }
            }
        }
        let current = w
            .current_scene()
            .and_then(|s| s.script.as_ref())
            .map(|p| p.as_str().to_owned());
        for (path, module) in self.vm.loaded_modules() {
            if w.script.scene_scripts.contains_key(&path) && current.as_deref() != Some(&path) {
                continue;
            }
            for h in self.vm.module_handlers(module) {
                if h.decl.event != "collision" || !self.running() {
                    continue;
                }
                for (this, other) in self.collision_orientations(w, &h, a, b) {
                    let owner = Self::scene_owner(w);
                    self.run_collision_handler(w, &h, None, this, other, owner);
                }
            }
        }
        // Two-name class handlers are rare, and this runs for every new contact: walk the
        // tree (a fresh list of every object) only when an object's class has one. Answers
        // are kept per class for this contact only.
        let mut has_pair: HashMap<murka_lang::GcRef, bool> = HashMap::new();
        let mut class_has_pair = |vm: &Vm<World>, class: Value| -> bool {
            let Some(key) = class.as_obj() else {
                return false;
            };
            *has_pair.entry(key).or_insert_with(|| {
                vm.class_handlers(class)
                    .iter()
                    .any(|h| h.decl.event == "collision" && h.decl.filters.len() == 2)
            })
        };
        let any_pair = w
            .script
            .objects
            .values()
            .filter_map(|e| e.class)
            .any(|class| class_has_pair(&self.vm, class));
        if !any_pair {
            return;
        }
        for id in w.tree.tree_order() {
            let Some((class, root)) = w
                .script
                .objects
                .get(&id)
                .and_then(|e| Some((e.class?, self.vm.rooted(&e.root))))
            else {
                continue;
            };
            if !class_has_pair(&self.vm, class) {
                continue;
            }
            for h in self.vm.class_handlers(class) {
                if h.decl.event != "collision" || h.decl.filters.len() != 2 {
                    continue;
                }
                if !self.running() || !w.tree.is_alive(id) {
                    break;
                }
                for (this, other) in self.collision_orientations(w, &h, a, b) {
                    self.run_collision_handler(w, &h, Some(root), this, other, id.to_bits());
                }
            }
        }
    }

    /// Names that some active press handler (`func pressed("A")`, `hold`, `released`) is
    /// written for: in the loaded files (not other scenes' scripts) and in the classes of
    /// the objects that exist.
    fn press_names(&self, w: &World) -> HashSet<String> {
        let mut names = HashSet::new();
        let mut take = |h: &murka_lang::EventHandler| {
            if PRESS_EVENTS.contains(&h.decl.event.as_str())
                && h.decl.filter == murka_lang::HandlerFilter::Name
            {
                if let Some(f) = h.decl.filters.first() {
                    names.insert(f.clone());
                }
            }
        };
        let current = w
            .current_scene()
            .and_then(|s| s.script.as_ref())
            .map(|p| p.as_str().to_owned());
        for (path, module) in self.vm.loaded_modules() {
            if w.script.scene_scripts.contains_key(&path) && current.as_deref() != Some(&path) {
                continue;
            }
            for h in self.vm.module_handlers(module) {
                take(&h);
            }
        }
        let mut seen: HashSet<String> = HashSet::new();
        for entry in w.script.objects.values() {
            let Some(class) = entry.class else { continue };
            let Some(class_name) = self.vm.class_name(class) else {
                continue;
            };
            if !seen.insert(class_name.to_owned()) {
                continue;
            }
            for h in self.vm.class_handlers(class) {
                take(&h);
            }
        }
        names
    }

    /// Does object `id` take touches: does it have a press handler (`engine-api.md` §7.1:
    /// objects without one do not block touches)?
    fn pressable(&self, w: &World, id: NodeId, names: &HashSet<String>) -> bool {
        let own = w
            .script
            .objects
            .get(&id)
            .is_some_and(|e| e.mask & PRESS_BITS != 0);
        own || w.tree.get(id).is_some_and(|n| names.contains(n.name()))
            || w.groups.groups_of(&w.tree, id).any(|g| names.contains(g))
    }

    /// The objects that define `input(event)`, in tree order (a snapshot for the frame:
    /// objects made meanwhile join next frame, like other callbacks).
    fn input_listeners(&self, w: &World) -> Vec<NodeId> {
        w.tree
            .tree_order()
            .into_iter()
            .filter(|id| {
                w.script
                    .objects
                    .get(id)
                    .is_some_and(|e| e.mask & callback::INPUT != 0)
            })
            .collect()
    }

    /// `input(event)` of the scene script, then of every listener.
    fn run_input_callbacks(&mut self, w: &mut World, ev: &InputEvent, listeners: &[NodeId]) {
        if !self.running() {
            return;
        }
        let scene = self.scene_callback("input");
        let objects: Vec<(NodeId, Value)> = listeners
            .iter()
            .filter_map(|&id| Some((id, self.vm.rooted(&w.script.objects.get(&id)?.root))))
            .collect();
        if scene.is_none() && objects.is_empty() {
            return;
        }
        let data = EventData {
            touch: ev.finger().copied(),
            kind: Some(ev.kind()),
            key: match ev {
                InputEvent::Key(k) => Some(k.clone()),
                _ => None,
            },
            ..EventData::default()
        };
        let event = match new_event_with(&mut self.vm, w, data) {
            Ok(v) => v,
            Err(e) => {
                self.report_text(w, format!("runtime error: {}", e.message));
                return;
            }
        };
        let root = self.vm.root(event);
        let args = [event];
        if let Some(f) = scene {
            self.call_no_wait(w, NO_WAIT_INPUT, |vm, w| vm.call(w, f, &args));
        }
        for (id, object) in objects {
            if !self.running() {
                break;
            }
            if !w.tree.is_alive(id) {
                continue;
            }
            self.call_no_wait(w, NO_WAIT_INPUT, |vm, w| {
                vm.call_method(w, object, "input", &args)
            });
        }
        self.vm.unroot(root);
    }

    /// The `func back()` handlers Back would run now: the top-level ones of the current
    /// scene's script and of the imported files (scripts of other scenes do not count).
    pub fn back_handlers(&self, w: &World) -> Vec<Value> {
        let current = w
            .current_scene()
            .and_then(|s| s.script.as_ref())
            .map(|p| p.as_str().to_owned());
        let mut handlers = Vec::new();
        for (path, module) in self.vm.loaded_modules() {
            if w.script.scene_scripts.contains_key(&path) && current.as_deref() != Some(&path) {
                continue;
            }
            if let Some(f) = self.vm.module_var(module, "back") {
                if self.vm.type_name(f) == "func" {
                    handlers.push(f);
                }
            }
        }
        handlers
    }

    /// Back: runs the top-level `func back()` of the scene script and of every imported file
    /// on a fiber each (so `wait` works). Without one, Back does nothing: the game never
    /// closes by itself (`engine-api.md` §22.3).
    fn run_back(&mut self, w: &mut World) {
        let handlers = self.back_handlers(w);
        for f in handlers {
            if !self.running() {
                break;
            }
            let id = self.vm.spawn_call(f, &[], FiberOwner(Self::scene_owner(w)));
            self.resume(w, id);
        }
    }

    /// A finger went down: the topmost object under it that takes touches is pressed. A
    /// scroll covers what is below it: a finger on a scroll (on one of its objects or on its
    /// empty area) is also watched by the scroll, which takes it past `deadzone`
    /// (`docs/m15.1.md` §6).
    ///
    /// A joystick takes the finger when it is the topmost object under it and holds no
    /// finger yet (a second finger on a held joystick goes to what is below); the finger
    /// then presses nothing else (`docs/m15.1.md` §8).
    fn finger_down(&mut self, w: &mut World, f: &Finger, names: &HashSet<String>) {
        let mut target = None;
        let mut scroll = None;
        let mut joystick = None;
        for id in input::objects_under(&w.tree, f) {
            if matches!(
                w.tree.get(id).map(|n| &n.kind),
                Some(NodeKind::Joystick(..))
            ) {
                if !w.joystick_is_free(id) {
                    continue;
                }
                joystick = Some(id);
                if self.pressable(w, id, names) {
                    target = Some(id);
                }
                break;
            }
            if matches!(w.tree.get(id).map(|n| &n.kind), Some(NodeKind::Scroll(..))) {
                scroll = Some(id);
                if self.pressable(w, id, names) {
                    target = Some(id);
                }
                break;
            }
            if self.pressable(w, id, names) {
                target = Some(id);
                scroll = crate::scroll::enclosing_scroll(&w.tree, id);
                break;
            }
        }
        if let Some(joystick) = joystick {
            w.joystick_finger_down(f, joystick);
        }
        if let Some(scroll) = scroll {
            w.scroll_finger_down(f, scroll);
        }
        if let Some(target) = target {
            self.on_objects.push((f.id, target));
            self.dispatch(w, "pressed", callback::PRESSED, target, Some(*f));
        }
    }

    /// A finger moved: past its scroll's `deadzone` the scroll takes it, and the object it
    /// pressed is released at once with `event.scrolled` (so `hold` stops and every
    /// `pressed` still gets its `released`).
    fn finger_move(&mut self, w: &mut World, f: &Finger) {
        w.joystick_finger_move(f);
        if !w.scroll_finger_move(f) {
            return;
        }
        if let Some(i) = self.on_objects.iter().position(|&(id, _)| id == f.id) {
            let (_, target) = self.on_objects.remove(i);
            if w.tree.is_alive(target) {
                self.dispatch_with(w, "released", callback::RELEASED, target, Some(*f), true);
            }
        }
    }

    /// A finger lifted: its object is released.
    fn finger_up(&mut self, w: &mut World, f: &Finger) {
        if let Some(i) = self.on_objects.iter().position(|&(id, _)| id == f.id) {
            let (_, target) = self.on_objects.remove(i);
            if w.tree.is_alive(target) {
                self.dispatch(w, "released", callback::RELEASED, target, Some(*f));
            }
        }
    }

    /// Fingers that are no longer on their object (it slid off, or the object moved away)
    /// release it; fingers of destroyed objects just let go.
    fn check_slide_off(&mut self, w: &mut World) {
        for (id, target) in self.on_objects.clone() {
            if !self.running() {
                return;
            }
            // A joystick keeps its finger wherever it goes.
            if w.joystick_holds(target, id) {
                continue;
            }
            let finger = w.input.finger(id).copied();
            let on = match finger {
                Some(f) => input::object_contains(&w.tree, target, &f),
                None => false,
            };
            if on {
                continue;
            }
            self.on_objects.retain(|&(i, t)| (i, t) != (id, target));
            if let (Some(f), true) = (finger, w.tree.is_alive(target)) {
                self.dispatch(w, "released", callback::RELEASED, target, Some(f));
            }
        }
    }

    /// Runs the `draw()` of one object or of the scene and returns its drawings.
    fn run_draw(
        &mut self,
        w: &mut World,
        call: impl FnOnce(&mut Vm<World>, &mut World) -> Result<Value, ScriptError>,
    ) -> Vec<(bool, DrawCmd)> {
        w.script.draw = DrawState {
            active: true,
            fixed: false,
            items: Vec::new(),
        };
        self.call_no_wait(w, NO_WAIT_DRAW, call);
        w.script.draw.active = false;
        std::mem::take(&mut w.script.draw.items)
    }
}

/// After the class body set its defaults on a `.mscn` node, the values placed in the editor
/// win again: every property that the scene set to something other than the registry
/// default is restored (a value equal to the default counts as not set).
fn restore_scene_values(w: &mut World, id: NodeId, before: &NodeKind) {
    let class = before.class();
    let restore: Vec<(&'static str, crate::classdb::PropValue)> = w
        .registry
        .properties(class)
        .into_iter()
        // `objects` is restored whole below (it may hold objects, not only names).
        .filter(|p| p.name != "name" && p.name != "xy" && p.name != "objects" && !p.read_only)
        .filter_map(|p| {
            let v = before.get(p.name)?;
            (v != *w.registry.default_of(class, p)).then_some((p.name, v))
        })
        .collect();
    if let Some(node) = w.tree.get_mut(id) {
        for (name, value) in restore {
            let _ = node.kind.set(name, value);
        }
        if let (NodeKind::Scroll(_, scene), NodeKind::Scroll(_, now)) = (before, &mut node.kind) {
            if !scene.members.is_empty() {
                now.members = scene.members.clone();
            }
        }
    }
}

fn replay(items: Vec<(bool, DrawCmd)>, sink: &mut DrawSink<'_>) {
    for (fixed, cmd) in items {
        sink.fixed = fixed;
        sink.push(cmd);
    }
    sink.fixed = false;
}

impl FrameHooks for ScriptHooks {
    fn input(&mut self, w: &mut World) {
        for input in std::mem::take(&mut self.queue) {
            match input {
                Injected::Press(name) => {
                    self.dispatch_name(w, "pressed", callback::PRESSED, &name);
                    if !self.held.contains(&name) {
                        self.held.push(name);
                    }
                }
                Injected::Release(name) => {
                    self.held.retain(|h| *h != name);
                    self.dispatch_name(w, "released", callback::RELEASED, &name);
                }
            }
        }
        let events = w.input.take_events();
        if events.is_empty() {
            w.update_joysticks();
            self.check_slide_off(w);
            return;
        }
        let listeners = self.input_listeners(w);
        // Which names have press handlers, computed once for the frame's first Down.
        let mut names: Option<HashSet<String>> = None;
        for ev in &events {
            if !self.running() {
                break;
            }
            match ev {
                InputEvent::Down(f) => {
                    let names = names.get_or_insert_with(|| self.press_names(w));
                    self.finger_down(w, f, names);
                }
                InputEvent::Up(f) => {
                    // A joystick reads 0 again before its `released` runs.
                    w.joystick_finger_up(f);
                    w.scroll_finger_up(f);
                    self.finger_up(w, f);
                }
                InputEvent::Move(f) => self.finger_move(w, f),
                InputEvent::Key(_) => {}
            }
            self.run_input_callbacks(w, ev, &listeners);
            if matches!(ev, InputEvent::Key(k) if k == KEY_BACK) && self.running() {
                self.run_back(w);
            }
        }
        w.update_joysticks();
        self.check_slide_off(w);
    }

    fn hold(&mut self, w: &mut World, _dt: f64) {
        for name in self.held.clone() {
            if modules::find_object(w, &name).is_none() {
                self.held.retain(|h| *h != name);
                continue;
            }
            self.dispatch_name(w, "hold", callback::HOLD, &name);
        }
        // One `hold` per object and step, even with several fingers on it.
        let mut done: Vec<NodeId> = Vec::new();
        for (id, target) in self.on_objects.clone() {
            if done.contains(&target) || !w.tree.is_alive(target) {
                continue;
            }
            done.push(target);
            let finger = w.input.finger(id).copied();
            self.dispatch(w, "hold", callback::HOLD, target, finger);
        }
    }

    fn physics_update(&mut self, w: &mut World, dt: f64) {
        self.run_callbacks(
            w,
            "physicsUpdate",
            callback::PHYSICS_UPDATE,
            dt,
            NO_WAIT_PHYSICS,
        );
    }

    fn collisions(&mut self, w: &mut World) {
        for (a, b) in w.physics.take_collisions() {
            if !self.running() {
                return;
            }
            self.dispatch_collision(w, a, b);
        }
    }

    fn animate(&mut self, w: &mut World, dt: f64) {
        self.schedule_started(w);
        self.clock += dt;
        modules::advance_tweens(&mut self.vm, w, dt);
        let now = self.clock + CLOCK_EPSILON;
        for timer in &mut self.timers {
            timer.runs = 0;
        }
        let (mut due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|&(_, wake)| wake <= now);
        self.waiting = later;
        // Events of this frame in game-time order (`murkapl.md` §21.4): fibers by wake time
        // (equal times in the order they started waiting), and before each woken fiber the
        // timer runs due at or before its wake time, so `every 250 ms` has run 8 times when
        // a `wait 2 s` started with it ends.
        due.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (id, wake) in due {
            if !self.running() {
                break;
            }
            self.run_timers(w, (wake + CLOCK_EPSILON).min(now));
            if self.running() && self.vm.fiber_exists(id) {
                self.resume(w, id);
            }
        }
        self.run_timers(w, now);
        let vm = &self.vm;
        self.waiting.retain(|&(id, _)| vm.fiber_exists(id));
    }

    fn update(&mut self, w: &mut World, dt: f64) {
        self.run_callbacks(w, "update", callback::UPDATE, dt, NO_WAIT_UPDATE);
    }

    fn nodes_freed(&mut self, w: &mut World, freed: &[NodeId]) {
        for &id in freed {
            if let Some(entry) = w.script.objects.remove(&id) {
                self.vm.unroot(entry.root);
            }
            self.vm.cancel_fibers_of(FiberOwner(id.to_bits()));
            let bits = id.to_bits();
            self.remove_timers(w, |t| t.owner == bits);
        }
        let mut i = 0;
        while i < w.script.tweens.len() {
            if freed.contains(&w.script.tweens[i].node()) {
                let t = w.script.tweens.remove(i);
                if let TweenTarget::Field(root, _) = t.target {
                    self.vm.unroot(root);
                }
            } else {
                i += 1;
            }
        }
    }

    fn scene_ending(&mut self, w: &mut World, scene: &CurrentScene) {
        let names: Vec<(u64, String)> = w
            .script
            .objects
            .keys()
            .filter_map(|&id| Some((id.to_bits(), w.tree.name_any(id)?.to_owned())))
            .collect();
        w.script.graveyard.extend(names);
        self.vm.cancel_fibers_of(FiberOwner(scene.root.to_bits()));
        // Every timer belongs to the scene or to one of its objects (§5.2).
        self.remove_timers(w, |_| true);
        for timer in std::mem::take(&mut w.script.new_timers) {
            self.vm.unroot(timer.body);
        }
        self.ready_after = None;
        if let Some(root) = self.scene_module.take() {
            self.vm.unroot(root);
        }
        self.held.clear();
        self.on_objects.clear();
        w.scroll.clear_fingers();
    }

    fn scene_started(&mut self, w: &mut World, entered: &[NodeId]) {
        self.held.clear();
        // Fingers still down from the last scene press nothing here until they lift.
        self.on_objects.clear();
        w.scroll.clear_fingers();
        if !self.running() {
            return;
        }
        for &id in entered {
            let spec = w.tree.get(id).and_then(|n| n.script.clone());
            if let Some(spec) = spec {
                if let Err(message) = self.attach(w, id, &spec) {
                    self.report_text(w, message);
                }
            }
            if !self.running() {
                return;
            }
        }
        for &id in entered {
            let Some(entry) = w.script.objects.get(&id) else {
                continue;
            };
            if entry.mask & callback::READY != 0 && w.tree.is_alive(id) {
                let object = self.vm.rooted(&entry.root);
                self.spawn_method(w, object, "ready", &[], id.to_bits());
            }
            if !self.running() {
                return;
            }
        }
        let Some(scene) = w.current_scene().cloned() else {
            return;
        };
        if let Some(path) = &scene.script {
            match self
                .vm
                .spawn_module(path.as_str(), FiberOwner(scene.root.to_bits()))
            {
                Ok((module, fiber)) => {
                    self.scene_module = Some(self.vm.root(module));
                    self.resume(w, fiber);
                    // The scene's ready() runs once: after the top-level code finishes, or at
                    // its first wait when ready() is defined by then; otherwise when the
                    // top-level code finishes later (`resume`).
                    let waiting = self.vm.fiber_exists(fiber);
                    if waiting && self.scene_callback("ready").is_none() {
                        self.ready_after = Some(fiber);
                    } else {
                        self.run_scene_ready(w);
                    }
                }
                Err(_) if !w.vfs().exists(path) => {
                    let text = check::missing_scene_file("script", path, &scene.name);
                    self.report_text(w, format!("error: {text}"));
                }
                Err(e) => {
                    let text = e.render(self.vm.sources());
                    self.report_text(w, text);
                }
            }
        }
        let warnings = self.vm.take_warnings();
        if !warnings.is_empty() {
            w.script
                .log
                .push(render_diagnostics(&warnings, self.vm.sources()));
        }
    }

    fn game_restarting(&mut self, _w: &mut World) {
        self.vm.reset_globals();
    }

    fn end_of_frame(&mut self, w: &mut World) {
        if let Err(message) = w.script.saves.flush() {
            w.script.log.push(format!("warning: {message}\n"));
        }
    }

    fn collect_garbage(&mut self, w: &mut World) {
        self.vm.collect_garbage_if_needed();
        self.vm.run_finalizers(w);
    }

    fn prepare_draw(&mut self, w: &mut World) {
        self.drawn.clear();
        self.scene_drawn.clear();
        if !self.running() {
            return;
        }
        for id in w.tree.tree_order() {
            let Some(entry) = w.script.objects.get(&id) else {
                continue;
            };
            // A hidden object (or one under a hidden parent) shows nothing, so its `draw()`
            // does not run either (Godot-like); `update` still does.
            if entry.mask & callback::DRAW == 0 || crate::input::is_hidden(&w.tree, id) {
                continue;
            }
            let object = self.vm.rooted(&entry.root);
            let items = self.run_draw(w, |vm, w| vm.call_method(w, object, "draw", &[]));
            if !items.is_empty() {
                self.drawn.insert(id, items);
            }
        }
        if let Some(f) = self.scene_callback("draw") {
            self.scene_drawn = self.run_draw(w, |vm, w| vm.call(w, f, &[]));
        }
    }

    fn draw_object(&mut self, _tree: &SceneTree, node: NodeId, sink: &mut DrawSink<'_>) {
        if let Some(items) = self.drawn.remove(&node) {
            replay(items, sink);
        }
    }

    fn draw_scene(&mut self, _tree: &SceneTree, sink: &mut DrawSink<'_>) {
        replay(std::mem::take(&mut self.scene_drawn), sink);
    }
}
