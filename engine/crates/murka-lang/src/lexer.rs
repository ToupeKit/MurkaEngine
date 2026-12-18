//! Lexer: UTF-8 source text to tokens (`docs/murkapl.md` §2).
//!
//! Works on `char`s, never raw bytes, and counts columns in characters. Every identifier
//! decision goes through [`is_ident_start`] and [`is_ident_continue`]: names may use the letters
//! of any script (`docs/m16.md` §3).
//!
//! Newlines: the lexer emits `Newline` tokens, drops repeated ones and drops a newline that
//! follows a token which cannot end an expression (§2.6). Ignoring newlines inside brackets is
//! the parser's job, because a function literal inside brackets has statements of its own.

use murka_i18n::t;

use crate::ast::MAX_NESTING;
use crate::diagnostic::Diagnostic;
use crate::source::{SourceId, Span};
use crate::token::{FStringPiece, RESERVED_WORDS, Token, TokenKind, keyword};

/// Can `c` start an identifier? `_` or a letter of any script (Unicode `Alphabetic`). Combining
/// marks are never part of a name, even the few that are `Alphabetic`: without normalization
/// `й` and `и` + U+0306 would be two different names that look the same (`docs/m16.md` §3.3).
pub fn is_ident_start(c: char) -> bool {
    c == '_' || (c.is_alphabetic() && !is_combining_mark(c))
}

/// Can `c` continue an identifier? Digits only as ASCII `0-9`, so `x²` and the digits of other
/// scripts are not names (`docs/m16.md` §3.2).
pub fn is_ident_continue(c: char) -> bool {
    c.is_ascii_digit() || is_ident_start(c)
}

/// Is `name` a whole identifier that is not a keyword (it can be written without quotes)?
pub fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_ident_start)
        && chars.all(is_ident_continue)
        && keyword(name).is_none()
}

/// A combining mark: an accent typed as a separate character after its letter. The blocks of
/// combining marks of the scripts our users write; std has no general category, and a table
/// of every `Mn` character would be a dependency (`docs/m16.md` §3.2).
pub fn is_combining_mark(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0300..=0x036F         // Combining Diacritical Marks (U+0306 breve, U+0308 diaeresis)
            | 0x0483..=0x0489   // Cyrillic combining marks
            | 0x1AB0..=0x1AFF   // Combining Diacritical Marks Extended
            | 0x1DC0..=0x1DFF   // Combining Diacritical Marks Supplement
            | 0x20D0..=0x20FF   // Combining Diacritical Marks for Symbols
            | 0xFE20..=0xFE2F // Combining Half Marks
    )
}

/// `c` as shown in a message: invisible characters (a zero-width space, a soft hyphen) by
/// their code, so the message does not show empty quotes.
fn shown_char(c: char) -> String {
    let invisible = matches!(
        u32::from(c),
        0x00AD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0xFEFF
    );
    if invisible {
        format!("U+{:04X}", u32::from(c))
    } else {
        c.to_string()
    }
}

/// Splits `text` into tokens. Always returns a token list ending with `Eof`; lexical errors are
/// returned alongside (the parser still runs so it can report more errors).
pub fn tokenize(source: SourceId, text: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    let (tokens, diagnostics, _) = tokenize_checked(source, text);
    (tokens, diagnostics)
}

/// Like [`tokenize`]; the flag is true when the nesting limit stopped the lexer. The rest of
/// the input was skipped then, so the parser must not report follow-up errors.
pub fn tokenize_checked(source: SourceId, text: &str) -> (Vec<Token>, Vec<Diagnostic>, bool) {
    let lexed = tokenize_full(source, text);
    (lexed.tokens, lexed.diagnostics, lexed.aborted)
}

/// The result of [`tokenize_full`].
pub(crate) struct Lexed {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
    /// The nesting limit stopped the lexer (see [`tokenize_checked`]).
    pub aborted: bool,
    /// Where the first error that breaks the rest of the token stream starts (an
    /// unterminated string or f-string `{`): the parser's errors after it are follow-ups.
    pub fatal: Option<(u32, u32)>,
}

/// Like [`tokenize_checked`], also with the position of the first fatal error.
pub(crate) fn tokenize_full(source: SourceId, text: &str) -> Lexed {
    let mut lexer = Lexer::new(source, text);
    let (tokens, diagnostics, aborted) = run(&mut lexer);
    Lexed {
        tokens,
        diagnostics,
        aborted,
        fatal: lexer.fatal,
    }
}

/// Tokenizes a data file in the shared value syntax (`.mscn`, `project.mproj`, save files;
/// `docs/mscn.md` §4). The same rules as [`tokenize`], except that `$` is a token
/// ([`TokenKind::Dollar`]) for local resource references, so strings and numbers behave
/// exactly as in scripts.
pub fn tokenize_data(source: SourceId, text: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut lexer = Lexer::new(source, text);
    lexer.data_mode = true;
    let (tokens, diagnostics, _) = run(&mut lexer);
    (tokens, diagnostics)
}

fn run(lexer: &mut Lexer) -> (Vec<Token>, Vec<Diagnostic>, bool) {
    let mut tokens: Vec<Token> = Vec::new();
    while let Some(token) = lexer.scan() {
        if token.kind == TokenKind::Newline {
            lexer.slashes_are_comment = true;
            let suppress = match tokens.last() {
                None => true,
                Some(last) => last.kind == TokenKind::Newline || last.kind.continues_line(),
            };
            if suppress {
                continue;
            }
        } else {
            lexer.slashes_are_comment = ends_block_header(&token.kind);
        }
        tokens.push(token);
    }
    let (line, col) = (lexer.line, lexer.col);
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(line, col, line, col),
    });
    (
        tokens,
        std::mem::take(&mut lexer.diagnostics),
        lexer.fstring_aborted,
    )
}

/// After these tokens no expression can follow on the line, so `//` there is a comment
/// in the style of other languages (`if x then // check`), not the `//` operator.
fn ends_block_header(kind: &TokenKind) -> bool {
    use TokenKind::*;
    matches!(kind, Then | Do | Else | End | Semicolon | Colon)
}

struct Lexer {
    source: SourceId,
    chars: Vec<char>,
    pos: usize,
    line: u32,
    col: u32,
    diagnostics: Vec<Diagnostic>,
    /// How many f-string expressions we are inside (they nest: `f"{f"{...}"}"`).
    fstring_depth: u32,
    /// Set when the nesting limit was hit inside an f-string: the rest of the input is skipped
    /// and every enclosing f-string gives up silently, so only the limit error is reported.
    fstring_aborted: bool,
    /// Set by [`tokenize_data`]: `$` is a token.
    data_mode: bool,
    /// See [`Lexed::fatal`].
    fatal: Option<(u32, u32)>,
    /// A token made up while recovering from a mistake (`x++` gives `+=` and then `1`).
    pending: Option<Token>,
    /// Nothing that `//` could divide comes before it on this line (the start of a line,
    /// or after `then`, `do`, `end`, ...): `//` there is a comment from another language.
    slashes_are_comment: bool,
}

impl Lexer {
    fn new(source: SourceId, text: &str) -> Self {
        let mut chars: Vec<char> = text.chars().collect();
        if chars.first() == Some(&'\u{feff}') {
            chars.remove(0);
        }
        Lexer {
            source,
            chars,
            pos: 0,
            line: 1,
            col: 1,
            diagnostics: Vec::new(),
            fstring_depth: 0,
            fstring_aborted: false,
            data_mode: false,
            fatal: None,
            pending: None,
            slashes_are_comment: true,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn eat(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn here(&self) -> (u32, u32) {
        (self.line, self.col)
    }

    fn span_from(&self, start: (u32, u32)) -> Span {
        Span::new(start.0, start.1, self.line, self.col)
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(self.source, span, message));
    }

    /// An error with hint lines (`example: ...`).
    fn error_hints(&mut self, span: Span, message: impl Into<String>, hints: &[&str]) {
        self.diagnostics.push(
            Diagnostic::error(self.source, span, message)
                .with_hints(hints.iter().map(|h| (*h).to_owned())),
        );
    }

    /// An error after which the token stream is broken (see [`Lexed::fatal`]).
    fn fatal_error(&mut self, span: Span, message: impl Into<String>) {
        self.fatal.get_or_insert((span.line, span.col));
        self.error(span, message);
    }

    /// Only spaces (and maybe a comment) are left on this line, or the input ends: the
    /// statement ends here.
    fn at_statement_end(&self) -> bool {
        let mut i = self.pos;
        while let Some(&c) = self.chars.get(i) {
            match c {
                ' ' | '\t' | '\r' => i += 1,
                '\n' | '#' | ';' | ')' => return true,
                _ => return false,
            }
        }
        true
    }

    /// Scans the next token, skipping spaces and comments. Returns raw `Newline` tokens (one
    /// per line break) and `None` at the end of the input.
    fn scan(&mut self) -> Option<Token> {
        if let Some(token) = self.pending.take() {
            return Some(token);
        }
        loop {
            let start = self.here();
            let c = self.peek()?;
            match c {
                ' ' | '\t' | '\r' => {
                    self.advance();
                }
                '#' => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.advance();
                    }
                }
                '\n' => {
                    self.advance();
                    return Some(Token {
                        kind: TokenKind::Newline,
                        span: Span::new(start.0, start.1, start.0, start.1 + 1),
                    });
                }
                _ => {
                    if let Some(kind) = self.scan_significant(c, start) {
                        return Some(Token {
                            kind,
                            span: self.span_from(start),
                        });
                    }
                    // Invalid input was reported and skipped; keep scanning.
                }
            }
        }
    }

    /// Scans a token that starts with `c` (not whitespace or a comment). Returns `None` when
    /// the characters were invalid and skipped.
    fn scan_significant(&mut self, c: char, start: (u32, u32)) -> Option<TokenKind> {
        if c.is_ascii_digit() {
            return Some(self.scan_number(start));
        }
        if c == 'f' && matches!(self.peek_at(1), Some('"' | '\'')) {
            self.advance();
            return Some(self.scan_string(start, true));
        }
        if is_ident_start(c) {
            return Some(self.scan_word(start));
        }
        if is_combining_mark(c) {
            // An accent after a space or a symbol: not part of anything.
            self.advance();
            let span = self.span_from(start);
            self.combining_mark_error(span, c);
            return None;
        }
        if c == '"' || c == '\'' {
            return Some(self.scan_string(start, false));
        }
        self.advance();
        use TokenKind::*;
        let kind = match c {
            '+' if self.peek() == Some('+') => return Some(self.increment(start, PlusEq, "++")),
            '+' => self.with_eq(Plus, PlusEq),
            '-' if self.peek() == Some('-') && {
                // `a--b` is `a - (-b)`; only `x--` at the end of a statement is a mistake.
                let mut probe = self.pos + 1;
                while matches!(self.chars.get(probe), Some(' ' | '\t' | '\r')) {
                    probe += 1;
                }
                matches!(self.chars.get(probe), None | Some('\n' | '#' | ';'))
            } =>
            {
                return Some(self.increment(start, MinusEq, "--"));
            }
            '-' => {
                if self.eat('=') {
                    MinusEq
                } else if self.eat('>') {
                    Arrow
                } else {
                    Minus
                }
            }
            '*' => {
                if self.eat('*') {
                    self.with_eq(StarStar, StarStarEq)
                } else {
                    self.with_eq(Star, StarEq)
                }
            }
            '/' => {
                if self.peek() == Some('/') && self.fstring_depth == 0 && self.slashes_are_comment {
                    // `// comment` from other languages (see `slashes_are_comment`).
                    self.advance();
                    let span = self.span_from(start);
                    self.error_hints(
                        span,
                        t!(LangLexSlashComment),
                        &["example: # this is a comment"],
                    );
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.advance();
                    }
                    return None;
                }
                if self.eat('/') {
                    self.with_eq(SlashSlash, SlashSlashEq)
                } else {
                    self.with_eq(Slash, SlashEq)
                }
            }
            '%' => self.with_eq(Percent, PercentEq),
            '&' => Amp,
            '|' => Pipe,
            '^' => Caret,
            '~' if self.peek() == Some('=') => {
                self.advance();
                let span = self.span_from(start);
                self.error_hints(span, t!(LangLexTildeEq), &["example: if lives != 0 then"]);
                NotEq
            }
            '~' => Tilde,
            '<' => {
                if self.eat('<') {
                    Shl
                } else {
                    self.with_eq(Lt, Le)
                }
            }
            '>' => {
                if self.eat('>') {
                    Shr
                } else {
                    self.with_eq(Gt, Ge)
                }
            }
            '=' if self.peek() == Some('=') && self.peek_at(1) == Some('=') => {
                self.advance();
                self.advance();
                let span = self.span_from(start);
                self.error_hints(span, t!(LangLexTripleEq), &["example: if lives == 0 then"]);
                EqEq
            }
            '=' => self.with_eq(Assign, EqEq),
            '!' => {
                if self.eat('=') {
                    if self.eat('=') {
                        let span = self.span_from(start);
                        self.error_hints(
                            span,
                            t!(LangLexBangEqEq),
                            &["example: if lives != 0 then"],
                        );
                    }
                    NotEq
                } else {
                    let span = self.span_from(start);
                    self.error(span, t!(LangLexBang));
                    return None;
                }
            }
            '(' => LParen,
            ')' => RParen,
            '[' => LBracket,
            ']' => RBracket,
            '{' => LBrace,
            '}' => RBrace,
            ',' => Comma,
            ':' => Colon,
            ';' => Semicolon,
            '$' if self.data_mode => Dollar,
            '.' => {
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    // Consume the digits so the error is reported once.
                    while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '_') {
                        self.advance();
                    }
                    let span = self.span_from(start);
                    self.error(span, t!(LangLexLeadingDot));
                    return Some(Float(0.0));
                }
                if self.peek() == Some('.') && !self.data_mode {
                    // `"a" .. "b"` (Lua): joined with `+` here.
                    self.advance();
                    let span = self.span_from(start);
                    self.error_hints(
                        span,
                        t!(LangLexDotDot),
                        &[
                            "example: var label = \"Score: \" + str(score)",
                            "example: var label = f\"Score: {score}\"",
                            &format!("note: {}", t!(LangLexDotDotNote)),
                        ],
                    );
                    return Some(Plus);
                }
                Dot
            }
            other => {
                let span = self.span_from(start);
                self.error(span, t!(LangLexUnexpectedChar, char = other.to_string()));
                return None;
            }
        };
        Some(kind)
    }

    /// `x++` / `x--` (C, JavaScript): reported, and read as `x += 1` / `x -= 1` when the
    /// statement ends there, so the rest of the file parses normally. The first `+` or `-`
    /// is consumed.
    fn increment(&mut self, start: (u32, u32), compound: TokenKind, op: &str) -> TokenKind {
        self.advance();
        let span = self.span_from(start);
        let fix = if op == "++" { "x += 1" } else { "x -= 1" };
        let example = format!("example: {fix}");
        self.error_hints(
            span,
            t!(LangLexNoIncrement, op = op, fix = fix),
            &[example.as_str()],
        );
        if self.at_statement_end() {
            self.pending = Some(Token {
                kind: TokenKind::Int(1),
                span,
            });
            compound
        } else if op == "++" {
            TokenKind::Plus
        } else {
            TokenKind::Minus
        }
    }

    fn with_eq(&mut self, plain: TokenKind, with_eq: TokenKind) -> TokenKind {
        if self.eat('=') { with_eq } else { plain }
    }

    fn scan_word(&mut self, start: (u32, u32)) -> TokenKind {
        let mut word = String::new();
        let mut bad = false;
        while let Some(c) = self.peek() {
            let at = self.here();
            if is_ident_continue(c) {
                word.push(c);
                self.advance();
            } else if is_combining_mark(c) {
                self.advance();
                let span = self.span_from(at);
                self.combining_mark_error(span, c);
                bad = true;
                word.push(c);
            } else if self.is_glued_bad_char(c) {
                self.advance();
                let span = self.span_from(at);
                self.error_hints(
                    span,
                    t!(LangLexBadNameChar, ch = shown_char(c)),
                    &["example: var cat2 = 1", "example: var big_cat = 1"],
                );
                bad = true;
                word.push(c);
            } else {
                break;
            }
        }
        let span = self.span_from(start);
        if bad {
            // Still produce a name so the parser does not report follow-up errors.
            return TokenKind::Ident(word);
        }
        if let Some(kind) = keyword(&word) {
            return kind;
        }
        if let Some(kind) = self.keyword_lookalike(&word, span) {
            return kind;
        }
        if RESERVED_WORDS.contains(&word.as_str()) {
            self.error(span, t!(LangLexReservedWord, word = word));
        }
        TokenKind::Ident(word)
    }

    /// A character right after a letter that cannot be in a name and has no meaning of its
    /// own there (`кот😺`, `a$b`, `x²`). Operators and brackets end the name as usual.
    fn is_glued_bad_char(&self, c: char) -> bool {
        if c.is_ascii() {
            matches!(c, '@' | '?' | '`') || (c == '$' && !self.data_mode)
        } else {
            !c.is_whitespace()
        }
    }

    /// `еnd` or `іf` typed with a Cyrillic (or Greek) letter: an error, and the keyword token,
    /// so the rest of the file parses as the user meant (`docs/m16.md` §3.4).
    fn keyword_lookalike(&mut self, word: &str, span: Span) -> Option<TokenKind> {
        if word.is_ascii() {
            return None;
        }
        let latin = crate::lookalike::skeleton(word);
        let kind = keyword(&latin)?;
        let (ch, script) = word
            .chars()
            .find_map(|c| crate::lookalike::latin_twin(c).map(|(_, s)| (c, s)))?;
        let example = format!("example: {latin}");
        self.error_hints(
            span,
            t!(
                LangLexKeywordLookalike,
                word = word,
                keyword = latin.as_ref(),
                ch = ch.to_string(),
                script = script.text()
            ),
            &[example.as_str()],
        );
        Some(kind)
    }

    /// An unterminated text that starts with an apostrophe glued to a letter (`м'ята = 1`,
    /// `docs/m16.md` §3.6).
    fn apostrophe_error(&mut self, span: Span) {
        self.fatal.get_or_insert((span.line, span.col));
        self.error_hints(
            span,
            t!(LangLexApostropheInName),
            &["example: var мята = 1", "example: var м_ята = 1"],
        );
    }

    /// A combining mark inside (or after) a name (`docs/m16.md` §3.3).
    fn combining_mark_error(&mut self, span: Span, c: char) {
        let code = format!("U+{:04X}", u32::from(c));
        self.error_hints(
            span,
            t!(LangLexCombiningMark, code = code),
            &["example: var ёжик = 1", "example: var їжак = 1"],
        );
    }

    /// Collects digits of the given radix and `_` separators. Returns the digits without
    /// separators and whether every `_` sat between two digits.
    fn scan_digits(&mut self, radix: u32, out: &mut String) -> bool {
        let mut ok = true;
        let mut prev_digit = false;
        while let Some(c) = self.peek() {
            if c.is_digit(radix) {
                out.push(c);
                prev_digit = true;
            } else if c == '_' {
                let next_digit = self.peek_at(1).is_some_and(|n| n.is_digit(radix));
                if !prev_digit || !next_digit {
                    ok = false;
                }
                prev_digit = false;
            } else {
                break;
            }
            self.advance();
        }
        ok
    }

    fn scan_number(&mut self, start: (u32, u32)) -> TokenKind {
        let mut digits = String::new();
        let mut separators_ok = true;
        let radix = match (self.peek(), self.peek_at(1)) {
            (Some('0'), Some('x' | 'X')) => 16,
            (Some('0'), Some('b' | 'B')) => 2,
            _ => 10,
        };
        let mut is_float = false;
        if radix != 10 {
            self.advance();
            self.advance();
            // A separator right after the prefix ("0x_FF") is fine in many languages; MurkaPL
            // only allows it between digits.
            separators_ok &= self.scan_digits(radix, &mut digits);
        } else {
            separators_ok &= self.scan_digits(10, &mut digits);
            if self.peek() == Some('.') && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                self.advance();
                digits.push('.');
                separators_ok &= self.scan_digits(10, &mut digits);
            }
            if matches!(self.peek(), Some('e' | 'E')) {
                let sign = matches!(self.peek_at(1), Some('+' | '-'));
                let digit_at = if sign { 2 } else { 1 };
                if self.peek_at(digit_at).is_some_and(|c| c.is_ascii_digit()) {
                    is_float = true;
                    self.advance();
                    digits.push('e');
                    if sign {
                        if let Some(s) = self.advance() {
                            digits.push(s);
                        }
                    }
                    separators_ok &= self.scan_digits(10, &mut digits);
                }
            }
        }
        // "12abc" or "0x" with no digits: report the whole word as one bad literal.
        let mut trailing = String::new();
        while let Some(c) = self
            .peek()
            .filter(|&c| is_ident_continue(c) || is_combining_mark(c))
        {
            trailing.push(c);
            self.advance();
        }
        let span = self.span_from(start);
        if !trailing.is_empty() || digits.is_empty() {
            match crate::ast::TimeUnit::from_word(&trailing) {
                // `every 1s do`: a time unit glued to its number (`docs/m16.md` §5.2).
                Some(_) if radix == 10 && !digits.is_empty() => {
                    let hint = crate::docs::note_line(&t!(
                        LangLexNumberUnitGlued,
                        number = digits.as_str(),
                        unit = trailing.as_str()
                    ));
                    self.error_hints(span, t!(LangLexBadNumber), &[hint.as_str()]);
                }
                _ => self.error(span, t!(LangLexBadNumber)),
            }
            return TokenKind::Int(0);
        }
        if !separators_ok {
            self.error(span, t!(LangLexNumberUnderscore));
        }
        if is_float {
            match digits.parse::<f64>() {
                Ok(f) if f.is_finite() => TokenKind::Float(f),
                _ => {
                    self.error(span, t!(LangLexFloatRange));
                    TokenKind::Float(0.0)
                }
            }
        } else {
            match u64::from_str_radix(&digits, radix) {
                Ok(n) => TokenKind::Int(n),
                Err(_) => {
                    self.error(span, t!(LangLexIntTooLarge));
                    TokenKind::Int(0)
                }
            }
        }
    }

    /// Scans a string or f-string; the `f` prefix is already consumed. The opening quote is
    /// the current character.
    fn scan_string(&mut self, start: (u32, u32), is_f: bool) -> TokenKind {
        // `м'ята` (Ukrainian words): a quote right after a letter is an apostrophe the user
        // meant as part of the name. It still starts a text; only the message changes.
        let after_letter = !is_f
            && self
                .pos
                .checked_sub(1)
                .and_then(|i| self.chars.get(i))
                .is_some_and(|c| c.is_alphabetic());
        let Some(quote) = self.advance() else {
            return TokenKind::Str(String::new());
        };
        let apostrophe = after_letter && quote == '\'';
        let triple = quote == '"' && self.peek() == Some('"') && self.peek_at(1) == Some('"');
        if triple {
            self.advance();
            self.advance();
            // A newline right after the opening quotes is dropped (§11.1).
            if self.peek() == Some('\r') && self.peek_at(1) == Some('\n') {
                self.advance();
            }
            self.eat('\n');
        }
        let mut pieces: Vec<FStringPiece> = Vec::new();
        let mut text = String::new();
        loop {
            let Some(c) = self.peek() else {
                let span = self.span_from(start);
                if apostrophe {
                    self.apostrophe_error(span);
                } else {
                    self.fatal_error(span, t!(LangLexUnterminatedString));
                }
                break;
            };
            if c == '\n' && !triple {
                let span = self.span_from(start);
                if apostrophe {
                    self.apostrophe_error(span);
                } else {
                    self.fatal_error(span, t!(LangLexUnterminatedStringMultiline));
                }
                break;
            }
            if c == quote {
                if !triple {
                    self.advance();
                    break;
                }
                if self.peek_at(1) == Some('"') && self.peek_at(2) == Some('"') {
                    self.advance();
                    self.advance();
                    self.advance();
                    break;
                }
            }
            if c == '\\' {
                if let Some(ch) = self.scan_escape() {
                    text.push(ch);
                }
                continue;
            }
            if c == '\r' && self.peek_at(1) == Some('\n') {
                // CRLF inside a multi-line string becomes LF.
                self.advance();
                continue;
            }
            if is_f && c == '{' {
                if self.peek_at(1) == Some('{') {
                    self.advance();
                    self.advance();
                    text.push('{');
                    continue;
                }
                if !text.is_empty() {
                    pieces.push(FStringPiece::Text(std::mem::take(&mut text)));
                }
                if !self.scan_fstring_expr(triple, quote, &mut pieces) {
                    // The f-string ended badly (end of line or file); stop here.
                    break;
                }
                continue;
            }
            if is_f && c == '}' {
                let here = self.here();
                self.advance();
                if !self.eat('}') {
                    let span = self.span_from(here);
                    self.error(
                        span,
                        "single '}' in f-string (write '}}' for a literal brace)",
                    );
                }
                text.push('}');
                continue;
            }
            self.advance();
            text.push(c);
        }
        if is_f {
            if !text.is_empty() {
                pieces.push(FStringPiece::Text(text));
            }
            TokenKind::FString(pieces)
        } else {
            TokenKind::Str(text)
        }
    }

    /// Scans `{expr}` inside an f-string; the current character is `{`. Returns false if the
    /// f-string cannot continue (the expression ran into the end of the line or file).
    fn scan_fstring_expr(
        &mut self,
        triple: bool,
        quote: char,
        pieces: &mut Vec<FStringPiece>,
    ) -> bool {
        let open = self.here();
        if self.fstring_depth >= MAX_NESTING {
            let span = self.span_from(open);
            self.error(span, t!(LangLexNestedTooDeeply, limit = MAX_NESTING));
            // Skip the rest of the input so the enclosing f-strings do not report follow-up
            // errors about the text that is left.
            while self.peek().is_some() {
                self.advance();
            }
            self.fstring_aborted = true;
            return false;
        }
        self.fstring_depth += 1;
        let done = self.scan_fstring_expr_tokens(open, triple, quote, pieces);
        self.fstring_depth -= 1;
        done
    }

    /// The tokens of one `{expr}`. Strings inside it may use the f-string's own quote
    /// (`f"{load.data("best", 0)}"`, like Python 3.12) or that quote escaped
    /// (`f"{load.data(\"best\", 0)}"`, see [`Lexer::scan_escaped_string`]).
    fn scan_fstring_expr_tokens(
        &mut self,
        open: (u32, u32),
        triple: bool,
        quote: char,
        pieces: &mut Vec<FStringPiece>,
    ) -> bool {
        self.advance();
        let mut tokens = Vec::new();
        let mut depth = 0u32;
        // Errors inside an expression that never ends are follow-ups of the missing `}`.
        let mark = self.diagnostics.len();
        let fatal_before = self.fatal;
        loop {
            // A single-line f-string cannot continue past the end of the line.
            while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
                self.advance();
            }
            if self.peek().is_none() || (!triple && self.peek() == Some('\n')) {
                self.diagnostics.truncate(mark);
                self.fatal = fatal_before;
                let span = self.span_from(open);
                self.fatal_error(span, t!(LangLexUnterminatedFstringBrace));
                return false;
            }
            if self.peek() == Some('\\') && self.peek_at(1) == Some(quote) {
                let start = self.here();
                let Some(kind) = self.scan_escaped_string(quote, triple) else {
                    return false;
                };
                tokens.push(Token {
                    kind,
                    span: self.span_from(start),
                });
                continue;
            }
            let Some(token) = self.scan() else {
                if self.fstring_aborted {
                    return false;
                }
                continue;
            };
            if self.fstring_aborted {
                return false;
            }
            match token.kind {
                TokenKind::Newline => continue,
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace if depth == 0 => {
                    let span = self.span_from(open);
                    if tokens.is_empty() {
                        self.error(span, t!(LangLexEmptyFstringExpr));
                    }
                    tokens.push(Token {
                        kind: TokenKind::Eof,
                        span: token.span,
                    });
                    pieces.push(FStringPiece::Expr { tokens, span });
                    return true;
                }
                TokenKind::RBrace => depth -= 1,
                _ => {}
            }
            tokens.push(token);
        }
    }

    /// `\"best\"` inside an f-string's braces: a string written with the f-string's quote
    /// escaped, as it would be in a plain string. It ends at the next escaped quote; other
    /// escapes work as usual. The current characters are the backslash and the quote.
    /// Returns `None` (after a fatal error) when it does not end on this line.
    fn scan_escaped_string(&mut self, quote: char, triple: bool) -> Option<TokenKind> {
        let start = self.here();
        self.advance();
        self.advance();
        let mut text = String::new();
        loop {
            match self.peek() {
                Some('\\') if self.peek_at(1) == Some(quote) => {
                    self.advance();
                    self.advance();
                    return Some(TokenKind::Str(text));
                }
                Some('\\') => {
                    if let Some(ch) = self.scan_escape() {
                        text.push(ch);
                    }
                }
                Some('\r') if self.peek_at(1) == Some('\n') => {
                    self.advance();
                }
                Some('\n') if triple => {
                    self.advance();
                    text.push('\n');
                }
                Some(c) if c != quote && c != '\n' => {
                    self.advance();
                    text.push(c);
                }
                _ => {
                    let span = self.span_from(start);
                    self.fatal_error(
                        span,
                        format!(
                            "unterminated string in f-string: a string that starts with \\{quote} \
                             ends with \\{quote}"
                        ),
                    );
                    return None;
                }
            }
        }
    }

    /// Scans an escape sequence; the current character is the backslash.
    fn scan_escape(&mut self) -> Option<char> {
        let start = self.here();
        self.advance();
        let Some(c) = self.peek() else {
            return None; // "unterminated string" is reported by the caller.
        };
        if c == '\n' {
            let span = self.span_from(start);
            self.error(span, t!(LangLexEscapeAtLineEnd));
            return None;
        }
        self.advance();
        let simple = match c {
            'n' => Some('\n'),
            't' => Some('\t'),
            'r' => Some('\r'),
            '\\' => Some('\\'),
            '"' => Some('"'),
            '\'' => Some('\''),
            '0' => Some('\0'),
            _ => None,
        };
        if simple.is_some() {
            return simple;
        }
        match c {
            'x' => {
                let mut hex = String::new();
                for _ in 0..2 {
                    match self.peek() {
                        Some(h) if h.is_ascii_hexdigit() => {
                            hex.push(h);
                            self.advance();
                        }
                        _ => break,
                    }
                }
                let value = if hex.len() == 2 {
                    u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                } else {
                    None
                };
                if value.is_none() {
                    let span = self.span_from(start);
                    self.error(span, t!(LangLexEscapeHex));
                }
                value
            }
            'u' => {
                let mut hex = String::new();
                let mut closed = false;
                if self.eat('{') {
                    while let Some(h) = self.peek() {
                        if h.is_ascii_hexdigit() && hex.len() < 6 {
                            hex.push(h);
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    closed = self.eat('}');
                }
                let value = if closed && !hex.is_empty() {
                    u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                } else {
                    None
                };
                if value.is_none() {
                    let span = self.span_from(start);
                    self.error(span, t!(LangLexEscapeUnicode));
                }
                value
            }
            other => {
                let span = self.span_from(start);
                self.error(span, t!(LangLexEscapeUnknown, char = other.to_string()));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    fn kinds(text: &str) -> Vec<TokenKind> {
        let (tokens, diags) = tokenize(SourceId(0), text);
        assert!(diags.is_empty(), "unexpected errors: {diags:?}");
        tokens.into_iter().map(|t| t.kind).collect()
    }

    fn errors(text: &str) -> Vec<String> {
        tokenize(SourceId(0), text)
            .1
            .into_iter()
            .map(|d| d.message)
            .collect()
    }

    /// Tokens and errors, also for input with errors.
    fn lex(text: &str) -> (Vec<TokenKind>, Vec<String>) {
        let (tokens, diags) = tokenize(SourceId(0), text);
        (
            tokens.into_iter().map(|t| t.kind).collect(),
            diags.into_iter().map(|d| d.message).collect(),
        )
    }

    #[test]
    fn habits_of_other_languages_are_reported_and_read_the_murka_way() {
        let id = || Ident("a".to_owned());
        let (k, e) = lex("a ~= b");
        assert_eq!(k, vec![id(), NotEq, Ident("b".to_owned()), Eof]);
        assert_eq!(e, ["use '!=' for 'not equal' in MurkaPL ('~=' is Lua)"]);
        let (k, e) = lex("a !== b");
        assert_eq!(k[1], NotEq);
        assert_eq!(e.len(), 1);
        let (k, e) = lex("a === b");
        assert_eq!(k[1], EqEq);
        assert!(e[0].contains("use '=='"), "{e:?}");
        let (k, e) = lex("a .. b");
        assert_eq!(k[1], Plus);
        assert!(e[0].contains("join texts with '+'"), "{e:?}");
        // `x++` / `x--` at the end of a statement read as `x += 1` / `x -= 1`.
        let (k, e) = lex("a++\n");
        assert_eq!(k, vec![id(), PlusEq, Int(1), Newline, Eof]);
        assert_eq!(e, ["MurkaPL has no '++': write x += 1"]);
        let (k, e) = lex("a-- # down");
        assert_eq!(k, vec![id(), MinusEq, Int(1), Eof]);
        assert_eq!(e.len(), 1);
        // `a--b` is `a - (-b)`.
        assert_eq!(
            kinds("a--b"),
            vec![id(), Minus, Minus, Ident("b".to_owned()), Eof]
        );
        // `//` where nothing can be divided is a comment habit; after a value it divides.
        let (k, e) = lex("// note\nx = 7 // 2\nif a then // c\n");
        assert_eq!(e.len(), 2, "{e:?}");
        assert!(e[0].starts_with("comments start with '#'"), "{e:?}");
        assert!(k.contains(&SlashSlash));
    }

    #[test]
    fn unterminated_strings_are_fatal_and_fstring_follow_ups_are_dropped() {
        let lexed = tokenize_full(SourceId(0), "x = 1\nprint(\"abc)\n");
        assert_eq!(lexed.fatal, Some((2, 7)));
        let lexed = tokenize_full(SourceId(0), "print(f\"hello {name\")\n");
        let messages: Vec<&str> = lexed
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect();
        assert_eq!(
            messages,
            ["unterminated '{' in f-string: close it with '}'"]
        );
        assert_eq!(lexed.fatal, Some((1, 15)));
        assert_eq!(tokenize_full(SourceId(0), "x = 1\n").fatal, None);
    }

    fn ident(s: &str) -> TokenKind {
        Ident(s.to_owned())
    }

    #[test]
    fn all_keywords() {
        let text = "and as break catch class const continue do elif else end extends false \
                    finally for from func global if import in is nil not or return self super \
                    then throw true try var while";
        let expected = vec![
            And, As, Break, Catch, Class, Const, Continue, Do, Elif, Else, End, Extends, False,
            Finally, For, From, Func, Global, If, Import, In, Is, Nil, Not, Or, Return, SelfKw,
            Super, Then, Throw, True, Try, Var, While, Eof,
        ];
        assert_eq!(kinds(text), expected);
        // Every keyword token knows its word (keywords may be member names after `.`).
        for kind in &expected[..expected.len() - 1] {
            let word = crate::token::keyword_text(kind).unwrap();
            assert_eq!(crate::token::keyword(word).as_ref(), Some(kind));
        }
        // `static` is an ordinary name now (a physics body type).
        assert_eq!(kinds("static"), vec![ident("static"), Eof]);
    }

    #[test]
    fn all_operators() {
        let text = "+ - * / // % ** & | ^ ~ << >> == != < <= > >= = += -= *= /= //= %= **= \
                    ( ) [ ] { } , . : -> ;";
        let expected = vec![
            Plus,
            Minus,
            Star,
            Slash,
            SlashSlash,
            Percent,
            StarStar,
            Amp,
            Pipe,
            Caret,
            Tilde,
            Shl,
            Shr,
            EqEq,
            NotEq,
            Lt,
            Le,
            Gt,
            Ge,
            Assign,
            PlusEq,
            MinusEq,
            StarEq,
            SlashEq,
            SlashSlashEq,
            PercentEq,
            StarStarEq,
            LParen,
            RParen,
            LBracket,
            RBracket,
            LBrace,
            RBrace,
            Comma,
            Dot,
            Colon,
            Arrow,
            Semicolon,
            Eof,
        ];
        assert_eq!(kinds(text), expected);
    }

    #[test]
    fn identifiers_and_reserved_words() {
        assert_eq!(
            kinds("_a b_2 Speed"),
            vec![ident("_a"), ident("b_2"), ident("Speed"), Eof]
        );
        for word in RESERVED_WORDS {
            let errs = errors(word);
            assert_eq!(
                errs,
                vec![format!(
                    "'{word}' is reserved for future use and cannot be used as a name"
                )]
            );
        }
    }

    #[test]
    fn names_use_letters_of_any_script() {
        assert_eq!(
            kinds("var скорость = 5"),
            vec![Var, ident("скорость"), Assign, Int(5), Eof]
        );
        // Ukrainian ї, є, ґ, і; Russian ё, й; a digit and _ inside; mixed scripts.
        assert_eq!(
            kinds("Їжак єнот ґанок віз ёжик йогурт уровень2 _кот позицияX"),
            vec![
                ident("Їжак"),
                ident("єнот"),
                ident("ґанок"),
                ident("віз"),
                ident("ёжик"),
                ident("йогурт"),
                ident("уровень2"),
                ident("_кот"),
                ident("позицияX"),
                Eof
            ]
        );
        // Greek and CJK letters, and the modifier letter apostrophe ʼ (U+02BC).
        assert_eq!(
            kinds("λόγος 猫 мʼята"),
            vec![ident("λόγος"), ident("猫"), ident("мʼята"), Eof]
        );
        // Engine and member names after a dot.
        assert_eq!(
            kinds("Кот.x = 100"),
            vec![ident("Кот"), Dot, ident("x"), Assign, Int(100), Eof]
        );
        assert!(is_identifier("Кот"));
        assert!(is_identifier("їжак_2"));
        assert!(!is_identifier("2кот"));
        assert!(!is_identifier("end"));
        assert!(!is_identifier("кот пёс"));
        assert!(!is_identifier("и\u{306}"));
    }

    #[test]
    fn other_script_digits_and_symbols_are_not_part_of_a_name() {
        assert_eq!(
            errors("кот😺 = 1"),
            vec!["'😺' cannot be part of a name: names use letters, digits and _"]
        );
        assert_eq!(
            errors("a$b = 1"),
            vec!["'$' cannot be part of a name: names use letters, digits and _"]
        );
        assert_eq!(
            errors("ab\u{200B}c = 1"),
            vec!["'U+200B' cannot be part of a name: names use letters, digits and _"]
        );
        assert_eq!(
            errors("x² = 1"),
            vec!["'²' cannot be part of a name: names use letters, digits and _"]
        );
        // One name token, so the parser does not report follow-ups.
        let (tokens, diags) = tokenize(SourceId(0), "кот😺 = 1");
        assert_eq!(tokens[0].kind, ident("кот😺"));
        assert_eq!(
            (diags[0].loc.line, diags[0].loc.col, diags[0].len),
            (1, 4, 1)
        );
        assert!(diags[0].hints.iter().any(|h| h.starts_with("example:")));
        // A number glued to letters of any script is a bad number, as with Latin letters.
        assert_eq!(errors("n = 12кот"), vec!["invalid number literal"]);
        // In data files `$` is a token.
        let (_, diags) = tokenize_data(SourceId(0), "a = $b");
        assert!(diags.is_empty());
    }

    #[test]
    fn decomposed_letters_are_an_error() {
        // и + U+0306 (combining breve) instead of й.
        let (tokens, diags) = tokenize(SourceId(0), "var мои\u{306} = 1");
        assert_eq!(
            diags.iter().map(|d| d.message.as_str()).collect::<Vec<_>>(),
            vec![
                "this name has a separate accent mark (U+0306); type the letter again as one \
                 letter (й, ё, ї)"
            ]
        );
        assert_eq!(
            (diags[0].loc.line, diags[0].loc.col, diags[0].len),
            (1, 8, 1)
        );
        assert!(diags[0].hints.iter().any(|h| h.starts_with("example:")));
        assert_eq!(tokens[1].kind, ident("мои\u{306}"));
        // A mark after a space is reported too.
        assert_eq!(
            errors("x = \u{308}"),
            vec![
                "this name has a separate accent mark (U+0308); type the letter again as one \
                 letter (й, ё, ї)"
            ]
        );
        // The one-character letters are fine.
        assert!(errors("var мой = 1\nvar ёж = 2\nvar їжак = 3").is_empty());
    }

    #[test]
    fn apostrophe_after_a_letter_is_explained() {
        let (_, diags) = tokenize(SourceId(0), "м'ята = 1\nx = 2");
        assert_eq!(
            diags.iter().map(|d| d.message.as_str()).collect::<Vec<_>>(),
            vec![
                "an apostrophe ' starts a text, so it cannot be inside a name; write the name \
                 without it or with _"
            ]
        );
        assert!(diags[0].hints.iter().any(|h| h.starts_with("example:")));
        // Not after a space or a bracket: the plain message.
        assert_eq!(
            errors("x = 'abc\n"),
            vec!["unterminated string (use \"\"\" for strings that span lines)"]
        );
        // A closed text right after a letter is still a text.
        let (tokens, _) = tokenize(SourceId(0), "print'hi'");
        assert_eq!(tokens[1].kind, Str("hi".into()));
    }

    #[test]
    fn keywords_with_look_alike_letters_are_an_error() {
        // `еnd` with a Cyrillic е.
        let (tokens, diags) = tokenize(SourceId(0), "if x then\n\u{0435}nd");
        assert_eq!(
            diags.iter().map(|d| d.message.as_str()).collect::<Vec<_>>(),
            vec![
                "'\u{0435}nd' looks like the keyword 'end', but its letter '\u{0435}' is \
                 Cyrillic; type the word with Latin letters"
            ]
        );
        assert_eq!(diags[0].hints, vec!["example: end".to_owned()]);
        // The keyword token, so the block still closes.
        assert!(tokens.iter().any(|t| t.kind == End));
        // `іf` with a Ukrainian і, `Οr` is no keyword (case), Greek ο in `dο`.
        assert_eq!(errors("\u{0456}f x then end").len(), 1);
        assert_eq!(
            errors("d\u{03BF} = 1"),
            vec![
                "'d\u{03BF}' looks like the keyword 'do', but its letter '\u{03BF}' is Greek; \
                 type the word with Latin letters"
            ]
        );
        // Ordinary Cyrillic words are names.
        assert!(errors("var все = 1\nvar ор = 2").is_empty());
    }

    #[test]
    fn integer_literals() {
        assert_eq!(
            kinds("0 42 1_000_000 0xFF 0b1010 0XfF 9223372036854775808"),
            vec![
                Int(0),
                Int(42),
                Int(1_000_000),
                Int(255),
                Int(10),
                Int(255),
                Int(9_223_372_036_854_775_808),
                Eof
            ]
        );
        assert_eq!(
            errors("18446744073709551616"),
            vec!["integer literal is too large (the maximum is 9223372036854775807)"]
        );
        assert_eq!(
            errors("1__0"),
            vec!["'_' in a number must be between two digits"]
        );
        assert_eq!(
            errors("10_"),
            vec!["'_' in a number must be between two digits"]
        );
        assert_eq!(errors("12abc"), vec!["invalid number literal"]);
        assert_eq!(errors("0x"), vec!["invalid number literal"]);
        assert_eq!(errors("0b102"), vec!["invalid number literal"]);
    }

    #[test]
    fn float_literals() {
        assert_eq!(
            kinds("2.75 0.5 1e-3 2.0e10 1_000.5 1E+2"),
            vec![
                Float(2.75),
                Float(0.5),
                Float(1e-3),
                Float(2.0e10),
                Float(1000.5),
                Float(100.0),
                Eof
            ]
        );
        // A dot not followed by a digit is field access on an int.
        assert_eq!(kinds("1.x"), vec![Int(1), Dot, ident("x"), Eof]);
        assert_eq!(
            errors(".5"),
            vec!["a float literal needs a digit before '.' (write 0.5, not .5)"]
        );
        assert_eq!(errors("1e999"), vec!["float literal is out of range"]);
    }

    #[test]
    fn string_literals_and_escapes() {
        assert_eq!(
            kinds(r#""hi" 'hi' "a\n\t\r\\\"\'\0" "\x41\u{1F431}" "кот""#),
            vec![
                Str("hi".into()),
                Str("hi".into()),
                Str("a\n\t\r\\\"'\0".into()),
                Str("A\u{1F431}".into()),
                Str("кот".into()),
                Eof
            ]
        );
        assert_eq!(
            kinds("\"\"\"\nline1\r\nline2\"\"\""),
            vec![Str("line1\nline2".into()), Eof]
        );
        assert_eq!(kinds("\"\"\"a\"b\"\"\""), vec![Str("a\"b".into()), Eof]);
    }

    #[test]
    fn string_errors() {
        assert_eq!(errors(r#""\q""#), vec!["unknown escape sequence '\\q'"]);
        assert_eq!(
            errors(r#""\x4""#),
            vec!["'\\x' must be followed by two hex digits"]
        );
        assert_eq!(
            errors(r#""\u{D800}""#),
            vec!["invalid unicode escape (write \\u{HHHH} with a valid code point)"]
        );
        assert_eq!(
            errors("\"abc\nx"),
            vec!["unterminated string (use \"\"\" for strings that span lines)"]
        );
        assert_eq!(errors("\"\"\"abc"), vec!["unterminated string"]);
    }

    #[test]
    fn fstrings() {
        let toks = kinds(r#"f"hp = {hp + 1}/{{max}}""#);
        let FString(pieces) = &toks[0] else {
            panic!("not an f-string: {toks:?}");
        };
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0], FStringPiece::Text("hp = ".into()));
        match &pieces[1] {
            FStringPiece::Expr { tokens, .. } => {
                let k: Vec<_> = tokens.iter().map(|t| t.kind.clone()).collect();
                assert_eq!(k, vec![ident("hp"), Plus, Int(1), Eof]);
                assert_eq!((tokens[0].span.line, tokens[0].span.col), (1, 9));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(pieces[2], FStringPiece::Text("/{max}".into()));
        // Nested strings with the same quote and nested braces.
        let toks = kinds(r#"f"{f"{x}" + "}"}""#);
        assert!(matches!(&toks[0], FString(p) if p.len() == 1));
        assert_eq!(errors(r#"f"{}""#), vec!["empty expression in f-string"]);
        assert_eq!(
            errors(r#"f"a}b""#),
            vec!["single '}' in f-string (write '}}' for a literal brace)"]
        );
        assert_eq!(
            errors("f\"{x\n"),
            vec!["unterminated '{' in f-string: close it with '}'"]
        );
        // `f` alone is a normal name.
        assert_eq!(kinds("f(1)"), vec![ident("f"), LParen, Int(1), RParen, Eof]);
    }

    /// The tokens of the only `{expr}` of the f-string `text`.
    fn fstring_expr(text: &str) -> Vec<TokenKind> {
        let toks = kinds(text);
        let FString(pieces) = &toks[0] else {
            panic!("not an f-string: {toks:?}");
        };
        let exprs: Vec<_> = pieces
            .iter()
            .filter_map(|p| match p {
                FStringPiece::Expr { tokens, .. } => Some(tokens.clone()),
                FStringPiece::Text(_) => None,
            })
            .collect();
        assert_eq!(exprs.len(), 1, "{pieces:?}");
        exprs[0].iter().map(|t| t.kind.clone()).collect()
    }

    #[test]
    fn fstring_braces_hold_strings_with_quotes() {
        let call = vec![
            ident("load"),
            Dot,
            ident("data"),
            LParen,
            Str("best".into()),
            Comma,
            Int(0),
            RParen,
            Eof,
        ];
        // The f-string's own quote (Python 3.12) and the same quote escaped.
        assert_eq!(fstring_expr(r#"f"Record: {load.data("best", 0)}""#), call);
        assert_eq!(fstring_expr(r#"f"Record: {load.data(\"best\", 0)}""#), call);
        assert_eq!(fstring_expr(r#"f'Record: {load.data(\'best\', 0)}'"#), call);
        assert_eq!(fstring_expr(r#"f'Record: {load.data("best", 0)}'"#), call);
        // Escapes inside an escaped string; a brace in it is text.
        assert_eq!(
            fstring_expr(r#"f"{\"a\tb}\\\"}""#),
            vec![Str("a\tb}\\".into()), Eof]
        );
        assert_eq!(
            fstring_expr(r#"f"{\"it's\"}""#),
            vec![Str("it's".into()), Eof]
        );
        // Nested braces and maps.
        assert_eq!(
            fstring_expr(r#"f"{ {"a": "}"}["a"] }""#),
            vec![
                LBrace,
                Str("a".into()),
                Colon,
                Str("}".into()),
                RBrace,
                LBracket,
                Str("a".into()),
                RBracket,
                Eof
            ]
        );
        // Multi-line f-strings keep line breaks of an escaped string.
        assert_eq!(
            fstring_expr("f\"\"\"{\\\"a\nb\\\"}\"\"\""),
            vec![Str("a\nb".into()), Eof]
        );
    }

    #[test]
    fn fstring_unterminated_strings_in_braces_are_errors() {
        let unterminated = "unterminated string in f-string: a string that starts with \\\" \
                            ends with \\\"";
        assert_eq!(errors(r#"f"{load.data(\"best", 0)}""#), vec![unterminated]);
        assert_eq!(errors("f\"{\\\"best\n"), vec![unterminated]);
        // A nested string that runs to the end of the line: the `{` is not closed.
        assert_eq!(
            errors("f\"{\"best\n"),
            vec!["unterminated '{' in f-string: close it with '}'"]
        );
        assert_eq!(
            errors(r#"f"{ {"a": 1}["a"] ""#),
            vec!["unterminated '{' in f-string: close it with '}'"]
        );
    }

    #[test]
    fn newline_rules() {
        // Comments are skipped, repeated newlines collapse, leading newlines vanish.
        assert_eq!(
            kinds("\n\n# c\na = 1  # trailing\n\n\nb;c\n"),
            vec![
                ident("a"),
                Assign,
                Int(1),
                Newline,
                ident("b"),
                Semicolon,
                ident("c"),
                Newline,
                Eof
            ]
        );
        // A newline after an operator, ',' , '=' or '.' does not end the statement.
        assert_eq!(
            kinds("x = a +\n b\ny =\n 1, \n 2\nz.\nw and\nq"),
            vec![
                ident("x"),
                Assign,
                ident("a"),
                Plus,
                ident("b"),
                Newline,
                ident("y"),
                Assign,
                Int(1),
                Comma,
                Int(2),
                Newline,
                ident("z"),
                Dot,
                ident("w"),
                And,
                ident("q"),
                Eof
            ]
        );
    }

    #[test]
    fn positions_count_characters() {
        let (tokens, _) = tokenize(SourceId(0), "\u{feff}s = \"кот\" + x\n  y");
        let spans: Vec<_> = tokens
            .iter()
            .map(|t| (t.span.line, t.span.col, t.span.end_col))
            .collect();
        assert_eq!(
            spans,
            vec![
                (1, 1, 2),
                (1, 3, 4),
                (1, 5, 10),
                (1, 11, 12),
                (1, 13, 14),
                (1, 14, 15),
                (2, 3, 4),
                (2, 4, 4)
            ]
        );
    }

    #[test]
    fn unexpected_characters() {
        assert_eq!(
            errors("a ! b"),
            vec!["unexpected character '!' (use 'not' for negation)"]
        );
        assert_eq!(
            errors("a $ b @"),
            vec!["unexpected character '$'", "unexpected character '@'"]
        );
        assert_eq!(kinds("a != b"), vec![ident("a"), NotEq, ident("b"), Eof]);
    }

    #[test]
    fn data_mode_lexes_dollar() {
        let (tokens, diagnostics) = tokenize_data(SourceId(0), "x = $frames");
        assert!(diagnostics.is_empty());
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![ident("x"), Assign, Dollar, ident("frames"), Eof]
        );
    }
}
