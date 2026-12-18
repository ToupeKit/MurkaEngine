//! Name resolution: scopes, the local-by-default rules, `var`, `const` and undefined names
//! (`docs/murkapl.md` §4).
//!
//! The compiler drives the resolver while it walks the AST in source order, which is exactly
//! what "already declared (textually earlier)" in §4.1 needs. Module-level names are collected
//! up front by [`ModuleScope::collect`], so functions may use module names declared further
//! down (§4.4).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use murka_i18n::t;

use crate::ast::{self, Stmt, StmtKind, TypeRef};
use crate::bytecode::{LockType, UpvalueDesc};
use crate::diagnostic::Diagnostic;
use crate::project::ProjectIndex;
use crate::source::{SourceId, Span};

/// What the compiler knows about the host (engine-api.md §19 item 8). The VM fills
/// `native_classes`, `functions`, `builtin_modules` and the core part of `docs` itself; the
/// host sets the rest. The host parts are empty by default (`murka script`), and then the
/// language is unchanged.
#[derive(Clone, Debug, Default)]
pub struct HostInfo {
    /// Other spellings of engine modules: (alias, module), e.g. `("Camera", "camera")`. The
    /// parser reads the alias as the module in expressions ([`crate::parse_with_aliases`]).
    pub module_aliases: Vec<(String, String)>,
    /// Engine classes and engine modules by name.
    pub native_classes: HashMap<String, NativeClassInfo>,
    /// The parent of classes without `extends` (`GameObject` in games; none in
    /// `murka script`). Must name an engine class in the prelude.
    pub default_base: Option<String>,
    /// Events that `func name("A", ...)` handlers may name.
    pub handler_events: Vec<HandlerEvent>,
    /// Calls whose string argument defines a known name (`create.Square("InLeft", ...)`),
    /// collected from every file of the project by the project index.
    pub name_defining_calls: Vec<NameDefiningCall>,
    /// Object names the host knows by itself (`.mscn` node names): a name that is otherwise
    /// undefined is looked up through the host at run time instead of being a compile error.
    pub host_names: HashSet<String>,
    /// Sound names the host knows by itself (besides `load.audio("Jump", ...)` calls).
    pub sound_names: HashSet<String>,
    /// The engine module whose members are the sounds (`audio`): a bare sound name `Jump`
    /// compiles to `audio.Jump` (engine-api.md §2.4). Without it, sound names are looked up
    /// through the host-name hook like object names.
    pub sound_module: Option<String>,
    /// The engine module whose members are the groups (`group`): a bare group name `Menu`
    /// compiles to `group.Menu` (`docs/m16.md` §6.5). Without it, group names are looked
    /// up through the host-name hook like object names.
    pub group_module: Option<String>,
    /// Calls whose arguments from a position on are object names (dotted path, `*` matches
    /// any name; position from 0): a bare known object name there is compiled as its text,
    /// so it means every object of that name, also ones made later (`create.Group("Menu",
    /// PlayButton)`, `group.*.add`; `docs/m16.md` §6.3). A bare group name before `.add`
    /// counts as `group.<name>.add`.
    pub object_name_args: Vec<(String, u8)>,
    /// Top-level functions the host calls as scene callbacks (`ready`, `update`, `draw`,
    /// `input`, ...). Such a function named like a built-in does not hide the built-in
    /// (engine-api.md §20 L16); the host still finds it with [`crate::Vm::module_var`].
    pub module_callbacks: Vec<String>,
    /// The parameters the engine passes to its callbacks (`update` → `["dt"]`, `draw` →
    /// none): a top-level function, or with [`CallbackParams::on_objects`] a class method,
    /// of that name that cannot take them is a compile error with the right header.
    pub callback_params: Vec<CallbackParams>,
    /// Allowed values of engine properties, for the compile-time check of number literals
    /// stored into them (engine-api.md §4.3, §20 L15). Keys are a property name (`alpha`), a
    /// part property (`texture.rounding`, `color.r`) or an engine module property
    /// (`game.timeScale`). One range applies to every value of a list (`size = 100, -5`);
    /// several ranges apply by position (`color = 300, 0, 0`).
    pub property_ranges: HashMap<String, Vec<ValueRange>>,
    /// Allowed values of the arguments of built-in functions, by function name (`RGB`,
    /// `RGBA`): number literals out of range are errors, like for `property_ranges` (one
    /// range for every argument, or one per position).
    pub call_ranges: HashMap<String, Vec<ValueRange>>,
    /// Calls of engine-module members that are compile errors, by dotted path, with the
    /// message (`create.Square` when the project has a class `Square`, engine-api.md §6.1).
    pub call_errors: HashMap<String, String>,
    /// Function and method names that other engines call automatically but this host does
    /// not (`onCollisionEnter`, `_physics_process`), with the warning that says what to
    /// write instead. A top-level function or class method with such a name is a compile
    /// warning (it would silently never run).
    pub callback_habits: HashMap<String, String>,
    /// Compile-time checks of string literal arguments of engine calls, by dotted call
    /// path (`load.font`): `load.font("nofile.ttf")` with a file the project does not have
    /// is an error with the run-time message, at the call (`murka check`). Empty by
    /// default; then such calls fail only when they run.
    pub literal_args: HashMap<String, LiteralArgCheck>,
    /// The known object names are complete (every scene and script of the project is
    /// indexed): a handler `func pressed("A")` for a name nothing defines gets a warning.
    pub object_names_complete: bool,
    /// `Enemy[i]` on a bare known object name compiles to a call `module.member("Enemy", i)`
    /// of this engine function (`("find", "objectAt")`); `None`: indexing a name is plain.
    pub object_index_call: Option<(String, String)>,
    /// `A.exists` on a bare known object name compiles to `module.member("A") != nil` with this
    /// engine function (`("find", "object")`), so it is `false` when no object of that name
    /// is in the scene instead of an error (`docs/m16.md` §6). `None`: a plain member read.
    pub object_exists_call: Option<(String, String)>,
    /// The same for a bare known group name: `Menu.exists` → `find.group("Menu") != nil`.
    pub group_exists_call: Option<(String, String)>,
    /// The argument counts of built-in functions by call path (`print`, `math.round`,
    /// `create.Text`), for the compile-time check of calls that surely mean the built-in.
    /// The VM fills it from the prelude ([`crate::Vm::set_prelude`]).
    pub functions: HashMap<String, Arity>,
    /// The members of built-in modules (`math`, `random`), filled by the VM: an unknown
    /// member is a compile error.
    pub builtin_modules: HashMap<String, Vec<String>>,
    /// The API documentation of every built-in (`docs/murkapl.md` §22.1): the VM adds the
    /// core library's, the host adds its own ([`crate::Vm::add_docs`]). Errors show usage
    /// and examples from it.
    pub docs: crate::docs::DocIndex,
    /// Prelude names that a member of the class hides inside its methods and class-body
    /// lines, unlike other built-ins (engine-api.md §2.3: members, step 2, before built-ins,
    /// step 5). The engine's choice word `fixed` (`Move.type = fixed`) is also the property
    /// `fixed`: inside a class, a bare `fixed` is the object's own property
    /// (`docs/m15.1.md` §8).
    pub member_words: HashSet<String>,
    /// Properties whose value is a choice word written bare (`Move.type = dynamic`,
    /// `Shop.direction = both`) → the hint lines under the error when the word is not one
    /// (`Move.type = hello`): what the property accepts.
    pub choice_hints: HashMap<String, Vec<String>>,
    /// Words a property takes without quotes in one place only: after `obj.property =` and
    /// in a comparison with it (`"body.shape"` → `auto`, `box`, ...; `docs/m16.md` §2).
    /// There the bare word is the text, unless the user made a variable of that name.
    pub property_words: HashMap<String, Vec<String>>,
}

/// The check of one literal argument of an engine call (see [`HostInfo::literal_args`]).
#[derive(Clone)]
pub struct LiteralArgCheck {
    /// Which argument, from 1.
    pub arg: usize,
    /// Also every argument after `arg` (variadic calls: the frames of an animation).
    pub rest: bool,
    /// Also the texts inside a list literal argument (`create.Animation("Run", ["a.png"])`).
    pub lists: bool,
    /// The literal's text → the error message and the hint lines shown after the call's
    /// usage, or `None` when the value is fine.
    pub check: Rc<LiteralCheckFn>,
    /// Checks every literal argument of the call, of any kind: (argument number from 1,
    /// the literal) → the error message and hint lines (`create.Picture("A", 0, 0, 5)`:
    /// the path must be a text).
    pub typed: Option<Rc<TypedLiteralFn>>,
}

/// See [`LiteralArgCheck::check`].
pub type LiteralCheckFn = dyn Fn(&str) -> Option<(String, Vec<String>)>;

/// See [`LiteralArgCheck::typed`].
pub type TypedLiteralFn = dyn Fn(usize, &LiteralValue<'_>) -> Option<(String, Vec<String>)>;

/// A literal argument written in the code (`-10` counts as a number literal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LiteralValue<'a> {
    Str(&'a str),
    Int(i64),
    Float(f64),
    Bool(bool),
    Nil,
}

impl LiteralValue<'_> {
    /// The type name as run-time errors say it (`int`, `string`).
    pub fn type_name(&self) -> &'static str {
        match self {
            LiteralValue::Str(_) => "string",
            LiteralValue::Int(_) => "int",
            LiteralValue::Float(_) => "float",
            LiteralValue::Bool(_) => "bool",
            LiteralValue::Nil => "nil",
        }
    }

    /// The number, for number literals.
    pub fn number(&self) -> Option<f64> {
        match *self {
            LiteralValue::Int(i) => Some(i as f64),
            LiteralValue::Float(f) => Some(f),
            _ => None,
        }
    }
}

impl LiteralArgCheck {
    pub fn new(
        arg: usize,
        check: impl Fn(&str) -> Option<(String, Vec<String>)> + 'static,
    ) -> Self {
        LiteralArgCheck {
            arg,
            rest: false,
            lists: false,
            check: Rc::new(check),
            typed: None,
        }
    }

    /// Also checks every literal argument with `typed` (see [`LiteralArgCheck::typed`]).
    pub fn with_typed(
        self,
        typed: impl Fn(usize, &LiteralValue<'_>) -> Option<(String, Vec<String>)> + 'static,
    ) -> Self {
        LiteralArgCheck {
            typed: Some(Rc::new(typed)),
            ..self
        }
    }

    /// Checks argument `arg` and every argument after it.
    pub fn and_rest(self) -> Self {
        LiteralArgCheck { rest: true, ..self }
    }

    /// Also checks the texts inside a list literal given as one of the checked arguments.
    pub fn and_lists(self) -> Self {
        LiteralArgCheck {
            lists: true,
            ..self
        }
    }
}

impl std::fmt::Debug for LiteralArgCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiteralArgCheck")
            .field("arg", &self.arg)
            .field("rest", &self.rest)
            .field("lists", &self.lists)
            .finish_non_exhaustive()
    }
}

/// An engine callback and the parameters the engine calls it with (see
/// [`HostInfo::callback_params`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallbackParams {
    pub name: String,
    pub params: Vec<String>,
    /// Also a method the engine calls on objects (`update` of a class), not only a scene
    /// function (`back`).
    pub on_objects: bool,
}

impl CallbackParams {
    pub fn new(name: &str, params: &[&str], on_objects: bool) -> Self {
        CallbackParams {
            name: name.to_owned(),
            params: params.iter().map(|p| (*p).to_owned()).collect(),
            on_objects,
        }
    }

    /// `func update(dt)`.
    pub fn header(&self) -> String {
        format!("func {}({})", self.name, self.params.join(", "))
    }
}

/// How many arguments a built-in function takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arity {
    pub min: u8,
    /// `None`: any number.
    pub max: Option<u8>,
}

impl Arity {
    pub fn accepts(&self, n: usize) -> bool {
        n >= usize::from(self.min) && self.max.is_none_or(|m| n <= usize::from(m))
    }
}

/// An inclusive range of allowed numbers; `None` means no bound on that side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl ValueRange {
    pub fn contains(&self, v: f64) -> bool {
        self.min.is_none_or(|m| v >= m) && self.max.is_none_or(|m| v <= m)
    }

    /// `0 to 100`, `0 or more`, `at most 5`.
    pub fn describe(&self) -> String {
        // Whole bounds read as whole numbers (`0 to 100`, not `0.0 to 100.0`).
        let num = |v: f64| {
            if v.fract() == 0.0 && v.abs() < 1e15 {
                format!("{}", v as i64)
            } else {
                crate::value::format_float(v)
            }
        };
        match (self.min, self.max) {
            (Some(lo), Some(hi)) => t!(LangValueRangeBetween, min = num(lo), max = num(hi)),
            (Some(lo), None) => t!(LangValueRangeAtLeast, min = num(lo)),
            (None, Some(hi)) => t!(LangValueRangeAtMost, max = num(hi)),
            (None, None) => t!(LangValueRangeAny),
        }
    }
}

impl HostInfo {
    /// The registered engine class `name` (not an engine module).
    pub fn engine_class(&self, name: &str) -> Option<&NativeClassInfo> {
        self.native_classes.get(name).filter(|c| !c.module)
    }
}

/// The members of an engine class (or engine module) as the compiler sees them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeClassInfo {
    /// The class has a member hook (`create.Player`, `audio.Jump`): members that are not
    /// listed may still exist.
    pub dynamic_members: bool,
    /// The class has a call hook: its objects (an engine module) can be called.
    pub callable: bool,
    pub name: String,
    pub parent: Option<String>,
    /// An engine module's singleton class (not a class scripts can use).
    pub module: bool,
    /// Properties (own and inherited) with "has a setter".
    pub properties: Vec<(String, bool)>,
    /// Methods (own and inherited).
    pub methods: Vec<String>,
    pub constants: Vec<String>,
}

impl NativeClassInfo {
    /// What `name` is on this class: `"property"`, `"method"` or neither.
    pub fn member_kind(&self, name: &str) -> Option<&'static str> {
        if self.properties.iter().any(|(p, _)| p == name) {
            Some("property")
        } else if self.methods.iter().any(|m| m == name) {
            Some("method")
        } else {
            None
        }
    }
}

/// An engine event that handlers may name, with how many filter strings it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerEvent {
    pub name: String,
    pub min_filters: u8,
    pub max_filters: u8,
    /// `func name.class("A")` (filters are class names) is allowed for this event.
    pub by_class: bool,
}

/// A `global` declaration as other modules see it at compile time (engine-api.md §15.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalInfo {
    pub is_const: bool,
    /// The lock type as written (`int`, `enemy.Enemy`), if any.
    pub ty: Option<String>,
    /// Where it is declared.
    pub source: SourceId,
    pub span: Span,
}

impl GlobalInfo {
    /// `global const X: int` for messages.
    pub fn describe(&self, name: &str) -> String {
        let mut text = String::from(if self.is_const {
            "global const "
        } else {
            "global "
        });
        text.push_str(name);
        if let Some(ty) = &self.ty {
            text.push_str(": ");
            text.push_str(ty);
        }
        text
    }

    /// Two declarations of one global must agree on `const` and the lock (§15.4).
    pub fn agrees_with(&self, other: &GlobalInfo) -> bool {
        self.is_const == other.is_const && self.ty == other.ty
    }

    /// The declarations of `global` statements at the top level of a parsed module.
    pub fn collect(module: &ast::Module) -> Vec<(String, GlobalInfo)> {
        module
            .body
            .iter()
            .filter_map(|stmt| match &stmt.kind {
                StmtKind::Global {
                    name, is_const, ty, ..
                } => Some((
                    name.name.clone(),
                    GlobalInfo {
                        is_const: *is_const,
                        ty: ty.as_ref().map(type_text),
                        source: module.source,
                        span: name.span,
                    },
                )),
                _ => None,
            })
            .collect()
    }
}

/// `enemy.Enemy` as written.
pub(crate) fn type_text(ty: &TypeRef) -> String {
    ty.path
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

/// A call such as `create.Square(...)` (path `["create", "Square"]`) whose argument number
/// `arg` (0-based), when it is a string literal, is a known host name. A path segment `"*"`
/// matches any name (`["create", "class", "*"]` for `create.class.Player(...)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameDefiningCall {
    pub path: Vec<String>,
    pub arg: u8,
    pub kind: NameKind,
}

impl NameDefiningCall {
    /// A call path written with dots (`"create.class.*"`).
    pub fn new(path: &str, arg: u8, kind: NameKind) -> Self {
        NameDefiningCall {
            path: path.split('.').map(str::to_owned).collect(),
            arg,
            kind,
        }
    }
}

/// What a name-defining call names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    /// An object (`create.Square("InLeft", ...)`).
    Object,
    /// A sound (`load.audio("Jump", ...)`).
    Sound,
    /// A group of objects (`create.Group("Menu", ...)`, `docs/m16.md` §6.5).
    Group,
}

/// Names visible to every module (the built-in prelude), in the VM's prelude order, plus
/// what the compiler knows about the host.
#[derive(Clone, Debug, Default)]
pub struct CompileEnv {
    names: Vec<String>,
    index: HashMap<String, u32>,
    /// Prelude names whose value is a class (usable as lock types, §5.1).
    classes: HashSet<String>,
    host: Rc<HostInfo>,
    /// Globals declared by the other modules of the project (engine-api.md §15.4), by name.
    globals: Rc<HashMap<String, Vec<GlobalInfo>>>,
    /// The project index (engine-api.md §20 L1); empty for a compile without a VM.
    project: Rc<ProjectIndex>,
}

impl CompileEnv {
    pub fn new<I, S>(prelude: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut env = CompileEnv::default();
        for name in prelude {
            let name = name.into();
            if env.index.contains_key(&name) {
                continue;
            }
            let i = u32::try_from(env.names.len()).unwrap_or(u32::MAX);
            env.index.insert(name.clone(), i);
            env.names.push(name);
        }
        env
    }

    /// Marks prelude name `name` as a class.
    pub fn with_class(mut self, name: &str) -> Self {
        self.classes.insert(name.to_owned());
        self
    }

    pub fn is_prelude_class(&self, name: &str) -> bool {
        self.classes.contains(name)
    }

    pub fn prelude_index(&self, name: &str) -> Option<u32> {
        self.index.get(name).copied()
    }

    pub fn prelude_names(&self) -> &[String] {
        &self.names
    }

    /// Sets the host information.
    pub fn with_host(mut self, host: Rc<HostInfo>) -> Self {
        self.host = host;
        self
    }

    pub fn host(&self) -> &HostInfo {
        &self.host
    }

    /// Sets the globals declared by the modules of the project (the module being compiled
    /// may be among them; its own declarations are taken from its source).
    pub fn with_globals(mut self, globals: Rc<HashMap<String, Vec<GlobalInfo>>>) -> Self {
        self.globals = globals;
        self
    }

    pub fn globals(&self) -> &HashMap<String, Vec<GlobalInfo>> {
        &self.globals
    }

    /// True if a class member named `name` hides the prelude name (see
    /// [`HostInfo::member_words`]).
    pub fn is_member_word(&self, name: &str) -> bool {
        self.host.member_words.contains(name)
    }

    /// True if `name` is a bare name the host knows (see [`HostInfo::host_names`]).
    pub fn is_host_name(&self, name: &str) -> bool {
        self.host.host_names.contains(name)
    }

    /// Sets the project index.
    pub fn with_project(mut self, project: Rc<ProjectIndex>) -> Self {
        self.project = project;
        self
    }

    pub fn project(&self) -> &ProjectIndex {
        &self.project
    }

    /// True if `name` is a known object name: from the host or from a name-defining call
    /// anywhere in the project (engine-api.md §2.1).
    pub fn is_object_name(&self, name: &str) -> bool {
        self.host.host_names.contains(name) || self.project.object_names().contains(name)
    }

    /// True if `name` is a known sound name (engine-api.md §2.4).
    pub fn is_sound_name(&self, name: &str) -> bool {
        self.host.sound_names.contains(name) || self.project.sound_names().contains(name)
    }

    /// True if `name` is a known group name (`docs/m16.md` §6.5).
    pub fn is_group_name(&self, name: &str) -> bool {
        self.project.group_names().contains(name)
    }
}

/// How a module-level name was introduced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclKind {
    /// Only by plain assignment (`x = 1`).
    Assigned,
    Var,
    Const,
    Func,
    Class,
    /// `import "path"`: the binding holds a module object.
    Import,
    /// `from "path" import name`: the binding holds whatever the module exports.
    FromImport,
}

impl DeclKind {
    fn is_declaration(self) -> bool {
        self != DeclKind::Assigned
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ModuleVar {
    pub name: String,
    pub kind: DeclKind,
    pub span: Span,
    /// Lock type of a `var name: T` / `const NAME: T` declaration.
    pub ty: Option<TypeRef>,
}

/// All module-level variables of one module.
#[derive(Debug, Default)]
pub(crate) struct ModuleScope {
    pub vars: Vec<ModuleVar>,
    index: HashMap<String, u32>,
    /// Top-level callback functions that do not hide the built-in of the same name
    /// (engine-api.md §20 L16): they have a module variable, but bare names skip it.
    hidden: HashMap<String, u32>,
}

impl ModuleScope {
    /// Collects every top-level name: declarations and plain assignments anywhere in the
    /// top-level code (including inside top-level `if`/`while` blocks, but not inside
    /// functions or classes).
    ///
    /// A plain assignment to a name in `globals` assigns the global (engine-api.md §15.4),
    /// so it does not make a module variable.
    pub fn collect(
        module: &ast::Module,
        globals: &HashSet<String>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        let mut scope = ModuleScope::default();
        scope.collect_block(module.source, &module.body, globals, diagnostics);
        scope
    }

    pub fn lookup(&self, name: &str) -> Option<(u32, &ModuleVar)> {
        let i = *self.index.get(name)?;
        Some((i, &self.vars[i as usize]))
    }

    /// Like [`ModuleScope::lookup`], but also finds hidden callback functions (for storing
    /// the function itself).
    pub fn lookup_declared(&self, name: &str) -> Option<(u32, &ModuleVar)> {
        let i = *self.index.get(name).or_else(|| self.hidden.get(name))?;
        Some((i, &self.vars[i as usize]))
    }

    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.contains_key(name)
    }

    /// Hides the top-level functions for which `hide` is true from bare names.
    pub fn hide_functions(&mut self, hide: impl Fn(&str) -> bool) {
        let names: Vec<String> = self
            .vars
            .iter()
            .filter(|v| v.kind == DeclKind::Func && hide(&v.name))
            .map(|v| v.name.clone())
            .collect();
        for name in names {
            if let Some(i) = self.index.remove(&name) {
                self.hidden.insert(name, i);
            }
        }
    }

    fn collect_block(
        &mut self,
        source: SourceId,
        block: &[Stmt],
        globals: &HashSet<String>,
        diags: &mut Vec<Diagnostic>,
    ) {
        for stmt in block {
            match &stmt.kind {
                StmtKind::Var { name, ty, .. } => {
                    self.declare(source, &name.name, DeclKind::Var, name.span, diags);
                    self.set_type(&name.name, ty);
                }
                StmtKind::Const { name, ty, .. } => {
                    self.declare(source, &name.name, DeclKind::Const, name.span, diags);
                    self.set_type(&name.name, ty);
                }
                StmtKind::Func { name, .. } => {
                    self.declare(source, &name.name, DeclKind::Func, name.span, diags)
                }
                StmtKind::Class(class) => self.declare(
                    source,
                    &class.name.name,
                    DeclKind::Class,
                    class.name.span,
                    diags,
                ),
                StmtKind::Import {
                    path,
                    path_span,
                    alias,
                } => {
                    let (name, span) = match alias {
                        Some(a) => (a.name.clone(), a.span),
                        None => (import_binding_name(path), *path_span),
                    };
                    if is_identifier(&name) {
                        self.declare(source, &name, DeclKind::Import, span, diags);
                    }
                }
                StmtKind::FromImport { names, .. } => {
                    for (name, alias) in names {
                        let bound = alias.as_ref().unwrap_or(name);
                        self.declare(source, &bound.name, DeclKind::FromImport, bound.span, diags);
                    }
                }
                StmtKind::Assign { targets, .. } => {
                    for target in targets {
                        if let ast::ExprKind::Name(n) = &target.kind {
                            if !globals.contains(n) {
                                self.declare(source, n, DeclKind::Assigned, target.span, diags);
                            }
                        }
                    }
                }
                StmtKind::If {
                    branches,
                    else_body,
                } => {
                    for (_, body) in branches {
                        self.collect_block(source, body, globals, diags);
                    }
                    if let Some(body) = else_body {
                        self.collect_block(source, body, globals, diags);
                    }
                }
                StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                    self.collect_block(source, body, globals, diags)
                }
                StmtKind::Try {
                    body,
                    catch,
                    finally,
                } => {
                    self.collect_block(source, body, globals, diags);
                    if let Some(c) = catch {
                        self.collect_block(source, &c.body, globals, diags);
                    }
                    if let Some(f) = finally {
                        self.collect_block(source, f, globals, diags);
                    }
                }
                // Globals and handlers are not module variables.
                StmtKind::Global { .. }
                | StmtKind::Handler(_)
                | StmtKind::Tween { .. }
                | StmtKind::Expr(_)
                | StmtKind::CompoundAssign { .. }
                | StmtKind::Return(_)
                | StmtKind::Break
                | StmtKind::Continue
                | StmtKind::Throw(_)
                // The body of `every` is a function: its names are its own.
                | StmtKind::Every(_) => {}
            }
        }
    }

    fn set_type(&mut self, name: &str, ty: &Option<TypeRef>) {
        if let (Some(ty), Some(&i)) = (ty, self.index.get(name)) {
            let var = &mut self.vars[i as usize];
            if var.ty.is_none() {
                var.ty = Some(ty.clone());
            }
        }
    }

    fn declare(
        &mut self,
        source: SourceId,
        name: &str,
        kind: DeclKind,
        span: Span,
        diags: &mut Vec<Diagnostic>,
    ) {
        if let Some(&i) = self.index.get(name) {
            let existing = &mut self.vars[i as usize];
            if kind.is_declaration() {
                if existing.kind.is_declaration() {
                    diags.push(
                        Diagnostic::error(source, span, t!(LangDeclAlreadyInModule, name = name))
                            .with_note(existing.span.loc(source), t!(LangDeclFirstHere)),
                    );
                } else {
                    // `x = 1` followed by `var x`: the same module variable.
                    existing.kind = kind;
                    existing.span = span;
                }
            }
            return;
        }
        let i = u32::try_from(self.vars.len()).unwrap_or(u32::MAX);
        self.index.insert(name.to_owned(), i);
        self.vars.push(ModuleVar {
            name: name.to_owned(),
            kind,
            span,
            ty: None,
        });
    }
}

/// Checks the form of a module path as written (§13.4.1): `/` separators, no empty
/// segments, no leading `/`, no control characters (which are never printed back).
pub(crate) fn check_path_syntax(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err(t!(LangPathEmpty));
    }
    if path.chars().any(char::is_control) {
        return Err(t!(LangPathControlChar));
    }
    if path.contains('\\') {
        return Err(t!(LangPathBackslash, path = path));
    }
    if path.starts_with('/') {
        return Err(t!(LangPathLeadingSlash, path = path));
    }
    if path.split('/').any(str::is_empty) {
        return Err(t!(LangPathInvalid, path = path));
    }
    Ok(())
}

/// The name bound by `import "a/b/enemy"`: the last path segment without an extension.
pub(crate) fn import_binding_name(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    let stem = last
        .strip_suffix(".murka")
        .or_else(|| last.strip_suffix(".mpl"))
        .unwrap_or(last);
    stem.to_owned()
}

pub(crate) use crate::lexer::is_identifier;

/// The lock of a variable: its `CheckType` index and the type (for compile-time checks).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LockInfo {
    pub check: u32,
    pub lock: LockType,
}

/// A local variable of one function.
#[derive(Clone, Debug)]
pub(crate) struct LocalVar {
    pub slot: u16,
    pub is_const: bool,
    pub lock: Option<LockInfo>,
}

/// The locals of one function being compiled. Locals have function scope (§4.1), except
/// `for` loop variables, which are block-scoped (see [`Resolver::declare_block_local`]).
#[derive(Debug)]
pub(crate) struct FunctionScope {
    locals: HashMap<String, LocalVar>,
    /// Debug name of every slot; slot 0 is the callee.
    pub slot_names: Vec<String>,
    /// Variables captured from enclosing functions (§21.2).
    pub upvalues: Vec<UpvalueDesc>,
    /// Constness of each upvalue, so assignments through closures respect `const`.
    upvalue_const: Vec<bool>,
    /// Lock of each upvalue, so stores through closures are checked too.
    upvalue_lock: Vec<Option<LockInfo>>,
    /// Hidden slots for the temporaries of one statement, reused by later statements.
    temps: Vec<u16>,
    /// Slots of ended block variables, free for the next block variable.
    free_slots: Vec<u16>,
}

impl FunctionScope {
    fn new() -> Self {
        FunctionScope {
            locals: HashMap::new(),
            slot_names: vec![String::new()],
            upvalues: Vec::new(),
            upvalue_const: Vec::new(),
            upvalue_lock: Vec::new(),
            temps: Vec::new(),
            free_slots: Vec::new(),
        }
    }

    /// A slot for a block-scoped variable: a slot freed by an ended block, else a new one.
    fn block_slot(&mut self, debug_name: &str) -> Result<u16, String> {
        match self.free_slots.pop() {
            Some(slot) => {
                self.slot_names[usize::from(slot)] = debug_name.to_owned();
                Ok(slot)
            }
            None => self.new_slot(debug_name),
        }
    }

    fn new_slot(&mut self, debug_name: &str) -> Result<u16, String> {
        // Slot u16::MAX is never used, so the slot count always fits in a u16.
        let slot = u16::try_from(self.slot_names.len())
            .ok()
            .filter(|&s| s < u16::MAX)
            .ok_or_else(|| t!(LangLimitLocals, limit = 65534))?;
        self.slot_names.push(debug_name.to_owned());
        Ok(slot)
    }
}

/// Where a name lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    Local(u16),
    /// A local of an enclosing function, captured by the closure (§4.1 rule 2).
    Upvalue(u16),
    Module(u32),
    /// A global variable (engine-api.md §15.4); the compiler knows its declaration.
    Global,
    Prelude(u32),
}

/// Tracks the scopes while the compiler walks a module.
pub(crate) struct Resolver<'e> {
    pub module: ModuleScope,
    env: &'e CompileEnv,
    /// Functions being compiled, innermost last. `functions[0]` is the module's top-level
    /// code: its only locals are block-scoped `for` variables and hidden slots (plain
    /// top-level assignments create module variables).
    functions: Vec<FunctionScope>,
    /// Every global the module can see: its own and those of the other modules.
    globals: HashSet<String>,
}

impl<'e> Resolver<'e> {
    pub fn new(module: ModuleScope, env: &'e CompileEnv, globals: HashSet<String>) -> Self {
        Resolver {
            module,
            env,
            functions: vec![FunctionScope::new()],
            globals,
        }
    }

    pub fn is_global(&self, name: &str) -> bool {
        self.globals.contains(name)
    }

    pub fn global_names(&self) -> impl Iterator<Item = &str> {
        self.globals.iter().map(String::as_str)
    }

    pub fn env(&self) -> &'e CompileEnv {
        self.env
    }

    pub fn begin_function(&mut self) {
        self.functions.push(FunctionScope::new());
    }

    /// Ends the innermost function (never the top-level scope).
    pub fn end_function(&mut self) -> Option<FunctionScope> {
        if self.functions.len() > 1 {
            self.functions.pop()
        } else {
            None
        }
    }

    /// The scope of the module's top-level code.
    pub fn main_scope(&self) -> &FunctionScope {
        &self.functions[0]
    }

    /// True inside a function (not in top-level code).
    pub fn in_function(&self) -> bool {
        self.functions.len() > 1
    }

    fn current(&mut self) -> &mut FunctionScope {
        let last = self.functions.len() - 1;
        &mut self.functions[last]
    }

    /// Resolves a name that is read.
    pub fn resolve_read(&mut self, name: &str) -> Result<Option<Binding>, String> {
        let cur = self.functions.len() - 1;
        if let Some(local) = self.functions[cur].locals.get(name) {
            return Ok(Some(Binding::Local(local.slot)));
        }
        if let Some((index, _)) = self.resolve_upvalue(cur, name)? {
            return Ok(Some(Binding::Upvalue(index)));
        }
        if let Some((i, _)) = self.module.lookup(name) {
            return Ok(Some(Binding::Module(i)));
        }
        // Name order (engine-api.md §2.3): module names, then globals, then built-ins.
        if self.globals.contains(name) {
            return Ok(Some(Binding::Global));
        }
        Ok(self.env.prelude_index(name).map(Binding::Prelude))
    }

    /// Resolves a name that is a local, a parameter or a captured variable (rule 1 of
    /// engine-api.md §2.3), without looking further.
    pub fn resolve_local(&mut self, name: &str) -> Result<Option<Binding>, String> {
        let cur = self.functions.len() - 1;
        if let Some(local) = self.functions[cur].locals.get(name) {
            return Ok(Some(Binding::Local(local.slot)));
        }
        Ok(self
            .resolve_upvalue(cur, name)?
            .map(|(index, _)| Binding::Upvalue(index)))
    }

    /// Finds `name` in the functions enclosing function number `f` and makes it an upvalue of
    /// `f` (and of every function in between). Returns the upvalue index and constness.
    fn resolve_upvalue(&mut self, f: usize, name: &str) -> Result<Option<(u16, bool)>, String> {
        let Some(parent) = f.checked_sub(1) else {
            return Ok(None);
        };
        if let Some(local) = self.functions[parent].locals.get(name) {
            let (slot, is_const, lock) = (local.slot, local.is_const, local.lock.clone());
            return self.add_upvalue(f, true, slot, is_const, lock).map(Some);
        }
        match self.resolve_upvalue(parent, name)? {
            Some((index, is_const)) => {
                let lock = self.functions[parent].upvalue_lock[usize::from(index)].clone();
                self.add_upvalue(f, false, index, is_const, lock).map(Some)
            }
            None => Ok(None),
        }
    }

    fn add_upvalue(
        &mut self,
        f: usize,
        is_local: bool,
        index: u16,
        is_const: bool,
        lock: Option<LockInfo>,
    ) -> Result<(u16, bool), String> {
        let scope = &mut self.functions[f];
        let desc = UpvalueDesc { is_local, index };
        if let Some(i) = scope.upvalues.iter().position(|&u| u == desc) {
            // `i` < upvalues.len(), which is checked against u16 below.
            return Ok((i as u16, scope.upvalue_const[i]));
        }
        let i = u16::try_from(scope.upvalues.len())
            .map_err(|_| t!(LangLimitUpvalues, limit = 65535))?;
        scope.upvalues.push(desc);
        scope.upvalue_const.push(is_const);
        scope.upvalue_lock.push(lock);
        Ok((i, is_const))
    }

    /// The lock of a local or captured variable that `binding` refers to (module variables'
    /// locks are tracked by the compiler).
    pub fn binding_lock(&self, name: &str, binding: Binding) -> Option<LockInfo> {
        let scope = &self.functions[self.functions.len() - 1];
        match binding {
            Binding::Local(_) => scope.locals.get(name).and_then(|l| l.lock.clone()),
            Binding::Upvalue(i) => scope.upvalue_lock.get(usize::from(i)).cloned().flatten(),
            Binding::Module(_) | Binding::Global | Binding::Prelude(_) => None,
        }
    }

    /// Makes `self` a constant local in slot 0 of the current function (a method).
    pub fn declare_self(&mut self) {
        let scope = self.current();
        scope.slot_names[0] = "self".to_owned();
        scope.locals.insert(
            "self".to_owned(),
            LocalVar {
                slot: 0,
                is_const: true,
                lock: None,
            },
        );
    }

    /// Resolves the target of a plain assignment with rules 1–4 of §4.1, declaring a new local
    /// when needed. Errors are messages for the target's span.
    pub fn resolve_assign(&mut self, name: &str) -> Result<Binding, String> {
        let cur = self.functions.len() - 1;
        if let Some(local) = self.functions[cur].locals.get(name) {
            if local.is_const {
                return Err(t!(LangAssignConst, name = name));
            }
            return Ok(Binding::Local(local.slot));
        }
        if let Some((index, is_const)) = self.resolve_upvalue(cur, name)? {
            if is_const {
                return Err(t!(LangAssignConst, name = name));
            }
            return Ok(Binding::Upvalue(index));
        }
        if self.module.is_hidden(name) {
            return Err(t!(LangAssignFunctionsConst, name = name));
        }
        if let Some((i, var)) = self.module.lookup(name) {
            return Err(match var.kind {
                DeclKind::Assigned | DeclKind::Var => return Ok(Binding::Module(i)),
                DeclKind::Const => t!(LangAssignConst, name = name),
                DeclKind::Func => t!(LangAssignFunctionsConst, name = name),
                DeclKind::Class => t!(LangAssignClassesConst, name = name),
                DeclKind::Import | DeclKind::FromImport => t!(LangAssignImportsConst, name = name),
            });
        }
        if self.globals.contains(name) {
            return Ok(Binding::Global);
        }
        if self.in_function() {
            return self.declare_local(name, false, None).map(Binding::Local);
        }
        // Top-level assignments were all collected up front; reaching this point means the
        // collector and the compiler disagree, which is a bug in this crate.
        Err(format!(
            "internal error: module variable '{name}' was not collected"
        ))
    }

    /// Declares a new local in the current function (`var`, `const`, parameters, nested
    /// `func`). Declaring a name that already is a local of this function is an error.
    pub fn declare_local(
        &mut self,
        name: &str,
        is_const: bool,
        lock: Option<LockInfo>,
    ) -> Result<u16, String> {
        if !self.in_function() {
            return Err(format!(
                "internal error: no function to declare '{name}' in"
            ));
        }
        let scope = self.current();
        if scope.locals.contains_key(name) {
            return Err(t!(LangDeclAlreadyInFunction, name = name));
        }
        let slot = scope.new_slot(name)?;
        scope.locals.insert(
            name.to_owned(),
            LocalVar {
                slot,
                is_const,
                lock,
            },
        );
        Ok(slot)
    }

    /// Declares a block-scoped variable (a `for` loop or `catch` variable) in a free slot. It shadows
    /// any variable with the same name until [`Resolver::end_block_local`] restores it.
    pub fn declare_block_local(&mut self, name: &str) -> Result<(u16, Option<LocalVar>), String> {
        let scope = self.current();
        let slot = scope.block_slot(name)?;
        let previous = scope.locals.insert(
            name.to_owned(),
            LocalVar {
                slot,
                is_const: false,
                lock: None,
            },
        );
        Ok((slot, previous))
    }

    pub fn end_block_local(&mut self, name: &str, previous: Option<LocalVar>) {
        let scope = self.current();
        // The variable's block is over (its upvalue is closed): its slot can be reused.
        let ended = match previous {
            Some(var) => scope.locals.insert(name.to_owned(), var),
            None => scope.locals.remove(name),
        };
        if let Some(ended) = ended {
            scope.free_slots.push(ended.slot);
        }
    }

    /// A slot that no name refers to (for example a `for` loop's iterator).
    pub fn hidden_slot(&mut self, debug_name: &str) -> Result<u16, String> {
        self.current().block_slot(debug_name)
    }

    /// Frees a slot from [`Resolver::hidden_slot`] whose statement is over.
    pub fn release_hidden_slot(&mut self, slot: u16) {
        self.current().free_slots.push(slot);
    }

    /// Temporary slot number `i` of the current statement (shared with other statements).
    pub fn temp_slot(&mut self, i: usize) -> Result<u16, String> {
        let scope = self.current();
        while scope.temps.len() <= i {
            let slot = scope.new_slot("(temp)")?;
            scope.temps.push(slot);
        }
        Ok(scope.temps[i])
    }

    /// "did you mean" candidate for an undefined name, also among `extra` names.
    pub fn suggest<'a>(
        &'a self,
        name: &str,
        extra: impl IntoIterator<Item = &'a str>,
    ) -> Option<String> {
        suggest(name, self.candidates(extra))
    }

    /// A known name that looks the same as the undefined `name` but has a letter of another
    /// script (`сount` with a Cyrillic `с` for `count`), with that letter of `name`.
    pub fn lookalike<'a>(
        &'a self,
        name: &str,
        extra: impl IntoIterator<Item = &'a str>,
    ) -> Option<(String, char, crate::lookalike::Script)> {
        crate::lookalike::find(name, self.candidates(extra))
            .map(|(candidate, ch, script)| (candidate.to_owned(), ch, script))
    }

    /// Every name an undefined name could have meant, also `extra` names.
    fn candidates<'a>(&'a self, extra: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let mut candidates: Vec<&str> = extra.into_iter().collect();
        for f in &self.functions {
            candidates.extend(f.locals.keys().map(String::as_str));
        }
        candidates.extend(self.module.vars.iter().map(|v| v.name.as_str()));
        candidates.extend(self.globals.iter().map(String::as_str));
        // Hidden prelude names (`<every>`) cannot be written, so they are never suggested.
        candidates.extend(
            self.env
                .prelude_names()
                .iter()
                .map(String::as_str)
                .filter(|n| !n.starts_with('<')),
        );
        candidates.extend(self.env.host().host_names.iter().map(String::as_str));
        candidates.extend(self.env.host().sound_names.iter().map(String::as_str));
        candidates.extend(self.env.project().object_names().iter().map(String::as_str));
        candidates.extend(self.env.project().sound_names().iter().map(String::as_str));
        candidates
    }
}

/// The largest edit distance at which a candidate still counts as a typo of `name`: none
/// for names of up to two characters, one up to four, then two (about a third of the
/// length or less: `Nope` is not a typo of `type`, `size` not one of `slice`, `fly` not one
/// of `y`). A difference only in the letter case always counts.
pub(crate) fn max_suggestion_distance(name: &str) -> usize {
    match name.chars().count() {
        0..=2 => 0,
        3..=4 => 1,
        _ => 2,
    }
}

/// Picks the closest candidate within a small edit distance (deterministic on ties).
pub(crate) fn suggest<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let limit = max_suggestion_distance(name);
    let mut best: Option<(usize, &str)> = None;
    for candidate in candidates {
        if candidate == name {
            continue;
        }
        // A name that only looks different (a Cyrillic `с` for a Latin `c`) is the best match.
        let d = if crate::lookalike::difference(name, candidate).is_some() {
            0
        } else {
            edit_distance(name, candidate)
        };
        if d > limit && !same_ignoring_case(candidate, name) {
            continue;
        }
        let better = match best {
            None => true,
            Some((bd, bc)) => d < bd || (d == bd && candidate < bc),
        };
        if better {
            best = Some((d, candidate));
        }
    }
    best.map(|(_, c)| c.to_owned())
}

/// Do `a` and `b` differ only in the letter case (in any script: `кот` and `Кот`)?
pub(crate) fn same_ignoring_case(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

/// Edit distance over characters (Levenshtein plus swapped neighbors, `bonsu` → `bonus`,
/// as one edit); a case-only difference counts as one edit.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    if same_ignoring_case(a, b) {
        return 1;
    }
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    // Three rows: the one before the previous is needed for a swap.
    let mut prev2: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            cur[j] = d;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn collect(text: &str) -> (ModuleScope, Vec<String>) {
        let module = parse(SourceId(0), text).unwrap();
        let mut diags = Vec::new();
        let scope = ModuleScope::collect(&module, &HashSet::new(), &mut diags);
        (scope, diags.into_iter().map(|d| d.message).collect())
    }

    #[test]
    fn collects_top_level_names_in_order() {
        let (scope, errs) = collect(
            "a = 1\nfunc f() b = 2 end\nif a then c = 3 end\nvar d\nconst E = 1\na = 4\n\
             import \"x/enemy\"\nfrom \"y\" import p as q",
        );
        assert!(errs.is_empty());
        let names: Vec<&str> = scope.vars.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, vec!["a", "f", "c", "d", "E", "enemy", "q"]);
        assert_eq!(scope.lookup("E").unwrap().1.kind, DeclKind::Const);
        assert!(scope.lookup("b").is_none());
    }

    #[test]
    fn duplicate_declarations() {
        let (_, errs) = collect("var a = 1\nvar a = 2\nfunc f() end\nconst f = 1");
        assert_eq!(
            errs,
            vec![
                "'a' is already declared in this module",
                "'f' is already declared in this module"
            ]
        );
        // Assignment and one `var` name the same variable.
        let (scope, errs) = collect("a = 1\nvar a = 2");
        assert!(errs.is_empty());
        assert_eq!(scope.lookup("a").unwrap().1.kind, DeclKind::Var);
    }

    #[test]
    fn local_by_default_rules() {
        let env = CompileEnv::new(["print"]);
        let (scope, _) = collect("score = 0\nconst K = 1\nfunc g() end");
        let mut r = Resolver::new(scope, &env, HashSet::new());
        // Top level: names are module variables.
        assert_eq!(r.resolve_assign("score"), Ok(Binding::Module(0)));
        r.begin_function();
        assert_eq!(r.resolve_assign("score"), Ok(Binding::Module(0)));
        assert_eq!(r.resolve_assign("bonus"), Ok(Binding::Local(1)));
        assert_eq!(r.resolve_read("bonus"), Ok(Some(Binding::Local(1))));
        assert_eq!(r.resolve_read("print"), Ok(Some(Binding::Prelude(0))));
        // Assigning to a prelude name inside a function makes a local that shadows it.
        assert_eq!(r.resolve_assign("print"), Ok(Binding::Local(2)));
        assert_eq!(
            r.resolve_assign("K"),
            Err("cannot assign to constant 'K'".to_owned())
        );
        assert_eq!(
            r.resolve_assign("g"),
            Err("cannot assign to 'g': top-level functions are constant".to_owned())
        );
        assert_eq!(
            r.declare_local("bonus", false, None),
            Err("'bonus' is already declared in this function".to_owned())
        );
        // A nested function captures the outer local as an upvalue (once).
        r.begin_function();
        assert_eq!(r.resolve_read("bonus"), Ok(Some(Binding::Upvalue(0))));
        assert_eq!(r.resolve_assign("bonus"), Ok(Binding::Upvalue(0)));
        assert_eq!(r.resolve_read("nothing"), Ok(None));
        assert_eq!(r.suggest("bonsu", []).as_deref(), Some("bonus"));
        // Two levels down: the middle function captures it too.
        r.begin_function();
        assert_eq!(r.resolve_read("bonus"), Ok(Some(Binding::Upvalue(0))));
        let inner = r.end_function().unwrap();
        assert_eq!(
            inner.upvalues,
            vec![UpvalueDesc {
                is_local: false,
                index: 0
            }]
        );
        let middle = r.end_function().unwrap();
        assert_eq!(
            middle.upvalues,
            vec![UpvalueDesc {
                is_local: true,
                index: 1
            }]
        );
    }

    #[test]
    fn globals_come_after_module_names_and_before_the_prelude() {
        let env = CompileEnv::new(["print", "score"]);
        let globals: HashSet<String> = ["score", "lives", "hp"].map(String::from).into();
        let module = parse(SourceId(0), "var hp = 1\nlives = 2\nfunc f() end").unwrap();
        let mut diags = Vec::new();
        let scope = ModuleScope::collect(&module, &globals, &mut diags);
        assert!(diags.is_empty());
        // `lives = 2` assigns the global: no module variable.
        assert!(scope.lookup("lives").is_none());
        let mut r = Resolver::new(scope, &env, globals);
        // A declared module variable hides the global.
        assert_eq!(r.resolve_read("hp"), Ok(Some(Binding::Module(0))));
        assert_eq!(r.resolve_read("lives"), Ok(Some(Binding::Global)));
        // A global hides a built-in of the same name.
        assert_eq!(r.resolve_read("score"), Ok(Some(Binding::Global)));
        r.begin_function();
        assert_eq!(r.resolve_assign("lives"), Ok(Binding::Global));
        // A local hides it.
        r.declare_local("lives", false, None).unwrap();
        assert_eq!(r.resolve_read("lives"), Ok(Some(Binding::Local(1))));
        assert_eq!(r.suggest("livse", []).as_deref(), Some("lives"));
    }

    #[test]
    fn block_locals_shadow_and_restore() {
        let env = CompileEnv::new(["print"]);
        let (scope, _) = collect("i = 0");
        let mut r = Resolver::new(scope, &env, HashSet::new());
        // Top level: a `for` variable is a local of the module's code and shadows `i`.
        let (slot, prev) = r.declare_block_local("i").unwrap();
        assert_eq!(slot, 1);
        assert_eq!(r.resolve_read("i"), Ok(Some(Binding::Local(1))));
        assert_eq!(r.resolve_assign("i"), Ok(Binding::Local(1)));
        r.begin_function();
        assert_eq!(r.resolve_read("i"), Ok(Some(Binding::Upvalue(0))));
        r.end_function();
        r.end_block_local("i", prev);
        assert_eq!(r.resolve_read("i"), Ok(Some(Binding::Module(0))));
        // The ended block variable's slot is reused.
        assert_eq!(r.hidden_slot("(for)"), Ok(1));
        assert_eq!(r.temp_slot(1), Ok(3));
        assert_eq!(r.temp_slot(0), Ok(2));
        assert_eq!(r.main_scope().slot_names.len(), 4);
    }

    #[test]
    fn constants_stay_constant_through_closures() {
        let env = CompileEnv::new(Vec::<String>::new());
        let (scope, _) = collect("");
        let mut r = Resolver::new(scope, &env, HashSet::new());
        r.begin_function();
        r.declare_local("k", true, None).unwrap();
        r.begin_function();
        assert_eq!(
            r.resolve_assign("k"),
            Err("cannot assign to constant 'k'".to_owned())
        );
    }

    #[test]
    fn suggestions() {
        assert_eq!(
            suggest("spead", ["speed", "spread", "x"]).as_deref(),
            Some("speed")
        );
        assert_eq!(suggest("Speed", ["speed"]).as_deref(), Some("speed"));
        assert_eq!(suggest("xyz", ["speed"]), None);
        assert_eq!(suggest("prnt", ["print", "int"]).as_deref(), Some("print"));
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("bonsu", "bonus"), 1);
        // Too different to be a typo: no misleading guess.
        assert_eq!(suggest("Nope", ["type"]), None);
        assert_eq!(suggest("size", ["slice"]), None);
        assert_eq!(suggest("pow", ["cos"]), None);
        assert_eq!(suggest("mov", ["move"]).as_deref(), Some("move"));
        assert_eq!(suggest("lenght", ["length"]).as_deref(), Some("length"));
        assert_eq!(import_binding_name("a/b/enemy.mpl"), "enemy");
    }
}
