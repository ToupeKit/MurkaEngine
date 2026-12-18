//! The shared value syntax (`docs/mscn.md` §4): a token cursor over the MurkaPL lexer's
//! output, the value parser and the canonical value writer.

use std::fmt::Write as _;

use murka_i18n::t;
use murka_lang::ast::MAX_NESTING;
use murka_lang::lexer::{is_ident_continue, is_ident_start, tokenize_data};
use murka_lang::token::{RESERVED_WORDS, Token, TokenKind, keyword};
use murka_lang::{Diagnostic, SourceId, Span};

use crate::value::{DataValue, TypedValue, VALUE_CONSTRUCTORS};
use crate::vfs::ResPath;

/// Lines that are longer than this are split (`docs/mscn.md` §5, rule 6).
pub const MAX_LINE: usize = 100;

/// A position in a data file (1-based line and column, in characters).
///
/// Positions never take part in equality, so `parse(write(x)) == x` holds for the data
/// types that carry them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pos(pub Span);

impl PartialEq for Pos {
    fn eq(&self, _: &Pos) -> bool {
        true
    }
}

impl Pos {
    pub fn line(&self) -> u32 {
        self.0.line
    }
    pub fn col(&self) -> u32 {
        self.0.col
    }
}

pub(crate) type PResult<T> = Result<T, Diagnostic>;

/// Walks the tokens of a data file. Newlines inside brackets are skipped (§4).
pub(crate) struct Cursor {
    tokens: Vec<Token>,
    pos: usize,
    pub source: SourceId,
}

impl Cursor {
    /// Tokenizes `text`; lexical errors are returned as they are.
    pub fn new(source: SourceId, text: &str) -> Result<Cursor, Vec<Diagnostic>> {
        let (tokens, diagnostics) = tokenize_data(source, text);
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        Ok(Cursor {
            tokens,
            pos: 0,
            source,
        })
    }

    pub fn peek(&self) -> &TokenKind {
        &self.tok().kind
    }

    pub fn peek_at(&self, offset: usize) -> &TokenKind {
        let i = (self.pos + offset).min(self.tokens.len().saturating_sub(1));
        &self.tokens[i].kind
    }

    fn tok(&self) -> &Token {
        // The lexer always ends the list with `Eof` and the cursor never moves past it.
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    pub fn span(&self) -> Span {
        self.tok().span
    }

    pub fn bump(&mut self) -> Token {
        let token = self.tok().clone();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        token
    }

    pub fn at(&self, kind: &TokenKind) -> bool {
        self.peek() == kind
    }

    pub fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    pub fn error(&self, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::error(self.source, span, message)
    }

    pub fn expected(&self, what: &str) -> Diagnostic {
        self.error(
            self.span(),
            t!(
                SceneSyntaxExpected,
                what = what,
                found = self.peek().to_string()
            ),
        )
    }

    pub fn expect(&mut self, kind: &TokenKind) -> PResult<Token> {
        if self.at(kind) {
            Ok(self.bump())
        } else {
            Err(self.expected(&kind.to_string()))
        }
    }

    pub fn expect_ident(&mut self, what: &str) -> PResult<(String, Span)> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Ok((name, span))
            }
            _ => Err(self.expected(what)),
        }
    }

    /// A name: a plain identifier or a quoted string (`"end" = 1`). The flag tells whether
    /// it was quoted.
    pub fn expect_name(&mut self, what: &str) -> PResult<(String, Span, bool)> {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Ok((name, span, false))
            }
            TokenKind::Str(name) => {
                let span = self.bump().span;
                Ok((name, span, true))
            }
            _ => Err(self.expected(what)),
        }
    }

    pub fn is_ident(&self, word: &str) -> bool {
        matches!(self.peek(), TokenKind::Ident(w) if w == word)
    }

    /// The end of a line: a newline, or the end of the file.
    pub fn expect_line_end(&mut self) -> PResult<()> {
        match self.peek() {
            TokenKind::Newline => {
                self.bump();
                Ok(())
            }
            TokenKind::Eof => Ok(()),
            _ => Err(self.expected(&t!(SceneExpectEndOfLine))),
        }
    }

    pub(crate) fn skip_newlines(&mut self) {
        while self.at(&TokenKind::Newline) {
            self.bump();
        }
    }

    /// Parses one value. `locals` are the names of the local resources declared so far
    /// (`None` where `$name` is not allowed, e.g. in the project manifest).
    pub fn value(&mut self, locals: Option<&[String]>) -> PResult<(DataValue, Span)> {
        self.value_at(locals, 0)
    }

    fn value_at(&mut self, locals: Option<&[String]>, depth: u32) -> PResult<(DataValue, Span)> {
        let start = self.span();
        if depth >= MAX_NESTING {
            return Err(self.error(start, t!(SceneSyntaxValueTooDeep, limit = MAX_NESTING)));
        }
        let value = match self.peek().clone() {
            TokenKind::Nil => {
                self.bump();
                DataValue::Nil
            }
            TokenKind::True => {
                self.bump();
                DataValue::Bool(true)
            }
            TokenKind::False => {
                self.bump();
                DataValue::Bool(false)
            }
            TokenKind::Minus => {
                self.bump();
                match self.peek().clone() {
                    TokenKind::Int(n) => {
                        self.bump();
                        let value = 0i64.checked_sub_unsigned(n).ok_or_else(|| {
                            self.error(start.to(self.span()), t!(SceneSyntaxIntTooSmall))
                        })?;
                        DataValue::Int(value)
                    }
                    TokenKind::Float(f) => {
                        self.bump();
                        DataValue::Float(-f)
                    }
                    _ => return Err(self.expected(&t!(SceneExpectNumberAfterMinus))),
                }
            }
            TokenKind::Int(n) => {
                let span = self.bump().span;
                let value =
                    i64::try_from(n).map_err(|_| self.error(span, t!(SceneSyntaxIntTooLarge)))?;
                DataValue::Int(value)
            }
            TokenKind::Float(f) => {
                self.bump();
                DataValue::Float(f)
            }
            TokenKind::Str(s) => {
                self.bump();
                DataValue::Str(s)
            }
            TokenKind::FString(_) => {
                return Err(self.error(start, t!(SceneSyntaxFstringNotAllowed)));
            }
            TokenKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip_newlines();
                    if self.eat(&TokenKind::RBracket) {
                        break;
                    }
                    items.push(self.value_at(locals, depth + 1)?.0);
                    self.skip_newlines();
                    if !self.eat(&TokenKind::Comma) {
                        self.skip_newlines();
                        self.expect(&TokenKind::RBracket)?;
                        break;
                    }
                }
                DataValue::List(items)
            }
            TokenKind::LBrace => {
                self.bump();
                let mut entries: Vec<(String, DataValue)> = Vec::new();
                // A set, so a map with very many keys (a save) is not O(n²) to read.
                let mut keys: std::collections::HashSet<String> = Default::default();
                loop {
                    self.skip_newlines();
                    if self.eat(&TokenKind::RBrace) {
                        break;
                    }
                    let key_span = self.span();
                    let key = match self.peek().clone() {
                        TokenKind::Ident(k) | TokenKind::Str(k) => {
                            self.bump();
                            k
                        }
                        _ => return Err(self.expected(&t!(SceneExpectMapKey))),
                    };
                    if !keys.insert(key.clone()) {
                        return Err(
                            self.error(key_span, t!(SceneSyntaxDuplicateMapKey, key = &key))
                        );
                    }
                    self.skip_newlines();
                    self.expect(&TokenKind::Colon)?;
                    self.skip_newlines();
                    let (value, _) = self.value_at(locals, depth + 1)?;
                    entries.push((key, value));
                    self.skip_newlines();
                    if !self.eat(&TokenKind::Comma) {
                        self.skip_newlines();
                        self.expect(&TokenKind::RBrace)?;
                        break;
                    }
                }
                DataValue::Map(entries)
            }
            TokenKind::Dollar => {
                self.bump();
                let (name, span) = self.expect_ident(&t!(SceneExpectLocalResName))?;
                match locals {
                    None => {
                        return Err(self.error(start.to(span), t!(SceneSyntaxDollarOnlyMscn)));
                    }
                    Some(names) if !names.contains(&name) => {
                        return Err(self
                            .error(start.to(span), t!(SceneSyntaxUnknownLocalRes, name = &name)));
                    }
                    Some(_) => {}
                }
                DataValue::LocalRes(name)
            }
            TokenKind::Ident(name) => {
                let name_span = self.bump().span;
                if !self.at(&TokenKind::LParen) {
                    return Err(self.error(name_span, t!(SceneSyntaxNotAValue, name = &name)));
                }
                if name == "res" {
                    return self.res_ref(start);
                }
                if !VALUE_CONSTRUCTORS.contains(&name.as_str()) {
                    return Err(self.error(
                        name_span,
                        t!(
                            SceneSyntaxUnknownValueType,
                            name = &name,
                            known = VALUE_CONSTRUCTORS.join(", ")
                        ),
                    ));
                }
                self.bump();
                let mut args = Vec::new();
                let mut named: Vec<(String, DataValue)> = Vec::new();
                loop {
                    self.skip_newlines();
                    if self.eat(&TokenKind::RParen) {
                        break;
                    }
                    let is_named = matches!(self.peek(), TokenKind::Ident(_))
                        && *self.peek_at(1) == TokenKind::Assign;
                    if is_named {
                        let (arg, arg_span) = self.expect_ident(&t!(SceneExpectArgumentName))?;
                        if named.iter().any(|(n, _)| *n == arg) {
                            return Err(
                                self.error(arg_span, t!(SceneSyntaxDuplicateArgument, name = &arg))
                            );
                        }
                        self.bump();
                        self.skip_newlines();
                        named.push((arg, self.value_at(locals, depth + 1)?.0));
                    } else {
                        if !named.is_empty() {
                            return Err(
                                self.error(self.span(), t!(SceneSyntaxPositionalAfterNamed))
                            );
                        }
                        args.push(self.value_at(locals, depth + 1)?.0);
                    }
                    self.skip_newlines();
                    if !self.eat(&TokenKind::Comma) {
                        self.skip_newlines();
                        self.expect(&TokenKind::RParen)?;
                        break;
                    }
                }
                DataValue::Typed(TypedValue { name, args, named })
            }
            _ => return Err(self.expected(&t!(SceneExpectValue))),
        };
        Ok((value, start.to(self.prev_span())))
    }

    /// `res("path")`; the cursor is on `(`.
    fn res_ref(&mut self, start: Span) -> PResult<(DataValue, Span)> {
        self.expect(&TokenKind::LParen)?;
        self.skip_newlines();
        let path_span = self.span();
        let TokenKind::Str(text) = self.peek().clone() else {
            return Err(self.expected(&t!(SceneExpectPathQuoted)));
        };
        self.bump();
        self.skip_newlines();
        self.expect(&TokenKind::RParen)?;
        let path = ResPath::new(&text).map_err(|e| self.error(path_span, e.to_string()))?;
        if path.is_root() {
            return Err(self.error(path_span, t!(SceneSyntaxEmptyResPath)));
        }
        Ok((DataValue::Res(path), start.to(self.prev_span())))
    }

    /// `res("path")` as a value of its own (for `instance` lines).
    pub fn expect_res(&mut self) -> PResult<(ResPath, Span)> {
        let start = self.span();
        if !self.is_ident("res") {
            return Err(self.expected(&t!(SceneExpectResCall)));
        }
        self.bump();
        match self.res_ref(start)? {
            (DataValue::Res(path), span) => Ok((path, span)),
            // `res_ref` only produces `Res`.
            (_, span) => Err(self.error(span, t!(SceneSyntaxExpectedRes))),
        }
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span
    }
}

/// Can `name` be read without quotes (a plain identifier in any script, not a keyword or
/// reserved word)? Writers use [`is_ascii_plain_name`].
pub fn is_plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_ident_start(first)
        && chars.all(is_ident_continue)
        && keyword(name).is_none()
        && !RESERVED_WORDS.contains(&name)
}

/// Is `name` written without quotes by the writers of data files (`.mscn`, `.mcol`, save
/// data, the manifest)? Only ASCII names: the readers accept bare names in any script, but
/// files written now must stay readable by 1.0 players and by the editor's Kotlin data reader
/// (`docs/m16.md` §3.5), so `Кот` is written `"Кот"`.
pub fn is_ascii_plain_name(name: &str) -> bool {
    name.is_ascii() && is_plain_name(name)
}

/// A string literal that the MurkaPL lexer reads back as `text`.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A map key or node name: bare when possible, quoted otherwise.
pub fn name_or_quoted(name: &str) -> String {
    if is_ascii_plain_name(name) {
        name.to_owned()
    } else {
        quote(name)
    }
}

/// A property or field name: bare when every dot-separated part is a plain identifier,
/// otherwise the whole name in quotes.
pub fn property_name(name: &str) -> String {
    if name.split('.').all(is_ascii_plain_name) {
        name.to_owned()
    } else {
        quote(name)
    }
}

/// Shortest round-trip float text, always with `.` or an exponent so it stays a float.
/// Non-finite values cannot be written (the syntax has no `inf`/`nan`) and become `0.0`;
/// callers validate values before saving.
pub fn format_float(f: f64) -> String {
    if !f.is_finite() {
        return "0.0".to_owned();
    }
    // `{:?}` is Rust's shortest round-trip form and always contains `.`, `e` or both.
    let text = format!("{f:?}");
    if text.contains(['.', 'e', 'E']) {
        text
    } else {
        format!("{text}.0")
    }
}

/// The value on one line.
pub fn inline(value: &DataValue) -> String {
    let mut out = String::new();
    write_inline(value, &mut out);
    out
}

fn write_inline(value: &DataValue, out: &mut String) {
    match value {
        DataValue::Nil => out.push_str("nil"),
        DataValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        DataValue::Int(i) => {
            let _ = write!(out, "{i}");
        }
        DataValue::Float(f) => out.push_str(&format_float(*f)),
        DataValue::Str(s) => out.push_str(&quote(s)),
        DataValue::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_inline(item, out);
            }
            out.push(']');
        }
        DataValue::Map(entries) => {
            out.push('{');
            for (i, (key, item)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&name_or_quoted(key));
                out.push_str(": ");
                write_inline(item, out);
            }
            out.push('}');
        }
        DataValue::Res(path) => {
            out.push_str("res(");
            out.push_str(&quote(path.as_str()));
            out.push(')');
        }
        DataValue::LocalRes(name) => {
            out.push('$');
            out.push_str(name);
        }
        DataValue::Typed(t) => {
            out.push_str(&t.name);
            out.push('(');
            let mut first = true;
            for arg in &t.args {
                if !first {
                    out.push_str(", ");
                }
                first = false;
                write_inline(arg, out);
            }
            for (name, arg) in &t.named {
                if !first {
                    out.push_str(", ");
                }
                first = false;
                out.push_str(name);
                out.push_str(" = ");
                write_inline(arg, out);
            }
            out.push(')');
        }
    }
}

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("    ");
    }
}

/// Writes `value` after `prefix` (already written, `prefix_len` characters) on a line
/// indented `level` times: on one line if it fits into [`MAX_LINE`] columns, otherwise one
/// element per line with a trailing comma. Ends without a newline.
pub fn write_value(value: &DataValue, level: usize, prefix_len: usize, out: &mut String) {
    let one_line = inline(value);
    let width = level * 4 + prefix_len + one_line.chars().count();
    let splittable = match value {
        DataValue::List(items) => !items.is_empty(),
        DataValue::Map(entries) => !entries.is_empty(),
        DataValue::Typed(t) => !t.args.is_empty() || !t.named.is_empty(),
        _ => false,
    };
    if width <= MAX_LINE || !splittable {
        out.push_str(&one_line);
        return;
    }
    let close = match value {
        DataValue::List(items) => {
            out.push_str("[\n");
            for item in items {
                indent(out, level + 1);
                write_value(item, level + 1, 0, out);
                out.push_str(",\n");
            }
            ']'
        }
        DataValue::Map(entries) => {
            out.push_str("{\n");
            for (key, item) in entries {
                indent(out, level + 1);
                let key = format!("{}: ", name_or_quoted(key));
                out.push_str(&key);
                write_value(item, level + 1, key.chars().count(), out);
                out.push_str(",\n");
            }
            '}'
        }
        DataValue::Typed(t) => {
            out.push_str(&t.name);
            out.push_str("(\n");
            for arg in &t.args {
                indent(out, level + 1);
                write_value(arg, level + 1, 0, out);
                out.push_str(",\n");
            }
            for (name, arg) in &t.named {
                indent(out, level + 1);
                let prefix = format!("{name} = ");
                out.push_str(&prefix);
                write_value(arg, level + 1, prefix.chars().count(), out);
                out.push_str(",\n");
            }
            ')'
        }
        // `splittable` is only true for the three kinds above.
        _ => return,
    };
    indent(out, level);
    out.push(close);
}

/// Writes `name = value` as one (possibly split) line, with the newline.
pub fn write_assignment(name: &str, value: &DataValue, level: usize, out: &mut String) {
    indent(out, level);
    let prefix = format!("{} = ", property_name(name));
    out.push_str(&prefix);
    write_value(value, level, prefix.chars().count(), out);
    out.push('\n');
}

pub(crate) fn write_indent(out: &mut String, level: usize) {
    indent(out, level);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<DataValue, String> {
        let mut c = Cursor::new(SourceId(0), text).map_err(|d| d[0].message.clone())?;
        let v = c
            .value(Some(&["frames".to_owned()]))
            .map_err(|d| d.message)?
            .0;
        if !c.at(&TokenKind::Eof) && !c.at(&TokenKind::Newline) {
            return Err("trailing".into());
        }
        Ok(v)
    }

    #[test]
    fn scalars() {
        assert_eq!(parse("nil"), Ok(DataValue::Nil));
        assert_eq!(parse("true"), Ok(DataValue::Bool(true)));
        assert_eq!(parse("-7"), Ok(DataValue::Int(-7)));
        assert_eq!(parse("0xFF"), Ok(DataValue::Int(255)));
        assert_eq!(parse("-9223372036854775808"), Ok(DataValue::Int(i64::MIN)));
        assert!(parse("9223372036854775808").is_err());
        assert_eq!(parse("1e-3"), Ok(DataValue::Float(0.001)));
        assert_eq!(parse("-0.25"), Ok(DataValue::Float(-0.25)));
        assert_eq!(parse("\"a\\nb\""), Ok(DataValue::Str("a\nb".into())));
        assert_eq!(parse("$frames"), Ok(DataValue::LocalRes("frames".into())));
        assert!(
            parse("$other")
                .unwrap_err()
                .contains("unknown local resource")
        );
        assert!(parse("f\"x\"").unwrap_err().contains("f-strings"));
        assert!(parse("red").unwrap_err().contains("not a value"));
        assert!(
            parse("Vec2(1, 2)")
                .unwrap_err()
                .contains("unknown value type")
        );
    }

    #[test]
    fn containers_span_lines() {
        let v = parse("[1,\n 2,\n]").unwrap();
        assert_eq!(
            v,
            DataValue::List(vec![DataValue::Int(1), DataValue::Int(2)])
        );
        let v = parse("{a: 1, \"two words\": [true]}").unwrap();
        assert_eq!(
            v.get("two words"),
            Some(&DataValue::List(vec![DataValue::Bool(true)]))
        );
        assert!(
            parse("{a: 1, a: 2}")
                .unwrap_err()
                .contains("duplicate map key")
        );
        let v = parse("RGBA(1, 2, 3, 4)").unwrap();
        assert!(matches!(v, DataValue::Typed(ref t) if t.args.len() == 4));
        assert!(
            parse("res(\"../x.png\")")
                .unwrap_err()
                .contains("leaves the project")
        );
        assert_eq!(
            parse("res(\"a/./b.png\")"),
            Ok(DataValue::Res(ResPath::new("a/b.png").unwrap()))
        );
    }

    #[test]
    fn nesting_limit() {
        let deep = "[".repeat(200) + &"]".repeat(200);
        assert!(parse(&deep).unwrap_err().contains("nested too deeply"));
    }

    #[test]
    fn writer_round_trips() {
        let values = [
            DataValue::Float(1.0),
            DataValue::Float(0.1),
            DataValue::Float(1e-7),
            DataValue::Float(1e300),
            DataValue::Float(-2.5),
            DataValue::Int(i64::MIN),
            DataValue::Str("quote \" back \\ tab \t nl \n bell \u{7}".into()),
            DataValue::Map(vec![
                ("end".into(), DataValue::Int(1)),
                ("ok".into(), DataValue::Nil),
                ("".into(), DataValue::Bool(false)),
            ]),
        ];
        for v in values {
            assert_eq!(parse(&inline(&v)), Ok(v.clone()), "{}", inline(&v));
        }
        assert_eq!(format_float(2.0), "2.0");
        assert_eq!(format_float(f64::NAN), "0.0");
    }

    #[test]
    fn long_values_split() {
        let long = DataValue::List((0..40).map(DataValue::Int).collect());
        let mut out = String::new();
        write_assignment("frames", &long, 1, &mut out);
        assert!(out.starts_with("    frames = [\n        0,\n"));
        assert!(out.ends_with("        39,\n    ]\n"));
        let mut c = Cursor::new(
            SourceId(0),
            out.trim_start().trim_start_matches("frames = "),
        )
        .unwrap();
        assert_eq!(c.value(None).unwrap().0, long);
        assert!(is_plain_name("speed"));
        assert!(!is_plain_name("end"));
        assert!(!is_plain_name("yield"));
        assert!(!is_plain_name("Score Label"));
    }

    #[test]
    fn non_latin_names_are_read_bare_but_written_quoted() {
        assert!(is_plain_name("Кот"));
        assert!(!is_ascii_plain_name("Кот"));
        assert!(is_ascii_plain_name("Cat"));
        assert!(!is_ascii_plain_name("end"));
        assert_eq!(name_or_quoted("Кот"), "\"Кот\"");
        assert_eq!(name_or_quoted("Cat"), "Cat");
        assert_eq!(property_name("їжак.x"), "\"їжак.x\"");
        // Readers accept both spellings of a key.
        for text in ["{Кот: 1, їжак: 2}", "{\"Кот\": 1, \"їжак\": 2}"] {
            let mut c = Cursor::new(SourceId(0), text).unwrap();
            let value = c.value(None).unwrap().0;
            let DataValue::Map(entries) = value else {
                panic!("not a map: {value:?}");
            };
            let keys: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(keys, vec!["Кот", "їжак"]);
        }
    }
}
