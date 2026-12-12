//! Loading scenes: parsed `.mscn` files are cached in a [`SceneLibrary`], and
//! [`instantiate`] turns a scene description into nodes (`docs/mscn.md` §6).
//!
//! Instantiation creates the nodes **detached** (pre-order, properties set, sub-scene
//! instances expanded with their overrides). The caller attaches the root, which makes the
//! subtree enter the tree and yields the post-order list for `ready()`. Scripts are only
//! recorded on the nodes ([`ScriptSpec`]); the MurkaPL bindings create the instances.

use murka_i18n::t;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::rc::Rc;

pub use murka_lang::Severity;
use murka_lang::ast::MAX_NESTING;
use murka_lang::{Diagnostic, SourceId, SourceMap, render_diagnostics};

use crate::classdb::{ClassKind, ClassRegistry, PropType};
use crate::format::{NodeDesc, NodeSource, PropertyDesc, SceneDesc, parse_scene};
use crate::node::NodeKind;
use crate::tree::{NodeId, SceneTree, ScriptSpec};
use crate::value::DataValue;
use crate::vfs::{ResPath, Vfs};

/// Most objects one instantiation may make, sub-scene instances included. Instances
/// multiply (a scene with 20 instances of a scene with 20 instances of ...), so a few small
/// hostile files could otherwise ask for billions of nodes.
pub const MAX_SCENE_NODES: usize = 100_000;

/// A parsed scene file and where its text is kept for diagnostics.
#[derive(Debug)]
pub struct LoadedScene {
    pub path: ResPath,
    pub source: SourceId,
    pub desc: SceneDesc,
}

/// Why a scene could not be loaded or instantiated.
#[derive(Debug)]
pub enum SceneError {
    /// The file could not be read.
    Io { path: ResPath, error: io::Error },
    /// Syntax or semantic errors (rendered with [`SceneLibrary::sources`]).
    Invalid(Vec<Diagnostic>),
    /// A tree operation failed (only when the arena is full).
    Tree(crate::tree::TreeError),
}

impl SceneError {
    /// A readable message with `file:line:col` positions.
    pub fn render(&self, sources: &SourceMap) -> String {
        match self {
            SceneError::Io { path, error } => format!(
                "{}\n",
                t!(
                    CoreSceneCannotRead,
                    path = path.as_str(),
                    error = error.to_string()
                )
            ),
            SceneError::Invalid(d) => render_diagnostics(d, sources),
            SceneError::Tree(e) => format!("{e}\n"),
        }
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SceneError::Io { path, error } => f.write_str(&t!(
                CoreSceneCannotRead,
                path = path.as_str(),
                error = error.to_string()
            )),
            SceneError::Invalid(d) => match d.first() {
                Some(first) => write!(f, "{}:{}: {}", first.loc.line, first.loc.col, first.message),
                None => f.write_str(&t!(CoreSceneInvalid)),
            },
            SceneError::Tree(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SceneError {}

/// Parsed scenes by path, plus the texts for diagnostics. `scene.preload` fills it ahead of
/// time and `scene.unload` forgets an entry.
#[derive(Debug, Default)]
pub struct SceneLibrary {
    sources: SourceMap,
    cache: HashMap<ResPath, Rc<LoadedScene>>,
    /// The source of each file read so far: a file read again (after `scene.unload`, or a
    /// broken file a game keeps trying) reuses it while its text is the same, so the map
    /// does not grow with every read.
    source_of: HashMap<ResPath, SourceId>,
}

impl SceneLibrary {
    pub fn new() -> Self {
        SceneLibrary::default()
    }

    /// The texts of every loaded file (for rendering diagnostics).
    pub fn sources(&self) -> &SourceMap {
        &self.sources
    }

    /// Loads and parses a scene, or returns the cached one.
    pub fn load(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<Rc<LoadedScene>, SceneError> {
        if let Some(scene) = self.cache.get(path) {
            return Ok(Rc::clone(scene));
        }
        let text = vfs.read_to_string(path).map_err(|error| SceneError::Io {
            path: path.clone(),
            error,
        })?;
        let known = self
            .source_of
            .get(path)
            .copied()
            .filter(|&id| self.sources.get(id).is_some_and(|f| f.text == text));
        let source = match known {
            Some(id) => id,
            None => {
                let id = self.sources.add(path.as_str(), text.clone());
                self.source_of.insert(path.clone(), id);
                id
            }
        };
        let desc = parse_scene(source, &text).map_err(SceneError::Invalid)?;
        let loaded = Rc::new(LoadedScene {
            path: path.clone(),
            source,
            desc,
        });
        self.cache.insert(path.clone(), Rc::clone(&loaded));
        Ok(loaded)
    }

    /// Forgets a cached scene (it is parsed again on the next load).
    pub fn forget(&mut self, path: &ResPath) {
        self.cache.remove(path);
    }

    pub fn is_cached(&self, path: &ResPath) -> bool {
        self.cache.contains_key(path)
    }
}

/// How strict instantiation is about missing files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstantiateOptions {
    /// Missing resource files (textures, fonts, scripts): an error in exported games, a
    /// warning in the editor (`docs/mscn.md` §6).
    pub missing_resource: Severity,
}

impl Default for InstantiateOptions {
    fn default() -> Self {
        InstantiateOptions {
            missing_resource: Severity::Error,
        }
    }
}

/// A scene turned into nodes.
#[derive(Debug)]
pub struct Instantiated {
    /// The detached root of the new subtree.
    pub root: NodeId,
    pub warnings: Vec<Diagnostic>,
}

/// Instantiates the scene at `path` into `tree` (detached). On errors nothing is left in
/// the tree.
pub fn instantiate(
    tree: &mut SceneTree,
    registry: &ClassRegistry,
    library: &mut SceneLibrary,
    vfs: &dyn Vfs,
    path: &ResPath,
    options: InstantiateOptions,
) -> Result<Instantiated, SceneError> {
    let scene = library.load(vfs, path)?;
    let mut b = Builder {
        tree,
        registry,
        library,
        vfs,
        options,
        stack: vec![path.clone()],
        errors: Vec::new(),
        warnings: Vec::new(),
        created: Vec::new(),
        depth: 0,
    };
    let root = b.node(&scene, &scene.desc.root);
    match root {
        Ok(Some(root)) if b.errors.is_empty() => Ok(Instantiated {
            root,
            warnings: b.warnings,
        }),
        Ok(_) => {
            b.discard();
            Err(SceneError::Invalid(b.errors))
        }
        Err(e) => {
            b.discard();
            Err(e)
        }
    }
}

struct Builder<'a> {
    tree: &'a mut SceneTree,
    registry: &'a ClassRegistry,
    library: &'a mut SceneLibrary,
    vfs: &'a dyn Vfs,
    options: InstantiateOptions,
    /// Scenes being instantiated, to detect instance cycles.
    stack: Vec<ResPath>,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    /// Every node made so far, to clean up after errors.
    created: Vec<NodeId>,
    /// Blocks being built, counted across instances (each file alone is limited by its
    /// parser; a chain of instances must not overflow the stack either).
    depth: u32,
}

impl Builder<'_> {
    fn discard(&mut self) {
        // Everything made here is detached; freeing the parentless ones frees all of it.
        for &id in &self.created {
            if self.tree.get(id).is_some_and(|n| n.parent().is_none()) {
                let _ = self.tree.discard(id);
            }
        }
    }

    fn error(&mut self, scene: &LoadedScene, at: murka_lang::Span, message: String) {
        self.errors
            .push(Diagnostic::error(scene.source, at, message));
    }

    fn report(
        &mut self,
        severity: Severity,
        scene: &LoadedScene,
        at: murka_lang::Span,
        message: String,
    ) {
        match severity {
            Severity::Error => self
                .errors
                .push(Diagnostic::error(scene.source, at, message)),
            Severity::Warning => self
                .warnings
                .push(Diagnostic::warning(scene.source, at, message)),
        }
    }

    /// `$name` → the value of the local resource (in the file that declares it).
    fn resolve(&self, scene: &LoadedScene, value: &DataValue) -> DataValue {
        if let DataValue::LocalRes(name) = value {
            if let Some(r) = scene.desc.resources.iter().find(|r| r.name == *name) {
                return r.value.clone();
            }
        }
        value.clone()
    }

    /// The node types a scene file may use, in registry order (`Node, GameObject, ...`).
    fn known_node_types(&self) -> String {
        self.registry
            .classes()
            .iter()
            .filter(|c| c.kind == ClassKind::Node && NodeKind::for_class(c.id).is_some())
            .map(|c| c.name)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn check_file(&mut self, scene: &LoadedScene, at: murka_lang::Span, path: &ResPath) {
        if !self.vfs.exists(path) {
            let severity = self.options.missing_resource;
            self.report(
                severity,
                scene,
                at,
                t!(SceneLoadNoFile, path = path.as_str()),
            );
        }
    }

    /// Builds one block (and its children). `Ok(None)` when the block had errors that
    /// stop it from producing a node; errors are collected in `self.errors`. Too deep or
    /// too many nodes stop the whole instantiation (`Err`).
    fn node(
        &mut self,
        scene: &Rc<LoadedScene>,
        desc: &NodeDesc,
    ) -> Result<Option<NodeId>, SceneError> {
        if self.depth >= MAX_NESTING {
            self.error(
                scene,
                desc.pos.0,
                t!(SceneMscnNestedTooDeep, limit = MAX_NESTING),
            );
            return Err(SceneError::Invalid(std::mem::take(&mut self.errors)));
        }
        self.depth += 1;
        let made = self.node_inner(scene, desc);
        self.depth -= 1;
        made
    }

    fn node_inner(
        &mut self,
        scene: &Rc<LoadedScene>,
        desc: &NodeDesc,
    ) -> Result<Option<NodeId>, SceneError> {
        let at = desc.pos.0;
        // `Camera` is the camera (`docs/m15.1.md` §5.1): only a node of kind `Camera` may
        // have that name (it is the scene's camera, `Camera.zoom` controls it).
        let is_camera_node = matches!(&desc.source, NodeSource::Type(t) if t == "Camera");
        if desc.name == "Camera" && !is_camera_node {
            if let Some((message, hints)) = crate::script::reserved_name_problem(&desc.name) {
                self.errors
                    .push(Diagnostic::error(scene.source, at, message).with_hints(hints));
                return Ok(None);
            }
        }
        let id = match &desc.source {
            NodeSource::Type(type_name) => {
                let class = self.registry.id(type_name);
                let kind = class
                    .filter(|&c| self.registry.class(c).kind == ClassKind::Node)
                    .and_then(NodeKind::for_class);
                let Some(kind) = kind else {
                    let known = self.known_node_types();
                    self.error(
                        scene,
                        at,
                        t!(SceneLoadUnknownType, type = type_name, known = known),
                    );
                    return Ok(None);
                };
                if self.created.len() >= MAX_SCENE_NODES {
                    self.error(
                        scene,
                        at,
                        t!(SceneLoadTooManyNodes, limit = MAX_SCENE_NODES),
                    );
                    return Err(SceneError::Invalid(std::mem::take(&mut self.errors)));
                }
                let id = self
                    .tree
                    .create(desc.name.clone(), kind)
                    .map_err(SceneError::Tree)?;
                self.created.push(id);
                self.apply_properties(scene, id, &desc.properties);
                if let Some(path) = &desc.script {
                    self.check_file(scene, at, path);
                    let fields = self.fields(scene, &desc.fields);
                    if let Some(node) = self.tree.get_mut(id) {
                        node.script = Some(ScriptSpec {
                            path: path.clone(),
                            class: desc.class.clone(),
                            fields,
                        });
                    }
                } else if !desc.fields.is_empty() {
                    self.error(scene, desc.fields[0].pos.0, t!(SceneLoadFieldsNeedScript));
                }
                id
            }
            NodeSource::Instance(path) => {
                let Some(id) = self.instance(scene, desc, path)? else {
                    return Ok(None);
                };
                id
            }
        };
        // The names among the children so far (an instance root already has its scene's
        // children): a set, so a node with very many children is not O(n²).
        let mut names: HashSet<String> = HashSet::new();
        if !desc.children.is_empty() {
            names.extend(
                self.tree
                    .children(id)
                    .filter_map(|c| self.tree.get(c).map(|n| n.name().to_owned())),
            );
        }
        for child in &desc.children {
            if let Some(child_id) = self.node(scene, child)? {
                if !names.insert(child.name.clone()) {
                    self.error(
                        scene,
                        child.pos.0,
                        t!(
                            SceneLoadDuplicateName,
                            name = &child.name,
                            parent = &desc.name
                        ),
                    );
                }
                self.tree
                    .add_child(id, child_id)
                    .map_err(SceneError::Tree)?;
            }
        }
        Ok(Some(id))
    }

    fn instance(
        &mut self,
        scene: &Rc<LoadedScene>,
        desc: &NodeDesc,
        path: &ResPath,
    ) -> Result<Option<NodeId>, SceneError> {
        let at = desc.pos.0;
        if self.stack.contains(path) {
            let mut chain: Vec<&str> = self.stack.iter().map(ResPath::as_str).collect();
            chain.push(path.as_str());
            self.error(
                scene,
                at,
                t!(SceneLoadInstanceCycle, chain = chain.join(" -> ")),
            );
            return Ok(None);
        }
        let sub = match self.library.load(self.vfs, path) {
            Ok(sub) => sub,
            Err(SceneError::Io { error, .. }) => {
                self.error(
                    scene,
                    at,
                    t!(
                        SceneLoadCannotReadScene,
                        path = path.as_str(),
                        error = error.to_string()
                    ),
                );
                return Ok(None);
            }
            Err(SceneError::Invalid(diagnostics)) => {
                let mut d = Diagnostic::error(
                    scene.source,
                    at,
                    t!(SceneLoadSceneHasErrors, path = path.as_str()),
                );
                for inner in &diagnostics {
                    d = d.with_note(inner.loc, inner.message.clone());
                }
                self.errors.push(d);
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        self.stack.push(path.clone());
        let root = self.node(&sub, &sub.desc.root);
        self.stack.pop();
        let Some(root) = root? else {
            return Ok(None);
        };
        let _ = self.tree.rename(root, desc.name.clone());
        self.apply_properties(scene, root, &desc.properties);
        self.apply_fields(scene, root, &desc.fields, at);
        for o in &desc.overrides {
            match self.tree.get_at_path(root, &o.path) {
                Some(target) if !o.path.is_empty() => {
                    self.apply_properties(scene, target, &o.properties);
                    self.apply_fields(scene, target, &o.fields, o.pos.0);
                }
                _ => {
                    self.warnings.push(Diagnostic::warning(
                        scene.source,
                        o.pos.0,
                        t!(
                            SceneLoadOverrideMissing,
                            node = &o.path,
                            path = path.as_str()
                        ),
                    ));
                }
            }
        }
        Ok(Some(root))
    }

    fn fields(&self, scene: &LoadedScene, fields: &[PropertyDesc]) -> Vec<(String, DataValue)> {
        fields
            .iter()
            .map(|f| (f.name.clone(), self.resolve(scene, &f.value)))
            .collect()
    }

    /// Instance or override `fields`: merged into the target's script fields.
    fn apply_fields(
        &mut self,
        scene: &LoadedScene,
        target: NodeId,
        fields: &[PropertyDesc],
        at: murka_lang::Span,
    ) {
        if fields.is_empty() {
            return;
        }
        let values = self.fields(scene, fields);
        let has_script = self.tree.get(target).is_some_and(|n| n.script.is_some());
        if !has_script {
            self.error(scene, at, t!(SceneLoadFieldsNoScript));
            return;
        }
        if let Some(spec) = self.tree.get_mut(target).and_then(|n| n.script.as_mut()) {
            for (name, value) in values {
                match spec.fields.iter_mut().find(|(n, _)| *n == name) {
                    Some(slot) => slot.1 = value,
                    None => spec.fields.push((name, value)),
                }
            }
        }
    }

    fn apply_properties(&mut self, scene: &LoadedScene, id: NodeId, properties: &[PropertyDesc]) {
        let Some(class) = self.tree.get(id).map(|n| n.class()) else {
            return;
        };
        let class_name = self.registry.class(class).name;
        // `collision` also sets `body.shape`; a `body.shape` written in the file wins
        // wherever it stands (`docs/collision-editor.md` §3.1).
        let shape_last = properties
            .iter()
            .filter(|p| p.name != "body.shape")
            .chain(properties.iter().filter(|p| p.name == "body.shape"));
        for p in shape_last {
            let at = p.pos.0;
            let info = self.registry.property(class, &p.name).map(|(_, i)| i);
            let Some(info) = info.filter(|i| i.saved) else {
                let hint = if info.is_some() {
                    format!(" {}", t!(SceneLoadNotStored))
                } else {
                    String::new()
                };
                self.warnings.push(Diagnostic::warning(
                    scene.source,
                    at,
                    t!(
                        SceneLoadUnknownProperty,
                        name = &p.name,
                        class = class_name,
                        hint = hint
                    ),
                ));
                continue;
            };
            let value = self.resolve(scene, &p.value);
            match info.convert(&value) {
                Ok(converted) => {
                    if let (PropType::Resource(_), crate::classdb::PropValue::Res(path)) =
                        (info.ty, &converted)
                    {
                        self.check_file(scene, at, path);
                    }
                    if let Err(e) = self.tree.set_converted(id, info, converted) {
                        self.error(scene, at, e.to_string());
                    }
                }
                Err(message) => self.error(scene, at, message),
            }
        }
    }
}
