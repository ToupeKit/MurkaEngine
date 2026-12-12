//! Source files and positions.
//!
//! Positions are 1-based lines and 1-based columns counted in **characters** (Unicode scalar
//! values), never bytes, so diagnostics point at the right place in non-ASCII text
//! (`docs/murkapl.md` §2.2). Visual scripts will reuse the same types with line/col pointing at
//! graph blocks.

/// Identifies one loaded source (a file, or later a visual-script graph).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceId(pub u32);

/// A point in a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceLoc {
    pub source: SourceId,
    pub line: u32,
    pub col: u32,
}

/// A range inside one source: start is inclusive, end (`end_line`, `end_col`) is exclusive.
///
/// The source id is not stored here: an AST or a function prototype always belongs to exactly
/// one source, which keeps spans small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

impl Span {
    pub fn new(line: u32, col: u32, end_line: u32, end_col: u32) -> Self {
        Span {
            line,
            col,
            end_line,
            end_col,
        }
    }

    /// The smallest span covering both `self` and `other` (assumes `self` starts first).
    pub fn to(self, other: Span) -> Span {
        Span {
            line: self.line,
            col: self.col,
            end_line: other.end_line,
            end_col: other.end_col,
        }
    }

    /// Length in characters for underlining. A span that continues on later lines is
    /// underlined to the end of its first line (`u32::MAX`, clamped when rendering).
    pub fn len_on_first_line(self) -> u32 {
        if self.end_line == self.line {
            self.end_col.saturating_sub(self.col).max(1)
        } else {
            u32::MAX
        }
    }

    pub fn loc(self, source: SourceId) -> SourceLoc {
        SourceLoc {
            source,
            line: self.line,
            col: self.col,
        }
    }
}

/// One source file kept for diagnostics and traces.
#[derive(Debug, Clone)]
pub struct SourceFile {
    /// Display name: the module path (project-relative in the engine, as typed in the CLI).
    pub name: String,
    pub text: String,
}

impl SourceFile {
    /// The text of a 1-based line without its line terminator.
    pub fn line_text(&self, line: u32) -> Option<&str> {
        let index = usize::try_from(line.checked_sub(1)?).ok()?;
        self.text.lines().nth(index)
    }
}

/// All sources known to a VM (or to a standalone compile), indexed by [`SourceId`].
#[derive(Debug, Default, Clone)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        SourceMap::default()
    }

    /// Adds a source and returns its id.
    ///
    /// # Panics
    /// If more than `u32::MAX` sources are added (a program bug, not reachable from scripts).
    pub fn add(&mut self, name: impl Into<String>, text: impl Into<String>) -> SourceId {
        let id = u32::try_from(self.files.len()).expect("too many sources");
        self.files.push(SourceFile {
            name: name.into(),
            text: text.into(),
        });
        SourceId(id)
    }

    pub fn get(&self, id: SourceId) -> Option<&SourceFile> {
        self.files.get(usize::try_from(id.0).ok()?)
    }

    /// Display name of a source, or `<unknown>` for an id from another map.
    pub fn name(&self, id: SourceId) -> &str {
        self.get(id).map_or("<unknown>", |f| f.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_text_handles_crlf_and_bounds() {
        let mut map = SourceMap::new();
        let id = map.add("a.murka", "one\r\ntwo\nthree");
        let file = map.get(id).unwrap();
        assert_eq!(file.line_text(1), Some("one"));
        assert_eq!(file.line_text(2), Some("two"));
        assert_eq!(file.line_text(3), Some("three"));
        assert_eq!(file.line_text(0), None);
        assert_eq!(file.line_text(4), None);
        assert_eq!(map.name(id), "a.murka");
        assert_eq!(map.name(SourceId(9)), "<unknown>");
    }

    #[test]
    fn span_length() {
        assert_eq!(Span::new(1, 3, 1, 8).len_on_first_line(), 5);
        assert_eq!(Span::new(1, 3, 1, 3).len_on_first_line(), 1);
        assert_eq!(Span::new(1, 3, 2, 1).len_on_first_line(), u32::MAX);
    }
}
