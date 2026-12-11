//! The collision files and traced pictures of a game run (`docs/collision-editor.md` §4.1):
//! each file is read, checked and split into pieces once per path, each picture traced once,
//! and the pieces are shared by every object that uses them. Like the texture store it
//! lives for the whole run (scene switches keep it).

use murka_i18n::t;
use std::collections::HashMap;
use std::rc::Rc;

use murka_lang::{Diagnostic, SourceId, SourceMap, Span};

use super::mcol::{newer_version, parse_mcol};
use super::trace::{DEFAULT_DETAIL, MAX_TRACE_SIDE, TraceError, simplify, trace_contours};
use super::{CollisionDoc, ConvexSet, build, first_error};
use crate::texture::{decode_image, image_size};
use crate::vfs::{ResPath, Vfs};

/// Under every broken collision file.
///
/// The English text of [`fix_note`] (what the message catalogue holds for `en`).
pub const FIX_NOTE: &str = "note: open it in the Collision editor to fix it";

/// The same line in the process language.
pub fn fix_note() -> String {
    t!(CoreMcolNoteFix)
}

/// Why a collision file cannot be used: the message and hint lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionError {
    pub message: String,
    pub hints: Vec<String>,
}

/// Reads and checks the text of a collision file: its pieces, or the first error in the
/// words of `docs/collision-editor.md` §3.4.
pub fn load_text(path: &str, text: &str) -> Result<(CollisionDoc, ConvexSet), CollisionError> {
    let read = parse_mcol(SourceId(0), text).map_err(|errors| {
        let first = errors.into_iter().next();
        let message = match (&first, newer_version(text)) {
            (Some(_), Some(version)) => t!(
                CoreMcolNewerFile,
                path = path,
                version = format!("mcol {version}")
            ),
            (Some(d), None) => t!(
                CoreMcolFileError,
                path = path,
                line = d.loc.line,
                message = d.message
            ),
            (None, _) => t!(CoreMcolFileErrorPlain, path = path),
        };
        CollisionError {
            message,
            hints: vec![fix_note()],
        }
    })?;
    let (set, problems) = build(&read.doc);
    if let Some(error) = first_error(&read.doc, &problems) {
        return Err(CollisionError {
            message: t!(CoreMcolFileErrorText, path = path, error = error),
            hints: vec![fix_note()],
        });
    }
    Ok((read.doc, set))
}

/// Every problem of a collision file as diagnostics in that file (`murka check` and the
/// editor's error list): syntax errors, unknown keys and bad shapes at their lines.
pub fn file_diagnostics(sources: &mut SourceMap, path: &str, text: &str) -> Vec<Diagnostic> {
    let source = sources.add(path, text);
    let read = match parse_mcol(source, text) {
        Ok(read) => read,
        Err(errors) => {
            return errors
                .into_iter()
                .map(|d| d.with_hints([fix_note()]))
                .collect();
        }
    };
    let mut out = read.warnings;
    let (_, problems) = build(&read.doc);
    for p in problems {
        let line = read.doc.shapes.get(p.shape).map_or(1, |s| s.line.max(1));
        let span = Span::new(line, 1, line, 1);
        let d = if p.error {
            Diagnostic::error(source, span, p.message)
        } else {
            Diagnostic::warning(source, span, p.message)
        };
        out.push(d.with_hints(p.hints));
    }
    out
}

/// The cache of a run.
#[derive(Default)]
pub struct CollisionStore {
    files: HashMap<ResPath, Result<Rc<ConvexSet>, CollisionError>>,
    traces: HashMap<ResPath, Result<Rc<ConvexSet>, String>>,
    /// Pictures refused for their size (the warning adds a tip for them).
    too_big: std::collections::HashSet<ResPath>,
    /// How many pictures were traced (tests check that each is traced once).
    traced: usize,
}

impl std::fmt::Debug for CollisionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CollisionStore")
            .field("files", &self.files.len())
            .field("traces", &self.traces.len())
            .finish()
    }
}

impl CollisionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The pieces of the collision file `path`, reading it on first use.
    pub fn load(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<Rc<ConvexSet>, CollisionError> {
        if let Some(found) = self.files.get(path) {
            return found.clone();
        }
        let result = vfs
            .read_to_string(path)
            .map_err(|e| CollisionError {
                message: t!(
                    CoreMcolCannotRead,
                    path = path.as_str(),
                    error = e.to_string()
                ),
                hints: Vec::new(),
            })
            .and_then(|text| load_text(path.as_str(), &text))
            .map(|(_, set)| Rc::new(set));
        self.files.insert(path.clone(), result.clone());
        result
    }

    /// The pieces of a file loaded before (`None`: not loaded, or broken).
    pub fn file(&self, path: &ResPath) -> Option<Rc<ConvexSet>> {
        self.files.get(path)?.as_ref().ok().cloned()
    }

    /// Why the collision file `path` could not be loaded (`None`: loaded, or not tried).
    pub fn file_error(&self, path: &ResPath) -> Option<String> {
        self.files
            .get(path)?
            .as_ref()
            .err()
            .map(|e| e.message.clone())
    }

    /// Whether `path` was tried already (loaded or failed).
    pub fn has_file(&self, path: &ResPath) -> bool {
        self.files.contains_key(path)
    }

    /// The traced outline of the picture `path` (Detail 50), tracing it on first use. The
    /// error is a sentence about the picture: `pictures/x.png has no opaque pixels`.
    pub fn trace(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<Rc<ConvexSet>, String> {
        if let Some(found) = self.traces.get(path) {
            return found.clone();
        }
        self.traced += 1;
        let mut big = false;
        let result = trace_file(vfs, path, &mut big).map(Rc::new);
        if big {
            self.too_big.insert(path.clone());
        }
        self.traces.insert(path.clone(), result.clone());
        result
    }

    /// The outline of a picture traced before (`None`: not traced, or it failed).
    pub fn traced(&self, path: &ResPath) -> Option<Rc<ConvexSet>> {
        self.traces.get(path)?.as_ref().ok().cloned()
    }

    /// Whether `path` was traced already (or failed).
    pub fn has_trace(&self, path: &ResPath) -> bool {
        self.traces.contains_key(path)
    }

    /// Whether the picture `path` could not be traced because it is too big.
    pub fn trace_too_big(&self, path: &ResPath) -> bool {
        self.too_big.contains(path)
    }

    /// How many pictures were traced in this run.
    pub fn trace_count(&self) -> usize {
        self.traced
    }
}

fn trace_file(vfs: &dyn Vfs, path: &ResPath, too_big: &mut bool) -> Result<ConvexSet, String> {
    let bytes = vfs.read(path).map_err(|e| {
        t!(
            CoreTraceCannotRead,
            path = path.as_str(),
            error = e.to_string()
        )
    })?;
    // Refused before decoding: a huge picture would need hundreds of MB.
    if let Some((w, h)) = image_size(&bytes) {
        if w > MAX_TRACE_SIDE || h > MAX_TRACE_SIDE {
            *too_big = true;
            return Err(t!(
                CoreTraceTooBig,
                path = path.as_str(),
                max = MAX_TRACE_SIDE
            ));
        }
    }
    let img = decode_image(&bytes, path.as_str())?;
    drop(bytes);
    let contours = trace_contours(&img).map_err(|e| match e {
        TraceError::NoOpaquePixels => t!(CoreTraceNoOpaque, path = path.as_str()),
        TraceError::TooBig { .. } => {
            *too_big = true;
            t!(CoreTraceTooBig, path = path.as_str(), max = MAX_TRACE_SIDE)
        }
    })?;
    let size = [f64::from(img.width), f64::from(img.height)];
    drop(img);
    let outlines = simplify(&contours, DEFAULT_DETAIL);
    let set = ConvexSet::from_outlines(size, &outlines);
    if set.pieces.is_empty() {
        return Err(t!(CoreTraceNoOpaque, path = path.as_str()));
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::MemoryVfs;

    #[test]
    fn files_are_read_once_and_errors_name_the_line() {
        let mut vfs = MemoryVfs::new();
        let ok = ResPath::new("c/ok.mcol").unwrap();
        vfs.insert(
            ok.clone(),
            b"mcol 1\nsize = [10, 10]\nshapes = [{rect: [0, 0, 10, 10]}]\n".as_slice(),
        );
        let bad = ResPath::new("c/bad.mcol").unwrap();
        vfs.insert(
            bad.clone(),
            b"mcol 1\nsize = [10, 10]\nshapes = [\n    {polygon: [[0, 0], [10, 10], [10, 0], [0, 10]]},\n]\n".as_slice(),
        );
        let newer = ResPath::new("c/new.mcol").unwrap();
        vfs.insert(newer.clone(), b"mcol 2\n".as_slice());
        let mut store = CollisionStore::new();
        let a = store.load(&vfs, &ok).unwrap();
        let b = store.load(&vfs, &ok).unwrap();
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(a.pieces.len(), 1);
        let e = store.load(&vfs, &bad).unwrap_err();
        assert_eq!(
            e.message,
            "the collision file 'c/bad.mcol' has an error: line 4: shape 1 (polygon) crosses itself near (5, 5)"
        );
        assert_eq!(e.hints, vec![FIX_NOTE.to_owned()]);
        assert!(store.file(&bad).is_none() && store.has_file(&bad));
        let e = store.load(&vfs, &newer).unwrap_err();
        assert_eq!(
            e.message,
            "'c/new.mcol' was made by a newer MurkaEngine (mcol 2)"
        );
        let e = load_text(
            "x.mcol",
            "mcol 1\nsize = [1, 1]\nshapes = [{rect: [0, 0]}]\n",
        )
        .unwrap_err();
        assert!(
            e.message.starts_with(
                "the collision file 'x.mcol' has an error: line 3: the rect of shape 1"
            ),
            "{}",
            e.message
        );
    }

    #[test]
    fn diagnostics_are_in_the_file() {
        let mut sources = SourceMap::new();
        let d = file_diagnostics(
            &mut sources,
            "c/a.mcol",
            "mcol 1\nsize = [10, 10]\nnote = 1\nshapes = [\n    {polygon: [[0, 0], [1, 0]]},\n]\n",
        );
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!(
            (d[0].loc.line, d[0].severity),
            (3, murka_lang::Severity::Warning)
        );
        assert_eq!(
            (d[1].loc.line, d[1].severity),
            (5, murka_lang::Severity::Error)
        );
        assert_eq!(sources.name(d[1].loc.source), "c/a.mcol");
    }
}
