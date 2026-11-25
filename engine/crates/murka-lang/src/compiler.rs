//! Compiler: AST to bytecode (`docs/murkapl.md` §20).
//!
//! One pass over the AST in source order, driving the [`Resolver`] for names. Errors are
//! collected (not fatal), so one compile reports as many problems as possible.
//!
//! Compiles the whole language of milestones M1–M4 (expressions, variables, control flow,
//! functions and closures, containers, classes, type locks, `try`/`throw`, imports). The
//! compiler records each import's path as written; the VM resolves the paths (it has the
//! [`crate::SourceLoader`]) before the module runs.
//!
//! `finally` blocks are compiled by duplication (§20.2): one copy on the normal path, one in
//! the error handler (which rethrows) and one before every `return`, `break` and `continue`
//! that leaves the `try`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::*;
use crate::bytecode::{
    ClassBinding, ClassLock, ClassProto, Constant, FieldProto, FunctionProto, ImportProto, Instr,
    LineTable, LockType, ModuleProto, TypeCheck, TypeTag,
};
use crate::diagnostic::{Diagnostic, MAX_ERRORS, limit_errors};
use crate::resolver::{
    Binding, CompileEnv, DeclKind, LocalVar, LockInfo, ModuleScope, Resolver, check_path_syntax,
    import_binding_name, is_identifier,
};
use crate::source::{SourceId, Span};

/// Maximum number of arguments in a call and parameters of a function (`Call(u8)`).
pub const MAX_ARGS: usize = 255;

/// Most instructions in one function. Duplicated `finally` blocks nested inside each other
/// grow exponentially; this stops such a program with an error instead of exhausting memory.
const MAX_CODE: usize = 1 << 22;

/// Compiles a parsed module. Returns every error found, sorted by position. Warnings of a
/// successful compile are in [`ModuleProto::warnings`].
pub fn compile(module: &Module, env: &CompileEnv) -> Result<ModuleProto, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let scope = ModuleScope::collect(module, &mut diagnostics);
    let mut compiler = Compiler {
        source: module.source,
        resolver: Resolver::new(scope, env),
        diagnostics,
        warnings: Vec::new(),
        constants: Vec::new(),
        constant_index: HashMap::new(),
        functions: Vec::new(),
        classes: Vec::new(),
        type_checks: Vec::new(),
        imports: Vec::new(),
        module_locks: HashMap::new(),
        class_infos: collect_class_infos(module),
        class_ctx: None,
        states: vec![FnState::new("<module>".to_owned())],
        depth: 0,
        too_deep: false,
    };
    compiler.compile_block(&module.body);
    let end = module.body.last().map_or(Span::new(1, 1, 1, 1), |s| s.span);
    compiler.emit(Instr::ReturnNil, end);

    let mut diagnostics = compiler.diagnostics;
    if !diagnostics.is_empty() {
        limit_errors(&mut diagnostics);
        return Err(diagnostics);
    }
    let main_state = compiler
        .states
        .pop()
        .unwrap_or_else(|| FnState::new(String::new()));
    // Top-level code has locals too: `for` and `catch` variables and hidden slots.
    let local_names = compiler.resolver.main_scope().slot_names.clone();
    let main = FunctionProto {
        name: main_state.name,
        source: module.source,
        arity: 0,
        required: 0,
        local_count: u16::try_from(local_names.len()).unwrap_or(u16::MAX),
        code: main_state.code,
        lines: main_state.lines,
        local_names,
        upvalues: Vec::new(),
    };
    let mut warnings = compiler.warnings;
    warnings.sort_by_key(|d| (d.loc.line, d.loc.col));
    let module_vars: Vec<String> = compiler
        .resolver
        .module
        .vars
        .iter()
        .map(|v| v.name.clone())
        .collect();
    let var_index = module_vars
        .iter()
        .enumerate()
        .map(|(i, name)| (name.clone(), u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    Ok(ModuleProto {
        source: module.source,
        main: Rc::new(main),
        functions: compiler.functions,
        constants: compiler.constants,
        module_vars,
        var_index,
        imports: compiler.imports,
        classes: compiler.classes,
        type_checks: compiler.type_checks,
        warnings,
    })
}

#[derive(Hash, PartialEq, Eq)]
enum ConstantKey {
    Int(i64),
    Float(u64),
    Str(String),
}

struct LoopCtx {
    /// Where `continue` jumps (backward).
    start: usize,
    breaks: Vec<usize>,
    /// `for` variables whose upvalues must be closed when an iteration ends, also through
    /// `break` and `continue` (§21.2).
    close_slots: Vec<u16>,
}

/// A region of code inside a `try` statement that a `return`, `break` or `continue` may
/// leave: the `try` body, or the `catch` body.
#[derive(Clone)]
struct TryCtx {
    /// Copied before leaving the region.
    finally: Option<Rc<Vec<Stmt>>>,
    /// A handler is active in the region (it must be popped with `TryEnd` when leaving).
    handler: bool,
    /// `loops.len()` when the `try` started: `break`/`continue` leave the region only if
    /// it is inside their loop.
    loop_depth: usize,
    /// The `catch` variable, whose upvalue is closed when leaving the region.
    catch_slot: Option<u16>,
}

/// Code being generated for one function.
struct FnState {
    name: String,
    code: Vec<Instr>,
    lines: LineTable,
    loops: Vec<LoopCtx>,
    tries: Vec<TryCtx>,
    /// Every block-scoped slot (`for` and `catch` variables) declared so far. When an error
    /// jumps out of a `try` body, the upvalues of the block variables declared inside it are
    /// closed (normal exits close them with `CloseUpvalue` already).
    block_slots: Vec<u16>,
    /// `try` statements being compiled around the current point.
    try_depth: usize,
    /// The hidden slot that holds a pending error while `finally` runs, one per `try`
    /// nesting level: only nested `try` statements can be in their error handlers at the
    /// same time, and reusing the slots keeps duplicated `finally` code from using up slots.
    error_slots: Vec<u16>,
}

impl FnState {
    fn new(name: String) -> Self {
        FnState {
            name,
            code: Vec::new(),
            lines: LineTable::default(),
            loops: Vec::new(),
            tries: Vec::new(),
            block_slots: Vec::new(),
            try_depth: 0,
            error_slots: Vec::new(),
        }
    }
}

/// What the compiler knows in advance about a class declared in this module.
struct ClassInfo {
    /// The `extends` path, if any.
    extends: Option<Vec<String>>,
    /// Declared fields with their lock annotations.
    fields: Vec<(String, Option<TypeRef>)>,
}

fn collect_class_infos(module: &Module) -> HashMap<String, ClassInfo> {
    let mut infos = HashMap::new();
    for stmt in &module.body {
        if let StmtKind::Class(class) = &stmt.kind {
            let fields = class
                .members
                .iter()
                .filter_map(|m| match m {
                    ClassMember::Field { name, ty, .. } => Some((name.name.clone(), ty.clone())),
                    _ => None,
                })
                .collect();
            infos
                .entry(class.name.name.clone())
                .or_insert_with(|| ClassInfo {
                    extends: class
                        .extends
                        .as_ref()
                        .map(|t| t.path.iter().map(|i| i.name.clone()).collect()),
                    fields,
                });
        }
    }
    infos
}

/// The class whose methods (or field initializer) are being compiled.
struct ClassCtx {
    name: String,
    /// The module variable that holds the class (for `super`).
    var: u32,
    has_parent: bool,
    /// Fields of the class and all its parents, when every parent is a class of this module
    /// (otherwise the full set is only known at run time and nothing is checked).
    fields: Option<HashMap<String, Option<TypeRef>>>,
}

/// The type of an expression where the compiler can see it (§5.2).
#[derive(Clone, Debug, PartialEq)]
enum StaticType {
    Nil,
    Bool,
    Int,
    Float,
    Str,
    List,
    Map,
    Func,
    /// A locked local or parameter (its value always fits the lock).
    Locked(LockType),
}

impl StaticType {
    fn name(&self) -> &str {
        match self {
            StaticType::Nil => "nil",
            StaticType::Bool => "bool",
            StaticType::Int => "int",
            StaticType::Float => "float",
            StaticType::Str => "string",
            StaticType::List => "list",
            StaticType::Map => "map",
            StaticType::Func => "func",
            StaticType::Locked(l) => l.name(),
        }
    }
}

/// The outcome of checking a store at compile time.
enum Compat {
    /// The value always fits: no runtime check.
    Proven,
    /// Needs `CheckType` (the type is unknown, or an int must become a float).
    Runtime,
    /// Never fits; the payload names the value's type.
    Mismatch(String),
}

fn compat(st: &StaticType, lock: &LockType) -> Compat {
    if *lock == LockType::Any {
        return Compat::Proven;
    }
    let kind = match st {
        StaticType::Locked(l) if l == lock => return Compat::Proven,
        StaticType::Locked(LockType::Int) => StaticType::Int,
        StaticType::Locked(LockType::Float) => StaticType::Float,
        StaticType::Locked(LockType::Bool) => StaticType::Bool,
        StaticType::Locked(LockType::Str) => StaticType::Str,
        // A reference lock may also hold nil, which fits every other reference lock but
        // never a primitive one.
        StaticType::Locked(l) if l != &LockType::Any && lock.is_primitive() => {
            return Compat::Mismatch(l.name().to_owned());
        }
        StaticType::Locked(_) => return Compat::Runtime,
        other => other.clone(),
    };
    match (&kind, lock) {
        (StaticType::Nil, l) if l.is_primitive() => Compat::Mismatch("nil".to_owned()),
        (StaticType::Nil, _)
        | (StaticType::Int, LockType::Int)
        | (StaticType::Float, LockType::Float)
        | (StaticType::Bool, LockType::Bool)
        | (StaticType::Str, LockType::Str)
        | (StaticType::List, LockType::List)
        | (StaticType::Map, LockType::Map)
        | (StaticType::Func, LockType::Func) => Compat::Proven,
        // Converted to a float by the check.
        (StaticType::Int, LockType::Float) => Compat::Runtime,
        (k, _) => Compat::Mismatch(k.name().to_owned()),
    }
}

/// The error for a script class member that reuses an engine class member's name (the same
/// text at compile and run time).
pub(crate) fn native_clash(
    kind: &str,
    name: &str,
    class: &str,
    native_kind: &str,
    native_class: &str,
) -> String {
    format!(
        "{kind} '{name}' in class {class} clashes with {native_kind} '{name}' of engine class \
         {native_class}"
    )
}

/// The error for a store that does not fit a lock (the same text at compile and run time).
pub(crate) fn lock_error(found: &str, name: &str, lock: &str) -> String {
    format!("cannot assign {found} to '{name}' (locked to {lock})")
}

struct Compiler<'e> {
    source: SourceId,
    resolver: Resolver<'e>,
    diagnostics: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    constants: Vec<Constant>,
    constant_index: HashMap<ConstantKey, u32>,
    functions: Vec<Rc<FunctionProto>>,
    classes: Vec<ClassProto>,
    type_checks: Vec<TypeCheck>,
    imports: Vec<ImportProto>,
    /// Lock of each module variable, resolved on first use (`None` inside: not locked).
    module_locks: HashMap<u32, Option<LockInfo>>,
    class_infos: HashMap<String, ClassInfo>,
    class_ctx: Option<ClassCtx>,
    /// Functions being compiled, innermost last; `states[0]` is the module's top-level code.
    states: Vec<FnState>,
    /// Current recursion depth over statements and expressions.
    depth: u32,
    /// Set once the tree was found to be nested more than [`MAX_NESTING`] levels (or a
    /// function grew past [`MAX_CODE`]); the rest of the module is skipped. A parsed file
    /// never nests too deeply, but other front-ends could build any tree, and the compiler
    /// must not overflow the stack on one.
    too_deep: bool,
}

impl Compiler<'_> {
    // ---- emission ---------------------------------------------------------------------------

    fn state(&mut self) -> &mut FnState {
        // `states` always holds at least the module state while compiling.
        let last = self.states.len() - 1;
        &mut self.states[last]
    }

    fn emit(&mut self, instr: Instr, span: Span) -> usize {
        let state = self.state();
        let at = state.code.len();
        state.lines.push(at as u32, span);
        state.code.push(instr);
        if at == MAX_CODE && !self.too_deep {
            self.too_deep = true;
            self.error(span, "function is too large to compile");
        }
        at
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        // One more than the cap is kept, so `limit_errors` can tell that errors were dropped.
        if self.diagnostics.len() > MAX_ERRORS {
            return;
        }
        self.diagnostics
            .push(Diagnostic::error(self.source, span, message));
    }

    fn warn(&mut self, span: Span, message: impl Into<String>) {
        if self.warnings.len() < MAX_ERRORS {
            self.warnings
                .push(Diagnostic::warning(self.source, span, message));
        }
    }

    /// Offset from the instruction after `from` to `to`.
    fn jump_offset(&mut self, from: usize, to: usize, span: Span) -> i32 {
        let offset = to as i64 - (from as i64 + 1);
        match i32::try_from(offset) {
            Ok(o) => o,
            Err(_) => {
                self.error(span, "function is too large to compile");
                0
            }
        }
    }

    /// Points the jump at `at` to the current end of the code.
    fn patch_jump(&mut self, at: usize, span: Span) {
        let target = self.state().code.len();
        let offset = self.jump_offset(at, target, span);
        let code = &mut self.state().code;
        code[at] = match code[at] {
            Instr::Jump(_) => Instr::Jump(offset),
            Instr::JumpIfFalse(_) => Instr::JumpIfFalse(offset),
            Instr::JumpIfFalseKeep(_) => Instr::JumpIfFalseKeep(offset),
            Instr::JumpIfTrueKeep(_) => Instr::JumpIfTrueKeep(offset),
            Instr::DefaultArg(param, _) => Instr::DefaultArg(param, offset),
            Instr::IterNext(slot, _) => Instr::IterNext(slot, offset),
            Instr::TryBegin(_) => Instr::TryBegin(offset),
            other => other,
        };
    }

    fn emit_loop(&mut self, start: usize, span: Span) {
        let from = self.state().code.len();
        let offset = self.jump_offset(from, start, span);
        self.emit(Instr::Jump(offset), span);
    }

    fn constant(&mut self, key: ConstantKey, value: Constant) -> u32 {
        if let Some(&i) = self.constant_index.get(&key) {
            return i;
        }
        let i = u32::try_from(self.constants.len()).unwrap_or(u32::MAX);
        self.constants.push(value);
        self.constant_index.insert(key, i);
        i
    }

    fn string_constant(&mut self, text: &str) -> u32 {
        self.constant(
            ConstantKey::Str(text.to_owned()),
            Constant::Str(text.to_owned()),
        )
    }

    /// A count operand (`NewList`, `BuildString`, ...); reports absurdly large literals.
    fn count_operand(&mut self, n: usize, span: Span) -> u32 {
        u32::try_from(n).unwrap_or_else(|_| {
            self.error(span, "literal has too many elements");
            0
        })
    }

    /// Temporary slot `i` of the current statement (see `Resolver::temp_slot`).
    fn temp(&mut self, i: usize, span: Span) -> Option<u16> {
        let result = self.resolver.temp_slot(i);
        self.check(result, span)
    }

    /// Reports a resolver error at `span`; returns the value if there was none.
    fn check<T>(&mut self, result: Result<T, String>, span: Span) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(message) => {
                self.error(span, message);
                None
            }
        }
    }

    /// Declares a block-scoped variable and records its slot (see `FnState::block_slots`).
    fn declare_block_local(&mut self, name: &Ident) -> Option<(u16, Option<LocalVar>)> {
        let result = self.resolver.declare_block_local(&name.name);
        let declared = self.check(result, name.span)?;
        self.state().block_slots.push(declared.0);
        Some(declared)
    }

    // ---- type locks ---------------------------------------------------------------------------

    /// Resolves a lock annotation (§5.1). Errors are reported only with `report`.
    fn resolve_lock(&mut self, ty: &TypeRef, report: bool) -> Option<LockType> {
        if ty.path.len() > 1 {
            let found = self.qualified_lock(ty);
            return match found {
                Ok(lock) => Some(lock),
                Err(message) => {
                    if report {
                        self.error(ty.span, message);
                    }
                    None
                }
            };
        }
        let name = &ty.path[0].name;
        if let Some(lock) = LockType::builtin(name) {
            return Some(lock);
        }
        if name == "nil" {
            if report {
                self.error(ty.span, "a variable cannot be locked to nil");
            }
            return None;
        }
        let module_var = self
            .resolver
            .module
            .lookup(name)
            .map(|(i, var)| (i, var.kind));
        let found = match module_var {
            // A name taken from another module is checked when the lock is used.
            Some((i, DeclKind::Class | DeclKind::FromImport)) => Ok(ClassBinding::Module(i)),
            Some((_, DeclKind::Import)) => Err(format!("'{name}' is a module, not a class")),
            Some(_) => Err(format!("'{name}' is not a class or a lockable type")),
            None => match self.resolver.env().prelude_index(name) {
                Some(i) if self.resolver.env().is_prelude_class(name) => {
                    Ok(ClassBinding::Prelude(i))
                }
                Some(_) => Err(format!("'{name}' is not a class or a lockable type")),
                None => {
                    let mut candidates: Vec<String> = [
                        "int", "float", "bool", "string", "list", "map", "func", "any",
                    ]
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect();
                    candidates.extend(
                        self.resolver
                            .module
                            .vars
                            .iter()
                            .filter(|v| v.kind == DeclKind::Class)
                            .map(|v| v.name.clone()),
                    );
                    let hint =
                        crate::resolver::suggest(name, candidates.iter().map(String::as_str))
                            .map(|s| format!(" (did you mean '{s}'?)"))
                            .unwrap_or_default();
                    Err(format!("unknown type '{name}'{hint}"))
                }
            },
        };
        match found {
            Ok(binding) => Some(LockType::Class(ClassLock {
                name: name.as_str().into(),
                binding,
            })),
            Err(message) => {
                if report {
                    self.error(ty.span, message);
                }
                None
            }
        }
    }

    /// `module.Class` as a lock type: the first part must be a module-level import.
    fn qualified_lock(&self, ty: &TypeRef) -> Result<LockType, String> {
        let text = ty
            .path
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let [module, class] = ty.path.as_slice() else {
            return Err(format!(
                "type '{text}' is not supported: a qualified type has the form module.Class"
            ));
        };
        match self.resolver.module.lookup(&module.name) {
            Some((var, v)) if matches!(v.kind, DeclKind::Import | DeclKind::FromImport) => {
                Ok(LockType::Class(ClassLock {
                    name: text.into(),
                    binding: ClassBinding::Member {
                        var,
                        name: class.name.as_str().into(),
                    },
                }))
            }
            Some(_) => Err(format!("'{}' is not an imported module", module.name)),
            None => Err(format!("unknown module '{}' in type '{text}'", module.name)),
        }
    }

    /// A new `CheckType` entry for stores into `name`.
    fn new_check(&mut self, name: &str, lock: LockType) -> LockInfo {
        let check = u32::try_from(self.type_checks.len()).unwrap_or(u32::MAX);
        self.type_checks.push(TypeCheck {
            name: name.to_owned(),
            lock: lock.clone(),
        });
        LockInfo { check, lock }
    }

    fn lock_info(&mut self, name: &str, ty: &Option<TypeRef>) -> Option<LockInfo> {
        let lock = self.resolve_lock(ty.as_ref()?, true)?;
        Some(self.new_check(name, lock))
    }

    /// The lock of module variable `i` (resolved and reported once).
    fn module_lock(&mut self, i: u32) -> Option<LockInfo> {
        if let Some(cached) = self.module_locks.get(&i) {
            return cached.clone();
        }
        let var = self.resolver.module.vars.get(i as usize)?;
        let (name, ty) = (var.name.clone(), var.ty.clone());
        let info = self.lock_info(&name, &ty);
        self.module_locks.insert(i, info.clone());
        info
    }

    /// The type of `expr` if the compiler can see it. Call after compiling `expr`.
    fn static_type(&mut self, expr: &Expr) -> Option<StaticType> {
        Some(match &expr.kind {
            ExprKind::Nil => StaticType::Nil,
            ExprKind::Bool(_) => StaticType::Bool,
            ExprKind::Int(_) => StaticType::Int,
            ExprKind::Float(_) => StaticType::Float,
            ExprKind::Str(_) | ExprKind::FString(_) => StaticType::Str,
            ExprKind::List(_) => StaticType::List,
            ExprKind::Map(_) => StaticType::Map,
            ExprKind::Func(_) => StaticType::Func,
            ExprKind::Unary {
                op: UnaryOp::Not, ..
            }
            | ExprKind::Is { .. }
            | ExprKind::In { .. } => StaticType::Bool,
            ExprKind::Unary {
                op: UnaryOp::Neg,
                operand,
            } => match self.static_type(operand)? {
                t @ (StaticType::Int | StaticType::Float) => t,
                _ => return None,
            },
            ExprKind::Binary {
                op:
                    BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge,
                ..
            } => StaticType::Bool,
            // Only locals and parameters: a module variable may still be nil before its
            // declaration runs.
            ExprKind::Name(name) => {
                let binding = self.resolver.resolve_read(name).ok().flatten()?;
                match self.resolver.binding_lock(name, binding)?.lock {
                    LockType::Any => return None,
                    lock => StaticType::Locked(lock),
                }
            }
            _ => return None,
        })
    }

    /// The value for a store into `name` is on the stack: emits the lock check unless the
    /// compiler can prove it (or reports a store that never fits).
    fn emit_check(&mut self, name: &str, lock: &LockInfo, value: Option<&Expr>, span: Span) {
        if lock.lock == LockType::Any {
            return;
        }
        let result = value
            .and_then(|v| self.static_type(v))
            .map(|t| compat(&t, &lock.lock));
        match result {
            Some(Compat::Proven) => {}
            Some(Compat::Mismatch(found)) => {
                self.error(span, lock_error(&found, name, lock.lock.name()))
            }
            Some(Compat::Runtime) | None => {
                self.emit(Instr::CheckType(lock.check), span);
            }
        }
    }

    /// Reports a store of `value` into `name` that can never fit `lock` (no code).
    fn static_check_only(&mut self, name: &str, lock: &LockType, value: &Expr) {
        if let Some(t) = self.static_type(value) {
            if let Compat::Mismatch(found) = compat(&t, lock) {
                self.error(value.span, lock_error(&found, name, lock.name()));
            }
        }
    }

    /// Pushes the default value of a declaration without an initializer (§5.1).
    fn emit_default(&mut self, lock: Option<&LockInfo>, span: Span) {
        let instr = match lock.map(|l| &l.lock) {
            Some(LockType::Int) => Instr::SmallInt(0),
            Some(LockType::Float) => Instr::Const(
                self.constant(ConstantKey::Float(0f64.to_bits()), Constant::Float(0.0)),
            ),
            Some(LockType::Bool) => Instr::False,
            Some(LockType::Str) => Instr::Const(self.string_constant("")),
            _ => Instr::Nil,
        };
        self.emit(instr, span);
    }

    // ---- statements -------------------------------------------------------------------------

    fn compile_block(&mut self, block: &[Stmt]) {
        for stmt in block {
            self.compile_stmt(stmt);
        }
    }

    /// Enters one level of the tree; false (and one error) if it is nested too deeply.
    fn enter(&mut self, span: Span) -> bool {
        if self.too_deep {
            return false;
        }
        if self.depth >= MAX_NESTING {
            self.too_deep = true;
            self.error(
                span,
                format!("expression or block is nested too deeply (limit {MAX_NESTING})"),
            );
            return false;
        }
        self.depth += 1;
        true
    }

    fn compile_stmt(&mut self, stmt: &Stmt) {
        if self.enter(stmt.span) {
            self.compile_stmt_inner(stmt);
            self.depth -= 1;
        }
    }

    fn compile_expr(&mut self, expr: &Expr) {
        if self.enter(expr.span) {
            self.compile_expr_inner(expr);
            self.depth -= 1;
        }
    }

    fn compile_stmt_inner(&mut self, stmt: &Stmt) {
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Expr(e) => {
                self.compile_expr(e);
                self.emit(Instr::Pop, span);
            }
            StmtKind::Assign { targets, values } => self.compile_assign(targets, values),
            StmtKind::CompoundAssign { target, op, value } => {
                self.compile_compound_assign(target, *op, value, span)
            }
            StmtKind::Var { name, ty, value } => {
                let lock = self.declaration_lock(name, ty);
                match value {
                    Some(v) => {
                        self.compile_expr(v);
                        if let Some(lock) = &lock {
                            self.emit_check(&name.name, lock, Some(v), v.span);
                        }
                    }
                    None => self.emit_default(lock.as_ref(), span),
                }
                self.declare_and_store(name, false, lock, span);
            }
            StmtKind::Const { name, ty, value } => {
                let lock = self.declaration_lock(name, ty);
                self.compile_expr(value);
                if let Some(lock) = &lock {
                    self.emit_check(&name.name, lock, Some(value), value.span);
                }
                self.declare_and_store(name, true, lock, span);
            }
            StmtKind::Func { name, func } => {
                // Declared before the body is compiled, so the function can refer to itself
                // (a nested function does that through a closure, M2).
                let slot = if self.resolver.in_function() {
                    match self.resolver.declare_local(&name.name, false, None) {
                        Ok(slot) => Some(slot),
                        Err(message) => {
                            self.error(name.span, message);
                            None
                        }
                    }
                } else {
                    None
                };
                let index = self.compile_function(name.name.clone(), func, false);
                self.emit(Instr::Closure(index), span);
                match slot {
                    Some(slot) => {
                        self.emit(Instr::SetLocal(slot), span);
                    }
                    None if self.resolver.in_function() => {
                        self.emit(Instr::Pop, span);
                    }
                    None => self.store_module(&name.name, name.span, span),
                }
            }
            StmtKind::Class(class) => self.compile_class(class, span),
            StmtKind::Import {
                path,
                path_span,
                alias,
            } => self.compile_import(path, *path_span, alias.as_ref(), span),
            StmtKind::FromImport {
                path,
                path_span,
                names,
            } => self.compile_from_import(path, *path_span, names, span),
            StmtKind::If {
                branches,
                else_body,
            } => self.compile_if(branches, else_body.as_deref(), span),
            StmtKind::While { cond, body } => {
                let start = self.state().code.len();
                self.compile_expr(cond);
                let exit = self.emit(Instr::JumpIfFalse(0), cond.span);
                self.state().loops.push(LoopCtx {
                    start,
                    breaks: Vec::new(),
                    close_slots: Vec::new(),
                });
                self.compile_block(body);
                self.emit_loop(start, span);
                self.patch_jump(exit, span);
                if let Some(ctx) = self.state().loops.pop() {
                    for at in ctx.breaks {
                        self.patch_jump(at, span);
                    }
                }
            }
            StmtKind::For {
                vars,
                iterable,
                body,
            } => self.compile_for(vars, iterable, body, span),
            StmtKind::Try {
                body,
                catch,
                finally,
            } => self.compile_try(body, catch.as_ref(), finally.as_deref(), span),
            StmtKind::Throw(value) => {
                self.compile_expr(value);
                self.emit(Instr::Throw, span);
            }
            StmtKind::Return(value) => {
                if !self.resolver.in_function() {
                    self.error(span, "'return' outside a function");
                    return;
                }
                // The value stays on the stack while the `finally` copies run.
                if let Some(v) = value {
                    self.compile_expr(v);
                }
                self.exit_tries(0, span);
                match value {
                    Some(_) => self.emit(Instr::Return, span),
                    None => self.emit(Instr::ReturnNil, span),
                };
            }
            StmtKind::Break => {
                let Some(close) = self.state().loops.last().map(|l| l.close_slots.clone()) else {
                    self.error(span, "'break' outside a loop");
                    return;
                };
                let keep = self.tries_outside_loop();
                self.exit_tries(keep, span);
                for slot in close {
                    self.emit(Instr::CloseUpvalue(slot), span);
                }
                let at = self.emit(Instr::Jump(0), span);
                if let Some(ctx) = self.state().loops.last_mut() {
                    ctx.breaks.push(at);
                }
            }
            StmtKind::Continue => {
                let Some((start, close)) = self
                    .state()
                    .loops
                    .last()
                    .map(|l| (l.start, l.close_slots.clone()))
                else {
                    self.error(span, "'continue' outside a loop");
                    return;
                };
                let keep = self.tries_outside_loop();
                self.exit_tries(keep, span);
                for slot in close {
                    self.emit(Instr::CloseUpvalue(slot), span);
                }
                self.emit_loop(start, span);
            }
        }
    }

    /// The lock of a `var`/`const` declaration.
    fn declaration_lock(&mut self, name: &Ident, ty: &Option<TypeRef>) -> Option<LockInfo> {
        if self.resolver.in_function() {
            self.lock_info(&name.name, ty)
        } else {
            let (i, _) = self.resolver.module.lookup(&name.name)?;
            self.module_lock(i)
        }
    }

    fn compile_if(&mut self, branches: &[(Expr, Block)], else_body: Option<&[Stmt]>, span: Span) {
        let mut end_jumps = Vec::new();
        for (i, (cond, body)) in branches.iter().enumerate() {
            self.compile_expr(cond);
            let next = self.emit(Instr::JumpIfFalse(0), cond.span);
            self.compile_block(body);
            let is_last = i + 1 == branches.len() && else_body.is_none();
            if !is_last {
                end_jumps.push(self.emit(Instr::Jump(0), span));
            }
            self.patch_jump(next, span);
        }
        if let Some(body) = else_body {
            self.compile_block(body);
        }
        for at in end_jumps {
            self.patch_jump(at, span);
        }
    }

    /// `var`/`const`: the value is on the stack; declare the name and store it.
    fn declare_and_store(
        &mut self,
        name: &Ident,
        is_const: bool,
        lock: Option<LockInfo>,
        span: Span,
    ) {
        if self.resolver.in_function() {
            match self.resolver.declare_local(&name.name, is_const, lock) {
                Ok(slot) => {
                    self.emit(Instr::SetLocal(slot), span);
                }
                Err(message) => {
                    self.error(name.span, message);
                    self.emit(Instr::Pop, span);
                }
            }
        } else {
            self.store_module(&name.name, name.span, span);
        }
    }

    /// Stores the top of the stack into a module variable collected by the resolver.
    fn store_module(&mut self, name: &str, name_span: Span, span: Span) {
        match self.resolver.module.lookup(name) {
            Some((index, _)) => {
                self.emit(Instr::SetModule(index), span);
            }
            None => {
                self.error(
                    name_span,
                    format!("internal error: '{name}' was not collected"),
                );
            }
        }
    }

    /// `for a[, b] in iterable do body end` (§7.4). The loop variables are block-scoped and
    /// fresh for every iteration: their upvalues are closed when an iteration ends.
    fn compile_for(&mut self, vars: &[Ident], iterable: &Expr, body: &[Stmt], span: Span) {
        if vars.len() == 2 && vars[0].name == vars[1].name {
            self.error(
                vars[1].span,
                format!("duplicate loop variable '{}'", vars[1].name),
            );
            return;
        }
        // The iterable is evaluated before the loop variables exist (`for i in i` reads the
        // outer `i`).
        self.compile_expr(iterable);
        self.emit(Instr::IterInit(vars.len() as u8), iterable.span);
        let result = self.resolver.hidden_slot("(for)");
        let Some(iter_slot) = self.check(result, span) else {
            return;
        };
        self.emit(Instr::SetLocal(iter_slot), span);
        let mut declared: Vec<(String, u16, Option<LocalVar>)> = Vec::new();
        for var in vars {
            if let Some((slot, previous)) = self.declare_block_local(var) {
                declared.push((var.name.clone(), slot, previous));
            }
        }
        let close_slots: Vec<u16> = declared.iter().map(|d| d.1).collect();
        let start = self.state().code.len();
        // Errors while advancing (a map changed) point at the iterable in the header.
        let next = self.emit(Instr::IterNext(iter_slot, 0), iterable.span);
        for &slot in close_slots.iter().rev() {
            self.emit(Instr::SetLocal(slot), span);
        }
        self.state().loops.push(LoopCtx {
            start,
            breaks: Vec::new(),
            close_slots: close_slots.clone(),
        });
        self.compile_block(body);
        for &slot in &close_slots {
            self.emit(Instr::CloseUpvalue(slot), span);
        }
        self.emit_loop(start, span);
        self.patch_jump(next, span);
        if let Some(ctx) = self.state().loops.pop() {
            for at in ctx.breaks {
                self.patch_jump(at, span);
            }
        }
        // Release the iterator, and with it the container, once the loop is over.
        self.emit(Instr::Nil, span);
        self.emit(Instr::SetLocal(iter_slot), span);
        for (name, _, previous) in declared.into_iter().rev() {
            self.resolver.end_block_local(&name, previous);
        }
        self.resolver.release_hidden_slot(iter_slot);
    }

    // ---- imports ------------------------------------------------------------------------------

    /// Records an import and emits `Import`, leaving the module on the stack.
    fn emit_import(&mut self, path: &str, path_span: Span, span: Span) {
        let index = u32::try_from(self.imports.len()).unwrap_or(u32::MAX);
        self.imports.push(ImportProto {
            path: path.to_owned(),
            span: path_span,
            resolved: String::new(),
        });
        self.emit(Instr::Import(index), span);
    }

    /// Reports a malformed import path (the only error of such an import).
    fn check_import_path(&mut self, path: &str, path_span: Span) -> bool {
        match check_path_syntax(path) {
            Ok(()) => true,
            Err(message) => {
                self.error(path_span, message);
                false
            }
        }
    }

    /// `import "path" [as name]` (§13.1): binds the module object.
    fn compile_import(&mut self, path: &str, path_span: Span, alias: Option<&Ident>, span: Span) {
        if !self.check_import_path(path, path_span) {
            return;
        }
        let (name, name_span) = match alias {
            Some(a) => (a.name.clone(), a.span),
            None => (import_binding_name(path), path_span),
        };
        if !is_identifier(&name) {
            self.error(
                path_span,
                format!(
                    "'{name}' cannot be used as a name for this module; write: import \"{path}\" as <name>"
                ),
            );
            return;
        }
        self.emit_import(path, path_span, span);
        self.store_module(&name, name_span, span);
    }

    /// `from "path" import A, B as C` (§13.1): binds the chosen exports.
    fn compile_from_import(
        &mut self,
        path: &str,
        path_span: Span,
        names: &[(Ident, Option<Ident>)],
        span: Span,
    ) {
        if !self.check_import_path(path, path_span) {
            return;
        }
        self.emit_import(path, path_span, span);
        for (name, alias) in names {
            if name.name.starts_with('_') {
                self.error(
                    name.span,
                    format!(
                        "cannot import '{}': names starting with '_' are private to their module",
                        name.name
                    ),
                );
                continue;
            }
            let k = self.string_constant(&name.name);
            self.emit(Instr::ImportName(k), name.span);
            let bound = alias.as_ref().unwrap_or(name);
            self.store_module(&bound.name, bound.span, name.span);
        }
        self.emit(Instr::Pop, span);
    }

    // ---- try / catch / finally ----------------------------------------------------------------

    /// Number of `try` regions of the current function that enclose the innermost loop (a
    /// `break` or `continue` does not leave them).
    fn tries_outside_loop(&mut self) -> usize {
        let state = self.state();
        let loops = state.loops.len();
        state
            .tries
            .iter()
            .take_while(|t| t.loop_depth < loops)
            .count()
    }

    /// Emits what leaving every `try` region above the first `keep` needs, innermost first:
    /// close the `catch` variable, pop the handler, run the `finally` copy. While a
    /// `finally` copy is compiled only the regions outside it are active, so a `return` in a
    /// `finally` block does not run that block again.
    fn exit_tries(&mut self, keep: usize, span: Span) {
        if self.state().tries.len() <= keep {
            return;
        }
        let leaving = self.state().tries.split_off(keep);
        let loops_len = self.state().loops.len();
        for j in (0..leaving.len()).rev() {
            let state = self.state();
            state.tries.truncate(keep);
            state.tries.extend(leaving[..j].iter().cloned());
            let ctx = &leaving[j];
            if let Some(slot) = ctx.catch_slot {
                self.emit(Instr::CloseUpvalue(slot), span);
            }
            if ctx.handler {
                self.emit(Instr::TryEnd, span);
            }
            if let Some(finally) = &ctx.finally {
                // Loops entered inside the `try` are left: `break`/`continue` in the copy
                // belong to the loops around the `try`. Their `for` variables are closed.
                let skipped = self.state().loops.split_off(ctx.loop_depth.min(loops_len));
                for slot in skipped.iter().flat_map(|l| l.close_slots.iter()) {
                    self.emit(Instr::CloseUpvalue(*slot), span);
                }
                self.compile_block(finally);
                self.state().loops.extend(skipped);
            }
        }
        let state = self.state();
        state.tries.truncate(keep);
        state.tries.extend(leaving);
    }

    /// Closes the upvalues of the block variables declared since `mark` (an error left
    /// their blocks without the normal `CloseUpvalue`).
    fn close_block_slots(&mut self, mark: usize, span: Span) {
        let slots: Vec<u16> = self.state().block_slots[mark..].to_vec();
        for slot in slots {
            self.emit(Instr::CloseUpvalue(slot), span);
        }
    }

    /// `try B catch e C finally F end` (§12.1, §20.2):
    ///
    /// ```text
    ///     TryBegin H1; B; TryEnd; Jump NORMAL
    /// H1: (error on the stack) store e; TryBegin H2; C; TryEnd
    /// NORMAL: F; Jump END
    /// H2: store tmp; F; rethrow tmp
    /// END:
    /// ```
    ///
    /// Without `catch`, the first handler is H2. Without `finally`, there is no H2 and no
    /// second handler.
    fn compile_try(
        &mut self,
        body: &[Stmt],
        catch: Option<&CatchClause>,
        finally: Option<&[Stmt]>,
        span: Span,
    ) {
        self.state().try_depth += 1;
        self.compile_try_inner(body, catch, finally, span);
        self.state().try_depth -= 1;
    }

    /// The pending-error slot of the current `try` nesting level.
    fn error_slot(&mut self, span: Span) -> Option<u16> {
        let level = self.state().try_depth;
        while self.state().error_slots.len() < level {
            let result = self.resolver.hidden_slot("(error)");
            let slot = self.check(result, span)?;
            self.state().error_slots.push(slot);
        }
        self.state().error_slots.get(level.checked_sub(1)?).copied()
    }

    fn compile_try_inner(
        &mut self,
        body: &[Stmt],
        catch: Option<&CatchClause>,
        finally: Option<&[Stmt]>,
        span: Span,
    ) {
        let fin: Option<Rc<Vec<Stmt>>> = finally.map(|f| Rc::new(f.to_vec()));
        let loop_depth = self.state().loops.len();
        let begin = self.emit(Instr::TryBegin(0), span);
        let body_mark = self.state().block_slots.len();
        self.state().tries.push(TryCtx {
            finally: fin.clone(),
            handler: true,
            loop_depth,
            catch_slot: None,
        });
        self.compile_block(body);
        self.state().tries.pop();
        self.emit(Instr::TryEnd, span);

        let mut to_normal = Vec::new();
        // The handler that runs `finally` and rethrows, and the block variables it closes.
        let mut rethrow = None;
        match catch {
            Some(clause) => {
                to_normal.push(self.emit(Instr::Jump(0), span));
                self.patch_jump(begin, span);
                self.close_block_slots(body_mark, span);
                let catch_mark = self.state().block_slots.len();
                let var = match &clause.name {
                    Some(name) => self.declare_block_local(name).map(|(slot, previous)| {
                        self.emit(Instr::SetLocal(slot), name.span);
                        (name.name.clone(), slot, previous)
                    }),
                    None => None,
                };
                if var.is_none() {
                    self.emit(Instr::Pop, span);
                }
                if fin.is_some() {
                    rethrow = Some((self.emit(Instr::TryBegin(0), span), catch_mark));
                }
                self.state().tries.push(TryCtx {
                    finally: fin.clone(),
                    handler: fin.is_some(),
                    loop_depth,
                    catch_slot: var.as_ref().map(|v| v.1),
                });
                self.compile_block(&clause.body);
                self.state().tries.pop();
                if let Some((name, slot, previous)) = var {
                    // The catch variable ends here; drop the error it holds.
                    self.emit(Instr::CloseUpvalue(slot), span);
                    self.emit(Instr::Nil, span);
                    self.emit(Instr::SetLocal(slot), span);
                    self.resolver.end_block_local(&name, previous);
                }
                if fin.is_some() {
                    self.emit(Instr::TryEnd, span);
                }
            }
            None => rethrow = Some((begin, body_mark)),
        }
        for at in to_normal {
            self.patch_jump(at, span);
        }
        let (Some(fin), Some((handler, mark))) = (fin, rethrow) else {
            return;
        };
        self.compile_block(&fin);
        let to_end = self.emit(Instr::Jump(0), span);
        self.patch_jump(handler, span);
        self.close_block_slots(mark, span);
        if let Some(tmp) = self.error_slot(span) {
            self.emit(Instr::SetLocal(tmp), span);
            self.compile_block(&fin);
            self.emit(Instr::GetLocal(tmp), span);
            self.emit(Instr::Nil, span);
            self.emit(Instr::SetLocal(tmp), span);
            self.emit(Instr::Throw, span);
        }
        self.patch_jump(to_end, span);
    }

    // ---- assignment ---------------------------------------------------------------------------

    fn compile_assign(&mut self, targets: &[Expr], values: &[Expr]) {
        if targets.len() == 1 && values.len() == 1 {
            // The right-hand side is evaluated first, then the target's object and index.
            self.compile_expr(&values[0]);
            self.store_target(&targets[0], Some(&values[0]));
            return;
        }
        let names_only = targets.iter().all(|t| matches!(t.kind, ExprKind::Name(_)));
        // The fast form stores right to left; with a locked target the order of the stores
        // (and so which check fails first) is visible, so it must be left to right.
        if names_only && !targets.iter().any(|t| self.is_locked_name(t)) {
            self.compile_parallel_names(targets, values);
            return;
        }
        // All right-hand values are evaluated before any store (§7.1). They go to temporary
        // slots, then the stores run left to right, evaluating each target as they go.
        for value in values {
            self.compile_expr(value);
        }
        let mut temps = Vec::with_capacity(values.len());
        for (i, value) in values.iter().enumerate() {
            match self.temp(i, value.span) {
                Some(slot) => temps.push(slot),
                None => return,
            }
        }
        for (&slot, value) in temps.iter().zip(values).rev() {
            self.emit(Instr::SetLocal(slot), value.span);
        }
        for ((&slot, target), value) in temps.iter().zip(targets).zip(values) {
            self.emit(Instr::GetLocal(slot), target.span);
            self.store_target(target, Some(value));
        }
    }

    /// True if `target` is a name of a locked variable that already exists.
    fn is_locked_name(&mut self, target: &Expr) -> bool {
        let ExprKind::Name(name) = &target.kind else {
            return false;
        };
        match self.resolver.resolve_read(name) {
            Ok(Some(Binding::Module(i))) => self.module_lock(i).is_some(),
            Ok(Some(binding)) => self.resolver.binding_lock(name, binding).is_some(),
            _ => false,
        }
    }

    fn compile_parallel_names(&mut self, targets: &[Expr], values: &[Expr]) {
        for value in values {
            self.compile_expr(value);
        }
        // The values are on the stack, the last one on top, so the stores run right to left.
        // For a repeated target only the rightmost store counts (`a, a = 1, 2` gives 2, as
        // if the stores ran left to right): the others just drop their value.
        for (i, target) in targets.iter().enumerate().rev() {
            if let ExprKind::Name(name) = &target.kind {
                let repeated = targets[i + 1..]
                    .iter()
                    .any(|t| matches!(&t.kind, ExprKind::Name(n) if n == name));
                if repeated {
                    self.emit(Instr::Pop, target.span);
                } else {
                    self.store_name(name, target.span, values.get(i));
                }
            }
        }
    }

    /// Stores the value on top of the stack into `target`. `value` is the expression that
    /// produced it, when known, for compile-time lock checks.
    fn store_target(&mut self, target: &Expr, value: Option<&Expr>) {
        match &target.kind {
            ExprKind::Name(name) => self.store_name(name, target.span, value),
            ExprKind::Index { object, index } => {
                self.compile_expr(object);
                self.compile_expr(index);
                self.emit(Instr::SetIndex, target.span);
            }
            ExprKind::Field { object, name } => {
                if matches!(object.kind, ExprKind::SelfRef) {
                    self.check_self_field(name, value);
                }
                self.compile_expr(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::SetField(k), target.span);
            }
            // The parser only accepts the forms above.
            _ => self.error(target.span, "internal error: invalid assignment target"),
        }
    }

    /// Compile-time checks of `self.name = value` in a method: a warning for a field the
    /// class does not declare (a runtime error, §9.1) and an error for a value that never
    /// fits the field's lock.
    fn check_self_field(&mut self, name: &Ident, value: Option<&Expr>) {
        let Some(ctx) = &self.class_ctx else {
            return;
        };
        let Some(fields) = &ctx.fields else {
            return;
        };
        match fields.get(&name.name) {
            None => {
                let hint = crate::resolver::suggest(&name.name, fields.keys().map(String::as_str))
                    .map(|s| format!(" (did you mean '{s}'?)"))
                    .unwrap_or_default();
                let message = format!("{} has no field '{}'{hint}", ctx.name, name.name);
                self.warn(name.span, message);
            }
            Some(Some(ty)) => {
                let ty = ty.clone();
                if let (Some(lock), Some(value)) = (self.resolve_lock(&ty, false), value) {
                    self.static_check_only(&name.name, &lock, value);
                }
            }
            Some(None) => {}
        }
    }

    fn store_name(&mut self, name: &str, span: Span, value: Option<&Expr>) {
        let binding = match self.resolver.resolve_assign(name) {
            Ok(binding) => binding,
            Err(message) => return self.error(span, message),
        };
        let lock = match binding {
            Binding::Module(i) => self.module_lock(i),
            other => self.resolver.binding_lock(name, other),
        };
        if let Some(lock) = lock {
            self.emit_check(name, &lock, value, value.map_or(span, |v| v.span));
        }
        match binding {
            Binding::Local(slot) => {
                self.emit(Instr::SetLocal(slot), span);
            }
            Binding::Upvalue(index) => {
                self.emit(Instr::SetUpvalue(index), span);
            }
            Binding::Module(index) => {
                self.emit(Instr::SetModule(index), span);
            }
            Binding::Prelude(_) => self.error(
                span,
                format!("internal error: cannot store to prelude '{name}'"),
            ),
        }
    }

    fn compile_compound_assign(&mut self, target: &Expr, op: BinaryOp, value: &Expr, span: Span) {
        match &target.kind {
            ExprKind::Name(name) => {
                if !self.compile_name(name, target.span) {
                    return;
                }
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.store_name(name, target.span, None);
            }
            // The object and the index are evaluated once (§7.1) and kept in temporaries.
            ExprKind::Index { object, index } => {
                let (Some(t_obj), Some(t_idx)) = (self.temp(0, span), self.temp(1, span)) else {
                    return;
                };
                self.compile_expr(object);
                self.emit(Instr::SetLocal(t_obj), object.span);
                self.compile_expr(index);
                self.emit(Instr::SetLocal(t_idx), index.span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetLocal(t_idx), target.span);
                self.emit(Instr::GetIndex, target.span);
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetLocal(t_idx), target.span);
                self.emit(Instr::SetIndex, target.span);
            }
            ExprKind::Field { object, name } => {
                if matches!(object.kind, ExprKind::SelfRef) {
                    self.check_self_field(name, None);
                }
                let Some(t_obj) = self.temp(0, span) else {
                    return;
                };
                let k = self.string_constant(&name.name);
                self.compile_expr(object);
                self.emit(Instr::SetLocal(t_obj), object.span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetField(k), target.span);
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::SetField(k), target.span);
            }
            _ => self.error(target.span, "internal error: invalid assignment target"),
        }
    }

    // ---- functions --------------------------------------------------------------------------

    /// Starts compiling a function; a method has `self` in slot 0.
    fn begin_function(&mut self, name: String, is_method: bool) {
        self.resolver.begin_function();
        if is_method {
            self.resolver.declare_self();
        }
        self.states.push(FnState::new(name));
    }

    /// Ends the function started by [`Compiler::begin_function`] and returns its index.
    fn finish_function(&mut self, arity: u16, required: u16, end: Span, is_method: bool) -> u32 {
        self.emit(Instr::ReturnNil, end);
        let state = self
            .states
            .pop()
            .unwrap_or_else(|| FnState::new(String::new()));
        let (local_names, upvalues) = match self.resolver.end_function() {
            Some(scope) => (scope.slot_names, scope.upvalues),
            None => (Vec::new(), Vec::new()),
        };
        // `MakeClass` creates methods without captures; classes are top level only, so a
        // method cannot see any local of an enclosing function.
        if is_method && !upvalues.is_empty() {
            self.error(end, "internal error: a method captures variables");
        }
        let proto = FunctionProto {
            name: state.name,
            source: self.source,
            arity,
            required,
            local_count: u16::try_from(local_names.len()).unwrap_or(u16::MAX),
            code: state.code,
            lines: state.lines,
            local_names,
            upvalues,
        };
        let index = u32::try_from(self.functions.len()).unwrap_or(u32::MAX);
        self.functions.push(Rc::new(proto));
        index
    }

    /// Compiles a function body into a new prototype and returns its index.
    fn compile_function(&mut self, name: String, func: &Function, is_method: bool) -> u32 {
        self.begin_function(name, is_method);
        if func.params.len() > MAX_ARGS {
            self.error(
                func.span,
                format!("a function can have at most {MAX_ARGS} parameters"),
            );
        }
        let mut required: u16 = 0;
        let mut seen_default = false;
        let mut slots = Vec::with_capacity(func.params.len());
        let mut locks = Vec::with_capacity(func.params.len());
        for param in &func.params {
            let lock = self.lock_info(&param.name.name, &param.ty);
            match self
                .resolver
                .declare_local(&param.name.name, false, lock.clone())
            {
                Ok(slot) => slots.push(slot),
                Err(_) => {
                    self.error(
                        param.name.span,
                        format!("duplicate parameter '{}'", param.name.name),
                    );
                    slots.push(0);
                }
            }
            locks.push(lock);
            if param.default.is_some() {
                seen_default = true;
            } else if seen_default {
                self.error(
                    param.name.span,
                    format!(
                        "parameter '{}' needs a default value because an earlier parameter has one",
                        param.name.name
                    ),
                );
            } else {
                required = required.saturating_add(1);
            }
        }
        // Prologue: defaults are evaluated on each call, only for missing arguments (§8).
        for (i, param) in func.params.iter().enumerate() {
            if let Some(default) = &param.default {
                let index = u16::try_from(i).unwrap_or(u16::MAX);
                let at = self.emit(Instr::DefaultArg(index, 0), default.span);
                self.compile_expr(default);
                if let Some(lock) = &locks[i] {
                    self.static_check_only(&param.name.name, &lock.lock, default);
                }
                self.emit(Instr::SetLocal(slots[i]), default.span);
                self.patch_jump(at, default.span);
            }
        }
        // Then the locked parameters are checked (and ints converted for `float`, §21.5).
        for (i, param) in func.params.iter().enumerate() {
            if let Some(lock) = locks[i].as_ref().filter(|l| l.lock != LockType::Any) {
                let span = param.name.span;
                self.emit(Instr::GetLocal(slots[i]), span);
                self.emit(Instr::CheckType(lock.check), span);
                self.emit(Instr::SetLocal(slots[i]), span);
            }
        }
        self.compile_block(&func.body);
        let end = Span::new(
            func.span.end_line,
            func.span.end_col.saturating_sub(3),
            func.span.end_line,
            func.span.end_col,
        );
        let arity = u16::try_from(func.params.len()).unwrap_or(u16::MAX);
        self.finish_function(arity, required, end, is_method)
    }

    // ---- classes ----------------------------------------------------------------------------

    /// `class Name [extends Parent] ... end` (§9): pushes the parent and the constants, then
    /// `MakeClass` builds the class from its prototype; methods and the field initializer
    /// are separate functions.
    fn compile_class(&mut self, class: &ClassDecl, span: Span) {
        let name = class.name.name.clone();
        let Some((class_var, _)) = self.resolver.module.lookup(&name) else {
            self.error(
                class.name.span,
                format!("internal error: class '{name}' was not collected"),
            );
            return;
        };
        self.check_class_members(class);
        self.check_native_clashes(class);
        if let Some(parent) = &class.extends {
            self.compile_parent(class, parent);
        }
        let (inherited, complete) = self.ancestor_fields(&name);
        let mut reported = HashSet::new();
        for member in &class.members {
            if let ClassMember::Field { name: field, .. } = member {
                let clash = inherited.iter().find(|(f, _, _)| *f == field.name);
                // A duplicate in this class body was reported already.
                if let Some((_, owner, _)) = clash.filter(|_| reported.insert(&field.name)) {
                    let message = format!(
                        "field '{}' is already declared in class {owner}",
                        field.name
                    );
                    self.error(field.span, message);
                }
            }
        }

        let mut constants = Vec::new();
        for member in &class.members {
            if let ClassMember::Const {
                name: constant,
                ty,
                value,
                ..
            } = member
            {
                self.compile_expr(value);
                if let Some(lock) = self.lock_info(&constant.name, ty) {
                    self.emit_check(&constant.name, &lock, Some(value), value.span);
                }
                constants.push(constant.name.clone());
            }
        }

        let mut fields = Vec::new();
        let mut defaults = Vec::new();
        for member in &class.members {
            if let ClassMember::Field {
                name: field,
                ty,
                value,
                ..
            } = member
            {
                let lock = ty.as_ref().and_then(|t| self.resolve_lock(t, true));
                fields.push(FieldProto {
                    name: field.name.clone(),
                    lock: lock.clone(),
                });
                if let Some(value) = value {
                    defaults.push((field, lock, value));
                }
            }
        }

        let all_fields = complete.then(|| {
            let mut all: HashMap<String, Option<TypeRef>> = inherited
                .into_iter()
                .map(|(field, _, ty)| (field, ty))
                .collect();
            for member in &class.members {
                if let ClassMember::Field { name, ty, .. } = member {
                    all.insert(name.name.clone(), ty.clone());
                }
            }
            all
        });
        let saved = self.class_ctx.replace(ClassCtx {
            name: name.clone(),
            var: class_var,
            has_parent: class.extends.is_some(),
            fields: all_fields,
        });
        let mut methods = Vec::new();
        for member in &class.members {
            if let ClassMember::Method { name: method, func } = member {
                let index = self.compile_function(format!("{name}.{}", method.name), func, true);
                methods.push((method.name.clone(), index));
            }
        }
        let field_init = if defaults.is_empty() {
            None
        } else {
            Some(self.compile_field_init(&name, &defaults, span))
        };
        self.class_ctx = saved;

        let index = u32::try_from(self.classes.len()).unwrap_or(u32::MAX);
        self.classes.push(ClassProto {
            name: name.clone(),
            has_super: class.extends.is_some(),
            fields,
            field_init,
            methods,
            constants,
        });
        self.emit(Instr::MakeClass(index), span);
        self.store_module(&name, class.name.span, span);
    }

    /// Two members of one class body with the same name.
    fn check_class_members(&mut self, class: &ClassDecl) {
        let mut seen = HashSet::new();
        for member in &class.members {
            let name = match member {
                ClassMember::Field { name, .. }
                | ClassMember::Const { name, .. }
                | ClassMember::Method { name, .. } => name,
            };
            if !seen.insert(name.name.as_str()) {
                let message = format!(
                    "'{}' is already declared in class {}",
                    name.name, class.name.name
                );
                self.error(name.span, message);
            }
        }
    }

    /// Members of a class that directly extends an engine class known at compile time may
    /// not reuse the engine class's property names, and fields and constants may not reuse
    /// its method names (§9.3); methods may override engine methods. Other cases (a parent
    /// from another module) are checked when the class is created.
    fn check_native_clashes(&mut self, class: &ClassDecl) {
        let Some(parent) = &class.extends else {
            return;
        };
        let [pname] = parent.path.as_slice() else {
            return;
        };
        let env = self.resolver.env();
        if self.resolver.module.lookup(&pname.name).is_some() || !env.is_prelude_class(&pname.name)
        {
            return;
        }
        let Some(info) = env.host().native_classes.get(&pname.name) else {
            return;
        };
        for member in &class.members {
            let (kind, name) = match member {
                ClassMember::Field { name, .. } => ("field", name),
                ClassMember::Const { name, .. } => ("constant", name),
                ClassMember::Method { name, .. } => ("method", name),
            };
            let native_kind = info.member_kind(&name.name);
            if let Some(native_kind) = native_kind.filter(|&k| !(kind == "method" && k == "method"))
            {
                let message =
                    native_clash(kind, &name.name, &class.name.name, native_kind, &info.name);
                self.error(name.span, message);
            }
        }
    }

    /// Pushes the parent class value (or `nil` after reporting an error).
    fn compile_parent(&mut self, class: &ClassDecl, parent: &TypeRef) {
        let name = &class.name.name;
        if parent.path.len() > 1 {
            // `extends enemy.Enemy`: read like an expression; `MakeClass` checks that it
            // gives a class.
            if !self.compile_name(&parent.path[0].name, parent.path[0].span) {
                self.emit(Instr::Nil, parent.span);
                return;
            }
            for part in &parent.path[1..] {
                let k = self.string_constant(&part.name);
                self.emit(Instr::GetField(k), part.span);
            }
            return;
        }
        let pname = &parent.path[0].name;
        let span = parent.span;
        if pname == name {
            self.error(span, format!("class {name} cannot extend itself"));
            self.emit(Instr::Nil, span);
            return;
        }
        let module_var = self
            .resolver
            .module
            .lookup(pname)
            .map(|(i, v)| (i, v.kind, v.span));
        match module_var {
            Some((i, DeclKind::Class, declared)) => {
                // The parent must exist when this class is created.
                if (declared.line, declared.col) > (class.name.span.line, class.name.span.col) {
                    self.error(
                        span,
                        format!(
                            "class {pname} must be declared before class {name}, which extends it"
                        ),
                    );
                }
                self.emit(Instr::GetModule(i), span);
            }
            // Checked when the class is created.
            Some((i, DeclKind::FromImport, _)) => {
                self.emit(Instr::GetModule(i), span);
            }
            Some((_, DeclKind::Import, _)) => {
                self.error(span, format!("'{pname}' is a module, not a class"));
                self.emit(Instr::Nil, span);
            }
            Some(_) => {
                self.error(span, format!("'{pname}' is not a class"));
                self.emit(Instr::Nil, span);
            }
            None => {
                let env = self.resolver.env();
                if env.is_prelude_class(pname) {
                    if let Some(i) = env.prelude_index(pname) {
                        self.emit(Instr::GetPrelude(i), span);
                        return;
                    }
                }
                if env.prelude_index(pname).is_some() {
                    self.error(span, format!("'{pname}' is not a class"));
                } else {
                    self.compile_name(pname, span);
                }
                self.emit(Instr::Nil, span);
            }
        }
    }

    /// Fields of the parents of `class` that are declared in this module: (field, owner,
    /// lock annotation). The flag is true when the chain ends without a parent from
    /// elsewhere (so the list is complete).
    fn ancestor_fields(&self, class: &str) -> (Vec<(String, String, Option<TypeRef>)>, bool) {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(class.to_owned());
        let mut current = match self.class_infos.get(class).map(|c| &c.extends) {
            Some(Some(path)) => path.clone(),
            Some(None) => return (out, true),
            None => return (out, false),
        };
        loop {
            if current.len() != 1 || !seen.insert(current[0].clone()) {
                return (out, false);
            }
            let Some(info) = self.class_infos.get(&current[0]) else {
                return (out, false);
            };
            for (field, ty) in &info.fields {
                out.push((field.clone(), current[0].clone(), ty.clone()));
            }
            match &info.extends {
                Some(path) => current = path.clone(),
                None => return (out, true),
            }
        }
    }

    /// The function `Class.<fields>` that stores the declared field defaults into a new
    /// instance (`self`); `SetField` checks the locks.
    fn compile_field_init(
        &mut self,
        class: &str,
        defaults: &[(&Ident, Option<LockType>, &Expr)],
        span: Span,
    ) -> u32 {
        self.begin_function(format!("{class}.<fields>"), true);
        for (field, lock, value) in defaults {
            self.compile_expr(value);
            if let Some(lock) = lock {
                self.static_check_only(&field.name, lock, value);
            }
            self.emit(Instr::GetLocal(0), value.span);
            let k = self.string_constant(&field.name);
            self.emit(Instr::SetField(k), value.span);
        }
        self.finish_function(0, 0, span, true)
    }

    /// Pushes `self` (a local in a method, captured in a function inside one).
    fn compile_self(&mut self, span: Span) -> bool {
        match self.resolver.resolve_read("self") {
            Ok(Some(Binding::Local(slot))) => {
                self.emit(Instr::GetLocal(slot), span);
                true
            }
            Ok(Some(Binding::Upvalue(index))) => {
                self.emit(Instr::GetUpvalue(index), span);
                true
            }
            Err(message) => {
                self.error(span, message);
                false
            }
            _ => {
                self.error(span, "'self' can only be used inside a method");
                false
            }
        }
    }

    /// Pushes `self` for `super.name`; returns the module variable of the enclosing class.
    fn compile_super_self(&mut self, span: Span) -> Option<u32> {
        let Some(ctx) = &self.class_ctx else {
            self.error(span, "'super' can only be used inside a method");
            return None;
        };
        if !ctx.has_parent {
            let message = format!(
                "'super' used in class {}, which does not extend another class",
                ctx.name
            );
            self.error(span, message);
            return None;
        }
        let var = ctx.var;
        self.compile_self(span).then_some(var)
    }

    // ---- expressions ------------------------------------------------------------------------

    /// Emits a read of `name`. Returns false (after reporting) if it cannot be resolved.
    fn compile_name(&mut self, name: &str, span: Span) -> bool {
        let result = self.resolver.resolve_read(name);
        let Some(binding) = self.check(result, span) else {
            return false;
        };
        match binding {
            Some(Binding::Local(slot)) => {
                self.emit(Instr::GetLocal(slot), span);
                true
            }
            Some(Binding::Upvalue(index)) => {
                self.emit(Instr::GetUpvalue(index), span);
                true
            }
            Some(Binding::Module(index)) => {
                self.emit(Instr::GetModule(index), span);
                true
            }
            Some(Binding::Prelude(index)) => {
                self.emit(Instr::GetPrelude(index), span);
                true
            }
            // A name the host knows (an object name, engine-api.md §2): looked up at run time.
            None if self.resolver.env().is_host_name(name) => {
                let k = self.string_constant(name);
                self.emit(Instr::GetHostName(k), span);
                true
            }
            None => {
                let message = match self.resolver.suggest(name) {
                    Some(s) => format!("undefined name '{name}' (did you mean '{s}'?)"),
                    None => format!("undefined name '{name}'"),
                };
                self.error(span, message);
                false
            }
        }
    }

    fn compile_expr_inner(&mut self, expr: &Expr) {
        let span = expr.span;
        match &expr.kind {
            ExprKind::Nil => {
                self.emit(Instr::Nil, span);
            }
            ExprKind::Bool(true) => {
                self.emit(Instr::True, span);
            }
            ExprKind::Bool(false) => {
                self.emit(Instr::False, span);
            }
            ExprKind::Int(n) => {
                let instr = match i32::try_from(*n) {
                    Ok(small) => Instr::SmallInt(small),
                    Err(_) => Instr::Const(self.constant(ConstantKey::Int(*n), Constant::Int(*n))),
                };
                self.emit(instr, span);
            }
            ExprKind::Float(f) => {
                let i = self.constant(ConstantKey::Float(f.to_bits()), Constant::Float(*f));
                self.emit(Instr::Const(i), span);
            }
            ExprKind::Str(s) => {
                let i = self.constant(ConstantKey::Str(s.clone()), Constant::Str(s.clone()));
                self.emit(Instr::Const(i), span);
            }
            ExprKind::Name(name) => {
                self.compile_name(name, span);
            }
            ExprKind::Func(func) => {
                let index = self.compile_function("<anonymous>".to_owned(), func, false);
                self.emit(Instr::Closure(index), span);
            }
            ExprKind::Unary { op, operand } => {
                self.compile_expr(operand);
                let instr = match op {
                    UnaryOp::Neg => Instr::Neg,
                    UnaryOp::BitNot => Instr::BitNot,
                    UnaryOp::Not => Instr::Not,
                };
                self.emit(instr, span);
            }
            ExprKind::Binary { .. } => {
                // Left-leaning chains (`a + b + c + ...`) are walked in a loop, so a long sum
                // does not need one stack frame per term.
                let mut chain = Vec::new();
                let mut first = expr;
                while let ExprKind::Binary { op, lhs, rhs } = &first.kind {
                    chain.push((*op, &**rhs, first.span));
                    first = lhs;
                }
                self.compile_expr(first);
                for (op, rhs, span) in chain.into_iter().rev() {
                    self.compile_expr(rhs);
                    self.emit(binary_instr(op), span);
                }
            }
            ExprKind::Logical { op, lhs, rhs } => {
                self.compile_expr(lhs);
                let jump = match op {
                    LogicalOp::And => Instr::JumpIfFalseKeep(0),
                    LogicalOp::Or => Instr::JumpIfTrueKeep(0),
                };
                let at = self.emit(jump, span);
                self.compile_expr(rhs);
                self.patch_jump(at, span);
            }
            ExprKind::Call { callee, args } => {
                if args.len() > MAX_ARGS {
                    self.error(
                        span,
                        format!("a call can pass at most {MAX_ARGS} arguments"),
                    );
                    return;
                }
                // `obj.name(args)` calls the method directly, without a bound method value.
                if let ExprKind::Field { object, name } = &callee.kind {
                    self.compile_expr(object);
                    for arg in args {
                        self.compile_expr(arg);
                    }
                    let k = self.string_constant(&name.name);
                    self.emit(Instr::Invoke(k, args.len() as u8), span);
                    return;
                }
                if let ExprKind::Super(name) = &callee.kind {
                    let Some(class_var) = self.compile_super_self(callee.span) else {
                        return;
                    };
                    for arg in args {
                        self.compile_expr(arg);
                    }
                    self.emit(Instr::GetModule(class_var), callee.span);
                    let k = self.string_constant(&name.name);
                    self.emit(Instr::SuperInvoke(k, args.len() as u8), span);
                    return;
                }
                self.compile_expr(callee);
                for arg in args {
                    self.compile_expr(arg);
                }
                self.emit(Instr::Call(args.len() as u8), span);
            }
            ExprKind::FString(parts) => {
                for part in parts {
                    match part {
                        FStringPart::Text(text) => {
                            let k = self.string_constant(text);
                            self.emit(Instr::Const(k), span);
                        }
                        FStringPart::Expr(e) => self.compile_expr(e),
                    }
                }
                let n = self.count_operand(parts.len(), span);
                self.emit(Instr::BuildString(n), span);
            }
            ExprKind::List(items) => {
                for item in items {
                    self.compile_expr(item);
                }
                let n = self.count_operand(items.len(), span);
                self.emit(Instr::NewList(n), span);
            }
            ExprKind::Map(entries) => {
                for entry in entries {
                    match &entry.key {
                        MapKey::Str(text, key_span) => {
                            let k = self.string_constant(text);
                            self.emit(Instr::Const(k), *key_span);
                        }
                        MapKey::Expr(e) => self.compile_expr(e),
                    }
                    self.compile_expr(&entry.value);
                }
                let n = self.count_operand(entries.len(), span);
                self.emit(Instr::NewMap(n), span);
            }
            ExprKind::Index { object, index } => {
                self.compile_expr(object);
                self.compile_expr(index);
                self.emit(Instr::GetIndex, span);
            }
            ExprKind::In {
                value,
                container,
                negated,
            } => {
                self.compile_expr(value);
                self.compile_expr(container);
                self.emit(Instr::In, span);
                if *negated {
                    self.emit(Instr::Not, span);
                }
            }
            ExprKind::Field { object, name } => {
                self.compile_expr(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::GetField(k), span);
            }
            ExprKind::SelfRef => {
                self.compile_self(span);
            }
            ExprKind::Super(name) => {
                if let Some(class_var) = self.compile_super_self(span) {
                    self.emit(Instr::GetModule(class_var), span);
                    let k = self.string_constant(&name.name);
                    self.emit(Instr::GetSuper(k), span);
                }
            }
            ExprKind::Is { value, ty, negated } => {
                self.compile_expr(value);
                let builtin = match ty.path.as_slice() {
                    [only] => TypeTag::from_name(&only.name),
                    _ => None,
                };
                match builtin {
                    Some(tag) => {
                        self.emit(Instr::IsType(tag), span);
                    }
                    None => {
                        // A class: any expression path (`Enemy`, later `enemy.Enemy`).
                        if !self.compile_name(&ty.path[0].name, ty.path[0].span) {
                            return;
                        }
                        for part in &ty.path[1..] {
                            let k = self.string_constant(&part.name);
                            self.emit(Instr::GetField(k), part.span);
                        }
                        self.emit(Instr::IsInstance, span);
                    }
                }
                if *negated {
                    self.emit(Instr::Not, span);
                }
            }
        }
    }
}

fn binary_instr(op: BinaryOp) -> Instr {
    match op {
        BinaryOp::Add => Instr::Add,
        BinaryOp::Sub => Instr::Sub,
        BinaryOp::Mul => Instr::Mul,
        BinaryOp::Div => Instr::Div,
        BinaryOp::IDiv => Instr::IDiv,
        BinaryOp::Mod => Instr::Mod,
        BinaryOp::Pow => Instr::Pow,
        BinaryOp::BitAnd => Instr::BitAnd,
        BinaryOp::BitOr => Instr::BitOr,
        BinaryOp::BitXor => Instr::BitXor,
        BinaryOp::Shl => Instr::Shl,
        BinaryOp::Shr => Instr::Shr,
        BinaryOp::Eq => Instr::Eq,
        BinaryOp::Ne => Instr::Ne,
        BinaryOp::Lt => Instr::Lt,
        BinaryOp::Le => Instr::Le,
        BinaryOp::Gt => Instr::Gt,
        BinaryOp::Ge => Instr::Ge,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::UpvalueDesc;
    use crate::parser::parse;

    fn env() -> CompileEnv {
        CompileEnv::new(["print", "len"])
    }

    fn compile_ok(text: &str) -> ModuleProto {
        let module = parse(SourceId(0), text).unwrap();
        match compile(&module, &env()) {
            Ok(m) => m,
            Err(d) => panic!("unexpected errors: {d:?}"),
        }
    }

    fn errors(text: &str) -> Vec<(u32, String)> {
        let module = parse(SourceId(0), text).unwrap();
        match compile(&module, &env()) {
            Ok(m) => panic!("expected errors, got\n{}", m.disassemble()),
            Err(d) => d.into_iter().map(|d| (d.loc.line, d.message)).collect(),
        }
    }

    #[test]
    fn module_code_uses_module_variables() {
        let m = compile_ok("x = 1\ny = x + 2.5\nprint(y)");
        assert_eq!(m.module_vars, vec!["x", "y"]);
        assert_eq!(
            m.main.code,
            vec![
                Instr::SmallInt(1),
                Instr::SetModule(0),
                Instr::GetModule(0),
                Instr::Const(0),
                Instr::Add,
                Instr::SetModule(1),
                Instr::GetPrelude(0),
                Instr::GetModule(1),
                Instr::Call(1),
                Instr::Pop,
                Instr::ReturnNil,
            ]
        );
        assert_eq!(m.constants, vec![Constant::Float(2.5)]);
    }

    #[test]
    fn function_locals_and_defaults() {
        let m = compile_ok("func f(a, b = a)\n  c = a + b\n  return c\nend");
        let f = &m.functions[0];
        assert_eq!((f.arity, f.required, f.local_count), (2, 1, 4));
        assert_eq!(f.local_names, vec!["", "a", "b", "c"]);
        assert_eq!(
            f.code,
            vec![
                Instr::DefaultArg(1, 2),
                Instr::GetLocal(1),
                Instr::SetLocal(2),
                Instr::GetLocal(1),
                Instr::GetLocal(2),
                Instr::Add,
                Instr::SetLocal(3),
                Instr::GetLocal(3),
                Instr::Return,
                Instr::ReturnNil,
            ]
        );
    }

    #[test]
    fn control_flow_jumps() {
        let m = compile_ok("i = 0\nwhile i < 3 do\n  if i == 1 then break end\n  i += 1\nend");
        let code = &m.main.code;
        // The backward jump of the loop goes to the condition at instruction 2.
        let back = code
            .iter()
            .enumerate()
            .find_map(|(at, i)| match i {
                Instr::Jump(o) if *o < 0 => Some(at as i64 + 1 + i64::from(*o)),
                _ => None,
            })
            .unwrap();
        assert_eq!(back, 2);
        let listing = m.disassemble();
        assert!(listing.contains("JumpIfFalse"), "{listing}");
    }

    #[test]
    fn constants_are_deduplicated() {
        let m = compile_ok("a = \"s\"\nb = \"s\"\nc = 10000000000\nd = 10000000000");
        assert_eq!(
            m.constants,
            vec![Constant::Str("s".into()), Constant::Int(10_000_000_000)]
        );
    }

    #[test]
    fn name_errors() {
        assert_eq!(
            errors("speed = 1\nprint(spead)"),
            vec![(
                2,
                "undefined name 'spead' (did you mean 'speed'?)".to_owned()
            )]
        );
        assert_eq!(
            errors("func f()\n  print(later)\n  later = 1\nend"),
            vec![(2, "undefined name 'later'".to_owned())]
        );
        assert_eq!(
            errors("const K = 1\nK = 2"),
            vec![(2, "cannot assign to constant 'K'".to_owned())]
        );
        assert_eq!(
            errors("func f()\n  var a = 1\n  var a = 2\nend"),
            vec![(3, "'a' is already declared in this function".to_owned())]
        );
        assert_eq!(
            errors("func f(a, a) end"),
            vec![(1, "duplicate parameter 'a'".to_owned())]
        );
        assert_eq!(
            errors("func f(a = 1, b) end"),
            vec![(
                1,
                "parameter 'b' needs a default value because an earlier parameter has one"
                    .to_owned()
            )]
        );
    }

    #[test]
    fn misplaced_control_flow() {
        assert_eq!(
            errors("break\ncontinue\nreturn 1"),
            vec![
                (1, "'break' outside a loop".to_owned()),
                (2, "'continue' outside a loop".to_owned()),
                (3, "'return' outside a function".to_owned()),
            ]
        );
    }

    #[test]
    fn imports_compile_to_import_instructions() {
        let m = compile_ok(
            "import \"a/enemy\"\nimport \"b\" as bee\nfrom \"c.mpl\" import X, Y as Z\n\
             class B extends enemy.Enemy end\nvar e: enemy.Enemy\nvar x: X",
        );
        let paths: Vec<&str> = m.imports.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, vec!["a/enemy", "b", "c.mpl"]);
        assert_eq!(m.module_vars, vec!["enemy", "bee", "X", "Z", "B", "e", "x"]);
        assert_eq!(m.var_index.get("Z"), Some(&3));
        let listing = m.disassemble();
        assert!(listing.contains("Import(2)"), "{listing}");
        assert!(listing.contains("ImportName("), "{listing}");
        let locks: Vec<&str> = m.type_checks.iter().map(|c| c.lock.name()).collect();
        assert_eq!(locks, vec!["enemy.Enemy", "X"]);
    }

    #[test]
    fn import_errors() {
        assert_eq!(
            errors("import \"my-mod\"\nfrom \"m\" import _secret\nvar a: enemy.E\nvar b: x.y.Z"),
            vec![
                (
                    1,
                    "'my-mod' cannot be used as a name for this module; write: import \
                     \"my-mod\" as <name>"
                        .to_owned()
                ),
                (
                    2,
                    "cannot import '_secret': names starting with '_' are private to their \
                     module"
                        .to_owned()
                ),
                (3, "unknown module 'enemy' in type 'enemy.E'".to_owned()),
                (
                    4,
                    "type 'x.y.Z' is not supported: a qualified type has the form module.Class"
                        .to_owned()
                ),
            ]
        );
        assert_eq!(
            errors("import \"m\"\nclass A extends m end\nvar v: m\nm = 1"),
            vec![
                (2, "'m' is a module, not a class".to_owned()),
                (3, "'m' is a module, not a class".to_owned()),
                (
                    4,
                    "cannot assign to 'm': imported names are constant".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn closures_capture_through_upvalues() {
        let m = compile_ok(
            "func outer()\n  n = 1\n  func mid()\n    return func() n += 1; return n end\n  end\n  return mid\nend",
        );
        // Functions are stored innermost first.
        let (inner, mid, outer) = (&m.functions[0], &m.functions[1], &m.functions[2]);
        assert_eq!(
            inner.upvalues,
            vec![UpvalueDesc {
                is_local: false,
                index: 0
            }]
        );
        assert_eq!(
            mid.upvalues,
            vec![UpvalueDesc {
                is_local: true,
                index: 1
            }]
        );
        assert!(outer.upvalues.is_empty());
        assert_eq!(
            inner.code[..4],
            [
                Instr::GetUpvalue(0),
                Instr::SmallInt(1),
                Instr::Add,
                Instr::SetUpvalue(0)
            ]
        );
    }

    #[test]
    fn for_loops_close_their_variables() {
        let m = compile_ok(
            "for i in [1] do\n  if i then continue end\n  break\nend\nprint(i2)\ni2 = 0",
        );
        let code = &m.main.code;
        // Slot 1 is the hidden iterator, slot 2 the loop variable.
        assert_eq!(m.main.local_names, vec!["", "(for)", "i"]);
        assert!(code.contains(&Instr::IterInit(1)));
        assert_eq!(
            code.iter()
                .filter(|&&i| i == Instr::CloseUpvalue(2))
                .count(),
            3,
            "continue, break and the end of the body close the variable\n{}",
            m.disassemble()
        );
        // The loop variable is not visible after the loop.
        assert_eq!(
            errors("for i in [1] do end\nfunc f() return i end"),
            vec![(2, "undefined name 'i'".to_owned())]
        );
        assert_eq!(
            errors("for a, a in [1] do end"),
            vec![(1, "duplicate loop variable 'a'".to_owned())]
        );
    }

    #[test]
    fn index_and_field_targets() {
        let m = compile_ok("xs = [1, 2]\nxs[0] += 5\nxs[0], xs[1] = xs[1], xs[0]\ny = xs.copy()");
        let listing = m.disassemble();
        assert!(listing.contains("SetIndex"), "{listing}");
        assert!(
            listing.contains("Invoke(") && listing.contains("\"copy\""),
            "{listing}"
        );
        // Two temporaries are shared by the compound and the parallel assignment.
        assert_eq!(m.main.local_names, vec!["", "(temp)", "(temp)"]);
    }

    #[test]
    fn finally_is_copied_to_every_exit() {
        let m = compile_ok(
            "func f()\n  for i in [1] do\n    try\n      if i then break end\n      return 1\n    \
             finally\n      print(i)\n    end\n  end\nend",
        );
        let f = &m.functions[0];
        let count = |want: Instr| f.code.iter().filter(|&&i| i == want).count();
        // break, return, the normal end and the error handler each run the finally block.
        assert_eq!(count(Instr::GetPrelude(0)), 4, "{}", m.disassemble());
        assert_eq!(count(Instr::TryBegin(0)), 0, "handlers are patched");
        assert_eq!(
            f.code
                .iter()
                .filter(|i| matches!(i, Instr::TryBegin(_)))
                .count(),
            1
        );
        // The handler is popped on the normal path and before break and return.
        assert_eq!(count(Instr::TryEnd), 3);
        assert_eq!(count(Instr::Throw), 1, "the error handler rethrows");
    }

    #[test]
    fn classes_compile_to_prototypes() {
        let m = compile_ok(
            "class P\n  var hp: int = 3\n  name = \"x\"\n  var tag: string\n  const K = 1\n  \
             func init(n) self.name = n end\n  func update(dt) end\nend",
        );
        let class = &m.classes[0];
        assert_eq!(class.name, "P");
        assert!(!class.has_super);
        let fields: Vec<(&str, Option<&str>)> = class
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.lock.as_ref().map(LockType::name)))
            .collect();
        assert_eq!(
            fields,
            vec![("hp", Some("int")), ("name", None), ("tag", Some("string"))]
        );
        assert_eq!(class.constants, vec!["K"]);
        let methods: Vec<&str> = class
            .methods
            .iter()
            .map(|(name, i)| {
                assert_eq!(m.functions[*i as usize].name, format!("P.{name}"));
                name.as_str()
            })
            .collect();
        assert_eq!(methods, vec!["init", "update"]);
        let init = class.field_init.map(|i| &m.functions[i as usize]).unwrap();
        assert_eq!(init.name, "P.<fields>");
        assert_eq!(init.local_names[0], "self");
        assert!(m.main.code.contains(&Instr::MakeClass(0)));
    }

    #[test]
    fn lock_checks_are_emitted_only_where_needed() {
        let m = compile_ok(
            "func f(a: int, b: any)\n  var x: int = 1\n  x = a\n  var y: float = 2\n  y = x\n  \
             var s: string = \"s\"\n  s = f\"{x}\"\n  b = 1\nend",
        );
        let f = &m.functions[0];
        let checks: Vec<&str> = f
            .code
            .iter()
            .filter_map(|i| match i {
                Instr::CheckType(c) => Some(m.type_checks[*c as usize].name.as_str()),
                _ => None,
            })
            .collect();
        // `a` in the prologue; `y` twice because an int must become a float.
        assert_eq!(checks, vec!["a", "y", "y"], "{}", m.disassemble());
    }

    #[test]
    fn warnings_do_not_fail_the_compile() {
        let m = compile_ok("class P\n  speed = 1\n  func f() self.sped = 2 end\nend");
        assert_eq!(m.warnings.len(), 1);
        assert_eq!(
            m.warnings[0].message,
            "P has no field 'sped' (did you mean 'speed'?)"
        );
    }

    #[test]
    fn nested_finally_blocks_stop_at_the_size_limit() {
        // Every level copies its finally block twice: 2^40 copies would never finish.
        let n = 40;
        let src = format!(
            "func f()\n{}x = 1\n{}end",
            "try\nfinally\n".repeat(n),
            "end\n".repeat(n)
        );
        let errs = errors(&src);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].1, "function is too large to compile");
    }
}
