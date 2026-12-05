//! The `.mcol` text format (`docs/collision-editor.md` §2): a flat data document with the
//! header `mcol 1` and the shared value syntax of `docs/mscn.md` §4, read into a
//! [`CollisionDoc`] with a diagnostic per bad value, and written back in one canonical,
//! diff-friendly form (one polygon point per line).

use murka_lang::token::TokenKind;
use murka_lang::{Diagnostic, SourceId, Span};

use super::{
    CollisionDoc, MAX_COORD, MAX_POLYGON_POINTS, MAX_SHAPES, MCOL_VERSION, ShapeDesc, ShapeKind,
};
use crate::format::mscn::header;
use crate::format::syntax::{Cursor, inline, name_or_quoted, quote, write_assignment};
use crate::value::DataValue;

/// The two comment lines every written file starts with.
pub const HEADER_COMMENT: &str = "# Collision shapes, made with the MurkaEngine collision editor.\n\
# Units: pixels of the picture, (0, 0) = its center, y up. Angles: degrees, clockwise.\n";

/// The shape words, in the order the docs list them.
const SHAPE_WORDS: [&str; 4] = ["polygon", "rect", "circle", "capsule"];

/// A read file and its warnings (unknown keys).
#[derive(Clone, Debug, PartialEq)]
pub struct McolRead {
    pub doc: CollisionDoc,
    pub warnings: Vec<Diagnostic>,
}

/// Reads a `.mcol` text. Errors carry `line:col` positions; a polygon that crosses itself
/// is not an error here but a [`super::Problem`] of [`super::build`].
pub fn parse_mcol(source: SourceId, text: &str) -> Result<McolRead, Vec<Diagnostic>> {
    let mut c = Cursor::new(source, text)?;
    let version = header(&mut c, "mcol", MCOL_VERSION).map_err(|d| vec![newer_message(d)])?;
    let mut picture = None;
    let mut size = None;
    let mut shapes = None;
    let mut extra: Vec<(String, DataValue)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    while !c.at(&TokenKind::Eof) {
        let (name, span, _) = c.expect_name("a setting name").map_err(|d| vec![d])?;
        c.expect(&TokenKind::Assign).map_err(|d| vec![d])?;
        if seen.contains(&name) {
            errors.push(c.error(span, format!("duplicate setting '{name}'")));
        }
        seen.push(name.clone());
        match name.as_str() {
            "shapes" => {
                let items = shape_items(&mut c).map_err(|d| vec![d])?;
                shapes = Some(read_shapes(
                    source,
                    span,
                    &items,
                    &mut errors,
                    &mut warnings,
                ));
            }
            _ => {
                let (value, vspan) = c.value(None).map_err(|d| vec![d])?;
                match name.as_str() {
                    "picture" => match value {
                        DataValue::Res(path) => picture = Some(path),
                        DataValue::Nil => {}
                        other => errors.push(Diagnostic::error(
                            source,
                            vspan,
                            format!(
                                "'picture' needs res(\"path\") of a picture, found {}",
                                other.type_name()
                            ),
                        )),
                    },
                    "size" => match pair(&value) {
                        Some([w, h]) if positive(w) && positive(h) => size = Some([w, h]),
                        _ => errors.push(
                            Diagnostic::error(
                                source,
                                vspan,
                                format!(
                                    "'size' needs [width, height] above 0 (at most {}), found {}",
                                    format_number(MAX_COORD),
                                    inline(&value)
                                ),
                            )
                            .with_hints(["example: size = [128, 96]".to_owned()]),
                        ),
                    },
                    _ => {
                        warnings.push(Diagnostic::warning(
                            source,
                            span,
                            format!(
                                "unknown setting '{name}' (ignored by the game, kept by the editor)"
                            ),
                        ));
                        extra.push((name, value));
                    }
                }
            }
        }
        c.expect_line_end().map_err(|d| vec![d])?;
    }
    // Missing lines are reported at the end of the file (after the errors of the lines).
    let start = c.span();
    let missing = |what: &str, example: &str| {
        Diagnostic::error(source, start, format!("the file has no '{what}' line"))
            .with_hints([format!("example: {example}")])
    };
    if size.is_none() && !seen.iter().any(|s| s == "size") {
        errors.push(missing("size", "size = [128, 96]"));
    }
    if shapes.is_none() {
        errors.push(missing("shapes", "shapes = [{rect: [0, 0, 64, 64]}]"));
    }
    match (size, shapes, errors.is_empty()) {
        (Some(size), Some(shapes), true) => Ok(McolRead {
            doc: CollisionDoc {
                version,
                picture,
                size,
                shapes,
                extra,
            },
            warnings,
        }),
        _ => {
            errors.sort_by_key(|d| (d.loc.line, d.loc.col));
            Err(errors)
        }
    }
}

/// The header's "newer engine" error in the words of `docs/collision-editor.md` §2.2.
fn newer_message(mut d: Diagnostic) -> Diagnostic {
    if d.message
        .starts_with("this file was made by a newer engine")
    {
        let version = d
            .message
            .split("format version ")
            .nth(1)
            .and_then(|s| s.split(';').next())
            .unwrap_or("?")
            .to_owned();
        d.message = format!("this file was made by a newer MurkaEngine (mcol {version})");
        d.hints = vec!["note: update MurkaEngine to open it".to_owned()];
    }
    d
}

/// The elements of `shapes = [ ... ]` with the span each starts at.
fn shape_items(c: &mut Cursor) -> Result<Vec<(DataValue, Span)>, Diagnostic> {
    if !c.at(&TokenKind::LBracket) {
        let span = c.span();
        let found = c.value(None).map(|(v, _)| inline(&v)).unwrap_or_default();
        return Err(c
            .error(
                span,
                format!("'shapes' needs a list of shapes in [ ], found {found}"),
            )
            .with_hints(["example: shapes = [{circle: [0, 0, 20]}]".to_owned()]));
    }
    c.bump();
    let mut items = Vec::new();
    loop {
        c.skip_newlines();
        if c.eat(&TokenKind::RBracket) {
            break;
        }
        let span = c.span();
        let (value, _) = c.value(None)?;
        items.push((value, span));
        c.skip_newlines();
        if !c.eat(&TokenKind::Comma) {
            c.skip_newlines();
            c.expect(&TokenKind::RBracket)?;
            break;
        }
    }
    Ok(items)
}

fn read_shapes(
    source: SourceId,
    at: Span,
    items: &[(DataValue, Span)],
    errors: &mut Vec<Diagnostic>,
    warnings: &mut Vec<Diagnostic>,
) -> Vec<ShapeDesc> {
    if items.len() > MAX_SHAPES {
        errors.push(Diagnostic::error(
            source,
            at,
            format!(
                "the file has {} shapes; at most {MAX_SHAPES} are allowed",
                items.len()
            ),
        ));
        return Vec::new();
    }
    let mut shapes = Vec::new();
    for (i, (value, span)) in items.iter().enumerate() {
        match read_shape(i, value) {
            Ok((mut shape, unknown)) => {
                shape.line = span.line;
                for key in unknown {
                    warnings.push(Diagnostic::warning(
                        source,
                        *span,
                        format!(
                            "unknown key '{key}' in shape {} (ignored by the game, kept by the editor)",
                            i + 1
                        ),
                    ));
                }
                shapes.push(shape);
            }
            Err((message, hints)) => {
                errors.push(Diagnostic::error(source, *span, message).with_hints(hints));
            }
        }
    }
    shapes
}

type ShapeError = (String, Vec<String>);

fn shape_usage() -> Vec<String> {
    vec![
        "usage: {polygon: [[x, y], [x, y], [x, y]]}, {rect: [x, y, width, height]}, \
         {circle: [x, y, radius]}, {capsule: [x, y, width, height]}"
            .to_owned(),
        "example: {rect: [0, 30, 40, 16], rotation: 15}".to_owned(),
    ]
}

/// One shape map; also returns its unknown keys (for warnings).
fn read_shape(index: usize, value: &DataValue) -> Result<(ShapeDesc, Vec<String>), ShapeError> {
    let n = index + 1;
    let DataValue::Map(entries) = value else {
        return Err((
            format!(
                "shape {n} must be a map like {{rect: [x, y, width, height]}}, found {}",
                value.type_name()
            ),
            shape_usage(),
        ));
    };
    let kinds: Vec<&(String, DataValue)> = entries
        .iter()
        .filter(|(k, _)| SHAPE_WORDS.contains(&k.as_str()))
        .collect();
    let [(word, data)] = kinds.as_slice() else {
        let message = if kinds.is_empty() {
            format!("shape {n} has no polygon, rect, circle or capsule key")
        } else {
            format!("shape {n} has more than one of polygon, rect, circle and capsule")
        };
        return Err((message, shape_usage()));
    };
    let rotation = match entries.iter().find(|(k, _)| k == "rotation") {
        Some((_, v)) if matches!(word.as_str(), "rect" | "capsule") => {
            let r = v.as_f64().filter(|r| r.is_finite() && r.abs() <= MAX_COORD);
            r.ok_or_else(|| {
                (
                    format!(
                        "the rotation of shape {n} needs a number of degrees, found {}",
                        inline(v)
                    ),
                    vec!["example: {rect: [0, 0, 40, 16], rotation: 15}".to_owned()],
                )
            })?
        }
        _ => 0.0,
    };
    let numbers = |count: usize, form: &str| -> Result<Vec<f64>, ShapeError> {
        let wrong = || {
            (
                format!(
                    "the {word} of shape {n} needs {count} numbers {form}, found {}",
                    inline(data)
                ),
                shape_usage(),
            )
        };
        let DataValue::List(items) = data else {
            return Err(wrong());
        };
        if items.len() != count {
            return Err(wrong());
        }
        let values: Option<Vec<f64>> = items.iter().map(DataValue::as_f64).collect();
        let values = values.ok_or_else(wrong)?;
        if let Some(v) = values
            .iter()
            .find(|v| !v.is_finite() || v.abs() > MAX_COORD)
        {
            return Err((
                format!(
                    "shape {n}: {} is too large; numbers must be at most {}",
                    v,
                    format_number(MAX_COORD)
                ),
                Vec::new(),
            ));
        }
        Ok(values)
    };
    let size_error = |what: &str| {
        (
            format!("the {what} of shape {n} must be above 0"),
            shape_usage(),
        )
    };
    let kind = match word.as_str() {
        "polygon" => ShapeKind::Polygon {
            points: read_points(n, data)?,
        },
        "rect" | "capsule" => {
            let v = numbers(4, "[x, y, width, height]")?;
            if v[2] <= 0.0 || v[3] <= 0.0 {
                return Err(size_error("width and height"));
            }
            let (center, size) = ([v[0], v[1]], [v[2], v[3]]);
            if word == "rect" {
                ShapeKind::Rect {
                    center,
                    size,
                    rotation,
                }
            } else {
                ShapeKind::Capsule {
                    center,
                    size,
                    rotation,
                }
            }
        }
        _ => {
            let v = numbers(3, "[x, y, radius]")?;
            if v[2] <= 0.0 {
                return Err(size_error("radius"));
            }
            ShapeKind::Circle {
                center: [v[0], v[1]],
                radius: v[2],
            }
        }
    };
    let known = |k: &str| k == word.as_str() || (k == "rotation" && rotation_allowed(&kind));
    let extra: Vec<(String, DataValue)> =
        entries.iter().filter(|(k, _)| !known(k)).cloned().collect();
    let unknown = extra.iter().map(|(k, _)| k.clone()).collect();
    Ok((
        ShapeDesc {
            kind,
            extra,
            line: 0,
        },
        unknown,
    ))
}

fn rotation_allowed(kind: &ShapeKind) -> bool {
    matches!(kind, ShapeKind::Rect { .. } | ShapeKind::Capsule { .. })
}

fn read_points(n: usize, data: &DataValue) -> Result<Vec<[f64; 2]>, ShapeError> {
    let usage = || {
        vec![
            "usage: {polygon: [[x, y], [x, y], [x, y]]}".to_owned(),
            "example: {polygon: [[-10, -10], [10, -10], [0, 10]]}".to_owned(),
        ]
    };
    let DataValue::List(items) = data else {
        return Err((
            format!(
                "the polygon of shape {n} needs a list of points [x, y], found {}",
                data.type_name()
            ),
            usage(),
        ));
    };
    if items.len() > MAX_POLYGON_POINTS {
        return Err((
            format!(
                "the polygon of shape {n} has {} points; at most {MAX_POLYGON_POINTS} are allowed",
                items.len()
            ),
            vec!["note: use Auto with less Detail, or split it into several shapes".to_owned()],
        ));
    }
    let mut points = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        match pair(item) {
            Some(p) if p.iter().all(|v| v.abs() <= MAX_COORD) => points.push(p),
            Some(_) => {
                return Err((
                    format!(
                        "point {} of shape {n} is too far out; numbers must be at most {}",
                        i + 1,
                        format_number(MAX_COORD)
                    ),
                    Vec::new(),
                ));
            }
            None => {
                return Err((
                    format!(
                        "point {} of shape {n} needs two numbers [x, y], found {}",
                        i + 1,
                        inline(item)
                    ),
                    usage(),
                ));
            }
        }
    }
    Ok(points)
}

/// `[a, b]` of two finite numbers.
fn pair(value: &DataValue) -> Option<[f64; 2]> {
    match value {
        DataValue::List(items) if items.len() == 2 => {
            let (a, b) = (items[0].as_f64()?, items[1].as_f64()?);
            (a.is_finite() && b.is_finite()).then_some([a, b])
        }
        _ => None,
    }
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v <= MAX_COORD
}

/// A number as files write it: an int when it is whole, else at most 2 decimals (`12.5`,
/// never `12.500000001`); `-0` is `0`.
pub fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 && r.abs() < 1e15 {
        let i = r as i64;
        return format!("{i}");
    }
    let text = format!("{r:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

fn point_text(p: [f64; 2]) -> String {
    format!("[{}, {}]", format_number(p[0]), format_number(p[1]))
}

fn write_extra(extra: &[(String, DataValue)], out: &mut String) {
    for (key, value) in extra {
        out.push_str(", ");
        out.push_str(&name_or_quoted(key));
        out.push_str(": ");
        out.push_str(&inline(value));
    }
}

/// The canonical text of a document (`docs/collision-editor.md` §2.5): the fixed comment,
/// the header, `picture`, `size`, unknown keys, `shapes` with one shape per line and one
/// polygon point per line. Numbers are rounded to 2 decimals.
pub fn write_mcol(doc: &CollisionDoc) -> String {
    let mut out = String::from(HEADER_COMMENT);
    out.push_str(&format!("mcol {MCOL_VERSION}\n\n"));
    if let Some(picture) = &doc.picture {
        out.push_str(&format!("picture = res({})\n", quote(picture.as_str())));
    }
    out.push_str(&format!("size = {}\n", point_text(doc.size)));
    for (key, value) in &doc.extra {
        write_assignment(key, value, 0, &mut out);
    }
    if doc.shapes.is_empty() {
        out.push_str("shapes = []\n");
        return out;
    }
    out.push_str("shapes = [\n");
    for shape in &doc.shapes {
        out.push_str("    {");
        let rotation = |r: f64, out: &mut String| {
            if format_number(r) != "0" {
                out.push_str(&format!(", rotation: {}", format_number(r)));
            }
        };
        match &shape.kind {
            ShapeKind::Polygon { points } => {
                if points.is_empty() {
                    out.push_str("polygon: []");
                } else {
                    out.push_str("polygon: [\n");
                    for &p in points {
                        out.push_str(&format!("        {},\n", point_text(p)));
                    }
                    out.push_str("    ]");
                }
            }
            ShapeKind::Rect {
                center,
                size,
                rotation: r,
            }
            | ShapeKind::Capsule {
                center,
                size,
                rotation: r,
            } => {
                out.push_str(&format!(
                    "{}: [{}, {}, {}, {}]",
                    shape.kind.word(),
                    format_number(center[0]),
                    format_number(center[1]),
                    format_number(size[0]),
                    format_number(size[1])
                ));
                rotation(*r, &mut out);
            }
            ShapeKind::Circle { center, radius } => {
                out.push_str(&format!(
                    "circle: [{}, {}, {}]",
                    format_number(center[0]),
                    format_number(center[1]),
                    format_number(*radius)
                ));
            }
        }
        write_extra(&shape.extra, &mut out);
        out.push_str("},\n");
    }
    out.push_str("]\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::ResPath;

    const CANONICAL: &str = "# Collision shapes, made with the MurkaEngine collision editor.
# Units: pixels of the picture, (0, 0) = its center, y up. Angles: degrees, clockwise.
mcol 1

picture = res(\"pictures/cat.png\")
size = [128, 96]
note = \"hand-made\"
shapes = [
    {polygon: [
        [-40, -48],
        [40, -48],
        [52, 10.5],
        [0, 48],
        [-52, 10],
    ]},
    {rect: [0, 30, 40, 16]},
    {rect: [20, -10, 30, 10], rotation: 15},
    {circle: [0, 30, 12], sensor: true},
    {capsule: [-20, 0, 60, 20], rotation: 90},
]
";

    fn parse(text: &str) -> Result<McolRead, Vec<Diagnostic>> {
        parse_mcol(SourceId(0), text)
    }

    fn error(text: &str) -> Diagnostic {
        parse(text).unwrap_err().remove(0)
    }

    #[test]
    fn canonical_text_round_trips() {
        let read = parse(CANONICAL).unwrap();
        let doc = &read.doc;
        assert_eq!(doc.picture, Some(ResPath::new("pictures/cat.png").unwrap()));
        assert_eq!(doc.size, [128.0, 96.0]);
        assert_eq!(doc.shapes.len(), 5);
        assert_eq!(doc.shapes[1].line, 16);
        assert_eq!(
            doc.shapes[2].kind,
            ShapeKind::Rect {
                center: [20.0, -10.0],
                size: [30.0, 10.0],
                rotation: 15.0
            }
        );
        assert_eq!(
            doc.extra,
            vec![("note".to_owned(), DataValue::Str("hand-made".into()))]
        );
        assert_eq!(read.warnings.len(), 2, "{:?}", read.warnings);
        assert!(
            read.warnings[1]
                .message
                .contains("unknown key 'sensor' in shape 4")
        );
        assert_eq!(write_mcol(doc), CANONICAL);
        assert_eq!(&parse(&write_mcol(doc)).unwrap().doc, doc);
    }

    #[test]
    fn hand_written_text_is_normalized() {
        let text = "\u{feff}mcol 1\r\nshapes = [{circle: [0.004, -0.004, 12.345]}, {rect: [1, 2, 3, 4], rotation: 0}]\r\nsize = [64.0, 32]\r\n";
        let doc = parse(text).unwrap().doc;
        assert_eq!(
            write_mcol(&doc),
            format!(
                "{HEADER_COMMENT}mcol 1\n\nsize = [64, 32]\nshapes = [\n    {{circle: [0, 0, 12.35]}},\n    {{rect: [1, 2, 3, 4]}},\n]\n"
            )
        );
        let empty = CollisionDoc::new(None, [10.0, 20.0]);
        let text = write_mcol(&empty);
        assert!(text.ends_with("size = [10, 20]\nshapes = []\n"), "{text}");
        assert_eq!(parse(&text).unwrap().doc, empty);
    }

    #[test]
    fn numbers() {
        assert_eq!(format_number(12.0), "12");
        assert_eq!(format_number(12.5), "12.5");
        assert_eq!(format_number(12.500000001), "12.5");
        assert_eq!(format_number(-0.004), "0");
        assert_eq!(format_number(-3.25), "-3.25");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn errors_have_lines() {
        let d = error("size = [1, 1]\n");
        assert!(
            d.message.contains("expected the header 'mcol 1'"),
            "{}",
            d.message
        );
        let d = error("mcol 2\nsize = [1, 1]\nshapes = []\n");
        assert_eq!(
            d.message,
            "this file was made by a newer MurkaEngine (mcol 2)"
        );
        let d = error("mcol 1\nshapes = []\n");
        assert_eq!(d.message, "the file has no 'size' line");
        let d = error("mcol 1\nsize = [1, 1]\n");
        assert_eq!(d.message, "the file has no 'shapes' line");
        let d = error("mcol 1\nsize = [0, 1]\nshapes = []\n");
        assert!(
            d.message
                .starts_with("'size' needs [width, height] above 0"),
            "{}",
            d.message
        );
        assert_eq!(d.loc.line, 2);
        let d = error(
            "mcol 1\nsize = [1, 1]\nshapes = [\n  {circle: [0, 0, 1]},\n  {rect: [1, 2, 3]},\n]\n",
        );
        assert_eq!(d.loc.line, 5);
        assert!(
            d.message.contains("the rect of shape 2 needs 4 numbers"),
            "{}",
            d.message
        );
        assert!(d.hints[0].starts_with("usage:"));
        let d = error("mcol 1\nsize = [1, 1]\nshapes = [{circle: [0, 0, 0]}]\n");
        assert_eq!(d.message, "the radius of shape 1 must be above 0");
        let d = error("mcol 1\nsize = [1, 1]\nshapes = [{box: [0, 0, 1, 1]}]\n");
        assert!(
            d.message
                .contains("has no polygon, rect, circle or capsule key")
        );
        let d =
            error("mcol 1\nsize = [1, 1]\nshapes = [{rect: [0, 0, 1, 1], circle: [0, 0, 1]}]\n");
        assert!(d.message.contains("more than one"));
        let d = error("mcol 1\nsize = [1, 1]\nshapes = [{polygon: [[0, 0], [1, \"a\"]]}]\n");
        assert!(
            d.message.contains("point 2 of shape 1 needs two numbers"),
            "{}",
            d.message
        );
        let d = error("mcol 1\nsize = [1, 1]\nshapes = [{circle: [0, 0, 1000000]}]\n");
        assert!(d.message.contains("too large"), "{}", d.message);
        let d = error("mcol 1\nsize = [1, 1]\nshapes = {}\n");
        assert!(d.message.contains("'shapes' needs a list"), "{}", d.message);
        let d = error("mcol 1\nsize = [1, 1]\nsize = [2, 2]\nshapes = []\n");
        assert!(d.message.contains("duplicate setting 'size'"));
        let d = error("mcol 1\nsize = [1, 1]\nshapes = [{rect: [0, 0, 1, 1], rotation: \"a\"}]\n");
        assert!(d.message.contains("rotation of shape 1"), "{}", d.message);
    }

    #[test]
    fn limits() {
        let many: Vec<String> = (0..=MAX_SHAPES)
            .map(|_| "{circle: [0, 0, 1]}".to_owned())
            .collect();
        let d = error(&format!(
            "mcol 1\nsize = [1, 1]\nshapes = [{}]\n",
            many.join(", ")
        ));
        assert!(
            d.message.contains("257 shapes; at most 256"),
            "{}",
            d.message
        );
        let points: Vec<String> = (0..=MAX_POLYGON_POINTS)
            .map(|i| format!("[{i}, 0]"))
            .collect();
        let d = error(&format!(
            "mcol 1\nsize = [1, 1]\nshapes = [{{polygon: [{}]}}]\n",
            points.join(", ")
        ));
        assert!(
            d.message.contains("1001 points; at most 1000"),
            "{}",
            d.message
        );
    }
}
