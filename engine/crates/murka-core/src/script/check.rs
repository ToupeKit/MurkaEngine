//! Compile-time information for the compiler (`docs/engine-api.md` §19 item 8) and project
//! checks (`murka check`, `docs/ARCHITECTURE.md` §14).

use murka_i18n::t;
use std::collections::{HashMap, HashSet};

use murka_lang::{
    CallbackParams, Diagnostic, HandlerEvent, LiteralArgCheck, MurkaError, NameDefiningCall,
    NameKind, Severity, SourceId, SourceMap, ValueRange, Vm, render_diagnostics,
};

use super::loader::{list_all_files, list_files};
use super::{GameConfig, ScriptHooks, modules};
use crate::classdb::{ClassRegistry, Range};
use crate::engine::{Engine, EngineError, World};
use crate::format::{NodeDesc, parse_scene};
use crate::json;
use crate::manifest::MANIFEST_FILE;
use crate::scene::{InstantiateOptions, SceneError, SceneLibrary, instantiate};
use crate::tree::SceneTree;
use crate::vfs::{ResPath, Vfs};

/// Names that `create.X` cannot mean as a class (`create`'s own members).
const CREATE_MEMBERS: &[&str] = &[
    "Square",
    "Circle",
    "Text",
    "Picture",
    "Animation",
    "Scroll",
    "Joystick",
    "Scene",
    "square",
    "circle",
    "text",
    "picture",
    "animation",
    "scroll",
    "joystick",
    "scene",
    "class",
    "shape",
    "Group",
    "group",
];

fn range(r: Range) -> ValueRange {
    ValueRange {
        min: r.min,
        max: r.max,
    }
}

/// The allowed values of engine properties for the compile-time check of literals (L15).
fn property_ranges(registry: &ClassRegistry) -> HashMap<String, Vec<ValueRange>> {
    let mut out: HashMap<String, Vec<ValueRange>> = HashMap::new();
    for class in [
        ClassRegistry::GAME_OBJECT,
        ClassRegistry::TEXT,
        ClassRegistry::SCROLL,
        ClassRegistry::JOYSTICK,
    ] {
        for p in registry.properties(class) {
            if let Some(r) = p.range {
                out.insert(p.name.to_owned(), vec![range(r)]);
            }
        }
    }
    if let Some(color) = registry.id("Color") {
        let mut channels = Vec::new();
        for p in registry.properties(color) {
            if let Some(r) = p.range {
                out.insert(format!("color.{}", p.name), vec![range(r)]);
                channels.push(range(r));
            }
        }
        out.insert("color".to_owned(), channels);
    }
    for p in registry.properties(ClassRegistry::CAMERA) {
        if let Some(r) = p.range {
            out.insert(format!("camera.{}", p.name), vec![range(r)]);
            if p.name == "zoom" {
                out.insert("zoom".to_owned(), vec![range(r)]);
            }
        }
    }
    // Sound volumes (`Music.volume = 150`, `audio.volume = -5`), percent.
    let percent = range(Range::PERCENT);
    out.insert("volume".to_owned(), vec![percent]);
    out.insert("audio.volume".to_owned(), vec![percent]);
    if let Some(game) = registry.id("game") {
        for p in registry.properties(game) {
            if let Some(r) = p.range {
                out.insert(format!("game.{}", p.name), vec![range(r)]);
            }
        }
    }
    out
}

/// The allowed arguments of `RGB(r, g, b)` and `RGBA(r, g, b, a)` (`engine-api.md` §4.3).
fn call_ranges(ranges: &HashMap<String, Vec<ValueRange>>) -> HashMap<String, Vec<ValueRange>> {
    let mut out = HashMap::new();
    if let Some(channels) = ranges.get("color").filter(|c| c.len() == 4) {
        out.insert("RGB".to_owned(), channels[..3].to_vec());
        out.insert("RGBA".to_owned(), channels.clone());
    }
    out
}

fn collect_names(node: &NodeDesc, out: &mut HashSet<String>) {
    out.insert(node.name.clone());
    for child in &node.children {
        collect_names(child, out);
    }
}

/// Object names placed in any scene file of the project: scripts may use them as bare
/// names (`engine-api.md` §2.1).
pub(crate) fn scene_object_names(vfs: &dyn Vfs) -> HashSet<String> {
    let mut names = HashSet::new();
    for path in list_files(vfs, &["mscn"]) {
        let Ok(text) = vfs.read_to_string(&path) else {
            continue;
        };
        if let Ok(desc) = parse_scene(SourceId(0), &text) {
            for child in &desc.root.children {
                collect_names(child, &mut names);
            }
        }
    }
    names
}

/// The engine's events for handlers (`func pressed("A")`, `pressed("A") ... end`); the scene
/// editor's reader parses scripts with the same list.
pub(crate) fn handler_events() -> Vec<HandlerEvent> {
    [
        ("pressed", 1, 1, false),
        ("hold", 1, 1, false),
        ("released", 1, 1, false),
        ("collision", 1, 2, true),
        ("back", 0, 0, false),
    ]
    .into_iter()
    .map(|(name, min, max, by_class)| HandlerEvent {
        name: name.to_owned(),
        min_filters: min,
        max_filters: max,
        by_class,
    })
    .collect()
}

/// Gives the compiler what it needs to know about the engine.
pub(crate) fn configure_host(vm: &mut Vm<World>, world: &World) {
    let host_names = scene_object_names(world.vfs());
    let ranges = property_ranges(&world.registry);
    let info = vm.host_info_mut();
    info.default_base = Some("GameObject".to_owned());
    // `Camera` is another spelling of the `camera` module (`docs/m15.1.md` §5.1).
    info.module_aliases = vec![("Camera".to_owned(), "camera".to_owned())];
    // The choice word `fixed` (`Move.type = fixed`) is the property `fixed` inside a class
    // (`docs/m15.1.md` §8).
    info.member_words = ["fixed".to_owned()].into_iter().collect();
    // A bare word that is not one of the choice words (`Move.type = hello`) says what the
    // property takes.
    let mut type_hints = super::docs::doc_hints("GameObject.type");
    type_hints.push(murka_lang::docs::note_line(&t!(CoreChoiceTypeJoystick)));
    info.choice_hints.insert("type".to_owned(), type_hints);
    info.choice_hints.insert(
        "direction".to_owned(),
        super::docs::doc_hints("Scroll.direction"),
    );
    // `body.shape = box`: the shape words without quotes (`docs/m16.md` §2).
    info.property_words.insert(
        "body.shape".to_owned(),
        crate::classdb::BODY_SHAPES
            .iter()
            .map(|w| (*w).to_owned())
            .collect(),
    );
    info.choice_hints
        .insert("shape".to_owned(), super::docs::doc_hints("Body.shape"));
    // `Enemy[2]` on an object name means `find.objects("Enemy")[2]` (docs/m15.1.md §3).
    info.object_index_call = Some(("find".to_owned(), "objectAt".to_owned()));
    // `A.exists` / `Menu.exists` on a bare name: `false` once nothing of that name is in the
    // scene (`find.object("A") != nil`), not an error (`docs/m16.md` §6).
    info.object_exists_call = Some(("find".to_owned(), "object".to_owned()));
    info.group_exists_call = Some(("find".to_owned(), "group".to_owned()));
    info.sound_module = Some("audio".to_owned());
    // `Menu` alone means `group.Menu`; bare names given to a group are names, so a group
    // also takes objects made later (`docs/m16.md` §6.3, §6.5).
    info.group_module = Some("group".to_owned());
    info.object_name_args = [
        ("create.Group", 1),
        ("create.group", 1),
        ("group.*.add", 0),
        ("group.*.remove", 0),
    ]
    .into_iter()
    .map(|(path, from)| (path.to_owned(), from))
    .collect();
    info.module_callbacks = ["ready", "update", "physicsUpdate", "draw", "input", "back"]
        .map(String::from)
        .to_vec();
    // What the engine passes (`hooks.rs`); `back()` is checked as a handler event.
    info.callback_params = vec![
        CallbackParams::new("ready", &[], true),
        CallbackParams::new("update", &["dt"], true),
        CallbackParams::new("physicsUpdate", &["dt"], true),
        CallbackParams::new("draw", &[], true),
        CallbackParams::new("input", &["event"], true),
    ];
    info.name_defining_calls = [
        ("create.Square", NameKind::Object),
        ("create.Circle", NameKind::Object),
        ("create.Text", NameKind::Object),
        ("create.Picture", NameKind::Object),
        ("create.shape.Square", NameKind::Object),
        ("create.shape.Circle", NameKind::Object),
        ("create.square", NameKind::Object),
        ("create.circle", NameKind::Object),
        ("create.text", NameKind::Object),
        ("create.picture", NameKind::Object),
        ("create.Scroll", NameKind::Object),
        ("create.scroll", NameKind::Object),
        ("create.Joystick", NameKind::Object),
        ("create.joystick", NameKind::Object),
        ("create.shape.square", NameKind::Object),
        ("create.shape.circle", NameKind::Object),
        ("create.class.*", NameKind::Object),
        ("load.audio", NameKind::Sound),
        ("create.Group", NameKind::Group),
        ("create.group", NameKind::Group),
    ]
    .into_iter()
    .map(|(path, kind)| NameDefiningCall::new(path, 0, kind))
    .collect();
    info.handler_events = handler_events();
    info.callback_habits = callback_habits();
    info.host_names = host_names;
    info.object_names_complete = true;
    info.call_ranges = call_ranges(&ranges);
    info.property_ranges = ranges;
    // `create.Player("Player", ...)` names an object too, for every class of the project.
    let classes: Vec<String> = vm
        .project_index()
        .classes()
        .into_iter()
        .map(|(c, _)| c.to_owned())
        .collect();
    let info = vm.host_info_mut();
    // A class named like a kind makes `create.<kind>` unclear; for a class `Square` the
    // lowercase `create.square` is unclear too (`docs/m15.1.md` §4).
    for class in &classes {
        for kind in modules::CREATE_KINDS {
            let lower = modules::lowercase_kind(kind);
            if class == kind {
                info.call_errors
                    .insert(format!("create.{kind}"), modules::shape_clash(kind, class));
                info.call_errors.insert(
                    format!("create.{lower}"),
                    modules::shape_clash(&lower, class),
                );
            } else if *class == lower {
                info.call_errors.insert(
                    format!("create.{lower}"),
                    modules::shape_clash(&lower, class),
                );
            }
        }
    }
    // Words beginners write for `create.Picture` (`create.Image(...)`), unless a class
    // has that name: a compile error that names the right call.
    if let Some(doc) = info.docs.get("create.Picture") {
        for alias in doc.aliases {
            if !classes.iter().any(|c| c == alias) {
                info.call_errors.insert(
                    format!("create.{alias}"),
                    t!(CoreCheckCreateAlias, alias = alias),
                );
            }
        }
    }
    // A literal object name `"Camera"` is a compile error (`docs/m15.1.md` §5.1); the
    // run-time check covers names made by code.
    let info = vm.host_info_mut();
    let mut creators: Vec<String> = [
        "Square", "Circle", "Text", "Picture", "square", "circle", "text", "picture",
    ]
    .iter()
    .flat_map(|k| [format!("create.{k}"), format!("create.shape.{k}")])
    .collect();
    creators.extend(
        ["Scroll", "scroll", "Joystick", "joystick"]
            .iter()
            .map(|k| format!("create.{k}")),
    );
    for class in &classes {
        creators.push(format!("create.class.{class}"));
        creators.push(format!("create.{class}"));
    }
    for path in creators {
        info.literal_args
            .entry(path)
            .or_insert_with(|| LiteralArgCheck::new(1, super::shake::reserved_name_problem));
    }
    let classes: Vec<String> = classes
        .into_iter()
        .filter(|c| !CREATE_MEMBERS.contains(&c.as_str()))
        .collect();
    if !classes.is_empty() {
        let info = vm.host_info_mut();
        for class in classes {
            info.name_defining_calls.push(NameDefiningCall::new(
                &format!("create.{class}"),
                0,
                NameKind::Object,
            ));
        }
    }
}

/// Callback names of other engines that this one never calls, with what to write instead
/// (a warning at the `func` line, `engine-api.md` §22.6).
fn callback_habits() -> HashMap<String, String> {
    let groups: [(&[&str], String); 6] = [
        (
            &[
                "onCollisionEnter",
                "OnCollisionEnter",
                "onCollisionEnter2D",
                "OnCollisionEnter2D",
                "onCollision",
                "OnCollision",
                "onTriggerEnter",
                "OnTriggerEnter",
                "OnTriggerEnter2D",
                "onTriggerEnter2D",
                "beginContact",
                "BeginContact",
                "onBeginContact",
                "onContact",
                "onCollide",
                "_on_body_entered",
                "on_body_entered",
                "_on_area_entered",
            ],
            t!(CoreCheckHabitCollision),
        ),
        (
            &[
                "_physics_process",
                "physics_process",
                "physicsProcess",
                "fixedUpdate",
                "FixedUpdate",
                "onPhysicsUpdate",
            ],
            t!(CoreCheckHabitPhysics),
        ),
        (
            &["_process", "Update", "onUpdate", "_update"],
            t!(CoreCheckHabitUpdate),
        ),
        (
            &[
                "_ready",
                "Start",
                "Awake",
                "onReady",
                "onCreate",
                "_init_scene",
            ],
            t!(CoreCheckHabitReady),
        ),
        (&["_draw", "onDraw", "OnGUI"], t!(CoreCheckHabitDraw)),
        (
            &[
                "onClick",
                "OnClick",
                "onTap",
                "onTouch",
                "OnMouseDown",
                "onMouseDown",
                "_on_pressed",
            ],
            t!(CoreCheckHabitPressed),
        ),
    ];
    let mut out = HashMap::new();
    for (names, advice) in groups {
        for name in names {
            out.insert(
                (*name).to_owned(),
                t!(CoreCheckHabit, name = name, advice = advice),
            );
        }
    }
    out
}

/// The result of compiling every script of a project.
pub(crate) struct Compiled {
    pub errors: Vec<Diagnostic>,
    /// Problems without a position (unreadable files, duplicate class names).
    pub problems: Vec<String>,
    pub scripts: usize,
}

/// Compiles every `.murka`/`.mpl` file of the project (nothing runs).
pub(crate) fn compile_scripts(vm: &mut Vm<World>, world: &World) -> Compiled {
    let paths = list_files(world.vfs(), &["murka", "mpl"]);
    let mut errors: Vec<Diagnostic> = Vec::new();
    let mut seen = HashSet::new();
    let mut problems = Vec::new();
    for path in &paths {
        match vm.compile_module(path.as_str()) {
            Ok(_) => {}
            Err(MurkaError::Compile(diagnostics)) => {
                for d in diagnostics {
                    let key = (d.loc.source, d.loc.line, d.loc.col, d.message.clone());
                    if seen.insert(key) {
                        errors.push(d);
                    }
                }
            }
            Err(MurkaError::Load { path, message }) => problems.push(format!("{path}: {message}")),
            Err(MurkaError::Runtime(e)) => problems.push(e.message),
        }
    }
    let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
    for (class, path) in vm.project_index().classes() {
        by_name
            .entry(class.to_owned())
            .or_default()
            .push(path.to_owned());
    }
    let mut duplicates: Vec<_> = by_name.into_iter().filter(|(_, p)| p.len() > 1).collect();
    duplicates.sort();
    for (class, files) in duplicates {
        problems.push(t!(
            CoreCheckDuplicateClass,
            class = class,
            files = files.join(", ")
        ));
    }
    Compiled {
        errors,
        problems,
        scripts: paths.len(),
    }
}

/// "project.mproj: the script 'main.murka' of scene 'Main' does not exist" (`what` is
/// `file` or `script`), for `murka check` and for a game entering that scene.
pub(crate) fn missing_scene_file(what: &str, file: &ResPath, scene: &str) -> String {
    if what == "script" {
        t!(
            CoreCheckSceneScriptMissing,
            manifest = MANIFEST_FILE,
            path = file.as_str(),
            scene = scene
        )
    } else {
        t!(
            CoreCheckSceneFileMissing,
            manifest = MANIFEST_FILE,
            path = file.as_str(),
            scene = scene
        )
    }
}

/// One message of [`check_project`] in structured form, for the editor (JSON over JNI,
/// [`CheckReport::to_json`]). Problems without a position have an empty `file` and line 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckDiagnostic {
    /// Project-relative path (`scripts/player.murka`), or "" when the problem has no file.
    pub file: String,
    /// 1-based line and column (columns count characters, `murka_lang::SourceLoc`).
    pub line: u32,
    pub col: u32,
    /// Characters to underline; `u32::MAX` = to the end of the line.
    pub len: u32,
    pub error: bool,
    pub message: String,
    /// `usage:` / `example:` / `note:` lines for beginners.
    pub hints: Vec<String>,
    /// Related places (`file:line:col: note: ...`), rendered as text.
    pub notes: Vec<String>,
}

impl CheckDiagnostic {
    fn to_json(&self) -> String {
        json::Object::new()
            .str("file", &self.file)
            .int("line", i64::from(self.line))
            .int("col", i64::from(self.col))
            .int(
                "len",
                if self.len == u32::MAX {
                    -1
                } else {
                    i64::from(self.len)
                },
            )
            .str("severity", if self.error { "error" } else { "warning" })
            .str("message", &self.message)
            .raw("hints", json::string_array(&self.hints))
            .raw("notes", json::string_array(&self.notes))
            .build()
    }
}

/// What `murka check` found.
#[derive(Clone, Debug, Default)]
pub struct CheckReport {
    /// Every diagnostic, rendered with `file:line:col` and the source line.
    pub text: String,
    /// The same diagnostics, structured (for the editor).
    pub diagnostics: Vec<CheckDiagnostic>,
    pub errors: usize,
    pub warnings: usize,
    pub scripts: usize,
    pub scenes: usize,
}

impl CheckReport {
    fn add(&mut self, diagnostics: &[Diagnostic], sources: &SourceMap) {
        for d in diagnostics {
            let error = match d.severity {
                Severity::Error => {
                    self.errors += 1;
                    true
                }
                Severity::Warning => {
                    self.warnings += 1;
                    false
                }
            };
            self.diagnostics.push(CheckDiagnostic {
                file: sources.name(d.loc.source).to_owned(),
                line: d.loc.line,
                col: d.loc.col,
                len: d.len,
                error,
                message: d.message.clone(),
                hints: d
                    .hints
                    .iter()
                    .take(murka_lang::docs::MAX_HINT_LINES)
                    .cloned()
                    .collect(),
                notes: d
                    .notes
                    .iter()
                    .map(|(loc, note)| {
                        format!(
                            "{}:{}:{}: note: {note}",
                            sources.name(loc.source),
                            loc.line,
                            loc.col
                        )
                    })
                    .collect(),
            });
        }
        self.text
            .push_str(&render_diagnostics(diagnostics, sources));
    }

    /// A warning without a place in a file, with its hint lines.
    fn warning(&mut self, message: String, hints: Vec<String>) {
        self.warnings += 1;
        self.text.push_str(&format!("warning: {message}\n"));
        for hint in &hints {
            self.text.push_str(&format!("  {hint}\n"));
        }
        self.diagnostics.push(CheckDiagnostic {
            file: String::new(),
            line: 0,
            col: 0,
            len: 0,
            error: false,
            message,
            hints,
            notes: Vec::new(),
        });
    }

    fn problem(&mut self, message: String) {
        self.errors += 1;
        self.text.push_str(&format!("error: {message}\n"));
        self.diagnostics.push(CheckDiagnostic {
            file: String::new(),
            line: 0,
            col: 0,
            len: 0,
            error: true,
            message,
            hints: Vec::new(),
            notes: Vec::new(),
        });
    }

    /// The report as JSON for the editor (`checkProject` over JNI):
    /// `{"errors":1,"warnings":0,"scripts":2,"scenes":0,"diagnostics":[{"file":"main.murka",
    /// "line":3,"col":5,"len":4,"severity":"error","message":"...","hints":[...],
    /// "notes":[...]}]}` (`len` -1 = to the end of the line).
    pub fn to_json(&self) -> String {
        let items: Vec<String> = self.diagnostics.iter().map(|d| d.to_json()).collect();
        json::Object::new()
            .int("errors", i64::try_from(self.errors).unwrap_or(i64::MAX))
            .int("warnings", i64::try_from(self.warnings).unwrap_or(i64::MAX))
            .int("scripts", i64::try_from(self.scripts).unwrap_or(i64::MAX))
            .int("scenes", i64::try_from(self.scenes).unwrap_or(i64::MAX))
            .raw("diagnostics", json::array(&items))
            .build()
    }

    /// A report that only says why the project could not be checked at all.
    pub fn failed(message: String) -> CheckReport {
        let mut report = CheckReport::default();
        report.problem(message);
        report
    }
}

/// Checks a project without running it: the manifest, every scene file (parsed and
/// instantiated) and every script (compiled with the engine's names and ranges).
pub fn check_project(vfs: Box<dyn Vfs>) -> CheckReport {
    let mut report = CheckReport::default();
    let manifest_text = ResPath::new(MANIFEST_FILE)
        .ok()
        .and_then(|p| vfs.read_to_string(&p).ok())
        .unwrap_or_default();
    let mut manifest_sources = SourceMap::new();
    manifest_sources.add(MANIFEST_FILE, manifest_text);
    let (mut engine, warnings) = match Engine::open(vfs) {
        Ok(opened) => opened,
        Err(EngineError::Manifest {
            sources,
            diagnostics,
        }) => {
            report.add(&diagnostics, &sources);
            return report;
        }
        Err(e) => {
            report.problem(e.to_string());
            return report;
        }
    };
    report.add(&warnings, &manifest_sources);

    let world = &mut engine.world;
    for scene in &world.manifest().scenes {
        for (what, file) in [("file", &scene.file), ("script", &scene.script)] {
            if let Some(file) = file {
                if !world.vfs().exists(file) {
                    report.problem(missing_scene_file(what, file, &scene.name));
                }
            }
        }
    }

    let mut library = SceneLibrary::new();
    let mut tree = SceneTree::new();
    let scenes = list_files(world.vfs(), &["mscn"]);
    report.scenes = scenes.len();
    for path in &scenes {
        match instantiate(
            &mut tree,
            &world.registry,
            &mut library,
            world.vfs(),
            path,
            InstantiateOptions::default(),
        ) {
            Ok(made) => {
                report.add(&made.warnings, library.sources());
                let _ = tree.discard(made.root);
            }
            Err(SceneError::Invalid(diagnostics)) => report.add(&diagnostics, library.sources()),
            Err(e) => report.problem(e.render(library.sources()).trim_end().to_owned()),
        }
    }

    // Every collision file, with its problems at their lines (`docs/collision-editor.md`
    // §3.5), also those no script loads yet: the editor lists them under "Errors".
    let mut collision_sources = SourceMap::new();
    for path in list_files(world.vfs(), &["mcol"]) {
        match world.vfs().read_to_string(&path) {
            Ok(text) => {
                let diagnostics = crate::collision::store::file_diagnostics(
                    &mut collision_sources,
                    path.as_str(),
                    &text,
                );
                report.add(&diagnostics, &collision_sources);
            }
            Err(e) => report.problem(t!(
                CoreMcolCannotRead,
                path = path.as_str(),
                error = e.to_string()
            )),
        }
    }

    for (path, mark) in accent_mark_names(world.vfs()) {
        report.warning(
            t!(
                CoreCheckFileNameAccent,
                path = path,
                code = format!("U+{:04X}", u32::from(mark))
            ),
            vec![t!(CoreCheckFileNameAccentHint)],
        );
    }

    let mut hooks = ScriptHooks::new(world, &GameConfig::default());
    // Literal paths of `load.texture("...")` / `load.font("...")` must name project files:
    // the run would stop at that line (only here: a game reports it when the line runs).
    hooks
        .vm
        .host_info_mut()
        .literal_args
        .extend(modules::literal_path_checks(world.vfs_rc()));
    let compiled = compile_scripts(&mut hooks.vm, world);
    report.scripts = compiled.scripts;
    let warnings = hooks.vm.take_warnings();
    report.add(&warnings, hooks.vm.sources());
    report.add(&compiled.errors, hooks.vm.sources());
    for p in compiled.problems {
        report.problem(p);
    }
    report
}

/// Project files and folders whose name has a combining mark (`и` + U+0306 instead of `й`,
/// as zips made on macOS store them), with the first mark: a script typed on a keyboard
/// names the one-letter form, and paths are compared exactly (docs/m16.md §3S.3). A folder
/// is named once, not with every file in it.
fn accent_mark_names(vfs: &dyn Vfs) -> Vec<(String, char)> {
    let mut found: Vec<(String, char)> = Vec::new();
    for path in list_all_files(vfs) {
        let mut prefix = String::new();
        for part in path.as_str().split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(mark) = part
                .chars()
                .find(|&c| murka_lang::lexer::is_combining_mark(c))
            {
                if !found.iter().any(|(p, _)| *p == prefix) {
                    found.push((prefix.clone(), mark));
                }
                break;
            }
        }
    }
    found
}

/// Where the scripts of a project use some names, as the compiler resolves them (the scene
/// editor's rename and `sceneUses`, `docs/scene-editor.md` §4.7).
pub struct NameUses {
    /// Per use: the script's path and the use.
    pub uses: Vec<(String, murka_lang::NameUse)>,
    /// Compile errors of the scripts (as text), besides the uses.
    pub errors: usize,
    /// The names every script sees without defining them (modules, engine classes, built-in
    /// functions).
    pub builtins: Vec<String>,
}

/// Compiles every script of the project with the compiler recording what each bare name of
/// `names` means. Nothing runs.
pub fn project_name_uses(vfs: Box<dyn Vfs>, names: &HashSet<String>) -> Result<NameUses, String> {
    let (mut engine, _) = Engine::open(vfs).map_err(|e| e.to_string())?;
    let world = &mut engine.world;
    let mut hooks = ScriptHooks::new(world, &GameConfig::default());
    hooks.vm.watch_names(Some(names.clone()));
    let compiled = compile_scripts(&mut hooks.vm, world);
    let found = hooks.vm.take_name_uses();
    hooks.vm.watch_names(None);
    let sources = hooks.vm.sources();
    let uses = found
        .into_iter()
        .map(|(id, u)| (sources.name(id).to_owned(), u))
        .collect();
    let builtins = hooks.vm.compile_env().prelude_names().to_vec();
    Ok(NameUses {
        uses,
        errors: compiled.errors.len(),
        builtins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::{MemoryVfs, OverlayVfs};

    const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
                            mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

    fn project(main: &str) -> MemoryVfs {
        MemoryVfs::new()
            .with_file("project.mproj", MANIFEST)
            .unwrap()
            .with_file("main.murka", main)
            .unwrap()
    }

    #[test]
    fn structured_diagnostics_match_the_text() {
        let report = check_project(Box::new(project("print(1)\nx = = 2\n")));
        assert_eq!(report.errors, 1, "{}", report.text);
        let d = &report.diagnostics[0];
        assert_eq!((d.file.as_str(), d.line, d.error), ("main.murka", 2, true));
        assert!(d.col >= 1);
        assert!(report.text.contains(&d.message));
        let json = report.to_json();
        assert!(
            json.starts_with("{\"errors\":1,\"warnings\":0,\"scripts\":1,"),
            "{json}"
        );
        assert!(
            json.contains("\"file\":\"main.murka\",\"line\":2,"),
            "{json}"
        );
        assert!(json.contains("\"severity\":\"error\""), "{json}");
    }

    #[test]
    fn hints_and_warnings_are_kept() {
        let report = check_project(Box::new(project("print(len(1, 2))\n")));
        let arity = &report.diagnostics[0];
        assert_eq!((arity.line, arity.error), (1, true));
        assert!(
            arity.hints.iter().any(|h| h.starts_with("usage:")),
            "{arity:?}"
        );
        // A callback name of another engine: a warning that says what to write.
        let report = check_project(Box::new(project("func _process(dt)\nend\n")));
        assert_eq!(report.errors, 0, "{}", report.text);
        assert!(
            report.diagnostics.iter().any(|d| !d.error),
            "{}",
            report.text
        );
        assert!(report.to_json().contains("\"severity\":\"warning\""));
    }

    #[test]
    fn overlay_texts_are_checked_instead_of_the_files() {
        let mut overlay = OverlayVfs::new(Box::new(project("x = = 1\n")));
        overlay.insert(ResPath::new("main.murka").unwrap(), "print(\"fixed\")\n");
        let report = check_project(Box::new(overlay));
        assert_eq!(report.errors, 0, "{}", report.text);
        assert_eq!(report.to_json().matches("\"file\"").count(), 0);
    }

    #[test]
    fn problems_without_position_and_failed_reports() {
        let vfs = MemoryVfs::new()
            .with_file(
                "project.mproj",
                MANIFEST.replace("main.murka", "missing.murka"),
            )
            .unwrap();
        let report = check_project(Box::new(vfs));
        assert!(report.errors >= 1);
        let d = report.diagnostics.iter().find(|d| d.line == 0).unwrap();
        assert_eq!(d.file, "");
        assert!(d.message.contains("missing.murka"), "{}", d.message);
        let failed = CheckReport::failed("no folder".into());
        assert_eq!(failed.errors, 1);
        assert!(failed.to_json().contains("\"message\":\"no folder\""));
    }
}
