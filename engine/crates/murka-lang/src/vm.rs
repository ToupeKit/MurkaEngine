//! The bytecode VM (`docs/murkapl.md` §17, §21).
//!
//! `Vm<H>` is generic over the host type `H` (the engine context); native functions receive
//! `&mut H`, so engine code is type-safe without downcasting, and language tests use `()`.
//!
//! Garbage collection runs only at instruction boundaries inside the dispatch loop (when the
//! heap requests it) or when the host calls [`Vm::collect_garbage_if_needed`] between script
//! calls. It never runs inside a native function, except while that native calls back into
//! the VM with [`Vm::call`]: such a native must keep the values it still needs reachable
//! (on the stack as its arguments, or with [`Vm::root`]).
//!
//! Errors (§12): a runtime error becomes an `Error` object where it is raised (with its
//! trace), and the innermost `try` handler of the running dispatch loop receives it. Without
//! one, it leaves the loop as a [`ScriptError`]. A native that called back into the VM passes
//! such an error on with `?`, and the dispatch loop that called the native raises the same
//! `Error` object again, so a `try` around `xs.sort(key)` catches errors of the key function.
//! A script timeout (§21.6) skips every handler.
//!
//! Modules and imports live in [`modules`], the native interface (engine classes, engine
//! modules, host objects and hooks) in [`native`], global variables in [`globals`],
//! event handler tables, smooth changes and statement-level calls in [`events`], and fibers
//! and `wait` in [`fibers`].

mod events;
mod fibers;
mod globals;
mod host_api;
mod modules;
mod native;

pub use events::EventHandler;
pub use fibers::{FiberId, FiberOwner, FiberResult, WaitRequest};
use fibers::{FiberSlot, NoWait, ROOT_FIBER};

pub use native::{
    HostNameHook, NativeCall, NativeClassDesc, NativeConstructFailed, NativeConstructor,
    NativeFinalizer, NativeGetIndex, NativeGetMember, NativeGetter, NativeHooks, NativeIsAlive,
    NativeMethod, NativeOnCreate, NativeOp, NativeOperator, NativeProperty, NativeRef,
    NativeSetIndex, NativeSetMember, NativeSetter,
};

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use murka_i18n::t;

use crate::bytecode::{
    ClassBinding, ClassLock, FunctionProto, Instr, LockType, ModuleProto, TypeTag,
};
use crate::compiler::{compile, lock_error, member_word};
use crate::diagnostic::{Diagnostic, MurkaError, ScriptError, TraceEntry};
use crate::docs::{Doc, DocIndex};
use crate::heap::{
    BoundMethod, BoundTarget, BuiltinModule, ClassKind, ClassObj, Closure, ErrorOrigin, FieldDesc,
    GcConfig, Heap, HeapStats, InstanceObj, IterObj, IterState, Member, ModuleState, NativeClassId,
    NativeId, NativeLink, Object, Upvalue,
};
use crate::io::{InputSource, OutputSink, SourceLoader, StdoutSink};
use crate::map::MapObj;
use crate::ops::{self, ArithOp, CompareOp, MAX_STRING_BYTES};
use crate::parser::parse;
use crate::project::{FileIndex, ProjectIndex};
use crate::resolver::{Arity, CompileEnv, HostInfo};
use crate::source::SourceMap;
use crate::value::{GcRef, Value, format_float};

/// An error raised by a native function. The VM adds the location and trace.
#[derive(Clone, Debug)]
pub struct RuntimeError {
    pub message: String,
    /// Frames of a script call made by the native that failed (innermost first), so the
    /// final trace shows where the error really happened. Empty for the native's own errors.
    pub trace: Vec<TraceEntry>,
    /// The `Error` object of a failed nested script call, raised again unchanged.
    pub(crate) error_value: Option<Value>,
    /// False for a script timeout.
    pub(crate) catchable: bool,
    /// Not an error: the native asks to suspend the running fiber ([`Vm::suspend`]).
    pub(crate) suspend: Option<WaitRequest>,
    /// Hints and argument details, boxed: errors travel through every level of nested
    /// native calls, so the common case stays small (Rust stack on 1 MiB threads).
    pub(crate) extra: Option<Box<ErrorExtra>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ErrorExtra {
    /// Lines shown under the error (`usage: ...`, `example: ...`, `note: ...`), not part of
    /// the `Error` object's message (`docs/murkapl.md` §22.1).
    pub(crate) hints: Vec<String>,
    /// The arguments were wrong: the VM adds the called function's usage and example.
    pub(crate) usage: bool,
    /// A wrong argument: (number from 1, what was expected, the type that was given).
    pub(crate) argument: Option<(usize, String, String)>,
}

impl RuntimeError {
    pub fn new(message: impl Into<String>) -> Self {
        RuntimeError {
            message: message.into(),
            trace: Vec::new(),
            error_value: None,
            catchable: true,
            suspend: None,
            extra: None,
        }
    }

    fn extra_mut(&mut self) -> &mut ErrorExtra {
        self.extra.get_or_insert_with(Box::default)
    }

    /// Argument `n` (counted from 1; the receiver of a method does not count) is not what
    /// the function takes. The VM names the parameter from the function's docs and adds its
    /// usage: "argument 5 (color) of create.Text() must be a color, got int".
    pub fn bad_argument(n: usize, expected: &str, got: &str) -> Self {
        let mut e = RuntimeError::new(t!(LangArgMustBe, n = n, expected = expected, got = got));
        let extra = e.extra_mut();
        extra.argument = Some((n, expected.to_owned(), got.to_owned()));
        extra.usage = true;
        e
    }

    /// Marks an error about the call's arguments: the VM adds the called function's usage
    /// and example under it.
    pub fn with_usage(mut self) -> Self {
        self.extra_mut().usage = true;
        self
    }

    /// Adds hint lines (`note: ...`), shown under the error but not part of the `Error`
    /// object's message.
    pub fn with_hints(mut self, hints: impl IntoIterator<Item = String>) -> Self {
        self.extra_mut().hints.extend(hints);
        self
    }

    /// The hint lines (see [`RuntimeError::with_hints`]).
    pub fn hints(&self) -> &[String] {
        self.extra.as_ref().map_or(&[], |e| &e.hints)
    }

    fn wants_usage(&self) -> bool {
        self.extra.as_ref().is_some_and(|e| e.usage)
    }

    /// The message with the hint lines for the VM's internal transport ([`join_hints`]).
    fn joined_message(self) -> (String, Vec<TraceEntry>) {
        let hints = self.extra.map(|e| e.hints).unwrap_or_default();
        (join_hints(self.message, &hints), self.trace)
    }
}

/// Lets a native pass on the error of a [`Vm::call`] with `?`, keeping its `Error` object,
/// its trace and whether it can be caught.
impl From<ScriptError> for RuntimeError {
    fn from(e: ScriptError) -> Self {
        let mut out = RuntimeError {
            message: e.message,
            trace: e.trace,
            error_value: Some(e.error_value).filter(|v| !v.is_nil()),
            catchable: e.catchable,
            suspend: None,
            extra: None,
        };
        if !e.hints.is_empty() {
            out = out.with_hints(e.hints);
        }
        out
    }
}

/// VM error messages carry their hint lines after the first line break until the `Error`
/// object is made ([`split_hints`]); VM messages never contain line breaks otherwise.
pub(crate) fn join_hints(message: String, hints: &[String]) -> String {
    if hints.is_empty() {
        return message;
    }
    let mut out = message.replace('\n', " ");
    for h in hints {
        out.push('\n');
        out.push_str(&crate::diagnostic::localize_hint(h));
    }
    out
}

/// The message and the hint lines of a VM error message (see [`join_hints`]).
pub(crate) fn split_hints(message: String) -> (String, Vec<String>) {
    match message.split_once('\n') {
        None => (message, Vec::new()),
        Some((head, rest)) => (head.to_owned(), rest.lines().map(str::to_owned).collect()),
    }
}

/// An error on its way to a handler, before it is an `Error` object.
pub(crate) enum Raise {
    /// A VM or native error message; becomes a new `Error` with the current trace.
    Message(String),
    /// `throw value`, or the `Error` object of a failed nested call.
    Value(Value),
    /// A message with a trace that a native already collected.
    Traced(Box<(String, Vec<TraceEntry>)>),
    /// A script timeout: skips every handler (§21.6). An empty trace means "here".
    Uncatchable(Box<(String, Vec<TraceEntry>)>),
    /// Not an error: a native suspended the running fiber (§21.4). Only the outermost
    /// dispatch loop of a resumed fiber receives it; the native's result (`nil`) is already
    /// on the stack.
    Suspend(WaitRequest),
}

impl From<String> for Raise {
    fn from(message: String) -> Self {
        Raise::Message(message)
    }
}

impl From<RuntimeError> for Raise {
    fn from(e: RuntimeError) -> Self {
        if e.suspend.is_some() {
            // Only a native called by a call instruction may suspend (`call_native`); an
            // engine hook (a getter, an operator, ...) returning the request gets an error.
            Raise::Message(cannot_wait_here())
        } else if !e.catchable {
            Raise::Uncatchable(Box::new(e.joined_message()))
        } else if let Some(v) = e.error_value {
            Raise::Value(v)
        } else if e.trace.is_empty() {
            Raise::Message(e.joined_message().0)
        } else {
            Raise::Traced(Box::new(e.joined_message()))
        }
    }
}

/// A native function. `args` are the call's arguments (already checked against the declared
/// arity); for a built-in method `args[0]` is the receiver. Natives may allocate freely: no
/// collection happens until they return (unless they call back into the VM).
pub type NativeFn<H> =
    fn(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError>;

struct NativeEntry<H> {
    /// Name for messages (`print`, `math.sqrt`, `list.push`).
    name: String,
    min_args: u8,
    /// `None`: any number of arguments.
    max_args: Option<u8>,
    func: NativeFn<H>,
    /// A built-in method: the receiver comes first in `args` and is not counted by the arity.
    method: bool,
    /// A method of this engine class: its receiver is checked with the class's `is_alive`
    /// hook first.
    native_class: Option<NativeClassId>,
}

/// The built-in value types that have methods (`xs.push(1)`, `s.upper()`, `m.get(k)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MethodOwner {
    List,
    Map,
    Str,
}

impl MethodOwner {
    fn name(self) -> &'static str {
        match self {
            MethodOwner::List => "list",
            MethodOwner::Map => "map",
            MethodOwner::Str => "string",
        }
    }
}

/// The engine callbacks a class may define (§24.3), in `callback_mask` bit order.
/// `pressed`, `hold`, `released` and `collision` are the object events of engine-api.md §7.1
/// written as methods (`func pressed()` inside a class).
pub const CALLBACK_NAMES: [&str; 9] = [
    "ready",
    "update",
    "physicsUpdate",
    "draw",
    "input",
    "pressed",
    "hold",
    "released",
    "collision",
];

/// VM settings.
#[derive(Clone, Copy, Debug)]
pub struct VmConfig {
    /// Maximum nested calls before a "stack overflow" error (§21.1).
    pub max_call_depth: usize,
    /// Maximum nesting of [`Vm::call`] (the host's call plus natives calling back into
    /// scripts, for example `sort(key)` inside a key function). Every level costs Rust stack
    /// (about 1.2 KB measured), so this keeps re-entry safe on a 1 MiB thread (§25).
    pub max_native_depth: usize,
    /// Largest accepted source file in bytes (§25).
    pub max_source_bytes: usize,
    pub gc: GcConfig,
    /// Seed of the `random` module; `None` seeds from the clock (games differ per run,
    /// tests call `random.seed(n)`).
    pub random_seed: Option<u64>,
    /// Longest a top-level call (one host call into the VM: a module's top-level code, one
    /// engine callback, or one [`Vm::resume`] of a fiber) may run before an uncatchable
    /// "script timeout" error (§21.6). `None` disables the check (exported games).
    pub script_timeout: Option<Duration>,
    /// The clock is read every this many backward jumps and calls.
    pub timeout_check_interval: u32,
}

impl Default for VmConfig {
    fn default() -> Self {
        VmConfig {
            max_call_depth: 1000,
            max_native_depth: 200,
            max_source_bytes: 16 * 1024 * 1024,
            gc: GcConfig::default(),
            random_seed: None,
            script_timeout: None,
            timeout_check_interval: 65_536,
        }
    }
}

/// Keeps a value alive while the host holds it (§19, host roots).
#[derive(Debug, PartialEq, Eq)]
pub struct RootHandle(usize);

/// How a frame's return is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKind {
    Normal,
    /// `init` called by a construction: the call's result is `self`, not the return value.
    Constructor,
    /// A class's field initializer during a construction: the result is dropped.
    FieldInit,
}

/// A `nil` that was just produced, with an explanation, and the frame position of the
/// instruction that produced it: an engine property that read as `nil`
/// ([`NativeHooks::nil_hint`]) or a native that returned `nil` ([`Vm::explain_nil`]).
struct NilMember {
    reason: NilReason,
    fiber: u32,
    depth: usize,
    /// The function running (its address, only compared) and the position in it.
    code: usize,
    ip: usize,
}

enum NilReason {
    /// Engine property `name` of an object (the class's hook explains it).
    Member {
        class: NativeClassId,
        handle: crate::heap::NativeHandle,
        name: String,
    },
    /// A native's `nil` result: the explanation is made from the detail when needed.
    Explain(fn(&str) -> String, String),
}

struct CallFrame {
    closure: GcRef,
    // Cached from the closure so the dispatch loop does not look them up per instruction.
    proto: Rc<FunctionProto>,
    module: GcRef,
    ip: usize,
    /// Stack index of slot 0 (the callee, or `self` in a method).
    base: usize,
    /// Number of arguments the caller passed (for default parameters).
    argc: usize,
    kind: FrameKind,
}

/// An active `try` block (§21.1).
#[derive(Clone, Copy, Debug)]
struct TryHandler {
    /// `frames.len()` when the block started: the handler belongs to the top frame then.
    frame_depth: usize,
    /// The stack is cut back to this height before the handler runs.
    stack_height: usize,
    handler_ip: usize,
}

/// One thread of script execution (§21.1, §21.4). The running one is `Vm::fiber`; the
/// others wait in `Vm::fibers` (suspended, or spawned and not started yet). The host's
/// plain calls run on the root fiber, which is empty between calls.
#[derive(Default)]
struct Fiber {
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
    /// Upvalues that still point at stack slots, sorted by slot (§21.2).
    open_upvalues: Vec<GcRef>,
    handlers: Vec<TryHandler>,
}

/// What a call instruction started.
enum CallOutcome {
    /// A script frame was pushed; the dispatch loop continues in it.
    Frame,
    /// A native ran; its result is on the stack in place of the callee.
    Done,
}

/// What a re-entrant call runs.
enum Target {
    Func(Value),
    /// A method by (interned) name on a receiver.
    Method(Value, Value),
    /// A method function with its receiver.
    Bound(Value, Value),
}

/// A member found on an instance (§21.3 lookup order).
enum Lookup {
    Field(Value),
    Method(Value),
    Constant(Value),
    Missing,
}

/// The built-in classes, written in MurkaPL and compiled when the VM is created. The order
/// of `Error`'s fields is fixed (see [`ERROR_MESSAGE`]).
const CORE_SOURCE: &str = "\
class Error
    var message: string
    var value: any
    var trace: list

    func init(message = \"\", value = nil)
        self.message = str(message)
        self.value = value
    end

    func toString()
        return self.message
    end
end
";
const ERROR_MESSAGE: usize = 0;
const ERROR_VALUE: usize = 1;
const ERROR_TRACE: usize = 2;

pub struct Vm<H> {
    config: VmConfig,
    pub(crate) heap: Heap,
    /// The running fiber (the root fiber when no spawned fiber runs).
    fiber: Fiber,
    /// Spawned fibers by `FiberId` index; a running fiber's slot holds an empty fiber
    /// meanwhile, or the fiber's own code while a native of it runs another fiber
    /// ([`Vm::resume_nested`]).
    fibers: Vec<FiberSlot>,
    /// The root fiber while a spawned fiber runs (empty unless a native called by a host
    /// call resumed a fiber).
    parked_root: Fiber,
    /// The engine property that the last `GetField` read as `nil`, for a better error when
    /// the next instruction uses it.
    nil_member: Option<NilMember>,
    free_fibers: Vec<u32>,
    /// Slot index of the running fiber ([`ROOT_FIBER`] for the root fiber); open upvalues
    /// record it so a closure called on another fiber finds the variable (§21.2).
    fiber_key: u32,
    /// Why `wait` cannot suspend the running code (`None`: it can).
    wait_block: Option<NoWait>,
    sources: SourceMap,
    natives: Vec<NativeEntry<H>>,
    prelude_names: Vec<String>,
    prelude_values: Vec<Value>,
    prelude_index: HashMap<String, u32>,
    /// Built-in methods by receiver type and interned name.
    methods: HashMap<(MethodOwner, GcRef), NativeId>,
    method_names: Vec<(MethodOwner, String)>,
    /// Values the VM itself keeps alive: method names (so the interned copies stay
    /// canonical), the one-character ASCII strings, the core module and its classes.
    permanent: Vec<Value>,
    /// `ascii_chars[b]` is the string of the ASCII character `b` (fast string indexing).
    ascii_chars: Vec<GcRef>,
    empty_string: GcRef,
    sym_init: GcRef,
    sym_to_string: GcRef,
    /// Interned [`CALLBACK_NAMES`].
    callback_syms: Vec<GcRef>,
    /// The built-in `Error` class (set while the VM is created).
    error_class: Option<GcRef>,
    /// Loaded (or loading) modules by identity; they are GC roots.
    modules: HashMap<String, GcRef>,
    /// Compiled modules by identity, also those that are not loaded (yet, or any more).
    compiled: HashMap<String, Rc<ModuleProto>>,
    /// Modules whose top-level code is running, outermost first (for import cycle errors).
    loading: Vec<GcRef>,
    /// The module of the core library (`Error`); engine classes use it for lock lookups.
    core_module: Option<GcRef>,
    /// Registered engine classes and engine module classes, by `NativeClassId`.
    native_classes: Vec<native::NativeClassEntry<H>>,
    /// What the compiler knows about the host.
    host_info: Rc<HostInfo>,
    /// The project index (engine-api.md §20 L1), built when the first module is compiled.
    project: Option<Rc<ProjectIndex>>,
    /// The index summary of the core library.
    core_file: Option<FileIndex>,
    host_name_hook: Option<HostNameHook<H>>,
    /// Starts smooth changes (engine-api.md §8); set by the host.
    tween_hook: Option<NativeFn<H>>,
    /// Starts `every` timers (`docs/m16.md` §5.4); set by the host.
    timer_hook: Option<NativeFn<H>>,
    /// Global variables (engine-api.md §15.4).
    globals: globals::Globals,
    /// Collected engine objects whose class has a finalizer, until the host runs them.
    finalize_queue: Vec<NativeLink>,
    roots: Vec<Option<Value>>,
    free_roots: Vec<usize>,
    loader: Option<Box<dyn SourceLoader>>,
    output: Box<dyn OutputSink>,
    input: Option<Box<dyn InputSource>>,
    /// Current nesting of [`Vm::call`].
    native_depth: usize,
    /// End of the running top-level call (§21.6).
    deadline: Option<Instant>,
    /// Backward jumps and calls left before the clock is read again.
    ticks: u32,
    /// Warnings of the modules compiled so far, until the host takes them.
    warnings: Vec<Diagnostic>,
    /// Bare names whose reads compiles record ([`Vm::watch_names`], editor tools).
    name_watch: Option<std::collections::HashSet<String>>,
    /// The recorded reads, by source, until the host takes them.
    name_uses: Vec<(crate::source::SourceId, crate::compiler::NameUse)>,
    /// State of the `random` module's generator (SplitMix64).
    pub(crate) rng_state: u64,
}

impl<H> Vm<H> {
    /// Creates a VM with the core library (`print`, `str`, `len`, `math`, `Error`, ...) in
    /// the prelude.
    pub fn new(config: VmConfig) -> Self {
        let mut heap = Heap::new(config.gc);
        let empty_string = heap.intern("");
        let sym_init = heap.intern("init");
        let sym_to_string = heap.intern("toString");
        let callback_syms: Vec<GcRef> = CALLBACK_NAMES.iter().map(|n| heap.intern(n)).collect();
        let mut permanent: Vec<Value> = vec![
            Value::Obj(empty_string),
            Value::Obj(sym_init),
            Value::Obj(sym_to_string),
        ];
        permanent.extend(callback_syms.iter().map(|&s| Value::Obj(s)));
        let mut vm = Vm {
            config,
            heap,
            fiber: Fiber::default(),
            fibers: Vec::new(),
            parked_root: Fiber::default(),
            nil_member: None,
            free_fibers: Vec::new(),
            fiber_key: ROOT_FIBER,
            wait_block: None,
            sources: SourceMap::new(),
            natives: Vec::new(),
            prelude_names: Vec::new(),
            prelude_values: Vec::new(),
            prelude_index: HashMap::new(),
            methods: HashMap::new(),
            method_names: Vec::new(),
            permanent,
            ascii_chars: Vec::new(),
            empty_string,
            sym_init,
            sym_to_string,
            callback_syms,
            error_class: None,
            modules: HashMap::new(),
            compiled: HashMap::new(),
            loading: Vec::new(),
            core_module: None,
            native_classes: Vec::new(),
            host_info: Rc::new(HostInfo::default()),
            project: None,
            core_file: None,
            host_name_hook: None,
            tween_hook: None,
            timer_hook: None,
            globals: globals::Globals::default(),
            finalize_queue: Vec::new(),
            roots: Vec::new(),
            free_roots: Vec::new(),
            loader: None,
            output: Box::new(StdoutSink),
            input: None,
            native_depth: 0,
            deadline: None,
            ticks: config.timeout_check_interval.max(1),
            warnings: Vec::new(),
            name_watch: None,
            name_uses: Vec::new(),
            rng_state: config.random_seed.unwrap_or_else(clock_seed),
        };
        for b in 0u8..128 {
            let s = vm.heap.intern(&char::from(b).to_string());
            vm.ascii_chars.push(s);
            vm.permanent.push(Value::Obj(s));
        }
        crate::stdlib::register_core(&mut vm);
        vm.register_native(
            crate::compiler::EVERY_NATIVE,
            4,
            Some(4),
            events::every_native,
        );
        vm.register_native(
            crate::compiler::WAIT_UNIT_NATIVE,
            2,
            Some(2),
            crate::stdlib::wait_unit,
        );
        vm.add_docs(crate::stdlib::DOCS);
        vm.add_docs(crate::corelib::DOCS);
        vm.add_docs(crate::methods::DOCS);
        vm.add_docs(crate::stdlib::MISTAKES);
        vm.install_core_classes();
        vm
    }

    /// Compiles [`CORE_SOURCE`] and builds its classes without running any code (creating
    /// a class needs no host; `MakeClass` does the same at run time).
    fn install_core_classes(&mut self) {
        let source = self.sources.add("<core>", CORE_SOURCE);
        let env = self.compile_env();
        // The core source is a constant of this crate; a failure is a bug caught by tests.
        let ast = parse(source, CORE_SOURCE).ok();
        self.core_file = ast
            .as_ref()
            .map(|ast| FileIndex::build(ast, &HostInfo::default(), &mut |_| None));
        let proto = ast
            .and_then(|ast| compile(&ast, &env).ok())
            .expect("the core library compiles");
        let proto = Rc::new(proto);
        let module = self.new_module_obj("<core>", proto.clone());
        self.permanent.push(Value::Obj(module));
        self.core_module = Some(module);
        let class = self
            .build_class(module, 0, None, &[])
            .expect("the core classes build");
        if let Some(m) = self.heap.module_mut(module) {
            if let Some(i) = proto.module_vars.iter().position(|n| n == "Error") {
                m.vars[i] = Value::Obj(class);
                m.defined[i] = true;
            }
            m.state = ModuleState::Loaded;
        }
        self.error_class = Some(class);
        self.permanent.push(Value::Obj(class));
        self.set_prelude("Error", Value::Obj(class));
    }

    /// Sets where module sources come from. The project index is rebuilt from the new
    /// loader's files when the next module is compiled.
    pub fn set_loader(&mut self, loader: Box<dyn SourceLoader>) {
        self.loader = Some(loader);
        self.project = None;
    }

    pub fn set_output(&mut self, output: Box<dyn OutputSink>) {
        self.output = output;
    }

    /// Sets where `input()` reads lines. Without one, `input()` returns `nil`.
    pub fn set_input(&mut self, input: Box<dyn InputSource>) {
        self.input = Some(input);
    }

    /// Sets or clears the script timeout for later top-level calls (§21.6).
    pub fn set_script_timeout(&mut self, timeout: Option<Duration>) {
        self.config.script_timeout = timeout;
    }

    /// Writes text to the output sink (used by `print`).
    pub fn write_output(&mut self, text: &str) {
        self.output.write(text);
    }

    pub fn flush_output(&mut self) {
        self.output.flush();
    }

    /// Reads one line from the input source (`None` at the end or without a source).
    pub fn read_input_line(&mut self) -> Option<String> {
        self.input.as_mut()?.read_line()
    }

    /// All sources loaded so far, for rendering diagnostics and traces.
    pub fn sources(&self) -> &SourceMap {
        &self.sources
    }

    pub fn heap_stats(&self) -> HeapStats {
        self.heap.stats()
    }

    /// Compile warnings of the modules loaded since the last call.
    pub fn take_warnings(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.warnings)
    }

    /// Makes later compiles record every read of a bare name in `names` with what it means
    /// there ([`crate::compile_watching`]); `None` stops it. For editor tools (renaming an
    /// object, `docs/scene-editor.md` §4.7); games never set it.
    pub fn watch_names(&mut self, names: Option<std::collections::HashSet<String>>) {
        self.name_watch = names;
    }

    /// The reads recorded since the last call (see [`Vm::watch_names`]), with the source
    /// of each, in compile order. Also for modules that did not compile.
    pub fn take_name_uses(&mut self) -> Vec<(crate::source::SourceId, crate::compiler::NameUse)> {
        std::mem::take(&mut self.name_uses)
    }

    /// The prelude names, in the order the compiler must use, with the classes marked, and
    /// the host information.
    pub fn compile_env(&self) -> CompileEnv {
        let mut env =
            CompileEnv::new(self.prelude_names.iter().cloned()).with_host(self.host_info.clone());
        for (name, &value) in self.prelude_names.iter().zip(&self.prelude_values) {
            if value.as_obj().is_some_and(|r| self.heap.class(r).is_some()) {
                env = env.with_class(name);
            }
        }
        env
    }

    fn add_native_entry(&mut self, entry: NativeEntry<H>) -> NativeId {
        let id = NativeId(u32::try_from(self.natives.len()).expect("too many natives"));
        self.natives.push(entry);
        id
    }

    /// Creates a native function value without putting it in the prelude (for example a
    /// member of a built-in module).
    ///
    /// # Panics
    /// If more than `u32::MAX` natives are registered (host bug).
    pub fn new_native(
        &mut self,
        name: &str,
        min_args: u8,
        max_args: Option<u8>,
        func: NativeFn<H>,
    ) -> Value {
        let id = self.add_native_entry(NativeEntry {
            name: name.to_owned(),
            min_args,
            max_args,
            func,
            method: false,
            native_class: None,
        });
        Value::Obj(self.heap.alloc(Object::Native(id)))
    }

    /// Registers a native function under `name` in the prelude (replacing an existing one).
    ///
    /// # Panics
    /// If more than `u32::MAX` natives or prelude names are registered (host bug).
    pub fn register_native(
        &mut self,
        name: &str,
        min_args: u8,
        max_args: Option<u8>,
        func: NativeFn<H>,
    ) {
        let value = self.new_native(name, min_args, max_args, func);
        self.set_prelude(name, value);
    }

    /// Registers a built-in method of lists, maps or strings. The arity excludes the
    /// receiver.
    pub(crate) fn register_method(
        &mut self,
        owner: MethodOwner,
        name: &str,
        min_args: u8,
        max_args: Option<u8>,
        func: NativeFn<H>,
    ) {
        let id = self.add_native_entry(NativeEntry {
            name: format!("{}.{name}", owner.name()),
            min_args,
            max_args,
            func,
            method: true,
            native_class: None,
        });
        let key = self.heap.intern(name);
        self.permanent.push(Value::Obj(key));
        self.methods.insert((owner, key), id);
        self.method_names.push((owner, name.to_owned()));
    }

    /// Creates a built-in module object (such as `math`) from named members.
    pub(crate) fn new_builtin_module(&mut self, name: &str, members: Vec<(&str, Value)>) -> Value {
        let members = members
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        Value::Obj(self.heap.alloc(Object::BuiltinModule(BuiltinModule {
            name: name.to_owned(),
            members,
        })))
    }

    /// Defines or replaces a prelude value. The compiler learns the argument counts of a
    /// native function and of the members of a built-in module or an engine module
    /// ([`HostInfo::functions`]).
    pub fn set_prelude(&mut self, name: &str, value: Value) {
        self.note_prelude_calls(name, value);
        if let Some(&i) = self.prelude_index.get(name) {
            self.prelude_values[i as usize] = value;
            return;
        }
        let i = u32::try_from(self.prelude_names.len()).expect("too many prelude names");
        self.prelude_index.insert(name.to_owned(), i);
        self.prelude_names.push(name.to_owned());
        self.prelude_values.push(value);
    }

    /// Updates [`HostInfo::functions`] and [`HostInfo::builtin_modules`] for prelude `name`.
    fn note_prelude_calls(&mut self, name: &str, value: Value) {
        let arity = |vm: &Self, v: Value| match v.as_obj().map(|r| vm.heap.get(r)) {
            Some(Object::Native(id)) => vm.natives.get(id.0 as usize).map(|e| Arity {
                min: e.min_args,
                max: e.max_args,
            }),
            _ => None,
        };
        let mut calls: Vec<(String, Arity)> = Vec::new();
        let mut members: Option<Vec<String>> = None;
        match value.as_obj().map(|r| self.heap.get(r)) {
            Some(Object::Native(_)) => {
                calls.extend(arity(self, value).map(|a| (name.to_owned(), a)))
            }
            Some(Object::BuiltinModule(m)) => {
                let mut names: Vec<String> = m.members.keys().cloned().collect();
                names.sort();
                for member in &names {
                    if let Some(a) = m.members.get(member).and_then(|&v| arity(self, v)) {
                        calls.push((format!("{name}.{member}"), a));
                    }
                }
                members = Some(names);
            }
            Some(Object::Host(h)) => {
                let methods = self
                    .native_classes
                    .get(h.native.0 as usize)
                    .filter(|e| e.is_module())
                    .and_then(|e| self.heap.class(e.class_obj()))
                    .map(|c| {
                        c.methods
                            .iter()
                            .map(|(&k, m)| (k, m.value))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                for (key, method) in methods {
                    if let (Some(member), Some(a)) =
                        (self.as_str(Value::Obj(key)), arity(self, method))
                    {
                        calls.push((format!("{name}.{member}"), a));
                    }
                }
            }
            _ => {}
        }
        let info = Rc::make_mut(&mut self.host_info);
        let prefix = format!("{name}.");
        info.functions
            .retain(|k, _| k != name && !k.starts_with(&prefix));
        info.functions.extend(calls);
        match members {
            Some(m) => {
                info.builtin_modules.insert(name.to_owned(), m);
            }
            None => {
                info.builtin_modules.remove(name);
            }
        }
    }

    /// Adds API documentation (see [`crate::docs`]); entries replace earlier ones of the
    /// same name.
    pub fn add_docs(&mut self, docs: &'static [Doc]) {
        Rc::make_mut(&mut self.host_info).docs.add(docs);
    }

    /// The API documentation of everything registered so far.
    pub fn docs(&self) -> &DocIndex {
        &self.host_info.docs
    }

    /// The registered natives, module members, methods and engine properties that have no
    /// documentation (a test of each crate asserts that this is empty).
    pub fn undocumented(&self) -> Vec<String> {
        let docs = &self.host_info.docs;
        let mut missing = Vec::new();
        for (name, &value) in self.prelude_names.iter().zip(&self.prelude_values) {
            match value.as_obj().map(|r| self.heap.get(r)) {
                // Scripts cannot write it: `every` has its own doc.
                Some(Object::Native(_))
                    if name == crate::compiler::EVERY_NATIVE
                        || name == crate::compiler::WAIT_UNIT_NATIVE => {}
                Some(Object::Native(_)) => missing.push(name.clone()),
                Some(Object::BuiltinModule(m)) => {
                    missing.push(name.clone());
                    missing.extend(m.members.keys().map(|k| format!("{name}.{k}")));
                }
                _ => {}
            }
        }
        missing.extend(
            self.method_names
                .iter()
                .map(|(owner, m)| format!("{}.{m}", owner.name())),
        );
        for info in self.host_info.native_classes.values() {
            if info.module {
                missing.push(info.name.clone());
            }
            for member in info
                .properties
                .iter()
                .map(|(p, _)| p)
                .chain(&info.methods)
                .chain(&info.constants)
            {
                if self.member_doc(&info.name, member).is_none() {
                    missing.push(format!("{}.{member}", info.name));
                }
            }
        }
        missing.retain(|n| docs.get(n).is_none());
        missing.sort();
        missing.dedup();
        missing
    }

    /// The documented mistake `member` of engine class `class` or of a parent
    /// ([`crate::docs::DocKind::Mistake`]).
    pub(crate) fn mistake_doc(&self, class: &str, member: &str) -> Option<&'static Doc> {
        let mut class = Some(class);
        let mut steps = 0;
        while let Some(c) = class {
            if let Some(d) = self.host_info.docs.mistake(c, member) {
                return Some(d);
            }
            steps += 1;
            if steps > 64 {
                break;
            }
            class = self
                .host_info
                .native_classes
                .get(c)
                .and_then(|i| i.parent.as_deref());
        }
        None
    }

    /// The doc of `member` of engine class (or module) `class`, also inherited.
    pub(crate) fn member_doc(&self, class: &str, member: &str) -> Option<&'static Doc> {
        let mut class = Some(class);
        let mut steps = 0;
        while let Some(c) = class {
            if let Some(d) = self.host_info.docs.get(&format!("{c}.{member}")) {
                return Some(d);
            }
            steps += 1;
            if steps > 64 {
                break;
            }
            class = self
                .host_info
                .native_classes
                .get(c)
                .and_then(|i| i.parent.as_deref());
        }
        None
    }

    // ---- values -----------------------------------------------------------------------------

    pub fn alloc_string(&mut self, text: impl Into<Box<str>>) -> Value {
        Value::Obj(self.heap.alloc_string(text))
    }

    /// A string value, or an error if it is longer than the string limit (§25).
    pub fn new_string(&mut self, text: String) -> Result<Value, RuntimeError> {
        if text.len() > MAX_STRING_BYTES {
            return Err(RuntimeError::new(t!(LangOpStringTooLong)));
        }
        if text.len() == 1 {
            let b = text.as_bytes()[0];
            if b.is_ascii() {
                return Ok(Value::Obj(self.ascii_chars[usize::from(b)]));
            }
        }
        Ok(self.alloc_string(text))
    }

    pub fn new_list(&mut self, items: Vec<Value>) -> Value {
        Value::Obj(self.heap.alloc(Object::List(items)))
    }

    pub fn intern(&mut self, text: &str) -> Value {
        Value::Obj(self.heap.intern(text))
    }

    /// The text of a string value.
    pub fn as_str(&self, v: Value) -> Option<&str> {
        self.heap.as_string(v).map(|s| s.as_str())
    }

    /// Length in characters of a string value.
    pub fn str_char_count(&self, v: Value) -> Option<u32> {
        self.heap.as_string(v).map(|s| s.char_count())
    }

    /// The items of a list value.
    pub fn list_items(&self, v: Value) -> Option<&[Value]> {
        self.heap.list(v.as_obj()?).map(Vec::as_slice)
    }

    /// The type name of a value (`type(v)`): the class name for instances.
    pub fn type_name(&self, v: Value) -> &str {
        ops::type_name(&self.heap, v)
    }

    pub fn values_equal(&self, a: Value, b: Value) -> bool {
        ops::values_equal(&self.heap, a, b)
    }

    /// The engine callbacks a class defines (bit `i` for [`CALLBACK_NAMES`]`[i]`), or
    /// `None` if `class` is not a class.
    pub fn class_callback_mask(&self, class: Value) -> Option<u32> {
        self.heap.class(class.as_obj()?).map(|c| c.callback_mask)
    }

    /// A field of an instance by name.
    pub fn instance_field(&self, instance: Value, name: &str) -> Option<Value> {
        let inst = self.heap.instance(instance.as_obj()?)?;
        let class = self.heap.class(inst.class)?;
        let slot = class
            .fields
            .iter()
            .position(|f| self.as_str(Value::Obj(f.name)) == Some(name))?;
        inst.fields.get(slot).copied()
    }

    /// `str(v)` without running script code: instances show as `<Player>` even if their
    /// class defines `toString()` (see [`Vm::str_value`]). Strings inside lists and maps
    /// are quoted.
    pub fn display(&self, v: Value) -> String {
        let mut out = String::new();
        self.write_value(&mut out, v, false, &mut Vec::new());
        out
    }

    /// `str(v)` (§9.3): like [`Vm::display`], but an instance whose class defines
    /// `toString()` is converted by calling it, which runs script code (the rules of
    /// [`Vm::call`] apply). Instances inside lists and maps are not converted.
    pub fn str_value(&mut self, host: &mut H, v: Value) -> Result<String, RuntimeError> {
        let Some(method) = self.to_string_method(v) else {
            // An engine object may describe itself (`<GameObject "Player">`).
            if let Some(text) = self.native_to_string(host, v)? {
                return Ok(text);
            }
            return Ok(self.display(v));
        };
        let r = self.reenter(host, Target::Bound(v, method), &[])?;
        match self.as_str(r) {
            Some(s) => Ok(s.to_owned()),
            None => Err(RuntimeError::new(t!(
                LangToStringNotString,
                ty = self.type_name(r)
            ))),
        }
    }

    fn to_string_method(&self, v: Value) -> Option<Value> {
        let inst = self.heap.instance(v.as_obj()?)?;
        let class = self.heap.class(inst.class)?;
        class.methods.get(&self.sym_to_string).map(|m| m.value)
    }

    /// Writes `v`; `quoted` for strings inside containers. `open` holds the containers being
    /// written, to cut cycles (`[...]`) and very deep nesting (which would overflow the Rust
    /// stack).
    fn write_value(&self, out: &mut String, v: Value, quoted: bool, open: &mut Vec<GcRef>) {
        self.write_capped(out, v, quoted, open, MAX_STRING_BYTES);
    }

    /// [`Vm::write_value`] that stops once `out` is longer than `cap` bytes. A list that holds
    /// itself twice per level (`a = [a, a]` repeated) prints 2^depth items, so without the cap
    /// `str()` or `print` would never return and could not be stopped by the script timeout.
    /// A cut text is always longer than `cap`, so callers that check the string limit fail.
    fn write_capped(
        &self,
        out: &mut String,
        v: Value,
        quoted: bool,
        open: &mut Vec<GcRef>,
        cap: usize,
    ) {
        const MAX_DEPTH: usize = 64;
        if out.len() > cap {
            return;
        }
        let r = match v {
            Value::Nil => return out.push_str("nil"),
            Value::Bool(b) => return out.push_str(if b { "true" } else { "false" }),
            Value::Int(i) => return out.push_str(&i.to_string()),
            Value::Float(f) => return out.push_str(&format_float(f)),
            Value::Obj(r) => r,
        };
        match self.heap.get(r) {
            Object::String(s) if quoted => write_quoted(out, s.as_str(), cap),
            Object::String(s) => push_capped(out, s.as_str(), cap),
            Object::List(items) => {
                if open.contains(&r) || open.len() >= MAX_DEPTH {
                    return out.push_str("[...]");
                }
                open.push(r);
                out.push('[');
                for (i, &item) in items.iter().enumerate() {
                    if out.len() > cap {
                        break;
                    }
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_capped(out, item, true, open, cap);
                }
                out.push(']');
                open.pop();
            }
            Object::Map(m) => {
                if open.contains(&r) || open.len() >= MAX_DEPTH {
                    return out.push_str("{...}");
                }
                open.push(r);
                out.push('{');
                for (i, (k, val)) in m.iter().enumerate() {
                    if out.len() > cap {
                        break;
                    }
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_capped(out, k, true, open, cap);
                    out.push_str(": ");
                    self.write_capped(out, val, true, open, cap);
                }
                out.push('}');
                open.pop();
            }
            Object::Range(range) => {
                if range.step == 1 {
                    out.push_str(&format!("range({}, {})", range.start, range.stop));
                } else {
                    out.push_str(&format!(
                        "range({}, {}, {})",
                        range.start, range.stop, range.step
                    ));
                }
            }
            Object::Closure(c) => out.push_str(&format!("<func {}>", c.proto.name)),
            Object::Native(id) => out.push_str(&format!("<func {}>", self.native_name(*id))),
            Object::BoundMethod(b) => {
                let name = match b.method {
                    BoundTarget::Native(id) => self.native_name(id).to_owned(),
                    BoundTarget::Func(f) => match f.as_obj().map(|f| self.heap.get(f)) {
                        Some(Object::Closure(c)) => c.proto.name.clone(),
                        Some(Object::Native(id)) => self.native_name(*id).to_owned(),
                        _ => "?".to_owned(),
                    },
                };
                out.push_str(&format!("<func {name}>"));
            }
            Object::Module(m) => out.push_str(&format!("<module {}>", m.path)),
            Object::BuiltinModule(m) => out.push_str(&format!("<module {}>", m.name)),
            Object::Host(h) if self.is_module_class(h.native) => {
                out.push_str(&format!("<module {}>", self.type_name_of_class(h.class)))
            }
            Object::Host(_) => out.push_str(&format!("<{}>", self.type_name(v))),
            Object::Class(c) => out.push_str(&format!("<class {}>", c.name)),
            Object::Instance(_) => out.push_str(&format!("<{}>", self.type_name(v))),
            Object::Upvalue(_) => out.push_str("<upvalue>"),
            Object::Iterator(_) => out.push_str("<iterator>"),
        }
    }

    fn native_name(&self, id: NativeId) -> &str {
        self.natives
            .get(id.0 as usize)
            .map_or("?", |n| n.name.as_str())
    }

    /// Reads a module-level variable of a loaded module by name.
    pub fn module_var(&self, module: Value, name: &str) -> Option<Value> {
        let m = self.heap.module(module.as_obj()?)?;
        let i = m.proto.module_vars.iter().position(|n| n == name)?;
        m.vars.get(i).copied()
    }

    // ---- roots and GC -----------------------------------------------------------------------

    /// Keeps `v` alive until [`Vm::unroot`] is called with the handle.
    pub fn root(&mut self, v: Value) -> RootHandle {
        match self.free_roots.pop() {
            Some(i) => {
                self.roots[i] = Some(v);
                RootHandle(i)
            }
            None => {
                self.roots.push(Some(v));
                RootHandle(self.roots.len() - 1)
            }
        }
    }

    pub fn rooted(&self, handle: &RootHandle) -> Value {
        self.roots
            .get(handle.0)
            .copied()
            .flatten()
            .unwrap_or(Value::Nil)
    }

    pub fn unroot(&mut self, handle: RootHandle) {
        if let Some(slot) = self.roots.get_mut(handle.0) {
            if slot.take().is_some() {
                self.free_roots.push(handle.0);
            }
        }
    }

    /// Collects if the allocation debt asks for it. Hosts call this between script calls
    /// (for example at the end of a frame), never from inside a native function.
    pub fn collect_garbage_if_needed(&mut self) {
        if self.heap.gc_pending() {
            self.collect_garbage();
        }
    }

    /// Runs a full collection now. Same rule as [`Vm::collect_garbage_if_needed`].
    pub fn collect_garbage(&mut self) {
        mark_fiber(&mut self.heap, &self.fiber);
        mark_fiber(&mut self.heap, &self.parked_root);
        // Suspended and not yet started fibers are roots too (§21.4).
        for slot in &self.fibers {
            if let Some(entry) = &slot.entry {
                mark_fiber(&mut self.heap, &entry.fiber);
                entry.mark(&mut self.heap);
            }
        }
        for &m in self.modules.values().chain(&self.loading) {
            self.heap.mark_ref(m);
        }
        for &v in &self.prelude_values {
            self.heap.mark_value(v);
        }
        for &v in &self.permanent {
            self.heap.mark_value(v);
        }
        for v in self.roots.iter().flatten() {
            self.heap.mark_value(*v);
        }
        self.mark_globals();
        self.heap.trace();
        self.heap.sweep();
        self.queue_finalizers();
    }

    // ---- loading and calling ----------------------------------------------------------------

    /// Loads, compiles and runs the module at `path` through the [`SourceLoader`] (once:
    /// later calls return the cached module object). `path` is project-relative; without an
    /// extension, `.murka` or `.mpl` is added (§13.2). Every module it imports is compiled
    /// before any code runs, so compile errors anywhere in the project come back together.
    pub fn load_module(&mut self, host: &mut H, path: &str) -> Result<Value, MurkaError> {
        let path = self.entry_path(path)?;
        if let Some(&m) = self.modules.get(&path) {
            return Ok(Value::Obj(m));
        }
        self.compile_graph(&path, None, None)?;
        let module = self.start_module(host, &path)?;
        Ok(Value::Obj(module))
    }

    /// Compiles and runs `text` as a module named `name` (registered like a loaded module,
    /// replacing an earlier one of that name). Its imports are resolved relative to `name`.
    pub fn run_source(
        &mut self,
        host: &mut H,
        name: &str,
        text: &str,
    ) -> Result<Value, MurkaError> {
        self.check_source_size(name, text)?;
        self.compile_graph(name, Some(name.to_owned()), Some(text))?;
        let module = self.start_module(host, name)?;
        Ok(Value::Obj(module))
    }

    /// The source size limit (§25) for text given by the host.
    fn check_source_size(&self, name: &str, text: &str) -> Result<(), MurkaError> {
        if text.len() > self.config.max_source_bytes {
            return Err(MurkaError::Load {
                path: name.to_owned(),
                message: t!(
                    LangImportTooLarge,
                    size = text.len(),
                    limit = self.config.max_source_bytes
                ),
            });
        }
        Ok(())
    }

    /// Calls a function value with arguments, from the host or from a native.
    ///
    /// A native that calls this must keep the values it still needs reachable: a collection
    /// may run during the call. Its own arguments stay reachable (they are on the stack).
    pub fn call(&mut self, host: &mut H, f: Value, args: &[Value]) -> Result<Value, ScriptError> {
        self.reenter(host, Target::Func(f), args)
    }

    /// Calls method `name` of `obj` (a field holding a function, a class method, or a
    /// built-in method), like `obj.name(args)` in a script. Same rules as [`Vm::call`].
    pub fn call_method(
        &mut self,
        host: &mut H,
        obj: Value,
        name: &str,
        args: &[Value],
    ) -> Result<Value, ScriptError> {
        let name = self.intern(name);
        self.reenter(host, Target::Method(obj, name), args)
    }

    fn reenter(
        &mut self,
        host: &mut H,
        target: Target,
        args: &[Value],
    ) -> Result<Value, ScriptError> {
        if self.native_depth >= self.config.max_native_depth {
            return Err(self.nested_overflow_error());
        }
        // The deadline covers one top-level call, including the natives it calls (§21.6).
        let top = self.native_depth == 0;
        if top {
            self.deadline = self
                .config
                .script_timeout
                .and_then(|t| Instant::now().checked_add(t));
        }
        // Only the outermost dispatch loop of a resumed fiber may suspend (§21.4); a reason
        // set by the host or an import is kept.
        let saved_block = self.wait_block.clone();
        if saved_block.is_none() {
            self.wait_block = Some(if top {
                NoWait::NotFiber
            } else {
                NoWait::Native
            });
        }
        self.native_depth += 1;
        let result = self.call_inner(host, target, args);
        self.native_depth -= 1;
        self.wait_block = saved_block;
        if top {
            self.deadline = None;
            self.run_finalizers(host);
        }
        result
    }

    fn call_inner(
        &mut self,
        host: &mut H,
        target: Target,
        args: &[Value],
    ) -> Result<Value, ScriptError> {
        let base = self.fiber.stack.len();
        let depth = self.fiber.frames.len();
        let first = match target {
            Target::Func(f) => f,
            Target::Method(receiver, _) | Target::Bound(receiver, _) => receiver,
        };
        self.fiber.stack.push(first);
        self.fiber.stack.extend_from_slice(args);
        let outcome = match target {
            Target::Func(_) => self.call_value(host, args.len()),
            Target::Method(_, name) => self.invoke_symbol(host, name, args.len()),
            Target::Bound(_, method) => self.call_method_value(host, method, base, args.len()),
        };
        match outcome {
            Ok(CallOutcome::Done) => Ok(self.fiber.stack.pop().unwrap_or(Value::Nil)),
            Ok(CallOutcome::Frame) => {
                let result = self.run(host, depth);
                if result.is_err() {
                    self.truncate_stack(base);
                }
                result
            }
            Err(raise) => Err(self.start_failed(host, raise, depth, base)),
        }
    }

    /// The error of a call from the host that failed before its first frame ran (a bad
    /// callee, wrong arguments, a failed native); the stack is cut back to `base`.
    fn start_failed(
        &mut self,
        host: &mut H,
        raise: Raise,
        depth: usize,
        base: usize,
    ) -> ScriptError {
        let error = match self.error_object(raise) {
            Ok(value) => self.script_error(value),
            Err((message, trace)) => {
                let (message, hints) = split_hints(message);
                ScriptError {
                    error_value: Value::Nil,
                    message,
                    trace,
                    catchable: false,
                    hints,
                }
            }
        };
        let failed = self.failed_constructions(depth);
        self.fiber.frames.truncate(depth);
        self.drop_handlers(depth);
        self.truncate_stack(base);
        self.construction_failed(host, failed, error.error_value);
        error
    }

    /// Calls the value below the top `argc` stack values.
    fn call_value(&mut self, host: &mut H, argc: usize) -> Result<CallOutcome, Raise> {
        let base = self.fiber.stack.len() - argc - 1;
        let callee = self.fiber.stack[base];
        let Value::Obj(r) = callee else {
            return Err(self.not_callable(callee).into());
        };
        match self.heap.get(r) {
            Object::Closure(_) => {
                self.push_frame(r, base, argc, FrameKind::Normal)?;
                Ok(CallOutcome::Frame)
            }
            Object::Native(id) => {
                let id = *id;
                self.call_native(host, id, base, argc)
            }
            Object::BoundMethod(b) => {
                let BoundMethod { receiver, method } = *b;
                // The receiver takes the callee's slot: it is `self` (or `args[0]`).
                self.fiber.stack[base] = receiver;
                match method {
                    BoundTarget::Native(id) => self.call_native(host, id, base, argc),
                    BoundTarget::Func(f) => self.call_method_value(host, f, base, argc),
                }
            }
            Object::Class(_) => self.construct(host, r, base, argc),
            Object::Host(_) => match self.native_ref(callee) {
                Some(target) => self.call_host_object(host, target, base, argc),
                None => Err(self.not_callable(callee).into()),
            },
            _ => Err(self.not_callable(callee).into()),
        }
    }

    /// Calls a class method; the receiver is in stack slot `base`.
    fn call_method_value(
        &mut self,
        host: &mut H,
        method: Value,
        base: usize,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        match method.as_obj().map(|r| (r, self.heap.get(r))) {
            Some((r, Object::Closure(_))) => {
                self.push_frame(r, base, argc, FrameKind::Normal)?;
                Ok(CallOutcome::Frame)
            }
            Some((_, Object::Native(id))) => {
                let id = *id;
                self.call_native(host, id, base, argc)
            }
            _ => Err(self.not_callable(method).into()),
        }
    }

    /// The module name of `callee` when it is an engine or built-in module.
    fn module_name_of(&self, callee: Value) -> Option<String> {
        match callee.as_obj().map(|r| self.heap.get(r)) {
            Some(Object::BuiltinModule(m)) => Some(m.name.clone()),
            Some(Object::Host(h)) if self.is_module_class(h.native) => {
                self.native_class_name(h.native).map(str::to_owned)
            }
            _ => None,
        }
    }

    /// A call instruction with `argc` arguments failed. When it was written without
    /// parentheses (`Кот.x 5`, a [`CommandSite`](crate::bytecode::CommandSite)) and failed
    /// because its callee is a value, the error says how to change the value instead
    /// (`docs/m16.md` §1.4). Every other error is returned unchanged.
    #[cold]
    #[inline(never)]
    fn command_call_failed(&self, raise: Raise, argc: usize) -> Raise {
        let Raise::Message(message) = &raise else {
            return raise;
        };
        let Some(frame) = self.fiber.frames.last() else {
            return raise;
        };
        let sites = &frame.proto.command_sites;
        let at = u32::try_from(frame.ip.saturating_sub(1)).unwrap_or(u32::MAX);
        let Ok(i) = sites.binary_search_by_key(&at, |s| s.instr) else {
            return raise;
        };
        // A failed call leaves its callee (for `Invoke`, the member value that was called)
        // and its arguments on the stack. Comparing the message with the one for that
        // callee tells this call's own "cannot call" from one raised deeper down (a native
        // that calls a value it was given).
        let Some(base) = self.fiber.stack.len().checked_sub(argc + 1) else {
            return raise;
        };
        let callee = self.fiber.stack[base];
        if self.module_name_of(callee).is_some() || *message != self.not_callable(callee) {
            return raise;
        }
        let site = &sites[i];
        let text = t!(
            LangCallCommandOnValue,
            callee = site.callee.as_str(),
            arg = site.args.as_str()
        );
        let hints: Vec<String> = site
            .minus
            .iter()
            .map(|value| {
                crate::docs::note_line(&t!(
                    LangCallCommandMinusNote,
                    callee = site.callee.as_str(),
                    value = value.as_str()
                ))
            })
            .collect();
        Raise::Message(join_hints(text, &hints))
    }

    /// "cannot call int", or "'random' is a module, not a function" with the module's main
    /// members.
    #[inline(never)]
    fn not_callable(&self, callee: Value) -> String {
        let module = self.module_name_of(callee);
        match module {
            Some(name) => {
                let hints = self.module_hints(&name);
                join_hints(t!(LangCallModuleNotFunction, name = name.as_str()), &hints)
            }
            None => join_hints(
                t!(LangCallCannotCall, ty = self.type_name(callee)),
                &[format!("note: {}", t!(LangCallCannotCallNote))],
            ),
        }
    }

    /// The usage of module `name`: its doc, or its first documented members.
    pub(crate) fn module_hints(&self, name: &str) -> Vec<String> {
        let docs = &self.host_info.docs;
        if let Some(doc) = docs.get(name) {
            return crate::docs::usage_hints(docs, doc);
        }
        let members = docs.members(name);
        let shown: Vec<&Doc> = members.iter().take(3).copied().collect();
        crate::docs::suggestion_hints(&shown)
    }

    /// Pushes a frame for closure `closure` whose slot 0 is stack index `base`.
    fn push_frame(
        &mut self,
        closure: GcRef,
        base: usize,
        argc: usize,
        kind: FrameKind,
    ) -> Result<(), Raise> {
        let Object::Closure(c) = self.heap.get(closure) else {
            return Err("internal error: not a script function".to_owned().into());
        };
        let proto = c.proto.clone();
        let module = c.module;
        if let Err(message) = check_arity(
            &proto.name,
            argc,
            proto.required.into(),
            Some(proto.arity.into()),
        ) {
            return Err(join_hints(message, &[script_usage(&proto)]).into());
        }
        if self.fiber.frames.len() >= self.config.max_call_depth {
            return Err(self.stack_overflow());
        }
        self.tick()?;
        // Missing parameters and all other locals start as nil (§4.1).
        let frame_size = base + usize::from(proto.local_count).max(argc + 1);
        self.fiber.stack.resize(frame_size, Value::Nil);
        self.fiber.frames.push(CallFrame {
            closure,
            proto,
            module,
            ip: 0,
            base,
            argc,
            kind,
        });
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn stack_overflow(&self) -> Raise {
        Raise::Message(t!(LangStackOverflow, limit = self.config.max_call_depth))
    }

    /// `ClassName(args)` (§9.2): allocates the instance with lock defaults (for a class with
    /// an engine base, the engine object is created first), then frames run the field
    /// initializers (base class first) and then `init`.
    #[inline(never)]
    fn construct(
        &mut self,
        host: &mut H,
        class: GcRef,
        base: usize,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let Some(c) = self.heap.class(class) else {
            return Err("internal error: not a class".to_owned().into());
        };
        match (c.kind, c.native_base) {
            (ClassKind::Native, Some(native)) => {
                return self.construct_host_object(host, class, native, base, argc);
            }
            (ClassKind::Script, _) => {}
            _ => return Err(format!("cannot call {}", c.name).into()),
        }
        let native_base = c.native_base;
        let init = c.methods.get(&self.sym_init).map(|m| m.value);
        let fields: Vec<Value> = c
            .fields
            .iter()
            .map(|f| self.lock_default(f.lock.as_ref()))
            .collect();
        let init = match init {
            None => {
                check_arity(&c.name, argc, 0, Some(0))?;
                None
            }
            Some(Value::Obj(f)) => match self.heap.get(f) {
                // Checked before the engine object is created (`push_frame` checks it again).
                Object::Closure(closure) => {
                    let proto = &closure.proto;
                    let max = Some(proto.arity.into());
                    check_arity(&proto.name, argc, proto.required.into(), max)?;
                    Some(f)
                }
                _ => return Err(format!("{}.init must be a script function", c.name).into()),
            },
            Some(_) => return Err(format!("{}.init must be a script function", c.name).into()),
        };
        // Initializers of the class and its parents, the class's own first: pushed in this
        // order, the base class's runs first.
        let mut initializers = Vec::new();
        let mut current = Some(class);
        while let Some(cr) = current {
            let Some(co) = self.heap.class(cr) else {
                break;
            };
            initializers.extend(co.field_init);
            current = co.superclass;
        }
        let needed = initializers.len() + usize::from(init.is_some());
        if self.fiber.frames.len() + needed > self.config.max_call_depth {
            return Err(self.stack_overflow());
        }
        // The engine object comes first (§9.2); its constructor may call back into the VM,
        // and everything needed here is reachable from the class in slot `base`.
        let native = match native_base {
            Some(id) => {
                let name = self.type_name_of_class(class).to_owned();
                Some(self.construct_native_base(host, id, &name)?)
            }
            None => None,
        };
        let instance = Value::Obj(self.heap.alloc(Object::Instance(InstanceObj {
            class,
            fields,
            native,
            origin: None,
        })));
        self.fiber.stack[base] = instance;
        let depth = self.fiber.frames.len();
        let start = || -> Result<(), Raise> {
            if let Some(link) = native {
                let target = NativeRef {
                    value: instance,
                    class: link.class,
                    handle: link.handle,
                    part: None,
                };
                self.native_created(host, target)?;
            }
            match init {
                Some(f) => self.push_frame(f, base, argc, FrameKind::Constructor)?,
                None => self.fiber.stack.truncate(base + 1),
            }
            for f in initializers {
                let at = self.fiber.stack.len();
                self.fiber.stack.push(instance);
                self.push_frame(f, at, 0, FrameKind::FieldInit)?;
            }
            Ok(())
        };
        let started = start();
        if started.is_err() && native.is_some() {
            // The engine object exists, but the instance will never be returned (§24.7). The
            // frames already pushed for it never run.
            self.fiber.frames.truncate(depth);
            self.construction_failed(host, vec![instance], Value::Nil);
        }
        started?;
        Ok(if needed == 0 {
            CallOutcome::Done
        } else {
            CallOutcome::Frame
        })
    }

    /// The value of a declared field without an initializer (§5.1).
    fn lock_default(&self, lock: Option<&LockType>) -> Value {
        match lock {
            Some(LockType::Int) => Value::Int(0),
            Some(LockType::Float) => Value::Float(0.0),
            Some(LockType::Bool) => Value::Bool(false),
            Some(LockType::Str) => Value::Obj(self.empty_string),
            _ => Value::Nil,
        }
    }

    /// Runs native `id` on the `argc` arguments above stack slot `base` (for a method, the
    /// receiver is in `base`) and replaces them with its result.
    fn call_native(
        &mut self,
        host: &mut H,
        id: NativeId,
        base: usize,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let Some(entry) = self.natives.get(id.0 as usize) else {
            return Err("internal error: unknown native function".to_owned().into());
        };
        let func = entry.func;
        let native_class = entry.native_class;
        let method = entry.method;
        if let Err(message) = check_arity(
            &entry.name,
            argc,
            entry.min_args.into(),
            entry.max_args.map(usize::from),
        ) {
            return Err(self.native_arity_error(id, message, argc).into());
        }
        if native_class.is_some() {
            self.check_receiver_alive(host, base)?;
        }
        let first = if method { base } else { base + 1 };
        // The arguments stay on the stack (rooted) while the native runs.
        let args: Vec<Value> = self.fiber.stack[first..].to_vec();
        match func(self, host, &args) {
            Ok(result) => {
                self.fiber.stack.truncate(base);
                self.fiber.stack.push(result);
                Ok(CallOutcome::Done)
            }
            Err(e) => Err(self.native_failed(id, base, e)),
        }
    }

    /// A native returned an error, or asked to suspend the fiber. Kept out of
    /// `call_native`, whose frame is on the Rust stack once per native re-entry level.
    #[inline(never)]
    fn native_failed(&mut self, id: NativeId, base: usize, e: RuntimeError) -> Raise {
        match e.suspend {
            // The call is complete (its value is `nil`); the fiber goes on after it when it
            // is resumed.
            Some(request) => {
                self.fiber.stack.truncate(base);
                self.fiber.stack.push(Value::Nil);
                Raise::Suspend(request)
            }
            None if e.wants_usage() => self.native_usage_error(id, e).into(),
            None => e.into(),
        }
    }

    /// The documentation of native `id` (by its qualified name).
    fn native_doc(&self, id: NativeId) -> Option<&'static Doc> {
        let entry = self.natives.get(id.0 as usize)?;
        self.host_info.docs.get(&entry.name)
    }

    /// "f() takes 2 arguments but 3 were given" with the usage of `f`.
    #[inline(never)]
    fn native_arity_error(&self, id: NativeId, message: String, argc: usize) -> String {
        let Some(doc) = self.native_doc(id) else {
            return message;
        };
        // A call with several forms names their counts ("takes 4 or 6 arguments").
        let message = match (doc.arg_counts(), self.natives.get(id.0 as usize)) {
            (Some(counts), Some(entry)) => {
                crate::docs::wrong_count_message(&entry.name, &counts, argc)
            }
            _ => message,
        };
        let too_many = self
            .natives
            .get(id.0 as usize)
            .and_then(|e| e.max_args)
            .is_some_and(|max| argc > usize::from(max));
        let hints = crate::docs::call_hints(&self.host_info.docs, doc, too_many, None);
        join_hints(message, &hints)
    }

    /// A native's error about its arguments, with the parameter's name and the usage.
    #[inline(never)]
    fn native_usage_error(&self, id: NativeId, mut e: RuntimeError) -> RuntimeError {
        let name = self
            .natives
            .get(id.0 as usize)
            .map_or("?", |entry| entry.name.as_str());
        let doc = self.native_doc(id);
        let mut extra = e.extra.take().map(|b| *b).unwrap_or_default();
        let mut bad_param = None;
        if let Some((n, expected, got)) = extra.argument.take() {
            let param = doc.and_then(|d| d.param(n));
            bad_param = param;
            e.message = match param {
                Some(p) => t!(
                    LangArgOfFuncParam,
                    n = n,
                    param = p,
                    name = name,
                    expected = expected.as_str(),
                    got = got.as_str()
                ),
                None => t!(
                    LangArgOfFunc,
                    n = n,
                    name = name,
                    expected = expected.as_str(),
                    got = got.as_str()
                ),
            };
        }
        let mut hints = match doc {
            Some(doc) => crate::docs::call_hints(&self.host_info.docs, doc, false, bad_param),
            None => Vec::new(),
        };
        hints.append(&mut extra.hints);
        hints.truncate(crate::docs::MAX_HINT_LINES);
        if !hints.is_empty() {
            e = e.with_hints(hints);
        }
        e
    }

    /// The `is_alive` check for the receiver of an engine method in stack slot `base`.
    #[inline(never)]
    fn check_receiver_alive(&self, host: &H, base: usize) -> Result<(), String> {
        let receiver = self.fiber.stack[base];
        let target = self
            .native_ref(receiver)
            .ok_or_else(|| "internal error: engine method without an engine object".to_owned())?;
        self.check_alive(host, target)
    }

    // ---- errors -----------------------------------------------------------------------------

    /// Delivers a raised error to the innermost handler of this dispatch loop (handlers of
    /// outer loops belong to frames below `entry_depth`), or unwinds the loop's frames and
    /// returns the error.
    #[inline(never)]
    fn handle_raise(
        &mut self,
        host: &mut H,
        raise: Raise,
        entry_depth: usize,
    ) -> Result<(), ScriptError> {
        let error = match self.error_object(raise) {
            Ok(v) => v,
            Err((message, trace)) => {
                let failed = self.failed_constructions(entry_depth);
                self.unwind_to(entry_depth);
                self.construction_failed(host, failed, Value::Nil);
                let (message, hints) = split_hints(message);
                return Err(ScriptError {
                    error_value: Value::Nil,
                    message,
                    trace,
                    catchable: false,
                    hints,
                });
            }
        };
        let handler = self
            .fiber
            .handlers
            .last()
            .copied()
            .filter(|h| h.frame_depth > entry_depth);
        if let Some(h) = handler {
            self.fiber.handlers.pop();
            let failed = self.failed_constructions(h.frame_depth);
            self.fiber.frames.truncate(h.frame_depth);
            // Closes the upvalues of every frame and temporary above the handler.
            self.truncate_stack(h.stack_height);
            self.push(error);
            if let Some(frame) = self.fiber.frames.last_mut() {
                frame.ip = h.handler_ip;
            }
            self.construction_failed(host, failed, Value::Nil);
            return Ok(());
        }
        let failed = self.failed_constructions(entry_depth);
        self.unwind_to(entry_depth);
        self.construction_failed(host, failed, error);
        Err(self.script_error(error))
    }

    /// Removes the frames of the dispatch loop entered at `entry_depth`.
    fn unwind_to(&mut self, entry_depth: usize) {
        if let Some(entry) = self.fiber.frames.get(entry_depth) {
            let base = entry.base;
            self.truncate_stack(base);
        }
        self.fiber.frames.truncate(entry_depth);
        self.drop_handlers(entry_depth);
    }

    /// Drops the handlers of frames above `depth`.
    fn drop_handlers(&mut self, depth: usize) {
        while self
            .fiber
            .handlers
            .last()
            .is_some_and(|h| h.frame_depth > depth)
        {
            self.fiber.handlers.pop();
        }
    }

    /// The `Error` object for a raise (§12.1), or the message and trace of an uncatchable
    /// error.
    fn error_object(&mut self, raise: Raise) -> Result<Value, (String, Vec<TraceEntry>)> {
        match raise {
            Raise::Uncatchable(b) => {
                let (message, trace) = *b;
                let trace = if trace.is_empty() {
                    self.full_trace()
                } else {
                    trace
                };
                Err((message, trace))
            }
            Raise::Message(message) => {
                let (message, hints) = split_hints(message);
                Ok(self.new_error(message, Value::Nil, None, hints))
            }
            // `Vm::suspend` refuses outside the outermost loop of a resumed fiber, so this
            // never happens.
            Raise::Suspend(_) => Ok(self.new_error(
                "internal error: a suspension outside a fiber".to_owned(),
                Value::Nil,
                None,
                Vec::new(),
            )),
            Raise::Traced(b) => {
                let (message, trace) = *b;
                let (message, hints) = split_hints(message);
                Ok(self.new_error(message, Value::Nil, Some(trace), hints))
            }
            Raise::Value(v) if self.is_error(v) => {
                self.ensure_origin(v);
                Ok(v)
            }
            // Any other value is wrapped: Error(message = str(value), value = value).
            Raise::Value(v) => {
                let message = self.display(v);
                Ok(self.new_error(message, v, None, Vec::new()))
            }
        }
    }

    fn is_error(&self, v: Value) -> bool {
        self.error_class
            .is_some_and(|class| self.heap.is_instance_of(v, class))
    }

    /// A new `Error` raised here (or with the given trace).
    fn new_error(
        &mut self,
        message: String,
        value: Value,
        trace: Option<Vec<TraceEntry>>,
        hints: Vec<String>,
    ) -> Value {
        let trace = trace.unwrap_or_else(|| self.full_trace());
        let list = self.trace_list(&trace);
        let message = self.alloc_string(message);
        let class = self
            .error_class
            .expect("the Error class is installed when the VM is created");
        let mut fields = vec![Value::Nil; 3];
        fields[ERROR_MESSAGE] = message;
        fields[ERROR_VALUE] = value;
        fields[ERROR_TRACE] = list;
        Value::Obj(self.heap.alloc(Object::Instance(InstanceObj {
            class,
            fields,
            native: None,
            origin: Some(Box::new(ErrorOrigin { trace, hints })),
        })))
    }

    /// Records where an `Error` object is raised, the first time only: a rethrown error keeps
    /// its original trace.
    fn ensure_origin(&mut self, error: Value) {
        let Some(r) = error.as_obj() else {
            return;
        };
        let Some(inst) = self.heap.instance(r) else {
            return;
        };
        if inst.origin.is_some() {
            return;
        }
        let needs_list = inst.fields.get(ERROR_TRACE).is_some_and(|t| t.is_nil());
        let trace = self.full_trace();
        let list = needs_list.then(|| self.trace_list(&trace));
        if let Some(inst) = self.heap.instance_mut(r) {
            if let Some(list) = list {
                inst.fields[ERROR_TRACE] = list;
            }
            inst.origin = Some(Box::new(ErrorOrigin {
                trace,
                hints: Vec::new(),
            }));
        }
    }

    /// Every frame of the fiber, innermost first.
    fn full_trace(&self) -> Vec<TraceEntry> {
        self.fiber
            .frames
            .iter()
            .rev()
            .map(|frame| {
                let span = frame.proto.lines.span_at(frame.ip.saturating_sub(1) as u32);
                TraceEntry {
                    function: frame.proto.name.clone(),
                    loc: span.loc(frame.proto.source),
                    len: span.len_on_first_line(),
                }
            })
            .collect()
    }

    /// `Error.trace`: one `"file:line in function"` string per frame.
    fn trace_list(&mut self, trace: &[TraceEntry]) -> Value {
        let items = trace
            .iter()
            .map(|t| {
                let text = format!(
                    "{}:{} in {}",
                    self.sources.name(t.loc.source),
                    t.loc.line,
                    t.function
                );
                self.alloc_string(text)
            })
            .collect();
        self.new_list(items)
    }

    /// The uncaught form of an `Error` object.
    fn script_error(&self, error: Value) -> ScriptError {
        let origin = error
            .as_obj()
            .and_then(|r| self.heap.instance(r))
            .and_then(|i| i.origin.as_deref().cloned())
            .unwrap_or_default();
        ScriptError {
            error_value: error,
            message: self.error_message(error),
            trace: origin.trace,
            catchable: true,
            hints: origin.hints,
        }
    }

    /// The report text of an `Error` object: its message; for a subclass of `Error` the
    /// class name comes first (`LevelError: file is broken`).
    pub fn error_message(&self, error: Value) -> String {
        let Some(inst) = error.as_obj().and_then(|r| self.heap.instance(r)) else {
            return self.display(error);
        };
        let message = inst
            .fields
            .get(ERROR_MESSAGE)
            .and_then(|&m| self.as_str(m))
            .unwrap_or("");
        if Some(inst.class) == self.error_class {
            return message.to_owned();
        }
        let class = self.type_name(error);
        if message.is_empty() {
            class.to_owned()
        } else {
            format!("{class}: {message}")
        }
    }

    /// Counts a backward jump or a call; reads the clock every so often (§21.6).
    #[inline]
    fn tick(&mut self) -> Result<(), Raise> {
        self.ticks = self.ticks.saturating_sub(1);
        if self.ticks == 0 {
            return self.check_deadline();
        }
        Ok(())
    }

    #[inline(never)]
    fn check_deadline(&mut self) -> Result<(), Raise> {
        self.ticks = self.config.timeout_check_interval.max(1);
        match self.deadline {
            Some(deadline) if Instant::now() >= deadline => {
                let limit = self.config.script_timeout.unwrap_or_default();
                let message = t!(LangScriptTimeout, limit = describe_duration(limit));
                Err(Raise::Uncatchable(Box::new((message, Vec::new()))))
            }
            _ => Ok(()),
        }
    }

    /// Drops the stack above `len`, first closing the upvalues that point there.
    fn truncate_stack(&mut self, len: usize) {
        self.close_upvalues(len);
        self.fiber.stack.truncate(len);
    }

    // ---- dispatch ---------------------------------------------------------------------------

    /// Runs the dispatch loop until the frame at `entry_depth` returns.
    fn run(&mut self, host: &mut H, entry_depth: usize) -> Result<Value, ScriptError> {
        loop {
            // Safe point: every live value is on the stack, in a frame or in another root.
            if self.heap.gc_pending() {
                self.collect_garbage();
                // Collections follow allocated bytes, so this also catches straight-line code
                // that never jumps back or calls but builds huge strings line after line
                // (`t = big + "a"` repeated): the tick counter alone would not see it.
                if self.deadline.is_some() {
                    if let Err(raise) = self.check_deadline() {
                        self.handle_raise(host, raise, entry_depth)?;
                        continue;
                    }
                }
            }
            match self.step(host, entry_depth) {
                Ok(None) => {}
                Ok(Some(result)) => return Ok(result),
                Err(raise) => self.handle_raise(host, raise, entry_depth)?,
            }
        }
    }

    fn pop(&mut self) -> Value {
        // The compiler guarantees balanced stack use; an empty stack would be a VM bug.
        self.fiber.stack.pop().unwrap_or(Value::Nil)
    }

    fn peek(&self) -> Value {
        self.fiber.stack.last().copied().unwrap_or(Value::Nil)
    }

    fn push(&mut self, v: Value) {
        self.fiber.stack.push(v);
    }

    #[inline(never)]
    fn binary_arith(&mut self, host: &mut H, op: ArithOp) -> Result<(), Raise> {
        let len = self.fiber.stack.len();
        let (a, b) = (self.fiber.stack[len - 2], self.fiber.stack[len - 1]);
        if a.as_obj().is_some() || b.as_obj().is_some() {
            // Both operands stay on the stack (rooted) while an operator hook runs.
            if let Some(r) = self.native_operator(host, NativeOp::Arith(op), a, b)? {
                self.fiber.stack.truncate(len - 2);
                self.push(r);
                return Ok(());
            }
        }
        self.fiber.stack.truncate(len - 2);
        let r = ops::arith(&mut self.heap, op, a, b)?;
        self.push(r);
        Ok(())
    }

    /// Unary `-` (engine value types may define it, §24.4).
    #[inline(never)]
    fn negate(&mut self, host: &mut H) -> Result<(), Raise> {
        let v = self.peek();
        let hooked = match v.as_obj() {
            Some(_) => self.native_operator(host, NativeOp::Neg, v, Value::Nil)?,
            None => None,
        };
        self.pop();
        let r = match hooked {
            Some(r) => r,
            None => ops::negate(&self.heap, v)?,
        };
        self.push(r);
        Ok(())
    }

    /// `==` for the two values on top (popped): by value or identity, or the operator hook of
    /// an engine value type (§24.4).
    #[inline(never)]
    fn equals(&mut self, host: &mut H) -> Result<bool, Raise> {
        let len = self.fiber.stack.len();
        let (a, b) = (self.fiber.stack[len - 2], self.fiber.stack[len - 1]);
        let hooked = if a.as_obj().is_some() || b.as_obj().is_some() {
            self.native_operator(host, NativeOp::Eq, a, b)?
        } else {
            None
        };
        self.fiber.stack.truncate(len - 2);
        Ok(match hooked {
            Some(r) => r.is_truthy(),
            None => ops::values_equal(&self.heap, a, b),
        })
    }

    fn binary_compare(&mut self, op: CompareOp) -> Result<(), String> {
        let b = self.pop();
        let a = self.pop();
        let r = ops::compare(&self.heap, op, a, b)?;
        self.push(Value::Bool(r));
        Ok(())
    }

    fn jump(&mut self, offset: i32) -> Result<(), String> {
        let frame = self.current_frame_mut()?;
        let target = frame.ip as i64 + i64::from(offset);
        frame.ip = usize::try_from(target).map_err(|_| "internal error: bad jump".to_owned())?;
        Ok(())
    }

    fn current_frame_mut(&mut self) -> Result<&mut CallFrame, String> {
        self.fiber
            .frames
            .last_mut()
            .ok_or_else(|| "internal error: no active frame".to_owned())
    }

    fn constant(&self, module: GcRef, i: u32) -> Result<Value, String> {
        self.heap
            .module(module)
            .and_then(|m| m.constants.get(i as usize).copied())
            .ok_or_else(|| "internal error: bad constant".to_owned())
    }

    /// Executes one instruction. Returns `Some(value)` when the entry frame returned.
    ///
    /// Bulky instructions live in separate `#[inline(never)]` functions: this function is on
    /// the Rust stack once per native re-entry level, so its frame must stay small (§25).
    fn step(&mut self, host: &mut H, entry_depth: usize) -> Result<Option<Value>, Raise> {
        let frame = self.current_frame_mut()?;
        let Some(&instr) = frame.proto.code.get(frame.ip) else {
            return Err("internal error: instruction pointer out of range"
                .to_owned()
                .into());
        };
        frame.ip += 1;
        let base = frame.base;
        let module = frame.module;
        let argc = frame.argc;
        let closure = frame.closure;
        match instr {
            Instr::Nil => self.push(Value::Nil),
            Instr::True => self.push(Value::Bool(true)),
            Instr::False => self.push(Value::Bool(false)),
            Instr::SmallInt(i) => self.push(Value::Int(i64::from(i))),
            Instr::Const(i) => {
                let v = self.constant(module, i)?;
                self.push(v);
            }
            Instr::Pop => {
                self.pop();
            }
            Instr::GetLocal(slot) => {
                let v = self.fiber.stack[base + usize::from(slot)];
                self.push(v);
            }
            Instr::SetLocal(slot) => {
                let v = self.pop();
                self.fiber.stack[base + usize::from(slot)] = v;
            }
            Instr::GetModule(i) => {
                let v = self
                    .heap
                    .module(module)
                    .and_then(|m| m.vars.get(i as usize).copied())
                    .ok_or_else(|| "internal error: bad module variable".to_owned())?;
                self.push(v);
            }
            Instr::SetModule(i) => {
                let v = self.pop();
                let m = self
                    .heap
                    .module_mut(module)
                    .filter(|m| (i as usize) < m.vars.len())
                    .ok_or_else(|| "internal error: bad module variable".to_owned())?;
                m.vars[i as usize] = v;
                m.defined[i as usize] = true;
            }
            Instr::GetPrelude(i) => {
                let v = self
                    .prelude_values
                    .get(i as usize)
                    .copied()
                    .ok_or_else(|| "internal error: bad prelude index".to_owned())?;
                self.push(v);
            }
            Instr::GetUpvalue(i) => {
                let v = match self.heap.get(self.upvalue_ref(closure, i)?) {
                    Object::Upvalue(Upvalue::Open(f, at)) if *f == self.fiber_key => {
                        self.fiber.stack[*at]
                    }
                    // A variable of a function that runs on a suspended fiber (§21.2).
                    Object::Upvalue(Upvalue::Open(f, at)) => self.parked_slot(*f, *at)?,
                    Object::Upvalue(Upvalue::Closed(v)) => *v,
                    _ => return Err("internal error: bad upvalue".to_owned().into()),
                };
                self.push(v);
            }
            Instr::SetUpvalue(i) => {
                let v = self.pop();
                let u = self.upvalue_ref(closure, i)?;
                match self.heap.get_mut(u) {
                    Object::Upvalue(Upvalue::Open(f, at)) => {
                        let (f, at) = (*f, *at);
                        if f == self.fiber_key {
                            self.fiber.stack[at] = v;
                        } else {
                            self.set_parked_slot(f, at, v)?;
                        }
                    }
                    Object::Upvalue(Upvalue::Closed(slot)) => *slot = v,
                    _ => return Err("internal error: bad upvalue".to_owned().into()),
                }
            }
            Instr::CloseUpvalue(slot) => self.close_upvalue_at(base + usize::from(slot)),
            Instr::GetField(k) => self.get_field(host, module, k)?,
            Instr::SetField(k) => self.set_field(host, module, k)?,
            Instr::Invoke(k, n) => {
                if let Err(raise) = self.invoke(host, module, k, usize::from(n)) {
                    return Err(self.command_call_failed(raise, usize::from(n)));
                }
            }
            Instr::GetIndex => self.get_index_instr(host)?,
            Instr::SetIndex => self.set_index_instr(host)?,
            Instr::Add => self.binary_arith(host, ArithOp::Add)?,
            Instr::Sub => self.binary_arith(host, ArithOp::Sub)?,
            Instr::Mul => self.binary_arith(host, ArithOp::Mul)?,
            Instr::Div => self.binary_arith(host, ArithOp::Div)?,
            Instr::IDiv => self.binary_arith(host, ArithOp::IDiv)?,
            Instr::Mod => self.binary_arith(host, ArithOp::Mod)?,
            Instr::Pow => self.binary_arith(host, ArithOp::Pow)?,
            Instr::BitAnd => self.binary_arith(host, ArithOp::BitAnd)?,
            Instr::BitOr => self.binary_arith(host, ArithOp::BitOr)?,
            Instr::BitXor => self.binary_arith(host, ArithOp::BitXor)?,
            Instr::Shl => self.binary_arith(host, ArithOp::Shl)?,
            Instr::Shr => self.binary_arith(host, ArithOp::Shr)?,
            Instr::Neg => self.negate(host)?,
            Instr::BitNot => {
                let v = self.pop();
                let r = ops::bit_not(&self.heap, v)?;
                self.push(r);
            }
            Instr::Not => {
                let v = self.pop();
                self.push(Value::Bool(!v.is_truthy()));
            }
            Instr::Eq | Instr::Ne => {
                let eq = self.equals(host)?;
                self.push(Value::Bool(eq == (instr == Instr::Eq)));
            }
            Instr::Lt => self.binary_compare(CompareOp::Lt)?,
            Instr::Le => self.binary_compare(CompareOp::Le)?,
            Instr::Gt => self.binary_compare(CompareOp::Gt)?,
            Instr::Ge => self.binary_compare(CompareOp::Ge)?,
            Instr::In => {
                let container = self.pop();
                let value = self.pop();
                let r = ops::contains(&self.heap, value, container)?;
                self.push(Value::Bool(r));
            }
            Instr::Jump(offset) => {
                if offset < 0 {
                    self.tick()?;
                }
                self.jump(offset)?;
            }
            Instr::JumpIfFalse(offset) => {
                if !self.pop().is_truthy() {
                    self.jump(offset)?;
                }
            }
            Instr::JumpIfFalseKeep(offset) => {
                if self.peek().is_truthy() {
                    self.pop();
                } else {
                    self.jump(offset)?;
                }
            }
            Instr::JumpIfTrueKeep(offset) => {
                if self.peek().is_truthy() {
                    self.jump(offset)?;
                } else {
                    self.pop();
                }
            }
            Instr::DefaultArg(param, offset) => {
                if usize::from(param) < argc {
                    self.jump(offset)?;
                }
            }
            Instr::Call(n) => {
                if let Err(raise) = self.call_value(host, usize::from(n)) {
                    return Err(self.command_call_failed(raise, usize::from(n)));
                }
            }
            Instr::Return | Instr::ReturnNil => {
                let result = if instr == Instr::Return {
                    self.pop()
                } else {
                    Value::Nil
                };
                return self.return_from_frame(result, entry_depth);
            }
            Instr::Closure(i) => self.make_closure(module, closure, base, i)?,
            Instr::NewList(n) => {
                let start = self.items_start(n)?;
                let items = self.fiber.stack.split_off(start);
                let list = self.new_list(items);
                self.push(list);
            }
            Instr::NewMap(n) => self.new_map(n)?,
            Instr::BuildString(n) => self.build_string(host, n)?,
            Instr::IterInit(vars) => self.iter_init(vars)?,
            Instr::IterNext(slot, exit) => {
                if !self.iter_next(base + usize::from(slot))? {
                    self.jump(exit)?;
                }
            }
            Instr::CheckType(i) => self.check_type(module, i)?,
            Instr::MakeClass(i) => self.make_class(module, i)?,
            Instr::GetSuper(k) => self.get_super(module, k)?,
            Instr::SuperInvoke(k, n) => {
                self.super_invoke(host, module, k, usize::from(n))?;
            }
            Instr::IsType(tag) => {
                let v = self.pop();
                let r = self.type_matches(v, tag);
                self.push(Value::Bool(r));
            }
            Instr::IsInstance => {
                let class = self.pop();
                let v = self.pop();
                let Some(class) = class.as_obj().filter(|&r| self.heap.class(r).is_some()) else {
                    return Err(self.is_needs_class(class));
                };
                let r = self.heap.is_instance_of(v, class);
                self.push(Value::Bool(r));
            }
            Instr::TryBegin(offset) => {
                let frame_depth = self.fiber.frames.len();
                let ip = self.current_frame_mut()?.ip;
                let handler_ip = usize::try_from(ip as i64 + i64::from(offset))
                    .map_err(|_| "internal error: bad handler".to_owned())?;
                let stack_height = self.fiber.stack.len();
                self.fiber.handlers.push(TryHandler {
                    frame_depth,
                    stack_height,
                    handler_ip,
                });
            }
            Instr::TryEnd => {
                self.fiber.handlers.pop();
            }
            Instr::Throw => {
                let v = self.pop();
                return Err(Raise::Value(v));
            }
            Instr::Import(i) => self.import(host, module, i)?,
            Instr::ImportName(k) => self.import_name(module, k)?,
            Instr::GetHostName(k) => self.get_host_name(host, module, k)?,
            Instr::GetGlobal(i) => self.get_global_instr(module, i)?,
            Instr::SetGlobal(i) => self.set_global_instr(module, i)?,
            Instr::GlobalInit(i, offset) => {
                if self.global_defined(module, i)? {
                    self.jump(offset)?;
                }
            }
            Instr::DefineGlobal(i) => self.define_global(module, i)?,
            Instr::CallAction(k) => {
                self.call_action(host, module, k)?;
            }
            Instr::Tween(k) => self.tween_instr(host, module, k)?,
        }
        Ok(None)
    }

    /// `return`: pops the frame and hands its result to the caller (or out of the loop).
    #[inline(never)]
    fn return_from_frame(
        &mut self,
        result: Value,
        entry_depth: usize,
    ) -> Result<Option<Value>, Raise> {
        let frame = self
            .fiber
            .frames
            .pop()
            .ok_or_else(|| "internal error: return without a frame".to_owned())?;
        // A frame never returns with its own `try` blocks active (the compiler ends them), so
        // this only guards against VM bugs.
        self.drop_handlers(self.fiber.frames.len());
        let result = match frame.kind {
            FrameKind::Normal => result,
            FrameKind::Constructor => self.fiber.stack[frame.base],
            FrameKind::FieldInit => {
                self.truncate_stack(frame.base);
                // The instance being constructed is the call's result, already in place.
                if self.fiber.frames.len() <= entry_depth {
                    return Ok(Some(self.pop()));
                }
                return Ok(None);
            }
        };
        self.truncate_stack(frame.base);
        if self.fiber.frames.len() <= entry_depth {
            return Ok(Some(result));
        }
        self.push(result);
        Ok(None)
    }

    /// Stack index of the first of the top `n` values.
    fn items_start(&self, n: u32) -> Result<usize, String> {
        usize::try_from(n)
            .ok()
            .and_then(|n| self.fiber.stack.len().checked_sub(n))
            .ok_or_else(|| "internal error: stack underflow".to_owned())
    }

    // ---- closures and upvalues --------------------------------------------------------------

    fn upvalue_ref(&self, closure: GcRef, i: u16) -> Result<GcRef, String> {
        match self.heap.get(closure) {
            Object::Closure(c) => c.upvalues.get(usize::from(i)).copied(),
            _ => None,
        }
        .ok_or_else(|| "internal error: bad upvalue index".to_owned())
    }

    fn open_index(&self, u: GcRef) -> usize {
        match self.heap.get(u) {
            Object::Upvalue(Upvalue::Open(_, at)) => *at,
            // Only open upvalues are in the open list.
            _ => usize::MAX,
        }
    }

    /// The open upvalue for stack index `at`, created if needed.
    fn capture_upvalue(&mut self, at: usize) -> GcRef {
        // The list is sorted by stack index; new captures are usually near the top.
        let mut insert_at = self.fiber.open_upvalues.len();
        while insert_at > 0 {
            let u = self.fiber.open_upvalues[insert_at - 1];
            let index = self.open_index(u);
            if index == at {
                return u;
            }
            if index < at {
                break;
            }
            insert_at -= 1;
        }
        let u = self
            .heap
            .alloc(Object::Upvalue(Upvalue::Open(self.fiber_key, at)));
        self.fiber.open_upvalues.insert(insert_at, u);
        u
    }

    /// Closes every open upvalue at stack index `from` or above.
    fn close_upvalues(&mut self, from: usize) {
        while let Some(&u) = self.fiber.open_upvalues.last() {
            let at = self.open_index(u);
            if at < from {
                break;
            }
            let value = self.fiber.stack.get(at).copied().unwrap_or(Value::Nil);
            *self.heap.get_mut(u) = Object::Upvalue(Upvalue::Closed(value));
            self.fiber.open_upvalues.pop();
        }
    }

    /// Closes the open upvalue at exactly stack index `at` (a `for` or `catch` variable).
    fn close_upvalue_at(&mut self, at: usize) {
        for i in (0..self.fiber.open_upvalues.len()).rev() {
            let u = self.fiber.open_upvalues[i];
            let index = self.open_index(u);
            if index < at {
                return;
            }
            if index == at {
                let value = self.fiber.stack[at];
                *self.heap.get_mut(u) = Object::Upvalue(Upvalue::Closed(value));
                self.fiber.open_upvalues.remove(i);
                return;
            }
        }
    }

    #[inline(never)]
    fn make_closure(
        &mut self,
        module: GcRef,
        enclosing: GcRef,
        base: usize,
        i: u32,
    ) -> Result<(), String> {
        let proto = self
            .heap
            .module(module)
            .and_then(|m| m.proto.functions.get(i as usize).cloned())
            .ok_or_else(|| "internal error: bad function index".to_owned())?;
        let mut upvalues = Vec::with_capacity(proto.upvalues.len());
        for desc in &proto.upvalues {
            let u = if desc.is_local {
                self.capture_upvalue(base + usize::from(desc.index))
            } else {
                self.upvalue_ref(enclosing, desc.index)?
            };
            upvalues.push(u);
        }
        let r = self.heap.alloc(Object::Closure(Closure {
            proto,
            module,
            upvalues: upvalues.into_boxed_slice(),
        }));
        self.push(Value::Obj(r));
        Ok(())
    }

    // ---- classes ----------------------------------------------------------------------------

    #[inline(never)]
    fn make_class(&mut self, module: GcRef, i: u32) -> Result<(), String> {
        let proto = self
            .heap
            .module(module)
            .map(|m| m.proto.clone())
            .ok_or_else(|| "internal error: no module".to_owned())?;
        let cp = proto
            .classes
            .get(i as usize)
            .ok_or_else(|| "internal error: bad class index".to_owned())?;
        let n = cp.constants.len() + usize::from(cp.has_super);
        let start = self.items_start(u32::try_from(n).unwrap_or(u32::MAX))?;
        let values: Vec<Value> = self.fiber.stack[start..].to_vec();
        let (superclass, constants) = if cp.has_super {
            (Some(values[0]), &values[1..])
        } else {
            (None, &values[..])
        };
        let class = self.build_class(module, i as usize, superclass, constants)?;
        self.fiber.stack.truncate(start);
        self.push(Value::Obj(class));
        Ok(())
    }

    /// Creates class number `index` of `module` (§21.3): the parent's fields, methods and
    /// constants are copied, then this class's own members are added. A name may not be used
    /// on two lookup levels (field, method, constant), so the lookup order never hides a
    /// member; methods and constants may override the parent's.
    fn build_class(
        &mut self,
        module: GcRef,
        index: usize,
        superclass: Option<Value>,
        constants: &[Value],
    ) -> Result<GcRef, String> {
        let proto = self
            .heap
            .module(module)
            .map(|m| m.proto.clone())
            .ok_or_else(|| "internal error: no module".to_owned())?;
        let cp = proto
            .classes
            .get(index)
            .ok_or_else(|| "internal error: bad class index".to_owned())?;
        let parent = match superclass {
            None => None,
            Some(v) => match v.as_obj().filter(|&r| {
                self.heap
                    .class(r)
                    .is_some_and(|c| c.kind != ClassKind::Module)
            }) {
                Some(r) => Some(r),
                None => {
                    return Err(t!(
                        LangClassCannotExtend,
                        name = cp.name.as_str(),
                        ty = self.type_name(v)
                    ));
                }
            },
        };
        let (mut fields, mut field_index, mut methods, mut consts, native_base) =
            match parent.and_then(|p| self.heap.class(p)) {
                Some(p) => (
                    p.fields.clone(),
                    p.field_index.clone(),
                    p.methods.clone(),
                    p.constants.clone(),
                    p.native_base,
                ),
                None => (
                    Vec::new(),
                    HashMap::new(),
                    HashMap::new(),
                    HashMap::new(),
                    None,
                ),
            };
        let class = self.heap.alloc(Object::Class(ClassObj {
            name: cp.name.clone(),
            kind: ClassKind::Script,
            superclass: parent,
            native_base,
            module,
            fields: Vec::new(),
            field_index: HashMap::new(),
            methods: HashMap::new(),
            constants: HashMap::new(),
            field_init: None,
            callback_mask: 0,
            handlers: Vec::new(),
        }));
        // "class Player", or "engine class Sprite" for members of an engine class.
        let owner = |vm: &Self, owner: GcRef| -> String {
            match vm.heap.class(owner) {
                Some(c) if c.kind == ClassKind::Script => {
                    t!(LangClassOwnerScript, name = c.name.as_str())
                }
                Some(c) => t!(LangClassOwnerEngine, name = c.name.as_str()),
                None => t!(LangClassOwnerScript, name = "?"),
            }
        };
        let class_name = &cp.name;
        let property_clash = |vm: &Self, kind: &str, sym: GcRef, name: &str| {
            native_base
                .filter(|&nb| vm.has_native_property(nb, sym))
                .map(|nb| vm.native_property_clash(nb, kind, name, class_name))
        };
        for f in &cp.fields {
            let sym = self.heap.intern(&f.name);
            if let Some(&slot) = field_index.get(&sym) {
                let o = owner(self, fields[usize::from(slot)].owner);
                return Err(t!(LangDeclFieldInOwner, name = f.name.as_str(), owner = o));
            }
            if let Some(m) = methods.get(&sym).or_else(|| consts.get(&sym)) {
                let kind = if methods.contains_key(&sym) {
                    "method"
                } else {
                    "constant"
                };
                return Err(t!(
                    LangClassClash,
                    kind = member_word("field"),
                    name = f.name.as_str(),
                    class = class_name.as_str(),
                    other_kind = member_word(kind),
                    owner = owner(self, m.owner)
                ));
            }
            if let Some(message) = property_clash(self, "field", sym, &f.name) {
                return Err(message);
            }
            let slot = u16::try_from(fields.len())
                .map_err(|_| t!(LangLimitFields, name = class_name.as_str()))?;
            field_index.insert(sym, slot);
            fields.push(FieldDesc {
                name: sym,
                lock: f.lock.clone(),
                owner: class,
            });
        }
        for (name, function) in &cp.methods {
            let sym = self.heap.intern(name);
            if let Some(&slot) = field_index.get(&sym) {
                let o = owner(self, fields[usize::from(slot)].owner);
                return Err(t!(
                    LangClassClash,
                    kind = member_word("method"),
                    name = name.as_str(),
                    class = class_name.as_str(),
                    other_kind = member_word("field"),
                    owner = o
                ));
            }
            if let Some(k) = consts.get(&sym) {
                return Err(t!(
                    LangClassClash,
                    kind = member_word("method"),
                    name = name.as_str(),
                    class = class_name.as_str(),
                    other_kind = member_word("constant"),
                    owner = owner(self, k.owner)
                ));
            }
            // A method may override a script or engine method (§9.3). An event method
            // (`func collision(other)`) is called by the host, not read as a member, so it
            // may share its name with an engine property (`obj.collision`).
            if let Some(message) =
                property_clash(self, "method", sym, name).filter(|_| !self.is_event_name(name))
            {
                return Err(message);
            }
            let f = self.method_closure(module, &proto, *function)?;
            methods.insert(
                sym,
                Member {
                    value: Value::Obj(f),
                    owner: class,
                },
            );
        }
        for (name, &value) in cp.constants.iter().zip(constants) {
            let sym = self.heap.intern(name);
            if let Some(&slot) = field_index.get(&sym) {
                let o = owner(self, fields[usize::from(slot)].owner);
                return Err(t!(
                    LangClassClash,
                    kind = member_word("constant"),
                    name = name.as_str(),
                    class = class_name.as_str(),
                    other_kind = member_word("field"),
                    owner = o
                ));
            }
            if let Some(m) = methods.get(&sym) {
                return Err(t!(
                    LangClassClash,
                    kind = member_word("constant"),
                    name = name.as_str(),
                    class = class_name.as_str(),
                    other_kind = member_word("method"),
                    owner = owner(self, m.owner)
                ));
            }
            if let Some(message) = property_clash(self, "constant", sym, name) {
                return Err(message);
            }
            consts.insert(
                sym,
                Member {
                    value,
                    owner: class,
                },
            );
        }
        let field_init = match cp.field_init {
            Some(function) => Some(self.method_closure(module, &proto, function)?),
            None => None,
        };
        let handlers = self.class_handler_table(parent, module, &proto, &cp.handlers)?;
        let callback_mask = self
            .callback_syms
            .iter()
            .enumerate()
            .filter(|(_, sym)| methods.contains_key(sym))
            .fold(0u32, |mask, (bit, _)| mask | (1 << bit));
        if let Some(c) = self.heap.class_mut(class) {
            c.fields = fields;
            c.field_index = field_index;
            c.methods = methods;
            c.constants = consts;
            c.field_init = field_init;
            c.callback_mask = callback_mask;
            c.handlers = handlers;
        }
        Ok(class)
    }

    /// A method of a class: a closure without captures (classes are top level only).
    fn method_closure(
        &mut self,
        module: GcRef,
        proto: &ModuleProto,
        function: u32,
    ) -> Result<GcRef, String> {
        let f = proto
            .functions
            .get(function as usize)
            .cloned()
            .ok_or_else(|| "internal error: bad method index".to_owned())?;
        Ok(self.heap.alloc(Object::Closure(Closure {
            proto: f,
            module,
            upvalues: Box::new([]),
        })))
    }

    /// Looks `name` up on an instance (§21.3): field, method, constant.
    fn lookup_instance(&self, instance: GcRef, name: Value) -> Lookup {
        let (Some(name), Some(inst)) = (name.as_obj(), self.heap.instance(instance)) else {
            return Lookup::Missing;
        };
        let Some(class) = self.heap.class(inst.class) else {
            return Lookup::Missing;
        };
        if let Some(&slot) = class.field_index.get(&name) {
            return Lookup::Field(
                inst.fields
                    .get(usize::from(slot))
                    .copied()
                    .unwrap_or(Value::Nil),
            );
        }
        if let Some(m) = class.methods.get(&name) {
            return Lookup::Method(m.value);
        }
        if let Some(k) = class.constants.get(&name) {
            return Lookup::Constant(k.value);
        }
        Lookup::Missing
    }

    /// "Player has no field or method 'x' (did you mean 'y'?)", with the usage of the
    /// close matches when they are documented engine members.
    #[inline(never)]
    fn missing_member(&self, class: GcRef, name: Value, what: &str, fields_only: bool) -> String {
        let name = self.as_str(name).unwrap_or("?");
        let what = member_what(what);
        let Some(c) = self.heap.class(class) else {
            return t!(LangMemberMissingBare, what = what, name = name);
        };
        let mut candidates: Vec<&str> = c
            .fields
            .iter()
            .filter_map(|f| self.as_str(Value::Obj(f.name)))
            .collect();
        if !fields_only {
            candidates.extend(
                c.methods
                    .keys()
                    .chain(c.constants.keys())
                    .filter_map(|&k| self.as_str(Value::Obj(k))),
            );
        }
        if let Some(native) = c.native_base {
            candidates.extend(self.native_property_names(native));
        }
        candidates.sort_unstable();
        candidates.dedup();
        let native = c.native_base.and_then(|n| self.native_class_name(n));
        let (suggest, hints) = self.member_suggestions(native, name, candidates);
        let message = if c.kind == ClassKind::Module {
            match suggest {
                Suggest::Nothing => t!(LangModuleNoMember, path = c.name.as_str(), name = name),
                Suggest::DidYouMean(s) => t!(
                    LangModuleNoMemberDidYouMean,
                    path = c.name.as_str(),
                    name = name,
                    suggestion = s
                ),
                Suggest::Summary(s) => t!(
                    LangModuleNoMemberSummary,
                    path = c.name.as_str(),
                    name = name,
                    summary = s
                ),
            }
        } else {
            match suggest {
                Suggest::Nothing => t!(
                    LangMemberMissing,
                    class = c.name.as_str(),
                    what = what,
                    name = name
                ),
                Suggest::DidYouMean(s) => t!(
                    LangMemberMissingDidYouMean,
                    class = c.name.as_str(),
                    what = what,
                    name = name,
                    suggestion = s
                ),
                Suggest::Summary(s) => t!(
                    LangMemberMissingSummary,
                    class = c.name.as_str(),
                    what = what,
                    name = name,
                    summary = s
                ),
            }
        };
        join_hints(message, &hints)
    }

    /// " (did you mean 'y'?)" and the usage lines of up to three close candidates (also
    /// those whose doc lists `name` as an alias: `opacity` → `alpha`). `native` is the
    /// engine class whose member docs apply (inherited ones too).
    pub(crate) fn member_suggestions(
        &self,
        native: Option<&str>,
        name: &str,
        candidates: Vec<&str>,
    ) -> (Suggest, Vec<String>) {
        if let Some(doc) = native.and_then(|n| self.mistake_doc(n, name)) {
            // `A.destroy()` → `destroy.object("A")`.
            return (
                Suggest::Summary(doc.summary_text()),
                crate::docs::mistake_hints(doc),
            );
        }
        let doc_of = |m: &str| native.and_then(|n| self.member_doc(n, m));
        let close = crate::docs::close_matches(name, candidates.iter().copied(), |c| {
            doc_of(c).is_some_and(|d| d.aliases.contains(&name))
        });
        let hint = Suggest::from_close(&close);
        let mut docs: Vec<&Doc> = close.iter().filter_map(|c| doc_of(c)).collect();
        if docs.is_empty() {
            // A class with only a few members of its own (`create.shape`, `Text`): show
            // them all.
            let all = native
                .map(|n| self.host_info.docs.members(n))
                .unwrap_or_default();
            if all.len() <= crate::docs::MAX_LISTED_MEMBERS {
                docs = all;
            }
        }
        let mut hints = crate::docs::suggestion_hints(&docs);
        hints.extend(crate::lookalike::note(name, close.iter().copied()));
        (hint, hints)
    }

    /// The name of a class (`type()` of its instances).
    fn type_name_of_class(&self, class: GcRef) -> &str {
        self.heap.class(class).map_or("?", |c| c.name.as_str())
    }

    /// `Class.NAME`: a class constant.
    fn class_constant(&self, class: GcRef, name: Value) -> Result<Value, String> {
        let c = self
            .heap
            .class(class)
            .ok_or_else(|| "internal error: not a class".to_owned())?;
        if let Some(k) = name.as_obj().and_then(|n| c.constants.get(&n)) {
            return Ok(k.value);
        }
        let text = self.as_str(name).unwrap_or("?");
        let candidates = c
            .constants
            .keys()
            .filter_map(|&k| self.as_str(Value::Obj(k)));
        Err(match crate::resolver::suggest(text, candidates) {
            Some(s) => t!(
                LangClassNoConstantDidYouMean,
                class = c.name.as_str(),
                name = text,
                suggestion = s
            ),
            None => t!(LangClassNoConstant, class = c.name.as_str(), name = text),
        })
    }

    /// The parent's method `name` for `super.name` in a method of `class`.
    fn super_method(&self, class: Value, name: Value) -> Result<Value, String> {
        let c = class
            .as_obj()
            .and_then(|r| self.heap.class(r))
            .ok_or_else(|| "internal error: 'super' outside a class".to_owned())?;
        let Some(parent) = c.superclass.and_then(|p| self.heap.class(p)) else {
            return Err(t!(LangSuperClassNoParent, name = c.name.as_str()));
        };
        let method = name
            .as_obj()
            .and_then(|n| parent.methods.get(&n))
            .map(|m| m.value);
        // Engine classes act as if they had an empty `init()` (§9.3).
        let method = method.or_else(|| {
            parent
                .native_base
                .filter(|_| name.as_obj() == Some(self.sym_init))
                .and_then(|id| self.native_empty_init(id))
        });
        method.ok_or_else(|| {
            t!(
                LangMemberMissing,
                class = parent.name.as_str(),
                what = member_what("method"),
                name = self.as_str(name).unwrap_or("?")
            )
        })
    }

    #[inline(never)]
    fn get_super(&mut self, module: GcRef, k: u32) -> Result<(), String> {
        let name = self.constant(module, k)?;
        let class = self.pop();
        let receiver = self.pop();
        let method = self.super_method(class, name)?;
        let r = self.heap.alloc(Object::BoundMethod(BoundMethod {
            receiver,
            method: BoundTarget::Func(method),
        }));
        self.push(Value::Obj(r));
        Ok(())
    }

    #[inline(never)]
    fn super_invoke(
        &mut self,
        host: &mut H,
        module: GcRef,
        k: u32,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let name = self.constant(module, k)?;
        let class = self.pop();
        let method = self.super_method(class, name)?;
        let base = self.fiber.stack.len() - argc - 1;
        self.call_method_value(host, method, base, argc)
    }

    // ---- type locks -------------------------------------------------------------------------

    #[inline(never)]
    fn check_type(&mut self, module: GcRef, i: u32) -> Result<(), String> {
        let proto = self
            .heap
            .module(module)
            .map(|m| m.proto.clone())
            .ok_or_else(|| "internal error: no module".to_owned())?;
        let check = proto
            .type_checks
            .get(i as usize)
            .ok_or_else(|| "internal error: bad type check".to_owned())?;
        let v = self.pop();
        let v = self
            .check_lock(v, &check.lock, module)
            .map_err(|found| lock_error(&found, &check.name, check.lock.name()))?;
        self.push(v);
        Ok(())
    }

    /// The value to store under `lock` (an int becomes a float for `float`), or the type
    /// name of a value that does not fit (§5.1). Class names in the lock are looked up in
    /// `module`.
    fn check_lock(&self, v: Value, lock: &LockType, module: GcRef) -> Result<Value, String> {
        let fits = match (lock, v) {
            (LockType::Any, _) => true,
            (LockType::Float, Value::Int(i)) => return Ok(Value::Float(i as f64)),
            (LockType::Int, Value::Int(_))
            | (LockType::Float, Value::Float(_))
            | (LockType::Bool, Value::Bool(_)) => true,
            (LockType::Str, v) => self.heap.as_string(v).is_some(),
            (LockType::List | LockType::Map | LockType::Func | LockType::Class(_), Value::Nil) => {
                true
            }
            (LockType::List, Value::Obj(r)) => matches!(self.heap.get(r), Object::List(_)),
            (LockType::Map, Value::Obj(r)) => matches!(self.heap.get(r), Object::Map(_)),
            (LockType::Func, v) => self.type_matches(v, TypeTag::Func),
            (LockType::Class(c), v) => self
                .lock_class(c, module)
                .is_some_and(|class| self.heap.is_instance_of(v, class)),
            _ => false,
        };
        if fits {
            Ok(v)
        } else {
            Err(self.type_name(v).to_owned())
        }
    }

    /// The class a lock names, if it exists yet.
    fn lock_class(&self, lock: &ClassLock, module: GcRef) -> Option<GcRef> {
        let v = match &lock.binding {
            ClassBinding::Module(i) => *self.heap.module(module)?.vars.get(*i as usize)?,
            ClassBinding::Prelude(i) => *self.prelude_values.get(*i as usize)?,
            ClassBinding::Member { var, name } => {
                let m = self
                    .heap
                    .module(module)?
                    .vars
                    .get(*var as usize)?
                    .as_obj()?;
                let target = self.heap.module(m)?;
                let i = *target.proto.var_index.get(&**name)?;
                *target.vars.get(i as usize)?
            }
        };
        v.as_obj().filter(|&r| self.heap.class(r).is_some())
    }

    /// The error of too many nested native calls. Out of line so that `reenter`, which is on
    /// the Rust stack once per level, keeps a small frame.
    #[cold]
    #[inline(never)]
    fn nested_overflow_error(&self) -> ScriptError {
        ScriptError {
            error_value: Value::Nil,
            message: t!(
                LangFiberNestedOverflow,
                limit = self.config.max_native_depth
            ),
            trace: Vec::new(),
            catchable: true,
            hints: Vec::new(),
        }
    }

    /// Out of line: this error text must not grow the frame of the dispatch loop (§25).
    #[cold]
    #[inline(never)]
    fn is_needs_class(&self, class: Value) -> Raise {
        t!(LangIsNeedsClass, ty = self.type_name(class)).into()
    }

    /// `v is <built-in type>`.
    fn type_matches(&self, v: Value, tag: TypeTag) -> bool {
        let object = v.as_obj().map(|r| self.heap.get(r));
        match tag {
            TypeTag::Any => true,
            TypeTag::Nil => v.is_nil(),
            TypeTag::Bool => matches!(v, Value::Bool(_)),
            TypeTag::Int => matches!(v, Value::Int(_)),
            TypeTag::Float => matches!(v, Value::Float(_)),
            TypeTag::Str => matches!(object, Some(Object::String(_))),
            TypeTag::List => matches!(object, Some(Object::List(_))),
            TypeTag::Map => matches!(object, Some(Object::Map(_))),
            TypeTag::Range => matches!(object, Some(Object::Range(_))),
            TypeTag::Func => matches!(
                object,
                Some(Object::Closure(_) | Object::Native(_) | Object::BoundMethod(_))
            ),
        }
    }

    // ---- fields, methods and indexing -------------------------------------------------------

    fn method_owner(&self, v: Value) -> Option<MethodOwner> {
        match self.heap.get(v.as_obj()?) {
            Object::List(_) => Some(MethodOwner::List),
            Object::Map(_) => Some(MethodOwner::Map),
            Object::String(_) => Some(MethodOwner::Str),
            _ => None,
        }
    }

    fn find_method(&self, owner: MethodOwner, name: Value) -> Option<NativeId> {
        let name = name.as_obj()?;
        self.methods.get(&(owner, name)).copied()
    }

    /// " (did you mean 'x'?)" and usage lines for a missing member of built-in module
    /// `module` (`math.rond`), or of the built-in methods of `module` (`list`, `string`).
    pub(crate) fn builtin_member_suggestions(
        &self,
        module: &str,
        name: &str,
    ) -> (Suggest, Vec<String>) {
        let docs = &self.host_info.docs;
        if let Some(doc) = docs.mistake(module, name) {
            // `x.length` → `len(x)`, `math.pow` → `a ** b`.
            return (
                Suggest::Summary(doc.summary_text()),
                crate::docs::mistake_hints(doc),
            );
        }
        let members = docs.members(module);
        let mut candidates: Vec<&str> = members.iter().map(|d| d.member()).collect();
        if let Some(Object::BuiltinModule(m)) = self
            .prelude_index
            .get(module)
            .and_then(|&i| self.prelude_values[i as usize].as_obj())
            .map(|r| self.heap.get(r))
        {
            candidates.extend(m.members.keys().map(String::as_str));
            candidates.sort_unstable();
            candidates.dedup();
        }
        let close = crate::docs::close_matches(name, candidates.iter().copied(), |c| {
            docs.get(&format!("{module}.{c}"))
                .is_some_and(|d| d.aliases.contains(&name))
        });
        let hint = Suggest::from_close(&close);
        let found: Vec<&Doc> = close
            .iter()
            .filter_map(|c| docs.get(&format!("{module}.{c}")))
            .collect();
        let mut hints = crate::docs::suggestion_hints(&found);
        hints.extend(crate::lookalike::note(name, close.iter().copied()));
        (hint, hints)
    }

    /// "list has no method 'psuh' (did you mean 'push'?)" with the usage of the close
    /// matches.
    #[inline(never)]
    fn missing_builtin_method(&self, owner: MethodOwner, name: &str) -> String {
        // The names before the camelCase renames (engine-api.md §20 L13) always get a hint.
        let renamed = match name {
            "remove_at" => Some("removeAt"),
            "index_of" => Some("indexOf"),
            "starts_with" => Some("startsWith"),
            "ends_with" => Some("endsWith"),
            _ => None,
        };
        let owner_name = owner.name();
        if let Some(new) =
            renamed.filter(|n| self.method_names.iter().any(|(o, m)| *o == owner && m == n))
        {
            let hints = self.host_info.docs.hints(&format!("{owner_name}.{new}"));
            return join_hints(
                t!(
                    LangMemberMissingDidYouMean,
                    class = owner_name,
                    what = member_what("method"),
                    name = name,
                    suggestion = new
                ),
                &hints,
            );
        }
        let (suggest, hints) = self.builtin_member_suggestions(owner_name, name);
        let message = match suggest {
            Suggest::Nothing => t!(
                LangMemberMissing,
                class = owner_name,
                what = member_what("method"),
                name = name
            ),
            Suggest::DidYouMean(s) => t!(
                LangMemberMissingDidYouMean,
                class = owner_name,
                what = member_what("method"),
                name = name,
                suggestion = s
            ),
            Suggest::Summary(s) => t!(
                LangMemberMissingSummary,
                class = owner_name,
                what = member_what("method"),
                name = name,
                summary = s
            ),
        };
        join_hints(message, &hints)
    }

    /// The name of the variable read just before the current instruction, for hints such as
    /// `use scores["name"]`. Falls back to `m`.
    fn receiver_name(&self, module: GcRef) -> String {
        let Some(frame) = self.fiber.frames.last() else {
            return "m".to_owned();
        };
        let prev = frame
            .ip
            .checked_sub(2)
            .and_then(|i| frame.proto.code.get(i));
        let name = match prev {
            Some(Instr::GetLocal(slot)) => frame.proto.local_names.get(usize::from(*slot)).cloned(),
            Some(Instr::GetModule(i)) => self
                .heap
                .module(module)
                .and_then(|m| m.proto.module_vars.get(*i as usize).cloned()),
            _ => None,
        };
        name.filter(|n| !n.is_empty() && !n.starts_with('('))
            .unwrap_or_else(|| "m".to_owned())
    }

    fn map_field_error(&self, module: GcRef, name: &str) -> String {
        t!(
            LangMapNoField,
            name = name,
            map = self.receiver_name(module)
        )
    }

    /// `GetField(k)`: replaces the object on top with `object.name`. The object stays on the
    /// stack (rooted) while a native getter runs.
    #[inline(never)]
    fn get_field(&mut self, host: &mut H, module: GcRef, k: u32) -> Result<(), Raise> {
        let noted = self.nil_member.take();
        let name = self.constant(module, k)?;
        let object = self.peek();
        let v = match self.member(host, module, object, name) {
            Ok(v) => v,
            Err(e) if object.is_nil() => {
                return Err(self.nil_hint(host, noted).map_or(e, Raise::from));
            }
            Err(e) => return Err(e),
        };
        if v.is_nil() && !object.is_nil() {
            self.note_nil_member(object, name);
        }
        self.pop();
        self.push(v);
        Ok(())
    }

    /// `object.name` (§21.3): a field, a method (as a bound method), a constant, then for
    /// engine objects a property or a dynamic member; module exports; built-in methods.
    fn member(
        &mut self,
        host: &mut H,
        module: GcRef,
        object: Value,
        name: Value,
    ) -> Result<Value, Raise> {
        if let Some(r) = object.as_obj() {
            match self.heap.get(r) {
                Object::Instance(inst) => {
                    let class = inst.class;
                    return match self.lookup_instance(r, name) {
                        Lookup::Field(v) | Lookup::Constant(v) => Ok(v),
                        Lookup::Method(_) if self.property_over_event_method(object, name) => {
                            match self.native_ref(object) {
                                Some(target) => {
                                    Ok(self.native_get(host, target, name)?.unwrap_or(Value::Nil))
                                }
                                None => Ok(Value::Nil),
                            }
                        }
                        Lookup::Method(method) => Ok(self.bind(object, method)),
                        Lookup::Missing => {
                            if let Some(target) = self.native_ref(object) {
                                if let Some(v) = self.native_get(host, target, name)? {
                                    return Ok(v);
                                }
                            }
                            Err(self
                                .missing_member(class, name, "field or method", false)
                                .into())
                        }
                    };
                }
                Object::Host(h) => {
                    let class = h.class;
                    match self.lookup_class_member(class, name) {
                        Lookup::Method(method) => return Ok(self.bind(object, method)),
                        Lookup::Constant(v) | Lookup::Field(v) => return Ok(v),
                        Lookup::Missing => {}
                    }
                    if let Some(target) = self.native_ref(object) {
                        if let Some(v) = self.native_get(host, target, name)? {
                            return Ok(v);
                        }
                    }
                    return Err(self
                        .missing_member(class, name, "property or method", false)
                        .into());
                }
                Object::Class(_) => return Ok(self.class_constant(r, name)?),
                Object::Module(_) => return Ok(self.module_export(r, name)?),
                _ => {}
            }
        }
        if let Some(owner) = self.method_owner(object) {
            if let Some(method) = self.find_method(owner, name) {
                let r = self.heap.alloc(Object::BoundMethod(BoundMethod {
                    receiver: object,
                    method: BoundTarget::Native(method),
                }));
                return Ok(Value::Obj(r));
            }
            let name_text = self.as_str(name).unwrap_or("?");
            if owner == MethodOwner::Map {
                return Err(self.map_field_error(module, name_text).into());
            }
            return Err(self.missing_builtin_method(owner, name_text).into());
        }
        // Borrowed, not copied: `math.pi` and the like run here every time.
        Ok(self.module_member(object, self.as_str(name).unwrap_or("?"))?)
    }

    /// True if `name` is an event of the host (`pressed`, `collision`): a class method of
    /// that name is the object's handler.
    fn is_event_name(&self, name: &str) -> bool {
        self.host_info.handler_events.iter().any(|e| e.name == name)
    }

    /// `obj.collision` on an object whose class has the handler `func collision(other)`
    /// and whose engine class has the property `collision`: the property wins (the handler
    /// is only called by the host).
    fn property_over_event_method(&self, object: Value, name: Value) -> bool {
        let (Some(target), Some(sym)) = (self.native_ref(object), name.as_obj()) else {
            return false;
        };
        self.has_native_property(target.class, sym)
            && self.as_str(name).is_some_and(|n| self.is_event_name(n))
    }

    /// A method value bound to its receiver.
    fn bind(&mut self, receiver: Value, method: Value) -> Value {
        Value::Obj(self.heap.alloc(Object::BoundMethod(BoundMethod {
            receiver,
            method: BoundTarget::Func(method),
        })))
    }

    /// A method or constant of a class object (engine classes keep theirs there too).
    fn lookup_class_member(&self, class: GcRef, name: Value) -> Lookup {
        let (Some(name), Some(c)) = (name.as_obj(), self.heap.class(class)) else {
            return Lookup::Missing;
        };
        if let Some(m) = c.methods.get(&name) {
            return Lookup::Method(m.value);
        }
        if let Some(k) = c.constants.get(&name) {
            return Lookup::Constant(k.value);
        }
        Lookup::Missing
    }

    /// `module.name` for a built-in module, or the error for a value without fields.
    fn module_member(&self, object: Value, name: &str) -> Result<Value, String> {
        if let Some(Object::BuiltinModule(m)) = object.as_obj().map(|r| self.heap.get(r)) {
            return match m.members.get(name) {
                Some(&v) => Ok(v),
                None => {
                    let (suggest, hints) = self.builtin_member_suggestions(&m.name, name);
                    let message = match suggest {
                        Suggest::Nothing => {
                            t!(LangModuleNoMember, path = m.name.as_str(), name = name)
                        }
                        Suggest::DidYouMean(s) => t!(
                            LangModuleNoMemberDidYouMean,
                            path = m.name.as_str(),
                            name = name,
                            suggestion = s
                        ),
                        Suggest::Summary(s) => t!(
                            LangModuleNoMemberSummary,
                            path = m.name.as_str(),
                            name = name,
                            summary = s
                        ),
                    };
                    Err(join_hints(message, &hints))
                }
            };
        }
        Err(t!(
            LangMemberMissing,
            class = self.type_name(object),
            what = member_what("field"),
            name = name
        ))
    }

    /// `SetField(k)`: `object.name = value` with the object on top and the value below it;
    /// both stay on the stack (rooted) while a native setter runs.
    #[inline(never)]
    fn set_field(&mut self, host: &mut H, module: GcRef, k: u32) -> Result<(), Raise> {
        let noted = self.nil_member.take();
        let name = self.constant(module, k)?;
        let len = self.fiber.stack.len();
        let (value, object) = (self.fiber.stack[len - 2], self.fiber.stack[len - 1]);
        match self.store_member(host, module, object, name, value) {
            Ok(()) => {}
            Err(e) if object.is_nil() => {
                return Err(self.nil_hint(host, noted).map_or(e, Raise::from));
            }
            Err(e) => return Err(e),
        }
        self.fiber.stack.truncate(len - 2);
        Ok(())
    }

    fn store_member(
        &mut self,
        host: &mut H,
        module: GcRef,
        object: Value,
        name: Value,
        value: Value,
    ) -> Result<(), Raise> {
        let Some(r) = object.as_obj() else {
            let name_text = self.as_str(name).unwrap_or("?");
            return Err(self.plain_field_error(object, name_text).into());
        };
        // The name is read as text only for errors: copying it for every store to an
        // instance field or an engine property would cost an allocation each time.
        match self.heap.get(r) {
            Object::Instance(inst) => {
                let class = inst.class;
                let is_script_member = self.heap.class(class).is_some_and(|c| {
                    name.as_obj().is_some_and(|n| {
                        c.field_index.contains_key(&n)
                            || c.methods.contains_key(&n)
                            || c.constants.contains_key(&n)
                    })
                });
                if !is_script_member || self.property_over_event_method(object, name) {
                    if let Some(target) = self.native_ref(object) {
                        if self.native_set(host, target, name, value)? {
                            return Ok(());
                        }
                    }
                }
                Ok(self.set_instance_field(r, class, name, value)?)
            }
            Object::Host(h) => {
                let class = h.class;
                let kind = match self.lookup_class_member(class, name) {
                    Lookup::Method(_) => Some("method"),
                    Lookup::Constant(_) | Lookup::Field(_) => Some("constant"),
                    Lookup::Missing => None,
                };
                if let Some(kind) = kind {
                    return Err(t!(
                        LangAssignMember,
                        kind = member_word(kind),
                        name = self.as_str(name).unwrap_or("?"),
                        target = self.describe(object)
                    )
                    .into());
                }
                if let Some(target) = self.native_ref(object) {
                    if self.native_set(host, target, name, value)? {
                        return Ok(());
                    }
                }
                Err(self.missing_member(class, name, "property", true).into())
            }
            Object::Map(_) => Err(self
                .map_field_error(module, self.as_str(name).unwrap_or("?"))
                .into()),
            Object::BuiltinModule(m) => Err(t!(
                LangAssignModuleReadOnly,
                module = m.name.as_str(),
                name = self.as_str(name).unwrap_or("?")
            )
            .into()),
            Object::Module(_) => Err(self
                .module_assign_error(r, self.as_str(name).unwrap_or("?"))
                .into()),
            Object::Class(c) => Err(t!(
                LangAssignClassReadOnly,
                class = c.name.as_str(),
                name = self.as_str(name).unwrap_or("?")
            )
            .into()),
            _ => Err(self
                .plain_field_error(object, self.as_str(name).unwrap_or("?"))
                .into()),
        }
    }

    /// "cannot set field 'x' on int": a value without fields. `.smooth` (or a typo of it)
    /// there gets the smooth-change hints: `score.smooth = 5, 1` on a plain variable and
    /// `o.x.smoth = 5, 1` (`docs/engine-api.md` §8).
    fn plain_field_error(&self, object: Value, name: &str) -> String {
        let message = t!(LangFieldCannotSet, name = name, ty = self.type_name(object));
        if name == "smooth" {
            let mut hints = vec![format!("note: {}", t!(LangSmoothPlainNote))];
            hints.extend(crate::docs::smooth_hints());
            hints.push(format!("note: {}", t!(LangSmoothClassNote)));
            hints.truncate(crate::docs::MAX_HINT_LINES);
            return join_hints(message, &hints);
        }
        let close = crate::resolver::edit_distance(name, "smooth")
            <= crate::resolver::max_suggestion_distance(name);
        if close {
            return join_hints(
                t!(
                    LangFieldCannotSetDidYouMean,
                    name = name,
                    ty = self.type_name(object)
                ),
                &crate::docs::smooth_hints(),
            );
        }
        message
    }

    /// Stores a field of an instance, checking its lock (§21.5).
    fn set_instance_field(
        &mut self,
        instance: GcRef,
        class: GcRef,
        name: Value,
        value: Value,
    ) -> Result<(), String> {
        let c = self
            .heap
            .class(class)
            .ok_or_else(|| "internal error: instance without a class".to_owned())?;
        let slot = name.as_obj().and_then(|n| c.field_index.get(&n).copied());
        let Some(slot) = slot else {
            let sym = name.as_obj();
            let kind = if sym.is_some_and(|n| c.methods.contains_key(&n)) {
                "method"
            } else if sym.is_some_and(|n| c.constants.contains_key(&n)) {
                "constant"
            } else {
                return Err(self.missing_member(class, name, "field", true));
            };
            return Err(t!(
                LangAssignMember,
                kind = member_word(kind),
                name = self.as_str(name).unwrap_or("?"),
                target = c.name.as_str()
            ));
        };
        let value = match &c.fields[usize::from(slot)].lock {
            Some(lock) => self.check_lock(value, lock, c.module).map_err(|found| {
                lock_error(&found, self.as_str(name).unwrap_or("?"), lock.name())
            })?,
            None => value,
        };
        if let Some(inst) = self.heap.instance_mut(instance) {
            if let Some(field) = inst.fields.get_mut(usize::from(slot)) {
                *field = value;
            }
        }
        Ok(())
    }

    /// `receiver.name(args)`.
    #[inline(never)]
    fn invoke(
        &mut self,
        host: &mut H,
        module: GcRef,
        k: u32,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let name = self.constant(module, k)?;
        self.invoke_symbol(host, name, argc)
    }

    /// Calls method `name` (an interned string) of the receiver below the `argc` arguments:
    /// a class member (script or engine), a member of an engine object or a module, or a
    /// built-in method.
    fn invoke_symbol(
        &mut self,
        host: &mut H,
        name: Value,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let base = self.fiber.stack.len() - argc - 1;
        let receiver = self.fiber.stack[base];
        if let Some(r) = receiver.as_obj() {
            let lookup = match self.heap.get(r) {
                Object::Instance(_) => Some(self.lookup_instance(r, name)),
                Object::Host(h) => Some(self.lookup_class_member(h.class, name)),
                _ => None,
            };
            match lookup {
                Some(Lookup::Method(method)) => {
                    return self.call_method_value(host, method, base, argc);
                }
                // A field (or constant) holding a function is called without `self`.
                Some(Lookup::Field(f) | Lookup::Constant(f)) => {
                    self.fiber.stack[base] = f;
                    return self.call_value(host, argc);
                }
                Some(Lookup::Missing) => {
                    // A property or dynamic member of an engine object holding a callable.
                    let found = match self.native_ref(receiver) {
                        Some(target) => self.native_get(host, target, name)?,
                        None => None,
                    };
                    if let Some(f) = found {
                        self.fiber.stack[base] = f;
                        return self.call_value(host, argc);
                    }
                    let class = match self.heap.get(r) {
                        Object::Instance(i) => i.class,
                        Object::Host(h) => h.class,
                        _ => return Err("internal error: bad receiver".to_owned().into()),
                    };
                    return Err(self.missing_member(class, name, "method", false).into());
                }
                None => {}
            }
            match self.heap.get(r) {
                Object::Class(_) => {
                    let f = self.class_constant(r, name)?;
                    self.fiber.stack[base] = f;
                    return self.call_value(host, argc);
                }
                Object::Module(_) => {
                    let f = self.module_export(r, name)?;
                    self.fiber.stack[base] = f;
                    return self.call_value(host, argc);
                }
                _ => {}
            }
        }
        if let Some(owner) = self.method_owner(receiver) {
            if let Some(method) = self.find_method(owner, name) {
                return self.call_native(host, method, base, argc);
            }
            let name_text = self.as_str(name).unwrap_or("?");
            return Err(self.missing_builtin_method(owner, name_text).into());
        }
        let is_module = matches!(
            receiver.as_obj().map(|r| self.heap.get(r)),
            Some(Object::BuiltinModule(_))
        );
        if !is_module {
            let name_text = self.as_str(name).unwrap_or("?").to_owned();
            return Err(self.method_not_found(host, receiver, &name_text));
        }
        // Borrowed, not copied: every `math.sin(a)` call runs here.
        let member = self.module_member(receiver, self.as_str(name).unwrap_or("?"))?;
        self.fiber.stack[base] = member;
        self.call_value(host, argc)
    }

    /// The error for a method call on a value that has no such method. Out of line: the
    /// call path is on the Rust stack once per native re-entry level (§25).
    #[cold]
    #[inline(never)]
    fn method_not_found(&mut self, host: &mut H, receiver: Value, name_text: &str) -> Raise {
        let e = t!(
            LangMemberMissing,
            class = self.type_name(receiver),
            what = member_what("method"),
            name = name_text
        );
        if receiver.is_nil() {
            // `find.object("Nope").move(1, 2)`: why is it nil?
            let noted = self.nil_member.take();
            if let Some(why) = self.nil_hint(host, noted) {
                return why.into();
            }
        }
        e.into()
    }

    /// `GetHostName(k)`: the value of a known host name, from the host (engine-api.md §2).
    #[inline(never)]
    fn get_host_name(&mut self, host: &mut H, module: GcRef, k: u32) -> Result<(), Raise> {
        let name = self.constant(module, k)?;
        let Some(hook) = self.host_name_hook else {
            let text = self.as_str(name).unwrap_or("?");
            return Err(t!(LangUnknownName, name = text).into());
        };
        let v = hook(self, host, name)?;
        self.push(v);
        Ok(())
    }

    /// `GetIndex`: pops the index and the object, pushes `object[index]`. Both stay on the
    /// stack while an index hook runs.
    #[inline(never)]
    fn get_index_instr(&mut self, host: &mut H) -> Result<(), Raise> {
        let len = self.fiber.stack.len();
        let (object, index) = (self.fiber.stack[len - 2], self.fiber.stack[len - 1]);
        let v = match self.native_ref(object).filter(|_| self.is_host(object)) {
            Some(target) => self.host_get_index(host, target, index)?,
            None => self.get_index(object, index)?,
        };
        self.fiber.stack.truncate(len - 2);
        self.push(v);
        Ok(())
    }

    /// `SetIndex`: pops the index, the object and the value below them.
    #[inline(never)]
    fn set_index_instr(&mut self, host: &mut H) -> Result<(), Raise> {
        let len = self.fiber.stack.len();
        let (value, object, index) = (
            self.fiber.stack[len - 3],
            self.fiber.stack[len - 2],
            self.fiber.stack[len - 1],
        );
        match self.native_ref(object).filter(|_| self.is_host(object)) {
            Some(target) => self.host_set_index(host, target, index, value)?,
            None => self.set_index(object, index, value)?,
        }
        self.fiber.stack.truncate(len - 3);
        Ok(())
    }

    fn is_host(&self, v: Value) -> bool {
        v.as_obj().is_some_and(|r| self.heap.host(r).is_some())
    }

    /// A character of a string (fast for ASCII).
    fn char_value(&mut self, c: char) -> Value {
        if c.is_ascii() {
            return Value::Obj(self.ascii_chars[c as usize]);
        }
        self.alloc_string(c.to_string())
    }

    #[inline(never)]
    fn get_index(&mut self, object: Value, index: Value) -> Result<Value, String> {
        let Some(r) = object.as_obj() else {
            return Err(format!("cannot index {}", self.type_name(object)));
        };
        match self.heap.get(r) {
            Object::List(items) => {
                let i = sequence_index(&self.heap, "list", index, items.len())?;
                Ok(items[i])
            }
            Object::String(s) => {
                let count = s.char_count() as usize;
                let i = sequence_index(&self.heap, "string", index, count)?;
                let c = s.char_at(i).unwrap_or('\0');
                Ok(self.char_value(c))
            }
            Object::Map(m) => {
                let found = self.heap.lookup_key(index).and_then(|k| m.get(k));
                found.ok_or_else(|| format!("map has no key {}", self.repr(index)))
            }
            _ => Err(format!("cannot index {}", self.type_name(object))),
        }
    }

    #[inline(never)]
    fn set_index(&mut self, object: Value, index: Value, value: Value) -> Result<(), String> {
        let Some(r) = object.as_obj() else {
            return Err(t!(LangIndexCannotAssignType, ty = self.type_name(object)));
        };
        match self.heap.get(r) {
            Object::List(items) => {
                let i = sequence_index(&self.heap, "list", index, items.len())?;
                if let Some(items) = self.heap.list_mut(r) {
                    items[i] = value;
                }
                Ok(())
            }
            Object::Map(_) => {
                let (key, key_value) = self.heap.insert_key(index)?;
                let Some(m) = self.heap.map_mut(r) else {
                    return Ok(());
                };
                let before = m.byte_size();
                m.insert(key, key_value, value)?;
                let grown = m.byte_size().saturating_sub(before);
                self.heap.note_growth(grown);
                Ok(())
            }
            Object::String(_) => Err(t!(LangIndexStringImmutable)),
            _ => Err(t!(LangIndexCannotAssignType, ty = self.type_name(object))),
        }
    }

    /// A value as it appears inside a list or map (strings quoted).
    pub(crate) fn repr(&self, v: Value) -> String {
        let mut out = String::new();
        self.write_value(&mut out, v, true, &mut Vec::new());
        out
    }

    // ---- containers and iteration -----------------------------------------------------------

    #[inline(never)]
    fn new_map(&mut self, n: u32) -> Result<(), String> {
        let pairs = usize::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| self.fiber.stack.len().checked_sub(n))
            .ok_or_else(|| "internal error: stack underflow".to_owned())?;
        let mut map = MapObj::new();
        let mut i = pairs;
        while i < self.fiber.stack.len() {
            let (k, v) = (self.fiber.stack[i], self.fiber.stack[i + 1]);
            let (key, key_value) = self.heap.insert_key(k)?;
            map.insert(key, key_value, v)?;
            i += 2;
        }
        self.fiber.stack.truncate(pairs);
        let r = self.heap.alloc(Object::Map(map));
        self.push(Value::Obj(r));
        Ok(())
    }

    /// f-strings: `str()` of every part (calling `toString()` where defined).
    #[inline(never)]
    fn build_string(&mut self, host: &mut H, n: u32) -> Result<(), Raise> {
        let start = self.items_start(n)?;
        let end = self.fiber.stack.len();
        let mut text = String::new();
        for i in start..end {
            // The parts stay on the stack (rooted) while `toString()` runs.
            let v = self.fiber.stack[i];
            if self.to_string_method(v).is_some() || self.native_ref(v).is_some() {
                let s = self.str_value(host, v)?;
                text.push_str(&s);
            } else {
                self.write_value(&mut text, v, false, &mut Vec::new());
            }
            if text.len() > MAX_STRING_BYTES {
                return Err(t!(LangOpStringTooLong).into());
            }
        }
        self.fiber.stack.truncate(start);
        let s = self.new_string(text)?;
        self.push(s);
        Ok(())
    }

    #[inline(never)]
    fn iter_init(&mut self, vars: u8) -> Result<(), String> {
        let iterable = self.pop();
        let state = match iterable.as_obj().map(|r| (r, self.heap.get(r))) {
            Some((r, Object::List(_))) => IterState::List { list: r, index: 0 },
            Some((r, Object::Map(m))) => IterState::Map {
                map: r,
                pos: 0,
                version: m.version(),
            },
            Some((_, Object::Range(range))) => IterState::Range {
                next: range.start,
                stop: range.stop,
                step: range.step,
                index: 0,
            },
            Some((r, Object::String(_))) => IterState::Str {
                string: r,
                byte: 0,
                index: 0,
            },
            _ => {
                let message = t!(LangIterCannot, ty = self.type_name(iterable));
                if self.type_name(iterable) != "func" {
                    return Err(message);
                }
                // `for i in range do`, `for k in m.keys do`.
                return Err(join_hints(
                    message,
                    &[
                        format!("note: {}", t!(LangIterFunctionNote)),
                        "example: for i in range(10) do print(i) end".to_owned(),
                    ],
                ));
            }
        };
        let r = self.heap.alloc(Object::Iterator(IterObj {
            state,
            pairs: vars == 2,
        }));
        self.push(Value::Obj(r));
        Ok(())
    }

    /// Advances the iterator in stack slot `at`; pushes the loop values and returns true,
    /// or returns false when the loop is done.
    #[inline(never)]
    fn iter_next(&mut self, at: usize) -> Result<bool, String> {
        let it_ref = self.fiber.stack[at]
            .as_obj()
            .ok_or_else(|| "internal error: no iterator".to_owned())?;
        let Object::Iterator(it) = self.heap.get(it_ref) else {
            return Err("internal error: no iterator".to_owned());
        };
        let IterObj { mut state, pairs } = *it;
        let (first, second) = match &mut state {
            IterState::List { list, index } => {
                let Some(&v) = self.heap.list(*list).and_then(|items| items.get(*index)) else {
                    return Ok(false);
                };
                // A list index always fits in an i64 (lists are limited to u32::MAX items).
                let i = Value::Int(*index as i64);
                *index += 1;
                (i, v)
            }
            IterState::Map { map, pos, version } => {
                let m = self
                    .heap
                    .map(*map)
                    .ok_or_else(|| "internal error: no map".to_owned())?;
                if m.version() != *version {
                    return Err(t!(LangIterMapChanged));
                }
                loop {
                    match m.entry_at(*pos) {
                        None => return Ok(false),
                        Some(None) => *pos += 1,
                        Some(Some((k, v))) => {
                            *pos += 1;
                            break (k, v);
                        }
                    }
                }
            }
            IterState::Range {
                next,
                stop,
                step,
                index,
            } => {
                let more = if *step > 0 {
                    *next < *stop
                } else {
                    *next > *stop
                };
                if !more {
                    return Ok(false);
                }
                let v = Value::Int(*next);
                // On overflow the range is past its end anyway.
                *next = next.checked_add(*step).unwrap_or(*stop);
                let i = Value::Int(*index);
                *index += 1;
                (i, v)
            }
            IterState::Str {
                string,
                byte,
                index,
            } => {
                let c = self
                    .heap
                    .as_string(Value::Obj(*string))
                    .and_then(|s| s.as_str().get(*byte..))
                    .and_then(|rest| rest.chars().next());
                let Some(c) = c else {
                    return Ok(false);
                };
                *byte += c.len_utf8();
                let i = Value::Int(*index);
                *index += 1;
                (i, self.char_value(c))
            }
        };
        if let Object::Iterator(it) = self.heap.get_mut(it_ref) {
            it.state = state;
        }
        let is_map = matches!(state, IterState::Map { .. });
        if pairs {
            self.push(first);
            self.push(second);
        } else if is_map {
            // One variable over a map gives the keys.
            self.push(first);
        } else {
            self.push(second);
        }
        Ok(true)
    }
}

/// `5 s` or `250 ms`, for the timeout message.
/// Marks what a fiber keeps alive: its stack (which holds the values of active `try`
/// handlers' frames; the handlers themselves hold only positions), its frames and its open
/// upvalues.
fn mark_fiber(heap: &mut Heap, fiber: &Fiber) {
    for &v in &fiber.stack {
        heap.mark_value(v);
    }
    for frame in &fiber.frames {
        heap.mark_ref(frame.closure);
        heap.mark_ref(frame.module);
    }
    for &u in &fiber.open_upvalues {
        heap.mark_ref(u);
    }
}

fn describe_duration(d: Duration) -> String {
    if d.subsec_nanos() == 0 {
        t!(LangDurationSeconds, value = d.as_secs())
    } else {
        t!(
            LangDurationMillis,
            value = d.as_millis().min(u128::from(u64::MAX)) as u64
        )
    }
}

/// Converts a script index into a position in a sequence of `len` items; negative indices
/// count from the end.
pub(crate) fn sequence_index(
    heap: &Heap,
    what: &str,
    index: Value,
    len: usize,
) -> Result<usize, String> {
    let Value::Int(i) = index else {
        return Err(t!(
            LangIndexNotInt,
            what = what,
            ty = ops::type_name(heap, index)
        ));
    };
    // Lengths are below 2^32, so they fit in an i64 on every target.
    let n = len as i64;
    let pos = if i < 0 { i.checked_add(n) } else { Some(i) };
    match pos {
        Some(p) if (0..n).contains(&p) => Ok(p as usize),
        _ => Err(t!(LangIndexOutOfRange, what = what, index = i, len = len)),
    }
}

#[cold]
#[inline(never)]
fn cannot_wait_here() -> String {
    t!(LangFiberCannotWaitHere)
}

/// How a missing member is suggested in the error: nothing, the closest name, or the advice
/// of a documented mistake.
pub(crate) enum Suggest {
    Nothing,
    DidYouMean(String),
    Summary(String),
}

impl Suggest {
    fn from_close(close: &[&str]) -> Self {
        close
            .first()
            .map_or(Suggest::Nothing, |s| Suggest::DidYouMean((*s).to_owned()))
    }
}

/// The kind of a missing member in the process language (`what` is one of the English
/// identifiers used by the callers).
fn member_what(what: &str) -> String {
    match what {
        "field or method" => t!(LangMemberWhatFieldOrMethod),
        "property or method" => t!(LangMemberWhatPropertyOrMethod),
        "property" => t!(LangMemberWhatProperty),
        "method" => t!(LangMemberWhatMethod),
        "field" => t!(LangMemberWhatField),
        other => other.to_owned(),
    }
}

/// Writes a string in double quotes with escapes, as it appears inside lists and maps.
/// Appends `s`, but only up to just past `cap` bytes in all (see [`Vm::write_capped`]).
fn push_capped(out: &mut String, s: &str, cap: usize) {
    let room = (cap + 1).saturating_sub(out.len());
    if s.len() <= room {
        return out.push_str(s);
    }
    // Cut on a char boundary at or after `room`, so the text ends up longer than `cap`.
    let mut end = room;
    while !s.is_char_boundary(end) {
        end += 1;
    }
    out.push_str(&s[..end]);
}

fn write_quoted(out: &mut String, s: &str, cap: usize) {
    out.push('"');
    for c in s.chars() {
        if out.len() > cap {
            return;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A seed for the random generator when the host gives none.
fn clock_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64)
}

/// `usage: f(a, b = ...)` for a script function.
#[inline(never)]
fn script_usage(proto: &crate::bytecode::FunctionProto) -> String {
    let arity = usize::from(proto.arity);
    let required = usize::from(proto.required);
    let params: Vec<String> = proto
        .local_names
        .iter()
        .skip(1)
        .take(arity)
        .enumerate()
        .map(|(i, p)| {
            if i < required {
                p.clone()
            } else {
                format!("{p} = ...")
            }
        })
        .collect();
    format!("usage: {}({})", proto.name, params.join(", "))
}

/// Checks an argument count against a function's parameters.
pub(crate) fn check_arity(
    name: &str,
    argc: usize,
    min: usize,
    max: Option<usize>,
) -> Result<(), String> {
    let ok = argc >= min && max.is_none_or(|max| argc <= max);
    if ok {
        return Ok(());
    }
    let expected = match max {
        Some(max) if max == min => t!(LangCallArgsExact, count = min),
        Some(max) => t!(LangCallArgsRange, min = min, max = max),
        None => t!(LangCallArgsAtLeast, min = min),
    };
    Err(t!(
        LangCallWrongCount,
        name = name,
        expected = expected,
        given = argc
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::BufferSink;

    fn vm() -> (Vm<()>, BufferSink) {
        let mut vm = Vm::new(VmConfig::default());
        let out = BufferSink::new();
        vm.set_output(Box::new(out.clone()));
        (vm, out)
    }

    /// No backward jump and no call, only big allocations: the timeout must still fire.
    #[test]
    fn timeout_stops_straight_line_code_that_allocates() {
        let mut vm: Vm<()> = Vm::new(VmConfig {
            script_timeout: Some(Duration::from_millis(100)),
            ..VmConfig::default()
        });
        vm.set_output(Box::new(BufferSink::new()));
        let src = format!("s = \"x\" * 4000000\n{}", "t = s + \"a\"\n".repeat(20_000));
        let started = Instant::now();
        match vm.run_source(&mut (), "m", &src) {
            Err(MurkaError::Runtime(e)) => {
                assert!(e.message.starts_with("script timeout"), "{}", e.message)
            }
            other => panic!("expected a timeout, got {other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    /// One allocation per round but megabytes of pushed items or map keys: the growth must
    /// schedule collections, or the garbage piles up without bound.
    #[test]
    fn growing_containers_schedule_collections() {
        for (name, body) in [
            (
                "list.push",
                "var l = []\n for i in range(100000) do l.push(i) end",
            ),
            (
                "list.insert",
                "var l = []\n for i in range(100000) do l.insert(i, i) end",
            ),
            (
                "map.set",
                "var m = {}\n for i in range(30000) do m.set(i, i) end",
            ),
            (
                "m[k] = v",
                "var m = {}\n for i in range(30000) do m[i] = i end",
            ),
        ] {
            let (mut vm, _) = vm();
            let src = format!("for j in range(20) do\n {body}\nend");
            vm.run_source(&mut (), "m", &src).unwrap();
            let stats = vm.heap_stats();
            assert!(stats.collections > 0, "{name}: {stats:?}");
        }
    }

    /// `a = [a, a]` 64 times would print 2^64 items: the text must stop past the cap.
    #[test]
    fn display_of_a_shared_tree_stops_at_the_cap() {
        let (mut vm, _) = vm();
        let m = vm
            .run_source(
                &mut (),
                "m",
                "a = [\"кот\"]\nfor i in range(64) do\n a = [a, a]\nend\nb = [\"x\" * 5000]",
            )
            .unwrap();
        for (name, quoted) in [("a", true), ("a", false), ("b", true)] {
            let v = vm.module_var(m, name).unwrap();
            let mut out = String::new();
            vm.write_capped(&mut out, v, quoted, &mut Vec::new(), 1000);
            assert!(
                out.len() > 1000 && out.len() < 1100,
                "{name}: {}",
                out.len()
            );
        }
        let s = vm.alloc_string("ыыы");
        let mut out = String::new();
        vm.write_capped(&mut out, s, false, &mut Vec::new(), 2);
        assert_eq!(out, "ыы");
        let mut out = String::new();
        vm.write_capped(&mut out, s, false, &mut Vec::new(), 10);
        assert_eq!(out, "ыыы");
    }

    #[test]
    fn runs_a_module_and_prints() {
        let (mut vm, out) = vm();
        vm.run_source(&mut (), "m.murka", "x = 40\nprint(x + 2, \"ok\")")
            .unwrap();
        assert_eq!(out.contents(), "42 ok\n");
    }

    #[test]
    fn host_can_call_script_functions_and_read_module_vars() {
        let (mut vm, _) = vm();
        let m = vm
            .run_source(
                &mut (),
                "m",
                "func add(a, b = 10)\n return a + b\nend\nk = 7",
            )
            .unwrap();
        let add = vm.module_var(m, "add").unwrap();
        let r = vm.call(&mut (), add, &[Value::Int(1)]).unwrap();
        assert!(matches!(r, Value::Int(11)));
        assert!(matches!(vm.module_var(m, "k"), Some(Value::Int(7))));
        let err = vm.call(&mut (), add, &[]).unwrap_err();
        assert_eq!(err.message, "add() takes 1 to 2 arguments but 0 were given");
        assert!(vm.call(&mut (), Value::Int(1), &[]).is_err());
        // The VM is still usable after errors.
        let r = vm
            .call(&mut (), add, &[Value::Int(1), Value::Int(2)])
            .unwrap();
        assert!(matches!(r, Value::Int(3)));
    }

    #[test]
    fn runtime_error_has_trace_and_unwinds() {
        let (mut vm, _) = vm();
        let err = vm
            .run_source(
                &mut (),
                "e.murka",
                "func f(x)\n  return x + \"a\"\nend\nf(1)",
            )
            .unwrap_err();
        let MurkaError::Runtime(err) = err else {
            panic!("{err:?}")
        };
        assert_eq!(err.message, "cannot add int and string");
        let lines: Vec<(String, u32)> = err
            .trace
            .iter()
            .map(|t| (t.function.clone(), t.loc.line))
            .collect();
        assert_eq!(lines, vec![("f".into(), 2), ("<module>".into(), 4)]);
        assert_eq!(err.trace[0].loc.col, 10);
        assert!(vm.fiber.stack.is_empty() && vm.fiber.frames.is_empty());
        let text = err.render(vm.sources());
        assert!(text.starts_with("e.murka:2:10: runtime error: cannot add int and string\n"));
    }

    #[test]
    fn natives_and_roots() {
        fn twice(_: &mut Vm<u32>, host: &mut u32, args: &[Value]) -> Result<Value, RuntimeError> {
            *host += 1;
            match args[0] {
                Value::Int(i) => Ok(Value::Int(i * 2)),
                _ => Err(RuntimeError::new("twice() expects an int")),
            }
        }
        let mut vm: Vm<u32> = Vm::new(VmConfig::default());
        vm.set_output(Box::new(BufferSink::new()));
        vm.register_native("twice", 1, Some(1), twice);
        let mut calls = 0u32;
        let m = vm.run_source(&mut calls, "n", "r = twice(21)").unwrap();
        assert_eq!(calls, 1);
        assert!(matches!(vm.module_var(m, "r"), Some(Value::Int(42))));

        let s = vm.alloc_string("kept");
        let h = vm.root(s);
        vm.collect_garbage();
        assert_eq!(vm.as_str(vm.rooted(&h)), Some("kept"));
        vm.unroot(h);
        let before = vm.heap_stats().live_objects;
        vm.collect_garbage();
        assert_eq!(vm.heap_stats().live_objects, before - 1);
    }

    #[test]
    fn modules_are_cached_by_path() {
        let (mut vm, out) = vm();
        let mut loader = crate::io::MemoryLoader::new();
        loader.insert("a.murka", "print(\"loaded\")");
        vm.set_loader(Box::new(loader));
        let m1 = vm.load_module(&mut (), "a.murka").unwrap();
        let m2 = vm.load_module(&mut (), "a.murka").unwrap();
        assert!(vm.values_equal(m1, m2));
        assert_eq!(out.contents(), "loaded\n");
        assert!(matches!(
            vm.load_module(&mut (), "missing.murka"),
            Err(MurkaError::Load { .. })
        ));
    }

    #[test]
    fn source_size_limit() {
        let mut vm: Vm<()> = Vm::new(VmConfig {
            max_source_bytes: 4,
            ..VmConfig::default()
        });
        assert!(matches!(
            vm.run_source(&mut (), "big", "x = 12345"),
            Err(MurkaError::Load { .. })
        ));
    }

    #[test]
    fn arity_messages() {
        assert_eq!(
            check_arity("f", 3, 2, Some(2)).unwrap_err(),
            "f() takes 2 arguments but 3 were given"
        );
        assert_eq!(
            check_arity("g", 0, 1, Some(1)).unwrap_err(),
            "g() takes 1 argument but 0 were given"
        );
        assert_eq!(
            check_arity("h", 1, 2, None).unwrap_err(),
            "h() takes at least 2 arguments but 1 was given"
        );
        assert!(check_arity("p", 5, 0, None).is_ok());
    }

    #[test]
    fn input_without_a_source_returns_nil_and_flushes_the_prompt() {
        #[derive(Clone, Default)]
        struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
        impl OutputSink for Recorder {
            fn write(&mut self, text: &str) {
                self.0.borrow_mut().push(text.to_owned());
            }
            fn flush(&mut self) {
                self.0.borrow_mut().push("<flush>".to_owned());
            }
        }
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        let rec = Recorder::default();
        vm.set_output(Box::new(rec.clone()));
        vm.run_source(&mut (), "i", "x = input(\"? \")\nprint(x)")
            .unwrap();
        assert_eq!(*rec.0.borrow(), vec!["? ", "<flush>", "nil\n"]);

        vm.set_input(Box::new(crate::io::LineInput::new(["typed\r\n"])));
        let m = vm.run_source(&mut (), "j", "y = input()").unwrap();
        let y = vm.module_var(m, "y").unwrap();
        assert_eq!(vm.as_str(y), Some("typed"));
    }

    #[test]
    fn closures_outlive_a_failed_call() {
        let (mut vm, _) = vm();
        let src = "saved = []\nfunc f()\n  secret = \"kept\"\n  saved.push(func() return secret end)\n  \
                   return 1 + nil\nend";
        let m = vm.run_source(&mut (), "c", src).unwrap();
        let f = vm.module_var(m, "f").unwrap();
        assert!(vm.call(&mut (), f, &[]).is_err());
        assert!(
            vm.fiber.open_upvalues.is_empty(),
            "unwinding closes upvalues"
        );
        vm.collect_garbage();
        let saved = vm.module_var(m, "saved").unwrap();
        let closure = vm.list_items(saved).unwrap()[0];
        let r = vm.call(&mut (), closure, &[]).unwrap();
        assert_eq!(vm.as_str(r), Some("kept"));
    }

    #[test]
    fn native_errors_from_nested_calls_keep_their_trace() {
        fn apply(vm: &mut Vm<()>, host: &mut (), args: &[Value]) -> Result<Value, RuntimeError> {
            Ok(vm.call(host, args[0], &[])?)
        }
        let (mut vm, _) = vm();
        vm.register_native("apply", 1, Some(1), apply);
        let err = vm
            .run_source(
                &mut (),
                "t",
                "func bad()\n  return nil + 1\nend\napply(bad)",
            )
            .unwrap_err();
        let MurkaError::Runtime(err) = err else {
            panic!("{err:?}")
        };
        let lines: Vec<(String, u32)> = err
            .trace
            .iter()
            .map(|t| (t.function.clone(), t.loc.line))
            .collect();
        assert_eq!(lines, vec![("bad".into(), 2), ("<module>".into(), 4)]);
        assert!(vm.fiber.stack.is_empty() && vm.fiber.handlers.is_empty());
    }

    #[test]
    fn configured_random_seed_is_deterministic() {
        let sample = || {
            let mut vm: Vm<()> = Vm::new(VmConfig {
                random_seed: Some(99),
                ..VmConfig::default()
            });
            let out = BufferSink::new();
            vm.set_output(Box::new(out.clone()));
            vm.run_source(
                &mut (),
                "r",
                "print(random.int(0, 1000000), random.float())",
            )
            .unwrap();
            out.contents()
        };
        assert_eq!(sample(), sample());
    }

    #[test]
    fn runtime_map_keys_are_collected() {
        let (mut vm, _) = vm();
        let src = "m = {}\nfor i in range(1000) do m[f\"key{i}\"] = i end\nm.clear()";
        vm.run_source(&mut (), "k", src).unwrap();
        vm.collect_garbage();
        let after_clear = vm.heap_stats().live_objects;
        // A thousand interned keys would still be alive if the intern table were strong.
        let (mut fresh, _) = self::vm();
        fresh.run_source(&mut (), "k", "m = {}").unwrap();
        fresh.collect_garbage();
        assert!(
            after_clear < fresh.heap_stats().live_objects + 50,
            "{after_clear} live objects"
        );
    }

    #[test]
    fn core_error_class_has_the_expected_layout() {
        let (vm, _) = vm();
        let error = vm.error_class.unwrap();
        let class = vm.heap.class(error).unwrap();
        let fields: Vec<&str> = class
            .fields
            .iter()
            .map(|f| vm.as_str(Value::Obj(f.name)).unwrap())
            .collect();
        assert_eq!(fields[ERROR_MESSAGE], "message");
        assert_eq!(fields[ERROR_VALUE], "value");
        assert_eq!(fields[ERROR_TRACE], "trace");
        assert_eq!(fields.len(), 3);
        assert!(class.methods.contains_key(&vm.sym_init));
        assert!(class.methods.contains_key(&vm.sym_to_string));
        assert!(vm.compile_env().is_prelude_class("Error"));
    }

    #[test]
    fn script_errors_carry_their_error_object() {
        let (mut vm, _) = vm();
        let err = vm.run_source(&mut (), "e.murka", "x = [1][2]").unwrap_err();
        let MurkaError::Runtime(err) = err else {
            panic!("{err:?}")
        };
        assert!(err.catchable);
        assert_eq!(vm.type_name(err.error_value), "Error");
        assert_eq!(vm.error_message(err.error_value), err.message);
        // Passing it through a native keeps the object.
        let back = Raise::from(RuntimeError::from(err.clone()));
        assert!(matches!(back, Raise::Value(v) if vm.values_equal(v, err.error_value)));
    }
}
