//! The project index (`docs/engine-api.md` §20 L1): a quick pass over every source file of a
//! project before anything is compiled. It records, per file, the classes (name, parent,
//! members), the `global` declarations, how the file's imports resolve and the names that
//! name-defining calls give in quotes (`create.Square("InLeft", ...)`, `load.audio("Jump",
//! ...)`).
//!
//! The pass parses each file with the normal parser and keeps only this summary (the syntax
//! trees are dropped). Parsing is the cheap part of compiling (no resolver, no code), it sees
//! exactly what the compiler will see (strings, comments, nesting), and it needs no second
//! grammar to maintain. Files that do not parse are left out; their errors are reported when
//! they are compiled.
//!
//! The compiler uses the index for optional `self` (members of parent classes in other files,
//! engine members of the native base), for known object and sound names, and for globals of
//! files that are not imported.

use std::collections::{HashMap, HashSet};

use crate::ast::{self, ClassMember, Expr, ExprKind, FStringPart, FieldForm, MapKey, Stmt};
use crate::ast::{StmtKind, TypeRef};
use crate::resolver::{GlobalInfo, HostInfo, NameKind, import_binding_name};
use crate::source::SourceId;

/// The path under which the core library (`Error`) is indexed.
pub(crate) const CORE_PATH: &str = "<core>";

/// Parent chains longer than this are treated as broken (they can only come from a cycle
/// across files, which fails when the classes are created).
const MAX_CHAIN: usize = 64;

/// What the project index knows about all files of a project.
#[derive(Clone, Debug, Default)]
pub struct ProjectIndex {
    files: HashMap<String, FileIndex>,
    by_source: HashMap<SourceId, String>,
    objects: HashSet<String>,
    sounds: HashSet<String>,
    groups: HashSet<String>,
}

/// The summary of one file.
#[derive(Clone, Debug, Default)]
pub struct FileIndex {
    pub(crate) source: SourceId,
    pub(crate) classes: Vec<ClassEntry>,
    pub(crate) globals: Vec<(String, GlobalInfo)>,
    /// `import "path" [as name]`: the bound name to the imported module's path.
    pub(crate) imports: HashMap<String, String>,
    /// `from "path" import name [as bound]`: the bound name to (module path, name).
    pub(crate) from_imports: HashMap<String, (String, String)>,
    pub(crate) objects: Vec<String>,
    pub(crate) sounds: Vec<String>,
    pub(crate) groups: Vec<String>,
}

/// A class as the index sees it.
#[derive(Clone, Debug)]
pub(crate) struct ClassEntry {
    pub name: String,
    /// The `extends` path as written.
    pub extends: Option<Vec<String>>,
    pub members: Vec<(String, MemberForm)>,
}

/// How a member is written in the class body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberForm {
    Field(FieldForm),
    Method,
    Constant,
}

/// What a member of a class is, for optional `self` (engine-api.md §3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemberKind {
    /// A field of a script class.
    Field,
    Method,
    Constant,
    /// A property of the engine base class.
    Property {
        settable: bool,
    },
    EngineMethod,
    EngineConstant,
}

impl MemberKind {
    /// A method (script or engine): a bare name statement calls it.
    pub fn is_method(self) -> bool {
        matches!(self, MemberKind::Method | MemberKind::EngineMethod)
    }

    pub fn is_constant(self) -> bool {
        matches!(self, MemberKind::Constant | MemberKind::EngineConstant)
    }
}

impl ProjectIndex {
    pub fn new() -> Self {
        ProjectIndex::default()
    }

    /// Adds or replaces the summary of the file `path`.
    pub(crate) fn insert(&mut self, path: &str, file: FileIndex) {
        if let Some(old) = self.files.get(path) {
            self.by_source.remove(&old.source);
        }
        self.by_source.insert(file.source, path.to_owned());
        self.files.insert(path.to_owned(), file);
    }

    /// Recomputes the project-wide name sets after files were added or replaced.
    pub(crate) fn finish(&mut self) {
        self.objects = self
            .files
            .values()
            .flat_map(|f| f.objects.iter().cloned())
            .collect();
        self.sounds = self
            .files
            .values()
            .flat_map(|f| f.sounds.iter().cloned())
            .collect();
        self.groups = self
            .files
            .values()
            .flat_map(|f| f.groups.iter().cloned())
            .collect();
    }

    /// The indexed project-relative paths (the core library is `<core>`), sorted.
    pub fn paths(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self.files.keys().map(String::as_str).collect();
        paths.sort_unstable();
        paths
    }

    pub(crate) fn file(&self, path: &str) -> Option<&FileIndex> {
        self.files.get(path)
    }

    pub(crate) fn file_for_source(&self, source: SourceId) -> Option<(&str, &FileIndex)> {
        let path = self.by_source.get(&source)?;
        Some((path.as_str(), self.files.get(path)?))
    }

    /// Every class of the project with the file that declares it, sorted.
    pub fn classes(&self) -> Vec<(&str, &str)> {
        let mut out: Vec<(&str, &str)> = self
            .files
            .iter()
            .filter(|(path, _)| path.as_str() != CORE_PATH)
            .flat_map(|(path, f)| f.classes.iter().map(|c| (c.name.as_str(), path.as_str())))
            .collect();
        out.sort_unstable();
        out
    }

    /// Object names given in quotes to name-defining calls anywhere in the project.
    pub fn object_names(&self) -> &HashSet<String> {
        &self.objects
    }

    /// Sound names given in quotes to name-defining calls anywhere in the project.
    pub fn sound_names(&self) -> &HashSet<String> {
        &self.sounds
    }

    /// Group names given in quotes to name-defining calls anywhere in the project
    /// (`create.Group("Menu", ...)`, `docs/m16.md` §6.5).
    pub fn group_names(&self) -> &HashSet<String> {
        &self.groups
    }

    /// The `global` declarations of every indexed file except those `skip` names.
    pub(crate) fn globals_except<'a>(
        &'a self,
        skip: &'a dyn Fn(&str) -> bool,
    ) -> impl Iterator<Item = &'a (String, GlobalInfo)> + 'a {
        let mut paths: Vec<&String> = self.files.keys().filter(|p| !skip(p)).collect();
        // Deterministic order for messages that name "the other declaration".
        paths.sort();
        paths.into_iter().flat_map(|p| self.files[p].globals.iter())
    }
}

impl FileIndex {
    /// Summarizes a parsed file. `resolve` maps an import path as written to the imported
    /// module's path (`None`: it cannot be resolved).
    pub(crate) fn build(
        module: &ast::Module,
        host: &HostInfo,
        resolve: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Self {
        let mut file = FileIndex {
            source: module.source,
            globals: GlobalInfo::collect(module),
            ..FileIndex::default()
        };
        for stmt in &module.body {
            match &stmt.kind {
                StmtKind::Class(class) => file.classes.push(ClassEntry::from_decl(class)),
                StmtKind::Import {
                    path,
                    path_span: _,
                    alias,
                } => {
                    let name = alias
                        .as_ref()
                        .map_or_else(|| import_binding_name(path), |a| a.name.clone());
                    if let Some(found) = resolve(path) {
                        file.imports.insert(name, found);
                    }
                }
                StmtKind::FromImport { path, names, .. } => {
                    if let Some(found) = resolve(path) {
                        for (name, alias) in names {
                            let bound = alias.as_ref().unwrap_or(name);
                            file.from_imports
                                .insert(bound.name.clone(), (found.clone(), name.name.clone()));
                        }
                    }
                }
                _ => {}
            }
        }
        if !host.name_defining_calls.is_empty() {
            collect_defined_names(module, host, &mut file);
        }
        file
    }
}

impl ClassEntry {
    pub(crate) fn from_decl(class: &ast::ClassDecl) -> Self {
        let members = class
            .members
            .iter()
            .filter_map(|m| match m {
                ClassMember::Field { name, form, .. } => {
                    Some((name.name.clone(), MemberForm::Field(*form)))
                }
                ClassMember::Method { name, .. } => Some((name.name.clone(), MemberForm::Method)),
                ClassMember::Const { name, .. } => Some((name.name.clone(), MemberForm::Constant)),
                ClassMember::Handler(_) | ClassMember::Every(_) => None,
            })
            .collect();
        ClassEntry {
            name: class.name.name.clone(),
            extends: class.extends.as_ref().map(type_path),
            members,
        }
    }
}

fn type_path(ty: &TypeRef) -> Vec<String> {
    ty.path.iter().map(|i| i.name.clone()).collect()
}

/// The members a class declares itself, in body order, given the members it inherits:
/// `(name, kind, sets a property)`. A `name = value` line sets the property when `name` is
/// inherited; `self.name = value` also when `name` is one of the class's own members;
/// otherwise both declare a field (engine-api.md §3.2).
pub(crate) fn own_members(
    entry: &ClassEntry,
    inherited: &HashMap<String, MemberKind>,
) -> Vec<(String, MemberKind, bool)> {
    let mut out: Vec<(String, MemberKind, bool)> = Vec::with_capacity(entry.members.len());
    let mut own: HashMap<&str, MemberKind> = HashMap::new();
    for (name, form) in &entry.members {
        // A part line (`texture.flipX = v`) sets a part of the property before the dot; it
        // never declares a member. It is a line when that property is inherited (or, for
        // `self.a.b`, any member); otherwise the compiler reports it.
        if let Some((head, _)) = name.split_once('.') {
            let kind = match form {
                MemberForm::Field(FieldForm::Assign) => inherited.get(head),
                MemberForm::Field(FieldForm::SelfAssign) => {
                    inherited.get(head).or_else(|| own.get(head))
                }
                _ => None,
            };
            // The part's member is settable even when the property itself is read-only
            // (`body.shape` of `body`); the native part says no at run time otherwise.
            let line = kind.is_some();
            let kind = if line {
                MemberKind::Property { settable: true }
            } else {
                MemberKind::Field
            };
            out.push((name.clone(), kind, line));
            continue;
        }
        let item = match form {
            MemberForm::Field(FieldForm::Var) => (MemberKind::Field, false),
            MemberForm::Field(FieldForm::Assign) => match inherited.get(name) {
                Some(&kind) => (kind, true),
                None => (MemberKind::Field, false),
            },
            // Decided below, when every own member is known.
            MemberForm::Field(FieldForm::SelfAssign) => (MemberKind::Field, false),
            MemberForm::Method => (MemberKind::Method, false),
            MemberForm::Constant => (MemberKind::Constant, false),
        };
        if *form != MemberForm::Field(FieldForm::SelfAssign) && !item.1 {
            own.entry(name).or_insert(item.0);
        }
        out.push((name.clone(), item.0, item.1));
    }
    for ((name, form), item) in entry.members.iter().zip(out.iter_mut()) {
        if *form == MemberForm::Field(FieldForm::SelfAssign) {
            if let Some(&kind) = inherited.get(name).or_else(|| own.get(name.as_str())) {
                *item = (name.clone(), kind, true);
            }
        }
    }
    out
}

/// Finds the members of classes across the files of the index. `current` is the file being
/// compiled (it may not be in the index yet, for a compile without a VM).
pub(crate) struct ClassResolver<'a> {
    pub index: Option<&'a ProjectIndex>,
    pub current: &'a FileIndex,
    pub current_path: Option<&'a str>,
    pub host: &'a HostInfo,
}

/// The parent of a class, as found by `extends`.
enum Parent<'a, 'p> {
    Script(&'a FileIndex, &'a ClassEntry),
    Native(&'p str),
    None,
}

impl<'a> ClassResolver<'a> {
    fn file(&self, path: &str) -> Option<&'a FileIndex> {
        if self.current_path == Some(path) {
            return Some(self.current);
        }
        self.index?.file(path)
    }

    /// The members that class `entry` of the current file inherits: those of its parents
    /// (script classes in any file, engine classes, and the host's default base for a class
    /// without `extends`).
    pub fn inherited(&self, entry: &ClassEntry) -> HashMap<String, MemberKind> {
        let mut out = HashMap::new();
        let mut seen = HashSet::new();
        self.parent_members(self.current, entry, true, &mut out, &mut seen);
        out
    }

    /// Adds every member of `entry`'s parents to `out` (members of nearer classes win).
    fn parent_members(
        &self,
        file: &'a FileIndex,
        entry: &ClassEntry,
        default_base: bool,
        out: &mut HashMap<String, MemberKind>,
        seen: &mut HashSet<(SourceId, String)>,
    ) {
        if seen.len() > MAX_CHAIN || !seen.insert((file.source, entry.name.clone())) {
            return;
        }
        let Some(path) = &entry.extends else {
            if default_base {
                if let Some(base) = &self.host.default_base {
                    self.native_members(base, out);
                }
            }
            return;
        };
        let parent = match self.parent_class(file, path) {
            Parent::Script(f, c) => Some((f, c)),
            Parent::Native(name) => {
                self.native_members(name, out);
                None
            }
            Parent::None => None,
        };
        if let Some((pfile, pentry)) = parent {
            let mut inherited = HashMap::new();
            // The core library is compiled without a host: its classes have no default base.
            let default = pfile.source != self.core_source();
            self.parent_members(pfile, pentry, default, &mut inherited, seen);
            let own = own_members(pentry, &inherited);
            for (name, kind) in inherited {
                out.entry(name).or_insert(kind);
            }
            for (name, kind, _) in own {
                out.insert(name, kind);
            }
        }
    }

    /// The parent class named by the `extends` path `path` of a class of `file`.
    fn parent_class<'p>(&self, file: &'a FileIndex, path: &'p [String]) -> Parent<'a, 'p> {
        let script = |found: Option<(&'a FileIndex, &'a ClassEntry)>| match found {
            Some((f, c)) => Parent::Script(f, c),
            None => Parent::None,
        };
        match path {
            [name] => {
                if let Some(c) = file.classes.iter().find(|c| &c.name == name) {
                    Parent::Script(file, c)
                } else if let Some((p, n)) = file.from_imports.get(name) {
                    script(self.file(p).and_then(|f| Some((f, f.class(n)?))))
                } else if file.imports.contains_key(name) {
                    Parent::None
                } else if self
                    .host
                    .native_classes
                    .get(name)
                    .is_some_and(|c| !c.module)
                {
                    Parent::Native(name)
                } else {
                    script(self.file(CORE_PATH).and_then(|f| Some((f, f.class(name)?))))
                }
            }
            [module, name] => script(
                file.imports
                    .get(module)
                    .and_then(|p| self.file(p))
                    .and_then(|f| Some((f, f.class(name)?))),
            ),
            _ => Parent::None,
        }
    }

    /// For each method visible in class `entry` of the current file (own or inherited from
    /// script classes), the class that declares it (the nearest one).
    pub fn method_owners(&self, entry: &ClassEntry) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let mut seen = HashSet::new();
        let mut current = Some((self.current, entry));
        while let Some((file, class)) = current {
            if seen.len() > MAX_CHAIN || !seen.insert((file.source, class.name.clone())) {
                break;
            }
            for (name, form) in &class.members {
                if *form == MemberForm::Method {
                    out.entry(name.clone())
                        .or_insert_with(|| class.name.clone());
                }
            }
            current = match &class.extends {
                Some(path) => match self.parent_class(file, path) {
                    Parent::Script(f, c) => Some((f, c)),
                    _ => None,
                },
                None => None,
            };
        }
        out
    }

    fn core_source(&self) -> SourceId {
        self.index
            .and_then(|i| i.file(CORE_PATH))
            .map_or(SourceId(u32::MAX), |f| f.source)
    }

    fn native_members(&self, class: &str, out: &mut HashMap<String, MemberKind>) {
        let Some(info) = self.host.native_classes.get(class).filter(|c| !c.module) else {
            return;
        };
        for (name, settable) in &info.properties {
            out.entry(name.clone()).or_insert(MemberKind::Property {
                settable: *settable,
            });
        }
        for name in &info.methods {
            out.entry(name.clone()).or_insert(MemberKind::EngineMethod);
        }
        for name in &info.constants {
            out.entry(name.clone())
                .or_insert(MemberKind::EngineConstant);
        }
    }

    /// True if the name bound by `from "m" import X` in the current file is a class.
    pub fn imported_class(&self, bound: &str) -> bool {
        self.current
            .from_imports
            .get(bound)
            .and_then(|(p, n)| self.file(p)?.class(n))
            .is_some()
    }
}

impl FileIndex {
    fn class(&self, name: &str) -> Option<&ClassEntry> {
        self.classes.iter().find(|c| c.name == name)
    }
}

/// One step of the walk over a file.
enum Item<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    Func(&'a ast::Function),
}

/// Collects the names given in quotes to the host's name-defining calls anywhere in the file
/// (also inside functions and classes). The walk uses its own stack, so long expression
/// chains cannot overflow the thread stack.
fn collect_defined_names(module: &ast::Module, host: &HostInfo, file: &mut FileIndex) {
    let mut stack: Vec<Item> = module.body.iter().rev().map(Item::Stmt).collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Stmt(stmt) => push_stmt_children(stmt, &mut stack),
            Item::Func(func) => {
                stack.extend(func.body.iter().rev().map(Item::Stmt));
                stack.extend(
                    func.params
                        .iter()
                        .filter_map(|p| p.default.as_ref())
                        .map(Item::Expr),
                );
            }
            Item::Expr(expr) => {
                if let ExprKind::Call { callee, args, .. } = &expr.kind {
                    record_defined_name(callee, args, host, file);
                }
                push_expr_children(expr, &mut stack);
            }
        }
    }
}

fn record_defined_name(callee: &Expr, args: &[Expr], host: &HostInfo, file: &mut FileIndex) {
    let Some(path) = callee_path(callee) else {
        return;
    };
    for call in &host.name_defining_calls {
        let matches = call.path.len() == path.len()
            && call
                .path
                .iter()
                .zip(&path)
                .all(|(want, got)| want == "*" || want == got);
        if !matches {
            continue;
        }
        if let Some(ExprKind::Str(name)) = args.get(usize::from(call.arg)).map(|a| &a.kind) {
            let list = match call.kind {
                NameKind::Object => &mut file.objects,
                NameKind::Sound => &mut file.sounds,
                NameKind::Group => &mut file.groups,
            };
            if !list.contains(name) {
                list.push(name.clone());
            }
        }
    }
}

/// `create.class.Player` → `["create", "class", "Player"]`.
pub(crate) fn callee_path(expr: &Expr) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut current = expr;
    loop {
        match &current.kind {
            ExprKind::Field { object, name } => {
                parts.push(name.name.as_str());
                current = object;
            }
            ExprKind::Name(name) => {
                parts.push(name.as_str());
                break;
            }
            _ => return None,
        }
    }
    parts.reverse();
    Some(parts)
}

fn push_stmt_children<'a>(stmt: &'a Stmt, stack: &mut Vec<Item<'a>>) {
    let block = |stack: &mut Vec<Item<'a>>, body: &'a [Stmt]| {
        stack.extend(body.iter().rev().map(Item::Stmt));
    };
    match &stmt.kind {
        StmtKind::Expr(e) | StmtKind::Throw(e) => stack.push(Item::Expr(e)),
        StmtKind::Return(e) => stack.extend(e.as_ref().map(Item::Expr)),
        StmtKind::Assign { targets, values } => {
            stack.extend(targets.iter().chain(values).map(Item::Expr));
        }
        StmtKind::CompoundAssign { target, value, .. } => {
            stack.push(Item::Expr(target));
            stack.push(Item::Expr(value));
        }
        StmtKind::Var { value, .. } | StmtKind::Global { value, .. } => {
            stack.extend(value.as_ref().map(Item::Expr));
        }
        StmtKind::Const { value, .. } => stack.push(Item::Expr(value)),
        StmtKind::Func { func, .. } => stack.push(Item::Func(func)),
        StmtKind::Handler(h) => stack.push(Item::Func(&h.func)),
        StmtKind::Tween { object, values, .. } => {
            stack.push(Item::Expr(object));
            stack.extend(values.iter().map(Item::Expr));
        }
        StmtKind::Class(class) => {
            for member in &class.members {
                match member {
                    ClassMember::Field { value, .. } => {
                        stack.extend(value.as_ref().map(Item::Expr));
                    }
                    ClassMember::Const { value, .. } => stack.push(Item::Expr(value)),
                    ClassMember::Method { func, .. } => stack.push(Item::Func(func)),
                    ClassMember::Handler(h) => stack.push(Item::Func(&h.func)),
                    ClassMember::Every(e) => {
                        stack.push(Item::Expr(&e.interval));
                        stack.push(Item::Func(&e.body));
                    }
                }
            }
        }
        StmtKind::If {
            branches,
            else_body,
        } => {
            for (cond, body) in branches {
                stack.push(Item::Expr(cond));
                block(stack, body);
            }
            if let Some(body) = else_body {
                block(stack, body);
            }
        }
        StmtKind::While { cond, body } => {
            stack.push(Item::Expr(cond));
            block(stack, body);
        }
        StmtKind::For { iterable, body, .. } => {
            stack.push(Item::Expr(iterable));
            block(stack, body);
        }
        StmtKind::Try {
            body,
            catch,
            finally,
        } => {
            block(stack, body);
            if let Some(c) = catch {
                block(stack, &c.body);
            }
            if let Some(f) = finally {
                block(stack, f);
            }
        }
        StmtKind::Every(e) => {
            stack.push(Item::Expr(&e.interval));
            stack.push(Item::Func(&e.body));
        }
        StmtKind::Import { .. }
        | StmtKind::FromImport { .. }
        | StmtKind::Break
        | StmtKind::Continue => {}
    }
}

fn push_expr_children<'a>(expr: &'a Expr, stack: &mut Vec<Item<'a>>) {
    match &expr.kind {
        ExprKind::Unary { operand, .. } => stack.push(Item::Expr(operand)),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
            stack.push(Item::Expr(lhs));
            stack.push(Item::Expr(rhs));
        }
        ExprKind::Is { value, .. } => stack.push(Item::Expr(value)),
        ExprKind::In {
            value, container, ..
        } => {
            stack.push(Item::Expr(value));
            stack.push(Item::Expr(container));
        }
        ExprKind::Call { callee, args, .. } => {
            stack.push(Item::Expr(callee));
            stack.extend(args.iter().map(Item::Expr));
        }
        ExprKind::Field { object, .. } => stack.push(Item::Expr(object)),
        ExprKind::Index { object, index } => {
            stack.push(Item::Expr(object));
            stack.push(Item::Expr(index));
        }
        ExprKind::List(items) => stack.extend(items.iter().map(Item::Expr)),
        ExprKind::Map(entries) => {
            for entry in entries {
                if let MapKey::Expr(k) = &entry.key {
                    stack.push(Item::Expr(k));
                }
                stack.push(Item::Expr(&entry.value));
            }
        }
        ExprKind::FString(parts) => {
            for part in parts {
                if let FStringPart::Expr(e) = part {
                    stack.push(Item::Expr(e));
                }
            }
        }
        ExprKind::Func(func) => stack.push(Item::Func(func)),
        ExprKind::Nil
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Name(_)
        | ExprKind::SelfRef
        | ExprKind::Super(_)
        | ExprKind::Global(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;
    use crate::resolver::NameDefiningCall;

    fn host() -> HostInfo {
        let mut host = HostInfo::default();
        for (path, kind) in [
            (vec!["create", "Square"], NameKind::Object),
            (vec!["create", "class", "*"], NameKind::Object),
            (vec!["load", "audio"], NameKind::Sound),
            (vec!["create", "Group"], NameKind::Group),
        ] {
            host.name_defining_calls.push(NameDefiningCall {
                path: path.into_iter().map(String::from).collect(),
                arg: 0,
                kind,
            });
        }
        host
    }

    fn index(text: &str, host: &HostInfo) -> FileIndex {
        let module = parse(SourceId(0), text).unwrap();
        FileIndex::build(&module, host, &mut |p| Some(format!("{p}.murka")))
    }

    #[test]
    fn collects_names_from_name_defining_calls_everywhere() {
        let host = host();
        let file = index(
            "create.Square(\"A\", 1, 2)\nfunc f()\n  if x then create.class.Player(\"P\") end\nend\n\
             class C\n  func m() load.audio(\"Jump\", \"j.wav\") end\nend\n\
             create.Square(f\"B{1}\")\ncreate.Circle(\"NotDefining\")\nx = [create.Square(\"A\")]\n\
             create.Group(\"Menu\", A)",
            &host,
        );
        assert_eq!(file.objects, vec!["A", "P"]);
        assert_eq!(file.sounds, vec!["Jump"]);
        assert_eq!(file.groups, vec!["Menu"]);
        // Without name-defining calls nothing is collected.
        let file = index("create.Square(\"A\")", &HostInfo::default());
        assert!(file.objects.is_empty());
    }

    #[test]
    fn long_chains_are_walked_without_recursion() {
        let text = format!("x = {}1\ncreate.Square(\"Deep\")", "1 + ".repeat(100_000));
        let file = index(&text, &host());
        assert_eq!(file.objects, vec!["Deep"]);
    }

    #[test]
    fn classes_imports_and_globals() {
        let file = index(
            "import \"enemy\"\nfrom \"lib/a\" import Base as B\nglobal score = 0\n\
             class P extends B\n  var hp = 1\n  speed = 2\n  self.x = 3\n  const K = 1\n  \
             func f() end\nend",
            &HostInfo::default(),
        );
        assert_eq!(file.imports["enemy"], "enemy.murka");
        assert_eq!(
            file.from_imports["B"],
            ("lib/a.murka".into(), "Base".into())
        );
        assert_eq!(file.globals[0].0, "score");
        let class = &file.classes[0];
        assert_eq!(class.extends.as_deref(), Some(&["B".to_owned()][..]));
        assert_eq!(class.members.len(), 5);
    }

    #[test]
    fn own_members_decide_between_fields_and_property_lines() {
        let module = parse(
            SourceId(0),
            "class P\n  var x = 1\n  hp = 2\n  self.hp = 3\n  self.y = 4\n  self.speed = 5\n  \
             func jump() end\nend",
        )
        .unwrap();
        let StmtKind::Class(class) = &module.body[0].kind else {
            panic!()
        };
        let entry = ClassEntry::from_decl(class);
        let inherited: HashMap<String, MemberKind> = [
            ("x".to_owned(), MemberKind::Property { settable: true }),
            ("speed".to_owned(), MemberKind::Field),
        ]
        .into();
        let own = own_members(&entry, &inherited);
        let got: Vec<(&str, bool)> = own.iter().map(|(n, _, p)| (n.as_str(), *p)).collect();
        assert_eq!(
            got,
            vec![
                ("x", false),
                ("hp", false),
                ("hp", true),
                ("y", false),
                ("speed", true),
                ("jump", false)
            ]
        );
    }
}
