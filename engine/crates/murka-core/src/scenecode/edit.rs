//! Edit operations (`docs/scene-editor.md` §4.4): each one turns into small text edits of
//! the scene script (literal spans, whole lines), is applied, and is verified by reading the
//! scene again before the new texts are returned (§4.1).

use std::collections::BTreeMap;
use std::ops::Range;

use murka_i18n::t;
use murka_lang::token::TokenKind;
use murka_lang::{SourceId, Span};

use super::json::{Place, error_json, places_json};
use super::lit::{self, ColorForm, Lit, color_text, decimal, quoted, whole};
use super::names::{free_name, has_name_shape, name_problem, picture_name};
use super::read::{
    self, Kind, LockReason, Object, SceneCode, Script, Source, Sources, Status, Value,
    default_value_of, is_line_value, module_names,
};
use super::text::{Edit, Text, apply};
use super::{Project, order, rename};
use crate::format::syntax::Cursor;
use crate::json::Object as JsonObject;
use crate::value::{Color, DataValue};

/// Rename scope (§4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Object,
    Group,
}

/// An object copied for `paste`.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    pub kind: Kind,
    pub class: Option<String>,
    pub name: String,
    pub props: Vec<(String, DataValue)>,
    /// Panel values of the copied object that were code (not copied).
    pub locked: Vec<String>,
}

/// One edit operation, read from the data syntax (§4.4).
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Set {
        index: usize,
        name: String,
        props: Vec<(String, DataValue)>,
    },
    Add {
        kind: Kind,
        class: Option<String>,
        name: Option<String>,
        props: Vec<(String, DataValue)>,
    },
    Paste {
        object: Copied,
        x: f64,
        y: f64,
    },
    Delete {
        index: usize,
        name: String,
    },
    Order {
        index: usize,
        name: String,
        to: usize,
    },
    Rename {
        index: usize,
        name: String,
        new_name: String,
        scope: Scope,
        check: bool,
    },
    Camera {
        props: Vec<(String, DataValue)>,
    },
    CameraDelete,
}

fn field<'a>(v: &'a DataValue, key: &str) -> Option<&'a DataValue> {
    v.get(key)
}

fn need_str(v: &DataValue, key: &str) -> Result<String, String> {
    match field(v, key) {
        Some(DataValue::Str(s)) => Ok(s.clone()),
        Some(other) => Err(format!(
            "'{key}' of the operation must be a text, got {}",
            other.type_name()
        )),
        None => Err(format!("the operation has no '{key}'")),
    }
}

fn need_index(v: &DataValue, key: &str) -> Result<usize, String> {
    match field(v, key) {
        Some(DataValue::Int(i)) if *i >= 0 => usize::try_from(*i).map_err(|e| e.to_string()),
        Some(_) => Err(format!(
            "'{key}' of the operation must be a whole number of 0 or more"
        )),
        None => Err(format!("the operation has no '{key}'")),
    }
}

fn need_num(v: &DataValue, key: &str) -> Result<f64, String> {
    match field(v, key).and_then(DataValue::as_f64) {
        Some(n) => Ok(n),
        None => Err(format!("'{key}' of the operation must be a number")),
    }
}

fn props_of(v: &DataValue) -> Result<Vec<(String, DataValue)>, String> {
    match field(v, "props") {
        Some(DataValue::Map(entries)) => Ok(entries.clone()),
        None => Ok(Vec::new()),
        Some(_) => Err("'props' of the operation must be a map".to_owned()),
    }
}

/// Refuses keys an operation does not know: a misspelled key (`values:` for `props:`) would
/// otherwise be ignored and the edit would silently change nothing.
fn known_keys(v: &DataValue, what: &str, allowed: &[&str]) -> Result<(), String> {
    let DataValue::Map(entries) = v else {
        return Err(format!("{what} must be a map ({{op: \"set\", ...}})"));
    };
    match entries.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
        Some((k, _)) => Err(format!(
            "unknown key '{k}' in {what} (it takes {})",
            allowed.join(", ")
        )),
        None => Ok(()),
    }
}

/// `props` that must hold at least one value (`set`, `camera`).
fn needed_props(v: &DataValue, op: &str) -> Result<Vec<(String, DataValue)>, String> {
    match field(v, "props") {
        None => Err(format!(
            "the '{op}' operation has no 'props' (the values to change, like props: {{x: 10}})"
        )),
        Some(_) => {
            let props = props_of(v)?;
            if props.is_empty() {
                Err(format!(
                    "'props' of the '{op}' operation is empty (give the values to change, like props: {{x: 10}})"
                ))
            } else {
                Ok(props)
            }
        }
    }
}

fn kind_of(v: &DataValue) -> Result<Kind, String> {
    let k = need_str(v, "kind")?;
    Kind::parse(&k).ok_or_else(|| {
        format!("unknown kind '{k}' (use Square, Circle, Text, Picture, Scroll, Joystick or Class)")
    })
}

fn class_of(v: &DataValue) -> Option<String> {
    field(v, "class")
        .and_then(DataValue::as_str)
        .map(str::to_owned)
}

impl Op {
    /// Reads an operation written in the data syntax (`{op: "set", index: 2, ...}`).
    pub fn parse(text: &str) -> Result<Op, String> {
        let mut c = Cursor::new(SourceId(0), text)
            .map_err(|d| d.first().map_or_else(String::new, |d| d.message.clone()))?;
        while c.eat(&TokenKind::Newline) {}
        let (v, _) = c.value(None).map_err(|d| d.message)?;
        while c.eat(&TokenKind::Newline) {}
        if !c.at(&TokenKind::Eof) {
            return Err("unexpected text after the operation".to_owned());
        }
        let op = need_str(&v, "op")?;
        let allowed: &[&str] = match op.as_str() {
            "set" => &["op", "index", "name", "props"],
            "add" => &["op", "kind", "class", "name", "props"],
            "paste" => &["op", "object", "x", "y"],
            "delete" => &["op", "index", "name"],
            "order" => &["op", "index", "name", "to"],
            "rename" => &["op", "index", "name", "newName", "scope", "check"],
            "camera" => &["op", "props"],
            "cameraDelete" => &["op"],
            other => return Err(format!("unknown operation '{other}'")),
        };
        known_keys(&v, &format!("the '{op}' operation"), allowed)?;
        Ok(match op.as_str() {
            "set" => Op::Set {
                index: need_index(&v, "index")?,
                name: need_str(&v, "name")?,
                props: needed_props(&v, "set")?,
            },
            "add" => Op::Add {
                kind: kind_of(&v)?,
                class: class_of(&v),
                name: field(&v, "name")
                    .and_then(DataValue::as_str)
                    .map(str::to_owned),
                props: props_of(&v)?,
            },
            "paste" => {
                let o = field(&v, "object").ok_or("the operation has no 'object'")?;
                known_keys(
                    o,
                    "the pasted 'object'",
                    &["kind", "class", "name", "props", "locked"],
                )?;
                let locked = match field(o, "locked") {
                    Some(DataValue::List(items)) => items
                        .iter()
                        .filter_map(|i| i.as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                };
                Op::Paste {
                    object: Copied {
                        kind: kind_of(o)?,
                        class: class_of(o),
                        name: need_str(o, "name")?,
                        props: props_of(o)?,
                        locked,
                    },
                    x: need_num(&v, "x")?,
                    y: need_num(&v, "y")?,
                }
            }
            "delete" => Op::Delete {
                index: need_index(&v, "index")?,
                name: need_str(&v, "name")?,
            },
            "order" => Op::Order {
                index: need_index(&v, "index")?,
                name: need_str(&v, "name")?,
                to: need_index(&v, "to")?,
            },
            "rename" => Op::Rename {
                index: need_index(&v, "index")?,
                name: need_str(&v, "name")?,
                new_name: need_str(&v, "newName")?,
                scope: match field(&v, "scope").and_then(DataValue::as_str) {
                    None | Some("object") => Scope::Object,
                    Some("group") => Scope::Group,
                    Some(s) => return Err(format!("unknown scope '{s}' (object or group)")),
                },
                check: matches!(field(&v, "check"), Some(DataValue::Bool(true))),
            },
            "camera" => Op::Camera {
                props: needed_props(&v, "camera")?,
            },
            "cameraDelete" => Op::CameraDelete,
            other => return Err(format!("unknown operation '{other}'")),
        })
    }
}

/// The new texts of an edit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditResult {
    /// Whole new text of every changed file, by project path.
    pub files: BTreeMap<String, String>,
    /// The object to select afterwards.
    pub focus: Option<usize>,
    /// A snackbar text.
    pub note: Option<String>,
    /// `rename` with `check: true`: the places that change and those that do not.
    pub check: Option<(Vec<Place>, Vec<Place>)>,
}

impl EditResult {
    pub fn to_json(&self) -> String {
        let mut o = JsonObject::new().bool("ok", true);
        if let Some((changed, unchanged)) = &self.check {
            o = o
                .raw("changed", places_json(changed))
                .raw("unchanged", places_json(unchanged));
        } else {
            let mut files = JsonObject::new();
            for (path, text) in &self.files {
                files = files.str(path, text);
            }
            o = o.raw("files", files.build());
        }
        if let Some(f) = self.focus {
            o = o.int("focus", f as i64);
        }
        if let Some(n) = &self.note {
            o = o.str("note", n);
        }
        o.build()
    }
}

/// A refused edit.
#[derive(Clone, Debug, PartialEq)]
pub struct EditError {
    pub message: String,
    pub hints: Vec<String>,
    pub line: Option<u32>,
    /// Details for the log (verify failures).
    pub detail: Option<String>,
}

impl EditError {
    pub fn new(message: impl Into<String>) -> EditError {
        EditError {
            message: message.into(),
            hints: Vec::new(),
            line: None,
            detail: None,
        }
    }

    pub fn at(mut self, line: u32) -> EditError {
        self.line = Some(line);
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> EditError {
        self.hints.push(hint.into());
        self
    }

    pub(crate) fn unsafe_edit(detail: impl Into<String>) -> EditError {
        EditError {
            detail: Some(detail.into()),
            // The message of every refused edit whose result failed the check (§4.1.4).
            ..EditError::new(t!(SceneEditUnsafe))
        }
    }

    pub fn to_json(&self) -> String {
        error_json(&self.message, &self.hints, self.line)
    }
}

impl From<String> for EditError {
    fn from(message: String) -> EditError {
        EditError::new(message)
    }
}

/// The scene read for editing: it must parse.
pub(crate) fn editable(project: &Project, scene: &str) -> Result<SceneCode, EditError> {
    let code = project.read(scene)?;
    match &code.status {
        Status::Ok => Ok(code),
        Status::ParseError(e) => {
            let mut err = EditError::new(t!(
                SceneEditParseError,
                file = &e.file,
                line = e.line,
                message = &e.message
            ))
            .at(e.line);
            err.hints = e.hints.clone();
            Err(err.hint(t!(SceneEditFixInEditor)))
        }
        Status::NoScript => Err(EditError::new(t!(SceneEditNoScript))),
        Status::Unreadable(m) => Err(EditError::new(m.clone())),
    }
}

/// The object `index` if it still has the name `name` (§4.1.5).
pub(crate) fn target<'a>(
    code: &'a SceneCode,
    index: usize,
    name: &str,
) -> Result<&'a Object, EditError> {
    match code.objects.get(index) {
        Some(o) if o.name == name => Ok(o),
        // The stale guard (§4.1.5).
        _ => Err(EditError::new(t!(SceneEditStale))),
    }
}

pub(crate) fn script(code: &SceneCode) -> Result<(&Script, &str), EditError> {
    match (&code.parsed, &code.script) {
        (Some(s), Some(p)) => Ok((s, p.as_str())),
        _ => Err(EditError::new(t!(SceneEditNoScript))),
    }
}

pub(crate) fn run(project: &Project, scene: &str, op: &Op) -> Result<EditResult, EditError> {
    let code = editable(project, scene)?;
    match op {
        Op::Set { index, name, props } => {
            let o = target(&code, *index, name)?;
            set(project, &code, o, props)
        }
        Op::Add {
            kind,
            class,
            name,
            props,
        } => add(
            project,
            &code,
            *kind,
            class.as_deref(),
            name.as_deref(),
            props,
        ),
        Op::Paste { object, x, y } => paste(project, &code, object, *x, *y),
        Op::Delete { index, name } => {
            let o = target(&code, *index, name)?;
            delete(project, &code, o)
        }
        Op::Order { index, name, to } => {
            let o = target(&code, *index, name)?;
            order::order(project, &code, o, *to)
        }
        Op::Rename {
            index,
            name,
            new_name,
            scope,
            check,
        } => {
            let o = target(&code, *index, name)?;
            rename::rename(project, &code, o, new_name, *scope, *check)
        }
        Op::Camera { props } => camera(project, &code, props),
        Op::CameraDelete => camera_delete(project, &code),
    }
}

// ---------------------------------------------------------------------------------------
// Values

/// The panel keys an operation may set.
const KEYS: &[&str] = &[
    "x",
    "y",
    "width",
    "height",
    "radius",
    "scale",
    "text",
    "color",
    "picture",
    "rotation",
    "alpha",
    "visible",
    "flipX",
    "type",
    "fixed",
    "collision",
    "sensor",
    "objects",
    "direction",
    "deadzone",
    "momentum",
    "knob.color",
    "knob.picture",
    "knob.size",
];

fn static_key(key: &str) -> Option<&'static str> {
    KEYS.iter().copied().find(|k| *k == key)
}

/// A panel value from the operation, checked for the key.
pub(crate) fn lit_for(key: &str, v: &DataValue) -> Result<Lit, EditError> {
    let bad = |what: String| {
        Err(EditError::new(t!(
            SceneEditMustBe,
            key = key,
            what = what,
            got = v.type_name()
        )))
    };
    match key {
        "x" | "y" | "rotation" | "alpha" => match v.as_f64() {
            Some(n) => Ok(Lit::Num(n)),
            None => bad(t!(SceneWantNumber)),
        },
        "width" | "height" | "radius" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            _ => match v.as_f64() {
                Some(n) if n > 0.0 => Ok(Lit::Num(n)),
                _ => bad(t!(SceneWantNumberAbove0)),
            },
        },
        "scale" => match v.as_f64() {
            Some(n) => Ok(Lit::Num(n)),
            None => bad(t!(SceneWantNumber)),
        },
        "text" => match v {
            DataValue::Str(s) => Ok(Lit::Str(s.clone())),
            _ => bad(t!(SceneWantText)),
        },
        "objects" => match v {
            DataValue::Nil => Ok(Lit::Names(Vec::new())),
            DataValue::Str(s) => Ok(Lit::Names(vec![s.clone()])),
            DataValue::List(items) => items
                .iter()
                .map(|i| match i {
                    DataValue::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(Lit::Names)
                .map_or_else(|| bad(t!(SceneWantNames)), Ok),
            _ => bad(t!(SceneWantNames)),
        },
        // Written bare, as the user would (`docs/m15.1.md` §11).
        "direction" => match v {
            DataValue::Str(s) if crate::scroll::Direction::parse(s).is_some() => {
                Ok(Lit::Word(s.clone()))
            }
            _ => bad(t!(SceneWantDirection)),
        },
        "deadzone" => match v.as_f64() {
            Some(n) if n >= 0.0 => Ok(Lit::Num(n)),
            _ => bad(t!(SceneWantNumber0OrMore)),
        },
        "visible" | "flipX" | "fixed" | "sensor" | "momentum" => match v {
            DataValue::Bool(b) => Ok(Lit::Bool(*b)),
            _ => bad(t!(SceneWantBool)),
        },
        "picture" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            DataValue::Str(s) if !s.is_empty() => Ok(Lit::Picture(s.clone())),
            DataValue::Res(p) => Ok(Lit::Picture(p.as_str().to_owned())),
            _ => bad(t!(SceneWantPicture)),
        },
        "type" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            DataValue::Str(s) => match s.as_str() {
                "dynamic" | "static" | "kinematic" => Ok(Lit::Body(s.clone())),
                // A joystick's type ([`check_type`] says which objects take which).
                "fixed" | "following" => Ok(Lit::Word(s.clone())),
                "none" | "None" | "" => Ok(Lit::Nil),
                _ => bad(t!(SceneWantBodyType)),
            },
            _ => bad(t!(SceneWantBodyType)),
        },
        "knob.size" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            _ => match v.as_f64() {
                Some(n) if n > 0.0 => Ok(Lit::Num(n)),
                _ => bad(t!(SceneWantNumberAbove0OrNil)),
            },
        },
        "knob.picture" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            DataValue::Str(s) if !s.is_empty() => Ok(Lit::Picture(s.clone())),
            DataValue::Res(p) => Ok(Lit::Picture(p.as_str().to_owned())),
            _ => bad(t!(SceneWantPicture)),
        },
        "knob.color" => lit_for("color", v).map_err(|_| {
            EditError::new(t!(
                SceneEditMustBe,
                key = "knob.color",
                what = t!(SceneWantColor),
                got = v.type_name()
            ))
        }),
        // The Collision choice (`docs/collision-editor.md` §6): a `.mcol` path, a
        // `body.shape` word, or nil (Automatic).
        "collision" => match v {
            DataValue::Nil => Ok(Lit::Nil),
            DataValue::Res(p) => Ok(Lit::Collision(p.as_str().to_owned())),
            DataValue::Str(s) if s.to_ascii_lowercase().ends_with(".mcol") => {
                Ok(Lit::Collision(s.clone()))
            }
            DataValue::Str(s) if s == "auto" => Ok(Lit::Nil),
            DataValue::Str(s) if matches!(s.as_str(), "box" | "circle" | "texture") => {
                Ok(Lit::Str(s.clone()))
            }
            _ => bad(t!(SceneWantCollision)),
        },
        "color" => {
            let color = match v {
                DataValue::Str(s) => Color::from_hex(s),
                DataValue::List(items) => {
                    let nums: Option<Vec<f64>> = items.iter().map(DataValue::as_f64).collect();
                    nums.and_then(|n| lit::channels(&n))
                }
                DataValue::Typed(t) if t.name == "RGB" || t.name == "RGBA" => {
                    let nums: Option<Vec<f64>> = t.args.iter().map(DataValue::as_f64).collect();
                    nums.and_then(|n| lit::channels(&n))
                }
                _ => None,
            };
            match color {
                Some(c) => Ok(Lit::Color(c, ColorForm::Rgb)),
                None => bad(t!(SceneWantColor)),
            }
        }
        _ => Err(EditError::new(t!(SceneEditNotSettable, key = key))),
    }
}

/// The members written to a scroll's `objects` can be members (`docs/m15.1.md` §6): not the
/// scroll itself, not another Scroll or a Joystick, not an object with a body type.
fn check_members(code: &SceneCode, scroll: &Object, names: &[String]) -> Result<(), EditError> {
    for name in names {
        if *name == scroll.name {
            return Err(EditError::new(t!(SceneEditObjectsSelf, name = name)));
        }
        if code
            .objects
            .iter()
            .any(|x| x.name == *name && !read::can_be_member(x))
        {
            return Err(EditError::new(t!(SceneEditObjectsKind, name = name)));
        }
    }
    Ok(())
}

/// A `type` value fits the object: a joystick takes `fixed`, `dynamic` or `following`
/// (`docs/m15.1.md` §8), other objects a body type or nil.
fn check_type(kind: Kind, base: &str, l: &Lit) -> Result<(), EditError> {
    let joystick = kind == Kind::Joystick || base == "Joystick";
    let ok = match l {
        Lit::Word(w) => joystick && matches!(w.as_str(), "fixed" | "following"),
        Lit::Body(b) => !joystick || b == "dynamic",
        Lit::Nil => !joystick,
        _ => false,
    };
    if ok {
        Ok(())
    } else if joystick {
        Err(EditError::new(t!(SceneEditTypeJoystick)))
    } else {
        Err(EditError::new(t!(SceneEditTypeOther)))
    }
}

/// The value as the text will hold it (rounded as written, §4.3).
pub(crate) fn normalized(key: &str, l: &Lit) -> Lit {
    match l {
        Lit::Num(n) => Lit::Num(lit::rounded(*n, matches!(key, "scale" | "zoom"))),
        Lit::Color(c, f) => Lit::Color(lit::written_color(*c, *f), *f),
        other => other.clone(),
    }
}

/// Equal as values (numbers within rounding noise, colors without their form).
pub(crate) fn same_lit(a: &Lit, b: &Lit) -> bool {
    match (a, b) {
        (Lit::Num(x), Lit::Num(y)) => (x - y).abs() < 1e-6,
        (Lit::Color(x, _), Lit::Color(y, _)) => {
            (x.r - y.r).abs() < 1e-6
                && (x.g - y.g).abs() < 1e-6
                && (x.b - y.b).abs() < 1e-6
                && (x.a - y.a).abs() < 1e-3
        }
        (Lit::Pair(x), Lit::Pair(y)) => (x[0] - y[0]).abs() < 1e-6 && (x[1] - y[1]).abs() < 1e-6,
        _ => a == b,
    }
}

pub(crate) fn same_value(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(Value::Lit(x)), Some(Value::Lit(y))) => same_lit(x, y),
        (Some(Value::Locked { reason: r1, .. }), Some(Value::Locked { reason: r2, .. })) => {
            r1 == r2
        }
        (None, None) => true,
        _ => false,
    }
}

/// The text of a Collision choice value: a `body.shape` word is written bare
/// (`Cat.body.shape = box`, `docs/m16.md` §2.4), unless the scene script has a module-level
/// name equal to the word (then a bare word would mean that name).
fn collision_text(code: &SceneCode, value: &Lit) -> String {
    match value {
        Lit::Str(word)
            if lit::BODY_SHAPE_CHOICES.contains(&word.as_str()) && !script_declares(code, word) =>
        {
            word.clone()
        }
        _ => value_text("collision", value, None),
    }
}

/// The scene script declares `name` at its top level (`var box`, `func box()`, `box = 1`).
fn script_declares(code: &SceneCode, name: &str) -> bool {
    use murka_lang::ast::{ExprKind, StmtKind};
    let Ok((script, _)) = script(code) else {
        return false;
    };
    script.module.body.iter().any(|stmt| match &stmt.kind {
        StmtKind::Var { name: n, .. }
        | StmtKind::Const { name: n, .. }
        | StmtKind::Global { name: n, .. }
        | StmtKind::Func { name: n, .. } => n.name == name,
        StmtKind::Class(c) => c.name.name == name,
        StmtKind::Import { alias: Some(a), .. } => a.name == name,
        StmtKind::FromImport { names, .. } => names
            .iter()
            .any(|(n, alias)| alias.as_ref().unwrap_or(n).name == name),
        StmtKind::Assign { targets, .. } => targets
            .iter()
            .any(|t| matches!(&t.kind, ExprKind::Name(n) if n == name)),
        _ => false,
    })
}

/// The literal text of a value for `key` (`old`: the form to keep).
fn value_text(key: &str, l: &Lit, old: Option<&Lit>) -> String {
    match l {
        Lit::Num(n) if key == "scale" || key == "zoom" => decimal(*n),
        Lit::Num(n) => whole(*n),
        Lit::Str(s) => quoted(s),
        Lit::Bool(b) => b.to_string(),
        Lit::Nil => "nil".to_owned(),
        Lit::Body(b) => b.clone(),
        Lit::Picture(p) => format!("load.texture({})", quoted(p)),
        Lit::Collision(p) => format!("load.collision({})", quoted(p)),
        Lit::Pair([a, b]) => format!("{}, {}", whole(*a), whole(*b)),
        Lit::Word(w) => w.clone(),
        Lit::Names(names) if names.is_empty() => "nil".to_owned(),
        Lit::Names(names) => names
            .iter()
            .map(|n| quoted(n))
            .collect::<Vec<_>>()
            .join(", "),
        Lit::Color(c, _) => match old {
            Some(Lit::Color(old_c, form)) => {
                let keep = Color {
                    a: if form.has_alpha() { old_c.a } else { c.a },
                    ..*c
                };
                color_text(keep, *form)
            }
            _ => color_text(*c, ColorForm::Rgb),
        },
    }
}

/// The color as it will be written over `old` (alpha kept).
fn color_over(c: Color, old: Option<&Lit>) -> Lit {
    match old {
        Some(Lit::Color(old_c, form)) => {
            let keep = Color {
                a: if form.has_alpha() { old_c.a } else { c.a },
                ..c
            };
            Lit::Color(lit::written_color(keep, *form), *form)
        }
        _ => Lit::Color(lit::written_color(c, ColorForm::Rgb), ColorForm::Rgb),
    }
}

/// The registry property of a line value.
fn line_prop(key: &str) -> &'static str {
    match key {
        "picture" => "texture",
        "width" | "height" | "radius" => "size",
        "rotation" => "rotation",
        "alpha" => "alpha",
        "visible" => "visible",
        "flipX" => "flipX",
        "type" => "type",
        "color" => "color",
        "scale" => "scale",
        "text" => "text",
        "fixed" => "fixed",
        "sensor" => "body.sensor",
        "objects" => "objects",
        "direction" => "direction",
        "deadzone" => "deadzone",
        "momentum" => "momentum",
        "knob.color" => "knob.color",
        "knob.picture" => "knob.texture",
        "knob.size" => "knob.size",
        _ => "x",
    }
}

/// The property a line value is written to; the Collision choice writes `collision` for a
/// file and `body.shape` otherwise (`docs/collision-editor.md` §6).
fn line_prop_of(key: &str, value: &Lit) -> &'static str {
    match (key, value) {
        ("collision", Lit::Collision(_)) => "collision",
        ("collision", _) => "body.shape",
        _ => line_prop(key),
    }
}

/// The order of new property lines (§4.3); others come after.
fn line_rank(prop: &str) -> usize {
    // A scroll's `objects` comes right after its create line (`docs/m15.1.md` §11).
    [
        "objects",
        "size",
        "rotation",
        "color",
        "texture",
        "alpha",
        "visible",
        "flipX",
        "type",
        "body.shape",
        "collision",
        "body.sensor",
        "direction",
        "deadzone",
        "momentum",
        "knob.color",
        "knob.texture",
        "knob.size",
    ]
    .iter()
    .position(|p| *p == prop)
    .unwrap_or(18)
}

// ---------------------------------------------------------------------------------------
// Text helpers

/// The byte range of whole lines `first..=last` with their line breaks; for the last line
/// of a file without a final break, the break before it.
pub(crate) fn lines_range(text: &Text, first: u32, last: u32) -> Range<usize> {
    let start = text.line_start(first);
    let end = text.line_end_with_break(last);
    if !text.has_break(last) && first > 1 {
        let prev_end = text.line_end(first - 1);
        return prev_end..end;
    }
    start..end
}

/// Deletes whole lines (runs of `first..=last`); touching runs are merged so the ranges
/// never overlap.
pub(crate) fn delete_runs(text: &Text, mut runs: Vec<(u32, u32)>) -> Vec<Edit> {
    runs.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (first, last) in runs {
        match merged.last_mut() {
            Some(m) if first <= m.1 + 1 => m.1 = m.1.max(last),
            _ => merged.push((first, last)),
        }
    }
    merged
        .into_iter()
        .map(|(first, last)| Edit::delete(lines_range(text, first, last)))
        .collect()
}

/// Inserts `lines` after line `after` (each ends with the file's line ending; a missing
/// final line break is added first).
pub(crate) fn insert_after(text: &Text, after: u32, lines: &[String]) -> Edit {
    let eol = text.eol();
    let at = text.line_end_with_break(after);
    let mut out = String::new();
    if !text.has_break(after) {
        out.push_str(eol);
    }
    for l in lines {
        out.push_str(l);
        out.push_str(eol);
    }
    Edit::insert(at, out)
}

/// Where new blocks go (§4.3): after the last object block or camera line, else before the
/// first top-level `func`/handler/`class`/`every` block (with a blank line after), else at
/// the end of the file. Handlers without `func` (`pressed("A") ... end`) parse to the same
/// `Handler` node; an `every` block is code that runs later too, so objects go above it.
pub(crate) fn insert_block(code: &SceneCode, script: &Script, lines: &[String]) -> Edit {
    let text = &script.text;
    let last = code
        .objects
        .iter()
        .map(|o| o.last_line)
        .chain(code.camera.lines.iter().map(|l| l.span.end_line))
        .max();
    if let Some(last) = last {
        return insert_after(text, last, lines);
    }
    let eol = text.eol();
    let decl = script.module.body.iter().find(|s| {
        matches!(
            s.kind,
            murka_lang::ast::StmtKind::Func { .. }
                | murka_lang::ast::StmtKind::Handler(_)
                | murka_lang::ast::StmtKind::Class(_)
                | murka_lang::ast::StmtKind::Every(_)
        )
    });
    if let Some(decl) = decl {
        let mut line = decl.span.line;
        while line > 1 && text.is_comment(line - 1) {
            line -= 1;
        }
        let mut out = String::new();
        for l in lines {
            out.push_str(l);
            out.push_str(eol);
        }
        if !text.is_blank(line) {
            out.push_str(eol);
        }
        return Edit::insert(text.line_start(line), out);
    }
    let mut out = String::new();
    if !text.body.is_empty() && !text.body.ends_with('\n') {
        out.push_str(eol);
    }
    for l in lines {
        out.push_str(l);
        out.push_str(eol);
    }
    Edit::insert(text.body.len(), out)
}

/// Applies `edits` to the scene script and reads the scene again from the new text.
pub(crate) fn apply_and_read(
    project: &Project,
    code: &SceneCode,
    edits: &[Edit],
) -> Result<(String, SceneCode), EditError> {
    let (script, path) = script(code)?;
    let body = apply(&script.text.body, edits)
        .ok_or_else(|| EditError::unsafe_edit("overlapping edits"))?;
    let full = if script.text.bom {
        format!("\u{feff}{body}")
    } else {
        body
    };
    let mut sources = project.sources.clone();
    sources.files.insert(path.to_owned(), full.clone());
    let again = reread(project, &sources, &code.scene)?;
    Ok((full, again))
}

/// Reads the scene from other texts; it must parse.
pub(crate) fn reread(
    project: &Project,
    sources: &Sources,
    scene: &str,
) -> Result<SceneCode, EditError> {
    let again = read::read_scene(project.vfs.as_ref(), &project.manifest, sources, scene)
        .map_err(EditError::unsafe_edit)?;
    match &again.status {
        Status::Ok => Ok(again),
        Status::ParseError(e) => Err(EditError::unsafe_edit(format!(
            "the result does not parse: line {}: {}",
            e.line, e.message
        ))),
        _ => Err(EditError::unsafe_edit("the result cannot be read")),
    }
}

/// What must stay the same of an object that an edit does not touch: its kind, class,
/// name, create arguments and attached lines (no positions).
pub(crate) type Signature = (
    Kind,
    Option<String>,
    String,
    Vec<Option<Lit>>,
    Vec<(Option<(String, Lit)>, Vec<&'static str>)>,
);

pub(crate) fn signature(o: &Object) -> Signature {
    (
        o.kind,
        o.class.clone(),
        o.name.clone(),
        o.args.iter().map(|a| a.lit.clone()).collect(),
        o.attached
            .iter()
            .map(|a| {
                (
                    a.applied
                        .as_ref()
                        .map(|p| (p.prop.clone(), p.value.clone())),
                    a.locks.clone(),
                )
            })
            .collect(),
    )
}

pub(crate) fn same_signature(a: &Signature, b: &Signature) -> bool {
    let lits = |x: &Option<Lit>, y: &Option<Lit>| match (x, y) {
        (Some(x), Some(y)) => same_lit(x, y),
        (None, None) => true,
        _ => false,
    };
    a.0 == b.0
        && a.1 == b.1
        && a.2 == b.2
        && a.3.len() == b.3.len()
        && a.3.iter().zip(&b.3).all(|(x, y)| lits(x, y))
        && a.4.len() == b.4.len()
        && a.4.iter().zip(&b.4).all(|(x, y)| {
            x.1 == y.1
                && match (&x.0, &y.0) {
                    (Some((p, v)), Some((q, w))) => p == q && same_lit(v, w),
                    (None, None) => true,
                    _ => false,
                }
        })
}

/// Checks that `again` has the objects of `before` except those `skip` names (indices in
/// `before`), in the same order.
pub(crate) fn others_unchanged(before: &[&Object], after: &[&Object]) -> Result<(), EditError> {
    if before.len() != after.len() {
        return Err(EditError::unsafe_edit(format!(
            "{} objects before, {} after",
            before.len(),
            after.len()
        )));
    }
    for (a, b) in before.iter().zip(after) {
        if !same_signature(&signature(a), &signature(b)) {
            return Err(EditError::unsafe_edit(format!(
                "object '{}' (line {}) changed",
                a.name, a.span.line
            )));
        }
    }
    Ok(())
}

fn result(path: &str, full: String, focus: Option<usize>, note: Option<String>) -> EditResult {
    let mut files = BTreeMap::new();
    files.insert(path.to_owned(), full);
    EditResult {
        files,
        focus,
        note,
        check: None,
    }
}

// ---------------------------------------------------------------------------------------
// set

fn group_banner(o: &Object) -> EditError {
    let others = o.group.saturating_sub(1);
    EditError::new(t!(SceneEditGroupBanner, name = &o.name))
        .at(o.span.line)
        .hint(t!(
            SceneEditGroupHintValues,
            name = &o.name,
            others = others
        ))
        .hint(t!(SceneEditGroupHintTip))
}

fn locked_error(o: &Object, key: &str, line: u32, reason: LockReason) -> EditError {
    match reason {
        LockReason::Group => group_banner(o),
        LockReason::Name => EditError::new(t!(SceneEditLockedName, name = &o.name, key = key))
            .at(line)
            .hint(t!(SceneEditLockedNameHint)),
        LockReason::Code => EditError::new(t!(
            SceneEditLockedCode,
            key = key,
            name = &o.name,
            line = line
        ))
        .at(line)
        .hint(t!(SceneEditLockedCodeHint)),
    }
}

/// The span of the picture text of a Picture's 4th argument (the inner text of
/// `load.texture("...")`, or the text itself).
fn picture_arg_span(script: &Script, o: &Object) -> Option<Span> {
    let murka_lang::ast::StmtKind::Expr(e) = &script.module.body[o.stmt].kind else {
        return None;
    };
    let murka_lang::ast::ExprKind::Call { args, .. } = &e.kind else {
        return None;
    };
    let a = args.get(3)?;
    match lit::load_texture(a) {
        Some((_, span)) => Some(span),
        None => lit::text(a).map(|_| a.span),
    }
}

/// The lines of the Collision choice (`docs/collision-editor.md` §6): the object's
/// `collision` and `body.shape` lines are one choice, the last one wins at run time. The
/// last line is rewritten to hold the new choice and the earlier ones are removed (they no
/// longer change anything); Automatic removes them all, unless the class body makes another
/// choice, which `body.shape = "auto"` then overrides. Lines with a comment at their end are
/// kept: an earlier one stays as it is, and Automatic writes `nil` / `"auto"` into it.
#[allow(clippy::too_many_arguments)]
fn collision_edit(
    code: &SceneCode,
    o: &Object,
    text: &Text,
    new: &Lit,
    class: &Lit,
    edits: &mut Vec<Edit>,
    new_lines: &mut Vec<(&'static str, Lit)>,
    delete_lines: &mut Vec<usize>,
) {
    let lines: Vec<usize> = o
        .attached
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.applied
                .as_ref()
                .is_some_and(|ap| matches!(ap.prop.as_str(), "collision" | "body.shape"))
        })
        .map(|(k, _)| k)
        .collect();
    // What the choice is written as (`None`: no line at all).
    let written = match new {
        Lit::Nil if matches!(class, Lit::Nil) => None,
        Lit::Nil => Some(Lit::Str("auto".to_owned())),
        other => Some(other.clone()),
    };
    let rewrite = |k: usize, value: &Lit, edits: &mut Vec<Edit>| {
        let a = &o.attached[k];
        let Some(applied) = &a.applied else { return };
        let prop = line_prop_of("collision", value);
        let end = applied.value_spans.last().copied().unwrap_or(a.span);
        edits.push(Edit::replace(
            text.range(a.span.to(end)),
            format!("{}.{prop} = {}", o.name, collision_text(code, value)),
        ));
    };
    let mut keep_last = false;
    if let (Some(value), Some(&last)) = (&written, lines.last()) {
        rewrite(last, value, edits);
        keep_last = true;
    } else if let Some(value) = &written {
        new_lines.push(("collision", value.clone()));
    }
    for (i, &k) in lines.iter().enumerate() {
        if keep_last && i + 1 == lines.len() {
            continue;
        }
        let a = &o.attached[k];
        if text.has_trailing_comment(a.span) {
            if written.is_none() {
                let Some(applied) = &a.applied else { continue };
                let value = if applied.prop == "collision" {
                    "nil".to_owned()
                } else {
                    quoted("auto")
                };
                let first = applied.value_spans.first().copied().unwrap_or(a.span);
                let end = applied.value_spans.last().copied().unwrap_or(a.span);
                edits.push(Edit::replace(text.range(first.to(end)), value));
            }
            continue;
        }
        delete_lines.push(k);
    }
}

fn set(
    project: &Project,
    code: &SceneCode,
    o: &Object,
    props: &[(String, DataValue)],
) -> Result<EditResult, EditError> {
    let (script, path) = script(code)?;
    let text = &script.text;
    // Requested values, checked.
    let mut wanted: Vec<(&'static str, Lit)> = Vec::new();
    for (key, v) in props {
        let k =
            static_key(key).ok_or_else(|| EditError::new(t!(SceneEditNotSettable, key = key)))?;
        if !read::panel_keys_of(o.kind, o.base).contains(&k) {
            return Err(EditError::new(t!(
                SceneEditNoPanelKey,
                kind = o.kind.as_str(),
                key = k
            )));
        }
        let l = lit_for(k, v)?;
        if k == "type" {
            check_type(o.kind, o.base, &l)?;
        }
        if let Lit::Names(names) = &l {
            check_members(code, o, names)?;
        }
        if matches!(l, Lit::Nil)
            && matches!(k, "width" | "height" | "radius")
            && o.kind != Kind::Picture
        {
            return Err(EditError::new(t!(SceneEditMustBeAbove0, key = k)));
        }
        wanted.push((k, l));
    }
    let mut edits: Vec<Edit> = Vec::new();
    let mut expected: Vec<(&'static str, Lit)> = Vec::new();
    // Changes of pair lines (`Cat.size = 64, 64`), collected per line.
    let mut pair_changes: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
    let mut new_lines: Vec<(&'static str, Lit)> = Vec::new();
    let mut delete_lines: Vec<usize> = Vec::new();
    let mut picture_size: Option<[Lit; 2]> = None;

    for (key, new) in &wanted {
        let key = *key;
        let (current, source) = match o.values.get(key) {
            Some((v, s)) => (Some(v), *s),
            None => (None, Source::Default),
        };
        if let Some(Value::Locked { line, reason }) = current {
            return Err(locked_error(o, key, *line, *reason));
        }
        let current = match current {
            Some(Value::Lit(l)) => Some(l),
            _ => None,
        };
        // The value it already has changes nothing (also when it is not written the way
        // the editor would write it, `12.50`).
        if current.is_some_and(|c| same_lit(c, new)) {
            continue;
        }
        let new = match new {
            Lit::Color(c, _) => color_over(*c, current),
            other => normalized(key, other),
        };
        if current.is_some_and(|c| same_lit(c, &new)) {
            continue;
        }
        if key == "collision" {
            if !o.ident {
                return Err(locked_error(o, key, o.span.line, LockReason::Name));
            }
            if !o.group_first {
                return Err(group_banner(o));
            }
            let class = read::class_collision(&code.classes, o.class.as_deref());
            collision_edit(
                code,
                o,
                text,
                &new,
                &class,
                &mut edits,
                &mut new_lines,
                &mut delete_lines,
            );
            expected.push((key, new));
            continue;
        }
        if o.kind == Kind::Picture
            && matches!(key, "width" | "height")
            && o.args.len() != 6
            && !matches!(source, Source::Line(..))
        {
            // A Picture without size arguments: both are inserted together below.
            let size = picture_size.get_or_insert([Lit::Nil, Lit::Nil]);
            size[usize::from(key == "height")] = new.clone();
            expected.push((key, new));
            continue;
        }
        match source {
            Source::Arg(i) => {
                let span = if o.kind == Kind::Picture && key == "picture" {
                    picture_arg_span(script, o).unwrap_or(o.args[i].span)
                } else {
                    o.args[i].span
                };
                let replacement = match (key, &new) {
                    // The text itself, or the text inside `load.texture(...)`.
                    ("picture", Lit::Picture(p)) => quoted(p),
                    ("picture", Lit::Nil) => {
                        return Err(EditError::new(t!(SceneEditPictureNeeds)));
                    }
                    (_, Lit::Nil) if o.kind == Kind::Picture => {
                        // Picture back to its own size: both arguments go.
                        let size = picture_size.get_or_insert([Lit::Nil, Lit::Nil]);
                        size[usize::from(key == "height")] = Lit::Nil;
                        expected.push((key, Lit::Nil));
                        continue;
                    }
                    _ => value_text(key, &new, current),
                };
                edits.push(Edit::replace(text.range(span), replacement));
            }
            Source::Line(k, part) => {
                let a = &o.attached[k];
                let Some(applied) = &a.applied else {
                    return Err(EditError::unsafe_edit("line source without a value"));
                };
                if lit::is_pair(&applied.prop) {
                    let n = new
                        .num()
                        .ok_or_else(|| EditError::new(t!(SceneEditMustBeAbove0, key = key)))?;
                    let changes = pair_changes.entry(k).or_default();
                    if key == "radius" {
                        changes.push((0, n * 2.0));
                        changes.push((1, n * 2.0));
                    } else {
                        changes.push((part, n));
                    }
                } else if default_value_of(o.kind, o.base, key).is_some_and(|d| same_lit(&d, &new))
                    && !text.has_trailing_comment(a.span)
                {
                    delete_lines.push(k);
                } else {
                    let first = applied.value_spans.first().copied().unwrap_or(a.span);
                    let last = applied.value_spans.last().copied().unwrap_or(a.span);
                    let range = text.range(first.to(last));
                    edits.push(Edit::replace(
                        range,
                        value_text(key, &new, Some(&applied.value)),
                    ));
                }
            }
            Source::Class | Source::Default => {
                if !is_line_value(o.kind, key) {
                    return Err(EditError::unsafe_edit(format!(
                        "no place for '{key}' of a {}",
                        o.kind.as_str()
                    )));
                }
                if source == Source::Default
                    && default_value_of(o.kind, o.base, key).is_some_and(|d| same_lit(&d, &new))
                {
                    continue;
                }
                if !o.ident {
                    return Err(locked_error(o, key, o.span.line, LockReason::Name));
                }
                if !o.group_first {
                    return Err(group_banner(o));
                }
                new_lines.push((key, new.clone()));
            }
        }
        expected.push((key, new));
    }

    // Pair lines.
    for (k, changes) in &pair_changes {
        let a = &o.attached[*k];
        let Some(applied) = &a.applied else { continue };
        let Lit::Pair(mut pair) = applied.value.clone() else {
            continue;
        };
        for (part, n) in changes {
            pair[(*part).min(1)] = *n;
        }
        let first = applied.value_spans.first().copied().unwrap_or(a.span);
        let last = applied.value_spans.last().copied().unwrap_or(a.span);
        let old = text.slice(first.to(last));
        let new_text = if old.trim_start().starts_with('[') {
            format!("[{}, {}]", whole(pair[0]), whole(pair[1]))
        } else if applied.value_spans.len() == 2 {
            // Per value, so text between them (comments, line breaks) stays.
            let a_text = whole(pair[0]);
            let b_text = whole(pair[1]);
            edits.push(Edit::replace(text.range(first), a_text));
            edits.push(Edit::replace(text.range(last), b_text));
            continue;
        } else {
            format!("{}, {}", whole(pair[0]), whole(pair[1]))
        };
        edits.push(Edit::replace(text.range(first.to(last)), new_text));
    }

    // Picture size arguments.
    if let Some([w, h]) = picture_size {
        let cur = |k: &str| o.num(k);
        let w = match w {
            Lit::Nil if wanted.iter().any(|(k, _)| *k == "width") => None,
            Lit::Num(n) => Some(n),
            _ => cur("width"),
        };
        let h = match h {
            Lit::Nil if wanted.iter().any(|(k, _)| *k == "height") => None,
            Lit::Num(n) => Some(n),
            _ => cur("height"),
        };
        match (o.args.len(), w, h) {
            (6, None, None) => {
                let from = text.offset(o.args[3].span.end_line, o.args[3].span.end_col);
                let to = text.offset(o.args[5].span.end_line, o.args[5].span.end_col);
                edits.push(Edit::delete(from..to));
            }
            (6, Some(_), None) | (6, None, Some(_)) => {
                return Err(EditError::new(t!(SceneEditSizeBoth)));
            }
            (4, Some(w), Some(h)) => {
                let at = text.offset(o.args[3].span.end_line, o.args[3].span.end_col);
                edits.push(Edit::insert(at, format!(", {}, {}", whole(w), whole(h))));
            }
            (4, None, None) => {}
            (4, _, _) => {
                return Err(EditError::new(t!(SceneEditSizeBoth)));
            }
            _ => return Err(EditError::unsafe_edit("picture arguments")),
        }
    }

    // Deleted default lines.
    let runs = delete_lines
        .iter()
        .map(|k| (o.attached[*k].span.line, o.attached[*k].span.end_line))
        .collect();
    edits.extend(delete_runs(text, runs));

    // New lines.
    if !new_lines.is_empty() {
        let mut lines: Vec<(usize, String)> = Vec::new();
        let indent = text.indent(o.span.line).to_owned();
        let mut size: Option<[f64; 2]> = None;
        for (key, l) in &new_lines {
            match *key {
                "width" | "height" | "radius" => {
                    let n = l.num().unwrap_or(0.0);
                    let s = size.get_or_insert_with(|| {
                        [
                            o.num("width").unwrap_or(0.0),
                            o.num("height").unwrap_or(0.0),
                        ]
                    });
                    match *key {
                        "width" => s[0] = n,
                        "height" => s[1] = n,
                        _ => *s = [n * 2.0, n * 2.0],
                    }
                }
                _ => {
                    let prop = line_prop_of(key, l);
                    let old = o.value(key).and_then(|v| match v {
                        Value::Lit(l) => Some(l),
                        _ => None,
                    });
                    let value = if *key == "collision" {
                        collision_text(code, l)
                    } else {
                        value_text(key, l, old.filter(|l| matches!(l, Lit::Color(..))))
                    };
                    lines.push((
                        line_rank(prop),
                        format!("{indent}{}.{prop} = {value}", o.name),
                    ));
                }
            }
        }
        if let Some([w, h]) = size {
            if w <= 0.0 || h <= 0.0 {
                return Err(EditError::new(t!(SceneEditSizeBothShort)));
            }
            lines.push((
                line_rank("size"),
                format!("{indent}{}.size = {}, {}", o.name, whole(w), whole(h)),
            ));
        }
        lines.sort_by_key(|(r, _)| *r);
        // A scroll's `objects` line goes right after its create line (`docs/m15.1.md` §11),
        // the others after the block's last line.
        let first_rank = line_rank("objects");
        let (first, rest): (Vec<_>, Vec<_>) = lines
            .into_iter()
            .partition(|(r, _)| *r == first_rank && o.span.end_line != o.last_line);
        let first: Vec<String> = first.into_iter().map(|(_, l)| l).collect();
        let rest: Vec<String> = rest.into_iter().map(|(_, l)| l).collect();
        if !first.is_empty() {
            edits.push(insert_after(text, o.span.end_line, &first));
        }
        if !rest.is_empty() {
            edits.push(insert_after(text, o.last_line, &rest));
        }
    }

    if edits.is_empty() {
        return Ok(result(path, script.text.full(), Some(o.index), None));
    }
    let (full, again) = apply_and_read(project, code, &edits)?;
    // Verify: the same objects; this one has the new values, the others are unchanged.
    let Some(after) = again.objects.get(o.index) else {
        return Err(EditError::unsafe_edit("the object is gone"));
    };
    if after.name != o.name || after.kind != o.kind {
        return Err(EditError::unsafe_edit("another object at the index"));
    }
    for (key, l) in &expected {
        let got = after.value(key);
        let ok = match (got, l) {
            (None, Lit::Nil) => true,
            (Some(Value::Lit(g)), l) => same_lit(g, l),
            _ => false,
        };
        if !ok {
            return Err(EditError::unsafe_edit(format!(
                "'{key}' reads back as {got:?}, expected {l:?}"
            )));
        }
    }
    for (key, v) in &o.values {
        if expected.iter().any(|(k, _)| k == key)
            || (o.kind == Kind::Picture && matches!(*key, "width" | "height"))
            || (matches!(*key, "width" | "height" | "radius")
                && expected
                    .iter()
                    .any(|(k, _)| matches!(*k, "width" | "height" | "radius")))
        {
            continue;
        }
        if !same_value(Some(&v.0), after.value(key)) {
            return Err(EditError::unsafe_edit(format!("'{key}' changed too")));
        }
    }
    let before: Vec<&Object> = code.objects.iter().filter(|x| x.index != o.index).collect();
    let after_others: Vec<&Object> = again
        .objects
        .iter()
        .filter(|x| x.index != o.index)
        .collect();
    others_unchanged(&before, &after_others)?;
    Ok(result(path, full, Some(o.index), None))
}

// ---------------------------------------------------------------------------------------
// add, paste

/// The texts of a new block: the create line and its property lines.
struct NewBlock {
    lines: Vec<String>,
    /// Values the new object must read back with.
    expected: Vec<(&'static str, Lit)>,
}

fn num_prop(props: &[(String, DataValue)], key: &str) -> Result<Option<f64>, EditError> {
    match props.iter().find(|(k, _)| k == key) {
        Some((_, v)) => match lit_for(key, v)? {
            Lit::Num(n) => Ok(Some(n)),
            _ => Ok(None),
        },
        None => Ok(None),
    }
}

fn prop_lit(props: &[(String, DataValue)], key: &str) -> Result<Option<Lit>, EditError> {
    match props.iter().find(|(k, _)| k == key) {
        Some((_, v)) => lit_for(key, v).map(Some),
        None => Ok(None),
    }
}

#[allow(clippy::too_many_arguments)]
fn new_block(
    code: &SceneCode,
    kind: Kind,
    class: Option<&str>,
    name: &str,
    props: &[(String, DataValue)],
    with_lines: bool,
    skipped: &mut Vec<&'static str>,
) -> Result<NewBlock, EditError> {
    for (key, _) in props {
        if static_key(key).is_none() {
            return Err(EditError::new(t!(SceneEditNotSettable, key = key)));
        }
    }
    let x = lit::rounded(num_prop(props, "x")?.unwrap_or(0.0), false);
    let y = lit::rounded(num_prop(props, "y")?.unwrap_or(0.0), false);
    let mut expected: Vec<(&'static str, Lit)> = vec![("x", Lit::Num(x)), ("y", Lit::Num(y))];
    let q = quoted(name);
    let mut created: Vec<&'static str> = vec!["x", "y"];
    let create = match kind {
        Kind::Square => {
            let w = lit::rounded(num_prop(props, "width")?.unwrap_or(100.0), false);
            let h = lit::rounded(num_prop(props, "height")?.unwrap_or(100.0), false);
            expected.push(("width", Lit::Num(w)));
            expected.push(("height", Lit::Num(h)));
            created.extend(["width", "height"]);
            format!(
                "create.Square({q}, {}, {}, {}, {})",
                whole(x),
                whole(y),
                whole(w),
                whole(h)
            )
        }
        Kind::Scroll => {
            // The size of a new scroll (`docs/m15.1.md` §11).
            let w = lit::rounded(num_prop(props, "width")?.unwrap_or(400.0), false);
            let h = lit::rounded(num_prop(props, "height")?.unwrap_or(600.0), false);
            expected.push(("width", Lit::Num(w)));
            expected.push(("height", Lit::Num(h)));
            created.extend(["width", "height"]);
            format!(
                "create.Scroll({q}, {}, {}, {}, {})",
                whole(x),
                whole(y),
                whole(w),
                whole(h)
            )
        }
        Kind::Joystick => {
            // A new joystick (`docs/m15.1.md` §11).
            let w = lit::rounded(num_prop(props, "width")?.unwrap_or(400.0), false);
            let h = lit::rounded(num_prop(props, "height")?.unwrap_or(400.0), false);
            let r = lit::rounded(
                num_prop(props, "radius")?.unwrap_or(crate::joystick::DEFAULT_RADIUS),
                false,
            );
            expected.push(("width", Lit::Num(w)));
            expected.push(("height", Lit::Num(h)));
            expected.push(("radius", Lit::Num(r)));
            created.extend(["width", "height", "radius"]);
            format!(
                "create.Joystick({q}, {}, {}, {}, {}, {})",
                whole(x),
                whole(y),
                whole(w),
                whole(h),
                whole(r)
            )
        }
        Kind::Circle => {
            let r = lit::rounded(num_prop(props, "radius")?.unwrap_or(50.0), false);
            expected.push(("radius", Lit::Num(r)));
            created.push("radius");
            format!(
                "create.Circle({q}, {}, {}, {})",
                whole(x),
                whole(y),
                whole(r)
            )
        }
        Kind::Text => {
            let s = lit::rounded(num_prop(props, "scale")?.unwrap_or(1.0), true);
            let c = match prop_lit(props, "color")? {
                Some(Lit::Color(c, _)) => c,
                _ => Color::WHITE,
            };
            let t = match prop_lit(props, "text")? {
                Some(Lit::Str(t)) => t,
                _ => "Text".to_owned(),
            };
            expected.push(("scale", Lit::Num(s)));
            expected.push((
                "color",
                Lit::Color(lit::written_color(c, ColorForm::Rgb), ColorForm::Rgb),
            ));
            expected.push(("text", Lit::Str(t.clone())));
            created.extend(["scale", "color", "text"]);
            format!(
                "create.Text({q}, {}, {}, {}, {}, {})",
                whole(x),
                whole(y),
                decimal(s),
                color_text(c, ColorForm::Rgb),
                quoted(&t)
            )
        }
        Kind::Picture => {
            let p = match prop_lit(props, "picture")? {
                Some(Lit::Picture(p)) => p,
                _ => return Err(EditError::new(t!(SceneEditNewPictureNeedsFile))),
            };
            expected.push(("picture", Lit::Picture(p.clone())));
            created.extend(["picture", "width", "height"]);
            let size = match (num_prop(props, "width")?, num_prop(props, "height")?) {
                (Some(w), Some(h)) => {
                    let (w, h) = (lit::rounded(w, false), lit::rounded(h, false));
                    expected.push(("width", Lit::Num(w)));
                    expected.push(("height", Lit::Num(h)));
                    format!(", {}, {}", whole(w), whole(h))
                }
                _ => String::new(),
            };
            format!(
                "create.Picture({q}, {}, {}, {}{size})",
                whole(x),
                whole(y),
                quoted(&p)
            )
        }
        Kind::Class => {
            let class = class.ok_or_else(|| EditError::new(t!(SceneEditClassNeedsClass)))?;
            let Some(summary) = code.classes.iter().find(|c| c.name == class) else {
                return Err(EditError::new(t!(SceneEditNoClass, class = class)));
            };
            let mut extra = String::new();
            for _ in &summary.init_required {
                extra.push_str(", nil");
            }
            format!(
                "create.class.{class}({q}, {}, {}{extra})",
                whole(x),
                whole(y)
            )
        }
    };
    let mut lines = vec![(0usize, create)];
    let base = match class {
        Some(c) => read::class_base(&code.classes, c),
        None if kind == Kind::Text => "Text",
        None if kind == Kind::Scroll => "Scroll",
        None if kind == Kind::Joystick => "Joystick",
        None => "GameObject",
    };
    let class_values: Vec<(String, Option<Lit>)> = class
        .map(|c| read::class_props(&code.classes, c))
        .unwrap_or_default();
    let class_value = |prop: &str| {
        class_values
            .iter()
            .rev()
            .find(|(p, _)| p == prop)
            .map(|(_, v)| v.clone())
    };
    // Property lines for line values.
    let mut size: Option<[f64; 2]> = None;
    for key in read::panel_keys_of(kind, base) {
        if created.contains(&key) || !is_line_value(kind, key) {
            continue;
        }
        let Some(l) = prop_lit(props, key)? else {
            continue;
        };
        if key == "type" {
            check_type(kind, base, &l)?;
        }
        let l = match l {
            Lit::Color(c, _) => Lit::Color(lit::written_color(c, ColorForm::Rgb), ColorForm::Rgb),
            other => normalized(key, &other),
        };
        if key == "collision" {
            // One choice made by two kinds of lines (`docs/collision-editor.md` §6).
            let from_class = read::class_collision(&code.classes, class);
            if same_lit(&from_class, &l) {
                continue;
            }
            if !with_lines {
                skipped.push(key);
                continue;
            }
            let written = if matches!(l, Lit::Nil) {
                Lit::Str("auto".to_owned())
            } else {
                l.clone()
            };
            let prop = line_prop_of(key, &written);
            expected.push((key, l));
            lines.push((
                line_rank(prop),
                format!("{name}.{prop} = {}", collision_text(code, &written)),
            ));
            continue;
        }
        let prop = line_prop(key);
        let differs_from_class = match class_value(prop) {
            Some(Some(v)) => !same_lit(&v, &l),
            Some(None) => true,
            None => !default_value_of(kind, base, key).is_some_and(|d| same_lit(&d, &l)),
        };
        if matches!(key, "width" | "height") {
            if let Lit::Num(n) = l {
                let s = size.get_or_insert([0.0, 0.0]);
                s[usize::from(key == "height")] = n;
            }
            continue;
        }
        if !differs_from_class || matches!(l, Lit::Nil) && class_value(prop).is_none() {
            continue;
        }
        if !with_lines {
            skipped.push(key);
            continue;
        }
        expected.push((key, l.clone()));
        lines.push((
            line_rank(prop),
            format!("{name}.{prop} = {}", value_text(key, &l, None)),
        ));
    }
    if let Some([w, h]) = size {
        if w > 0.0 && h > 0.0 {
            if with_lines {
                expected.push(("width", Lit::Num(w)));
                expected.push(("height", Lit::Num(h)));
                lines.push((
                    line_rank("size"),
                    format!("{name}.size = {}, {}", whole(w), whole(h)),
                ));
            } else {
                skipped.push("size");
            }
        }
    }
    lines.sort_by_key(|(r, _)| *r);
    Ok(NewBlock {
        lines: lines.into_iter().map(|(_, l)| l).collect(),
        expected,
    })
}

/// Names in use in the scene (creates with literal names, `.mscn` objects).
fn taken_names(code: &SceneCode) -> Vec<String> {
    code.named_creates
        .iter()
        .map(|(n, _, _)| n.clone())
        .chain(code.mscn.iter().map(|m| m.name.clone()))
        .collect()
}

fn add(
    project: &Project,
    code: &SceneCode,
    kind: Kind,
    class: Option<&str>,
    name: Option<&str>,
    props: &[(String, DataValue)],
) -> Result<EditResult, EditError> {
    let (script, _) = script(code)?;
    let modules = module_names(&script.module);
    let taken = taken_names(code);
    let is_taken = |n: &str| taken.iter().any(|t| t == n);
    let name = match name {
        Some(n) if !is_taken(n) && name_problem(n, &modules).is_none() => n.to_owned(),
        Some(n) if name_problem(n, &modules).is_none() => free_name(n, false, &is_taken, &modules),
        Some(n) => {
            let why = name_problem(n, &modules).unwrap_or_default();
            let base = if has_name_shape(n) && n.chars().next().is_some_and(char::is_alphabetic) {
                n.to_owned()
            } else {
                kind.as_str().to_owned()
            };
            return Err(EditError::new(why).hint(t!(
                SceneEditTryName,
                name = free_name(&base, false, &is_taken, &modules)
            )));
        }
        None => match kind {
            Kind::Picture => {
                let path = match prop_lit(props, "picture")? {
                    Some(Lit::Picture(p)) => p,
                    _ => String::new(),
                };
                match picture_name(&path) {
                    Some(n) => free_name(&n, true, &is_taken, &modules),
                    None => free_name("Picture", false, &is_taken, &modules),
                }
            }
            Kind::Class => free_name(class.unwrap_or("Object"), true, &is_taken, &modules),
            k => free_name(k.as_str(), false, &is_taken, &modules),
        },
    };
    let mut skipped = Vec::new();
    let block = new_block(code, kind, class, &name, props, true, &mut skipped)?;
    finish_new(project, code, script, &name, kind, block, None)
}

fn finish_new(
    project: &Project,
    code: &SceneCode,
    script: &Script,
    name: &str,
    kind: Kind,
    block: NewBlock,
    note: Option<String>,
) -> Result<EditResult, EditError> {
    let (_, path) = self::script(code)?;
    let edit = insert_block(code, script, &block.lines);
    let (full, again) = apply_and_read(project, code, &[edit])?;
    let index = code.objects.len();
    let Some(new) = again.objects.get(index) else {
        return Err(EditError::unsafe_edit("the new object is not read back"));
    };
    if new.name != name || new.kind != kind {
        return Err(EditError::unsafe_edit("another object is read back"));
    }
    for (key, l) in &block.expected {
        // Later group members have their line values locked; only create values count.
        match new.value(key) {
            Some(Value::Lit(g)) if same_lit(g, l) => {}
            Some(Value::Locked { .. }) if !new.group_first => {}
            other => {
                return Err(EditError::unsafe_edit(format!(
                    "'{key}' of the new object reads back as {other:?}"
                )));
            }
        }
    }
    let before: Vec<&Object> = code.objects.iter().collect();
    let after: Vec<&Object> = again.objects.iter().take(index).collect();
    others_unchanged(&before, &after)?;
    Ok(result(path, full, Some(index), note))
}

fn paste(
    project: &Project,
    code: &SceneCode,
    object: &Copied,
    x: f64,
    y: f64,
) -> Result<EditResult, EditError> {
    let (script, _) = script(code)?;
    let modules = module_names(&script.module);
    let taken = taken_names(code);
    let is_taken = |n: &str| taken.iter().any(|t| t == n);
    let mut notes: Vec<String> = Vec::new();
    let mut name = object.name.clone();
    let plain = has_name_shape(&name);
    if plain {
        if let Some(why) = name_problem(&name, &modules) {
            let new = free_name(&name, false, &is_taken, &modules);
            notes.push(t!(SceneEditPastedRenamed, new = &new, why = &why));
            name = new;
        }
    }
    let mut in_group = is_taken(&name);
    if in_group && plain {
        // A later member of a group cannot carry property lines (they would change the
        // first object of the name). When the copy has such values, it gets a new name
        // instead, so that nothing is lost.
        let mut probe = Vec::new();
        new_block(
            code,
            object.kind,
            object.class.as_deref(),
            &name,
            &object.props,
            false,
            &mut probe,
        )?;
        if !probe.is_empty() {
            let new = free_name(&name, true, &is_taken, &modules);
            notes.push(t!(SceneEditPastedSecondLoses, new = &new, name = &name));
            name = new;
            in_group = false;
        }
    }
    let with_lines = !in_group && plain;
    let mut props: Vec<(String, DataValue)> = object
        .props
        .iter()
        .filter(|(k, _)| k != "x" && k != "y")
        .cloned()
        .collect();
    props.push(("x".to_owned(), DataValue::Float(x)));
    props.push(("y".to_owned(), DataValue::Float(y)));
    let mut skipped = Vec::new();
    let block = new_block(
        code,
        object.kind,
        object.class.as_deref(),
        &name,
        &props,
        with_lines,
        &mut skipped,
    )?;
    if !skipped.is_empty() {
        let list = skipped
            .iter()
            .map(|k| if *k == "picture" { "picture" } else { k })
            .collect::<Vec<_>>()
            .join(", ");
        if in_group {
            notes.push(t!(SceneEditPastedGroupSkipped, name = &name, list = &list));
        } else {
            notes.push(t!(SceneEditPastedPlainSkipped, list = &list, name = &name));
        }
    }
    if !object.locked.is_empty() {
        notes.push(t!(
            SceneEditCodeValuesNotCopied,
            list = object.locked.join(", ")
        ));
    }
    let note = (!notes.is_empty()).then(|| notes.join(". "));
    finish_new(project, code, script, &name, object.kind, block, note)
}

// ---------------------------------------------------------------------------------------
// delete

/// The byte range of a block's lines (leading comments, create, attached lines), plus one
/// blank line when the block sits between blank lines.
pub(crate) fn block_range(text: &Text, o: &Object) -> Range<usize> {
    let mut range = lines_range(text, o.first_line, o.last_line);
    let before_blank = o.first_line > 1 && text.is_blank(o.first_line - 1);
    let after = o.last_line + 1;
    let after_blank = after <= text.line_count() && text.is_blank(after) && text.has_break(after);
    if before_blank && after_blank {
        range.end = text.line_end_with_break(after);
    }
    range
}

fn delete(project: &Project, code: &SceneCode, o: &Object) -> Result<EditResult, EditError> {
    let (script, path) = script(code)?;
    let edit = Edit::delete(block_range(&script.text, o));
    let (full, again) = apply_and_read(project, code, &[edit])?;
    let before: Vec<&Object> = code.objects.iter().filter(|x| x.index != o.index).collect();
    let after: Vec<&Object> = again.objects.iter().collect();
    others_unchanged(&before, &after)?;
    Ok(result(path, full, None, None))
}

// ---------------------------------------------------------------------------------------
// camera

fn camera(
    project: &Project,
    code: &SceneCode,
    props: &[(String, DataValue)],
) -> Result<EditResult, EditError> {
    let (script, path) = script(code)?;
    let text = &script.text;
    let cam = &code.camera;
    if cam.locked {
        let line = cam.lines.first().map_or(0, |l| l.span.line);
        return Err(EditError::new(t!(SceneEditCameraCode))
            .at(line)
            .hint(t!(SceneEditCameraCodeHint)));
    }
    let mut wanted: Vec<(&'static str, f64)> = Vec::new();
    for (key, v) in props {
        let k = match key.as_str() {
            "x" => "x",
            "y" => "y",
            "zoom" => "zoom",
            _ => return Err(EditError::new(t!(SceneEditCameraNoKey, key = key))),
        };
        let n = v
            .as_f64()
            .ok_or_else(|| EditError::new(t!(SceneEditCameraNotNumber, key = k)))?;
        if k == "zoom" && n <= 0.0 {
            return Err(EditError::new(t!(SceneEditCameraZoom)));
        }
        wanted.push((k, lit::rounded(n, k == "zoom")));
    }
    let mut edits = Vec::new();
    let mut new_lines = Vec::new();
    // New lines are written the way the existing camera lines are (`Camera.x` or `camera.x`).
    let spelling = match cam.lines.first() {
        Some(l) if text.slice(l.span).starts_with("Camera") => "Camera",
        _ => "camera",
    };
    let value = |k: &str| match k {
        "x" => cam.x,
        "y" => cam.y,
        _ => cam.zoom,
    };
    let mut expected = [cam.x, cam.y, cam.zoom];
    let fmt = |k: &str, n: f64| if k == "zoom" { decimal(n) } else { whole(n) };
    for k in ["x", "y", "zoom"] {
        let new = wanted.iter().rev().find(|(w, _)| *w == k).map(|(_, n)| *n);
        let slot = ["x", "y", "zoom"].iter().position(|p| *p == k).unwrap_or(0);
        match (cam.line(k), new) {
            (Some(line), Some(n)) => {
                if (value(k) - n).abs() > 1e-9 {
                    edits.push(Edit::replace(text.range(line.value_span), fmt(k, n)));
                }
                expected[slot] = n;
            }
            (None, Some(n)) => {
                if k != "zoom" || (n - 1.0).abs() > 1e-9 {
                    new_lines.push(format!("{spelling}.{k} = {}", fmt(k, n)));
                }
                expected[slot] = n;
            }
            (None, None) if !cam.present && k != "zoom" => {
                new_lines.push(format!("{spelling}.{k} = 0"));
            }
            _ => {}
        }
    }
    if !new_lines.is_empty() {
        let edit = match cam.lines.iter().map(|l| l.span.end_line).max() {
            Some(last) => insert_after(text, last, &new_lines),
            None => insert_block(code, script, &new_lines),
        };
        edits.push(edit);
    }
    if edits.is_empty() {
        return Ok(result(path, text.full(), None, None));
    }
    let (full, again) = apply_and_read(project, code, &edits)?;
    let c = &again.camera;
    if !c.present
        || c.locked
        || (c.x - expected[0]).abs() > 1e-6
        || (c.y - expected[1]).abs() > 1e-6
        || (c.zoom - expected[2]).abs() > 1e-6
    {
        return Err(EditError::unsafe_edit("the camera reads back differently"));
    }
    let before: Vec<&Object> = code.objects.iter().collect();
    let after: Vec<&Object> = again.objects.iter().collect();
    others_unchanged(&before, &after)?;
    Ok(result(path, full, None, None))
}

fn camera_delete(project: &Project, code: &SceneCode) -> Result<EditResult, EditError> {
    let (script, path) = script(code)?;
    let text = &script.text;
    if code.camera.lines.is_empty() {
        return Err(EditError::new(t!(SceneEditNoCameraLines)));
    }
    let edits = delete_runs(
        text,
        code.camera
            .lines
            .iter()
            .map(|l| (l.span.line, l.span.end_line))
            .collect(),
    );
    let (full, again) = apply_and_read(project, code, &edits)?;
    if again.camera.present {
        return Err(EditError::unsafe_edit("camera lines are left"));
    }
    let before: Vec<&Object> = code.objects.iter().collect();
    let after: Vec<&Object> = again.objects.iter().collect();
    others_unchanged(&before, &after)?;
    Ok(result(path, full, None, None))
}
