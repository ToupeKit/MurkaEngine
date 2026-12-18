//! Bytecode: instructions and function prototypes (`docs/murkapl.md` §20).
//!
//! Code is a `Vec<Instr>` of a small `Copy` enum; operands are inline. This is an internal,
//! versioned format: nothing outside this crate depends on the instruction set.
//!
//! Stack layout of a call frame: slot 0 holds the callee (later: `self` for methods), the
//! parameters follow in slots `1..=arity`, then the other locals (including hidden ones such
//! as `for` loop iterators), then temporaries.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use crate::source::{SourceId, Span};

/// One VM instruction. Jump offsets are relative to the next instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instr {
    // Constants.
    Nil,
    True,
    False,
    SmallInt(i32),
    /// Index into the module's constant table.
    Const(u32),

    // Stack.
    Pop,

    // Variables. Stores pop the value (assignment is a statement).
    GetLocal(u16),
    SetLocal(u16),
    GetModule(u32),
    SetModule(u32),
    GetPrelude(u32),
    /// Captured variable number `.0` of the running closure (§21.2).
    GetUpvalue(u16),
    SetUpvalue(u16),
    /// Closes the open upvalue of local slot `.0`, if any: the end of a `for` iteration, so
    /// closures made in the body keep that iteration's variable.
    CloseUpvalue(u16),

    // Fields, methods and indexing. `.0` of the name operands is a string constant.
    /// `obj.name` (pops obj).
    GetField(u32),
    /// `obj.name = value`: pops obj, then the value below it.
    SetField(u32),
    /// `obj.name(args)`: the receiver is below the `.1` arguments. Calls a built-in method
    /// without creating a bound method value.
    Invoke(u32, u8),
    /// `obj[index]` (pops index, then obj).
    GetIndex,
    /// `obj[index] = value`: pops index, obj, then the value below them.
    SetIndex,

    // Arithmetic.
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    Neg,
    BitAnd,
    BitOr,
    BitXor,
    BitNot,
    Shl,
    Shr,

    // Comparison.
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Not,
    /// `value in container` (pops container, then value).
    In,

    // Control flow.
    Jump(i32),
    /// Pops the condition; jumps if it is falsy.
    JumpIfFalse(i32),
    /// For `and`: if the top is falsy, jump and keep it; otherwise pop it.
    JumpIfFalseKeep(i32),
    /// For `or`: if the top is truthy, jump and keep it; otherwise pop it.
    JumpIfTrueKeep(i32),

    // Calls.
    /// Calls the value below the `u8` arguments.
    Call(u8),
    Return,
    ReturnNil,
    /// Function prologue: if parameter number `.0` (0-based) was passed by the caller, skip the
    /// `.1` instructions that compute its default value.
    DefaultArg(u16, i32),

    /// Pushes a new function value for the module's function prototype number `.0`,
    /// capturing the variables listed in its `upvalues`.
    Closure(u32),

    // Containers.
    /// Pops `.0` values (the first one deepest) into a new list.
    NewList(u32),
    /// Pops `.0` key/value pairs (key below value, first pair deepest) into a new map.
    NewMap(u32),
    /// f-strings: pops `.0` values and pushes the concatenation of their `str()` forms.
    BuildString(u32),

    // Iteration (§7.4).
    /// Replaces the iterable on top with an iterator; `.0` is the number of loop variables.
    IterInit(u8),
    /// Advances the iterator in local slot `.0`: pushes the loop variables (one or two), or
    /// jumps by `.1` when the loop is done.
    IterNext(u16, i32),

    // Type locks (§5, §21.5).
    /// Checks the value on top against the module's type check number `.0` and replaces it
    /// with the stored form (an int becomes a float for `float`).
    CheckType(u32),

    // Classes (§9, §21.3).
    /// Pops the constants of class prototype number `.0` (and, below them, the superclass if
    /// the class has one) and pushes the new class.
    MakeClass(u32),
    /// `super.name` as a value: pops the lexically enclosing class, then `self`, and pushes a
    /// bound method of the parent class's method.
    GetSuper(u32),
    /// `super.name(args)`: `self` is below the `.1` arguments, the enclosing class on top.
    SuperInvoke(u32, u8),
    /// `value is <built-in type>` (pops the value).
    IsType(TypeTag),
    /// `value is Class` (pops the class, then the value).
    IsInstance,

    // Errors (§12).
    /// Starts a `try` block: an error raised before the matching `TryEnd` resumes at the
    /// handler (`.0` past the next instruction) with the error object pushed.
    TryBegin(i32),
    TryEnd,
    /// Pops a value and raises it as an error.
    Throw,

    // Modules (§13).
    /// Pushes the module of the module's import number `.0` (see `ModuleProto::imports`),
    /// running its top-level code first if it is not loaded yet.
    Import(u32),
    /// `from ... import name`: pushes the export named by string constant `.0` of the module
    /// on top of the stack (which stays there).
    ImportName(u32),

    // Host (engine-api.md §19).
    /// Pushes the value the host gives for the known host name in string constant `.0`.
    GetHostName(u32),

    // Globals (engine-api.md §15.4). `.0` indexes `ModuleProto::globals`.
    GetGlobal(u32),
    SetGlobal(u32),
    /// `global x = value`: if the global already has a value, skip the `.1` instructions of
    /// the initializer (it runs only the first time).
    GlobalInit(u16, i32),
    /// Pops the value of a `global` declaration into the global (constants too).
    DefineGlobal(u32),

    // Statement-level calls and smooth changes (engine-api.md §20 L12, §8).
    /// A statement that is only a member access or a name: calls the value on top with no
    /// arguments, or raises "this line does nothing" (string constant `.0` is the
    /// statement's text).
    CallAction(u32),
    /// `object.property.smooth = targets..., seconds`: pops the seconds, the list of targets
    /// and the object, and calls the host's tween hook with (object, property name from
    /// string constant `.0`, targets, seconds).
    Tween(u32),
}

/// The built-in type names that `is` understands (§6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeTag {
    Nil,
    Bool,
    Int,
    Float,
    Str,
    List,
    Map,
    Func,
    Range,
    Any,
}

impl TypeTag {
    pub fn from_name(name: &str) -> Option<TypeTag> {
        Some(match name {
            "nil" => TypeTag::Nil,
            "bool" => TypeTag::Bool,
            "int" => TypeTag::Int,
            "float" => TypeTag::Float,
            "string" => TypeTag::Str,
            "list" => TypeTag::List,
            "map" => TypeTag::Map,
            "func" => TypeTag::Func,
            "range" => TypeTag::Range,
            "any" => TypeTag::Any,
            _ => return None,
        })
    }
}

/// How a class named in a type lock is found at run time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClassBinding {
    /// A module variable of the module that declares the lock.
    Module(u32),
    /// A prelude value (for example the built-in `Error` or an engine class).
    Prelude(u32),
    /// `module.Class`: the export `name` of the module in module variable `var` (§5.1).
    Member { var: u32, name: Rc<str> },
}

/// A class used as a lock type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassLock {
    pub name: Rc<str>,
    pub binding: ClassBinding,
}

/// The type a variable, field or parameter is locked to (§5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LockType {
    Int,
    Float,
    Bool,
    Str,
    List,
    Map,
    Func,
    Any,
    Class(ClassLock),
}

impl LockType {
    /// The built-in lock types by name (class names are resolved by the compiler).
    pub fn builtin(name: &str) -> Option<LockType> {
        Some(match name {
            "int" => LockType::Int,
            "float" => LockType::Float,
            "bool" => LockType::Bool,
            "string" => LockType::Str,
            "list" => LockType::List,
            "map" => LockType::Map,
            "func" => LockType::Func,
            "any" => LockType::Any,
            _ => return None,
        })
    }

    /// The name used in source and in error messages.
    pub fn name(&self) -> &str {
        match self {
            LockType::Int => "int",
            LockType::Float => "float",
            LockType::Bool => "bool",
            LockType::Str => "string",
            LockType::List => "list",
            LockType::Map => "map",
            LockType::Func => "func",
            LockType::Any => "any",
            LockType::Class(c) => &c.name,
        }
    }

    /// Primitive types never hold `nil`; reference types (and `any`) may.
    pub fn is_primitive(&self) -> bool {
        matches!(
            self,
            LockType::Int | LockType::Float | LockType::Bool | LockType::Str
        )
    }
}

/// One store into a locked variable or parameter: the name for the error message and the
/// lock. Referenced by `Instr::CheckType`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeCheck {
    pub name: String,
    pub lock: LockType,
}

/// A field declared in a class body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldProto {
    pub name: String,
    pub lock: Option<LockType>,
}

/// Compiler output for one `class` declaration, used by `Instr::MakeClass`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassProto {
    pub name: String,
    /// The superclass value is on the stack below the constants.
    pub has_super: bool,
    /// Fields declared in this class (not inherited ones), in source order.
    pub fields: Vec<FieldProto>,
    /// Function (`Name.<fields>`) that stores the declared default values into a new
    /// instance; `None` when no field of this class has a default expression.
    pub field_init: Option<u32>,
    /// Methods: name and function index. They capture nothing (classes are top level only).
    pub methods: Vec<(String, u32)>,
    /// Constant names; their values are on the stack, in this order.
    pub constants: Vec<String>,
    /// Event handlers declared in the class body.
    pub handlers: Vec<Rc<HandlerProto>>,
}

/// The declaration of a global variable in a module: `global [const] name[: T]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalDecl {
    pub is_const: bool,
    /// The lock; class names in it are looked up in the declaring module.
    pub lock: Option<LockType>,
}

/// A global variable that a module uses (`GetGlobal`/`SetGlobal` index this table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalProto {
    pub name: String,
    /// Set when this module declares the global.
    pub decl: Option<GlobalDecl>,
}

/// What an event handler's filter texts name (engine-api.md §7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerFilter {
    /// `func pressed("PlayButton")`: object names.
    Name,
    /// `func collision.class("Player", "Enemy")`: class names.
    Class,
}

/// One entry of a module's or class's handler table: `func event("A", ...) ... end`.
/// The VM only stores the table; the host dispatches the events (engine-api.md §7.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerProto {
    /// The event name (`pressed`, `collision`, ...).
    pub event: String,
    pub filter: HandlerFilter,
    /// The texts in quotes, in order.
    pub filters: Vec<String>,
    /// The handler's function: `func(event)` (a method with `self` in a class).
    pub function: u32,
    /// Where the handler is declared (`file:line` for tools).
    pub line: u32,
}

/// One `import`/`from` statement of a module (§13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportProto {
    /// The path as written.
    pub path: String,
    /// The path string in the source, for errors.
    pub span: Span,
    /// The module's identity (canonical project-relative path with extension), filled in
    /// by the VM before the module runs.
    pub resolved: String,
}

// Keeps dispatch cache-friendly (§20.2).
const _: () = assert!(std::mem::size_of::<Instr>() <= 8);

/// A compile-time constant, materialized into heap values when the module is loaded.
#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Int(i64),
    Float(f64),
    Str(String),
}

/// Maps instructions to source spans, run-length encoded: entry `i` covers instructions from
/// its `first_instr` up to the next entry's.
#[derive(Clone, Debug, Default)]
pub struct LineTable {
    entries: Vec<(u32, Span)>,
}

impl LineTable {
    pub fn push(&mut self, instr: u32, span: Span) {
        if let Some(&(_, last)) = self.entries.last() {
            if last == span {
                return;
            }
        }
        if let Some(last) = self.entries.last_mut() {
            if last.0 == instr {
                last.1 = span;
                return;
            }
        }
        self.entries.push((instr, span));
    }

    /// The span of the instruction at `instr`.
    pub fn span_at(&self, instr: u32) -> Span {
        let i = self.entries.partition_point(|&(first, _)| first <= instr);
        match i.checked_sub(1) {
            Some(i) => self.entries[i].1,
            None => Span::default(),
        }
    }
}

/// A call written without parentheses (`Кот.x 5`, `docs/m16.md` §1.4), kept as debug
/// information like the line table: when the call fails because its callee is a value, the
/// VM says how to change the value instead of "cannot call float". The texts are rendered
/// by the compiler from the source, so the VM needs no source text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSite {
    /// The index of the call instruction (`Call`, `Invoke` or `SuperInvoke`).
    pub instr: u32,
    /// The callee as written: `Кот.x`.
    pub callee: String,
    /// The values after it, joined with ", ": `5`.
    pub args: String,
    /// For one negative value (`x -1`): the value without its sign, for the "-=" note.
    pub minus: Option<String>,
}

/// Where a closure gets one captured variable when it is created.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpvalueDesc {
    /// `true`: local slot `index` of the enclosing function; `false`: upvalue `index` of the
    /// enclosing closure.
    pub is_local: bool,
    pub index: u16,
}

/// Compiled code of one function (or of a module's top-level code).
#[derive(Debug)]
pub struct FunctionProto {
    /// Function name for traces; `<module>` for top-level code.
    pub name: String,
    pub source: SourceId,
    /// Number of declared parameters.
    pub arity: u16,
    /// Parameters without a default value (always the leading ones).
    pub required: u16,
    /// Stack slots used by slot 0, parameters and all locals.
    pub local_count: u16,
    pub code: Vec<Instr>,
    pub lines: LineTable,
    /// Debug names of the local slots (slot 0 is the callee).
    pub local_names: Vec<String>,
    /// Variables captured from enclosing functions, in `GetUpvalue` order.
    pub upvalues: Vec<UpvalueDesc>,
    /// The calls without parentheses, sorted by instruction (debug information).
    pub command_sites: Vec<CommandSite>,
}

impl FunctionProto {
    /// A function with no code (for tests and placeholders).
    pub fn empty(name: &str, source: SourceId) -> Self {
        FunctionProto {
            name: name.to_owned(),
            source,
            arity: 0,
            required: 0,
            local_count: 1,
            code: Vec::new(),
            lines: LineTable::default(),
            local_names: vec![String::new()],
            upvalues: Vec::new(),
            command_sites: Vec::new(),
        }
    }
}

/// The compiled form of one module.
#[derive(Debug)]
pub struct ModuleProto {
    pub source: SourceId,
    /// Top-level code; runs once when the module is loaded.
    pub main: Rc<FunctionProto>,
    /// Nested functions, referenced by `Instr::Closure`.
    pub functions: Vec<Rc<FunctionProto>>,
    /// Constants shared by all functions of the module, referenced by `Instr::Const`.
    pub constants: Vec<Constant>,
    /// Names of the module-level variables, indexed by `GetModule`/`SetModule`.
    pub module_vars: Vec<String>,
    /// `module_vars` by name (for `module.name` from other modules).
    pub var_index: HashMap<String, u32>,
    /// The module's imports, referenced by `Instr::Import`.
    pub imports: Vec<ImportProto>,
    /// Class declarations, referenced by `Instr::MakeClass`.
    pub classes: Vec<ClassProto>,
    /// Type lock checks, referenced by `Instr::CheckType`.
    pub type_checks: Vec<TypeCheck>,
    /// Global variables the module declares or uses, referenced by the global instructions.
    pub globals: Vec<GlobalProto>,
    /// Event handlers declared at the top level of the module.
    pub handlers: Vec<Rc<HandlerProto>>,
    /// Compile warnings of a module that compiled successfully.
    pub warnings: Vec<crate::diagnostic::Diagnostic>,
}

impl ModuleProto {
    /// A module with no code (for tests).
    pub fn empty(source: SourceId) -> Self {
        ModuleProto {
            source,
            main: Rc::new(FunctionProto::empty("<module>", source)),
            functions: Vec::new(),
            constants: Vec::new(),
            module_vars: Vec::new(),
            var_index: HashMap::new(),
            imports: Vec::new(),
            classes: Vec::new(),
            type_checks: Vec::new(),
            globals: Vec::new(),
            handlers: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// A readable listing of all code, for debugging and tests.
    pub fn disassemble(&self) -> String {
        let mut out = String::new();
        disassemble_function(&mut out, &self.main, self);
        for f in &self.functions {
            disassemble_function(&mut out, f, self);
        }
        out
    }
}

fn disassemble_function(out: &mut String, f: &FunctionProto, module: &ModuleProto) {
    let _ = writeln!(
        out,
        "== {} (arity {}, required {}, locals {}, upvalues {}) ==",
        f.name,
        f.arity,
        f.required,
        f.local_count,
        f.upvalues.len()
    );
    for (i, instr) in f.code.iter().enumerate() {
        let line = f.lines.span_at(i as u32).line;
        let _ = write!(out, "{i:4} {line:4}  {instr:?}");
        match *instr {
            Instr::Const(c)
            | Instr::GetField(c)
            | Instr::SetField(c)
            | Instr::Invoke(c, _)
            | Instr::GetSuper(c)
            | Instr::SuperInvoke(c, _)
            | Instr::ImportName(c)
            | Instr::GetHostName(c)
            | Instr::CallAction(c)
            | Instr::Tween(c) => {
                if let Some(k) = module.constants.get(c as usize) {
                    let _ = write!(out, "  ; {k:?}");
                }
            }
            Instr::GetGlobal(g) | Instr::SetGlobal(g) | Instr::DefineGlobal(g) => {
                if let Some(global) = module.globals.get(g as usize) {
                    let _ = write!(out, "  ; {}", global.name);
                }
            }
            Instr::GlobalInit(g, o) => {
                let name = module.globals.get(usize::from(g)).map_or("?", |g| &g.name);
                let _ = write!(
                    out,
                    "  ; {name}, defined -> {}",
                    i as i64 + 1 + i64::from(o)
                );
            }
            Instr::GetModule(m) | Instr::SetModule(m) => {
                if let Some(name) = module.module_vars.get(m as usize) {
                    let _ = write!(out, "  ; {name}");
                }
            }
            Instr::GetLocal(l) | Instr::SetLocal(l) | Instr::CloseUpvalue(l) => {
                if let Some(name) = f.local_names.get(usize::from(l)) {
                    let _ = write!(out, "  ; {name}");
                }
            }
            Instr::Jump(o)
            | Instr::JumpIfFalse(o)
            | Instr::JumpIfFalseKeep(o)
            | Instr::JumpIfTrueKeep(o) => {
                let _ = write!(out, "  ; -> {}", i as i64 + 1 + i64::from(o));
            }
            Instr::IterNext(_, o) => {
                let _ = write!(out, "  ; done -> {}", i as i64 + 1 + i64::from(o));
            }
            Instr::TryBegin(o) => {
                let _ = write!(out, "  ; handler -> {}", i as i64 + 1 + i64::from(o));
            }
            Instr::CheckType(c) => {
                if let Some(check) = module.type_checks.get(c as usize) {
                    let _ = write!(out, "  ; {}: {}", check.name, check.lock.name());
                }
            }
            Instr::MakeClass(c) => {
                if let Some(class) = module.classes.get(c as usize) {
                    let _ = write!(out, "  ; {}", class.name);
                }
            }
            Instr::Import(c) => {
                if let Some(import) = module.imports.get(c as usize) {
                    let _ = write!(out, "  ; {:?}", import.path);
                }
            }
            _ => {}
        }
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instr_fits_in_8_bytes() {
        assert!(std::mem::size_of::<Instr>() <= 8);
    }

    #[test]
    fn line_table_lookup() {
        let mut t = LineTable::default();
        let a = Span::new(1, 1, 1, 2);
        let b = Span::new(2, 1, 2, 2);
        t.push(0, a);
        t.push(1, a);
        t.push(3, b);
        t.push(3, a); // replaces b for instruction 3
        t.push(5, b);
        assert_eq!(t.span_at(0), a);
        assert_eq!(t.span_at(2), a);
        assert_eq!(t.span_at(4), a);
        assert_eq!(t.span_at(5), b);
        assert_eq!(t.span_at(100), b);
    }
}
