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

use std::collections::HashMap;

use murka_lang::{
    FiberId, FiberOwner, FiberResult, RootHandle, ScriptError, Value, Vm, VmConfig,
    render_diagnostics,
};

use super::loader::VfsLoader;
use super::objects::{self, new_event, object_value, register_object};
use super::save::SaveStore;
use super::values::from_data;
use super::{DrawState, GameConfig, TweenTarget, callback, check, modules};
use crate::draw::{DrawCmd, DrawSink};
use crate::engine::{CurrentScene, FrameHooks, World};
use crate::node::NodeKind;
use crate::tree::{NodeId, SceneTree, ScriptSpec};

const NO_WAIT_UPDATE: &str = "wait does not work in update(dt): it runs every frame and must \
    finish in that frame; start waiting code from ready() or an event handler";
const NO_WAIT_PHYSICS: &str = "wait does not work in physicsUpdate(dt): it runs every physics \
    step and must finish in that step; start waiting code from ready() or an event handler";
const NO_WAIT_DRAW: &str = "wait does not work in draw(): it runs every frame while the frame \
    is drawn";

/// Slack for float error of the virtual clock (60 frames of 1/60 s wake a `wait(1)`).
const CLOCK_EPSILON: f64 = 1e-9;

/// Input that stands in for touches until M8.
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
    /// The current scene script's module.
    scene_module: Option<RootHandle>,
    /// The scene script's top-level fiber, when it waited before defining `ready()`: the
    /// scene's `ready()` runs when that fiber finishes (`engine-api.md` §22.1).
    ready_after: Option<FiberId>,
    /// The error that stopped the game (rendered).
    failed: Option<String>,
    errors: usize,
    /// Names of objects a (simulated) finger is on.
    held: Vec<String>,
    queue: Vec<Injected>,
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
            Err(e) => failed = Some(format!("internal error: {e}\n")),
        }
        if failed.is_none() {
            if let Err(e) = modules::register_modules(&mut vm, world) {
                failed = Some(format!("internal error: {e}\n"));
            }
        }
        check::configure_host(&mut vm, world);
        world.script.saves = SaveStore::new(config.save_dir.clone());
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
            scene_module: None,
            ready_after: None,
            failed,
            errors: 0,
            held: Vec::new(),
            queue: Vec::new(),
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
    fn schedule_started(&mut self, w: &mut World) {
        for (id, seconds) in std::mem::take(&mut w.script.started_waits) {
            self.waiting.push((id, self.clock + seconds));
        }
    }

    fn resume(&mut self, w: &mut World, id: FiberId) {
        let result = self.vm.resume(w, id);
        self.schedule_started(w);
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
            Some(c) => return Err(format!("{where_}: the script has no class '{c}'")),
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
                    [] => return Err(format!("{where_}: the script has no object class")),
                    _ => {
                        return Err(format!(
                            "{where_}: the script has several classes; choose one with \
                             class = \"Name\" in the scene"
                        ));
                    }
                }
            }
        };
        let class = self
            .vm
            .module_var(module, &class_name)
            .ok_or_else(|| format!("{where_}: class '{class_name}' is missing"))?;
        let before = w.tree.get(id).map(|n| n.kind.clone());
        w.script.adopt = Some(id);
        let made = self.vm.call(w, class, &[]);
        w.script.adopt = None;
        let object = made.map_err(|e| e.render(self.vm.sources()))?;
        if let Some(before) = before {
            restore_scene_values(w, id, &before);
        }
        for (name, data) in &spec.fields {
            let value =
                from_data(&mut self.vm, data).map_err(|e| format!("{where_}: {}", e.message))?;
            self.vm
                .store_field(object, name, value)
                .map_err(|e| format!("{where_}: field '{name}': {}", e.message))?;
        }
        register_object(&mut self.vm, w, id, object);
        Ok(())
    }

    // ---- events ----------------------------------------------------------------------------

    /// Runs the handlers of `event` for the object named `name`: its own callback method
    /// (`func pressed()` in its class), the file handlers `func pressed("name")`, and the
    /// class handlers `func pressed("name")` of every object (`engine-api.md` §7.1).
    fn dispatch(&mut self, w: &mut World, event: &str, bit: u32, name: &str) {
        if !self.running() {
            return;
        }
        let Some(target) = modules::find_object(w, name) else {
            return;
        };
        let made = object_value(&mut self.vm, w, target)
            .and_then(|object| Ok((object, new_event(&mut self.vm, w, Some(target))?)));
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
        let matches = |h: &murka_lang::EventHandler| {
            h.decl.event == event
                && h.decl.filter == murka_lang::HandlerFilter::Name
                && h.decl.filters.first().map(String::as_str) == Some(name)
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
        .filter(|p| p.name != "name" && p.name != "xy")
        .filter_map(|p| {
            let v = before.get(p.name)?;
            (v != p.default).then_some((p.name, v))
        })
        .collect();
    if let Some(node) = w.tree.get_mut(id) {
        for (name, value) in restore {
            let _ = node.kind.set(name, value);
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
                    self.dispatch(w, "pressed", callback::PRESSED, &name);
                    if !self.held.contains(&name) {
                        self.held.push(name);
                    }
                }
                Injected::Release(name) => {
                    self.held.retain(|h| *h != name);
                    self.dispatch(w, "released", callback::RELEASED, &name);
                }
            }
        }
    }

    fn hold(&mut self, w: &mut World, _dt: f64) {
        for name in self.held.clone() {
            if modules::find_object(w, &name).is_none() {
                self.held.retain(|h| *h != name);
                continue;
            }
            self.dispatch(w, "hold", callback::HOLD, &name);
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

    fn animate(&mut self, w: &mut World, dt: f64) {
        self.schedule_started(w);
        self.clock += dt;
        modules::advance_tweens(&mut self.vm, w, dt);
        let now = self.clock + CLOCK_EPSILON;
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|&(_, wake)| wake <= now);
        self.waiting = later;
        for (id, _) in due {
            if !self.running() {
                break;
            }
            if self.vm.fiber_exists(id) {
                self.resume(w, id);
            }
        }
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
        self.ready_after = None;
        if let Some(root) = self.scene_module.take() {
            self.vm.unroot(root);
        }
        self.held.clear();
    }

    fn scene_started(&mut self, w: &mut World, entered: &[NodeId]) {
        self.held.clear();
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
            if entry.mask & callback::DRAW == 0 {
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
