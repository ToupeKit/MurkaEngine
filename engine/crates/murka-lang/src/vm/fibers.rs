//! Fibers and `wait` (`docs/murkapl.md` §21.4, `docs/engine-api.md` §9).
//!
//! The host spawns a fiber for one entry into the scripts (a module's top-level code, a
//! function, a method, an event handler) and resumes it; a suspending native such as `wait`
//! stops it with a [`WaitRequest`], and a later [`Vm::resume`] goes on after that call. Which
//! fibers to resume and when is the host's business (the engine wakes them in the ANIMATE
//! step of a frame; `murka script` sleeps).
//!
//! Every fiber has its own value stack, call frames, open upvalues and `try` handlers. The
//! running fiber lives in `Vm::fiber`, so the dispatch loop does not know about fibers; the
//! others wait in slots, which are GC roots. A fiber can only suspend in its own outermost
//! dispatch loop: a script function called by a native (a sort key function, `toString`, an
//! engine hook) runs in a nested loop on the Rust stack, which cannot be saved, so `wait`
//! there is an error, as are entries the host marks with [`Vm::without_wait`] and imports.
//!
//! Cancelling a fiber drops it at once: its `finally` blocks do not run (engine-api.md §9:
//! waiting code of a destroyed object or an ended scene just stops).

use std::rc::Rc;
use std::time::Instant;

use super::{CallOutcome, Fiber, Raise, RuntimeError, Target, Vm};
use crate::diagnostic::{MurkaError, ScriptError};
use crate::heap::{Heap, ModuleState, Object, Upvalue};
use crate::value::{GcRef, Value};

use super::events::EventHandler;

/// `Vm::fiber_key` of the root fiber, on which the host's plain calls run.
pub(super) const ROOT_FIBER: u32 = u32::MAX;

/// A spawned fiber. Stale ids (of a fiber that finished or was cancelled) are detected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FiberId {
    index: u32,
    generation: u32,
}

/// An opaque tag the host gives a fiber when it spawns it (for example the id of the game
/// object or scene the code belongs to), so it can cancel all fibers of an owner at once
/// ([`Vm::cancel_fibers_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FiberOwner(pub u64);

/// What a suspended fiber waits for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaitRequest {
    /// Seconds of game time to wait; `0` means "until the next frame". Never negative or
    /// NaN.
    pub seconds: f64,
}

/// The outcome of [`Vm::resume`].
#[derive(Debug)]
pub enum FiberResult {
    /// The fiber's code returned this value; the fiber is gone. The value is not rooted.
    Finished(Value),
    /// The fiber waits; resume it again later with the same id.
    Suspended(WaitRequest),
    /// An uncaught error (or a script timeout) ended the fiber; it is gone.
    Failed(ScriptError),
    /// The fiber was cancelled while it ran (by a native calling [`Vm::cancel_fiber`]) and
    /// was dropped when it next suspended.
    Cancelled,
}

/// Why `wait` cannot suspend the running code.
#[derive(Clone, Debug)]
pub(super) enum NoWait {
    /// A plain host call ([`Vm::call`]), not a fiber.
    NotFiber,
    /// A script function called by a native (a nested dispatch loop).
    Native,
    /// The top-level code of an imported module.
    Import,
    /// An entry the host marked, with its message.
    Host(Rc<str>),
}

impl NoWait {
    fn message(&self) -> String {
        match self {
            NoWait::NotFiber => {
                "wait cannot be used here: this code was not started as a fiber".to_owned()
            }
            NoWait::Native => "wait cannot be used in a function that is called by a built-in \
                               function (such as a sort key function or toString)"
                .to_owned(),
            NoWait::Import => "wait does not work while a file is being imported".to_owned(),
            NoWait::Host(message) => message.to_string(),
        }
    }
}

/// How a fiber that has not run yet starts; its callee (or receiver) and arguments are on
/// its stack already.
#[derive(Clone, Copy, Debug)]
pub(super) enum Start {
    Func,
    /// A method by (interned) name.
    Method(Value),
    /// A method function with the receiver in slot 0.
    Bound(Value),
}

pub(super) struct FiberEntry {
    pub(super) fiber: Fiber,
    owner: FiberOwner,
    /// Set until the first resume: how to start, and the number of arguments.
    start: Option<(Start, usize)>,
    /// The module whose top-level code this fiber runs ([`Vm::spawn_module`]).
    module: Option<GcRef>,
    running: bool,
    /// Cancelled while running: dropped at its next suspension.
    cancelled: bool,
}

impl FiberEntry {
    /// Marks what the entry keeps alive besides its fiber.
    pub(super) fn mark(&self, heap: &mut Heap) {
        match self.start {
            Some((Start::Method(v) | Start::Bound(v), _)) => heap.mark_value(v),
            Some((Start::Func, _)) | None => {}
        }
        if let Some(m) = self.module {
            heap.mark_ref(m);
        }
    }
}

#[derive(Default)]
pub(super) struct FiberSlot {
    generation: u32,
    pub(super) entry: Option<FiberEntry>,
}

/// How the dispatch loop of a resumed fiber stopped.
enum RunOutcome {
    Finished(Value),
    Suspended(WaitRequest),
    Failed(ScriptError),
}

/// An error about the host's use of the fiber API (not raised by script code).
fn host_error(message: &str) -> ScriptError {
    ScriptError {
        error_value: Value::Nil,
        message: message.to_owned(),
        trace: Vec::new(),
        catchable: true,
        hints: Vec::new(),
    }
}

/// Closes the open upvalues of a fiber that is not running, so closures that outlive it
/// keep the variables' last values (§21.2).
fn close_parked_upvalues(heap: &mut Heap, fiber: &mut Fiber) {
    for u in fiber.open_upvalues.drain(..) {
        if let Object::Upvalue(Upvalue::Open(_, at)) = heap.get(u) {
            let value = fiber.stack.get(*at).copied().unwrap_or(Value::Nil);
            *heap.get_mut(u) = Object::Upvalue(Upvalue::Closed(value));
        }
    }
    fiber.stack.clear();
    fiber.frames.clear();
    fiber.handlers.clear();
}

impl<H> Vm<H> {
    // ---- spawning ---------------------------------------------------------------------------

    /// Spawns a fiber that will call `f(args...)` when first resumed. Nothing runs yet; the
    /// values are kept alive by the fiber. May be called from a native.
    pub fn spawn_call(&mut self, f: Value, args: &[Value], owner: FiberOwner) -> FiberId {
        self.spawn_target(Target::Func(f), args, owner, None)
    }

    /// Spawns a fiber that will call method `name` of `obj` (like [`Vm::call_method`]).
    pub fn spawn_method(
        &mut self,
        obj: Value,
        name: &str,
        args: &[Value],
        owner: FiberOwner,
    ) -> FiberId {
        let name = self.intern(name);
        self.spawn_target(Target::Method(obj, name), args, owner, None)
    }

    /// Spawns a fiber that will run an event handler (like [`Vm::call_handler`]).
    pub fn spawn_handler(
        &mut self,
        handler: &EventHandler,
        receiver: Option<Value>,
        event: Value,
        owner: FiberOwner,
    ) -> Result<FiberId, ScriptError> {
        let target = self.handler_target(handler, receiver)?;
        Ok(self.spawn_target(target, &[event], owner, None))
    }

    /// Compiles the module at `path` (and its imports, like [`Vm::load_module`]) and spawns
    /// a fiber for its top-level code. The new module object is registered under its path
    /// at once (replacing an earlier one), so it is visible to imports while its code waits;
    /// it counts as loaded when the fiber finishes (or is cancelled) and is forgotten if the
    /// fiber fails. Returns the module and the fiber.
    pub fn spawn_module(
        &mut self,
        path: &str,
        owner: FiberOwner,
    ) -> Result<(Value, FiberId), MurkaError> {
        let path = self.entry_path(path)?;
        self.compile_graph(&path, None, None)?;
        self.spawn_compiled_module(&path, owner)
    }

    /// Like [`Vm::spawn_module`] for source text named `name` (as [`Vm::run_source`]).
    pub fn spawn_source(
        &mut self,
        name: &str,
        text: &str,
        owner: FiberOwner,
    ) -> Result<(Value, FiberId), MurkaError> {
        self.check_source_size(name, text)?;
        self.compile_graph(name, Some(name.to_owned()), Some(text))?;
        self.spawn_compiled_module(name, owner)
    }

    fn spawn_compiled_module(
        &mut self,
        path: &str,
        owner: FiberOwner,
    ) -> Result<(Value, FiberId), MurkaError> {
        let (module, main) = self.new_entry_module(path)?;
        let id = self.spawn_target(Target::Func(Value::Obj(main)), &[], owner, Some(module));
        Ok((Value::Obj(module), id))
    }

    fn spawn_target(
        &mut self,
        target: Target,
        args: &[Value],
        owner: FiberOwner,
        module: Option<GcRef>,
    ) -> FiberId {
        let (first, start) = match target {
            Target::Func(f) => (f, Start::Func),
            Target::Method(receiver, name) => (receiver, Start::Method(name)),
            Target::Bound(receiver, method) => (receiver, Start::Bound(method)),
        };
        let mut fiber = Fiber::default();
        fiber.stack.reserve(args.len() + 1);
        fiber.stack.push(first);
        fiber.stack.extend_from_slice(args);
        let entry = FiberEntry {
            fiber,
            owner,
            start: Some((start, args.len())),
            module,
            running: false,
            cancelled: false,
        };
        let index = match self.free_fibers.pop() {
            Some(i) => i,
            None => {
                // Slots are reused, so this needs ~4 billion live fibers (memory runs out
                // long before).
                let i = u32::try_from(self.fibers.len())
                    .ok()
                    .filter(|&i| i != ROOT_FIBER)
                    .expect("too many fibers");
                self.fibers.push(FiberSlot::default());
                i
            }
        };
        let slot = &mut self.fibers[index as usize];
        slot.entry = Some(entry);
        FiberId {
            index,
            generation: slot.generation,
        }
    }

    // ---- queries ----------------------------------------------------------------------------

    fn slot(&self, id: FiberId) -> Option<&FiberEntry> {
        self.fibers
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.entry.as_ref())
    }

    /// True while the fiber exists (spawned, suspended or running).
    pub fn fiber_exists(&self, id: FiberId) -> bool {
        self.slot(id).is_some()
    }

    /// The owner given when the fiber was spawned.
    pub fn fiber_owner(&self, id: FiberId) -> Option<FiberOwner> {
        self.slot(id).map(|e| e.owner)
    }

    /// The fiber that is running (for a native that wants to know which code called it),
    /// or `None` for the host's plain calls.
    pub fn current_fiber(&self) -> Option<FiberId> {
        let slot = self.fibers.get(self.fiber_key as usize)?;
        Some(FiberId {
            index: self.fiber_key,
            generation: slot.generation,
        })
    }

    /// Number of existing fibers.
    pub fn fiber_count(&self) -> usize {
        self.fibers.iter().filter(|s| s.entry.is_some()).count()
    }

    // ---- resuming ---------------------------------------------------------------------------

    /// Runs the fiber until it finishes, fails or suspends again. Only the host may resume
    /// (not a native while scripts run; a native uses [`Vm::resume_nested`]). The script
    /// timeout counts from here, for this resume only (§21.6). Finalizers of collected engine
    /// objects run afterwards, as after [`Vm::call`].
    pub fn resume(&mut self, host: &mut H, id: FiberId) -> FiberResult {
        if self.native_depth != 0 {
            return FiberResult::Failed(host_error(
                "a fiber can only be resumed by the host, not while a script runs",
            ));
        }
        self.resume_fiber(host, id)
    }

    /// For a native: runs fiber `id` on top of the code that called the native, until the
    /// fiber finishes, fails or suspends (the engine starts the `ready()` of an object made
    /// by `create.class` this way, so it may `wait`). The interrupted code is parked like a
    /// suspended fiber meanwhile; its script timeout goes on. Outside a native it is
    /// [`Vm::resume`]. Resuming a fiber that is running (the caller itself) fails.
    pub fn resume_nested(&mut self, host: &mut H, id: FiberId) -> FiberResult {
        if self.native_depth >= self.config.max_native_depth {
            return FiberResult::Failed(host_error(&format!(
                "stack overflow (more than {} nested calls through native functions)",
                self.config.max_native_depth
            )));
        }
        self.resume_fiber(host, id)
    }

    fn resume_fiber(&mut self, host: &mut H, id: FiberId) -> FiberResult {
        let nested = self.native_depth != 0;
        let index = id.index as usize;
        let Some(entry) = self
            .fibers
            .get_mut(index)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.entry.as_mut())
        else {
            return FiberResult::Failed(host_error(
                "this fiber does not exist any more (it finished or was cancelled)",
            ));
        };
        if entry.running {
            return FiberResult::Failed(host_error("this fiber is running already"));
        }
        entry.running = true;
        let start = entry.start.take();
        let module = entry.module;
        // The fiber's slot holds an empty fiber while it runs; the interrupted code (the
        // root fiber, empty between host calls, or the fiber whose native resumes this one)
        // is parked where its open upvalues find it.
        let incoming = std::mem::take(&mut entry.fiber);
        let outer = std::mem::replace(&mut self.fiber, incoming);
        let outer_key = std::mem::replace(&mut self.fiber_key, id.index);
        let placeholder = self.park(outer_key, outer);
        let saved_block = self.wait_block.take();
        let saved_deadline = self.deadline;
        let saved_depth = self.native_depth;
        if !nested {
            self.deadline = self
                .config
                .script_timeout
                .and_then(|t| Instant::now().checked_add(t));
        }
        self.native_depth = saved_depth + 1;
        // A module's top-level code counts as loading while it runs (import cycles).
        let loading = module.filter(|&m| {
            self.heap
                .module(m)
                .is_some_and(|m| m.state == ModuleState::Loading)
        });
        if let Some(m) = loading {
            self.loading.push(m);
        }

        let outcome = self.drive(host, start);

        if loading.is_some() {
            self.loading.pop();
        }
        self.native_depth = saved_depth;
        self.deadline = if nested { saved_deadline } else { None };
        self.wait_block = saved_block;
        if !matches!(outcome, RunOutcome::Suspended(_)) {
            // Normally empty already; closes whatever is left.
            self.truncate_stack(0);
            self.fiber.frames.clear();
            self.fiber.handlers.clear();
        }
        let own = std::mem::take(&mut self.fiber);
        self.fiber = self.unpark(outer_key, placeholder);
        self.fiber_key = outer_key;
        let cancelled = match self.fibers[index].entry.as_mut() {
            Some(entry) => {
                entry.fiber = own;
                entry.running = false;
                entry.cancelled
            }
            // A running fiber's slot is never freed (cancelling only marks it).
            None => true,
        };
        let result = match outcome {
            RunOutcome::Suspended(request) if !cancelled => FiberResult::Suspended(request),
            RunOutcome::Suspended(_) => {
                self.drop_fiber(index, true);
                FiberResult::Cancelled
            }
            RunOutcome::Finished(v) => {
                self.drop_fiber(index, true);
                FiberResult::Finished(v)
            }
            RunOutcome::Failed(e) => {
                self.drop_fiber(index, false);
                FiberResult::Failed(e)
            }
        };
        if !nested {
            self.run_finalizers(host);
        }
        result
    }

    /// Parks the interrupted fiber with key `key` (its slot, or `parked_root` for the root
    /// fiber) and returns what was there.
    fn park(&mut self, key: u32, fiber: Fiber) -> Fiber {
        if key == ROOT_FIBER {
            return std::mem::replace(&mut self.parked_root, fiber);
        }
        match self
            .fibers
            .get_mut(key as usize)
            .and_then(|s| s.entry.as_mut())
        {
            Some(entry) => std::mem::replace(&mut entry.fiber, fiber),
            // A running fiber's slot is never freed; `unpark` gives the fiber back.
            None => fiber,
        }
    }

    /// Undoes [`Vm::park`]: returns the parked fiber and puts `placeholder` back.
    fn unpark(&mut self, key: u32, placeholder: Fiber) -> Fiber {
        if key == ROOT_FIBER {
            return std::mem::replace(&mut self.parked_root, placeholder);
        }
        match self
            .fibers
            .get_mut(key as usize)
            .and_then(|s| s.entry.as_mut())
        {
            Some(entry) => std::mem::replace(&mut entry.fiber, placeholder),
            None => placeholder,
        }
    }

    /// Starts or continues the running fiber.
    fn drive(&mut self, host: &mut H, start: Option<(Start, usize)>) -> RunOutcome {
        match start {
            Some((start, argc)) => {
                // The method name (or function) is not on the stack: keep it alive while
                // the call starts (a native hook may collect).
                let keep = match start {
                    Start::Method(v) | Start::Bound(v) => Some(self.root(v)),
                    Start::Func => None,
                };
                let outcome = match start {
                    Start::Func => self.call_value(host, argc),
                    Start::Method(name) => self.invoke_symbol(host, name, argc),
                    Start::Bound(method) => self.call_method_value(host, method, 0, argc),
                };
                if let Some(handle) = keep {
                    self.unroot(handle);
                }
                match outcome {
                    // A native: its result is the fiber's result.
                    Ok(CallOutcome::Done) => return RunOutcome::Finished(self.pop()),
                    Ok(CallOutcome::Frame) => {}
                    Err(Raise::Suspend(request)) => return RunOutcome::Suspended(request),
                    Err(raise) => return RunOutcome::Failed(self.start_failed(host, raise, 0, 0)),
                }
            }
            // The fiber's first call was a native that suspended (`spawn_call(wait, ...)`).
            None if self.fiber.frames.is_empty() => return RunOutcome::Finished(self.pop()),
            None => {}
        }
        loop {
            // Safe point, as in `Vm::run`.
            if self.heap.gc_pending() {
                self.collect_garbage();
            }
            match self.step(host, 0) {
                Ok(None) => {}
                Ok(Some(result)) => return RunOutcome::Finished(result),
                Err(Raise::Suspend(request)) => return RunOutcome::Suspended(request),
                Err(raise) => {
                    if let Err(e) = self.handle_raise(host, raise, 0) {
                        return RunOutcome::Failed(e);
                    }
                }
            }
        }
    }

    // ---- cancelling -------------------------------------------------------------------------

    /// Drops a fiber without running any more of its code (its `finally` blocks do not
    /// run). A running fiber (a native cancels the fiber that called it) is dropped when it
    /// next suspends, and its `resume` returns [`FiberResult::Cancelled`]. Returns false if
    /// the fiber does not exist.
    pub fn cancel_fiber(&mut self, id: FiberId) -> bool {
        let index = id.index as usize;
        let Some(entry) = self
            .fibers
            .get_mut(index)
            .filter(|s| s.generation == id.generation)
            .and_then(|s| s.entry.as_mut())
        else {
            return false;
        };
        if entry.running {
            entry.cancelled = true;
        } else {
            self.drop_fiber(index, true);
        }
        true
    }

    /// Cancels every fiber of `owner` (see [`Vm::cancel_fiber`]); returns how many.
    pub fn cancel_fibers_of(&mut self, owner: FiberOwner) -> usize {
        let ids: Vec<FiberId> = self
            .fibers
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let entry = s.entry.as_ref()?;
                (entry.owner == owner).then_some(FiberId {
                    index: u32::try_from(i).ok()?,
                    generation: s.generation,
                })
            })
            .collect();
        ids.into_iter().filter(|&id| self.cancel_fiber(id)).count()
    }

    /// Frees slot `index` (not running). The fiber's module, if its top-level code was
    /// still running, becomes loaded (`ok`: what ran so far stays defined) or failed.
    fn drop_fiber(&mut self, index: usize, ok: bool) {
        let Some(slot) = self.fibers.get_mut(index) else {
            return;
        };
        let Some(mut entry) = slot.entry.take() else {
            return;
        };
        slot.generation = slot.generation.wrapping_add(1);
        close_parked_upvalues(&mut self.heap, &mut entry.fiber);
        // The slot index is always a valid u32 (see `spawn_target`).
        if let Ok(i) = u32::try_from(index) {
            self.free_fibers.push(i);
        }
        if let Some(module) = entry.module {
            let loading = self
                .heap
                .module(module)
                .is_some_and(|m| m.state == ModuleState::Loading);
            if loading {
                let path = self
                    .heap
                    .module(module)
                    .map(|m| m.path.clone())
                    .unwrap_or_default();
                self.module_finished(&path, module, ok);
            }
        }
    }

    // ---- suspending -------------------------------------------------------------------------

    /// For a native function that suspends the running fiber (`wait`): returns the value
    /// the native must return. When the running code may wait, that is a request the VM
    /// turns into [`FiberResult::Suspended`] (the native's call then evaluates to `nil` when
    /// the fiber is resumed); otherwise it is the error explaining why it cannot.
    ///
    /// ```ignore
    /// fn my_wait(vm: &mut Vm<Host>, _: &mut Host, _: &[Value]) -> Result<Value, RuntimeError> {
    ///     vm.suspend(WaitRequest { seconds: 1.0 })
    /// }
    /// ```
    pub fn suspend(&self, request: WaitRequest) -> Result<Value, RuntimeError> {
        match &self.wait_block {
            Some(reason) => Err(RuntimeError::new(reason.message())),
            None => Err(RuntimeError {
                suspend: Some(request),
                ..RuntimeError::new("suspended")
            }),
        }
    }

    /// Runs `f` (typically a [`Vm::call`] or [`Vm::call_method`] of an engine callback) with
    /// `wait` forbidden: a `wait` in that code fails with `message` (for example "wait does
    /// not work in update(dt); use a timer or call a function from ready()").
    pub fn without_wait<R>(&mut self, message: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.wait_block.replace(NoWait::Host(Rc::from(message)));
        let result = f(self);
        self.wait_block = saved;
        result
    }

    // ---- upvalues of parked fibers ----------------------------------------------------------

    /// The stack slot `at` of the parked fiber with key `fiber` (an open upvalue of a
    /// function that runs on a suspended fiber, used by a closure on the running one).
    #[inline(never)]
    pub(super) fn parked_slot(&self, fiber: u32, at: usize) -> Result<Value, String> {
        let parked = if fiber == ROOT_FIBER {
            Some(&self.parked_root)
        } else {
            self.fibers
                .get(fiber as usize)
                .and_then(|s| s.entry.as_ref())
                .map(|e| &e.fiber)
        };
        parked
            .and_then(|f| f.stack.get(at).copied())
            .ok_or_else(|| "internal error: upvalue of a missing fiber".to_owned())
    }

    #[inline(never)]
    pub(super) fn set_parked_slot(
        &mut self,
        fiber: u32,
        at: usize,
        v: Value,
    ) -> Result<(), String> {
        let parked = if fiber == ROOT_FIBER {
            Some(&mut self.parked_root)
        } else {
            self.fibers
                .get_mut(fiber as usize)
                .and_then(|s| s.entry.as_mut())
                .map(|e| &mut e.fiber)
        };
        let slot = parked
            .and_then(|f| f.stack.get_mut(at))
            .ok_or_else(|| "internal error: upvalue of a missing fiber".to_owned())?;
        *slot = v;
        Ok(())
    }
}
