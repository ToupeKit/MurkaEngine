//! Positions in a script's text (`docs/scene-editor.md` §4.2): spans (1-based lines,
//! columns in characters) to byte offsets, whole lines, line endings, comments, and text
//! edits that keep every byte outside the changed ranges.

use std::ops::Range;

use murka_lang::lexer::tokenize;
use murka_lang::token::TokenKind;
use murka_lang::{SourceId, Span};

/// A script's text. The lexer drops a leading BOM, so spans are counted on the text without
/// it; the BOM is kept apart and put back when the text is written.
#[derive(Clone, Debug)]
pub(crate) struct Text {
    pub bom: bool,
    /// The text without the BOM.
    pub body: String,
    /// Byte offset of the start of each line (line 1 starts at 0).
    starts: Vec<usize>,
    /// Per line: true if a token (not a line break) covers part of it, so it is code and
    /// not a blank or comment-only line (a line inside a `"""` string is code).
    code: Vec<bool>,
}

impl Text {
    pub fn new(text: &str) -> Text {
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest.to_owned()),
            None => (false, text.to_owned()),
        };
        let mut starts = vec![0];
        for (i, b) in body.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        let mut code = vec![false; starts.len() + 1];
        let (tokens, _) = tokenize(SourceId(0), &body);
        for t in &tokens {
            if matches!(t.kind, TokenKind::Newline | TokenKind::Eof) {
                continue;
            }
            for line in t.span.line..=t.span.end_line.max(t.span.line) {
                if let Some(slot) = code.get_mut(line as usize) {
                    *slot = true;
                }
            }
        }
        Text {
            bom,
            body,
            starts,
            code,
        }
    }

    /// The whole text with the BOM.
    pub fn full(&self) -> String {
        if self.bom {
            format!("\u{feff}{}", self.body)
        } else {
            self.body.clone()
        }
    }

    /// Number of lines (a final line break starts an empty last line).
    pub fn line_count(&self) -> u32 {
        u32::try_from(self.starts.len()).unwrap_or(u32::MAX)
    }

    fn index(line: u32) -> usize {
        (line.max(1) - 1) as usize
    }

    /// Byte offset where `line` starts (past the end: the end of the text).
    pub fn line_start(&self, line: u32) -> usize {
        self.starts
            .get(Self::index(line))
            .copied()
            .unwrap_or(self.body.len())
    }

    /// Byte offset after the line break of `line` (the end of the text for the last line).
    pub fn line_end_with_break(&self, line: u32) -> usize {
        self.starts
            .get(Self::index(line) + 1)
            .copied()
            .unwrap_or(self.body.len())
    }

    /// Byte offset of the end of `line`'s content (before `\r\n` or `\n`).
    pub fn line_end(&self, line: u32) -> usize {
        let end = self.line_end_with_break(line);
        let start = self.line_start(line);
        let text = &self.body[start..end];
        let content = text
            .strip_suffix('\n')
            .map(|t| t.strip_suffix('\r').unwrap_or(t))
            .unwrap_or(text);
        start + content.len()
    }

    /// The text of `line` without its line break.
    pub fn line_text(&self, line: u32) -> &str {
        &self.body[self.line_start(line)..self.line_end(line)]
    }

    /// True if `line` ends with a line break.
    pub fn has_break(&self, line: u32) -> bool {
        self.line_end_with_break(line) > self.line_end(line)
    }

    /// The byte offset of a position (1-based line, column in characters; one past the last
    /// character of the line is allowed).
    pub fn offset(&self, line: u32, col: u32) -> usize {
        let start = self.line_start(line);
        let end = self.line_end_with_break(line);
        let text = &self.body[start..end];
        let skip = (col.max(1) - 1) as usize;
        match text.char_indices().nth(skip) {
            Some((i, _)) => start + i,
            None => end,
        }
    }

    /// The byte range of a span.
    pub fn range(&self, span: Span) -> Range<usize> {
        self.offset(span.line, span.col)..self.offset(span.end_line, span.end_col)
    }

    /// The text of a span.
    pub fn slice(&self, span: Span) -> &str {
        let r = self.range(span);
        &self.body[r]
    }

    /// The line ending new lines get: CRLF when the first line break of the file is CRLF.
    pub fn eol(&self) -> &'static str {
        match self.body.find('\n') {
            Some(i) if i > 0 && self.body.as_bytes()[i - 1] == b'\r' => "\r\n",
            _ => "\n",
        }
    }

    /// The leading spaces and tabs of `line`.
    pub fn indent(&self, line: u32) -> &str {
        let text = self.line_text(line);
        let n = text.len() - text.trim_start_matches([' ', '\t']).len();
        &text[..n]
    }

    /// True if no token covers `line` and it has only spaces.
    pub fn is_blank(&self, line: u32) -> bool {
        !self.is_code(line) && self.line_text(line).trim().is_empty()
    }

    /// True if no token covers `line` and it holds a `#` comment.
    pub fn is_comment(&self, line: u32) -> bool {
        !self.is_code(line) && self.line_text(line).trim_start().starts_with('#')
    }

    pub fn is_code(&self, line: u32) -> bool {
        self.code.get(line as usize).copied().unwrap_or(false)
    }

    /// True if the text after the end of `span` on its last line is a `#` comment.
    pub fn has_trailing_comment(&self, span: Span) -> bool {
        let from = self.offset(span.end_line, span.end_col);
        let to = self.line_end(span.end_line);
        from <= to && self.body[from..to].trim_start().starts_with('#')
    }

    /// True if the text after the end of `span` on its last line is only spaces or a
    /// comment.
    pub fn ends_line(&self, span: Span) -> bool {
        let from = self.offset(span.end_line, span.end_col);
        let to = self.line_end(span.end_line);
        if from > to {
            return true;
        }
        let rest = self.body[from..to].trim_start();
        rest.is_empty() || rest.starts_with('#')
    }

    /// True if only spaces come before the start of `span` on its first line.
    pub fn starts_line(&self, span: Span) -> bool {
        let from = self.line_start(span.line);
        let to = self.offset(span.line, span.col);
        self.body[from..to].trim().is_empty()
    }
}

/// One replacement in a text body: the bytes `range` become `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn replace(range: Range<usize>, text: impl Into<String>) -> Edit {
        Edit {
            range,
            text: text.into(),
        }
    }

    pub fn insert(at: usize, text: impl Into<String>) -> Edit {
        Edit {
            range: at..at,
            text: text.into(),
        }
    }

    pub fn delete(range: Range<usize>) -> Edit {
        Edit {
            range,
            text: String::new(),
        }
    }
}

/// Applies edits to `body`. Edits must not overlap (an insert at the edge of a replaced
/// range is fine; several inserts at one offset keep their order). `None` if they overlap
/// or a range is not on character boundaries.
pub(crate) fn apply(body: &str, edits: &[Edit]) -> Option<String> {
    let mut sorted: Vec<(usize, &Edit)> = edits.iter().enumerate().collect();
    sorted.sort_by_key(|(i, e)| (e.range.start, e.range.end, *i));
    let mut out = String::with_capacity(body.len());
    let mut at = 0;
    for (_, e) in sorted {
        if e.range.start < at
            || e.range.end < e.range.start
            || e.range.end > body.len()
            || !body.is_char_boundary(e.range.start)
            || !body.is_char_boundary(e.range.end)
        {
            return None;
        }
        out.push_str(&body[at..e.range.start]);
        out.push_str(&e.text);
        at = e.range.end;
    }
    out.push_str(&body[at..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_count_characters_and_skip_the_bom() {
        let t = Text::new("\u{feff}a = \"Счёт 🐱\"; b = 1\r\n# c\r\n\r\nx");
        assert!(t.bom);
        assert_eq!(t.line_count(), 4);
        assert_eq!(t.line_text(1), "a = \"Счёт 🐱\"; b = 1");
        // `b` is the 15th character of line 1.
        assert_eq!(&t.body[t.offset(1, 15)..t.offset(1, 16)], "b");
        assert_eq!(t.eol(), "\r\n");
        assert!(t.is_comment(2));
        assert!(t.is_blank(3));
        assert!(t.is_code(1) && t.is_code(4));
        assert!(!t.has_break(4) && t.has_break(1));
        assert_eq!(t.full().len(), t.body.len() + 3);
    }

    #[test]
    fn multi_line_strings_are_code() {
        let t = Text::new("a = \"\"\"one\n# not a comment\n\"\"\"\n# comment\n");
        assert!(t.is_code(2));
        assert!(t.is_comment(4));
    }

    #[test]
    fn edits_apply_in_order_and_refuse_overlaps() {
        let body = "abcdef";
        let out = apply(
            body,
            &[
                Edit::replace(1..3, "X"),
                Edit::insert(0, ">"),
                Edit::insert(6, "<"),
            ],
        );
        assert_eq!(out.as_deref(), Some(">aXdef<"));
        assert!(apply(body, &[Edit::delete(1..4), Edit::delete(2..5)]).is_none());
        assert!(apply("é", &[Edit::delete(0..1)]).is_none());
    }
}
