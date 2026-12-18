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

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use murka_i18n::t;

use crate::ast::*;
use crate::bytecode::{
    ClassBinding, ClassLock, ClassProto, CommandSite, Constant, FieldProto, FunctionProto,
    GlobalDecl, GlobalProto, HandlerFilter, HandlerProto, ImportProto, Instr, LineTable, LockType,
    ModuleProto, TypeCheck, TypeTag,
};
use crate::diagnostic::{Diagnostic, MAX_ERRORS, limit_errors};
use crate::project::{ClassEntry, ClassResolver, FileIndex, MemberKind, own_members};
use crate::resolver::{
    Binding, CompileEnv, DeclKind, GlobalInfo, LocalVar, LockInfo, ModuleScope, Resolver,
    ValueRange, check_path_syntax, import_binding_name, is_identifier, type_text,
};
use crate::source::{SourceId, Span};

/// Maximum number of arguments in a call and parameters of a function (`Call(u8)`).
pub const MAX_ARGS: usize = 255;

/// Most instructions in one function. Duplicated `finally` blocks nested inside each other
/// grow exponentially; this stops such a program with an error instead of exhausting memory.
const MAX_CODE: usize = 1 << 22;

/// The literal an argument is written as (a negated number literal counts), if any.
fn literal_value(expr: &Expr) -> Option<crate::resolver::LiteralValue<'_>> {
    use crate::resolver::LiteralValue as L;
    Some(match &expr.kind {
        ExprKind::Str(s) => L::Str(s),
        ExprKind::Int(i) => L::Int(*i),
        ExprKind::Float(f) => L::Float(*f),
        ExprKind::Bool(b) => L::Bool(*b),
        ExprKind::Nil => L::Nil,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => match operand.kind {
            ExprKind::Int(i) => L::Int(i.checked_neg()?),
            ExprKind::Float(f) => L::Float(-f),
            _ => return None,
        },
        _ => return None,
    })
}

/// What a bare name means where it is read (`docs/scene-editor.md` §4.7: the scene editor
/// renames objects only where the compiler resolves the name to the object).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameMeaning {
    /// A local variable, parameter or captured variable.
    Local,
    /// A member of the class whose method this is (optional `self`).
    Member,
    /// A module-level name of the file (variable, function, class, import).
    Module,
    /// A `global` variable.
    Global,
    /// A built-in (`print`, `camera`, `dynamic`, ...).
    Builtin,
    /// A known object name, looked up at run time.
    Object,
    /// A known sound name.
    Sound,
    /// A known group name (`docs/m16.md` §6.5).
    Group,
    /// Nothing: an "undefined name" error.
    Undefined,
}

impl NameMeaning {
    /// "a local variable", for messages.
    pub fn describe(self) -> String {
        match self {
            NameMeaning::Local => t!(LangNameMeaningLocal),
            NameMeaning::Member => t!(LangNameMeaningMember),
            NameMeaning::Module => t!(LangNameMeaningModule),
            NameMeaning::Global => t!(LangNameMeaningGlobal),
            NameMeaning::Builtin => t!(LangNameMeaningBuiltin),
            NameMeaning::Object => t!(LangNameMeaningObject),
            NameMeaning::Sound => t!(LangNameMeaningSound),
            NameMeaning::Group => t!(LangNameMeaningGroup),
            NameMeaning::Undefined => t!(LangNameMeaningUndefined),
        }
    }
}

/// One read of a watched bare name (see [`compile_watching`]).
#[derive(Clone, Debug, PartialEq)]
pub struct NameUse {
    pub name: String,
    pub span: Span,
    pub meaning: NameMeaning,
}

/// The names [`compile_watching`] records, and what it found.
struct NameWatch {
    names: HashSet<String>,
    uses: Vec<NameUse>,
}

/// Compiles a parsed module. Returns every error found, sorted by position. Warnings of a
/// successful compile are in [`ModuleProto::warnings`].
pub fn compile(module: &Module, env: &CompileEnv) -> Result<ModuleProto, Vec<Diagnostic>> {
    compile_with(module, env, None).0
}

/// [`compile`] that also records every bare-name read of one of `names` with what the name
/// means there, in compile order (editor tools only; normal compiles record nothing). The
/// uses are returned also when the module has compile errors.
pub fn compile_watching(
    module: &Module,
    env: &CompileEnv,
    names: &HashSet<String>,
) -> (Result<ModuleProto, Vec<Diagnostic>>, Vec<NameUse>) {
    let watch = NameWatch {
        names: names.clone(),
        uses: Vec::new(),
    };
    let (result, watch) = compile_with(module, env, Some(watch));
    (result, watch.map(|w| w.uses).unwrap_or_default())
}

fn compile_with(
    module: &Module,
    env: &CompileEnv,
    watch: Option<NameWatch>,
) -> (Result<ModuleProto, Vec<Diagnostic>>, Option<NameWatch>) {
    let mut diagnostics = Vec::new();
    let own_globals = collect_own_globals(module, env, &mut diagnostics);
    let mut visible: HashSet<String> = env.globals().keys().cloned().collect();
    visible.extend(own_globals.keys().cloned());
    let mut scope = ModuleScope::collect(module, &visible, &mut diagnostics);
    // A top-level callback named like a built-in does not hide it (engine-api.md §20 L16).
    let host = env.host();
    scope.hide_functions(|name| {
        host.module_callbacks.iter().any(|c| c == name) && env.prelude_index(name).is_some()
    });
    let project = ProjectView::new(module, env);
    for (name, global) in &own_globals {
        if let Some((_, var)) = scope.lookup(name) {
            diagnostics.push(
                Diagnostic::error(
                    module.source,
                    global.span,
                    t!(LangDeclAlreadyInModule, name = name.as_str()),
                )
                .with_note(var.span.loc(module.source), t!(LangDeclFirstHere)),
            );
        }
    }
    let mut compiler = Compiler {
        source: module.source,
        resolver: Resolver::new(scope, env, visible),
        diagnostics,
        warnings: Vec::new(),
        constants: Vec::new(),
        constant_index: HashMap::new(),
        functions: Vec::new(),
        classes: Vec::new(),
        type_checks: Vec::new(),
        imports: Vec::new(),
        module_locks: HashMap::new(),
        class_infos: collect_class_infos(module, &project),
        project,
        class_ctx: None,
        states: vec![FnState {
            kind: FnKind::Main,
            ..FnState::new("<module>".to_owned())
        }],
        next_kind: FnKind::Other,
        depth: 0,
        too_deep: false,
        own_globals,
        globals: Vec::new(),
        global_index: HashMap::new(),
        handlers: Vec::new(),
        watch,
        choice_word: None,
    };
    compiler.compile_block(&module.body);
    let end = module.body.last().map_or(Span::new(1, 1, 1, 1), |s| s.span);
    compiler.emit(Instr::ReturnNil, end);

    let watch = compiler.watch.take();
    let mut diagnostics = compiler.diagnostics;
    if !diagnostics.is_empty() {
        limit_errors(&mut diagnostics);
        return (Err(diagnostics), watch);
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
        command_sites: main_state.command_sites,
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
    let proto = ModuleProto {
        source: module.source,
        main: Rc::new(main),
        functions: compiler.functions,
        constants: compiler.constants,
        module_vars,
        var_index,
        imports: compiler.imports,
        classes: compiler.classes,
        type_checks: compiler.type_checks,
        globals: compiler.globals,
        handlers: compiler.handlers,
        warnings,
    };
    (Ok(proto), watch)
}

/// A `global` declaration of the module being compiled.
struct OwnGlobal {
    is_const: bool,
    ty: Option<TypeRef>,
    span: Span,
}

/// The module's own `global` declarations (top level only, engine-api.md §15.4). Reports a
/// global declared twice in the file, a global named like a built-in, and a declaration
/// that disagrees with another file's.
fn collect_own_globals(
    module: &Module,
    env: &CompileEnv,
    diagnostics: &mut Vec<Diagnostic>,
) -> HashMap<String, OwnGlobal> {
    let mut own: HashMap<String, OwnGlobal> = HashMap::new();
    for (name, info) in GlobalInfo::collect(module) {
        if let Some(first) = own.get(&name) {
            diagnostics.push(
                Diagnostic::error(
                    module.source,
                    info.span,
                    t!(LangDeclGlobalAlreadyInFile, name = name.as_str()),
                )
                .with_note(first.span.loc(module.source), t!(LangDeclFirstHere)),
            );
            continue;
        }
        if env.prelude_index(&name).is_some() {
            diagnostics.push(Diagnostic::error(
                module.source,
                info.span,
                t!(LangDeclGlobalBuiltin, name = name.as_str()),
            ));
        }
        let other = env.globals().get(&name).and_then(|decls| {
            decls
                .iter()
                .find(|d| d.source != module.source && !d.agrees_with(&info))
        });
        if let Some(other) = other {
            diagnostics.push(
                Diagnostic::error(
                    module.source,
                    info.span,
                    t!(
                        LangDeclGlobalMismatch,
                        this = info.describe(&name),
                        other = other.describe(&name)
                    ),
                )
                .with_note(other.span.loc(other.source), t!(LangDeclOtherHere)),
            );
        }
        let ty = module.body.iter().find_map(|stmt| match &stmt.kind {
            StmtKind::Global { name: n, ty, .. } if n.span == info.span => ty.clone(),
            _ => None,
        });
        own.insert(
            name,
            OwnGlobal {
                is_const: info.is_const,
                ty,
                span: info.span,
            },
        );
    }
    own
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
/// What a function being compiled is, for the places where `every` may stand
/// (`docs/m16.md` §5.2, answer 118b) and for `break`/`continue`/`return` in its body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FnKind {
    /// A module's top-level code.
    Main,
    /// `func ready()` at the top level or in a class.
    Ready,
    /// The class-body lines (`Class.<fields>`).
    ClassBody,
    /// An engine callback that runs every frame or for every touch: `update(dt)`, ...
    Callback(&'static str),
    /// The body of an `every` block.
    Every,
    /// Any other function, method, handler or function literal.
    #[default]
    Other,
}

impl FnKind {
    /// The kind of a function declared with `name` at the top level or in a class.
    fn of_declared(name: &str) -> FnKind {
        match name {
            "ready" => FnKind::Ready,
            "update" => FnKind::Callback("update(dt)"),
            "physicsUpdate" => FnKind::Callback("physicsUpdate(dt)"),
            "draw" => FnKind::Callback("draw()"),
            "input" => FnKind::Callback("input(event)"),
            _ => FnKind::Other,
        }
    }
}

/// One class-body line that runs for each new object, in body order: a field default or
/// property line, or an `every` timer.
enum ClassInit<'a> {
    Field(&'a Ident, Option<LockType>, &'a Expr),
    Every(&'a EveryDecl),
}

struct FnState {
    name: String,
    kind: FnKind,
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
    /// The calls written without parentheses (debug information, see [`CommandSite`]).
    command_sites: Vec<CommandSite>,
}

impl FnState {
    fn new(name: String) -> Self {
        FnState {
            name,
            kind: FnKind::Other,
            code: Vec::new(),
            lines: LineTable::default(),
            loops: Vec::new(),
            tries: Vec::new(),
            block_slots: Vec::new(),
            try_depth: 0,
            error_slots: Vec::new(),
            command_sites: Vec::new(),
        }
    }
}

/// What the compiler knows in advance about a class declared in this module.
struct ClassInfo {
    /// The `extends` path, if any.
    extends: Option<Vec<String>>,
    /// The parent is the host's default base class (an engine class).
    default_parent: bool,
    /// Declared fields with their lock annotations (not the class-body lines that set
    /// inherited properties).
    fields: Vec<(String, Option<TypeRef>)>,
}

fn collect_class_infos(module: &Module, project: &ProjectView) -> HashMap<String, ClassInfo> {
    let mut infos = HashMap::new();
    for stmt in &module.body {
        if let StmtKind::Class(class) = &stmt.kind {
            let lines = project.property_lines(&class.name.name);
            let fields = class
                .members
                .iter()
                .enumerate()
                .filter_map(|(i, m)| match m {
                    ClassMember::Field { name, ty, .. }
                        if !lines.get(i).copied().unwrap_or(false) =>
                    {
                        Some((name.name.clone(), ty.clone()))
                    }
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
                    default_parent: class.extends.is_none() && project.default_base.is_some(),
                    fields,
                });
        }
    }
    infos
}

/// What the project index says about the module being compiled (engine-api.md §20 L1–L4):
/// the members of its classes, its known object and sound names, and the default base.
struct ProjectView {
    /// Every member of each class of this module (inherited and own), for optional `self`.
    members: HashMap<String, HashMap<String, MemberKind>>,
    /// Per class: the class that declares each method it has (own or inherited).
    method_owners: HashMap<String, HashMap<String, String>>,
    /// Per class, per class-body member: true for a line that sets an inherited property
    /// instead of declaring a field (engine-api.md §3.2).
    property_lines: HashMap<String, Vec<bool>>,
    /// Names bound by `from "m" import X` that are classes.
    imported_classes: HashSet<String>,
    /// Object and sound names of this file's name-defining calls (the project index has
    /// those of the other files).
    objects: HashSet<String>,
    sounds: HashSet<String>,
    groups: HashSet<String>,
    /// The host's default base class and its prelude index, when it is an engine class.
    default_base: Option<(String, u32)>,
}

impl ProjectView {
    fn new(module: &Module, env: &CompileEnv) -> Self {
        let host = env.host();
        let index = env.project();
        let local;
        let (current_path, current) = match index.file_for_source(module.source) {
            Some((path, file)) => (Some(path), file),
            None => {
                local = FileIndex::build(module, host, &mut |_| None);
                (None, &local)
            }
        };
        let resolver = ClassResolver {
            index: Some(index),
            current,
            current_path,
            host,
        };
        let mut members = HashMap::new();
        let mut method_owners = HashMap::new();
        let mut property_lines = HashMap::new();
        for stmt in &module.body {
            let StmtKind::Class(class) = &stmt.kind else {
                continue;
            };
            let entry = ClassEntry::from_decl(class);
            let mut all = resolver.inherited(&entry);
            let own = own_members(&entry, &all);
            let mut own_iter = own.iter();
            let lines: Vec<bool> = class
                .members
                .iter()
                .map(|m| match m {
                    ClassMember::Handler(_) | ClassMember::Every(_) => false,
                    _ => own_iter.next().is_some_and(|o| o.2),
                })
                .collect();
            for (name, kind, _) in own {
                all.insert(name, kind);
            }
            members.entry(class.name.name.clone()).or_insert(all);
            method_owners
                .entry(class.name.name.clone())
                .or_insert_with(|| resolver.method_owners(&entry));
            property_lines
                .entry(class.name.name.clone())
                .or_insert(lines);
        }
        let imported_classes = current
            .from_imports
            .keys()
            .filter(|bound| resolver.imported_class(bound))
            .cloned()
            .collect();
        let default_base = host.default_base.as_ref().and_then(|base| {
            let i = env.prelude_index(base)?;
            (env.is_prelude_class(base) && host.engine_class(base).is_some())
                .then(|| (base.clone(), i))
        });
        ProjectView {
            members,
            method_owners,
            property_lines,
            imported_classes,
            objects: current.objects.iter().cloned().collect(),
            sounds: current.sounds.iter().cloned().collect(),
            groups: current.groups.iter().cloned().collect(),
            default_base,
        }
    }

    fn property_lines(&self, class: &str) -> &[bool] {
        self.property_lines.get(class).map_or(&[], Vec::as_slice)
    }
}

/// The class whose methods (or field initializer) are being compiled.
struct ClassCtx {
    name: String,
    /// The module variable that holds the class (for `super`).
    var: u32,
    has_parent: bool,
    /// The fields of the class and of its parents declared in this module.
    fields: HashMap<String, Option<TypeRef>>,
    /// True when `fields` is every field there is (every parent is a class of this module);
    /// otherwise the full set is only known at run time and absent names are not checked.
    fields_complete: bool,
    /// Every member known at compile time (also from other files and the engine base):
    /// inside a method a bare member name means `self.<name>` (engine-api.md §3.3).
    members: HashMap<String, MemberKind>,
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
    t!(
        LangClassNativeClash,
        kind = member_word(kind),
        name = name,
        class = class,
        native_kind = member_word(native_kind),
        native_class = native_class
    )
}

/// The kind of a class member (`field`, `constant`, `method`, `property`) in the process
/// language.
pub(crate) fn member_word(kind: &str) -> String {
    match kind {
        "field" => t!(LangMemberField),
        "constant" => t!(LangMemberConstant),
        "method" => t!(LangMemberMethod),
        "property" => t!(LangMemberProperty),
        other => other.to_owned(),
    }
}

/// The error for a store that does not fit a lock (the same text at compile and run time).
pub(crate) fn lock_error(found: &str, name: &str, lock: &str) -> String {
    t!(
        LangLockCannotAssign,
        found = found,
        name = name,
        lock = lock
    )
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
    project: ProjectView,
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
    /// The module's own `global` declarations.
    own_globals: HashMap<String, OwnGlobal>,
    /// The globals the module uses, for [`ModuleProto::globals`].
    globals: Vec<GlobalProto>,
    global_index: HashMap<String, u32>,
    /// Top-level event handlers.
    handlers: Vec<Rc<HandlerProto>>,
    /// See [`compile_watching`].
    watch: Option<NameWatch>,
    /// The bare word being assigned to a choice property (`Move.type = hello`): the span of
    /// the word and the property, so an undefined word says what the property accepts.
    choice_word: Option<(Span, String)>,
    /// The kind of the next function [`Compiler::begin_function`] starts.
    next_kind: FnKind,
}

/// The hidden prelude native that starts an `every` timer (`docs/m16.md` §5.4): a name no
/// script can write, so the timer needs no VM instruction of its own.
pub(crate) const EVERY_NATIVE: &str = "<every>";

/// The hidden prelude native of `wait value unit` with a value that is not a number literal
/// (`wait delay ms`): `[value, unit word]` → seconds, or a `wait` error when the value is
/// not a number (the parser builds the call, see `with_time_unit`).
pub(crate) const WAIT_UNIT_NATIVE: &str = "<wait unit>";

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
            self.error(span, t!(LangLimitFunctionTooLarge));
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

    fn error_hints(&mut self, span: Span, message: impl Into<String>, hints: Vec<String>) {
        if self.diagnostics.len() > MAX_ERRORS {
            return;
        }
        self.diagnostics
            .push(Diagnostic::error(self.source, span, message).with_hints(hints));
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
                self.error(span, t!(LangLimitFunctionTooLarge));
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
            Instr::GlobalInit(global, _) => Instr::GlobalInit(global, offset),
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
            self.error(span, t!(LangLimitLiteralTooMany));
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
                self.error(ty.span, t!(LangLockNil));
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
            Some((_, DeclKind::Import)) => Err(t!(LangClassParentModule, name = name.as_str())),
            Some(_) => Err(t!(LangLockNotType, name = name.as_str())),
            None => match self.resolver.env().prelude_index(name) {
                Some(i) if self.resolver.env().is_prelude_class(name) => {
                    Ok(ClassBinding::Prelude(i))
                }
                Some(_) => Err(t!(LangLockNotType, name = name.as_str())),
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
                    Err(
                        match crate::resolver::suggest(name, candidates.iter().map(String::as_str))
                        {
                            Some(s) => t!(
                                LangLockUnknownTypeDidYouMean,
                                name = name.as_str(),
                                suggestion = s
                            ),
                            None => t!(LangLockUnknownType, name = name.as_str()),
                        },
                    )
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
            return Err(t!(LangLockQualifiedUnsupported, text = text.as_str()));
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
            Some(_) => Err(t!(LangLockNotImported, name = module.name.as_str())),
            None => Err(t!(
                LangLockUnknownModule,
                name = module.name.as_str(),
                text = text.as_str()
            )),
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
        self.emit_lock_default(lock.map(|l| &l.lock), span);
    }

    fn emit_lock_default(&mut self, lock: Option<&LockType>, span: Span) {
        let instr = match lock {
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
            self.error(span, t!(LangLexNestedTooDeeply, limit = MAX_NESTING));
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
                self.check_event_call(e);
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
                if !self.resolver.in_function() && !func.params.is_empty() {
                    let no_name = self
                        .resolver
                        .env()
                        .host()
                        .handler_events
                        .iter()
                        .any(|e| e.name == name.name && e.max_filters == 0);
                    if no_name {
                        self.error(
                            name.span,
                            t!(LangCallbackTakesNoArgs, name = name.name.as_str()),
                        );
                    }
                }
                if !self.resolver.in_function() {
                    self.check_callback_params(name, func, false);
                    self.check_callback_habit(&name.name, name.span);
                    self.next_kind = FnKind::of_declared(&name.name);
                }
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
            StmtKind::Global {
                name,
                is_const,
                ty,
                value,
            } => self.compile_global_decl(name, *is_const, ty.as_ref(), value.as_ref(), span),
            StmtKind::Tween {
                object,
                property,
                values,
            } => self.compile_tween(object, property, values, span),
            StmtKind::Handler(handler) => {
                if self.resolver.in_function() {
                    self.error(span, t!(LangParseHandlerMisplaced));
                } else if let Some(proto) = self.compile_handler(handler, None) {
                    self.handlers.push(Rc::new(proto));
                }
            }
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
                self.warn_function_condition(cond);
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
            StmtKind::Every(every) => self.compile_every(every, span, false),
            StmtKind::Return(value) => {
                if !self.resolver.in_function() {
                    self.error(span, t!(LangFlowReturnOutside));
                    return;
                }
                if self.state().kind == FnKind::Every {
                    self.error_hints(span, t!(LangCompileEveryReturn), crate::docs::every_hints());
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
                    if self.state().kind == FnKind::Every {
                        // Stops the timer: the run returns `true` (§5.4).
                        self.emit(Instr::True, span);
                        self.exit_tries(0, span);
                        self.emit(Instr::Return, span);
                        return;
                    }
                    self.error(span, t!(LangFlowBreakOutside));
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
                    if self.state().kind == FnKind::Every {
                        // Ends this run; the timer goes on.
                        self.exit_tries(0, span);
                        self.emit(Instr::ReturnNil, span);
                        return;
                    }
                    self.error(span, t!(LangFlowContinueOutside));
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

    /// `func update(dt, x)`, `func draw(dt)`: an engine callback that cannot take the
    /// arguments the engine passes is an error at its header (it would fail on every
    /// frame, without a source position).
    fn check_callback_params(&mut self, name: &Ident, func: &Function, method: bool) {
        let host = self.resolver.env().host();
        let Some(sig) = host
            .callback_params
            .iter()
            .find(|c| c.name == name.name && (c.on_objects || !method))
        else {
            return;
        };
        let given = sig.params.len();
        let required = func.params.iter().filter(|p| p.default.is_none()).count();
        if required <= given && given <= func.params.len() {
            return;
        }
        let header = sig.header();
        let message = match given {
            0 => t!(
                LangCallbackTakesNone,
                name = sig.name.as_str(),
                header = header
            ),
            1 => t!(
                LangCallbackTakesOne,
                name = sig.name.as_str(),
                header = header
            ),
            n => t!(
                LangCallbackTakesMany,
                name = sig.name.as_str(),
                count = n,
                header = header
            ),
        };
        let hints = vec![format!(
            "note: {}",
            t!(
                LangCallbackNote,
                name = sig.name.as_str(),
                params = sig.params.join(", ")
            )
        )];
        let span = func
            .params
            .first()
            .map_or(name.span, |p| name.span.to(p.name.span));
        self.error_hints(span, message, hints);
    }

    /// `if random.float then`: a built-in function without `()` is a value that is
    /// always true (warned, `docs/murkapl.md` §22.1). Looks through `not`, `and`, `or`.
    fn warn_function_condition(&mut self, cond: &Expr) {
        match &cond.kind {
            ExprKind::Logical { lhs, rhs, .. } => {
                self.warn_function_condition(lhs);
                self.warn_function_condition(rhs);
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => self.warn_function_condition(operand),
            _ => self.warn_function_value(cond),
        }
    }

    /// Warns when `expr` is a built-in function used as a value where a value is expected
    /// (a condition, an operand, the list of a `for` loop): `random.float` instead of
    /// `random.float()`. Only names that surely mean the built-in count.
    fn warn_function_value(&mut self, expr: &Expr) {
        let Some(path) = crate::project::callee_path(expr) else {
            return;
        };
        if path.len() > 2 {
            return;
        }
        let key = path.join(".");
        let Some(arity) = self.resolver.env().host().functions.get(&key).copied() else {
            return;
        };
        if !self.means_prelude(path[0]) {
            return;
        }
        let call = if arity.min == 0 {
            format!("{key}()")
        } else {
            format!("{key}(...)")
        };
        self.warn(
            expr.span,
            t!(
                LangWarnFunctionValue,
                name = key.as_str(),
                call = call.as_str()
            ),
        );
    }

    fn compile_if(&mut self, branches: &[(Expr, Block)], else_body: Option<&[Stmt]>, span: Span) {
        let mut end_jumps = Vec::new();
        for (i, (cond, body)) in branches.iter().enumerate() {
            self.warn_function_condition(cond);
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
        match self.resolver.module.lookup_declared(name) {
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
                t!(LangFlowDuplicateLoopVar, name = vars[1].name.as_str()),
            );
            return;
        }
        // The iterable is evaluated before the loop variables exist (`for i in i` reads the
        // outer `i`).
        self.warn_function_value(iterable);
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
                t!(LangImportBadName, name = name.as_str(), path = path),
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
                    t!(LangImportPrivateName, name = name.name.as_str()),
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
        if let [target] = targets {
            if let Some(property) = self.implicit_self_smooth(target) {
                let span = target.span.to(values[values.len() - 1].span);
                if values.len() < 2 {
                    return self.error_hints(
                        span,
                        t!(LangParseSmoothNeedsValues),
                        crate::docs::smooth_hints(),
                    );
                }
                let object = Expr {
                    kind: ExprKind::SelfRef,
                    span: property.span,
                };
                return self.compile_tween(&object, &property, values, span);
            }
        }
        if let ([target], [_, _, ..]) = (targets, values) {
            // One target and several values: the values are stored as one list
            // (engine-api.md §4.1), so `size = 100, 500` is `size = [100, 500]`.
            let span = values[0].span.to(values[values.len() - 1].span);
            // A newline after `,` is ignored (§2.6), so a trailing `,` swallows the next
            // line; warn when that line is not indented deeper than this statement.
            for pair in values.windows(2) {
                if pair[1].span.line > pair[0].span.end_line && pair[1].span.col <= target.span.col
                {
                    self.warn(pair[1].span, t!(LangWarnValueListContinues));
                    break;
                }
            }
            let list = Expr {
                kind: ExprKind::List(values.to_vec()),
                span,
            };
            self.compile_expr(&list);
            self.store_target(target, Some(&list));
            return;
        }
        if targets.len() == 1 && values.len() == 1 {
            // `Cat.body.shape = box`: the bare word is the text (`docs/m16.md` §2).
            let path = target_path(&targets[0]);
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            if self.check_property_word_typo(&path, &values[0]) {
                return;
            }
            let value = self.property_word_value(&path, &values[0]);
            // The right-hand side is evaluated first, then the target's object and index.
            self.choice_word = self.choice_word_of(&targets[0], &value);
            self.compile_expr(&value);
            self.choice_word = None;
            self.store_target(&targets[0], Some(&value));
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

    /// `Move.type = hello`: the value is one bare word and the property takes choice words
    /// ([`HostInfo::choice_hints`]).
    fn choice_word_of(&self, target: &Expr, value: &Expr) -> Option<(Span, String)> {
        let (ExprKind::Field { name, .. }, ExprKind::Name(_)) = (&target.kind, &value.kind) else {
            return None;
        };
        let host = self.resolver.env().host();
        host.choice_hints
            .contains_key(&name.name)
            .then(|| (value.span, name.name.clone()))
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
            ExprKind::Global(name) => {
                if self.check_global_exists(name) {
                    self.store_global(&name.name, target.span, value);
                }
            }
            ExprKind::Index { object, index } => {
                if self.reject_object_index_store(target.span, object) {
                    return;
                }
                self.compile_expr(object);
                self.compile_expr(index);
                self.emit(Instr::SetIndex, target.span);
            }
            ExprKind::Field { object, name } => {
                if matches!(object.kind, ExprKind::SelfRef) {
                    self.check_self_field(name, value);
                }
                self.check_module_member(object, name);
                let key = self.range_key(object, &name.name);
                self.check_range(&key, value);
                self.compile_member_object(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::SetField(k), target.span);
            }
            // The parser only accepts the forms above.
            _ => self.error(target.span, "internal error: invalid assignment target"),
        }
    }

    /// The key of `object.name` in [`HostInfo::property_ranges`]: `module.name` for an
    /// engine module (`game.timeScale`), `part.name` after a part (`obj.color.r`), else the
    /// property name.
    fn range_key(&self, object: &Expr, name: &str) -> String {
        match &object.kind {
            ExprKind::Name(module)
                if self
                    .resolver
                    .env()
                    .host()
                    .native_classes
                    .get(module)
                    .is_some_and(|i| i.module) =>
            {
                format!("{module}.{name}")
            }
            ExprKind::Field { name: part, .. } => format!("{}.{name}", part.name),
            _ => name.to_owned(),
        }
    }

    /// L15 (engine-api.md §4.3): a number literal out of an engine property's range is an
    /// error (`alpha = 150`). Values computed at run time are clamped instead.
    fn check_range(&mut self, key: &str, value: Option<&Expr>) {
        let Some(value) = value else { return };
        let items: Vec<&Expr> = match &value.kind {
            ExprKind::List(items) => items.iter().collect(),
            _ => vec![value],
        };
        self.check_range_items(key, &items);
    }

    /// [`Compiler::check_range`] for the values of a list (`color = 300, 0, 0`, the targets
    /// of a smooth change).
    fn check_range_items(&mut self, key: &str, items: &[&Expr]) {
        let Some(ranges) = self.resolver.env().host().property_ranges.get(key).cloned() else {
            return;
        };
        self.check_literals(&format!("'{key}'"), &ranges, items);
    }

    /// Reports the number literals among `items` that are out of `ranges` (one range for
    /// every item, or one per position). `what` names the target in the message.
    fn check_literals(&mut self, what: &str, ranges: &[ValueRange], items: &[&Expr]) {
        fn literal(e: &Expr) -> Option<f64> {
            match &e.kind {
                ExprKind::Int(i) => Some(*i as f64),
                ExprKind::Float(f) => Some(*f),
                ExprKind::Unary {
                    op: UnaryOp::Neg,
                    operand,
                } => literal(operand).map(|v| -v),
                _ => None,
            }
        }
        let mut problems = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let range = if ranges.len() == 1 {
                ranges.first()
            } else {
                ranges.get(i)
            };
            if let (Some(range), Some(v)) = (range, literal(item)) {
                if !range.contains(v) {
                    problems.push((
                        item.span,
                        t!(
                            LangRangeOutOfRange,
                            value = crate::value::format_float(v).trim_end_matches(".0"),
                            what = what,
                            range = range.describe()
                        ),
                    ));
                }
            }
        }
        for (span, message) in problems {
            self.error(span, message);
        }
    }

    /// A call the host declares an error ([`HostInfo::call_errors`]), when the path starts
    /// at a built-in (an engine module not hidden by a variable).
    fn check_call_error(&mut self, callee: &Expr) {
        let errors = &self.resolver.env().host().call_errors;
        if errors.is_empty() {
            return;
        }
        let Some(path) = crate::project::callee_path(callee) else {
            return;
        };
        let Some(message) = errors.get(&path.join(".")).cloned() else {
            return;
        };
        if matches!(
            self.resolver.resolve_read(path[0]),
            Ok(Some(Binding::Prelude(_)))
        ) {
            // A word that a documented member lists as an alias (`create.Image` for
            // `create.Picture`): its usage, as for the run-time error.
            let docs = &self.resolver.env().host().docs;
            let (module, member) = path.split_at(path.len() - 1);
            let meant: Vec<&crate::docs::Doc> = docs
                .members(&module.join("."))
                .into_iter()
                .filter(|d| d.aliases.iter().any(|a| *a == member[0]))
                .collect();
            let hints = crate::docs::suggestion_hints(&meant);
            self.error_hints(callee.span, message, hints);
        }
    }

    /// True if a bare `name` here surely means the built-in of that name (no local, no
    /// member of `self`, no module variable or global).
    fn means_prelude(&mut self, name: &str) -> bool {
        matches!(self.resolver.resolve_local(name), Ok(None))
            && self.self_member(name).is_none()
            && matches!(
                self.resolver.resolve_read(name),
                Ok(Some(Binding::Prelude(_)))
            )
    }

    /// The members of `name` when it is a built-in module (`math`) or an engine module
    /// whose members are all known (`camera`, not `create`); `None` otherwise.
    fn known_module_members(&self, name: &str) -> Option<Vec<String>> {
        let host = self.resolver.env().host();
        if let Some(members) = host.builtin_modules.get(name) {
            return Some(members.clone());
        }
        let info = host.native_classes.get(name)?;
        if !info.module || info.dynamic_members {
            return None;
        }
        Some(
            info.properties
                .iter()
                .map(|(p, _)| p)
                .chain(&info.methods)
                .chain(&info.constants)
                .cloned()
                .collect(),
        )
    }

    /// True if `name` is a module of the prelude (built-in or engine).
    fn is_module_name(&self, name: &str) -> bool {
        let host = self.resolver.env().host();
        host.builtin_modules.contains_key(name)
            || host
                .native_classes
                .get(name)
                .is_some_and(|i| i.module && !i.callable)
    }

    /// `math.rond` / `camera.zom`: an unknown member of a module whose members are all
    /// known is a compile error with the close matches and their usage.
    fn check_module_member(&mut self, object: &Expr, name: &Ident) {
        let ExprKind::Name(module) = &object.kind else {
            return;
        };
        let Some(members) = self.known_module_members(module) else {
            self.check_sound_module_mistake(module, name);
            self.check_group_module_member(module, name);
            return;
        };
        if members.contains(&name.name) || !self.means_prelude(module) {
            return;
        }
        let docs = &self.resolver.env().host().docs;
        if let Some(doc) = docs.mistake(module, &name.name) {
            // `math.pow` → `a ** b`.
            let message = t!(
                LangModuleNoMemberSummary,
                path = module,
                name = name.name.as_str(),
                summary = doc.summary_text()
            );
            self.error_hints(name.span, message, crate::docs::mistake_hints(doc));
            return;
        }
        let key = |m: &str| format!("{module}.{m}");
        let close =
            crate::docs::close_matches(&name.name, members.iter().map(String::as_str), |c| {
                docs.get(&key(c))
                    .is_some_and(|d| d.aliases.contains(&name.name.as_str()))
            });
        let found: Vec<&crate::docs::Doc> =
            close.iter().filter_map(|c| docs.get(&key(c))).collect();
        let mut hints = if found.is_empty() {
            docs.hints(module)
        } else {
            crate::docs::suggestion_hints(&found)
        };
        hints.extend(crate::lookalike::note(&name.name, close.iter().copied()));
        let message = match close.first() {
            Some(s) => t!(
                LangModuleNoMemberDidYouMean,
                path = module,
                name = name.name.as_str(),
                suggestion = s
            ),
            None => t!(LangModuleNoMember, path = module, name = name.name.as_str()),
        };
        self.error_hints(name.span, message, hints);
    }

    /// `audio.playSound`: the sound module's members are sound names, so only documented
    /// mistakes that are no known sound are compile errors (`murka check` finds them).
    fn check_sound_module_mistake(&mut self, module: &str, name: &Ident) {
        let host = self.resolver.env().host();
        if host.sound_module.as_deref() != Some(module) || self.is_sound(&name.name) {
            return;
        }
        let Some(doc) = host.docs.mistake(module, &name.name) else {
            return;
        };
        if !self.means_prelude(module) {
            return;
        }
        let message = t!(
            LangModuleNoMemberSummary,
            path = module,
            name = name.name.as_str(),
            summary = doc.summary_text()
        );
        self.error_hints(name.span, message, crate::docs::mistake_hints(doc));
    }

    /// The argument count of a call of a built-in function (`print`, `math.round`,
    /// `create.Text`) that surely means the built-in, with its usage.
    fn check_call_arity(&mut self, callee: &Expr, argc: usize, span: Span) {
        let Some(path) = crate::project::callee_path(callee) else {
            return;
        };
        if path.len() > 2 {
            return;
        }
        let key = path.join(".");
        let host = self.resolver.env().host();
        let Some(arity) = host.functions.get(&key).copied() else {
            return;
        };
        // A call with several forms (`create.Picture` with 4 or 6 arguments) takes only
        // their counts, not everything between.
        let counts = host.docs.get(&key).and_then(|d| d.arg_counts());
        let accepted = match &counts {
            Some(counts) => counts.contains(&argc),
            None => arity.accepts(argc),
        };
        if accepted || !self.means_prelude(path[0]) {
            return;
        }
        let message = match &counts {
            Some(counts) => crate::docs::wrong_count_message(&key, counts, argc),
            None => match crate::vm::check_arity(
                &key,
                argc,
                arity.min.into(),
                arity.max.map(usize::from),
            ) {
                Err(message) => message,
                Ok(()) => return,
            },
        };
        let docs = &self.resolver.env().host().docs;
        let too_many = arity.max.is_some_and(|m| argc > usize::from(m));
        let hints = docs
            .get(&key)
            .map(|d| crate::docs::call_hints(docs, d, too_many, None))
            .unwrap_or_default();
        self.error_hints(span, message, hints);
    }

    /// [`HostInfo::literal_args`]: a literal argument the host rejects (`load.font` of a
    /// file the project does not have) is an error at the call, with the run-time message
    /// and hints.
    fn check_literal_args(&mut self, callee: &Expr, args: &[Expr], span: Span) {
        if self.resolver.env().host().literal_args.is_empty() {
            return;
        }
        let Some(path) = crate::project::callee_path(callee) else {
            return;
        };
        let key = path.join(".");
        let Some(check) = self.resolver.env().host().literal_args.get(&key).cloned() else {
            return;
        };
        let Some(first) = check.arg.checked_sub(1) else {
            return;
        };
        let last = if check.rest {
            args.len()
        } else {
            first.saturating_add(1).min(args.len())
        };
        if !self.means_prelude(path[0]) {
            return;
        }
        if let Some(typed) = &check.typed {
            for (i, arg) in args.iter().enumerate() {
                let Some(literal) = literal_value(arg) else {
                    continue;
                };
                if let Some((message, extra)) = typed(i + 1, &literal) {
                    let docs = &self.resolver.env().host().docs;
                    let mut hints = docs
                        .get(&key)
                        .map(|d| crate::docs::call_hints(docs, d, false, None))
                        .unwrap_or_default();
                    hints.extend(extra);
                    hints.truncate(crate::docs::MAX_HINT_LINES);
                    self.error_hints(arg.span, message, hints);
                }
            }
        }
        if first >= last {
            return;
        }
        let mut texts: Vec<&str> = Vec::new();
        for arg in &args[first..last] {
            match &arg.kind {
                ExprKind::Str(text) => texts.push(text),
                ExprKind::List(items) if check.lists => {
                    texts.extend(items.iter().filter_map(|item| match &item.kind {
                        ExprKind::Str(text) => Some(text.as_str()),
                        _ => None,
                    }));
                }
                _ => {}
            }
        }
        for text in texts {
            let Some((message, extra)) = (check.check)(text) else {
                continue;
            };
            let docs = &self.resolver.env().host().docs;
            let mut hints = docs
                .get(&key)
                .map(|d| crate::docs::call_hints(docs, d, false, None))
                .unwrap_or_default();
            hints.extend(extra);
            hints.truncate(crate::docs::MAX_HINT_LINES);
            self.error_hints(span, message, hints);
        }
    }

    /// `random(1, 6)`: a module is not a function.
    fn check_module_call(&mut self, name: &str, span: Span) -> bool {
        if !self.is_module_name(name) || !self.means_prelude(name) {
            return false;
        }
        let docs = &self.resolver.env().host().docs;
        let hints = match docs.get(name) {
            Some(d) => crate::docs::usage_hints(docs, d),
            None => {
                let members = docs.members(name);
                let shown: Vec<&crate::docs::Doc> = members.iter().take(3).copied().collect();
                crate::docs::suggestion_hints(&shown)
            }
        };
        self.error_hints(span, t!(LangCallModuleNotFunction, name = name), hints);
        true
    }

    /// L15 for the arguments of a built-in function with ranges (`RGB(300, 0, 0)`), when the
    /// bare name `name` means the built-in here.
    fn check_call_ranges(&mut self, name: &str, args: &[Expr]) {
        let Some(ranges) = self.resolver.env().host().call_ranges.get(name).cloned() else {
            return;
        };
        if !matches!(
            self.resolver.resolve_read(name),
            Ok(Some(Binding::Prelude(_)))
        ) {
            return;
        }
        let items: Vec<&Expr> = args.iter().collect();
        self.check_literals(&format!("{name}()"), &ranges, &items);
    }

    /// Compile-time checks of `self.name = value` in a method: a warning for a field the
    /// class does not declare (a runtime error, §9.1) and an error for a value that never
    /// fits the field's lock.
    fn check_self_field(&mut self, name: &Ident, value: Option<&Expr>) {
        let Some(ctx) = &self.class_ctx else {
            return;
        };
        if !ctx.fields_complete {
            return;
        }
        let fields = &ctx.fields;
        match fields.get(&name.name) {
            None => {
                let message =
                    match crate::resolver::suggest(&name.name, fields.keys().map(String::as_str)) {
                        Some(s) => t!(
                            LangWarnNoFieldDidYouMean,
                            class = ctx.name.as_str(),
                            name = name.name.as_str(),
                            suggestion = s
                        ),
                        None => t!(
                            LangWarnNoField,
                            class = ctx.name.as_str(),
                            name = name.name.as_str()
                        ),
                    };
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
        if self.class_ctx.is_some() && self.store_self_member(name, span, value) {
            return;
        }
        let binding = match self.resolver.resolve_assign(name) {
            Ok(binding) => binding,
            Err(message) => return self.error(span, message),
        };
        let lock = match binding {
            Binding::Module(i) => self.module_lock(i),
            Binding::Global => None,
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
            Binding::Global => self.store_global(name, span, value),
            Binding::Prelude(_) => self.error(
                span,
                format!("internal error: cannot store to prelude '{name}'"),
            ),
        }
    }

    /// Inside a method, a store into a bare name that is no local: a member is set on
    /// `self` (engine-api.md §3.3), and a built-in name is an error. Returns true if it
    /// handled the store (or reported an error).
    fn store_self_member(&mut self, name: &str, span: Span, value: Option<&Expr>) -> bool {
        match self.resolver.resolve_local(name) {
            Ok(None) => {}
            // A local, or an error that the normal path reports.
            _ => return false,
        }
        let member = self
            .class_ctx
            .as_ref()
            .and_then(|c| c.members.get(name))
            .copied();
        let member_word = member.is_some() && self.resolver.env().is_member_word(name);
        if self.resolver.env().prelude_index(name).is_some() && !member_word {
            // A module variable or a global of that name hides the built-in: store there.
            if self.resolver.module.lookup(name).is_some() || self.resolver.is_global(name) {
                return false;
            }
            let message = match member {
                Some(_) => t!(LangAssignBuiltinMember, name = name),
                None => t!(LangAssignBuiltin, name = name),
            };
            self.error(span, message);
            return true;
        }
        let Some(kind) = member else {
            return false;
        };
        let class = self.class_ctx.as_ref().map_or("", |c| c.name.as_str());
        let owner = self
            .project
            .method_owners
            .get(class)
            .and_then(|m| m.get(name))
            .map_or(class, String::as_str);
        let problem = match kind {
            k if k.is_method() => Some(t!(LangAssignMethod, name = name, owner = owner)),
            k if k.is_constant() => Some(t!(LangAssignConst, name = name)),
            MemberKind::Property { settable: false } => {
                Some(t!(LangAssignReadOnlyProperty, name = name, class = class))
            }
            _ => None,
        };
        if let Some(message) = problem {
            self.error(span, message);
            return true;
        }
        if kind == MemberKind::Field {
            let ident = Ident {
                name: name.to_owned(),
                span,
            };
            self.check_self_field(&ident, value);
        } else {
            self.check_range(name, value);
        }
        if self.compile_self(span) {
            let k = self.string_constant(name);
            self.emit(Instr::SetField(k), span);
        }
        true
    }

    /// `alpha.smooth` in a method, where `alpha` is a member: a smooth change of
    /// `self.alpha` (engine-api.md §8). Returns the property.
    fn implicit_self_smooth(&mut self, target: &Expr) -> Option<Ident> {
        let ExprKind::Field { object, name } = &target.kind else {
            return None;
        };
        let ExprKind::Name(property) = &object.kind else {
            return None;
        };
        (name.name == "smooth" && self.is_self_member_name(property)).then(|| Ident {
            name: property.clone(),
            span: object.span,
        })
    }

    fn compile_compound_assign(&mut self, target: &Expr, op: BinaryOp, value: &Expr, span: Span) {
        if self.implicit_self_smooth(target).is_some() {
            return self.error(target.span, t!(LangParseSmoothAssign));
        }
        match &target.kind {
            ExprKind::Global(name) => {
                if !self.compile_global_ref(name) {
                    return;
                }
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.store_global(&name.name, target.span, None);
            }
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
                if self.reject_object_index_store(target.span, object) {
                    return;
                }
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
                self.compile_member_object(object);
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
        let kind = std::mem::take(&mut self.next_kind);
        self.states.push(FnState {
            kind,
            ..FnState::new(name)
        });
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
            command_sites: state.command_sites,
        };
        let index = u32::try_from(self.functions.len()).unwrap_or(u32::MAX);
        self.functions.push(Rc::new(proto));
        index
    }

    /// Compiles a function body into a new prototype and returns its index.
    fn compile_function(&mut self, name: String, func: &Function, is_method: bool) -> u32 {
        self.compile_function_with(name, func, is_method, false)
    }

    /// Compiles a function; with `hidden_event`, the first parameter is the hidden `event`
    /// of event handlers (engine-api.md §7.1), optional so scripts may call such a method
    /// without it.
    fn compile_function_with(
        &mut self,
        name: String,
        func: &Function,
        is_method: bool,
        hidden_event: bool,
    ) -> u32 {
        self.begin_function(name, is_method);
        if hidden_event {
            let result = self.resolver.declare_local("event", false, None);
            self.check(result, func.span);
        }
        if func.params.len() > MAX_ARGS {
            self.error(func.span, t!(LangLimitParams, max = MAX_ARGS));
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
                        t!(LangDeclDuplicateParam, name = param.name.name.as_str()),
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
                    t!(LangDeclParamNeedsDefault, name = param.name.name.as_str()),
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
        let arity =
            u16::try_from(func.params.len() + usize::from(hidden_event)).unwrap_or(u16::MAX);
        self.finish_function(arity, required, end, is_method)
    }

    // ---- classes ----------------------------------------------------------------------------

    /// `class Name [extends Parent] ... end` (§9): pushes the parent and the constants, then
    /// `MakeClass` builds the class from its prototype; methods and the field initializer
    /// are separate functions. A class without `extends` gets the host's default base
    /// (engine-api.md §3.1).
    fn compile_class(&mut self, class: &ClassDecl, span: Span) {
        let name = class.name.name.clone();
        let Some((class_var, _)) = self.resolver.module.lookup(&name) else {
            self.error(
                class.name.span,
                format!("internal error: class '{name}' was not collected"),
            );
            return;
        };
        let lines = self.project.property_lines(&name).to_vec();
        let is_line = |i: usize| lines.get(i).copied().unwrap_or(false);
        let default_base = match &class.extends {
            Some(_) => None,
            None => self.project.default_base.clone(),
        };
        self.check_class_members(class, &lines);
        self.check_native_clashes(class, &lines, default_base.as_ref().map(|b| b.0.as_str()));
        self.check_property_lines(class, &lines);
        if let Some(parent) = &class.extends {
            self.compile_parent(class, parent);
        } else if let Some((_, i)) = &default_base {
            self.emit(Instr::GetPrelude(*i), class.name.span);
        }
        let has_parent = class.extends.is_some() || default_base.is_some();
        let (inherited, complete) = self.ancestor_fields(&name);
        let mut reported = HashSet::new();
        for (i, member) in class.members.iter().enumerate() {
            if let ClassMember::Field { name: field, .. } = member {
                if is_line(i) {
                    continue;
                }
                let clash = inherited.iter().find(|(f, _, _)| *f == field.name);
                // A duplicate in this class body was reported already.
                if let Some((_, owner, _)) = clash.filter(|_| reported.insert(&field.name)) {
                    let message = t!(
                        LangDeclFieldInParent,
                        name = field.name.as_str(),
                        owner = owner.as_str()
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

        // Field defaults and class-body property lines run in body order (§3.2).
        let mut fields = Vec::new();
        let mut defaults = Vec::new();
        for (i, member) in class.members.iter().enumerate() {
            if let ClassMember::Field {
                name: field,
                ty,
                value,
                ..
            } = member
            {
                if is_line(i) {
                    if let Some(value) = value {
                        self.check_range(&field.name, Some(value));
                        defaults.push(ClassInit::Field(field, None, value));
                    }
                    continue;
                }
                let lock = ty.as_ref().and_then(|t| self.resolve_lock(t, true));
                fields.push(FieldProto {
                    name: field.name.clone(),
                    lock: lock.clone(),
                });
                if let Some(value) = value {
                    defaults.push(ClassInit::Field(field, lock, value));
                }
            } else if let ClassMember::Every(every) = member {
                // A timer of each object, started with the class-body lines (§5.2).
                defaults.push(ClassInit::Every(every));
            }
        }

        let all_fields = {
            let mut all: HashMap<String, Option<TypeRef>> = inherited
                .into_iter()
                .map(|(field, _, ty)| (field, ty))
                .collect();
            for (i, member) in class.members.iter().enumerate() {
                if let ClassMember::Field { name, ty, .. } = member {
                    if !is_line(i) {
                        all.insert(name.name.clone(), ty.clone());
                    }
                }
            }
            all
        };
        let members = self.project.members.get(&name).cloned().unwrap_or_default();
        let saved = self.class_ctx.replace(ClassCtx {
            name: name.clone(),
            var: class_var,
            has_parent,
            fields: all_fields,
            fields_complete: complete,
            members,
        });
        let mut methods = Vec::new();
        let mut handlers = Vec::new();
        for member in &class.members {
            match member {
                ClassMember::Method { name: method, func } => {
                    self.check_renamed_method(&method.name, method.span);
                    self.check_callback_habit(&method.name, method.span);
                    self.check_callback_params(method, func, true);
                    // `func pressed()` in a class: an engine callback with the hidden
                    // `event` parameter (engine-api.md §7.1).
                    let hidden_event =
                        func.params.is_empty() && self.is_handler_event(&method.name);
                    self.next_kind = FnKind::of_declared(&method.name);
                    let index = self.compile_function_with(
                        format!("{name}.{}", method.name),
                        func,
                        true,
                        hidden_event,
                    );
                    methods.push((method.name.clone(), index));
                }
                ClassMember::Handler(handler) => {
                    if let Some(proto) = self.compile_handler(handler, Some(&name)) {
                        handlers.push(Rc::new(proto));
                    }
                }
                ClassMember::Field { .. } | ClassMember::Const { .. } | ClassMember::Every(_) => {}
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
            has_super: has_parent,
            fields,
            field_init,
            methods,
            constants,
            handlers,
        });
        self.emit(Instr::MakeClass(index), span);
        self.store_module(&name, class.name.span, span);
    }

    /// Class-body lines that set a member which is not a property (engine-api.md §3.2).
    fn check_property_lines(&mut self, class: &ClassDecl, lines: &[bool]) {
        let Some(members) = self.project.members.get(&class.name.name) else {
            return;
        };
        let mut errors = Vec::new();
        for (i, member) in class.members.iter().enumerate() {
            let ClassMember::Field { name, .. } = member else {
                continue;
            };
            if !lines.get(i).copied().unwrap_or(false) {
                // A part line whose property the class does not have (`look.flipX = 1`).
                if let Some((head, _)) = name.name.split_once('.') {
                    errors.push((
                        name.span,
                        t!(
                            LangClassBodyNotProperty,
                            name = name.name.as_str(),
                            head = head,
                            class = class.name.name.as_str()
                        ),
                    ));
                }
                continue;
            }
            // `collision = ...` beside the handler `func collision(other)`: the line sets
            // the engine property (an event method is never read as a member).
            let event = self
                .resolver
                .env()
                .host()
                .handler_events
                .iter()
                .any(|e| e.name == name.name);
            let message = match members.get(&name.name) {
                Some(k) if k.is_method() && event => continue,
                Some(k) if k.is_method() => {
                    t!(LangClassBodyIsMethod, name = name.name.as_str())
                }
                Some(k) if k.is_constant() => {
                    t!(LangClassBodyIsConstant, name = name.name.as_str())
                }
                Some(MemberKind::Property { settable: false }) => {
                    t!(LangClassBodyIsReadOnly, name = name.name.as_str())
                }
                _ => continue,
            };
            errors.push((name.span, message));
        }
        for (span, message) in errors {
            self.error(span, message);
        }
    }

    /// Two members of one class body with the same name (lines that set an inherited
    /// property may repeat).
    fn check_class_members(&mut self, class: &ClassDecl, lines: &[bool]) {
        let mut seen = HashSet::new();
        for (i, member) in class.members.iter().enumerate() {
            if lines.get(i).copied().unwrap_or(false) {
                continue;
            }
            let name = match member {
                ClassMember::Field { name, .. }
                | ClassMember::Const { name, .. }
                | ClassMember::Method { name, .. } => name,
                // Handlers are table entries and timers have no names.
                ClassMember::Handler(_) | ClassMember::Every(_) => continue,
            };
            if !seen.insert(name.name.as_str()) {
                let message = t!(
                    LangDeclAlreadyInClass,
                    name = name.name.as_str(),
                    class = class.name.name.as_str()
                );
                self.error(name.span, message);
            }
        }
    }

    /// Members of a class that directly extends an engine class known at compile time may
    /// not reuse the engine class's property names, and fields and constants may not reuse
    /// its method names (§9.3); methods may override engine methods. Other cases (a parent
    /// from another module) are checked when the class is created.
    fn check_native_clashes(&mut self, class: &ClassDecl, lines: &[bool], default: Option<&str>) {
        let env = self.resolver.env();
        let pname = match (&class.extends, default) {
            (Some(parent), _) => {
                let [pname] = parent.path.as_slice() else {
                    return;
                };
                if self.resolver.module.lookup(&pname.name).is_some()
                    || !env.is_prelude_class(&pname.name)
                {
                    return;
                }
                pname.name.as_str()
            }
            (None, Some(base)) => base,
            (None, None) => return,
        };
        let Some(info) = env.host().native_classes.get(pname) else {
            return;
        };
        for (i, member) in class.members.iter().enumerate() {
            if lines.get(i).copied().unwrap_or(false) {
                continue;
            }
            let (kind, name) = match member {
                ClassMember::Field { name, .. } => ("field", name),
                ClassMember::Const { name, .. } => ("constant", name),
                ClassMember::Method { name, .. } => ("method", name),
                ClassMember::Handler(_) | ClassMember::Every(_) => continue,
            };
            // An event method (`func collision(other)`) is called by the host, never read as
            // a member: it may share its name with an engine property (`obj.collision`).
            let event = kind == "method"
                && env
                    .host()
                    .handler_events
                    .iter()
                    .any(|e| e.name == name.name);
            let native_kind = info.member_kind(&name.name);
            if let Some(native_kind) = native_kind
                .filter(|&k| !(kind == "method" && k == "method"))
                .filter(|_| !event)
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
            self.error(span, t!(LangClassExtendItself, name = name.as_str()));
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
                        t!(
                            LangClassParentLater,
                            parent = pname.as_str(),
                            name = name.as_str()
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
                self.error(span, t!(LangClassParentModule, name = pname.as_str()));
                self.emit(Instr::Nil, span);
            }
            Some(_) => {
                self.error(span, t!(LangClassParentNotClass, name = pname.as_str()));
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
                    self.error(span, t!(LangClassParentNotClass, name = pname.as_str()));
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
        let mut current = match self.class_infos.get(class) {
            Some(ClassInfo {
                extends: Some(path),
                ..
            }) => path.clone(),
            // The engine base's members are not fields: they are only known at run time.
            Some(info) => return (out, !info.default_parent),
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
                None => return (out, !info.default_parent),
            }
        }
    }

    /// The function `Class.<fields>` that stores the declared field defaults into a new
    /// instance (`self`); `SetField` checks the locks.
    fn compile_field_init(&mut self, class: &str, defaults: &[ClassInit<'_>], span: Span) -> u32 {
        self.next_kind = FnKind::ClassBody;
        self.begin_function(format!("{class}.<fields>"), true);
        for init in defaults {
            let (field, lock, value) = match init {
                ClassInit::Field(field, lock, value) => (field, lock, value),
                ClassInit::Every(every) => {
                    self.compile_every(every, every.body.span, true);
                    continue;
                }
            };
            // A class-body line `body.shape = texture` (`docs/m16.md` §2.1).
            let path: Vec<&str> = field.name.split('.').collect();
            if self.check_property_word_typo(&path, value) {
                continue;
            }
            let value = &*self.property_word_value(&path, value);
            self.compile_expr(value);
            if let Some(lock) = lock {
                self.static_check_only(&field.name, lock, value);
            }
            self.emit(Instr::GetLocal(0), value.span);
            // A part line (`texture.flipX = true`): read the part, then set its member, as
            // `self.texture.flipX = true` in a method does.
            let mut path: Vec<&str> = field.name.split('.').collect();
            let last = path.pop().unwrap_or_default();
            for part in path {
                let k = self.string_constant(part);
                self.emit(Instr::GetField(k), field.span);
            }
            let k = self.string_constant(last);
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
                self.error(span, t!(LangSelfOutsideMethod));
                false
            }
        }
    }

    /// Pushes `self` for `super.name`; returns the module variable of the enclosing class.
    fn compile_super_self(&mut self, span: Span) -> Option<u32> {
        let Some(ctx) = &self.class_ctx else {
            self.error(span, t!(LangSuperOutsideMethod));
            return None;
        };
        if !ctx.has_parent {
            let message = t!(LangSuperNoParent, name = ctx.name.as_str());
            self.error(span, message);
            return None;
        }
        let var = ctx.var;
        self.compile_self(span).then_some(var)
    }

    // ---- expressions ------------------------------------------------------------------------

    /// Emits a read of `name`. Returns false (after reporting) if it cannot be resolved.
    /// Records a read of a watched name (see [`compile_watching`]).
    fn note_name(&mut self, name: &str, span: Span, meaning: NameMeaning) {
        if let Some(watch) = self.watch.as_mut().filter(|w| w.names.contains(name)) {
            watch.uses.push(NameUse {
                name: name.to_owned(),
                span,
                meaning,
            });
        }
    }

    fn compile_name(&mut self, name: &str, span: Span) -> bool {
        self.compile_name_as(name, span, false)
    }

    /// Emits a read of `name` in the order of engine-api.md §2.3. With `class_only` (after
    /// `is`, the callee of a direct call), a class that is also an object name means the
    /// class.
    fn compile_name_as(&mut self, name: &str, span: Span, class_only: bool) -> bool {
        self.compile_name_with(name, span, class_only, false)
    }

    /// Compiles the object of a member access `object.name`. A bare name there is read
    /// like any other name, except that a built-in used this way (`draw.rect(...)` in a class
    /// with `func draw()`) gives no hidden-method warning: a method has no members, so the
    /// built-in is the only possible meaning.
    fn compile_member_object(&mut self, object: &Expr) {
        match &object.kind {
            ExprKind::Name(name) => {
                self.compile_name_with(name, object.span, false, true);
            }
            _ => self.compile_expr(object),
        }
    }

    /// [`Self::compile_name_as`]; `member_base` = `name` is the object of a member access.
    fn compile_name_with(
        &mut self,
        name: &str,
        span: Span,
        class_only: bool,
        member_base: bool,
    ) -> bool {
        let result = self.resolver.resolve_local(name);
        match self.check(result, span) {
            None => return false,
            Some(Some(binding)) => {
                self.note_name(name, span, NameMeaning::Local);
                return self.emit_binding(name, binding, span);
            }
            Some(None) => {}
        }
        if self.self_member(name).is_some() {
            self.note_name(name, span, NameMeaning::Member);
            return self.emit_self_field(name, span);
        }
        let result = self.resolver.resolve_read(name);
        let Some(binding) = self.check(result, span) else {
            return false;
        };
        if matches!(binding, Some(Binding::Prelude(_))) {
            self.warn_hidden_member(name, span, member_base);
        }
        match binding {
            Some(Binding::Module(i)) if !class_only && self.is_class_and_object(name, i) => {
                self.note_name(name, span, NameMeaning::Object);
                self.emit_object_name(name, span)
            }
            Some(Binding::Prelude(_)) if !class_only && self.is_engine_class_and_object(name) => {
                self.note_name(name, span, NameMeaning::Object);
                self.emit_object_name(name, span)
            }
            Some(binding) => {
                let meaning = match binding {
                    Binding::Local(_) | Binding::Upvalue(_) => NameMeaning::Local,
                    Binding::Module(_) => NameMeaning::Module,
                    Binding::Global => NameMeaning::Global,
                    Binding::Prelude(_) => NameMeaning::Builtin,
                };
                self.note_name(name, span, meaning);
                self.emit_binding(name, binding, span)
            }
            // A name the host knows (an object or a sound, engine-api.md §2): looked up at
            // run time.
            None if self.is_object(name) => {
                self.note_name(name, span, NameMeaning::Object);
                self.emit_object_name(name, span)
            }
            None if self.is_group(name) => {
                self.note_name(name, span, NameMeaning::Group);
                self.emit_group_name(name, span)
            }
            None if self.is_sound(name) => {
                self.note_name(name, span, NameMeaning::Sound);
                self.emit_sound_name(name, span)
            }
            None => {
                self.note_name(name, span, NameMeaning::Undefined);
                let members = self.class_ctx.as_ref().map(|c| &c.members);
                let extra = members
                    .into_iter()
                    .flat_map(|m| m.keys())
                    .chain(&self.project.objects)
                    .chain(&self.project.sounds)
                    .chain(&self.project.groups)
                    .map(String::as_str);
                if let Some((suggestion, ch, script)) = self.resolver.lookalike(name, extra.clone())
                {
                    // `сount` with a Cyrillic `с`: the plain "did you mean 'count'" would look
                    // like the same word twice (docs/m16.md §3.4).
                    let docs = &self.resolver.env().host().docs;
                    let hints = docs
                        .get(&suggestion)
                        .filter(|d| d.kind != crate::docs::DocKind::Module)
                        .map(|d| crate::docs::suggestion_hints(&[d]))
                        .unwrap_or_else(|| vec![format!("example: {suggestion}")]);
                    let message = t!(
                        LangNameLookalike,
                        name = name,
                        suggestion = suggestion.as_str(),
                        ch = ch.to_string(),
                        script = script.text()
                    );
                    self.error_hints(span, message, hints);
                    return false;
                }
                let docs = &self.resolver.env().host().docs;
                if let Some(doc) = docs.mistake("name", name) {
                    // `True` → `true`, `null` → `nil`, `toString(5)` → `str(5)`.
                    let message = t!(
                        LangNameUndefinedSummary,
                        name = name,
                        summary = doc.summary_text()
                    );
                    self.error_hints(span, message, crate::docs::mistake_hints(doc));
                    return false;
                }
                let prelude_alias = docs.all().into_iter().find(|d| {
                    d.aliases.contains(&name)
                        && !d.name.contains('.')
                        && self.resolver.env().prelude_index(d.name).is_some()
                });
                let member = self.module_member_for(name);
                let shape_word = self
                    .resolver
                    .env()
                    .host()
                    .property_words
                    .values()
                    .any(|words| words.iter().any(|w| w == name));
                let (message, hints) = match member.or(prelude_alias) {
                    // `x = box`: only the shape-word note below, no "did you mean draw.rect?"
                    // (`docs/m16.md` §2.3).
                    _ if shape_word => (t!(LangNameUndefined, name = name), Vec::new()),
                    // `round` → `math.round`, `randint` → `random.int`, `rgb` → `'RGB'`.
                    Some(doc) => (
                        if member.is_some() {
                            t!(
                                LangNameUndefinedDidYouMeanMember,
                                name = name,
                                suggestion = doc.name
                            )
                        } else {
                            t!(
                                LangNameUndefinedDidYouMean,
                                name = name,
                                suggestion = doc.name
                            )
                        },
                        crate::docs::suggestion_hints(&[doc]),
                    ),
                    None => match self.resolver.suggest(name, extra) {
                        Some(s) => {
                            let docs = &self.resolver.env().host().docs;
                            let hints = docs
                                .get(&s)
                                .filter(|d| d.kind != crate::docs::DocKind::Module)
                                .map(|d| crate::docs::suggestion_hints(&[d]))
                                .unwrap_or_default();
                            (
                                t!(LangNameUndefinedDidYouMean, name = name, suggestion = s),
                                hints,
                            )
                        }
                        None => (t!(LangNameUndefined, name = name), Vec::new()),
                    },
                };
                let mut hints = hints;
                if self.is_handler_event(name) {
                    // `pressed "Jump"`, `pressed()` (`docs/m16.md` §4.3).
                    hints.push(crate::docs::note_line(&t!(LangNameEventNote, name = name)));
                }
                if shape_word {
                    // `x = box` (`docs/m16.md` §2.3).
                    hints.push(crate::docs::note_line(&t!(
                        LangNameShapeWordNote,
                        word = name
                    )));
                }
                if let Some((word, prop)) = &self.choice_word {
                    if *word == span {
                        let host = self.resolver.env().host();
                        hints.extend(host.choice_hints.get(prop).cloned().unwrap_or_default());
                    }
                }
                self.error_hints(span, message, hints);
                false
            }
        }
    }

    /// The documented function or constant of a prelude module whose member name (or an
    /// alias) is `name`: `round` → `math.round`, `randint` → `random.int`.
    fn module_member_for(&self, name: &str) -> Option<&'static crate::docs::Doc> {
        use crate::docs::DocKind;
        let env = self.resolver.env();
        let docs = env.host().docs.all();
        let in_prelude_module = |d: &crate::docs::Doc| {
            d.name.split_once('.').is_some_and(|(m, rest)| {
                !rest.contains('.') && env.prelude_index(m).is_some() && self.is_module_name(m)
            }) && matches!(d.kind, DocKind::Function | DocKind::Constant)
        };
        docs.iter()
            .copied()
            .find(|d| d.member() == name && in_prelude_module(d))
            .or_else(|| {
                docs.iter()
                    .copied()
                    .find(|d| d.aliases.contains(&name) && in_prelude_module(d))
            })
    }

    fn emit_binding(&mut self, name: &str, binding: Binding, span: Span) -> bool {
        match binding {
            Binding::Local(slot) => {
                self.emit(Instr::GetLocal(slot), span);
            }
            Binding::Upvalue(index) => {
                self.emit(Instr::GetUpvalue(index), span);
            }
            Binding::Module(index) => {
                self.emit(Instr::GetModule(index), span);
            }
            Binding::Prelude(index) => {
                self.emit(Instr::GetPrelude(index), span);
            }
            Binding::Global => match self.global_ref(name, span) {
                Some(r) => {
                    self.emit(Instr::GetGlobal(r), span);
                }
                None => return false,
            },
        }
        true
    }

    /// The member `name` of the class whose method is being compiled, when a bare `name`
    /// means `self.name` there (engine-api.md §3.3): built-in names are never hidden. Call
    /// only after locals were looked up.
    fn self_member(&self, name: &str) -> Option<MemberKind> {
        let kind = *self.class_ctx.as_ref()?.members.get(name)?;
        let env = self.resolver.env();
        if name == "self" || env.prelude_index(name).is_some() && !env.is_member_word(name) {
            return None;
        }
        Some(kind)
    }

    /// A bare read or call of a built-in name in a method of a class that declares a method
    /// or field of the same name: the built-in wins (murkapl.md §9.4), which is easy to miss.
    /// Engine-base properties are not reported (`type` is a common property), and neither is
    /// a member access on the built-in when the member is a method (`draw.rect(...)` inside
    /// `func draw()`): `object.x` can mean a field's `x`, but a method has no members.
    fn warn_hidden_member(&mut self, name: &str, span: Span, member_base: bool) {
        let Some(ctx) = &self.class_ctx else {
            return;
        };
        let Some(kind) = ctx.members.get(name).copied() else {
            return;
        };
        let class = ctx.name.clone();
        if matches!(kind, MemberKind::Method) && member_base {
            return;
        }
        if name == "self" {
            return;
        }
        let message = match kind {
            MemberKind::Method => t!(LangWarnHiddenMethod, name = name, class = class.as_str()),
            MemberKind::Field => t!(LangWarnHiddenField, name = name, class = class.as_str()),
            _ => return,
        };
        self.warn(span, message);
    }

    /// True if a bare `name` here is a member of `self` (no local has that name).
    fn is_self_member_name(&mut self, name: &str) -> bool {
        self.class_ctx.is_some()
            && matches!(self.resolver.resolve_local(name), Ok(None))
            && self.self_member(name).is_some()
    }

    /// Pushes `self.name`.
    fn emit_self_field(&mut self, name: &str, span: Span) -> bool {
        if !self.compile_self(span) {
            return false;
        }
        let k = self.string_constant(name);
        self.emit(Instr::GetField(k), span);
        true
    }

    /// True if module variable `i` named `name` is a class (declared here or imported) and
    /// `name` is also a known object name: the bare name means the object (§2.3).
    fn is_class_and_object(&self, name: &str, i: u32) -> bool {
        let Some(var) = self.resolver.module.vars.get(i as usize) else {
            return false;
        };
        let is_class = match var.kind {
            DeclKind::Class => true,
            DeclKind::FromImport => self.project.imported_classes.contains(name),
            _ => false,
        };
        is_class && self.is_object(name)
    }

    /// True if `name` is an engine class (`Text`, `GameObject`, `Camera`) and also a known
    /// object name: like a project class, the bare name means the object (§2.3). Engine
    /// modules and other built-ins keep winning.
    fn is_engine_class_and_object(&self, name: &str) -> bool {
        self.resolver.env().host().engine_class(name).is_some() && self.is_object(name)
    }

    fn is_object(&self, name: &str) -> bool {
        self.resolver.env().is_object_name(name) || self.project.objects.contains(name)
    }

    fn is_sound(&self, name: &str) -> bool {
        self.resolver.env().is_sound_name(name) || self.project.sounds.contains(name)
    }

    fn is_group(&self, name: &str) -> bool {
        self.resolver.env().is_group_name(name) || self.project.groups.contains(name)
    }

    /// `Enemy[2]` on a bare known object name (docs/m15.1.md §3): the host's object-index call
    /// (`find.objectAt("Enemy", 2)`), which says how many objects there are when the index
    /// is out of range. Only where a bare `Enemy` would mean the object, so a local list
    /// named `Enemy` still indexes the list. Returns false when it is not that case.
    fn compile_object_index(&mut self, object: &Expr, index: &Expr, span: Span) -> bool {
        let Some((prelude, member)) = self.object_index_target(object) else {
            return false;
        };
        let ExprKind::Name(name) = &object.kind else {
            return false;
        };
        self.note_name(name, object.span, NameMeaning::Object);
        self.emit(Instr::GetPrelude(prelude), object.span);
        let k = self.string_constant(&member);
        self.emit(Instr::GetField(k), object.span);
        let n = self.string_constant(name);
        self.emit(Instr::Const(n), object.span);
        self.compile_expr(index);
        self.emit(Instr::Call(2), span);
        true
    }

    /// `A.exists` / `Menu.exists` on a bare name that means a known object or group here: the
    /// host's finder call compared with `nil` (`find.object("A") != nil`), so it is `false`
    /// when nothing of that name is in the scene (also after `destroy.group("Menu")`) instead
    /// of the "there is no object/group named" error of other members (`docs/m16.md` §6).
    /// Returns false when it is not that case.
    fn compile_name_exists(&mut self, object: &Expr, span: Span) -> bool {
        let ExprKind::Name(name) = &object.kind else {
            return false;
        };
        if !matches!(self.resolver.resolve_local(name), Ok(None))
            || self.self_member(name).is_some()
        {
            return false;
        }
        let host = self.resolver.env().host();
        let (call, meaning) = match self.resolver.resolve_read(name) {
            Ok(None) if self.is_object(name) => {
                (host.object_exists_call.clone(), NameMeaning::Object)
            }
            Ok(None) if self.is_group(name) => (host.group_exists_call.clone(), NameMeaning::Group),
            Ok(Some(Binding::Module(i))) if self.is_class_and_object(name, i) => {
                (host.object_exists_call.clone(), NameMeaning::Object)
            }
            Ok(Some(Binding::Prelude(_))) if self.is_engine_class_and_object(name) => {
                (host.object_exists_call.clone(), NameMeaning::Object)
            }
            _ => return false,
        };
        let Some((module, member)) = call else {
            return false;
        };
        let Some(prelude) = self.resolver.env().prelude_index(&module) else {
            return false;
        };
        self.note_name(name, object.span, meaning);
        self.emit(Instr::GetPrelude(prelude), object.span);
        let k = self.string_constant(&member);
        self.emit(Instr::GetField(k), object.span);
        let n = self.string_constant(name);
        self.emit(Instr::Const(n), object.span);
        self.emit(Instr::Call(1), span);
        self.emit(Instr::Nil, span);
        self.emit(Instr::Ne, span);
        true
    }

    /// `Enemy[0] = 5`: an error (the index form names an object, it is not a list slot).
    /// Returns true when it reported one.
    fn reject_object_index_store(&mut self, span: Span, object: &Expr) -> bool {
        if self.object_index_target(object).is_none() {
            return false;
        }
        let ExprKind::Name(name) = &object.kind else {
            return false;
        };
        self.error_hints(
            span,
            t!(LangAssignObjectIndex, name = name.as_str()),
            vec![
                format!(
                    "note: {}",
                    t!(LangAssignObjectIndexNote1, name = name.as_str())
                ),
                format!(
                    "note: {}",
                    t!(LangAssignObjectIndexNote2, name = name.as_str())
                ),
            ],
        );
        true
    }

    /// When `object` is a bare name that means an object here and the host has an object-index
    /// call: that call's module (prelude index) and member.
    fn object_index_target(&mut self, object: &Expr) -> Option<(u32, String)> {
        let ExprKind::Name(name) = &object.kind else {
            return None;
        };
        let (module, member) = self.resolver.env().host().object_index_call.clone()?;
        let prelude = self.resolver.env().prelude_index(&module)?;
        if !matches!(self.resolver.resolve_local(name), Ok(None))
            || self.self_member(name).is_some()
        {
            return None;
        }
        let means_object = match self.resolver.resolve_read(name) {
            Ok(None) => self.is_object(name),
            Ok(Some(Binding::Module(i))) => self.is_class_and_object(name, i),
            Ok(Some(Binding::Prelude(_))) => self.is_engine_class_and_object(name),
            _ => false,
        };
        means_object.then_some((prelude, member))
    }

    /// The run-time lookup of the object named `name`; warns when a sound has the same
    /// name (engine-api.md §2.4).
    fn emit_object_name(&mut self, name: &str, span: Span) -> bool {
        if self.is_group(name) {
            let message = t!(LangWarnObjectAndGroup, name = name);
            self.warn(span, message);
        }
        if self.is_sound(name) {
            let module = self
                .resolver
                .env()
                .host()
                .sound_module
                .clone()
                .unwrap_or_else(|| "audio".to_owned());
            self.warn(
                span,
                t!(
                    LangWarnObjectAndSound,
                    name = name,
                    module = module.as_str()
                ),
            );
        }
        let k = self.string_constant(name);
        self.emit(Instr::GetHostName(k), span);
        true
    }

    /// A bare group name: `group.Menu` when the host has a group module, otherwise the
    /// host-name lookup. Warns when a sound has the same name (the group wins,
    /// `docs/m16.md` §6.5).
    fn emit_group_name(&mut self, name: &str, span: Span) -> bool {
        if self.is_sound(name) {
            let message = t!(LangWarnGroupAndSound, name = name);
            self.warn(span, message);
        }
        let env = self.resolver.env();
        let module = env
            .host()
            .group_module
            .as_deref()
            .and_then(|m| env.prelude_index(m));
        let k = self.string_constant(name);
        match module {
            Some(i) => {
                self.emit(Instr::GetPrelude(i), span);
                self.emit(Instr::GetField(k), span);
            }
            None => {
                self.emit(Instr::GetHostName(k), span);
            }
        }
        true
    }

    /// True if a bare `name` here means the object of that name (the order of
    /// engine-api.md §2.3: no local, member or variable of that name hides it).
    fn bare_means_object(&mut self, name: &str) -> bool {
        if !matches!(self.resolver.resolve_local(name), Ok(None))
            || self.self_member(name).is_some()
        {
            return false;
        }
        match self.resolver.resolve_read(name) {
            Ok(None) => self.is_object(name),
            Ok(Some(Binding::Module(i))) => self.is_class_and_object(name, i),
            Ok(Some(Binding::Prelude(_))) => self.is_engine_class_and_object(name),
            _ => false,
        }
    }

    /// True if a bare `name` here means the group of that name (no object, variable or
    /// built-in of that name comes first).
    fn bare_means_group(&mut self, name: &str) -> bool {
        matches!(self.resolver.resolve_local(name), Ok(None))
            && self.self_member(name).is_none()
            && matches!(self.resolver.resolve_read(name), Ok(None))
            && !self.is_object(name)
            && self.is_group(name)
    }

    /// The first argument (from 0) of the call `callee(...)` from which bare object names
    /// are texts ([`crate::HostInfo::object_name_args`]): `create.Group("Menu", PlayButton)`,
    /// `Menu.add(Coin)` on a bare group name.
    fn object_name_args_from(&mut self, callee: &Expr) -> Option<usize> {
        if self.resolver.env().host().object_name_args.is_empty() {
            return None;
        }
        let path: Vec<String> = crate::project::callee_path(callee)?
            .into_iter()
            .map(str::to_owned)
            .collect();
        let first = path.first()?.clone();
        let path = if path.len() == 2 && self.bare_means_group(&first) {
            let module = self.resolver.env().host().group_module.clone()?;
            vec![module, first, path[1].clone()]
        } else if self.means_prelude(&first) {
            path
        } else {
            return None;
        };
        self.resolver
            .env()
            .host()
            .object_name_args
            .iter()
            .find(|(pattern, _)| {
                let parts: Vec<&str> = pattern.split('.').collect();
                parts.len() == path.len()
                    && parts
                        .iter()
                        .zip(&path)
                        .all(|(p, got)| *p == "*" || p == got)
            })
            .map(|(_, from)| usize::from(*from))
    }

    /// Compiles the arguments of a call; with `names_from`, a bare known object name from
    /// that argument on is its text (`create.Group("Coins", Coin)` takes every coin).
    fn compile_call_args(&mut self, args: &[Expr], names_from: Option<usize>) {
        for (i, arg) in args.iter().enumerate() {
            if let (Some(from), ExprKind::Name(name)) = (names_from, &arg.kind) {
                if i >= from && self.bare_means_object(name) {
                    self.note_name(name, arg.span, NameMeaning::Object);
                    let k = self.string_constant(name);
                    self.emit(Instr::Const(k), arg.span);
                    continue;
                }
            }
            self.compile_expr(arg);
        }
    }

    /// `group.Shop` for a group that nothing in the project makes, when the known names are
    /// complete: an error like an unknown object name (`docs/m16.md` §6.5).
    fn check_group_module_member(&mut self, module: &str, name: &Ident) {
        let host = self.resolver.env().host();
        if host.group_module.as_deref() != Some(module)
            || !host.object_names_complete
            || self.is_group(&name.name)
            || !self.means_prelude(module)
        {
            return;
        }
        let env = self.resolver.env();
        let known: Vec<&str> = env
            .project()
            .group_names()
            .iter()
            .chain(&self.project.groups)
            .map(String::as_str)
            .collect();
        let mut hints = Vec::new();
        if let Some(s) = crate::resolver::suggest(&name.name, known.iter().copied()) {
            hints.push(format!("example: {module}.{s}"));
        }
        hints.extend(env.host().docs.hints("create.Group"));
        let message = t!(LangGroupUnknown, name = name.name.as_str());
        self.error_hints(name.span, message, hints);
    }

    /// A bare sound name: `audio.Jump` when the host has a sound module, otherwise the
    /// host-name lookup.
    fn emit_sound_name(&mut self, name: &str, span: Span) -> bool {
        let env = self.resolver.env();
        let module = env
            .host()
            .sound_module
            .as_deref()
            .and_then(|m| env.prelude_index(m));
        match module {
            Some(i) => {
                self.emit(Instr::GetPrelude(i), span);
                let k = self.string_constant(name);
                self.emit(Instr::GetField(k), span);
            }
            None => {
                let k = self.string_constant(name);
                self.emit(Instr::GetHostName(k), span);
            }
        }
        true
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
            ExprKind::Binary {
                op: op @ (BinaryOp::Eq | BinaryOp::Ne),
                lhs,
                rhs,
            } if self.compile_property_word_comparison(*op, lhs, rhs, span) => {}
            ExprKind::Binary { .. } => {
                // Left-leaning chains (`a + b + c + ...`) are walked in a loop, so a long sum
                // does not need one stack frame per term.
                let mut chain = Vec::new();
                let mut first = expr;
                while let ExprKind::Binary { op, lhs, rhs } = &first.kind {
                    chain.push((*op, &**rhs, first.span));
                    first = lhs;
                }
                self.warn_function_value(first);
                self.compile_expr(first);
                for (op, rhs, span) in chain.into_iter().rev() {
                    self.warn_function_value(rhs);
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
            ExprKind::Call {
                callee,
                args,
                style,
            } => {
                match style {
                    CallStyle::Implicit => {
                        self.compile_action(callee, span);
                        return;
                    }
                    // `Player.x 5`: a value, not an action (`docs/m16.md` §1.4).
                    CallStyle::Command if self.command_on_value(callee, args, span) => return,
                    _ => {}
                }
                if args.len() > MAX_ARGS {
                    self.error(span, t!(LangCallTooManyArgs, max = MAX_ARGS));
                    return;
                }
                // `obj.name(args)` calls the method directly, without a bound method value.
                if let ExprKind::Field { object, name } = &callee.kind {
                    self.check_call_error(callee);
                    self.check_module_member(object, name);
                    self.check_call_arity(callee, args.len(), span);
                    self.check_literal_args(callee, args, span);
                    let names_from = self.object_name_args_from(callee);
                    self.compile_member_object(object);
                    self.compile_call_args(args, names_from);
                    let k = self.string_constant(&name.name);
                    self.emit(Instr::Invoke(k, args.len() as u8), span);
                    self.note_command_site(*style, callee, args);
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
                    self.note_command_site(*style, callee, args);
                    return;
                }
                if let ExprKind::Name(name) = &callee.kind {
                    // `jump(500)` in a method: `self.jump(500)` (engine-api.md §3.3).
                    if self.is_self_member_name(name) {
                        if !self.compile_self(callee.span) {
                            return;
                        }
                        for arg in args {
                            self.compile_expr(arg);
                        }
                        let k = self.string_constant(name);
                        self.emit(Instr::Invoke(k, args.len() as u8), span);
                        self.note_command_site(*style, callee, args);
                        return;
                    }
                    self.check_call_ranges(name, args);
                    if self.check_module_call(name, callee.span) {
                        return;
                    }
                    self.check_call_arity(callee, args.len(), span);
                    // `Player(...)` calls the class even when an object has its name.
                    if !self.compile_name_as(name, callee.span, true) {
                        return;
                    }
                } else {
                    self.compile_expr(callee);
                }
                for arg in args {
                    self.compile_expr(arg);
                }
                self.emit(Instr::Call(args.len() as u8), span);
                self.note_command_site(*style, callee, args);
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
                if self.compile_object_index(object, index, span) {
                    return;
                }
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
                if name.name == "exists" && self.compile_name_exists(object, span) {
                    return;
                }
                self.check_module_member(object, name);
                self.compile_member_object(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::GetField(k), span);
            }
            ExprKind::SelfRef => {
                self.compile_self(span);
            }
            ExprKind::Global(name) => {
                self.compile_global_ref(name);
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
                        if !self.compile_name_as(&ty.path[0].name, ty.path[0].span, true) {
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

// ---- engine API forms: globals, smooth changes, handlers, statement calls ------------------

impl Compiler<'_> {
    /// The index of global `name` in [`ModuleProto::globals`], added on first use.
    fn global_ref(&mut self, name: &str, span: Span) -> Option<u32> {
        if let Some(&r) = self.global_index.get(name) {
            return Some(r);
        }
        let Ok(r) = u32::try_from(self.globals.len()) else {
            self.error(span, t!(LangLimitGlobals));
            return None;
        };
        self.globals.push(GlobalProto {
            name: name.to_owned(),
            decl: None,
        });
        self.global_index.insert(name.to_owned(), r);
        Some(r)
    }

    /// `const` and the built-in lock type of global `name`, from this module's declaration
    /// or another module's (a class lock is only checked at run time).
    fn global_traits(&self, name: &str) -> (bool, Option<LockType>) {
        if let Some(own) = self.own_globals.get(name) {
            let lock = own
                .ty
                .as_ref()
                .and_then(|t| LockType::builtin(&type_text(t)));
            return (own.is_const, lock);
        }
        match self
            .resolver
            .env()
            .globals()
            .get(name)
            .and_then(|d| d.first())
        {
            Some(info) => (
                info.is_const,
                info.ty.as_deref().and_then(LockType::builtin),
            ),
            None => (false, None),
        }
    }

    /// Stores the value on top of the stack into global `name`. The VM checks the lock; the
    /// compiler reports constants and stores that never fit.
    fn store_global(&mut self, name: &str, span: Span, value: Option<&Expr>) {
        let (is_const, lock) = self.global_traits(name);
        if is_const {
            return self.error(span, t!(LangAssignConst, name = name));
        }
        if let (Some(lock), Some(value)) = (lock, value) {
            self.static_check_only(name, &lock, value);
        }
        if let Some(r) = self.global_ref(name, span) {
            self.emit(Instr::SetGlobal(r), span);
        }
    }

    /// `global.name` needs a declaration of `name` in some file.
    fn check_global_exists(&mut self, name: &Ident) -> bool {
        if self.resolver.is_global(&name.name) {
            return true;
        }
        let message = match crate::resolver::suggest(&name.name, self.resolver.global_names()) {
            Some(s) => t!(
                LangGlobalUndeclaredDidYouMean,
                name = name.name.as_str(),
                suggestion = s
            ),
            None => t!(LangGlobalUndeclared, name = name.name.as_str()),
        };
        self.error(name.span, message);
        false
    }

    /// Pushes `global.name`.
    fn compile_global_ref(&mut self, name: &Ident) -> bool {
        if !self.check_global_exists(name) {
            return false;
        }
        match self.global_ref(&name.name, name.span) {
            Some(r) => {
                self.emit(Instr::GetGlobal(r), name.span);
                true
            }
            None => false,
        }
    }

    /// `global [const] name[: T] [= value]`: the initializer runs only while the global has
    /// no value (engine-api.md §15.4).
    #[inline(never)]
    fn compile_global_decl(
        &mut self,
        name: &Ident,
        is_const: bool,
        ty: Option<&TypeRef>,
        value: Option<&Expr>,
        span: Span,
    ) {
        // `depth` is 1 for a statement at the top level of the file (not in a block).
        if self.depth != 1 || self.resolver.in_function() {
            return self.error(span, t!(LangParseTopLevelOnly, what = "global"));
        }
        if self
            .own_globals
            .get(&name.name)
            .is_none_or(|g| g.span != name.span)
        {
            // A second declaration in this file, reported already.
            return;
        }
        let Some(r) = self.global_ref(&name.name, name.span) else {
            return;
        };
        let lock = ty.and_then(|t| self.resolve_lock(t, true));
        if let Some(global) = self.globals.get_mut(r as usize) {
            global.decl = Some(GlobalDecl {
                is_const,
                lock: lock.clone(),
            });
        }
        let Ok(r16) = u16::try_from(r) else {
            return self.error(span, t!(LangLimitGlobals));
        };
        let at = self.emit(Instr::GlobalInit(r16, 0), span);
        match value {
            Some(v) => {
                self.compile_expr(v);
                if let Some(lock) = &lock {
                    self.static_check_only(&name.name, lock, v);
                }
            }
            None => self.emit_lock_default(lock.as_ref(), span),
        }
        self.emit(Instr::DefineGlobal(r), span);
        self.patch_jump(at, span);
    }

    /// `object.property.smooth = targets..., seconds` (engine-api.md §8): a call of the
    /// host's tween hook with the object, the property name, the list of targets and the
    /// time. The VM knows nothing about tweens.
    #[inline(never)]
    /// `every N unit do ... end` (`docs/m16.md` §5.4): calls the hidden native
    /// [`EVERY_NATIVE`] with the owner (`self` in a class body, otherwise `nil`: the owner of
    /// the running code), the time, the unit's seconds and the body as a closure. In the body
    /// `break` returns `true` (stop the timer) and `continue` returns `nil`.
    fn compile_every(&mut self, every: &EveryDecl, span: Span, class_body: bool) {
        let state = self.state();
        let allowed = matches!(state.kind, FnKind::Main | FnKind::Ready | FnKind::ClassBody)
            && state.loops.is_empty();
        if !allowed {
            let message = match state.kind {
                FnKind::Callback(callback) => t!(LangCompileEveryInCallback, callback = callback),
                _ => t!(LangCompileEveryPlace),
            };
            self.error_hints(span, message, crate::docs::every_hints());
            return;
        }
        if let Some(value) = never_positive(&every.interval) {
            let message = t!(LangCompileEveryTimePositive, value = value.as_str());
            self.error_hints(every.interval.span, message, crate::docs::every_hints());
            return;
        }
        let Some(native) = self.resolver.env().prelude_index(EVERY_NATIVE) else {
            // A compile without the VM's prelude (a unit test): nothing can run it.
            self.error(span, t!(LangEveryNoEngine));
            return;
        };
        self.emit(Instr::GetPrelude(native), span);
        if class_body {
            self.emit(Instr::GetLocal(0), span);
        } else {
            self.emit(Instr::Nil, span);
        }
        self.compile_expr(&every.interval);
        let factor = every.unit.seconds();
        let k = self.constant(
            ConstantKey::Float(factor.to_bits()),
            Constant::Float(factor),
        );
        self.emit(Instr::Const(k), every.interval.span);
        self.next_kind = FnKind::Every;
        let index = self.compile_function("every".to_owned(), &every.body, false);
        self.emit(Instr::Closure(index), span);
        self.emit(Instr::Call(4), span);
        self.emit(Instr::Pop, span);
    }

    fn compile_tween(&mut self, object: &Expr, property: &Ident, values: &[Expr], span: Span) {
        let Some((seconds, targets)) = values.split_last().filter(|(_, t)| !t.is_empty()) else {
            return self.error_hints(
                span,
                t!(LangParseSmoothNeedsValues),
                crate::docs::smooth_hints(),
            );
        };
        let key = self.range_key(object, &property.name);
        let items: Vec<&Expr> = targets.iter().collect();
        self.check_range_items(&key, &items);
        self.compile_member_object(object);
        for target in targets {
            self.compile_expr(target);
        }
        let n = self.count_operand(targets.len(), span);
        self.emit(Instr::NewList(n), span);
        self.compile_expr(seconds);
        let k = self.string_constant(&property.name);
        self.emit(Instr::Tween(k), span);
    }

    /// `pressed("A")` at the top level that is a call: the file declares its own
    /// `pressed`, so the parser did not read a handler there (`docs/m16.md` §4.2).
    fn check_event_call(&mut self, e: &Expr) {
        if self.resolver.in_function() || self.class_ctx.is_some() {
            return;
        }
        let ExprKind::Call {
            callee,
            args,
            style: CallStyle::Parens,
        } = &e.kind
        else {
            return;
        };
        let ExprKind::Name(name) = &callee.kind else {
            return;
        };
        let Some(ExprKind::Str(filter)) = args.first().map(|a| &a.kind) else {
            return;
        };
        if !args.iter().all(|a| matches!(a.kind, ExprKind::Str(_))) || !self.is_handler_event(name)
        {
            return;
        }
        let message = t!(
            LangWarnEventNameDeclared,
            name = name.as_str(),
            filter = filter.as_str()
        );
        self.warn(e.span, message);
    }

    /// The words a property takes without quotes (`HostInfo::property_words`) when
    /// `path` ends with it: `Cat.body.shape`, `body.shape`, `self.body.shape`.
    fn property_words_of(&self, path: &[&str]) -> Option<Vec<String>> {
        let host = self.resolver.env().host();
        host.property_words.iter().find_map(|(property, words)| {
            let parts: Vec<&str> = property.split('.').collect();
            path.ends_with(&parts).then(|| words.clone())
        })
    }

    /// `value` with a bare property word in quotes (`body.shape = box` → `"box"`,
    /// `docs/m16.md` §2) when `path` is the target property; else `value` itself. A
    /// variable the user made with that name keeps its meaning (with a warning).
    fn property_word_value<'v>(&mut self, path: &[&str], value: &'v Expr) -> Cow<'v, Expr> {
        let ExprKind::Name(word) = &value.kind else {
            return Cow::Borrowed(value);
        };
        let Some(words) = self.property_words_of(path) else {
            return Cow::Borrowed(value);
        };
        if !words.iter().any(|w| w == word) {
            return Cow::Borrowed(value);
        }
        if self.is_user_variable(word) {
            let message = t!(LangWarnShapeWordVariable, word = word.as_str());
            self.warn(value.span, message);
            return Cow::Borrowed(value);
        }
        Cow::Owned(Expr {
            kind: ExprKind::Str(word.clone()),
            span: value.span,
        })
    }

    /// `body.shape = Box`, `body.shape = rect`: a word close to a property word (by case,
    /// a docs alias or one typo), and not a name of the user's. Reports "did you mean" and
    /// returns true.
    fn check_property_word_typo(&mut self, path: &[&str], value: &Expr) -> bool {
        let ExprKind::Name(word) = &value.kind else {
            return false;
        };
        let Some(words) = self.property_words_of(path) else {
            return false;
        };
        if words.iter().any(|w| w == word) || self.is_user_variable(word) || self.is_object(word) {
            return false;
        }
        let docs = &self.resolver.env().host().docs;
        let by_alias = words.iter().find(|w| {
            docs.get(&format!("shapeWord.{w}"))
                .is_some_and(|d| d.aliases.contains(&word.as_str()))
        });
        let suggestion = by_alias.cloned().or_else(|| {
            words
                .iter()
                .find(|w| w.to_lowercase() == word.to_lowercase())
                .or_else(|| {
                    words
                        .iter()
                        .find(|w| crate::resolver::edit_distance(word, w) <= 1)
                })
                .cloned()
        });
        let Some(suggestion) = suggestion else {
            return false;
        };
        let hints = docs
            .get(&format!("shapeWord.{suggestion}"))
            .map(|d| crate::docs::suggestion_hints(&[d]))
            .unwrap_or_default();
        let message = t!(
            LangNameUndefinedDidYouMean,
            name = word.as_str(),
            suggestion = suggestion.as_str()
        );
        self.error_hints(value.span, message, hints);
        true
    }

    /// `Cat.body.shape == circle` (either side): compiles the comparison with the word as a
    /// text and returns true; false when it is not that case.
    fn compile_property_word_comparison(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> bool {
        let left_path = target_path(lhs);
        let right_path = target_path(rhs);
        let left_path: Vec<&str> = left_path.iter().map(String::as_str).collect();
        let right_path: Vec<&str> = right_path.iter().map(String::as_str).collect();
        let left = self.property_word_value(&right_path, lhs);
        let right = self.property_word_value(&left_path, rhs);
        if matches!((&left, &right), (Cow::Borrowed(_), Cow::Borrowed(_))) {
            return false;
        }
        self.compile_expr(&left);
        self.compile_expr(&right);
        self.emit(binary_instr(op), span);
        true
    }

    /// A variable the user made: a local, a parameter, a module-level name or a `global`
    /// (not a member, an object or a built-in).
    fn is_user_variable(&mut self, name: &str) -> bool {
        if matches!(self.resolver.resolve_local(name), Ok(Some(_))) {
            return true;
        }
        matches!(
            self.resolver.resolve_read(name),
            Ok(Some(Binding::Module(_) | Binding::Global))
        )
    }

    /// True if the host has an event named `name` (`pressed`, `collision`, ...).
    fn is_handler_event(&self, name: &str) -> bool {
        self.resolver
            .env()
            .host()
            .handler_events
            .iter()
            .any(|e| e.name == name && e.max_filters > 0)
    }

    /// Checks an event handler against the host's events and compiles its function
    /// (`func(event)`, a method inside a class).
    #[inline(never)]
    fn compile_handler(
        &mut self,
        handler: &HandlerDecl,
        class: Option<&str>,
    ) -> Option<HandlerProto> {
        let event_name = &handler.event.name;
        let events = &self.resolver.env().host().handler_events;
        let event = events.iter().find(|e| &e.name == event_name).cloned();
        let candidates: Vec<String> = events.iter().map(|e| e.name.clone()).collect();
        let n = handler.filters.len();
        // The usage of the event (or of the closest one) comes from the host's docs.
        let mut doc_event = event_name.clone();
        let message = match &event {
            None => {
                let suggestion =
                    crate::resolver::suggest(event_name, candidates.iter().map(String::as_str));
                let no_events = candidates.is_empty();
                let did_you_mean = suggestion.clone();
                if let Some(s) = suggestion {
                    doc_event = s;
                }
                // `func onCollisionEnter("A")`: a habit from another engine, documented as
                // `mistake.handler.<name>`.
                let habit = self
                    .resolver
                    .env()
                    .host()
                    .docs
                    .mistake("handler", event_name);
                match habit {
                    Some(doc) => {
                        let message = t!(
                            LangEventUnknownSummary,
                            name = event_name.as_str(),
                            summary = doc.summary_text()
                        );
                        let hints = crate::docs::mistake_hints(doc);
                        self.error_hints(handler.event.span, message, hints);
                        return None;
                    }
                    None if no_events => {
                        Some(t!(LangEventUnknownNeedEngine, name = event_name.as_str()))
                    }
                    None => Some(match did_you_mean {
                        Some(s) => t!(
                            LangEventUnknownDidYouMean,
                            name = event_name.as_str(),
                            suggestion = s
                        ),
                        None => t!(LangEventUnknown, name = event_name.as_str()),
                    }),
                }
            }
            Some(e) if handler.by_class && !e.by_class => {
                Some(t!(LangEventNoClassForm, name = event_name.as_str()))
            }
            Some(e) if e.max_filters == 0 && n > 0 => {
                Some(t!(LangEventTakesNoName, name = event_name.as_str()))
            }
            Some(e) if n < usize::from(e.min_filters) || n > usize::from(e.max_filters) => {
                Some(if e.min_filters == e.max_filters {
                    t!(
                        LangEventTakesNames,
                        name = event_name.as_str(),
                        count = e.min_filters,
                        found = n
                    )
                } else {
                    t!(
                        LangEventTakesNamesRange,
                        name = event_name.as_str(),
                        min = e.min_filters,
                        max = e.max_filters,
                        found = n
                    )
                })
            }
            Some(_) => None,
        };
        if let Some(message) = message {
            let mut hints = self
                .resolver
                .env()
                .host()
                .docs
                .hints(&format!("handler.{doc_event}"));
            if !handler.with_func {
                // The hints show the form the user wrote (`docs/m16.md` §4.3).
                hints = hints.iter().map(|h| without_func(h, &doc_event)).collect();
            }
            self.error_hints(handler.event.span, message, hints);
            return None;
        }
        if !handler.by_class && self.resolver.env().host().object_names_complete {
            for (name, span) in &handler.filters {
                self.check_handler_name(name, *span);
            }
        }
        let filters: Vec<String> = handler.filters.iter().map(|(f, _)| f.clone()).collect();
        let quoted: Vec<String> = filters.iter().map(|f| format!("{f:?}")).collect();
        let label = format!(
            "{}{event_name}{}({})",
            class.map(|c| format!("{c}.")).unwrap_or_default(),
            if handler.by_class { ".class" } else { "" },
            quoted.join(", ")
        );
        let function = self.compile_function_with(label, &handler.func, class.is_some(), true);
        Some(HandlerProto {
            event: event_name.clone(),
            filter: if handler.by_class {
                HandlerFilter::Class
            } else {
                HandlerFilter::Name
            },
            filters,
            function,
            line: handler.event.span.line,
        })
    }

    /// A warning for a handler of an object name that no scene and no creating call of the
    /// project defines (a typo such as `func pressed("PlayButon")` would never run).
    fn check_handler_name(&mut self, name: &str, span: Span) {
        // A group's name matches its members (`docs/m16.md` §6.6).
        if self.is_object(name) || self.is_group(name) {
            return;
        }
        let env = self.resolver.env();
        let known = env
            .host()
            .host_names
            .iter()
            .chain(env.project().object_names())
            .chain(&self.project.objects);
        let mut best: Option<(usize, &str)> = None;
        for candidate in known {
            let d = if crate::lookalike::difference(name, candidate).is_some() {
                0
            } else {
                crate::resolver::edit_distance(name, candidate)
            };
            if d <= 2 && best.is_none_or(|(bd, bc)| d < bd || (d == bd && candidate.as_str() < bc))
            {
                best = Some((d, candidate));
            }
        }
        let message = match best {
            Some((_, s)) => t!(LangWarnNoObjectDidYouMean, name = name, suggestion = s),
            None => t!(LangWarnNoObject, name = name),
        };
        self.warn(span, message);
    }

    /// A warning for a method that still uses a name from before the camelCase renames
    /// (engine-api.md §20 L13): the VM and the engine call only the new names.
    /// `func onCollisionEnter(other)`: a callback name of another engine, which the host
    /// never calls ([`crate::resolver::HostInfo::callback_habits`]).
    fn check_callback_habit(&mut self, name: &str, span: Span) {
        let Some(message) = self
            .resolver
            .env()
            .host()
            .callback_habits
            .get(name)
            .cloned()
        else {
            return;
        };
        self.warn(span, message);
    }

    fn check_renamed_method(&mut self, name: &str, span: Span) {
        let new = match name {
            "to_string" => "toString",
            "physics_update" => "physicsUpdate",
            _ => return,
        };
        self.warn(span, t!(LangWarnRenamedMethod, name = name, new = new));
    }

    /// A statement that is only a member access or a name (engine-api.md §20 L12): a call
    /// with no arguments, or "this line does nothing" when the value is not callable.
    #[inline(never)]
    fn compile_action(&mut self, callee: &Expr, span: Span) {
        let text = short_text(callee);
        if let Some(non_action) = self.known_non_action(callee) {
            let message = match non_action {
                NonAction::Class(name) => t!(LangActionNothingClassCreate, name = name.as_str()),
                NonAction::Value | NonAction::Module => {
                    t!(LangActionNothingValue, name = text.as_str())
                }
            };
            return self.error(span, message);
        }
        self.check_call_arity(callee, 0, span);
        self.compile_expr(callee);
        let k = self.string_constant(&text);
        self.emit(Instr::CallAction(k), span);
    }

    /// `Player.x 5`, `score -1`: a call without parentheses of a value the compiler knows
    /// is not callable (`docs/m16.md` §1.4). Reports it and returns true. Classes (`Enemy
    /// 5` makes an instance) and modules (their own message) are left to the call.
    /// Records the call instruction just emitted when it was written without parentheses,
    /// so that a run-time "cannot call" names the value and how to change it
    /// (`docs/m16.md` §1.4: `Кот.x 5`, where only the running game knows `Кот`).
    fn note_command_site(&mut self, style: CallStyle, callee: &Expr, args: &[Expr]) {
        if style != CallStyle::Command {
            return;
        }
        let minus = match args {
            [
                Expr {
                    kind:
                        ExprKind::Unary {
                            op: UnaryOp::Neg,
                            operand,
                        },
                    ..
                },
            ] => Some(value_text(operand)),
            _ => None,
        };
        let state = self.state();
        let Some(instr) = state
            .code
            .len()
            .checked_sub(1)
            .and_then(|i| u32::try_from(i).ok())
        else {
            return;
        };
        state.command_sites.push(CommandSite {
            instr,
            callee: short_text(callee),
            args: args.iter().map(value_text).collect::<Vec<_>>().join(", "),
            minus,
        });
    }

    fn command_on_value(&mut self, callee: &Expr, args: &[Expr], span: Span) -> bool {
        let text = short_text(callee);
        if self.known_non_action(callee) != Some(NonAction::Value) {
            return false;
        }
        let values: Vec<String> = args.iter().map(value_text).collect();
        let message = t!(
            LangCallCommandOnValue,
            callee = text.as_str(),
            arg = values.join(", ")
        );
        let mut hints = Vec::new();
        if let [
            Expr {
                kind:
                    ExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand,
                    },
                ..
            },
        ] = args
        {
            hints.push(crate::docs::note_line(&t!(
                LangCallCommandMinusNote,
                callee = text.as_str(),
                value = value_text(operand)
            )));
        }
        self.error_hints(span, message, hints);
        true
    }

    /// What the compiler knows makes a statement's callee not callable.
    fn known_non_action(&mut self, callee: &Expr) -> Option<NonAction> {
        let value = || NonAction::Value;
        let class = |name: &str| NonAction::Class(name.to_owned());
        let not_callable = |lock: &LockType| !matches!(lock, LockType::Func | LockType::Any);
        match &callee.kind {
            ExprKind::Name(name) if self.is_self_member_name(name) => {
                match self.self_member(name)? {
                    MemberKind::Property { .. } => Some(value()),
                    MemberKind::Field => {
                        let ty = self.class_ctx.as_ref()?.fields.get(name)?.clone()?;
                        let lock = self.resolve_lock(&ty, false)?;
                        not_callable(&lock).then(value)
                    }
                    _ => None,
                }
            }
            ExprKind::Name(name) => match self.resolver.resolve_read(name).ok().flatten()? {
                // A class that is also an object name means the object (checked at run time).
                Binding::Module(i) if self.is_class_and_object(name, i) => None,
                Binding::Prelude(_) if self.is_engine_class_and_object(name) => None,
                Binding::Module(i) => match self.resolver.module.vars.get(i as usize)?.kind {
                    DeclKind::Class => Some(class(name)),
                    DeclKind::FromImport if self.project.imported_classes.contains(name) => {
                        Some(class(name))
                    }
                    DeclKind::Import => Some(value()),
                    DeclKind::Var | DeclKind::Const | DeclKind::Assigned => {
                        let lock = self.module_lock(i)?;
                        not_callable(&lock.lock).then(value)
                    }
                    _ => None,
                },
                Binding::Prelude(_) if self.resolver.env().is_prelude_class(name) => {
                    Some(class(name))
                }
                // An engine module (`create`) is not callable either.
                Binding::Prelude(_)
                    if self
                        .resolver
                        .env()
                        .host()
                        .native_classes
                        .get(name)
                        .is_some_and(|i| i.module) =>
                {
                    Some(NonAction::Module)
                }
                Binding::Global => {
                    let (_, lock) = self.global_traits(name);
                    lock.filter(not_callable).map(|_| value())
                }
                Binding::Local(_) | Binding::Upvalue(_) => match self.static_type(callee)? {
                    StaticType::Func | StaticType::Locked(LockType::Func | LockType::Any) => None,
                    _ => Some(value()),
                },
                Binding::Prelude(_) => None,
            },
            ExprKind::Field { object, name } => match &object.kind {
                // A locked field of this class (a dynamic field may hold a function).
                ExprKind::SelfRef => {
                    let ty = self.class_ctx.as_ref()?.fields.get(&name.name)?.clone()?;
                    let lock = self.resolve_lock(&ty, false)?;
                    not_callable(&lock).then(value)
                }
                // A property of an engine module (`camera.zoom`).
                ExprKind::Name(module) => {
                    let binding = self.resolver.resolve_read(module).ok().flatten()?;
                    if !matches!(binding, Binding::Prelude(_)) {
                        return None;
                    }
                    let info = self.resolver.env().host().native_classes.get(module)?;
                    (info.module && info.member_kind(&name.name) == Some("property")).then(value)
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// The names of an assignment target from its root: `Cat.body.shape` → `Cat`, `body`,
/// `shape`; `self.body.shape` → `self`, `body`, `shape`. Empty for other targets.
fn target_path(target: &Expr) -> Vec<String> {
    let mut parts = Vec::new();
    let mut e = target;
    loop {
        match &e.kind {
            ExprKind::Field { object, name } => {
                parts.push(name.name.clone());
                e = object;
            }
            ExprKind::Name(n) => {
                parts.push(n.clone());
                break;
            }
            ExprKind::SelfRef => {
                parts.push("self".to_owned());
                break;
            }
            _ => {
                parts.push(String::new());
                break;
            }
        }
    }
    parts.reverse();
    parts
}

/// A hint line of an event handler in the form without `func` (`docs/m16.md` §4.3):
/// `func pressed("Name") ... end` → `pressed("Name") ... end`. A form with a parameter
/// (`func collision(other)`) keeps its `func`.
fn without_func(line: &str, event: &str) -> String {
    let pattern = format!("func {event}");
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find(&pattern) {
        let after = &rest[i + pattern.len()..];
        let bare =
            after.starts_with("(\"") || after.starts_with("()") || after.starts_with(".class(");
        out.push_str(&rest[..i]);
        out.push_str(if bare { event } else { &pattern });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Why a statement's callee cannot be called ([`Compiler::known_non_action`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum NonAction {
    /// A value: a property, a locked variable, an import.
    Value,
    /// A class (the name).
    Class(String),
    /// An engine module (`create`).
    Module,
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

/// The text of an `every` time that is a number literal not greater than 0 (`every 0 s`,
/// `every -1 do`): such a timer could never run.
fn never_positive(interval: &Expr) -> Option<String> {
    let value = match &interval.kind {
        ExprKind::Int(n) => *n as f64,
        ExprKind::Float(f) => *f,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => match operand.kind {
            ExprKind::Int(n) => -(n as f64),
            ExprKind::Float(f) => -f,
            _ => return None,
        },
        _ => return None,
    };
    (value <= 0.0).then(|| value_text(interval))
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
    fn builtin_name_hiding_a_script_member_warns() {
        let m = compile_ok(
            "class Q\n  var print = 1\n  func len(x) return x end\n  \
             func go() print(len(3)) end\nend",
        );
        let msgs: Vec<&str> = m.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(
            msgs,
            vec![
                "'print' here is the built-in print, not the field Q.print: write self.print \
                 to use the field",
                "'len' here is the built-in len, not the method Q.len: write self.len \
                 to use the method",
            ]
        );
        // self.len(...) and a parameter named like the built-in are fine.
        let m = compile_ok(
            "class Q\n  func len(x) return x end\n  func go(print) self.len(print) end\nend",
        );
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    }

    #[test]
    fn member_access_on_a_builtin_named_like_a_method_does_not_warn() {
        // Like `draw.rect(...)` inside `func draw()`: a method has no members, so `math.x`
        // can only be the built-in module (engine-api.md §6.6, murkapl.md §9.4).
        let compile_ok = |text: &str| {
            let module = parse(SourceId(0), text).unwrap();
            compile(&module, &CompileEnv::new(["math"])).unwrap()
        };
        let m = compile_ok(
            "class Q\n  func math() return 1 end\n  \
             func go()\n    var a = math.floor(1.5)\n    var b = math.pi\n  end\nend",
        );
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        // A bare use still warns, and so does a member access when the member is a field.
        let m = compile_ok(
            "class Q\n  func math() return 1 end\n  func go() return math end\nend\n\
             class R\n  var math = 1\n  func go() return math.pi end\nend",
        );
        let msgs: Vec<&str> = m.warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(
            msgs,
            vec![
                "'math' here is the built-in math, not the method Q.math: write self.math \
                 to use the method",
                "'math' here is the built-in math, not the field R.math: write self.math \
                 to use the field",
            ]
        );
    }

    #[test]
    fn bare_member_names_in_methods_mean_self() {
        let m = compile_ok(
            "hp = 0\nclass P\n  var hp = 1\n  func f(x)\n    hp = x\n    var y = hp\n    \
             g()\n    return y\n  end\n  func g() end\nend",
        );
        let f = m.functions.iter().find(|f| f.name == "P.f").unwrap();
        let hp = m
            .constants
            .iter()
            .position(|c| *c == Constant::Str("hp".into()))
            .unwrap() as u32;
        let g = m
            .constants
            .iter()
            .position(|c| *c == Constant::Str("g".into()))
            .unwrap() as u32;
        assert_eq!(
            f.code[..8],
            [
                Instr::GetLocal(1),
                Instr::GetLocal(0),
                Instr::SetField(hp),
                Instr::GetLocal(0),
                Instr::GetField(hp),
                Instr::SetLocal(2),
                Instr::GetLocal(0),
                Instr::Invoke(g, 0),
            ],
            "{}",
            m.disassemble()
        );
        // Outside methods the module variable is meant, as before.
        assert!(m.main.code.contains(&Instr::SetModule(0)));
        assert_eq!(
            errors("class P\n  func f()\n    len = 1\n  end\nend"),
            vec![(
                3,
                "cannot assign to the built-in name 'len' inside a method: write var len = \
                 ... for a new variable"
                    .to_owned()
            )]
        );
    }

    #[test]
    fn host_default_base_and_callbacks() {
        let mut host = crate::resolver::HostInfo {
            default_base: Some("Thing".to_owned()),
            module_callbacks: vec!["draw".to_owned()],
            ..Default::default()
        };
        host.native_classes.insert(
            "Thing".to_owned(),
            crate::resolver::NativeClassInfo {
                name: "Thing".to_owned(),
                properties: vec![("x".to_owned(), true)],
                ..Default::default()
            },
        );
        let env = CompileEnv::new(["Thing", "draw"])
            .with_class("Thing")
            .with_host(Rc::new(host));
        let module = parse(
            SourceId(0),
            "class P\n  x = 3\n  func m() x = 1 end\nend\nfunc draw() draw() end",
        )
        .unwrap();
        let m = compile(&module, &env).unwrap();
        // `class P` extends the default base; `x = 3` sets its property, so no field.
        assert!(m.classes[0].has_super);
        assert!(m.classes[0].fields.is_empty());
        assert!(m.classes[0].field_init.is_some());
        assert_eq!(m.main.code[0], Instr::GetPrelude(0));
        // The callback `draw` keeps its module variable, but `draw` inside is the built-in.
        assert_eq!(m.module_vars, vec!["P", "draw"]);
        let draw = m.functions.iter().find(|f| f.name == "draw").unwrap();
        assert_eq!(draw.code[0], Instr::GetPrelude(1));
    }

    #[test]
    fn member_words_are_hidden_by_members() {
        // `fixed` is both an engine constant and a property: inside the class it is the
        // property (docs/m15.1.md §8); `type` stays the built-in.
        let mut host = crate::resolver::HostInfo {
            default_base: Some("Thing".to_owned()),
            member_words: ["fixed".to_owned()].into_iter().collect(),
            ..Default::default()
        };
        host.native_classes.insert(
            "Thing".to_owned(),
            crate::resolver::NativeClassInfo {
                name: "Thing".to_owned(),
                properties: vec![("fixed".to_owned(), true), ("type".to_owned(), true)],
                ..Default::default()
            },
        );
        let env = CompileEnv::new(["Thing", "fixed", "type"])
            .with_class("Thing")
            .with_host(Rc::new(host));
        let module = parse(
            SourceId(0),
            "class P
  func m()
    fixed = true
    return fixed
  end
end
print_me = fixed",
        )
        .unwrap();
        let m = compile(&module, &env).unwrap();
        assert!(!m.functions.is_empty());
        for f in &m.functions {
            assert!(
                !f.code.iter().any(|i| matches!(i, Instr::GetPrelude(1))),
                "{}: {:?}",
                f.name,
                f.code
            );
        }
        // Outside a class it is the constant.
        assert!(m.main.code.contains(&Instr::GetPrelude(1)));
        // A built-in that is not a member word still cannot be assigned in a method.
        let module = parse(
            SourceId(0),
            "class P
  func m()
    type = 1
  end
end",
        )
        .unwrap();
        assert!(compile(&module, &env).is_err());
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
