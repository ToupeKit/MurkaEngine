//! JSON of the collision editor's native calls (`docs/collision-editor.md` §7), shared by
//! JNI (`murka-android`) and `murka collision` (`murka-cli`). Written with the small JSON
//! writer of [`crate::json`] (no serde).
//!
//! The editor's model is sent as `.mcol` text (any formatting, comments allowed); Rust
//! parses it, checks it, splits it into pieces and answers with the canonical text.

use murka_i18n::t;
use murka_lang::SourceId;

use super::mcol::{McolRead, format_number, parse_mcol, write_mcol};
use super::trace::{Contours, MAX_TRACE_SIDE, TraceError, simplify, trace_contours};
use super::{CollisionDoc, ConvexSet, Piece, Problem, ShapeKind, build};
use crate::format::syntax::{inline, name_or_quoted, write_assignment};
use crate::json::{self, Object};
use crate::texture::{decode_image, image_size};
use crate::vfs::{ResPath, Vfs};

/// A number for the editor: rounded to 4 decimals, whole numbers without a fraction.
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let r = (v * 10_000.0).round() / 10_000.0;
    if r.fract() == 0.0 && r.abs() < 1e15 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn point(p: [f64; 2]) -> String {
    format!("[{},{}]", num(p[0]), num(p[1]))
}

fn points(ps: &[[f64; 2]]) -> String {
    let items: Vec<String> = ps.iter().map(|&p| point(p)).collect();
    json::array(&items)
}

fn index(i: usize) -> i64 {
    i64::try_from(i).unwrap_or(-1)
}

fn shape_json(kind: &ShapeKind, extra: &[(String, crate::value::DataValue)]) -> String {
    let o = Object::new().str("kind", kind.word());
    let o = match kind {
        ShapeKind::Polygon { points: ps } => o.raw("points", points(ps)),
        ShapeKind::Rect {
            center,
            size,
            rotation,
        }
        | ShapeKind::Capsule {
            center,
            size,
            rotation,
        } => o
            .raw("x", num(center[0]))
            .raw("y", num(center[1]))
            .raw("w", num(size[0]))
            .raw("h", num(size[1]))
            .raw("rotation", num(*rotation)),
        ShapeKind::Circle { center, radius } => o
            .raw("x", num(center[0]))
            .raw("y", num(center[1]))
            .raw("r", num(*radius)),
    };
    let o = if extra.is_empty() {
        o
    } else {
        // Unknown keys of the shape as `key: value` text, put back into the map by the
        // editor when it sends the model.
        let parts: Vec<String> = extra
            .iter()
            .map(|(k, v)| format!("{}: {}", name_or_quoted(k), inline(v)))
            .collect();
        o.str("extra", &parts.join(", "))
    };
    o.build()
}

fn pieces_json(set: &ConvexSet) -> String {
    let items: Vec<String> = set
        .pieces
        .iter()
        .zip(&set.shape_of_piece)
        .map(|(piece, &shape)| {
            let o = Object::new().int("shape", index(shape));
            match piece {
                Piece::Polygon(ps) => o.raw("polygon", points(ps)),
                Piece::Circle { center, radius } => o.raw(
                    "circle",
                    format!("[{},{},{}]", num(center[0]), num(center[1]), num(*radius)),
                ),
                Piece::Capsule { a, b, radius } => o.raw(
                    "capsule",
                    format!("[{},{},{}]", point(*a), point(*b), num(*radius)),
                ),
            }
            .build()
        })
        .collect();
    json::array(&items)
}

fn problems_json(problems: &[Problem]) -> String {
    let items: Vec<String> = problems
        .iter()
        .map(|p| {
            Object::new()
                .int(
                    "shape",
                    if p.shape == usize::MAX {
                        -1
                    } else {
                        index(p.shape)
                    },
                )
                .raw(
                    "point",
                    p.point.map_or("null".to_owned(), |i| index(i).to_string()),
                )
                .raw("at", p.at.map_or("null".to_owned(), point))
                .bool("error", p.error)
                .str("message", &p.message)
                .raw("hints", json::string_array(&p.hints))
                .build()
        })
        .collect();
    json::array(&items)
}

/// Pieces, problems and warnings of a read document.
fn analysis(o: Object, read: &McolRead) -> Object {
    let (set, problems) = build(&read.doc);
    let warnings: Vec<String> = read.warnings.iter().map(|d| d.message.clone()).collect();
    o.raw("pieces", pieces_json(&set))
        .int("pieceCount", index(set.pieces.len()))
        .raw("problems", problems_json(&problems))
        .raw("warnings", json::string_array(&warnings))
}

fn extra_text(doc: &CollisionDoc) -> String {
    let mut out = String::new();
    for (k, v) in &doc.extra {
        write_assignment(k, v, 0, &mut out);
    }
    out
}

/// Whether the picture exists and its size from its header.
fn picture_info(vfs: &dyn Vfs, picture: &ResPath) -> (bool, Option<(u32, u32)>) {
    match vfs.read(picture) {
        Ok(bytes) => (true, image_size(&bytes)),
        Err(_) => (false, None),
    }
}

fn parse_error_json(errors: &[murka_lang::Diagnostic]) -> String {
    let first = errors.first();
    let error = Object::new()
        .int("line", first.map_or(0, |d| i64::from(d.loc.line)))
        .int("col", first.map_or(0, |d| i64::from(d.loc.col)))
        .str("message", first.map_or("", |d| d.message.as_str()))
        .raw(
            "hints",
            json::string_array(first.map_or(&[][..], |d| d.hints.as_slice())),
        )
        .build();
    Object::new()
        .str("status", "parseError")
        .raw("error", error)
        .build()
}

/// `collisionRead`: the document of a `.mcol` text for the editor (§7.1), or
/// `{"status":"parseError","error":{...}}`.
pub fn doc_json(vfs: &dyn Vfs, text: &str) -> String {
    let read = match parse_mcol(SourceId(0), text) {
        Ok(read) => read,
        Err(errors) => return parse_error_json(&errors),
    };
    let doc = &read.doc;
    let mut o = Object::new().str("status", "ok");
    o = match &doc.picture {
        Some(picture) => {
            let (found, size) = picture_info(vfs, picture);
            o.str("picture", picture.as_str())
                .bool("pictureFound", found)
                .raw(
                    "pictureSize",
                    size.map_or("null".to_owned(), |(w, h)| format!("[{w},{h}]")),
                )
        }
        None => o
            .raw("picture", "null")
            .bool("pictureFound", false)
            .raw("pictureSize", "null"),
    };
    let shapes: Vec<String> = doc
        .shapes
        .iter()
        .map(|s| shape_json(&s.kind, &s.extra))
        .collect();
    o = o
        .raw("size", point(doc.size))
        .raw("shapes", json::array(&shapes))
        .str("extra", &extra_text(doc))
        .bool("canonical", write_mcol(doc) == text);
    analysis(o, &read).build()
}

/// `collisionWrite`: the editor's model (`.mcol` text) → `{"ok":true,"text":...,"pieces",
/// "problems","warnings"}` with the canonical text, or `{"ok":false,"message","hints"}`.
pub fn write_json(model: &str) -> String {
    match parse_mcol(SourceId(0), model) {
        Ok(read) => {
            let text = write_mcol(&read.doc);
            analysis(Object::new().bool("ok", true).str("text", &text), &read).build()
        }
        Err(errors) => failure(&errors),
    }
}

/// `collisionAnalyze`: only the pieces and problems of a model.
pub fn analyze_json(model: &str) -> String {
    match parse_mcol(SourceId(0), model) {
        Ok(read) => analysis(Object::new().bool("ok", true), &read).build(),
        Err(errors) => failure(&errors),
    }
}

fn failure(errors: &[murka_lang::Diagnostic]) -> String {
    let first = errors.first();
    let message = first.map_or_else(
        || t!(CoreMcolUnreadable),
        |d| t!(CoreMcolLinePrefix, line = d.loc.line, message = d.message),
    );
    Object::new()
        .bool("ok", false)
        .str("message", &message)
        .raw(
            "hints",
            json::string_array(first.map_or(&[][..], |d| d.hints.as_slice())),
        )
        .build()
}

fn too_big() -> String {
    t!(CoreTraceSheetTooBig, max = MAX_TRACE_SIDE)
}

/// The decoded mask's raw outlines of one picture, kept while the editor's Auto sheet is
/// open so that a new Detail only simplifies again (`collisionTraceOpen`).
#[derive(Clone, Debug)]
pub struct TraceHandle {
    contours: Contours,
}

impl TraceHandle {
    /// Decodes and walks the picture. The error is a sentence for the sheet.
    pub fn open(vfs: &dyn Vfs, picture: &ResPath) -> Result<TraceHandle, String> {
        let bytes = vfs.read(picture).map_err(|e| {
            t!(
                CoreTraceCannotRead,
                path = picture.as_str(),
                error = e.to_string()
            )
        })?;
        if let Some((w, h)) = image_size(&bytes) {
            if w > MAX_TRACE_SIDE || h > MAX_TRACE_SIDE {
                return Err(too_big());
            }
        }
        let img = decode_image(&bytes, picture.as_str())?;
        drop(bytes);
        let contours = trace_contours(&img).map_err(|e| match e {
            TraceError::NoOpaquePixels => t!(CoreTraceSheetNoOpaque),
            TraceError::TooBig { .. } => too_big(),
        })?;
        Ok(TraceHandle { contours })
    }

    /// `collisionTrace`: the outlines at `detail` (0–100) in file units, their point count,
    /// their pieces and the picture's size.
    pub fn trace_json(&self, detail: u8) -> String {
        let outlines = simplify(&self.contours, detail);
        let size = [
            f64::from(self.contours.size[0]),
            f64::from(self.contours.size[1]),
        ];
        let set = ConvexSet::from_outlines(size, &outlines);
        let count: usize = outlines.iter().map(Vec::len).sum();
        let items: Vec<String> = outlines.iter().map(|o| points(o)).collect();
        Object::new()
            .raw("outlines", json::array(&items))
            .int("points", index(count))
            .raw("pieces", pieces_json(&set))
            .int("pieceCount", index(set.pieces.len()))
            .raw("size", point(size))
            .build()
    }

    /// The traced outlines at `detail` as a new `.mcol` document for `picture`.
    pub fn to_doc(&self, picture: Option<ResPath>, detail: u8) -> CollisionDoc {
        let size = [
            f64::from(self.contours.size[0]),
            f64::from(self.contours.size[1]),
        ];
        let mut doc = CollisionDoc::new(picture, size);
        for outline in simplify(&self.contours, detail) {
            doc.shapes.push(super::ShapeDesc::new(ShapeKind::Polygon {
                points: outline
                    .iter()
                    .map(|p| {
                        // Traced points are on .5 or whole pixels; keep the file tidy.
                        let r = |v: f64| format_number(v).parse::<f64>().unwrap_or(v);
                        [r(p[0]), r(p[1])]
                    })
                    .collect(),
            }));
        }
        doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::MemoryVfs;

    const TEXT: &str = "mcol 1\npicture = res(\"cat.png\")\nsize = [10, 10]\nnote = 1\nshapes = [\n    {polygon: [[0, 0], [4, 0], [4, 4], [2, 1], [0, 4]], sensor: true},\n    {circle: [1, 2, 3]},\n    {capsule: [0, 0, 6, 2]},\n    {polygon: [[0, 0], [1, 1], [1, 0], [0, 1]]},\n]\n";

    #[test]
    fn document_json() {
        let vfs = MemoryVfs::new();
        let j = doc_json(&vfs, TEXT);
        assert!(j.starts_with("{\"status\":\"ok\",\"picture\":\"cat.png\",\"pictureFound\":false,\"pictureSize\":null,\"size\":[10,10],\"shapes\":[{\"kind\":\"polygon\",\"points\":[[0,0],[4,0],[4,4],[2,1],[0,4]],\"extra\":\"sensor: true\"},{\"kind\":\"circle\",\"x\":1,\"y\":2,\"r\":3},{\"kind\":\"capsule\",\"x\":0,\"y\":0,\"w\":6,\"h\":2,\"rotation\":0},"), "{j}");
        assert!(
            j.contains("\"extra\":\"note = 1\\n\",\"canonical\":false"),
            "{j}"
        );
        assert!(
            j.contains(
                "{\"shape\":1,\"circle\":[1,2,3]},{\"shape\":2,\"capsule\":[[-2,0],[2,0],1]}"
            ),
            "{j}"
        );
        assert!(j.contains("\"problems\":[{\"shape\":3,\"point\":2,\"at\":[0.5,0.5],\"error\":true,\"message\":\"shape 4 (polygon) crosses itself near (0.5, 0.5)\""), "{j}");
        assert!(j.contains("\"warnings\":[\"unknown setting 'note'"), "{j}");
        let e = doc_json(&vfs, "mcol 1\nsize = 3\n");
        assert!(
            e.starts_with("{\"status\":\"parseError\",\"error\":{\"line\":2,\"col\":8,"),
            "{e}"
        );
    }

    #[test]
    fn write_answers_with_the_canonical_text() {
        let j = write_json(TEXT);
        assert!(
            j.starts_with("{\"ok\":true,\"text\":\"# Collision shapes"),
            "{j}"
        );
        assert!(j.contains("\\n    {circle: [1, 2, 3]},\\n"), "{j}");
        assert!(j.contains("\"pieceCount\":5"), "{j}");
        let e = write_json("mcol 1\nsize = [1, 1]\nshapes = [{rect: [0, 0, 1]}]\n");
        assert!(
            e.starts_with(
                "{\"ok\":false,\"message\":\"line 3: the rect of shape 1 needs 4 numbers"
            ),
            "{e}"
        );
        let a = analyze_json(TEXT);
        assert!(a.starts_with("{\"ok\":true,\"pieces\":["), "{a}");
    }

    #[test]
    fn trace_handle() {
        let mut vfs = MemoryVfs::new();
        let pixels: Vec<u8> = (0..16 * 8)
            .flat_map(|i| {
                let x = i % 16;
                let a = if x < 12 { 255 } else { 0 };
                [a, a, a, a]
            })
            .collect();
        let png = crate::texture::tests::png_bytes(16, 8, png::ColorType::Rgba, &pixels);
        let path = ResPath::new("p.png").unwrap();
        vfs.insert(path.clone(), png);
        let h = TraceHandle::open(&vfs, &path).unwrap();
        let j = h.trace_json(50);
        assert_eq!(
            j,
            "{\"outlines\":[[[-8,4],[4,4],[4,-4],[-8,-4]]],\"points\":4,\"pieces\":[{\"shape\":0,\"polygon\":[[-8,4],[-8,-4],[4,-4],[4,4]]}],\"pieceCount\":1,\"size\":[16,8]}"
        );
        let doc = h.to_doc(Some(path.clone()), 50);
        assert_eq!(doc.size, [16.0, 8.0]);
        assert_eq!(doc.shapes.len(), 1);
        let missing = TraceHandle::open(&vfs, &ResPath::new("no.png").unwrap()).unwrap_err();
        assert!(
            missing.starts_with("cannot read the picture 'no.png'"),
            "{missing}"
        );
    }
}
