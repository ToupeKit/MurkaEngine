//! The bytecode VM (`docs/murkapl.md` §17, §21).
//!
//! `Vm<H>` is generic over the host type `H` (the engine context); native functions receive
//! `&mut H`, so engine code is type-safe without downcasting, and language tests use `()`.
//!
//! Garbage collection runs only at instruction boundaries inside the dispatch loop (when the
//! heap requests it) or when the host calls [`Vm::collect_garbage_if_needed`] between script
//! calls. It never runs inside a native function.

use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::{Constant, FunctionProto, Instr};
use crate::compiler::compile;
use crate::diagnostic::{MurkaError, ScriptError, TraceEntry};
use crate::heap::{Closure, GcConfig, Heap, HeapStats, ModuleObj, NativeId, Object};
use crate::io::{OutputSink, SourceLoader, StdoutSink};
use crate::ops::{self, ArithOp, CompareOp};
use crate::parser::parse;
use crate::resolver::CompileEnv;
use crate::source::SourceMap;
use crate::value::{GcRef, Value, format_float};

/// An error raised by a native function. The VM adds the location and trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub message: String,
}

impl RuntimeError {
    pub fn new(message: impl Into<String>) -> Self {
        RuntimeError {
            message: message.into(),
        }
    }
}

/// A native function. `args` are the call's arguments (already checked against the declared
/// arity). Natives may allocate freely: no collection happens until they return.
pub type NativeFn<H> =
    fn(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError>;

struct NativeEntry<H> {
    name: String,
    min_args: u8,
    /// `None`: any number of arguments.
    max_args: Option<u8>,
    func: NativeFn<H>,
}

/// VM settings.
#[derive(Clone, Copy, Debug)]
pub struct VmConfig {
    /// Maximum nested calls before a "stack overflow" error (§21.1).
    pub max_call_depth: usize,
    /// Largest accepted source file in bytes (§25).
    pub max_source_bytes: usize,
    pub gc: GcConfig,
}

impl Default for VmConfig {
    fn default() -> Self {
        VmConfig {
            max_call_depth: 1000,
            max_source_bytes: 16 * 1024 * 1024,
            gc: GcConfig::default(),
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
    heap: Heap,
    fiber: Fiber,
    sources: SourceMap,
    natives: Vec<NativeEntry<H>>,
    prelude_names: Vec<String>,
    prelude_values: Vec<Value>,
    prelude_index: HashMap<String, u32>,
    /// Loaded modules by path; they are GC roots.
    modules: HashMap<String, GcRef>,
    roots: Vec<Option<Value>>,
    free_roots: Vec<usize>,
    loader: Option<Box<dyn SourceLoader>>,
    output: Box<dyn OutputSink>,
}

impl<H> Vm<H> {
    /// Creates a VM with the core library (`print`, `str`, `len`, ...) in the prelude.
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
            modules: HashMap::new(),
            roots: Vec::new(),
            free_roots: Vec::new(),
            loader: None,
            output: Box::new(StdoutSink),
        };
        crate::stdlib::register_core(&mut vm);
        vm
    }

    pub fn set_loader(&mut self, loader: Box<dyn SourceLoader>) {
        self.loader = Some(loader);
    }

    pub fn set_output(&mut self, output: Box<dyn OutputSink>) {
        self.output = output;
    }

    /// Writes text to the output sink (used by `print`).
    pub fn write_output(&mut self, text: &str) {
        self.output.write(text);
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
        let id = NativeId(u32::try_from(self.natives.len()).expect("too many natives"));
        self.natives.push(NativeEntry {
            name: name.to_owned(),
            min_args,
            max_args,
            func,
        });
        let value = Value::Obj(self.heap.alloc(Object::Native(id)));
        self.set_prelude(name, value);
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

    pub fn type_name(&self, v: Value) -> &'static str {
        ops::type_name(&self.heap, v)
    }

    pub fn values_equal(&self, a: Value, b: Value) -> bool {
        ops::values_equal(&self.heap, a, b)
    }

    /// `str(v)`: the text form of a value.
    pub fn display(&self, v: Value) -> String {
        match v {
            Value::Nil => "nil".to_owned(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format_float(f),
            Value::Obj(r) => match self.heap.get(r) {
                Object::String(s) => s.as_str().to_owned(),
                Object::Closure(c) => format!("<func {}>", c.proto.name),
                Object::Native(id) => {
                    let name = self
                        .natives
                        .get(id.0 as usize)
                        .map_or("?", |n| n.name.as_str());
                    format!("<func {name}>")
                }
                Object::Module(m) => format!("<module {}>", m.path),
            },
        }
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
        for &m in self.modules.values() {
            self.heap.mark_ref(m);
        }
        for &v in &self.prelude_values {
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
        }));
        if let Err(error) = self.call(host, Value::Obj(main), &[]) {
            // A module whose top-level code failed is not cached as if it were loaded.
            self.modules.remove(name);
            return Err(error.into());
        }
        Ok(Value::Obj(module))
    }

    /// Calls a function value with arguments, from the host or from a native.
    pub fn call(&mut self, host: &mut H, f: Value, args: &[Value]) -> Result<Value, ScriptError> {
        let base = self.fiber.stack.len();
        let depth = self.fiber.frames.len();
        self.fiber.stack.push(f);
        self.fiber.stack.extend_from_slice(args);
        match self.call_value(host, args.len()) {
            Ok(CallOutcome::Done) => Ok(self.fiber.stack.pop().unwrap_or(Value::Nil)),
            Ok(CallOutcome::Frame) => self.run(host, depth),
            Err(message) => {
                self.fiber.stack.truncate(base);
                Err(ScriptError {
                    error_value: Value::Nil,
                    message,
                    trace: Vec::new(),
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
                // The arguments stay on the stack (rooted) while the native runs.
                let args: Vec<Value> = self.fiber.stack[base + 1..].to_vec();
                let result = func(self, host, &args).map_err(|e| e.message)?;
                self.fiber.stack.truncate(base);
                self.fiber.stack.push(result);
                Ok(CallOutcome::Done)
            }
            Object::String(_) | Object::Module(_) => {
                Err(format!("cannot call {}", self.type_name(callee)))
            }
        }
    }

    /// Builds the error for a failure in the current frame and unwinds to `entry_depth`.
    fn unwind_with_error(&mut self, message: String, entry_depth: usize) -> ScriptError {
        let mut trace = Vec::new();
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
            self.fiber.stack.truncate(base);
        }
        self.fiber.frames.truncate(entry_depth);
        ScriptError {
            error_value: Value::Nil,
            message,
            trace,
        }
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

    /// Executes one instruction. Returns `Some(value)` when the entry frame returned.
    fn step(&mut self, host: &mut H, entry_depth: usize) -> Result<Option<Value>, String> {
        let frame = self.current_frame_mut()?;
        let Some(&instr) = frame.proto.code.get(frame.ip) else {
            return Err("internal error: instruction pointer out of range".to_owned());
        };
        frame.ip += 1;
        let base = frame.base;
        let module = frame.module;
        let argc = frame.argc;
        match instr {
            Instr::Nil => self.push(Value::Nil),
            Instr::True => self.push(Value::Bool(true)),
            Instr::False => self.push(Value::Bool(false)),
            Instr::SmallInt(i) => self.push(Value::Int(i64::from(i))),
            Instr::Const(i) => {
                let v = self
                    .heap
                    .module(module)
                    .and_then(|m| m.constants.get(i as usize).copied())
                    .ok_or_else(|| "internal error: bad constant".to_owned())?;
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
                self.fiber.stack.truncate(frame.base);
                if self.fiber.frames.len() <= entry_depth {
                    return Ok(Some(result));
                }
                self.push(result);
            }
            Instr::Closure(i) => {
                let proto = self
                    .heap
                    .module(module)
                    .and_then(|m| m.proto.functions.get(i as usize).cloned())
                    .ok_or_else(|| "internal error: bad function index".to_owned())?;
                let r = self.heap.alloc(Object::Closure(Closure { proto, module }));
                self.push(Value::Obj(r));
            }
        }
        Ok(None)
    }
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
}
