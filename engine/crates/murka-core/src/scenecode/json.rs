//! The scene document JSON (`docs/scene-editor.md` §5.4) and the error JSON of edits.

use murka_i18n::t;

use super::lit::{ColorForm, Lit};
use super::read::{LockReason, SceneCode, Status, Value};
use crate::json::{Object, array, string, string_array};

/// The drawn box of an object (size × scale, game pixels, y up, degrees clockwise), as the
/// preview measures it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rotation: f64,
    pub circle: bool,
}

/// A JSON number (whole numbers without a fraction; non-finite → `null`).
pub(crate) fn num(n: f64) -> String {
    if !n.is_finite() {
        return "null".to_owned();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// A literal as JSON: numbers, texts, bools, `null`; colors as `{"r","g","b","a","form"}`.
pub(crate) fn lit_json(l: &Lit) -> String {
    match l {
        Lit::Num(n) => num(*n),
        Lit::Str(s) | Lit::Picture(s) | Lit::Body(s) | Lit::Collision(s) => string(s),
        Lit::Bool(b) => b.to_string(),
        Lit::Nil => "null".to_owned(),
        Lit::Pair([a, b]) => format!("[{},{}]", num(*a), num(*b)),
        Lit::Word(w) => string(w),
        Lit::Names(names) => {
            let items: Vec<String> = names.iter().map(|n| string(n)).collect();
            format!("[{}]", items.join(","))
        }
        Lit::Color(c, form) => {
            let form = match form {
                ColorForm::Rgb => "rgb",
                ColorForm::Rgba => "rgba",
                ColorForm::Hex(_) => "hex",
                ColorForm::List(_) => "list",
                ColorForm::Values(_) => "values",
            };
            Object::new()
                .raw("r", num(c.r))
                .raw("g", num(c.g))
                .raw("b", num(c.b))
                .raw("a", num(c.a))
                .str("form", form)
                .build()
        }
    }
}

/// `{"ok":false,"message":...,"hints":[...],"line":14}` (`line` only when known).
pub(crate) fn error_json(message: &str, hints: &[String], line: Option<u32>) -> String {
    let mut o = Object::new()
        .bool("ok", false)
        .str("message", message)
        .raw("hints", string_array(hints));
    if let Some(line) = line {
        o = o.int("line", i64::from(line));
    }
    o.build()
}

/// A place in the project: `{"file":...,"line":3,"text":"..."}` (+ `"why"` when set).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub file: String,
    pub line: u32,
    pub text: String,
    pub why: Option<String>,
}

pub(crate) fn places_json(places: &[Place]) -> String {
    let items: Vec<String> = places
        .iter()
        .map(|p| {
            let mut o = Object::new()
                .str("file", &p.file)
                .int("line", i64::from(p.line))
                .str("text", &p.text);
            if let Some(w) = &p.why {
                o = o.str("why", w);
            }
            o.build()
        })
        .collect();
    array(&items)
}

fn reason_text(reason: LockReason) -> &'static str {
    match reason {
        LockReason::Code => "code",
        LockReason::Group => "group",
        LockReason::Name => "name",
    }
}

/// The scene document. `boxes` are the preview's measured boxes (by object index); without
/// them the boxes come from the literal values (texts and pictures without a size get 0).
pub fn scene_doc_json(code: &SceneCode, boxes: Option<&[ObjectBox]>) -> String {
    scene_doc_json_with(code, boxes, &[])
}

/// [`scene_doc_json`] plus per-object messages the preview found while building (by object
/// index; `None` or missing: nothing), added to the object's `warnings`. A picture that cannot
/// be read says why here (`cannot read the picture 'pictures/a.jpg': ...`).
pub fn scene_doc_json_with(
    code: &SceneCode,
    boxes: Option<&[ObjectBox]>,
    extra_warnings: &[Option<String>],
) -> String {
    scene_doc_json_full(code, boxes, extra_warnings, &[])
}

/// [`scene_doc_json_with`] plus each object's collision outline (by object index), as the
/// JSON object of `docs/collision-editor.md` §6 (`"collision"`; `null` when missing).
pub fn scene_doc_json_full(
    code: &SceneCode,
    boxes: Option<&[ObjectBox]>,
    extra_warnings: &[Option<String>],
    outlines: &[Option<String>],
) -> String {
    let status = match &code.status {
        Status::Ok => "ok",
        Status::ParseError(_) => "parseError",
        Status::NoScript => "noScript",
        Status::Unreadable(_) => "unreadable",
    };
    let mut doc = Object::new().str("status", status);
    match &code.status {
        Status::ParseError(e) => {
            doc = doc.raw(
                "error",
                Object::new()
                    .str("file", &e.file)
                    .int("line", i64::from(e.line))
                    .int("col", i64::from(e.col))
                    .str("message", &e.message)
                    .raw("hints", string_array(&e.hints))
                    .build(),
            );
        }
        Status::Unreadable(m) => {
            doc = doc.raw("error", Object::new().str("message", m).build());
        }
        _ => {}
    }
    doc = doc
        .str("scene", &code.scene)
        .raw(
            "script",
            code.script.as_deref().map_or("null".to_owned(), string),
        )
        .raw(
            "design",
            Object::new()
                .int("w", i64::from(code.design[0]))
                .int("h", i64::from(code.design[1]))
                .str("stretch", code.stretch.as_str())
                .str("orientation", code.orientation.as_str())
                .build(),
        );
    let cam = &code.camera;
    let mut camera = Object::new()
        .bool("present", cam.present)
        .bool("locked", cam.locked)
        .raw("x", num(cam.x))
        .raw("y", num(cam.y))
        .raw("zoom", num(cam.zoom));
    if let Some(first) = cam.lines.first() {
        camera = camera.int("line", i64::from(first.span.line));
    }
    doc = doc.raw("camera", camera.build());

    let member_of = code.scroll_members();
    let scroll_of = |i: usize| {
        member_of
            .get(i)
            .copied()
            .flatten()
            .and_then(|s| code.objects.iter().find(|o| o.index == s))
    };
    let objects: Vec<String> = code
        .objects
        .iter()
        .map(|o| {
            let b = boxes
                .and_then(|b| b.get(o.index).copied())
                .unwrap_or_else(|| literal_box(o));
            let mut props = Object::new();
            let mut locked = Object::new();
            for (key, (value, _)) in &o.values {
                match value {
                    Value::Lit(l) => props = props.raw(key, lit_json(l)),
                    Value::Locked { line, reason } => {
                        locked = locked.raw(
                            key,
                            Object::new()
                                .int("line", i64::from(*line))
                                .str("reason", reason_text(*reason))
                                .build(),
                        )
                    }
                }
            }
            let mut warnings = Vec::new();
            if !o.missing_init.is_empty() {
                warnings.push(t!(
                    SceneJsonNeedsInit,
                    class = o.class.clone().unwrap_or_else(|| t!(SceneJsonDefaultClass)),
                    list = o.missing_init.join(", ")
                ));
            }
            for key in ["picture", "knob.picture"] {
                if let Some(Value::Lit(Lit::Picture(p))) = o.value(key) {
                    if !code.pictures.iter().any(|q| q == p) {
                        let w = t!(SceneJsonPictureNotFound);
                        if !warnings.contains(&w) {
                            warnings.push(w);
                        }
                    }
                }
            }
            if let Some(Some(message)) = extra_warnings.get(o.index) {
                if !warnings.contains(message) {
                    warnings.push(message.clone());
                }
            }
            // A member is drawn in its scroll's space: its own `fixed` does not count.
            let scroll = scroll_of(o.index);
            let (fixed, fixed_locked) =
                scroll.map_or((o.fixed, o.fixed_locked), |s| (s.fixed, s.fixed_locked));
            let mut json = Object::new()
                .int("i", o.index as i64)
                .str("kind", o.kind.as_str())
                .raw(
                    "class",
                    o.class.as_deref().map_or("null".to_owned(), string),
                )
                .str("base", o.base)
                .str("name", &o.name)
                .bool("ident", o.ident)
                .int("line", i64::from(o.span.line))
                .int("firstLine", i64::from(o.first_line))
                .int("lastLine", i64::from(o.last_line))
                .raw("x", num(b.x))
                .raw("y", num(b.y))
                .raw("w", num(b.w))
                .raw("h", num(b.h))
                .raw("rotation", num(b.rotation))
                .bool("circle", b.circle)
                .bool("fixed", fixed)
                .bool("fixedLocked", fixed_locked)
                .int("group", o.group as i64)
                .bool("groupFirst", o.group_first)
                .raw("props", props.build())
                .raw("locked", locked.build())
                .raw("warnings", string_array(&warnings))
                .raw(
                    "collision",
                    outlines
                        .get(o.index)
                        .cloned()
                        .flatten()
                        .unwrap_or_else(|| "null".to_owned()),
                );
            if o.base == "Scroll" {
                let members: Vec<String> = member_of
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| **s == Some(o.index))
                    .map(|(i, _)| i.to_string())
                    .collect();
                json = json.raw("members", array(&members));
            }
            if let Some(s) = scroll {
                json = json.int("memberOf", s.index as i64);
            }
            json.build()
        })
        .collect();
    doc = doc.raw("objects", array(&objects));

    let hidden: Vec<String> = code
        .hidden
        .iter()
        .map(|h| {
            Object::new()
                .int("line", i64::from(h.line))
                .str("reason", &h.reason)
                .raw("name", h.name.as_deref().map_or("null".to_owned(), string))
                .build()
        })
        .collect();
    doc = doc.raw("hidden", array(&hidden));
    let mscn: Vec<String> = code
        .mscn
        .iter()
        .map(|m| {
            Object::new()
                .str("name", &m.name)
                .raw("x", num(m.x))
                .raw("y", num(m.y))
                .build()
        })
        .collect();
    doc = doc.raw("mscnObjects", array(&mscn));
    let classes: Vec<String> = code
        .classes
        .iter()
        .map(|c| {
            Object::new()
                .str("name", &c.name)
                .str("base", super::read::class_base(&code.classes, &c.name))
                .str("file", &c.file)
                .raw("initParams", string_array(&c.init_required))
                .build()
        })
        .collect();
    doc = doc.raw("classes", array(&classes));
    doc.raw("pictures", string_array(&code.pictures))
        .raw("collisions", string_array(&code.collisions))
        .build()
}

/// The box from the literal values (no measuring).
fn literal_box(o: &super::read::Object) -> ObjectBox {
    let n = |k: &str| o.num(k).unwrap_or(0.0);
    let (w, h, circle) = match o.kind {
        super::read::Kind::Circle => (n("radius") * 2.0, n("radius") * 2.0, true),
        _ => (n("width"), n("height"), false),
    };
    ObjectBox {
        x: n("x"),
        y: n("y"),
        w,
        h,
        rotation: n("rotation"),
        circle,
    }
}
