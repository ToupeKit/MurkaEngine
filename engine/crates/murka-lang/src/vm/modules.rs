//! Modules and imports (`docs/murkapl.md` §13): resolving import paths, compiling a module
//! together with everything it imports before any of it runs, running each module's
//! top-level code once, and reading what a module exports.
//!
//! Module identity is the canonical project-relative path with its extension
//! (`scripts/enemy.murka`). The [`crate::SourceLoader`] maps such paths to files.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use super::{Raise, RuntimeError, Vm};
use crate::ast::StmtKind;
use crate::bytecode::ModuleProto;
use crate::compiler::compile;
use crate::diagnostic::{Diagnostic, MurkaError, ScriptError};
use crate::heap::{Closure, ModuleObj, ModuleState, Object};
use crate::parser::parse;
use crate::resolver::check_path_syntax;
use crate::source::{SourceId, Span};
use crate::value::{GcRef, Value};

/// A compiled module, or the compile errors of its file.
type CompileResult = Result<Rc<ModuleProto>, Vec<Diagnostic>>;

/// The two source extensions (§1). Both are always accepted.
const EXTENSIONS: [&str; 2] = [".murka", ".mpl"];

/// Removes `.` segments and applies `..` segments. `None` if the path leaves the project
/// folder or names the folder itself.
pub(crate) fn normalize_path(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// True if the last segment of `path` ends with `.murka` or `.mpl` (after at least one other
/// character).
fn has_extension(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or(path);
    EXTENSIONS
        .iter()
        .any(|ext| last.len() > ext.len() && last.ends_with(ext))
}

/// Picks the file for `base` (a normalized path): `base` itself if it has an extension,
/// otherwise `base.murka` or `base.mpl` (both existing is an error). `Ok(None)` if nothing
/// exists; `tried` collects the paths looked at.
fn find_file(
    spec: &str,
    base: &str,
    exists: &mut dyn FnMut(&str) -> bool,
    tried: &mut Vec<String>,
) -> Result<Option<String>, String> {
    if has_extension(base) {
        if exists(base) {
            return Ok(Some(base.to_owned()));
        }
        tried.push(base.to_owned());
        return Ok(None);
    }
    let [murka, mpl] = EXTENSIONS.map(|ext| format!("{base}{ext}"));
    match (exists(&murka), exists(&mpl)) {
        (true, true) => Err(format!(
            "import \"{spec}\" is ambiguous: both '{murka}' and '{mpl}' exist (write the \
             extension)"
        )),
        (true, false) => Ok(Some(murka)),
        (false, true) => Ok(Some(mpl)),
        (false, false) => {
            tried.push(murka);
            tried.push(mpl);
            Ok(None)
        }
    }
}

/// Resolves `import "spec"` in the module `importer` (§13.2): relative to the importer's
/// folder first, then relative to the project root (a path starting with `./` or `../` is
/// only relative to the importer). Returns the imported module's identity.
pub(crate) fn resolve_import(
    importer: &str,
    spec: &str,
    exists: &mut dyn FnMut(&str) -> bool,
) -> Result<String, String> {
    check_path_syntax(spec)?;
    let only_relative =
        spec == "." || spec == ".." || spec.starts_with("./") || spec.starts_with("../");
    let dir = importer.rsplit_once('/').map_or("", |(dir, _)| dir);
    let relative = if dir.is_empty() {
        spec.to_owned()
    } else {
        format!("{dir}/{spec}")
    };
    let mut bases: Vec<String> = Vec::new();
    let mut escapes = false;
    let candidates = [Some(relative), (!only_relative).then(|| spec.to_owned())];
    for candidate in candidates.into_iter().flatten() {
        match normalize_path(&candidate) {
            Some(base) if !bases.contains(&base) => bases.push(base),
            Some(_) => {}
            None => escapes = true,
        }
    }
    let mut tried = Vec::new();
    for base in &bases {
        if let Some(found) = find_file(spec, base, exists, &mut tried)? {
            return Ok(found);
        }
    }
    if tried.is_empty() && escapes {
        return Err(format!("import \"{spec}\" leaves the project folder"));
    }
    let tried: Vec<String> = tried.iter().map(|t| format!("'{t}'")).collect();
    Err(format!(
        "cannot find module \"{spec}\" (looked for {})",
        tried.join(", ")
    ))
}

impl<H> Vm<H> {
    /// The identity of the module the host asks for: the path normalized and, without an
    /// extension, completed with the one that exists.
    pub(super) fn entry_path(&mut self, path: &str) -> Result<String, MurkaError> {
        let load_error = |message: String| MurkaError::Load {
            path: path.to_owned(),
            message,
        };
        check_path_syntax(path).map_err(load_error)?;
        let normalized = normalize_path(path)
            .ok_or_else(|| load_error("the path leaves the project folder".to_owned()))?;
        if has_extension(&normalized) {
            return Ok(normalized);
        }
        let Some(loader) = self.loader.as_mut() else {
            return Err(load_error("no source loader is configured".to_owned()));
        };
        let mut tried = Vec::new();
        let found = find_file(path, &normalized, &mut |p| loader.exists(p), &mut tried)
            .map_err(load_error)?;
        found.ok_or_else(|| load_error("file not found".to_owned()))
    }

    /// Reads a module source through the loader, with the size limit (§25).
    fn read_source(&mut self, path: &str) -> Result<String, String> {
        let Some(loader) = self.loader.as_mut() else {
            return Err("no source loader is configured".to_owned());
        };
        let text = loader.load(path)?;
        if text.len() > self.config.max_source_bytes {
            return Err(format!(
                "source file is too large ({} bytes; the limit is {})",
                text.len(),
                self.config.max_source_bytes
            ));
        }
        Ok(text)
    }

    /// Parses and compiles one module and resolves its imports. Also returns the modules it
    /// imports (with the import's location), found even when the module itself has errors,
    /// so their errors are reported too. Warnings of a successful compile are kept for
    /// [`Vm::take_warnings`].
    fn compile_module(
        &mut self,
        path: &str,
        display: String,
        text: &str,
    ) -> (CompileResult, Vec<(String, SourceId, Span)>) {
        let source = self.sources.add(display, text);
        let ast = match parse(source, text) {
            Ok(ast) => ast,
            Err(diagnostics) => return (Err(diagnostics), Vec::new()),
        };
        // Imports are resolved from the syntax tree, so a missing module is reported together
        // with the other compile errors of the file.
        let mut resolved: HashMap<String, String> = HashMap::new();
        let mut imported = Vec::new();
        let mut errors = Vec::new();
        for stmt in &ast.body {
            let (StmtKind::Import {
                path: spec,
                path_span,
                ..
            }
            | StmtKind::FromImport {
                path: spec,
                path_span,
                ..
            }) = &stmt.kind
            else {
                continue;
            };
            // A malformed path is reported by the compiler.
            if resolved.contains_key(spec) || check_path_syntax(spec).is_err() {
                continue;
            }
            match self.resolve(path, spec) {
                Ok(found) => {
                    imported.push((found.clone(), source, *path_span));
                    resolved.insert(spec.clone(), found);
                }
                Err(message) => errors.push(Diagnostic::error(source, *path_span, message)),
            }
        }
        let mut proto = match compile(&ast, &self.compile_env()) {
            Ok(proto) if errors.is_empty() => proto,
            Ok(_) => return (Err(errors), imported),
            Err(mut diagnostics) => {
                diagnostics.extend(errors);
                diagnostics.sort_by_key(|d| (d.loc.line, d.loc.col));
                return (Err(diagnostics), imported);
            }
        };
        for import in &mut proto.imports {
            import.resolved = resolved.get(&import.path).cloned().unwrap_or_default();
        }
        self.warnings.extend(proto.warnings.iter().cloned());
        (Ok(Rc::new(proto)), imported)
    }

    fn resolve(&mut self, importer: &str, spec: &str) -> Result<String, String> {
        let Some(loader) = self.loader.as_mut() else {
            return Err(format!(
                "cannot import \"{spec}\": no source loader is configured"
            ));
        };
        resolve_import(importer, spec, &mut |p| loader.exists(p))
    }

    /// Compiles the module `entry` (from `text`, or read through the loader) and every
    /// module it imports, directly or not, that is not compiled yet. Nothing runs. The
    /// compile errors of all those modules are returned together, so a project with an
    /// error anywhere does not start half-way.
    pub(super) fn compile_graph(
        &mut self,
        entry: &str,
        display: Option<String>,
        text: Option<&str>,
    ) -> Result<(), MurkaError> {
        let mut queue: VecDeque<(String, Option<(SourceId, Span)>)> =
            VecDeque::from([(entry.to_owned(), None)]);
        let mut seen: HashSet<String> = HashSet::new();
        let mut errors: Vec<Diagnostic> = Vec::new();
        let mut entry_source = text.map(|t| (display.unwrap_or_else(|| entry.to_owned()), t));
        while let Some((path, importer)) = queue.pop_front() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let given = if importer.is_none() {
                entry_source.take()
            } else {
                None
            };
            let cached = self.compiled.get(&path).cloned();
            let imported = match (given, cached) {
                (None, Some(proto)) => proto
                    .imports
                    .iter()
                    .map(|i| (i.resolved.clone(), proto.source, i.span))
                    .collect(),
                (given, _) => {
                    let (display, text) = match given {
                        Some((display, text)) => (display, text.to_owned()),
                        None => match self.read_source(&path) {
                            Ok(text) => {
                                let display = self
                                    .loader
                                    .as_ref()
                                    .map_or_else(|| path.clone(), |l| l.display_name(&path));
                                (display, text)
                            }
                            Err(message) => match importer {
                                None => return Err(MurkaError::Load { path, message }),
                                Some((source, span)) => {
                                    errors.push(Diagnostic::error(
                                        source,
                                        span,
                                        format!("cannot read module '{path}': {message}"),
                                    ));
                                    continue;
                                }
                            },
                        },
                    };
                    let (result, imported) = self.compile_module(&path, display, &text);
                    match result {
                        Ok(proto) => {
                            self.compiled.insert(path.clone(), proto);
                        }
                        Err(mut diagnostics) => {
                            if let (Some((source, span)), Some(first)) =
                                (importer, diagnostics.first_mut())
                            {
                                first
                                    .notes
                                    .push((span.loc(source), format!("'{path}' is imported here")));
                            }
                            errors.extend(diagnostics);
                        }
                    }
                    imported
                }
            };
            for (module, source, span) in imported {
                queue.push_back((module, Some((source, span))));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(MurkaError::Compile(errors))
        }
    }

    /// A module object for `proto`, loading, with its constants materialized (strings
    /// interned).
    pub(super) fn new_module_obj(&mut self, path: &str, proto: Rc<ModuleProto>) -> GcRef {
        let constants = proto
            .constants
            .iter()
            .map(|c| match c {
                crate::bytecode::Constant::Int(i) => Value::Int(*i),
                crate::bytecode::Constant::Float(f) => Value::Float(*f),
                crate::bytecode::Constant::Str(s) => Value::Obj(self.heap.intern(s)),
            })
            .collect();
        let count = proto.module_vars.len();
        self.heap.alloc(Object::Module(ModuleObj {
            path: path.to_owned(),
            vars: vec![Value::Nil; count],
            defined: vec![false; count],
            state: ModuleState::Loading,
            proto,
            constants,
        }))
    }

    /// Runs the top-level code of the compiled module `path` as a new module object, which
    /// is registered (and so visible to cyclic imports) before its code runs. A module
    /// whose top-level code fails is marked failed and forgotten.
    pub(super) fn start_module(&mut self, host: &mut H, path: &str) -> Result<GcRef, ScriptError> {
        let Some(proto) = self.compiled.get(path).cloned() else {
            return Err(ScriptError {
                error_value: Value::Nil,
                message: format!("internal error: module '{path}' was not compiled"),
                trace: Vec::new(),
                catchable: true,
            });
        };
        let module = self.new_module_obj(path, proto.clone());
        self.modules.insert(path.to_owned(), module);
        self.loading.push(module);
        let main = self.heap.alloc(Object::Closure(Closure {
            proto: proto.main.clone(),
            module,
            upvalues: Box::new([]),
        }));
        let result = self.call(host, Value::Obj(main), &[]);
        self.loading.pop();
        let state = if result.is_ok() {
            ModuleState::Loaded
        } else {
            if self.modules.get(path) == Some(&module) {
                self.modules.remove(path);
            }
            ModuleState::Failed
        };
        if let Some(m) = self.heap.module_mut(module) {
            m.state = state;
        }
        result.map(|_| module)
    }

    /// `Import(i)`: pushes the module of import `i` of the running module, loading it first.
    #[inline(never)]
    pub(super) fn import(&mut self, host: &mut H, module: GcRef, i: u32) -> Result<(), Raise> {
        let path = self
            .heap
            .module(module)
            .and_then(|m| m.proto.imports.get(i as usize))
            .map(|import| import.resolved.clone())
            .ok_or_else(|| "internal error: bad import".to_owned())?;
        let target = match self.modules.get(&path) {
            Some(&m) => m,
            // An error keeps its `Error` object and trace, which runs through the importing
            // modules' top-level code: the import chain.
            None => self.start_module(host, &path).map_err(RuntimeError::from)?,
        };
        self.push(Value::Obj(target));
        Ok(())
    }

    /// `ImportName(k)`: pushes the export named by constant `k` of the module on top.
    #[inline(never)]
    pub(super) fn import_name(&mut self, module: GcRef, k: u32) -> Result<(), String> {
        let name = self.constant(module, k)?;
        let target = self
            .peek()
            .as_obj()
            .filter(|&r| self.heap.module(r).is_some())
            .ok_or_else(|| "internal error: no module to import from".to_owned())?;
        let v = self.module_export(target, name)?;
        self.push(v);
        Ok(())
    }

    /// `module.name` from outside the module (§13.3, §13.4): an exported name (not starting
    /// with `_`). While the module is still loading (an import cycle), a name whose
    /// declaration has not run yet is an error that names the cycle.
    pub(super) fn module_export(&self, module: GcRef, name: Value) -> Result<Value, String> {
        let m = self
            .heap
            .module(module)
            .ok_or_else(|| "internal error: not a module".to_owned())?;
        let text = self.as_str(name).unwrap_or("?");
        if m.state == ModuleState::Failed {
            return Err(format!(
                "module '{}' failed to load (its top-level code raised an error)",
                m.path
            ));
        }
        let Some(&i) = m.proto.var_index.get(text) else {
            let candidates = m
                .proto
                .module_vars
                .iter()
                .filter(|n| !n.starts_with('_'))
                .map(String::as_str);
            let hint = crate::resolver::suggest(text, candidates)
                .map(|s| format!(" (did you mean '{s}'?)"))
                .unwrap_or_default();
            return Err(format!("module '{}' has no member '{text}'{hint}", m.path));
        };
        if text.starts_with('_') {
            return Err(format!("'{text}' is private to module '{}'", m.path));
        }
        let i = i as usize;
        if m.state == ModuleState::Loading && !m.defined.get(i).copied().unwrap_or(false) {
            return Err(format!(
                "'{text}' is not defined yet: module '{}' is still loading (import cycle: {})",
                m.path,
                self.import_cycle(module)
            ));
        }
        Ok(m.vars.get(i).copied().unwrap_or(Value::Nil))
    }

    /// `a.murka -> b.murka -> a.murka`: the modules loading since `module` started, back to it.
    fn import_cycle(&self, module: GcRef) -> String {
        let path = |r: GcRef| self.heap.module(r).map_or("?", |m| m.path.as_str());
        let start = self.loading.iter().position(|&m| m == module);
        let mut chain: Vec<&str> = match start {
            Some(s) => self.loading[s..].iter().map(|&m| path(m)).collect(),
            None => Vec::new(),
        };
        chain.push(path(module));
        chain.join(" -> ")
    }

    /// The error for `module.name = value` (§13.3).
    pub(super) fn module_assign_error(&self, module: GcRef, name: &str) -> String {
        let path = self.heap.module(module).map_or("?", |m| m.path.as_str());
        format!("cannot assign to '{name}' of module '{path}': modules are read-only")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(importer: &str, spec: &str, files: &[&str]) -> Result<String, String> {
        resolve_import(importer, spec, &mut |p| files.contains(&p))
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize_path("a/./b/../c").as_deref(), Some("a/c"));
        assert_eq!(normalize_path("./x.murka").as_deref(), Some("x.murka"));
        assert_eq!(normalize_path("a/.."), None);
        assert_eq!(normalize_path("../x"), None);
        assert!(has_extension("a/b.mpl"));
        assert!(!has_extension("a.murka/b"));
        assert!(!has_extension(".murka"));
    }

    #[test]
    fn imports_resolve_next_to_the_importer_then_at_the_root() {
        let files = [
            "scripts/enemy.murka",
            "enemy.mpl",
            "lib/util.murka",
            "utils.mpl",
        ];
        assert_eq!(
            resolve("scripts/player.murka", "enemy", &files).as_deref(),
            Ok("scripts/enemy.murka")
        );
        assert_eq!(
            resolve("main.murka", "enemy", &files).as_deref(),
            Ok("enemy.mpl")
        );
        assert_eq!(
            resolve("scripts/player.murka", "lib/util", &files).as_deref(),
            Ok("lib/util.murka")
        );
        assert_eq!(
            resolve("scripts/player.murka", "../utils", &files).as_deref(),
            Ok("utils.mpl")
        );
        assert_eq!(
            resolve("scripts/player.murka", "./enemy.murka", &files).as_deref(),
            Ok("scripts/enemy.murka")
        );
        // `./` is only relative: no fallback to the root.
        assert_eq!(
            resolve("scripts/player.murka", "./utils", &files),
            Err(
                "cannot find module \"./utils\" (looked for 'scripts/utils.murka', \
                 'scripts/utils.mpl')"
                    .to_owned()
            )
        );
    }

    #[test]
    fn import_resolution_errors() {
        let files = ["a.murka", "a.mpl", "b.murka"];
        assert_eq!(
            resolve("main.murka", "a", &files),
            Err(
                "import \"a\" is ambiguous: both 'a.murka' and 'a.mpl' exist (write the \
                 extension)"
                    .to_owned()
            )
        );
        assert_eq!(
            resolve("main.murka", "a.mpl", &files).as_deref(),
            Ok("a.mpl")
        );
        assert_eq!(
            resolve("sub/m.murka", "c", &files),
            Err(
                "cannot find module \"c\" (looked for 'sub/c.murka', 'sub/c.mpl', \
                 'c.murka', 'c.mpl')"
                    .to_owned()
            )
        );
        assert_eq!(
            resolve("main.murka", "../x", &files),
            Err("import \"../x\" leaves the project folder".to_owned())
        );
        assert!(resolve("main.murka", "", &files).is_err());
        assert!(resolve("main.murka", "/b", &files).is_err());
        assert!(resolve("main.murka", "a//b", &files).is_err());
        assert!(resolve("main.murka", "a\\b", &files).is_err());
        assert!(resolve("main.murka", "b/", &files).is_err());
    }
}
