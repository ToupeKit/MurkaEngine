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

use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::{Constant, FunctionProto, Instr};
use crate::compiler::compile;
use crate::diagnostic::{MurkaError, ScriptError, TraceEntry};
use crate::heap::{
    BoundMethod, BuiltinModule, Closure, GcConfig, Heap, HeapStats, IterObj, IterState, ModuleObj,
    NativeId, Object, Upvalue,
};
use crate::io::{InputSource, OutputSink, SourceLoader, StdoutSink};
use crate::map::MapObj;
use crate::ops::{self, ArithOp, CompareOp, MAX_STRING_BYTES};
use crate::parser::parse;
use crate::resolver::CompileEnv;
use crate::source::SourceMap;
use crate::value::{GcRef, Value, format_float};

/// An error raised by a native function. The VM adds the location and trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub message: String,
    /// Frames of a script call made by the native that failed (innermost first), so the
    /// final trace shows where the error really happened. Empty for the native's own errors.
    pub trace: Vec<TraceEntry>,
}

impl RuntimeError {
    pub fn new(message: impl Into<String>) -> Self {
        RuntimeError {
            message: message.into(),
            trace: Vec::new(),
        }
    }
}

/// Lets a native pass on the error of a [`Vm::call`] with `?`, keeping its trace.
impl From<ScriptError> for RuntimeError {
    fn from(e: ScriptError) -> Self {
        RuntimeError {
            message: e.message,
            trace: e.trace,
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
}

impl Default for VmConfig {
    fn default() -> Self {
        VmConfig {
            max_call_depth: 1000,
            max_native_depth: 200,
            max_source_bytes: 16 * 1024 * 1024,
            gc: GcConfig::default(),
            random_seed: None,
        }
    }
}

/// Keeps a value alive while the host holds it (§19, host roots).
#[derive(Debug, PartialEq, Eq)]
pub struct RootHandle(usize);

struct CallFrame {
    closure: GcRef,
    // Cached from the closure so the dispatch loop does not look them up per instruction.
    proto: Rc<FunctionProto>,
    module: GcRef,
    ip: usize,
    /// Stack index of slot 0 (the callee).
    base: usize,
    /// Number of arguments the caller passed (for default parameters).
    argc: usize,
}

/// One thread of script execution. v0.1 has exactly one; the struct exists so coroutines can
/// be added later (§21.4).
#[derive(Default)]
struct Fiber {
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
    /// Upvalues that still point at stack slots, sorted by slot (§21.2).
    open_upvalues: Vec<GcRef>,
}

/// What a call instruction started.
enum CallOutcome {
    /// A script frame was pushed; the dispatch loop continues in it.
    Frame,
    /// A native ran; its result is on the stack in place of the callee.
    Done,
}

pub struct Vm<H> {
    config: VmConfig,
    pub(crate) heap: Heap,
    fiber: Fiber,
    sources: SourceMap,
    natives: Vec<NativeEntry<H>>,
    prelude_names: Vec<String>,
    prelude_values: Vec<Value>,
    prelude_index: HashMap<String, u32>,
    /// Built-in methods by receiver type and interned name.
    methods: HashMap<(MethodOwner, GcRef), NativeId>,
    method_names: Vec<(MethodOwner, String)>,
    /// Values the VM itself keeps alive: method names (so the interned copies stay
    /// canonical) and the one-character ASCII strings.
    permanent: Vec<Value>,
    /// `ascii_chars[b]` is the string of the ASCII character `b` (fast string indexing).
    ascii_chars: Vec<GcRef>,
    /// Loaded modules by path; they are GC roots.
    modules: HashMap<String, GcRef>,
    roots: Vec<Option<Value>>,
    free_roots: Vec<usize>,
    loader: Option<Box<dyn SourceLoader>>,
    output: Box<dyn OutputSink>,
    input: Option<Box<dyn InputSource>>,
    /// Current nesting of [`Vm::call`].
    native_depth: usize,
    /// Trace of a nested script error passed on by a native, waiting to be prepended.
    pending_trace: Vec<TraceEntry>,
    /// State of the `random` module's generator (SplitMix64).
    pub(crate) rng_state: u64,
}

impl<H> Vm<H> {
    /// Creates a VM with the core library (`print`, `str`, `len`, `math`, ...) in the
    /// prelude.
    pub fn new(config: VmConfig) -> Self {
        let mut vm = Vm {
            config,
            heap: Heap::new(config.gc),
            fiber: Fiber::default(),
            sources: SourceMap::new(),
            natives: Vec::new(),
            prelude_names: Vec::new(),
            prelude_values: Vec::new(),
            prelude_index: HashMap::new(),
            methods: HashMap::new(),
            method_names: Vec::new(),
            permanent: Vec::new(),
            ascii_chars: Vec::new(),
            modules: HashMap::new(),
            roots: Vec::new(),
            free_roots: Vec::new(),
            loader: None,
            output: Box::new(StdoutSink),
            input: None,
            native_depth: 0,
            pending_trace: Vec::new(),
            rng_state: config.random_seed.unwrap_or_else(clock_seed),
        };
        for b in 0u8..128 {
            let s = vm.heap.intern(&char::from(b).to_string());
            vm.ascii_chars.push(s);
            vm.permanent.push(Value::Obj(s));
        }
        crate::stdlib::register_core(&mut vm);
        vm
    }

    pub fn set_loader(&mut self, loader: Box<dyn SourceLoader>) {
        self.loader = Some(loader);
    }

    pub fn set_output(&mut self, output: Box<dyn OutputSink>) {
        self.output = output;
    }

    /// Sets where `input()` reads lines. Without one, `input()` returns `nil`.
    pub fn set_input(&mut self, input: Box<dyn InputSource>) {
        self.input = Some(input);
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

    /// The prelude names, in the order the compiler must use.
    pub fn compile_env(&self) -> CompileEnv {
        CompileEnv::new(self.prelude_names.iter().cloned())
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

    /// Defines or replaces a prelude value.
    pub fn set_prelude(&mut self, name: &str, value: Value) {
        if let Some(&i) = self.prelude_index.get(name) {
            self.prelude_values[i as usize] = value;
            return;
        }
        let i = u32::try_from(self.prelude_names.len()).expect("too many prelude names");
        self.prelude_index.insert(name.to_owned(), i);
        self.prelude_names.push(name.to_owned());
        self.prelude_values.push(value);
    }

    // ---- values -----------------------------------------------------------------------------

    pub fn alloc_string(&mut self, text: impl Into<Box<str>>) -> Value {
        Value::Obj(self.heap.alloc_string(text))
    }

    /// A string value, or an error if it is longer than the string limit (§25).
    pub fn new_string(&mut self, text: String) -> Result<Value, RuntimeError> {
        if text.len() > MAX_STRING_BYTES {
            return Err(RuntimeError::new("string is too long"));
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

    pub fn type_name(&self, v: Value) -> &'static str {
        ops::type_name(&self.heap, v)
    }

    pub fn values_equal(&self, a: Value, b: Value) -> bool {
        ops::values_equal(&self.heap, a, b)
    }

    /// `str(v)`: the text form of a value. Strings inside lists and maps are quoted.
    pub fn display(&self, v: Value) -> String {
        let mut out = String::new();
        self.write_value(&mut out, v, false, &mut Vec::new());
        out
    }

    /// Writes `v`; `quoted` for strings inside containers. `open` holds the containers being
    /// written, to cut cycles (`[...]`) and very deep nesting (which would overflow the Rust
    /// stack).
    fn write_value(&self, out: &mut String, v: Value, quoted: bool, open: &mut Vec<GcRef>) {
        const MAX_DEPTH: usize = 64;
        let r = match v {
            Value::Nil => return out.push_str("nil"),
            Value::Bool(b) => return out.push_str(if b { "true" } else { "false" }),
            Value::Int(i) => return out.push_str(&i.to_string()),
            Value::Float(f) => return out.push_str(&format_float(f)),
            Value::Obj(r) => r,
        };
        match self.heap.get(r) {
            Object::String(s) if quoted => write_quoted(out, s.as_str()),
            Object::String(s) => out.push_str(s.as_str()),
            Object::List(items) => {
                if open.contains(&r) || open.len() >= MAX_DEPTH {
                    return out.push_str("[...]");
                }
                open.push(r);
                out.push('[');
                for (i, &item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_value(out, item, true, open);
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
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write_value(out, k, true, open);
                    out.push_str(": ");
                    self.write_value(out, val, true, open);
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
                out.push_str(&format!("<func {}>", self.native_name(b.method)))
            }
            Object::Module(m) => out.push_str(&format!("<module {}>", m.path)),
            Object::BuiltinModule(m) => out.push_str(&format!("<module {}>", m.name)),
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
        for &v in &self.fiber.stack {
            self.heap.mark_value(v);
        }
        for frame in &self.fiber.frames {
            self.heap.mark_ref(frame.closure);
            self.heap.mark_ref(frame.module);
        }
        for &u in &self.fiber.open_upvalues {
            self.heap.mark_ref(u);
        }
        for &m in self.modules.values() {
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
        self.heap.trace();
        self.heap.sweep();
    }

    // ---- loading and calling ----------------------------------------------------------------

    /// Loads, compiles and runs the module at `path` through the [`SourceLoader`] (once:
    /// later calls return the cached module object).
    pub fn load_module(&mut self, host: &mut H, path: &str) -> Result<Value, MurkaError> {
        if let Some(&m) = self.modules.get(path) {
            return Ok(Value::Obj(m));
        }
        let load_error = |message: String| MurkaError::Load {
            path: path.to_owned(),
            message,
        };
        let Some(loader) = self.loader.as_mut() else {
            return Err(load_error("no source loader is configured".to_owned()));
        };
        let text = loader.load(path).map_err(load_error)?;
        self.run_source(host, path, &text)
    }

    /// Compiles and runs `text` as a module named `name` (registered like a loaded module).
    pub fn run_source(
        &mut self,
        host: &mut H,
        name: &str,
        text: &str,
    ) -> Result<Value, MurkaError> {
        if text.len() > self.config.max_source_bytes {
            return Err(MurkaError::Load {
                path: name.to_owned(),
                message: format!(
                    "source file is too large ({} bytes; the limit is {})",
                    text.len(),
                    self.config.max_source_bytes
                ),
            });
        }
        let source = self.sources.add(name, text);
        let ast = parse(source, text).map_err(MurkaError::Compile)?;
        let proto = Rc::new(compile(&ast, &self.compile_env()).map_err(MurkaError::Compile)?);
        let constants = proto
            .constants
            .iter()
            .map(|c| match c {
                Constant::Int(i) => Value::Int(*i),
                Constant::Float(f) => Value::Float(*f),
                Constant::Str(s) => Value::Obj(self.heap.intern(s)),
            })
            .collect();
        let module = self.heap.alloc(Object::Module(ModuleObj {
            path: name.to_owned(),
            proto: proto.clone(),
            vars: vec![Value::Nil; proto.module_vars.len()],
            constants,
        }));
        // Registered before its code runs, so the module is rooted (and, later, so cyclic
        // imports see the partially initialized module, §13.4).
        self.modules.insert(name.to_owned(), module);
        let main = self.heap.alloc(Object::Closure(Closure {
            proto: proto.main.clone(),
            module,
            upvalues: Box::new([]),
        }));
        if let Err(error) = self.call(host, Value::Obj(main), &[]) {
            // A module whose top-level code failed is not cached as if it were loaded.
            self.modules.remove(name);
            return Err(error.into());
        }
        Ok(Value::Obj(module))
    }

    /// Calls a function value with arguments, from the host or from a native.
    ///
    /// A native that calls this must keep the values it still needs reachable: a collection
    /// may run during the call. Its own arguments stay reachable (they are on the stack).
    pub fn call(&mut self, host: &mut H, f: Value, args: &[Value]) -> Result<Value, ScriptError> {
        if self.native_depth >= self.config.max_native_depth {
            return Err(ScriptError {
                error_value: Value::Nil,
                message: format!(
                    "stack overflow (more than {} nested calls through native functions)",
                    self.config.max_native_depth
                ),
                trace: Vec::new(),
            });
        }
        self.native_depth += 1;
        let result = self.call_inner(host, f, args);
        self.native_depth -= 1;
        result
    }

    fn call_inner(&mut self, host: &mut H, f: Value, args: &[Value]) -> Result<Value, ScriptError> {
        let base = self.fiber.stack.len();
        let depth = self.fiber.frames.len();
        self.fiber.stack.push(f);
        self.fiber.stack.extend_from_slice(args);
        match self.call_value(host, args.len()) {
            Ok(CallOutcome::Done) => Ok(self.fiber.stack.pop().unwrap_or(Value::Nil)),
            Ok(CallOutcome::Frame) => self.run(host, depth),
            Err(message) => {
                self.truncate_stack(base);
                Err(ScriptError {
                    error_value: Value::Nil,
                    message,
                    trace: std::mem::take(&mut self.pending_trace),
                })
            }
        }
    }

    /// Calls the value below the top `argc` stack values.
    fn call_value(&mut self, host: &mut H, argc: usize) -> Result<CallOutcome, String> {
        let base = self.fiber.stack.len() - argc - 1;
        let callee = self.fiber.stack[base];
        let Value::Obj(r) = callee else {
            return Err(format!("cannot call {}", self.type_name(callee)));
        };
        match self.heap.get(r) {
            Object::Closure(c) => {
                let proto = c.proto.clone();
                let module = c.module;
                check_arity(
                    &proto.name,
                    argc,
                    proto.required.into(),
                    Some(proto.arity.into()),
                )?;
                if self.fiber.frames.len() >= self.config.max_call_depth {
                    return Err(format!(
                        "stack overflow (more than {} nested calls)",
                        self.config.max_call_depth
                    ));
                }
                // Missing parameters and all other locals start as nil (§4.1).
                let frame_size = base + usize::from(proto.local_count).max(argc + 1);
                self.fiber.stack.resize(frame_size, Value::Nil);
                self.fiber.frames.push(CallFrame {
                    closure: r,
                    proto,
                    module,
                    ip: 0,
                    base,
                    argc,
                });
                Ok(CallOutcome::Frame)
            }
            Object::Native(id) => {
                let id = *id;
                self.call_native(host, id, base, argc)
            }
            Object::BoundMethod(b) => {
                let BoundMethod { receiver, method } = *b;
                // The receiver takes the callee's slot: methods see it as `args[0]`.
                self.fiber.stack[base] = receiver;
                self.call_native(host, method, base, argc)
            }
            _ => Err(format!("cannot call {}", self.type_name(callee))),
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
    ) -> Result<CallOutcome, String> {
        let Some(entry) = self.natives.get(id.0 as usize) else {
            return Err("internal error: unknown native function".to_owned());
        };
        let func = entry.func;
        check_arity(
            &entry.name,
            argc,
            entry.min_args.into(),
            entry.max_args.map(usize::from),
        )?;
        let first = if entry.method { base } else { base + 1 };
        // The arguments stay on the stack (rooted) while the native runs.
        let args: Vec<Value> = self.fiber.stack[first..].to_vec();
        match func(self, host, &args) {
            Ok(result) => {
                self.fiber.stack.truncate(base);
                self.fiber.stack.push(result);
                Ok(CallOutcome::Done)
            }
            Err(e) => {
                self.pending_trace = e.trace;
                Err(e.message)
            }
        }
    }

    /// Builds the error for a failure in the current frame and unwinds to `entry_depth`.
    fn unwind_with_error(&mut self, message: String, entry_depth: usize) -> ScriptError {
        let mut trace = std::mem::take(&mut self.pending_trace);
        for frame in self.fiber.frames[entry_depth..].iter().rev() {
            let span = frame.proto.lines.span_at(frame.ip.saturating_sub(1) as u32);
            trace.push(TraceEntry {
                function: frame.proto.name.clone(),
                loc: span.loc(frame.proto.source),
                len: span.len_on_first_line(),
            });
        }
        if let Some(entry) = self.fiber.frames.get(entry_depth) {
            let base = entry.base;
            self.truncate_stack(base);
        }
        self.fiber.frames.truncate(entry_depth);
        ScriptError {
            error_value: Value::Nil,
            message,
            trace,
        }
    }

    /// Drops the stack above `len`, first closing the upvalues that point there.
    fn truncate_stack(&mut self, len: usize) {
        self.close_upvalues(len);
        self.fiber.stack.truncate(len);
    }

    /// Runs the dispatch loop until the frame at `entry_depth` returns.
    fn run(&mut self, host: &mut H, entry_depth: usize) -> Result<Value, ScriptError> {
        loop {
            // Safe point: every live value is on the stack, in a frame or in another root.
            if self.heap.gc_pending() {
                self.collect_garbage();
            }
            match self.step(host, entry_depth) {
                Ok(None) => {}
                Ok(Some(result)) => return Ok(result),
                Err(message) => return Err(self.unwind_with_error(message, entry_depth)),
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

    fn binary_arith(&mut self, op: ArithOp) -> Result<(), String> {
        let b = self.pop();
        let a = self.pop();
        let r = ops::arith(&mut self.heap, op, a, b)?;
        self.push(r);
        Ok(())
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
    fn step(&mut self, host: &mut H, entry_depth: usize) -> Result<Option<Value>, String> {
        let frame = self.current_frame_mut()?;
        let Some(&instr) = frame.proto.code.get(frame.ip) else {
            return Err("internal error: instruction pointer out of range".to_owned());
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
                let slot = self
                    .heap
                    .module_mut(module)
                    .and_then(|m| m.vars.get_mut(i as usize))
                    .ok_or_else(|| "internal error: bad module variable".to_owned())?;
                *slot = v;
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
                    Object::Upvalue(Upvalue::Open(at)) => self.fiber.stack[*at],
                    Object::Upvalue(Upvalue::Closed(v)) => *v,
                    _ => return Err("internal error: bad upvalue".to_owned()),
                };
                self.push(v);
            }
            Instr::SetUpvalue(i) => {
                let v = self.pop();
                let u = self.upvalue_ref(closure, i)?;
                match self.heap.get_mut(u) {
                    Object::Upvalue(Upvalue::Open(at)) => {
                        let at = *at;
                        self.fiber.stack[at] = v;
                    }
                    Object::Upvalue(Upvalue::Closed(slot)) => *slot = v,
                    _ => return Err("internal error: bad upvalue".to_owned()),
                }
            }
            Instr::CloseUpvalue(slot) => self.close_upvalue_at(base + usize::from(slot)),
            Instr::GetField(k) => self.get_field(module, k)?,
            Instr::SetField(k) => self.set_field(module, k)?,
            Instr::Invoke(k, n) => {
                self.invoke(host, module, k, usize::from(n))?;
            }
            Instr::GetIndex => {
                let index = self.pop();
                let object = self.pop();
                let v = self.get_index(object, index)?;
                self.push(v);
            }
            Instr::SetIndex => {
                let index = self.pop();
                let object = self.pop();
                let value = self.pop();
                self.set_index(object, index, value)?;
            }
            Instr::Add => self.binary_arith(ArithOp::Add)?,
            Instr::Sub => self.binary_arith(ArithOp::Sub)?,
            Instr::Mul => self.binary_arith(ArithOp::Mul)?,
            Instr::Div => self.binary_arith(ArithOp::Div)?,
            Instr::IDiv => self.binary_arith(ArithOp::IDiv)?,
            Instr::Mod => self.binary_arith(ArithOp::Mod)?,
            Instr::Pow => self.binary_arith(ArithOp::Pow)?,
            Instr::BitAnd => self.binary_arith(ArithOp::BitAnd)?,
            Instr::BitOr => self.binary_arith(ArithOp::BitOr)?,
            Instr::BitXor => self.binary_arith(ArithOp::BitXor)?,
            Instr::Shl => self.binary_arith(ArithOp::Shl)?,
            Instr::Shr => self.binary_arith(ArithOp::Shr)?,
            Instr::Neg => {
                let v = self.pop();
                let r = ops::negate(&self.heap, v)?;
                self.push(r);
            }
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
                let b = self.pop();
                let a = self.pop();
                let eq = ops::values_equal(&self.heap, a, b);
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
            Instr::Jump(offset) => self.jump(offset)?,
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
                self.call_value(host, usize::from(n))?;
            }
            Instr::Return | Instr::ReturnNil => {
                let result = if instr == Instr::Return {
                    self.pop()
                } else {
                    Value::Nil
                };
                let frame = self
                    .fiber
                    .frames
                    .pop()
                    .ok_or_else(|| "internal error: return without a frame".to_owned())?;
                self.truncate_stack(frame.base);
                if self.fiber.frames.len() <= entry_depth {
                    return Ok(Some(result));
                }
                self.push(result);
            }
            Instr::Closure(i) => self.make_closure(module, closure, base, i)?,
            Instr::NewList(n) => {
                let start = self.items_start(n)?;
                let items = self.fiber.stack.split_off(start);
                let list = self.new_list(items);
                self.push(list);
            }
            Instr::NewMap(n) => self.new_map(n)?,
            Instr::BuildString(n) => self.build_string(n)?,
            Instr::IterInit(vars) => self.iter_init(vars)?,
            Instr::IterNext(slot, exit) => {
                if !self.iter_next(base + usize::from(slot))? {
                    self.jump(exit)?;
                }
            }
        }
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
            Object::Upvalue(Upvalue::Open(at)) => *at,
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
        let u = self.heap.alloc(Object::Upvalue(Upvalue::Open(at)));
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

    /// Closes the open upvalue at exactly stack index `at` (a `for` variable).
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

    /// "... (did you mean 'x'?)" for a misspelled method name.
    fn method_suggestion(&self, owner: MethodOwner, name: &str) -> String {
        let candidates = self
            .method_names
            .iter()
            .filter(|(o, _)| *o == owner)
            .map(|(_, n)| n.as_str());
        match crate::resolver::suggest(name, candidates) {
            Some(s) => format!(" (did you mean '{s}'?)"),
            None => String::new(),
        }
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
        format!(
            "map has no field '{name}'; use {}[\"{name}\"]",
            self.receiver_name(module)
        )
    }

    #[inline(never)]
    fn get_field(&mut self, module: GcRef, k: u32) -> Result<(), String> {
        let name = self.constant(module, k)?;
        let object = self.pop();
        let name_text = self.as_str(name).unwrap_or("?").to_owned();
        if let Some(owner) = self.method_owner(object) {
            if let Some(method) = self.find_method(owner, name) {
                let r = self.heap.alloc(Object::BoundMethod(BoundMethod {
                    receiver: object,
                    method,
                }));
                self.push(Value::Obj(r));
                return Ok(());
            }
            if owner == MethodOwner::Map {
                return Err(self.map_field_error(module, &name_text));
            }
            return Err(format!(
                "{} has no method '{name_text}'{}",
                owner.name(),
                self.method_suggestion(owner, &name_text)
            ));
        }
        let v = self.module_member(object, &name_text)?;
        self.push(v);
        Ok(())
    }

    /// `module.name` for a built-in module, or the error for a value without fields.
    fn module_member(&self, object: Value, name: &str) -> Result<Value, String> {
        if let Some(Object::BuiltinModule(m)) = object.as_obj().map(|r| self.heap.get(r)) {
            return match m.members.get(name) {
                Some(&v) => Ok(v),
                None => {
                    let hint = crate::resolver::suggest(name, m.members.keys().map(String::as_str))
                        .map(|s| format!(" (did you mean '{s}'?)"))
                        .unwrap_or_default();
                    Err(format!("module '{}' has no member '{name}'{hint}", m.name))
                }
            };
        }
        Err(format!("{} has no field '{name}'", self.type_name(object)))
    }

    #[inline(never)]
    fn set_field(&mut self, module: GcRef, k: u32) -> Result<(), String> {
        let name = self.constant(module, k)?;
        let object = self.pop();
        let _value = self.pop();
        let name_text = self.as_str(name).unwrap_or("?").to_owned();
        Err(match object.as_obj().map(|r| self.heap.get(r)) {
            Some(Object::Map(_)) => self.map_field_error(module, &name_text),
            Some(Object::BuiltinModule(m)) => {
                format!(
                    "cannot assign to '{}.{name_text}': modules are read-only",
                    m.name
                )
            }
            _ => format!(
                "cannot set field '{name_text}' on {}",
                self.type_name(object)
            ),
        })
    }

    /// `receiver.name(args)`: a built-in method, or a member of a built-in module.
    #[inline(never)]
    fn invoke(
        &mut self,
        host: &mut H,
        module: GcRef,
        k: u32,
        argc: usize,
    ) -> Result<CallOutcome, String> {
        let name = self.constant(module, k)?;
        let base = self.fiber.stack.len() - argc - 1;
        let receiver = self.fiber.stack[base];
        if let Some(owner) = self.method_owner(receiver) {
            if let Some(method) = self.find_method(owner, name) {
                return self.call_native(host, method, base, argc);
            }
            let name_text = self.as_str(name).unwrap_or("?");
            return Err(format!(
                "{} has no method '{name_text}'{}",
                owner.name(),
                self.method_suggestion(owner, name_text)
            ));
        }
        let name_text = self.as_str(name).unwrap_or("?").to_owned();
        let is_module = matches!(
            receiver.as_obj().map(|r| self.heap.get(r)),
            Some(Object::BuiltinModule(_))
        );
        if !is_module {
            return Err(format!(
                "{} has no method '{name_text}'",
                self.type_name(receiver)
            ));
        }
        let member = self.module_member(receiver, &name_text)?;
        self.fiber.stack[base] = member;
        self.call_value(host, argc)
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
            return Err(format!(
                "cannot assign to an index of {}",
                self.type_name(object)
            ));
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
                match self.heap.map_mut(r) {
                    Some(m) => m.insert(key, key_value, value),
                    None => Ok(()),
                }
            }
            Object::String(_) => {
                Err("cannot assign to an index of a string (strings are immutable)".to_owned())
            }
            _ => Err(format!(
                "cannot assign to an index of {}",
                self.type_name(object)
            )),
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

    #[inline(never)]
    fn build_string(&mut self, n: u32) -> Result<(), String> {
        let start = self.items_start(n)?;
        let mut text = String::new();
        for i in start..self.fiber.stack.len() {
            let v = self.fiber.stack[i];
            self.write_value(&mut text, v, false, &mut Vec::new());
            if text.len() > MAX_STRING_BYTES {
                return Err("string is too long".to_owned());
            }
        }
        self.fiber.stack.truncate(start);
        let s = self.new_string(text).map_err(|e| e.message)?;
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
                return Err(format!(
                    "cannot iterate over {} (expected a list, map, range or string)",
                    self.type_name(iterable)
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
                    return Err(
                        "map changed during iteration (a key was added or removed)".to_owned()
                    );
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

/// Converts a script index into a position in a sequence of `len` items; negative indices
/// count from the end.
pub(crate) fn sequence_index(
    heap: &Heap,
    what: &str,
    index: Value,
    len: usize,
) -> Result<usize, String> {
    let Value::Int(i) = index else {
        return Err(format!(
            "{what} index must be an int, got {}",
            ops::type_name(heap, index)
        ));
    };
    // Lengths are below 2^32, so they fit in an i64 on every target.
    let n = len as i64;
    let pos = if i < 0 { i.checked_add(n) } else { Some(i) };
    match pos {
        Some(p) if (0..n).contains(&p) => Ok(p as usize),
        _ => Err(format!("{what} index {i} is out of range (length {len})")),
    }
}

/// Writes a string in double quotes with escapes, as it appears inside lists and maps.
fn write_quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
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

/// Checks an argument count against a function's parameters.
fn check_arity(name: &str, argc: usize, min: usize, max: Option<usize>) -> Result<(), String> {
    let ok = argc >= min && max.is_none_or(|max| argc <= max);
    if ok {
        return Ok(());
    }
    let plural = |n: usize| if n == 1 { "argument" } else { "arguments" };
    let expected = match max {
        Some(max) if max == min => format!("{min} {}", plural(min)),
        Some(max) => format!("{min} to {max} arguments"),
        None => format!("at least {min} {}", plural(min)),
    };
    let given = if argc == 1 {
        "1 was given".to_owned()
    } else {
        format!("{argc} were given")
    };
    Err(format!("{name}() takes {expected} but {given}"))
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
        assert!(vm.pending_trace.is_empty());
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
}
