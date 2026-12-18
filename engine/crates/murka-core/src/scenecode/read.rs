//! The scene-code reader (`docs/scene-editor.md` §2): the objects that the scene script's
//! top-level `create.*` lines make, their attached property lines, where each value comes
//! from, locked values, name groups, the camera lines, the objects that are not shown, and
//! the classes of the project.

use std::collections::BTreeMap;

use murka_i18n::t;
use murka_lang::ast::{CallStyle, ClassMember, Expr, ExprKind, FieldForm, Module, Stmt, StmtKind};
use murka_lang::{Diagnostic, ParseOptions, SourceId, Span, parse_with_options};

use super::lit::{self, ColorForm, Lit};
use super::text::Text;
use super::walk::{runs_a_call, walk_block};
use crate::classdb::{ClassId, ClassRegistry};
use crate::format::parse_scene;
use crate::manifest::{MANIFEST_FILE, Manifest, Orientation, Stretch};
use crate::value::Color;
use crate::vfs::{ResPath, Vfs};

/// The texts of the project's scripts (files with the unsaved texts laid over them), by
/// project-relative path.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub files: BTreeMap<String, String>,
}

/// A parsed script.
#[derive(Clone, Debug)]
pub(crate) struct Script {
    pub text: Text,
    pub module: Module,
}

/// The first syntax error of a script.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub message: String,
    pub hints: Vec<String>,
}

/// Parses a script; `Err` holds its first syntax error.
pub(crate) fn parse_script(path: &str, full: &str) -> Result<Script, SyntaxError> {
    let text = Text::new(full);
    // `Camera.x = 0` is the same camera line as `camera.x = 0` (`docs/m15.1.md` §5.1);
    // `pressed("Jump") ... end` is a handler (`docs/m16.md` §4).
    let options = ParseOptions {
        aliases: vec![("Camera".to_owned(), "camera".to_owned())],
        events: crate::script::check::handler_events(),
        ..ParseOptions::default()
    };
    match parse_with_options(SourceId(0), &text.body, &options) {
        Ok(module) => Ok(Script { text, module }),
        Err(diagnostics) => Err(first_error(path, &diagnostics)),
    }
}

fn first_error(path: &str, diagnostics: &[Diagnostic]) -> SyntaxError {
    match diagnostics.first() {
        Some(d) => SyntaxError {
            file: path.to_owned(),
            line: d.loc.line,
            col: d.loc.col,
            message: d.message.clone(),
            hints: d.hints.clone(),
        },
        None => SyntaxError {
            file: path.to_owned(),
            line: 0,
            col: 0,
            message: t!(SceneReadFileUnreadable),
            hints: Vec::new(),
        },
    }
}

/// What makes a shown object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Square,
    Circle,
    Text,
    Picture,
    /// `create.Scroll(name, x, y, width, height)` (`docs/m15.1.md` §6, §11).
    Scroll,
    /// `create.Joystick(name, x, y, width, height, radius)` (`docs/m15.1.md` §8, §11).
    Joystick,
    Class,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Square => "Square",
            Kind::Circle => "Circle",
            Kind::Text => "Text",
            Kind::Picture => "Picture",
            Kind::Scroll => "Scroll",
            Kind::Joystick => "Joystick",
            Kind::Class => "Class",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Some(match text {
            "Square" => Kind::Square,
            "Circle" => Kind::Circle,
            "Text" => Kind::Text,
            "Picture" => Kind::Picture,
            "Scroll" => Kind::Scroll,
            "Joystick" => Kind::Joystick,
            "Class" => Kind::Class,
            _ => return None,
        })
    }
}

/// One argument of a create call.
#[derive(Clone, Debug)]
pub struct Arg {
    pub span: Span,
    /// `None`: code.
    pub lit: Option<Lit>,
}

/// A statement attached to an object's block (§2.1).
#[derive(Clone, Debug)]
pub struct Attached {
    /// Index in the module body.
    pub stmt: usize,
    pub span: Span,
    /// The span of the object's name at the start of the line (`Cat` in `Cat.x = 5`).
    pub name_span: Span,
    /// `Obj.<property> = <literal>` for a property of the object's class.
    pub applied: Option<Applied>,
    /// Panel values an opaque line changes (`Cat.x += 5` → `x`).
    pub locks: Vec<&'static str>,
}

/// An applied property line.
#[derive(Clone, Debug)]
pub struct Applied {
    /// The registry name (`x`, `size`, `texture.scale`).
    pub prop: String,
    pub value: Lit,
    /// The spans of the values (two for `Cat.size = 64, 64`).
    pub value_spans: Vec<Span>,
}

/// Where a panel value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Create argument (0-based).
    Arg(usize),
    /// An applied attached line (index in [`Object::attached`]) and the part of its value
    /// (`Cat.xy = 1, 2`: 0 is x, 1 is y).
    Line(usize, usize),
    /// The class body.
    Class,
    /// Not set: the default.
    Default,
}

/// Why a value is locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockReason {
    /// Its source is code, or an opaque line changes it.
    Code,
    /// A later object of a name group (§2.4).
    Group,
    /// The name is not an identifier, so it cannot have property lines.
    Name,
}

/// A panel value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Lit(Lit),
    Locked { line: u32, reason: LockReason },
}

/// An object the editor shows (§2.1).
#[derive(Clone, Debug)]
pub struct Object {
    pub index: usize,
    pub kind: Kind,
    pub class: Option<String>,
    /// `GameObject` or `Text`.
    pub base: &'static str,
    pub name: String,
    /// The name is an identifier (it can have property lines).
    pub ident: bool,
    /// Index of the create statement in the module body.
    pub stmt: usize,
    pub span: Span,
    pub args: Vec<Arg>,
    pub first_line: u32,
    pub last_line: u32,
    pub attached: Vec<Attached>,
    /// Panel values with their sources (keys: `x`, `y`, `width`, `height`, `radius`,
    /// `scale`, `text`, `color`, `picture`, `rotation`, `alpha`, `visible`, `flipX`,
    /// `type`, `fixed`, `collision`, `sensor`).
    pub values: BTreeMap<&'static str, (Value, Source)>,
    /// Objects with this literal name in the scene script (shown and hidden).
    pub group: usize,
    /// No create with this name comes earlier in the file.
    pub group_first: bool,
    pub fixed: bool,
    pub fixed_locked: bool,
    /// The required `init` parameters of a class object without values in the call.
    pub missing_init: Vec<String>,
    /// A Text whose text is an f-string: its literal parts and the code in braces
    /// (`Score: {points}`), for the preview.
    pub code_text: Option<String>,
}

impl Object {
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key).map(|(v, _)| v)
    }

    pub fn source(&self, key: &str) -> Option<Source> {
        self.values.get(key).map(|(_, s)| *s)
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        match self.value(key) {
            Some(Value::Lit(l)) => l.num(),
            _ => None,
        }
    }

    pub fn is_locked(&self, key: &str) -> bool {
        matches!(self.value(key), Some(Value::Locked { .. }))
    }

    /// The properties to set on the preview node, in run-time order: class body (parents
    /// first), create arguments, applied attached lines (first object of a name only).
    pub fn preview_props(&self, classes: &[ClassSummary]) -> Vec<(String, Lit)> {
        let mut out = Vec::new();
        if let Some(class) = &self.class {
            for (prop, value) in class_props(classes, class) {
                if let Some(v) = value {
                    out.push((prop, v));
                }
            }
        }
        let arg = |i: usize| self.args.get(i).and_then(|a| a.lit.clone());
        let num = |i: usize| arg(i).and_then(|l| l.num());
        let x = num(1).unwrap_or(0.0);
        let y = num(2).unwrap_or(0.0);
        out.push(("x".to_owned(), Lit::Num(x)));
        out.push(("y".to_owned(), Lit::Num(y)));
        match self.kind {
            Kind::Square => {
                if let (Some(w), Some(h)) = (num(3), num(4)) {
                    out.push(("size".to_owned(), Lit::Pair([w.max(0.0), h.max(0.0)])));
                }
                out.push(("shape".to_owned(), Lit::Str("Square".to_owned())));
            }
            Kind::Circle => {
                if let Some(r) = num(3) {
                    let d = (r * 2.0).max(0.0);
                    out.push(("size".to_owned(), Lit::Pair([d, d])));
                }
                out.push(("shape".to_owned(), Lit::Str("Circle".to_owned())));
            }
            Kind::Text => {
                if let Some(s) = num(3) {
                    out.push(("scale".to_owned(), Lit::Num(s)));
                }
                if let Some(Lit::Color(c, f)) = arg(4) {
                    out.push(("color".to_owned(), Lit::Color(c, f)));
                }
                match self.args.get(5) {
                    Some(Arg {
                        lit: Some(Lit::Str(s)),
                        ..
                    }) => out.push(("text".to_owned(), Lit::Str(s.clone()))),
                    _ => {
                        if let Some(t) = &self.code_text {
                            out.push(("text".to_owned(), Lit::Str(t.clone())));
                        }
                    }
                }
            }
            Kind::Picture => {
                if let Some(Lit::Picture(p)) = arg(3) {
                    out.push(("texture".to_owned(), Lit::Picture(p)));
                }
                if let (Some(w), Some(h)) = (num(4), num(5)) {
                    out.push(("size".to_owned(), Lit::Pair([w, h])));
                }
            }
            Kind::Scroll => {
                if let (Some(w), Some(h)) = (num(3), num(4)) {
                    out.push(("size".to_owned(), Lit::Pair([w.max(0.0), h.max(0.0)])));
                }
            }
            Kind::Joystick => {
                if let (Some(w), Some(h)) = (num(3), num(4)) {
                    out.push(("size".to_owned(), Lit::Pair([w.max(0.0), h.max(0.0)])));
                }
                if let Some(r) = num(5) {
                    out.push(("radius".to_owned(), Lit::Num(r.max(0.0))));
                }
            }
            Kind::Class => {}
        }
        if self.group_first {
            for a in &self.attached {
                if let Some(applied) = &a.applied {
                    out.push((applied.prop.clone(), applied.value.clone()));
                }
            }
        }
        out
    }
}

/// A `create.*` call that is not shown (§2.5).
#[derive(Clone, Debug, PartialEq)]
pub struct Hidden {
    pub line: u32,
    pub reason: String,
    /// The literal name, if the call has one.
    pub name: Option<String>,
}

/// One camera line (`camera.x = 0`).
#[derive(Clone, Debug)]
pub struct CameraLine {
    pub stmt: usize,
    pub prop: &'static str,
    pub value: Option<f64>,
    pub value_span: Span,
    pub span: Span,
}

/// The scene's camera (§2.6).
#[derive(Clone, Debug, Default)]
pub struct Camera {
    pub present: bool,
    pub locked: bool,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub lines: Vec<CameraLine>,
}

impl Camera {
    pub fn line(&self, prop: &str) -> Option<&CameraLine> {
        self.lines.iter().find(|l| l.prop == prop)
    }
}

/// A class of the project as the editor needs it.
#[derive(Clone, Debug)]
pub struct ClassSummary {
    pub name: String,
    pub file: String,
    pub extends: Option<String>,
    /// Literal property lines of the class body (`None`: code), in order.
    pub props: Vec<(String, Option<Lit>)>,
    /// `init` parameters without a default.
    pub init_required: Vec<String>,
    pub line: u32,
}

/// An object placed in the scene's `.mscn` file.
#[derive(Clone, Debug, PartialEq)]
pub struct MscnObject {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// Whether the scene script could be read.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Ok,
    ParseError(SyntaxError),
    NoScript,
    /// The script cannot be read (missing, not UTF-8 text).
    Unreadable(String),
}

/// What kind of top-level statement each module statement is (for edits).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Top {
    /// The create line of shown object `i`.
    Object(usize),
    /// An attached line of shown object `i`.
    Attached(usize),
    Camera,
    /// `func`, handler, `class`, `import`, `from ... import`.
    Decl,
    /// `var`/`const`/`global`/plain assignment without a call: the names it binds.
    Plain(Vec<String>),
    /// Anything else (a barrier for moves).
    Other,
}

/// The scene code: everything the scene editor shows.
#[derive(Clone, Debug)]
pub struct SceneCode {
    pub scene: String,
    pub script: Option<String>,
    pub status: Status,
    pub design: [u32; 2],
    pub stretch: Stretch,
    /// `display.orientation`: an `Auto` game's design size turns with the phone, so the
    /// editor offers a portrait/landscape frame (`docs/m15.1.md` §7).
    pub orientation: Orientation,
    pub objects: Vec<Object>,
    pub hidden: Vec<Hidden>,
    pub camera: Camera,
    pub classes: Vec<ClassSummary>,
    pub mscn_file: Option<String>,
    pub mscn: Vec<MscnObject>,
    pub pictures: Vec<String>,
    /// The project's `.mcol` files (the Collision choice, `docs/collision-editor.md` §6).
    pub collisions: Vec<String>,
    pub(crate) parsed: Option<Script>,
    pub(crate) top: Vec<Top>,
    /// Every create with a literal name: the name, the call's span, the name literal's span.
    pub(crate) named_creates: Vec<(String, Span, Span)>,
}

impl SceneCode {
    /// The scroll each shown object is a member of (by object index; `docs/m15.1.md` §6,
    /// §11): the first scroll (in file order) whose literal `objects` list names it. Objects
    /// a scroll cannot hold (another scroll, a joystick, an object with a body type) and the
    /// scroll itself are never members, like in the engine. A scroll whose `objects` is
    /// code (locked) has no members here.
    pub fn scroll_members(&self) -> Vec<Option<usize>> {
        let len = self.objects.iter().map(|o| o.index + 1).max().unwrap_or(0);
        let mut member_of = vec![None; len];
        for s in self.objects.iter().filter(|o| o.base == "Scroll") {
            let Some(Value::Lit(Lit::Names(names))) = s.value("objects") else {
                continue;
            };
            for o in &self.objects {
                if o.index == s.index || !names.contains(&o.name) || !can_be_member(o) {
                    continue;
                }
                if let Some(slot) = member_of.get_mut(o.index) {
                    slot.get_or_insert(s.index);
                }
            }
        }
        member_of
    }
}

/// An object a scroll may hold: not a scroll, not a joystick, no physics body.
pub(super) fn can_be_member(o: &Object) -> bool {
    !matches!(o.base, "Scroll" | "Joystick")
        && !matches!(o.value("type"), Some(Value::Lit(Lit::Body(_))))
}

/// The `create` members that a project class of the same name cannot take over.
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
    // `create.Group(...)` makes a group, not an object (`docs/m16.md` §6.7).
    "Group",
    "group",
];

/// The kind a built-in `create` member makes, written Capitalized or all lowercase
/// (`Square`/`square`, `docs/m15.1.md` §4). The spelling in the file is never changed.
pub(crate) fn builtin_kind(word: &str) -> Option<Kind> {
    Some(match word {
        "Square" | "square" => Kind::Square,
        "Circle" | "circle" => Kind::Circle,
        "Text" | "text" => Kind::Text,
        "Picture" | "picture" => Kind::Picture,
        "Scroll" | "scroll" => Kind::Scroll,
        "Joystick" | "joystick" => Kind::Joystick,
        _ => return None,
    })
}

/// The callee as a dotted path (`create.class.Player` → `["create", "class", "Player"]`).
pub(crate) fn callee_path(e: &Expr) -> Option<Vec<&str>> {
    match &e.kind {
        ExprKind::Name(n) => Some(vec![n.as_str()]),
        ExprKind::Field { object, name } => {
            let mut path = callee_path(object)?;
            path.push(name.name.as_str());
            Some(path)
        }
        _ => None,
    }
}

/// The name at the start of a member chain (`Cat` in `Cat.texture.scale`, `Cat.jump(1)`)
/// and its span.
pub(crate) fn leftmost_name(e: &Expr) -> Option<(&str, Span)> {
    match &e.kind {
        ExprKind::Name(n) => Some((n.as_str(), e.span)),
        ExprKind::Field { object, .. } | ExprKind::Index { object, .. } => leftmost_name(object),
        ExprKind::Call { callee, .. } => leftmost_name(callee),
        _ => None,
    }
}

/// `Cat.texture.scale` → (`Cat`, `texture.scale`) when the chain is only names.
fn property_target(e: &Expr) -> Option<(&str, Span, String)> {
    let path = callee_path(e)?;
    if path.len() < 2 {
        return None;
    }
    let (name, span) = leftmost_name(e)?;
    Some((name, span, path[1..].join(".")))
}

/// A create call: what it makes and what is wrong with it for the editor.
pub(crate) struct CreateCall<'a> {
    pub kind: Kind,
    pub class: Option<String>,
    pub args: &'a [Expr],
    /// Why the editor cannot show it even at the top level.
    pub problem: Option<String>,
}

/// Recognizes `create.Square(...)` and friends (`classes`: the project's class names).
pub(crate) fn create_call<'a>(e: &'a Expr, classes: &[String]) -> Option<CreateCall<'a>> {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let path = callee_path(callee)?;
    let is_class = |n: &str| classes.iter().any(|c| c == n);
    let (kind, class) = match path.as_slice() {
        [
            "create",
            "shape",
            k @ ("Square" | "square" | "Circle" | "circle"),
        ] => (builtin_kind(k)?, None),
        ["create", "class", c] => (Kind::Class, Some((*c).to_owned())),
        ["create", k] if builtin_kind(k).is_some() => {
            let kind = builtin_kind(k)?;
            // A class named like the kind in either spelling makes `create.k` unclear.
            let capitalized = kind.as_str();
            if is_class(k) || is_class(capitalized) {
                return Some(CreateCall {
                    kind,
                    class: None,
                    args,
                    problem: Some(t!(SceneReadKindAndClass, name = k)),
                });
            }
            (kind, None)
        }
        ["create", c] if !CREATE_MEMBERS.contains(c) && is_class(c) => {
            (Kind::Class, Some((*c).to_owned()))
        }
        _ => return None,
    };
    let mut problem = None;
    if let Some(c) = &class {
        if !is_class(c) {
            problem = Some(t!(SceneReadNoClass, name = c));
        }
    }
    let count_ok = match kind {
        Kind::Square => args.len() == 5,
        Kind::Circle => args.len() == 4,
        Kind::Text => args.len() == 6,
        Kind::Picture => args.len() == 4 || args.len() == 6,
        Kind::Scroll => args.len() == 5,
        Kind::Joystick => args.len() == 6,
        Kind::Class => args.len() >= 3,
    };
    if !count_ok && problem.is_none() {
        problem = Some(t!(SceneReadWrongArgCount));
    }
    Some(CreateCall {
        kind,
        class,
        args,
        problem,
    })
}

/// Reads every class of the project (files that do not parse are left out).
pub(crate) fn read_classes(sources: &Sources) -> Vec<ClassSummary> {
    let mut out = Vec::new();
    for (path, full) in &sources.files {
        let Ok(script) = parse_script(path, full) else {
            continue;
        };
        for stmt in &script.module.body {
            let StmtKind::Class(class) = &stmt.kind else {
                continue;
            };
            let mut props = Vec::new();
            let mut init_required = Vec::new();
            for m in &class.members {
                match m {
                    ClassMember::Field {
                        name, value, form, ..
                    } if *form != FieldForm::Var && is_property(&name.name) => {
                        let lit = value
                            .as_ref()
                            .and_then(|v| lit::property_value(&name.name, std::slice::from_ref(v)));
                        props.push((name.name.clone(), lit));
                    }
                    ClassMember::Method { name, func } if name.name == "init" => {
                        init_required = func
                            .params
                            .iter()
                            .filter(|p| p.default.is_none())
                            .map(|p| p.name.name.clone())
                            .collect();
                    }
                    _ => {}
                }
            }
            out.push(ClassSummary {
                name: class.name.name.clone(),
                file: path.clone(),
                extends: class
                    .extends
                    .as_ref()
                    .and_then(|t| t.path.last())
                    .map(|i| i.name.clone()),
                props,
                init_required,
                line: stmt.span.line,
            });
        }
    }
    out
}

/// The class-body properties of `class` with those of its parents first.
pub(crate) fn class_props(classes: &[ClassSummary], class: &str) -> Vec<(String, Option<Lit>)> {
    let mut chain = Vec::new();
    let mut current = Some(class.to_owned());
    while let Some(name) = current.take() {
        if chain.len() > 64 {
            break;
        }
        let Some(c) = classes.iter().find(|c| c.name == name) else {
            break;
        };
        chain.push(c);
        current = c.extends.clone();
    }
    chain
        .iter()
        .rev()
        .flat_map(|c| c.props.iter().cloned())
        .collect()
}

/// `GameObject` or `Text`: the engine base of a class.
pub(crate) fn class_base(classes: &[ClassSummary], class: &str) -> &'static str {
    let mut current = Some(class.to_owned());
    for _ in 0..64 {
        let Some(name) = current.take() else { break };
        if name == "Text" {
            return "Text";
        }
        if name == "Scroll" {
            return "Scroll";
        }
        if name == "Joystick" {
            return "Joystick";
        }
        current = classes
            .iter()
            .find(|c| c.name == name)
            .and_then(|c| c.extends.clone());
    }
    "GameObject"
}

/// A property of engine objects (`GameObject`, `Text`, `Scroll` or `Joystick`).
pub(crate) fn is_property(name: &str) -> bool {
    thread_local! {
        static REGISTRY: ClassRegistry = ClassRegistry::builtin();
    }
    REGISTRY.with(|r| {
        [
            ClassRegistry::TEXT,
            ClassRegistry::SCROLL,
            ClassRegistry::JOYSTICK,
        ]
        .into_iter()
        .any(|c| r.property(c, name).is_some_and(|(_, info)| !info.read_only))
            || name == "xy"
    })
}

/// The registry class of an object's base (`GameObject`, `Text` or `Scroll`).
pub(crate) fn base_class(base: &str) -> ClassId {
    match base {
        "Text" => ClassRegistry::TEXT,
        "Scroll" => ClassRegistry::SCROLL,
        "Joystick" => ClassRegistry::JOYSTICK,
        _ => ClassRegistry::GAME_OBJECT,
    }
}

fn has_property(base: &str, name: &str) -> bool {
    thread_local! {
        static REGISTRY: ClassRegistry = ClassRegistry::builtin();
    }
    let class = base_class(base);
    name == "xy"
        || REGISTRY.with(|r| {
            r.property(class, name)
                .is_some_and(|(_, info)| !info.read_only && info.name != "name")
        })
}

/// The panel values a property line changes.
fn panel_keys(prop: &str, kind: Kind) -> &'static [&'static str] {
    match prop {
        "x" => &["x"],
        "y" => &["y"],
        "xy" => &["x", "y"],
        "size" if kind == Kind::Circle => &["radius"],
        "size" => &["width", "height"],
        "scale" => &["scale"],
        "texture" => &["picture"],
        "color" | "color.r" | "color.g" | "color.b" | "color.a" => &["color"],
        "rotation" => &["rotation"],
        "alpha" => &["alpha"],
        "visible" => &["visible"],
        "flipX" => &["flipX"],
        "type" => &["type"],
        "text" => &["text"],
        "fixed" => &["fixed"],
        // The Collision choice (`docs/collision-editor.md` §6): both lines set it.
        "collision" | "body.shape" => &["collision"],
        "body.sensor" => &["sensor"],
        "objects" => &["objects"],
        "direction" => &["direction"],
        "deadzone" => &["deadzone"],
        "momentum" => &["momentum"],
        "radius" if kind == Kind::Joystick => &["radius"],
        "knob.color" => &["knob.color"],
        "knob.texture" => &["knob.picture"],
        "knob.size" => &["knob.size"],
        _ => &[],
    }
}

/// True if `key` of an object of `kind` lives in a property line (not in the create call).
pub(crate) fn is_line_value(kind: Kind, key: &str) -> bool {
    match (kind, key) {
        (
            _,
            "rotation" | "alpha" | "visible" | "flipX" | "type" | "fixed" | "collision" | "sensor",
        ) => true,
        (Kind::Text, "color" | "text" | "scale") => false,
        (Kind::Picture, "picture" | "width" | "height") => false,
        (Kind::Square, "width" | "height") => false,
        (Kind::Circle, "radius") => false,
        (Kind::Scroll, "width" | "height") => false,
        (Kind::Joystick, "width" | "height" | "radius") => false,
        (
            _,
            "objects" | "direction" | "deadzone" | "momentum" | "knob.color" | "knob.picture"
            | "knob.size",
        ) => true,
        (Kind::Class, "width" | "height" | "text" | "scale") => true,
        (_, "color" | "picture") => true,
        _ => false,
    }
}

/// The defaults of line values (§4.3 "back to the default").
pub(crate) fn default_value(key: &str) -> Option<Lit> {
    Some(match key {
        "rotation" => Lit::Num(0.0),
        "alpha" => Lit::Num(100.0),
        "visible" => Lit::Bool(true),
        "flipX" => Lit::Bool(false),
        "type" => Lit::Nil,
        "picture" => Lit::Nil,
        "fixed" => Lit::Bool(false),
        // Automatic (`body.shape = "auto"`).
        "collision" => Lit::Nil,
        "sensor" => Lit::Bool(false),
        "color" => Lit::Color(Color::WHITE, ColorForm::Rgb),
        "scale" => Lit::Num(1.0),
        "objects" => Lit::Names(Vec::new()),
        "direction" => Lit::Word("vertical".to_owned()),
        "deadzone" => Lit::Num(crate::scroll::DEFAULT_DEADZONE),
        "momentum" => Lit::Bool(true),
        "knob.color" => Lit::Color(
            Color {
                a: crate::joystick::KNOB_ALPHA,
                ..Color::WHITE
            },
            ColorForm::Rgba,
        ),
        "knob.picture" => Lit::Nil,
        "knob.size" => Lit::Nil,
        _ => return None,
    })
}

/// [`default_value`] for an object of `kind`: a joystick's `type` is `fixed` and its base
/// is a translucent white.
pub(crate) fn default_value_of(kind: Kind, base: &str, key: &str) -> Option<Lit> {
    if kind == Kind::Joystick || base == "Joystick" {
        match key {
            "type" => return Some(Lit::Word("fixed".to_owned())),
            "color" => {
                return Some(Lit::Color(
                    Color {
                        a: crate::joystick::BASE_ALPHA,
                        ..Color::WHITE
                    },
                    ColorForm::Rgba,
                ));
            }
            _ => {}
        }
    }
    default_value(key)
}

/// The panel keys of a kind (besides `x`, `y`).
pub(crate) fn panel_keys_of(kind: Kind, base: &str) -> Vec<&'static str> {
    let mut keys = vec!["x", "y"];
    match kind {
        Kind::Square => keys.extend(["width", "height", "color", "picture"]),
        Kind::Circle => keys.extend(["radius", "color", "picture"]),
        Kind::Text => keys.extend(["scale", "color", "text"]),
        Kind::Picture => keys.extend(["picture", "width", "height", "color"]),
        Kind::Scroll => keys.extend([
            "width",
            "height",
            "color",
            "picture",
            "objects",
            "direction",
            "deadzone",
            "momentum",
        ]),
        Kind::Joystick => keys.extend([
            "width",
            "height",
            "radius",
            "color",
            "picture",
            "deadzone",
            "knob.color",
            "knob.picture",
            "knob.size",
        ]),
        Kind::Class => {
            keys.extend(["width", "height", "color", "picture"]);
            if base == "Text" {
                keys.extend(["text", "scale"]);
            }
        }
    }
    keys.extend(["rotation", "alpha", "visible", "flipX", "type", "fixed"]);
    // A joystick's `type` is how it moves; it has no physics body.
    if kind != Kind::Joystick && base != "Joystick" {
        keys.extend(["collision", "sensor"]);
    }
    keys
}

/// The Collision choice the class body of `class` (and its parents) makes (`Nil`: none,
/// or Automatic).
pub(crate) fn class_collision(classes: &[ClassSummary], class: Option<&str>) -> Lit {
    let mut choice = Lit::Nil;
    let mut file = None;
    if let Some(class) = class {
        for (prop, value) in class_props(classes, class) {
            if matches!(prop.as_str(), "collision" | "body.shape") {
                // A computed class value counts as a choice (it is not Automatic for sure).
                let value = value.unwrap_or_else(|| Lit::Str("box".to_owned()));
                choice = collision_after(&choice, &mut file, &prop, &value);
            }
        }
    }
    choice
}

/// The Collision choice after one `collision` or `body.shape` line (or class-body line),
/// given the choice before it and the last collision file set (`docs/collision-editor.md`
/// §3.1, §6): Automatic is `Nil`, a file is [`Lit::Collision`], other `body.shape` values
/// are texts. `body.shape = "collision"` shows the file it switches back to.
pub(crate) fn collision_after(prev: &Lit, file: &mut Option<Lit>, prop: &str, value: &Lit) -> Lit {
    match (prop, value) {
        ("collision", Lit::Collision(_)) => {
            *file = Some(value.clone());
            value.clone()
        }
        // `collision = nil` sets body.shape back to "auto" only when it was "collision".
        ("collision", _) => {
            *file = None;
            match prev {
                Lit::Collision(_) => Lit::Nil,
                other => other.clone(),
            }
        }
        (_, Lit::Str(s)) if s == "auto" => Lit::Nil,
        (_, Lit::Str(s)) if s == "collision" => file.clone().unwrap_or_else(|| value.clone()),
        (_, v) => v.clone(),
    }
}

/// Reads the scene `scene` of the project.
pub fn read_scene(
    vfs: &dyn Vfs,
    manifest: &Manifest,
    sources: &Sources,
    scene: &str,
) -> Result<SceneCode, String> {
    let entry = manifest
        .scene(scene)
        .ok_or_else(|| t!(SceneReadNoScene, scene = scene, file = MANIFEST_FILE))?;
    let classes = read_classes(sources);
    let mut code = SceneCode {
        scene: scene.to_owned(),
        script: entry.script.as_ref().map(|p| p.as_str().to_owned()),
        status: Status::NoScript,
        design: [manifest.display.width, manifest.display.height],
        stretch: manifest.display.stretch,
        orientation: manifest.display.orientation,
        objects: Vec::new(),
        hidden: Vec::new(),
        camera: Camera {
            zoom: 1.0,
            ..Camera::default()
        },
        classes,
        mscn_file: entry.file.as_ref().map(|p| p.as_str().to_owned()),
        mscn: Vec::new(),
        pictures: crate::script::list_project_files(vfs, &["png", "jpg", "jpeg"]),
        collisions: crate::script::list_project_files(vfs, &["mcol"]),
        parsed: None,
        top: Vec::new(),
        named_creates: Vec::new(),
    };
    if let Some(file) = &entry.file {
        code.mscn = read_mscn(vfs, file);
    }
    let Some(script) = code.script.clone() else {
        return Ok(code);
    };
    let Some(full) = sources.files.get(&script) else {
        code.status = Status::Unreadable(t!(SceneReadScriptMissing, script = &script));
        return Ok(code);
    };
    match parse_script(&script, full) {
        Ok(parsed) => {
            code.status = Status::Ok;
            analyze(&mut code, parsed);
        }
        Err(e) => code.status = Status::ParseError(e),
    }
    Ok(code)
}

fn read_mscn(vfs: &dyn Vfs, file: &ResPath) -> Vec<MscnObject> {
    let Ok(text) = vfs.read_to_string(file) else {
        return Vec::new();
    };
    let Ok(desc) = parse_scene(SourceId(0), &text) else {
        return Vec::new();
    };
    desc.root
        .children
        .iter()
        .map(|n| {
            let num = |name: &str| {
                n.properties
                    .iter()
                    .find(|p| p.name == name)
                    .and_then(|p| p.value.as_f64())
                    .unwrap_or(0.0)
            };
            MscnObject {
                name: n.name.clone(),
                x: num("x"),
                y: num("y"),
            }
        })
        .collect()
}

/// Fills the objects, hidden list, camera and statement kinds from a parsed script.
fn analyze(code: &mut SceneCode, script: Script) {
    let class_names: Vec<String> = code.classes.iter().map(|c| c.name.clone()).collect();
    let body = &script.module.body;
    let text = &script.text;
    let mut top = vec![Top::Other; body.len()];
    let mut objects: Vec<Object> = Vec::new();
    // Statements that share a line with the one before or after (`a(); b()`).
    let shares = |i: usize| {
        let s = &body[i];
        let before = i > 0 && body[i - 1].span.end_line >= s.span.line;
        let after = i + 1 < body.len() && body[i + 1].span.line <= s.span.end_line;
        before || after || !text.starts_line(s.span) || !text.ends_line(s.span)
    };

    // Shown objects and their attached lines.
    let mut i = 0;
    while i < body.len() {
        let stmt = &body[i];
        let StmtKind::Expr(e) = &stmt.kind else {
            i += 1;
            continue;
        };
        let Some(call) = create_call(e, &class_names) else {
            i += 1;
            continue;
        };
        let name = call.args.first().and_then(lit::text).map(str::to_owned);
        let xy_ok = call.args.len() >= 3
            && lit::number(&call.args[1]).is_some()
            && lit::number(&call.args[2]).is_some();
        let implicit = matches!(
            &e.kind,
            ExprKind::Call {
                style: CallStyle::Implicit,
                ..
            }
        );
        let (Some(name), true, None, false, false) =
            (name, xy_ok, &call.problem, shares(i), implicit)
        else {
            i += 1;
            continue;
        };
        let index = objects.len();
        top[i] = Top::Object(index);
        let mut object = new_object(code, &script, i, &call, name, index);
        // Attached lines.
        let mut j = i + 1;
        while j < body.len() {
            let s = &body[j];
            let Some(att) = attached_line(s, j, &object) else {
                break;
            };
            if shares(j) {
                break;
            }
            top[j] = Top::Attached(index);
            object.last_line = s.span.end_line;
            object.attached.push(att);
            j += 1;
        }
        objects.push(object);
        i = j;
    }

    // Leading comments.
    for o in &mut objects {
        let mut first = o.span.line;
        while first > 1 && text.is_comment(first - 1) {
            first -= 1;
        }
        // Not into the lines of the statement before (a comment cannot be part of code).
        if o.stmt > 0 {
            first = first.max(body[o.stmt - 1].span.end_line + 1);
        }
        o.first_line = first;
    }

    // Camera lines and the other statement kinds.
    let mut camera_lines: Vec<CameraLine> = Vec::new();
    let mut camera_locked = false;
    for (k, stmt) in body.iter().enumerate() {
        if top[k] != Top::Other {
            continue;
        }
        top[k] = match &stmt.kind {
            StmtKind::Assign { targets, values } if is_camera_target(targets) => {
                let prop = match &targets[0].kind {
                    ExprKind::Field { name, .. } => match name.name.as_str() {
                        "x" => "x",
                        "y" => "y",
                        _ => "zoom",
                    },
                    _ => "zoom",
                };
                let value = match values.as_slice() {
                    [v] => lit::number(v),
                    _ => None,
                };
                if value.is_none() || shares(k) || camera_lines.iter().any(|l| l.prop == prop) {
                    camera_locked = true;
                }
                camera_lines.push(CameraLine {
                    stmt: k,
                    prop,
                    value,
                    value_span: values.first().map_or(stmt.span, |v| v.span),
                    span: stmt.span,
                });
                Top::Camera
            }
            StmtKind::Func { .. }
            | StmtKind::Handler(_)
            | StmtKind::Class(_)
            | StmtKind::Import { .. }
            | StmtKind::FromImport { .. } => Top::Decl,
            StmtKind::Var { name, .. } | StmtKind::Const { name, .. } => {
                if runs_a_call(stmt) {
                    Top::Other
                } else {
                    Top::Plain(vec![name.name.clone()])
                }
            }
            StmtKind::Global { name, .. } => {
                if runs_a_call(stmt) {
                    Top::Other
                } else {
                    Top::Plain(vec![name.name.clone()])
                }
            }
            StmtKind::Assign { targets, .. } => {
                let names: Option<Vec<String>> = targets
                    .iter()
                    .map(|t| match &t.kind {
                        ExprKind::Name(n) => Some(n.clone()),
                        _ => None,
                    })
                    .collect();
                match names {
                    Some(names) if !runs_a_call(stmt) => Top::Plain(names),
                    _ => Top::Other,
                }
            }
            _ => Top::Other,
        };
    }
    let camera = &mut code.camera;
    for l in &camera_lines {
        if let Some(v) = l.value {
            match l.prop {
                "x" => camera.x = v,
                "y" => camera.y = v,
                _ => camera.zoom = v,
            }
        }
    }
    camera.present = !camera_lines.is_empty();
    camera.locked = camera_locked;
    camera.lines = camera_lines;

    // Every create call: the hidden ones and the literal names (groups).
    let shown: Vec<Span> = objects
        .iter()
        .filter_map(|o| match &body[o.stmt].kind {
            StmtKind::Expr(x) => Some(x.span),
            _ => None,
        })
        .collect();
    let mut hidden = Vec::new();
    let mut named = Vec::new();
    {
        let mut visit = |e: &Expr, inside: Option<&str>, root: bool| {
            let Some(call) = create_call(e, &class_names) else {
                return;
            };
            let name = call.args.first().and_then(lit::text).map(str::to_owned);
            if let Some(n) = &name {
                named.push((n.clone(), e.span, call.args[0].span));
            }
            if inside.is_none() && root && shown.contains(&e.span) {
                return;
            }
            let reason = hidden_reason(&call, inside, root, e);
            hidden.push(Hidden {
                line: e.span.line,
                reason,
                name,
            });
        };
        walk_block(body, None, &mut visit);
    }
    hidden.sort_by_key(|h| h.line);
    named.sort_by_key(|(_, s, _)| (s.line, s.col));

    // Groups.
    for o in &mut objects {
        o.group = named.iter().filter(|(n, _, _)| *n == o.name).count().max(1);
        o.group_first = !named
            .iter()
            .any(|(n, s, _)| *n == o.name && (s.line, s.col) < (o.span.line, o.span.col));
    }
    for o in &mut objects {
        fill_values(o, &code.classes);
    }

    code.objects = objects;
    code.hidden = hidden;
    code.named_creates = named;
    code.top = top;
    code.parsed = Some(script);
}

fn is_camera_target(targets: &[Expr]) -> bool {
    let [t] = targets else { return false };
    let ExprKind::Field { object, name } = &t.kind else {
        return false;
    };
    matches!(&object.kind, ExprKind::Name(n) if n == "camera")
        && matches!(name.name.as_str(), "x" | "y" | "zoom")
}

fn hidden_reason(call: &CreateCall<'_>, inside: Option<&str>, root: bool, e: &Expr) -> String {
    if let Some(i) = inside {
        return t!(SceneHiddenInside, place = i);
    }
    if !root {
        return t!(SceneHiddenResultUsed);
    }
    if let Some(p) = &call.problem {
        return p.clone();
    }
    match call.args.first().map(|a| &a.kind) {
        Some(ExprKind::FString(_)) => return t!(SceneHiddenNameFstring),
        Some(ExprKind::Str(_)) => {}
        _ => return t!(SceneHiddenNameNotText),
    }
    if call.args.len() < 3
        || lit::number(&call.args[1]).is_none()
        || lit::number(&call.args[2]).is_none()
    {
        return t!(SceneHiddenXyCode);
    }
    if matches!(
        &e.kind,
        ExprKind::Call {
            style: CallStyle::Implicit,
            ..
        }
    ) {
        return t!(SceneHiddenNotACall);
    }
    t!(SceneHiddenSharesLine)
}

/// Makes the object of a shown create call (values are filled later).
fn new_object(
    code: &SceneCode,
    script: &Script,
    stmt: usize,
    call: &CreateCall<'_>,
    name: String,
    index: usize,
) -> Object {
    let span = script.module.body[stmt].span;
    let args: Vec<Arg> = call
        .args
        .iter()
        .enumerate()
        .map(|(i, a)| Arg {
            span: a.span,
            lit: arg_literal(call.kind, i, a),
        })
        .collect();
    let base = match &call.class {
        Some(c) => class_base(&code.classes, c),
        None if call.kind == Kind::Text => "Text",
        None if call.kind == Kind::Scroll => "Scroll",
        None if call.kind == Kind::Joystick => "Joystick",
        None => "GameObject",
    };
    let missing_init = match &call.class {
        Some(c) => {
            let required = code
                .classes
                .iter()
                .find(|k| k.name == *c)
                .map(|k| k.init_required.clone())
                .unwrap_or_default();
            required
                .into_iter()
                .skip(call.args.len().saturating_sub(3))
                .collect()
        }
        None => Vec::new(),
    };
    let ident = murka_lang::lexer::is_ident_start(name.chars().next().unwrap_or(' '))
        && name.chars().all(murka_lang::lexer::is_ident_continue)
        && murka_lang::token::keyword(&name).is_none();
    Object {
        index,
        kind: call.kind,
        class: call.class.clone(),
        base,
        name,
        ident,
        stmt,
        span,
        args,
        first_line: span.line,
        last_line: span.end_line,
        attached: Vec::new(),
        values: BTreeMap::new(),
        group: 1,
        group_first: true,
        fixed: false,
        fixed_locked: false,
        missing_init,
        code_text: match (call.kind, call.args.get(5).map(|a| &a.kind)) {
            (Kind::Text, Some(ExprKind::FString(parts))) => Some(
                parts
                    .iter()
                    .map(|p| match p {
                        murka_lang::ast::FStringPart::Text(t) => t.clone(),
                        murka_lang::ast::FStringPart::Expr(e) => {
                            format!("{{{}}}", script.text.slice(e.span))
                        }
                    })
                    .collect(),
            ),
            (Kind::Text, Some(e)) if !matches!(e, ExprKind::Str(_)) => call
                .args
                .get(5)
                .map(|a| format!("{{{}}}", script.text.slice(a.span))),
            _ => None,
        },
    }
}

/// The literal of create argument `i` (0-based) of a `kind` call.
fn arg_literal(kind: Kind, i: usize, a: &Expr) -> Option<Lit> {
    match (kind, i) {
        (_, 0) => lit::text(a).map(|t| Lit::Str(t.to_owned())),
        (Kind::Text, 4) => lit::color(a).map(|(c, f)| Lit::Color(c, f)),
        (Kind::Text, 5) => lit::text(a).map(|t| Lit::Str(t.to_owned())),
        (Kind::Picture, 3) => match lit::text(a) {
            Some(t) => Some(Lit::Picture(t.to_owned())),
            None => lit::load_texture(a).map(|(p, _)| Lit::Picture(p.to_owned())),
        },
        (Kind::Class, i) if i >= 3 => match &a.kind {
            ExprKind::Nil => Some(Lit::Nil),
            ExprKind::Str(s) => Some(Lit::Str(s.clone())),
            ExprKind::Bool(b) => Some(Lit::Bool(*b)),
            _ => lit::number(a).map(Lit::Num),
        },
        _ => lit::number(a).map(Lit::Num),
    }
}

/// An attached line of `object` (§2.1), or `None` when `stmt` does not start with the
/// object's name.
fn attached_line(stmt: &Stmt, index: usize, object: &Object) -> Option<Attached> {
    if !object.ident {
        return None;
    }
    let lead = match &stmt.kind {
        StmtKind::Assign { targets, .. } => targets.first().and_then(leftmost_name),
        StmtKind::CompoundAssign { target, .. } => leftmost_name(target),
        StmtKind::Tween { object, .. } => leftmost_name(object),
        StmtKind::Expr(e) => leftmost_name(e),
        _ => None,
    };
    let (name, name_span) = lead?;
    if name != object.name {
        return None;
    }
    let mut att = Attached {
        stmt: index,
        span: stmt.span,
        name_span,
        applied: None,
        locks: Vec::new(),
    };
    match &stmt.kind {
        StmtKind::Assign { targets, values } if targets.len() == 1 => {
            if let Some((_, _, prop)) = property_target(&targets[0]) {
                let value = has_property(object.base, &prop)
                    .then(|| lit::property_value(&prop, values))
                    .flatten()
                    .filter(|v| convertible(object.base, &prop, v));
                match value {
                    Some(value) => {
                        att.applied = Some(Applied {
                            prop,
                            value,
                            value_spans: values.iter().map(|v| v.span).collect(),
                        })
                    }
                    None => att.locks = panel_keys(&prop, object.kind).to_vec(),
                }
            }
        }
        StmtKind::Assign { targets, .. } => {
            for t in targets {
                if let Some((n, _, prop)) = property_target(t) {
                    if n == object.name {
                        att.locks.extend(panel_keys(&prop, object.kind));
                    }
                }
            }
        }
        StmtKind::CompoundAssign { target, .. } => {
            if let Some((_, _, prop)) = property_target(target) {
                att.locks = panel_keys(&prop, object.kind).to_vec();
            }
        }
        StmtKind::Tween {
            object: o,
            property,
            ..
        } => {
            let mut prop = property_target(o).map(|(_, _, p)| p).unwrap_or_default();
            if prop.is_empty() {
                prop = property.name.clone();
            } else {
                prop = format!("{prop}.{}", property.name);
            }
            att.locks = panel_keys(&prop, object.kind).to_vec();
        }
        _ => {}
    }
    Some(att)
}

/// The registry accepts the literal for the property (`Cat.alpha = "x"` is code that fails).
fn convertible(base: &str, prop: &str, value: &Lit) -> bool {
    if prop == "xy" {
        return matches!(value, Lit::Pair(_));
    }
    thread_local! {
        static REGISTRY: ClassRegistry = ClassRegistry::builtin();
    }
    let class = base_class(base);
    REGISTRY.with(|r| {
        r.property(class, prop)
            .is_some_and(|(_, info)| info.convert(&value.to_data()).is_ok())
    })
}

/// The panel values of an object: the last applied line, else the create argument, else
/// the class body, else the default; then the locks.
fn fill_values(o: &mut Object, classes: &[ClassSummary]) {
    let mut values: BTreeMap<&'static str, (Value, Source)> = BTreeMap::new();
    let lit_of = |o: &Object, i: usize| -> (Value, Source) {
        match o.args.get(i) {
            Some(a) => match &a.lit {
                Some(l) => (Value::Lit(l.clone()), Source::Arg(i)),
                None => (
                    Value::Locked {
                        line: a.span.line,
                        reason: LockReason::Code,
                    },
                    Source::Arg(i),
                ),
            },
            None => (Value::Lit(Lit::Nil), Source::Default),
        }
    };
    // Class body values.
    // The Collision choice is made by two kinds of lines, in order.
    let mut collision = Lit::Nil;
    let mut collision_file: Option<Lit> = None;
    if let Some(class) = &o.class {
        for (prop, value) in class_props(classes, class) {
            for (part, key) in panel_keys(&prop, o.kind).iter().enumerate() {
                let v = match &value {
                    Some(l) if *key == "collision" => {
                        collision = collision_after(&collision, &mut collision_file, &prop, l);
                        Value::Lit(collision.clone())
                    }
                    Some(l) => Value::Lit(part_of(l, part, key)),
                    None => Value::Locked {
                        line: classes
                            .iter()
                            .find(|c| c.name == *class)
                            .map_or(0, |c| c.line),
                        reason: LockReason::Code,
                    },
                };
                values.insert(key, (v, Source::Class));
            }
        }
    }
    values.insert("x", lit_of(o, 1));
    values.insert("y", lit_of(o, 2));
    match o.kind {
        Kind::Square => {
            values.insert("width", lit_of(o, 3));
            values.insert("height", lit_of(o, 4));
        }
        Kind::Circle => {
            values.insert("radius", lit_of(o, 3));
        }
        Kind::Text => {
            values.insert("scale", lit_of(o, 3));
            values.insert("color", lit_of(o, 4));
            values.insert("text", lit_of(o, 5));
        }
        Kind::Picture => {
            values.insert("picture", lit_of(o, 3));
            if o.args.len() == 6 {
                values.insert("width", lit_of(o, 4));
                values.insert("height", lit_of(o, 5));
            }
        }
        Kind::Scroll => {
            values.insert("width", lit_of(o, 3));
            values.insert("height", lit_of(o, 4));
        }
        Kind::Joystick => {
            values.insert("width", lit_of(o, 3));
            values.insert("height", lit_of(o, 4));
            values.insert("radius", lit_of(o, 5));
        }
        Kind::Class => {}
    }
    // Applied lines (the last one wins) and opaque lines (they lock).
    let mut locks: Vec<(&'static str, u32)> = Vec::new();
    for (k, a) in o.attached.iter().enumerate() {
        if let Some(applied) = &a.applied {
            for (part, key) in panel_keys(&applied.prop, o.kind).iter().enumerate() {
                let v = if *key == "collision" {
                    collision = collision_after(
                        &collision,
                        &mut collision_file,
                        &applied.prop,
                        &applied.value,
                    );
                    collision.clone()
                } else {
                    part_of(&applied.value, part, key)
                };
                values.insert(key, (Value::Lit(v), Source::Line(k, part)));
            }
        }
        for key in &a.locks {
            locks.push((key, a.span.line));
        }
    }
    for (key, line) in locks {
        let source = values.get(key).map_or(Source::Default, |(_, s)| *s);
        values.insert(
            key,
            (
                Value::Locked {
                    line,
                    reason: LockReason::Code,
                },
                source,
            ),
        );
    }
    // Values not set anywhere: the defaults.
    for key in panel_keys_of(o.kind, o.base) {
        if !values.contains_key(key) {
            if let Some(d) = default_value_of(o.kind, o.base, key) {
                values.insert(key, (Value::Lit(d), Source::Default));
            }
        }
    }
    // Fixed.
    match values.get("fixed") {
        Some((Value::Lit(Lit::Bool(b)), _)) => o.fixed = *b,
        Some((Value::Locked { .. }, _)) => o.fixed_locked = true,
        _ => {}
    }
    // Line values of later group members and of names that are not identifiers.
    let reason = if !o.group_first {
        Some(LockReason::Group)
    } else if !o.ident {
        Some(LockReason::Name)
    } else {
        None
    };
    if let Some(reason) = reason {
        for key in panel_keys_of(o.kind, o.base) {
            if is_line_value(o.kind, key) && key != "fixed" {
                let source = values.get(key).map_or(Source::Default, |(_, s)| *s);
                values.insert(
                    key,
                    (
                        Value::Locked {
                            line: o.span.line,
                            reason,
                        },
                        source,
                    ),
                );
            }
        }
    }
    o.values = values;
}

/// Part `part` of a value for panel key `key` (`xy` → x or y, `size` → width or height or
/// radius).
fn part_of(value: &Lit, part: usize, key: &str) -> Lit {
    match (value, key) {
        (Lit::Pair([a, _]), "radius") => Lit::Num(a / 2.0),
        (Lit::Pair(p), _) => Lit::Num(p[part.min(1)]),
        (Lit::Nil, "width" | "height" | "radius") => Lit::Nil,
        (v, _) => v.clone(),
    }
}

/// The names `module`'s top level binds (variables, functions, classes, imports, globals):
/// they would hide an object with that name (§4.5).
pub(crate) fn module_names(module: &Module) -> Vec<String> {
    let mut out = Vec::new();
    for stmt in &module.body {
        match &stmt.kind {
            StmtKind::Var { name, .. }
            | StmtKind::Const { name, .. }
            | StmtKind::Global { name, .. }
            | StmtKind::Func { name, .. } => out.push(name.name.clone()),
            StmtKind::Class(c) => out.push(c.name.name.clone()),
            StmtKind::Import { path, alias, .. } => out.push(match alias {
                Some(a) => a.name.clone(),
                None => path
                    .rsplit('/')
                    .next()
                    .unwrap_or(path)
                    .split('.')
                    .next()
                    .unwrap_or(path)
                    .to_owned(),
            }),
            StmtKind::FromImport { names, .. } => {
                for (n, alias) in names {
                    out.push(alias.as_ref().unwrap_or(n).name.clone());
                }
            }
            StmtKind::Assign { targets, .. } => {
                for t in targets {
                    if let ExprKind::Name(n) = &t.kind {
                        out.push(n.clone());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The scenes whose script is `path`.
pub(crate) fn scenes_of_script(manifest: &Manifest, path: &str) -> Vec<String> {
    manifest
        .scenes
        .iter()
        .filter(|s| s.script.as_ref().is_some_and(|p| p.as_str() == path))
        .map(|s| s.name.clone())
        .collect()
}
