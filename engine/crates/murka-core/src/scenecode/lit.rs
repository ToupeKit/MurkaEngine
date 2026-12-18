//! Literal values the scene editor understands (`docs/scene-editor.md` §2.2), how they are
//! read from the syntax tree and how new values are written (§4.3).

use murka_lang::Span;
use murka_lang::ast::{Expr, ExprKind, UnaryOp};

use crate::format::syntax::quote;
use crate::value::{Color, DataValue, TypedValue};
use crate::vfs::ResPath;

/// How a color is written; edits keep the form (§4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorForm {
    /// `RGB(r, g, b)`.
    Rgb,
    /// `RGBA(r, g, b, a)`.
    Rgba,
    /// `"#rgb"`, `"#rrggbb"` or `"#rrggbbaa"` (the number of hex digits).
    Hex(usize),
    /// `[r, g, b]` or `[r, g, b, a]` (3 or 4).
    List(usize),
    /// `Cat.color = r, g, b[, a]` (3 or 4 values on a property line).
    Values(usize),
}

impl ColorForm {
    /// The form has a fourth (alpha) part that edits keep.
    pub fn has_alpha(self) -> bool {
        matches!(
            self,
            ColorForm::Rgba | ColorForm::Hex(8) | ColorForm::List(4) | ColorForm::Values(4)
        )
    }
}

/// A literal value of a create argument or a property line.
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Num(f64),
    Str(String),
    Bool(bool),
    Nil,
    Color(Color, ColorForm),
    /// `load.texture("path")` (or a path in quotes where a picture is expected).
    Picture(String),
    /// `dynamic`, `static`, `kinematic`.
    Body(String),
    /// `load.collision("path")`: a `.mcol` file of the collision editor.
    Collision(String),
    /// Two numbers (`Cat.size = 64, 64`).
    Pair([f64; 2]),
    /// A choice word written bare (`Shop.direction = vertical`, `docs/m15.1.md` §8).
    Word(String),
    /// Names in quotes (`Shop.objects = "Skin1", "Skin2"`).
    Names(Vec<String>),
}

impl Lit {
    pub fn num(&self) -> Option<f64> {
        match *self {
            Lit::Num(n) => Some(n),
            _ => None,
        }
    }

    /// The value as data, for the class registry and the preview.
    pub fn to_data(&self) -> DataValue {
        match self {
            Lit::Num(n) => number_data(*n),
            Lit::Str(s) => DataValue::Str(s.clone()),
            Lit::Bool(b) => DataValue::Bool(*b),
            Lit::Nil => DataValue::Nil,
            Lit::Color(c, _) => DataValue::Typed(TypedValue {
                name: "RGBA".to_owned(),
                args: vec![
                    number_data(c.r),
                    number_data(c.g),
                    number_data(c.b),
                    number_data(c.a),
                ],
                named: Vec::new(),
            }),
            Lit::Picture(p) => match ResPath::new(p) {
                Ok(path) => DataValue::Res(path),
                Err(_) => DataValue::Str(p.clone()),
            },
            Lit::Body(b) => DataValue::Str(b.clone()),
            Lit::Collision(p) => match ResPath::new(p) {
                Ok(path) => DataValue::Res(path),
                Err(_) => DataValue::Str(p.clone()),
            },
            Lit::Pair([a, b]) => DataValue::List(vec![number_data(*a), number_data(*b)]),
            Lit::Word(w) => DataValue::Str(w.clone()),
            Lit::Names(names) => {
                DataValue::List(names.iter().map(|n| DataValue::Str(n.clone())).collect())
            }
        }
    }
}

fn number_data(n: f64) -> DataValue {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        DataValue::Int(n as i64)
    } else {
        DataValue::Float(n)
    }
}

/// A number literal: `12`, `-300`, `12.5`, `(100)`, `- 300`.
pub fn number(e: &Expr) -> Option<f64> {
    match &e.kind {
        ExprKind::Int(i) => Some(*i as f64),
        ExprKind::Float(f) => Some(*f),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => match operand.kind {
            ExprKind::Int(i) => Some(-(i as f64)),
            ExprKind::Float(f) => Some(-f),
            _ => None,
        },
        _ => None,
    }
}

/// A text literal (`"..."`, `'...'`, `"""..."""`; not an f-string).
pub fn text(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Str(s) => Some(s),
        _ => None,
    }
}

/// `load.texture("path")` with a text literal: the path and the span of the literal.
pub fn load_texture(e: &Expr) -> Option<(&str, Span)> {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let path = super::read::callee_path(callee)?;
    if path != ["load", "texture"] || args.len() != 1 {
        return None;
    }
    text(&args[0]).map(|t| (t, args[0].span))
}

/// `load.collision("path")` with a text literal: the path and the span of the literal.
pub fn load_collision(e: &Expr) -> Option<(&str, Span)> {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let path = super::read::callee_path(callee)?;
    if path != ["load", "collision"] || args.len() != 1 {
        return None;
    }
    text(&args[0]).map(|t| (t, args[0].span))
}

/// The `body.shape` values the scene editor's Collision choice writes and reads
/// (`docs/collision-editor.md` §6); `nil` (no collision at all) is code.
pub const BODY_SHAPE_CHOICES: &[&str] = &["auto", "box", "circle", "texture", "collision"];

/// A color literal (`RGB(...)`, `RGBA(...)`, `"#hex"`, `[r, g, b]`), numbers only.
pub fn color(e: &Expr) -> Option<(Color, ColorForm)> {
    match &e.kind {
        ExprKind::Str(s) => {
            let hex = s.strip_prefix('#')?;
            let c = Color::from_hex(s)?;
            Some((c, ColorForm::Hex(hex.len())))
        }
        ExprKind::List(items) => {
            let values: Option<Vec<f64>> = items.iter().map(number).collect();
            let c = channels(&values?)?;
            Some((c, ColorForm::List(items.len())))
        }
        ExprKind::Call { callee, args, .. } => {
            let ExprKind::Name(name) = &callee.kind else {
                return None;
            };
            let values: Option<Vec<f64>> = args.iter().map(number).collect();
            let values = values?;
            match (name.as_str(), values.len()) {
                ("RGB", 3) => Some((channels(&values)?, ColorForm::Rgb)),
                ("RGBA", 4) => Some((channels(&values)?, ColorForm::Rgba)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// 3 or 4 numbers as a color (alpha in percent).
pub fn channels(values: &[f64]) -> Option<Color> {
    match values {
        [r, g, b] => Some(Color::rgb(*r, *g, *b)),
        [r, g, b, a] => Some(Color {
            r: *r,
            g: *g,
            b: *b,
            a: *a,
        }),
        _ => None,
    }
}

/// The literal value of `values` assigned to property `prop` (one value, or several on a
/// line such as `Cat.size = 64, 64` and `Cat.color = 255, 0, 0`). `None` when it is code.
pub fn property_value(prop: &str, values: &[Expr]) -> Option<Lit> {
    if prop == "objects" {
        // A comma list of names; one name; or a list literal.
        let names: Option<Vec<String>> = match values {
            [one] => match &one.kind {
                ExprKind::List(items) => items.iter().map(|e| text(e).map(str::to_owned)).collect(),
                ExprKind::Nil => Some(Vec::new()),
                _ => text(one).map(|t| vec![t.to_owned()]),
            },
            many => many.iter().map(|e| text(e).map(str::to_owned)).collect(),
        };
        return names.map(Lit::Names);
    }
    match values {
        [one] => single_value(prop, one),
        [a, b] if is_pair(prop) => Some(Lit::Pair([number(a)?, number(b)?])),
        many if matches!(prop, "color" | "knob.color") && (many.len() == 3 || many.len() == 4) => {
            let nums: Option<Vec<f64>> = many.iter().map(number).collect();
            Some(Lit::Color(channels(&nums?)?, ColorForm::Values(many.len())))
        }
        _ => None,
    }
}

/// The properties whose value is a pair of numbers.
pub fn is_pair(prop: &str) -> bool {
    matches!(prop, "size" | "xy")
}

fn single_value(prop: &str, e: &Expr) -> Option<Lit> {
    // A joystick's knob takes the same values as its base (`docs/m15.1.md` §8).
    if matches!(prop, "color" | "knob.color") {
        return color(e).map(|(c, f)| Lit::Color(c, f));
    }
    if matches!(prop, "texture" | "knob.texture") {
        return match &e.kind {
            ExprKind::Nil => Some(Lit::Nil),
            _ => load_texture(e).map(|(p, _)| Lit::Picture(p.to_owned())),
        };
    }
    if prop == "collision" {
        return match &e.kind {
            ExprKind::Nil => Some(Lit::Nil),
            _ => load_collision(e).map(|(p, _)| Lit::Collision(p.to_owned())),
        };
    }
    if prop == "body.shape" {
        // In quotes or a bare word (`body.shape = box`, `docs/m16.md` §2): the same value.
        let word = match &e.kind {
            ExprKind::Name(n) => Some(n.as_str()),
            _ => text(e),
        };
        return word
            .filter(|s| BODY_SHAPE_CHOICES.contains(s))
            .map(|s| Lit::Str(s.to_owned()));
    }
    if prop == "direction" {
        // Bare (`vertical`) or in quotes (`"vertical"`); the spelling is kept.
        return match &e.kind {
            ExprKind::Name(n) if crate::scroll::Direction::parse(n).is_some() => {
                Some(Lit::Word(n.clone()))
            }
            ExprKind::Str(s) if crate::scroll::Direction::parse(s).is_some() => {
                Some(Lit::Str(s.clone()))
            }
            _ => None,
        };
    }
    if prop == "type" {
        // A joystick's type (`docs/m15.1.md` §8): bare or in quotes; the registry check of
        // the object's class decides whether the word fits it.
        return match &e.kind {
            ExprKind::Nil => Some(Lit::Nil),
            ExprKind::Name(n) if matches!(n.as_str(), "dynamic" | "static" | "kinematic") => {
                Some(Lit::Body(n.clone()))
            }
            ExprKind::Name(n) if matches!(n.as_str(), "fixed" | "following") => {
                Some(Lit::Word(n.clone()))
            }
            ExprKind::Str(s) if crate::classdb::JOYSTICK_TYPES.contains(&s.as_str()) => {
                Some(Lit::Str(s.clone()))
            }
            _ => None,
        };
    }
    if is_pair(prop) {
        // `size = [64, 64]` or a packed list from a class body (`size = 64, 64`).
        if let ExprKind::List(items) = &e.kind {
            if let [a, b] = items.as_slice() {
                return Some(Lit::Pair([number(a)?, number(b)?]));
            }
        }
        if prop == "size" && matches!(e.kind, ExprKind::Nil) {
            return Some(Lit::Nil);
        }
        return None;
    }
    if let Some(n) = number(e) {
        return Some(Lit::Num(n));
    }
    match &e.kind {
        ExprKind::Str(s) => Some(Lit::Str(s.clone())),
        ExprKind::Bool(b) => Some(Lit::Bool(*b)),
        ExprKind::Nil => Some(Lit::Nil),
        _ => None,
    }
}

/// A whole number for positions, sizes, rotation, alpha and colors (§4.3).
pub fn whole(n: f64) -> String {
    let r = if n.is_finite() { n.round() } else { 0.0 };
    if r == 0.0 {
        "0".to_owned()
    } else {
        format!("{r:.0}")
    }
}

/// At most 2 decimals, trailing zeros dropped (`scale`, `camera.zoom`, §4.3).
pub fn decimal(n: f64) -> String {
    let n = if n.is_finite() { n } else { 0.0 };
    let text = format!("{:.2}", (n * 100.0).round() / 100.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" || text.is_empty() {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// The value a number becomes when written with [`whole`] or [`decimal`].
pub fn rounded(n: f64, decimals: bool) -> f64 {
    let text = if decimals { decimal(n) } else { whole(n) };
    text.parse().unwrap_or(0.0)
}

/// A text literal in the editor's form (§4.3).
pub fn quoted(s: &str) -> String {
    quote(s)
}

/// A color written in `form`, keeping `alpha` from the old value where the form has one.
pub fn color_text(c: Color, form: ColorForm) -> String {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| v.round().clamp(0.0, 255.0));
    let a = c.a;
    match form {
        ColorForm::Rgb => format!("RGB({}, {}, {})", whole(r), whole(g), whole(b)),
        ColorForm::Rgba => format!(
            "RGBA({}, {}, {}, {})",
            whole(r),
            whole(g),
            whole(b),
            alpha_text(a)
        ),
        ColorForm::Hex(n) => {
            let byte = |v: f64| v as u8;
            match n {
                8 => format!(
                    "\"#{:02x}{:02x}{:02x}{:02x}\"",
                    byte(r),
                    byte(g),
                    byte(b),
                    (a.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8
                ),
                _ => format!("\"#{:02x}{:02x}{:02x}\"", byte(r), byte(g), byte(b)),
            }
        }
        ColorForm::List(4) => format!(
            "[{}, {}, {}, {}]",
            whole(r),
            whole(g),
            whole(b),
            alpha_text(a)
        ),
        ColorForm::List(_) => format!("[{}, {}, {}]", whole(r), whole(g), whole(b)),
        ColorForm::Values(4) => format!(
            "{}, {}, {}, {}",
            whole(r),
            whole(g),
            whole(b),
            alpha_text(a)
        ),
        ColorForm::Values(_) => format!("{}, {}, {}", whole(r), whole(g), whole(b)),
    }
}

/// An existing alpha is kept as it was written (the picker has no alpha), up to 2 decimals.
fn alpha_text(a: f64) -> String {
    decimal(a)
}

/// The color a text written by [`color_text`] reads back as.
pub fn written_color(c: Color, form: ColorForm) -> Color {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| v.round().clamp(0.0, 255.0));
    let a = match form {
        ColorForm::Hex(8) => (c.a.clamp(0.0, 100.0) * 255.0 / 100.0).round() * 100.0 / 255.0,
        f if f.has_alpha() => rounded(c.a, true),
        _ => 100.0,
    };
    Color { r, g, b, a }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_whole_or_with_two_decimals() {
        assert_eq!(whole(12.4), "12");
        assert_eq!(whole(-299.6), "-300");
        assert_eq!(whole(-0.2), "0");
        assert_eq!(decimal(1.5), "1.5");
        assert_eq!(decimal(2.0), "2");
        assert_eq!(decimal(0.125), "0.13");
        assert_eq!(decimal(-0.001), "0");
    }

    #[test]
    fn colors_keep_their_form_and_alpha() {
        let c = Color {
            r: 10.0,
            g: 20.0,
            b: 30.0,
            a: 50.0,
        };
        assert_eq!(color_text(c, ColorForm::Rgb), "RGB(10, 20, 30)");
        assert_eq!(color_text(c, ColorForm::Rgba), "RGBA(10, 20, 30, 50)");
        assert_eq!(color_text(c, ColorForm::Hex(6)), "\"#0a141e\"");
        assert_eq!(color_text(c, ColorForm::Hex(3)), "\"#0a141e\"");
        assert_eq!(color_text(c, ColorForm::Hex(8)), "\"#0a141e80\"");
        assert_eq!(color_text(c, ColorForm::List(3)), "[10, 20, 30]");
        assert_eq!(color_text(c, ColorForm::Values(4)), "10, 20, 30, 50");
    }
}
