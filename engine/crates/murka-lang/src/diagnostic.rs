//! Compile diagnostics and runtime errors, with text rendering (`docs/murkapl.md` §22).
//!
//! The structured forms are what the editor receives (as JSON over JNI, later); the text
//! rendering is for the desktop CLI and logs.

use std::fmt::Write as _;

use crate::source::{SourceId, SourceLoc, SourceMap, Span};
use crate::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// A compile-time message attached to a source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub loc: SourceLoc,
    /// Characters to underline; `u32::MAX` means "to the end of the line".
    pub len: u32,
    pub message: String,
    pub notes: Vec<(SourceLoc, String)>,
    /// Lines shown under the source snippet: how to write it (`usage: ...`), an example and
    /// notes for beginners (`docs/murkapl.md` §22.1).
    pub hints: Vec<String>,
}

impl Diagnostic {
    pub fn error(source: SourceId, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Error,
            loc: span.loc(source),
            len: span.len_on_first_line(),
            message: message.into(),
            notes: Vec::new(),
            hints: Vec::new(),
        }
    }

    pub fn warning(source: SourceId, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(source, span, message)
        }
    }

    pub fn with_note(mut self, loc: SourceLoc, note: impl Into<String>) -> Self {
        self.notes.push((loc, note.into()));
        self
    }

    /// Adds hint lines (see [`Diagnostic::hints`]).
    pub fn with_hints(mut self, hints: impl IntoIterator<Item = String>) -> Self {
        self.hints
            .extend(hints.into_iter().map(|h| localize_hint(&h)));
        self
    }

    /// Renders the diagnostic as `file:line:col: error: message` plus a source snippet and
    /// the hint lines.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{}:{}:{}: {}: {}",
            sources.name(self.loc.source),
            self.loc.line,
            self.loc.col,
            self.severity.label(),
            self.message
        );
        write_snippet(&mut out, sources, self.loc, self.len);
        write_hints(&mut out, &self.hints);
        for (loc, note) in &self.notes {
            let _ = writeln!(
                out,
                "{}:{}:{}: note: {}",
                sources.name(loc.source),
                loc.line,
                loc.col,
                note
            );
        }
        out
    }
}

/// Writes the label of a hint line (`usage:`, `example:`, `note:`) in the process language.
/// Hints are written in English with the English label (the code after the label is code);
/// this is the one place that translates the labels, so every hint source agrees with the
/// labels the API docs use. English text is returned unchanged.
pub fn localize_hint(hint: &str) -> String {
    for (english, label) in [
        ("usage:", crate::docs::usage_label as fn() -> String),
        ("example:", crate::docs::example_label),
        ("note:", crate::docs::note_label),
    ] {
        if let Some(rest) = hint.strip_prefix(english) {
            let label = label();
            if label != english {
                return format!("{label}{rest}");
            }
            break;
        }
    }
    hint.to_owned()
}

/// Most errors reported for one file by the parser or by the compiler (`docs/murkapl.md` §22).
pub const MAX_ERRORS: usize = 50;

/// Only the first errors of a file keep their hints: later ones are often caused by the
/// first, and a wall of usage lines would hide the real problem.
pub const MAX_HINTED_ERRORS: usize = 3;

/// Sorts `diagnostics` by position and applies the per-file error cap: when there are more
/// than [`MAX_ERRORS`], the rest is dropped and a final "too many errors" error is added at
/// the position of the last one kept.
pub fn limit_errors(diagnostics: &mut Vec<Diagnostic>) {
    diagnostics.sort_by_key(|d| (d.loc.line, d.loc.col));
    cap_errors(diagnostics);
}

/// [`limit_errors`] for diagnostics that are in their final order already.
pub fn cap_errors(diagnostics: &mut Vec<Diagnostic>) {
    if diagnostics.len() > MAX_ERRORS {
        diagnostics.truncate(MAX_ERRORS);
        let mut note = diagnostics[MAX_ERRORS - 1].clone();
        note.message = murka_i18n::t!(LangDiagTooManyErrors);
        note.notes.clear();
        note.hints.clear();
        diagnostics.push(note);
    }
    // The same hint twice says nothing new.
    let mut seen: Vec<Vec<String>> = Vec::new();
    let mut hinted = 0;
    for d in diagnostics.iter_mut() {
        if d.hints.is_empty() {
            continue;
        }
        if hinted >= MAX_HINTED_ERRORS || seen.contains(&d.hints) {
            d.hints.clear();
            continue;
        }
        hinted += 1;
        seen.push(d.hints.clone());
    }
}

/// Appends hint lines, indented by two spaces.
fn write_hints(out: &mut String, hints: &[String]) {
    for line in hints.iter().take(crate::docs::MAX_HINT_LINES) {
        let _ = writeln!(out, "  {line}");
    }
}

/// Renders a list of diagnostics, one after another.
pub fn render_diagnostics(diagnostics: &[Diagnostic], sources: &SourceMap) -> String {
    diagnostics.iter().map(|d| d.render(sources)).collect()
}

/// Longest part of a source line a snippet shows. A file may be one huge line (a minified
/// or hostile project); copying all of it twice for each of up to [`MAX_ERRORS`] errors
/// could take gigabytes.
const MAX_SNIPPET_CHARS: usize = 200;

/// Appends the source line and a caret underline, if the source is available. A long line
/// is cut to a window around the column, marked with `...`.
fn write_snippet(out: &mut String, sources: &SourceMap, loc: SourceLoc, len: u32) {
    let Some(text) = sources.get(loc.source).and_then(|f| f.line_text(loc.line)) else {
        return;
    };
    let number = loc.line.to_string();
    let width = number.len().max(4) + 1;
    // Columns are 1-based character positions; the column after the last char is valid.
    let col = usize::try_from(loc.col).unwrap_or(usize::MAX).max(1);
    let total = text.chars().count();
    let (first, end) = if total > MAX_SNIPPET_CHARS {
        let first = (col - 1)
            .saturating_sub(MAX_SNIPPET_CHARS / 2)
            .min(total - MAX_SNIPPET_CHARS);
        (first, first + MAX_SNIPPET_CHARS)
    } else {
        (0, total)
    };
    let byte_at = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(b, _)| b)
    };
    let (lead, trail) = (
        if first > 0 { "..." } else { "" },
        if end < total { "..." } else { "" },
    );
    let shown = &text[byte_at(first)..byte_at(end)];
    let _ = writeln!(out, "{number:>width$} | {lead}{shown}{trail}");
    // Keep tabs in the padding so the carets line up under tab-indented code.
    let mut pad = " ".repeat(lead.len());
    for (i, c) in shown.chars().enumerate() {
        if first + i + 1 < col {
            pad.push(if c == '\t' { '\t' } else { ' ' });
        }
    }
    let available = (end + 1).saturating_sub(col).max(1);
    let carets = usize::try_from(len)
        .unwrap_or(usize::MAX)
        .clamp(1, available);
    let carets = "^".repeat(carets);
    let _ = writeln!(out, "{:width$} | {pad}{carets}", "");
}

/// One frame of a runtime error trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    /// Function name (`<module>` for top-level code).
    pub function: String,
    pub loc: SourceLoc,
    /// Characters to underline at `loc` (see [`Diagnostic::len`]).
    pub len: u32,
}

/// A rendered trace longer than `TRACE_HEAD + TRACE_TAIL` frames shows the first `TRACE_HEAD`
/// and the last `TRACE_TAIL` frames and elides the middle.
const TRACE_HEAD: usize = 10;
const TRACE_TAIL: usize = 10;

/// An uncaught runtime error: message plus the call trace, innermost frame first.
#[derive(Clone, Debug)]
pub struct ScriptError {
    /// The `Error` object (an instance of `Error` or a subclass), or `nil` for errors that
    /// have none (a script timeout, a failed host call that never started). It is **not**
    /// rooted: a host that keeps it across a collection (or a native that keeps it across a
    /// further `Vm::call`) must root it with `Vm::root`.
    pub error_value: Value,
    pub message: String,
    pub trace: Vec<TraceEntry>,
    /// False for a script timeout (§21.6): no `try` may stop it.
    pub catchable: bool,
    /// Lines shown under the snippet (see [`Diagnostic::hints`]). They are not part of the
    /// `Error` object's `message`, so a script that catches the error does not see them.
    pub hints: Vec<String>,
}

impl ScriptError {
    /// Renders the error like a compile diagnostic for its innermost location, then the trace:
    ///
    /// ```text
    /// main.murka:3:9: runtime error: cannot add int and string
    ///     3 |     x = 1 + "a"
    ///       |         ^^^^^^^
    ///   at main.murka:3 in f
    ///   at main.murka:6 in <module>
    /// ```
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        match self.trace.first() {
            Some(top) => {
                let _ = writeln!(
                    out,
                    "{}:{}:{}: runtime error: {}",
                    sources.name(top.loc.source),
                    top.loc.line,
                    top.loc.col,
                    self.message
                );
                write_snippet(&mut out, sources, top.loc, top.len);
            }
            None => {
                let _ = writeln!(out, "runtime error: {}", self.message);
            }
        }
        write_hints(&mut out, &self.hints);
        let write_entry = |out: &mut String, entry: &TraceEntry| {
            let _ = writeln!(
                out,
                "  at {}:{} in {}",
                sources.name(entry.loc.source),
                entry.loc.line,
                entry.function
            );
        };
        // A runaway recursion has about a thousand frames: show the ends, not the middle.
        // `trace` itself keeps every frame.
        if self.trace.len() > TRACE_HEAD + TRACE_TAIL {
            let hidden = self.trace.len() - TRACE_HEAD - TRACE_TAIL;
            self.trace[..TRACE_HEAD]
                .iter()
                .for_each(|e| write_entry(&mut out, e));
            let _ = writeln!(
                out,
                "  {}",
                murka_i18n::t!(LangDiagMoreFrames, hidden = hidden)
            );
            self.trace[self.trace.len() - TRACE_TAIL..]
                .iter()
                .for_each(|e| write_entry(&mut out, e));
        } else {
            self.trace.iter().for_each(|e| write_entry(&mut out, e));
        }
        out
    }
}

/// Any error from loading and running a module.
#[derive(Clone, Debug)]
pub enum MurkaError {
    /// The source could not be loaded (missing file, too large, ...).
    Load { path: String, message: String },
    /// Lexer, parser or compiler errors.
    Compile(Vec<Diagnostic>),
    /// An uncaught runtime error.
    Runtime(ScriptError),
}

impl MurkaError {
    pub fn render(&self, sources: &SourceMap) -> String {
        match self {
            MurkaError::Load { path, message } => format!("{path}: error: {message}\n"),
            MurkaError::Compile(diagnostics) => render_diagnostics(diagnostics, sources),
            MurkaError::Runtime(error) => error.render(sources),
        }
    }
}

impl From<ScriptError> for MurkaError {
    fn from(error: ScriptError) -> Self {
        MurkaError::Runtime(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_snippet_with_carets() {
        let mut sources = SourceMap::new();
        let id = sources.add("player.murka", "func f()\n    self.x += spead * dt\nend\n");
        let d = Diagnostic::error(
            id,
            Span::new(2, 15, 2, 20),
            "undefined name 'spead' (did you mean 'speed'?)",
        );
        assert_eq!(
            d.render(&sources),
            "player.murka:2:15: error: undefined name 'spead' (did you mean 'speed'?)\n\
             \x20   2 |     self.x += spead * dt\n\
             \x20     |               ^^^^^\n"
        );
    }

    #[test]
    fn carets_follow_tabs_and_clamp_to_line_end() {
        let mut sources = SourceMap::new();
        let id = sources.add("t.murka", "\tx = 1");
        let d = Diagnostic::error(id, Span::new(1, 2, 3, 1), "boom");
        let text = d.render(&sources);
        assert!(text.ends_with("     | \t^^^^^\n"), "{text:?}");
    }

    /// A one-line file of megabytes: each snippet shows a window, not the whole line.
    #[test]
    fn long_lines_are_cut_to_a_window_around_the_column() {
        let mut sources = SourceMap::new();
        let line = format!("{}é bad {}", "a".repeat(1_000_000), "b".repeat(1_000_000));
        let id = sources.add("t.murka", &line);
        let d = Diagnostic::error(id, Span::new(1, 1_000_003, 1, 1_000_006), "boom");
        let text = d.render(&sources);
        assert!(text.len() < 1000, "{}", text.len());
        let lines: Vec<&str> = text.lines().collect();
        let src = lines[1].split_once(" | ").unwrap().1;
        let carets = lines[2].split_once(" | ").unwrap().1;
        assert!(src.starts_with("...a") && src.ends_with("b..."), "{src}");
        // The carets stand under `bad`, counted in characters.
        let at = carets.chars().position(|c| c == '^').unwrap();
        let under: String = src.chars().skip(at).take(3).collect();
        assert_eq!(under, "bad");
        assert!(carets.ends_with("^^^"));
        // Near the start and at the end of the line.
        let d = Diagnostic::error(id, Span::new(1, 1, 1, 2), "boom");
        let text = d.render(&sources);
        assert!(
            text.contains("    1 | aaa") && text.contains("     | ^\n"),
            "{text}"
        );
        let end = line.chars().count() as u32 + 1;
        let d = Diagnostic::error(id, Span::new(1, end, 1, end + 1), "boom");
        let text = d.render(&sources);
        assert!(text.len() < 1000, "{}", text.len());
        let lines: Vec<&str> = text.lines().collect();
        let src = lines[1].split_once(" | ").unwrap().1;
        let carets = lines[2].split_once(" | ").unwrap().1;
        assert!(src.starts_with("...b") && src.ends_with('b'), "{src}");
        assert_eq!(carets.chars().count(), src.chars().count() + 1);
    }

    #[test]
    fn long_traces_are_elided_in_the_middle() {
        let mut sources = SourceMap::new();
        let id = sources.add("m.murka", "f()\n");
        let trace = (0..1000)
            .map(|i| TraceEntry {
                function: format!("f{i}"),
                loc: SourceLoc {
                    source: id,
                    line: 1,
                    col: 1,
                },
                len: 1,
            })
            .collect();
        let err = ScriptError {
            error_value: Value::Nil,
            message: "stack overflow".into(),
            trace,
            catchable: true,
            hints: Vec::new(),
        };
        let text = err.render(&sources);
        let frames: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("  at ") || l.starts_with("  ..."))
            .collect();
        assert_eq!(frames.len(), 21, "{text}");
        assert_eq!(frames[0], "  at m.murka:1 in f0");
        assert_eq!(frames[9], "  at m.murka:1 in f9");
        assert_eq!(frames[10], "  ... 980 more frames ...");
        assert_eq!(frames[11], "  at m.murka:1 in f990");
        assert_eq!(frames[20], "  at m.murka:1 in f999");
        assert_eq!(err.trace.len(), 1000);
    }

    #[test]
    fn renders_runtime_trace() {
        let mut sources = SourceMap::new();
        let id = sources.add("m.murka", "x = 1 + \"a\"\n");
        let err = ScriptError {
            error_value: Value::Nil,
            message: "cannot add int and string".into(),
            trace: vec![TraceEntry {
                function: "<module>".into(),
                loc: SourceLoc {
                    source: id,
                    line: 1,
                    col: 5,
                },
                len: 7,
            }],
            catchable: true,
            hints: vec!["note: a hint".into()],
        };
        let text = err.render(&sources);
        assert!(text.starts_with("m.murka:1:5: runtime error: cannot add int and string\n"));
        assert!(text.contains("     |     ^^^^^^^\n"));
        assert!(text.contains("     |     ^^^^^^^\n  note: a hint\n  at m.murka"));
        assert!(text.ends_with("  at m.murka:1 in <module>\n"));
    }
}
