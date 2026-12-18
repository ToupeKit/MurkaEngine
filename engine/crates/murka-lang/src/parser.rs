//! Parser: tokens to [`ast::Module`](crate::ast::Module) (`docs/murkapl.md` §15).
//!
//! Recursive descent with precedence climbing for expressions (§6.1). On an error the parser
//! records a diagnostic and resynchronizes at the next statement boundary, so one run reports
//! many errors (up to [`MAX_ERRORS`], then it stops).
//!
//! Newlines inside `( )`, `[ ]` and `{ }` are ignored (§2.6). This is done here, not in the
//! lexer, with a stack of modes: brackets push "skip newlines", and a block (for example the
//! body of a function literal passed as an argument) pushes "newlines matter" again.

use murka_i18n::t;

use std::collections::HashSet;

use crate::ast::*;
use crate::diagnostic::{Diagnostic, MAX_ERRORS, cap_errors};
use crate::docs::DocIndex;
use crate::lexer::tokenize_full;
use crate::resolver::{HandlerEvent, HostInfo};
use crate::source::{SourceId, Span};
use crate::token::{FStringPiece, Token, TokenKind, keyword_text};

/// Parses a whole source file. Returns all lexer and parser errors, sorted by position,
/// except that errors about the block structure (a missing or stray `end`) come after the
/// others: they are usually caused by an earlier mistake (`docs/murkapl.md` §22.1).
pub fn parse(source: SourceId, text: &str) -> Result<Module, Vec<Diagnostic>> {
    parse_with_options(source, text, &ParseOptions::default())
}

/// What the parser takes from the host (`docs/m16.md` §4.2). Empty by default
/// (`murka script`): then the language is unchanged.
#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    /// Module aliases (`HostInfo::module_aliases`): a bare name written in an expression
    /// (`Camera.zoom`) is read as the module it is another spelling of (`camera`). Types
    /// (`is Camera`, `extends Camera`, `var c: Camera`) are not expressions, so they keep
    /// their class meaning. A file that declares the alias name itself (`class Camera`,
    /// `var Camera`, `func Camera`) keeps its own meaning for it.
    pub aliases: Vec<(String, String)>,
    /// The host's events (`HostInfo::handler_events`): `pressed("Jump") ... end` at the start
    /// of a statement is an event handler without `func`, unless the file declares the
    /// event's name itself.
    pub events: Vec<HandlerEvent>,
    /// The API docs, for the `usage:` and `example:` lines under errors about calls without
    /// parentheses (`x = wait 2`).
    pub docs: DocIndex,
}

impl ParseOptions {
    /// The options of a host: its module aliases, its events and its docs.
    pub fn of_host(host: &HostInfo) -> ParseOptions {
        ParseOptions {
            aliases: host.module_aliases.clone(),
            events: host.handler_events.clone(),
            docs: host.docs.clone(),
        }
    }
}

/// [`parse`] with the host's [`ParseOptions`].
pub fn parse_with_options(
    source: SourceId,
    text: &str,
    options: &ParseOptions,
) -> Result<Module, Vec<Diagnostic>> {
    let lexed = tokenize_full(source, text);
    let run = |tokens: Vec<Token>, events: Vec<HandlerEvent>| {
        let mut parser = Parser::new(source, tokens);
        parser.docs = Some(&options.docs);
        parser.aliases = options
            .aliases
            .iter()
            .filter(|(alias, _)| !parser.declares(alias))
            .cloned()
            .collect();
        if !events.is_empty() {
            parser.functions = function_names(&parser.tokens);
        }
        parser.events = events;
        parser.all_events = options.events.clone();
        parser.aborted = lexed.aborted;
        let body = parser.parse_module_body();
        (parser, body)
    };
    let (mut parser, mut body) = if options.events.is_empty() {
        run(lexed.tokens, Vec::new())
    } else {
        // An event name the file declares itself (`func pressed(x)`, `var hold`) keeps its
        // own meaning: `pressed("A")` then calls it. Which names a file declares is read
        // from a first parse with every event on; only when one is declared, the file is
        // parsed again without it (`docs/m16.md` §4.2 rule 1).
        let (first, first_body) = run(lexed.tokens.clone(), options.events.clone());
        let mut declared = HashSet::new();
        declared_names(&first_body, true, &mut declared);
        declared_names(&first.orphans, true, &mut declared);
        // `back() ... end` (and `func back()`) is the callback of an event without names,
        // not a declaration that hides the event.
        for event in &options.events {
            if event.max_filters == 0 && callback_only(&first_body, &event.name) {
                declared.remove(&event.name);
            }
        }
        if options.events.iter().any(|e| declared.contains(&e.name)) {
            let events = options
                .events
                .iter()
                .filter(|e| !declared.contains(&e.name))
                .cloned()
                .collect();
            run(lexed.tokens, events)
        } else {
            (first, first_body)
        }
    };
    let mut diagnostics = lexed.diagnostics;
    let lexer_errors: Vec<(u32, u32)> = diagnostics
        .iter()
        .map(|d| (d.loc.line, d.loc.col))
        .collect();
    let cascades = std::mem::take(&mut parser.cascades);
    let mut ordered: Vec<(bool, Diagnostic)> = diagnostics.drain(..).map(|d| (false, d)).collect();
    for (i, d) in parser.diagnostics.drain(..).enumerate() {
        let at = (d.loc.line, d.loc.col);
        let cascade = cascades.contains(&i);
        // After an unterminated string the tokens are broken: the parser's complaints
        // about the rest are follow-ups. So are its complaints later on the line of a
        // lexer error (`x++ y`, `a ~ b`).
        let after_fatal = lexed.fatal.is_some_and(|f| at >= f || cascade);
        let after_lexer_error = lexer_errors
            .iter()
            .any(|&(line, col)| line == at.0 && col <= at.1);
        if !after_fatal && !after_lexer_error {
            ordered.push((cascade, d));
        }
    }
    if ordered.is_empty() {
        return Ok(Module {
            source,
            body: std::mem::take(&mut body),
        });
    }
    ordered.sort_by_key(|(cascade, d)| (*cascade, d.loc.line, d.loc.col));
    let mut diagnostics: Vec<Diagnostic> = ordered.into_iter().map(|(_, d)| d).collect();
    cap_errors(&mut diagnostics);
    Err(diagnostics)
}

/// The names a file declares itself, for the event rule of [`parse_with_options`]: what
/// the top level declares (functions, variables, constants, globals, classes, imports and
/// `name = ...`), plus the variables, functions and parameters of functions. Members of
/// classes do not count (`func pressed()` in a class is the tap callback). The body of a
/// handler written without `func` counts as top level: when the name is declared, that
/// "handler" was a call, and the lines after it belong to the top level.
fn declared_names(body: &[Stmt], top: bool, out: &mut HashSet<String>) {
    let mut add = |name: &Ident| {
        out.insert(name.name.clone());
    };
    let mut nested: Vec<(&[Stmt], bool)> = Vec::new();
    for stmt in body {
        match &stmt.kind {
            StmtKind::Var { name, .. }
            | StmtKind::Const { name, .. }
            | StmtKind::Global { name, .. } => add(name),
            StmtKind::Func { name, func } => {
                add(name);
                func.params.iter().for_each(|p| add(&p.name));
                nested.push((&func.body, false));
            }
            StmtKind::Class(class) => {
                add(&class.name);
                for member in &class.members {
                    match member {
                        ClassMember::Method { func, .. } => nested.push((&func.body, false)),
                        ClassMember::Handler(h) => nested.push((&h.func.body, false)),
                        ClassMember::Every(e) => nested.push((&e.body.body, false)),
                        _ => {}
                    }
                }
            }
            StmtKind::Import {
                alias: Some(alias), ..
            } => add(alias),
            StmtKind::FromImport { names, .. } => {
                for (name, alias) in names {
                    add(alias.as_ref().unwrap_or(name));
                }
            }
            StmtKind::Assign { targets, .. } if top => {
                for target in targets {
                    if let ExprKind::Name(name) = &target.kind {
                        add(&Ident {
                            name: name.clone(),
                            span: target.span,
                        });
                    }
                }
            }
            StmtKind::Handler(h) => nested.push((&h.func.body, top && !h.with_func)),
            StmtKind::If {
                branches,
                else_body,
            } => {
                nested.extend(branches.iter().map(|(_, b)| (b.as_slice(), false)));
                nested.extend(else_body.iter().map(|b| (b.as_slice(), false)));
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                nested.push((body, false));
            }
            StmtKind::Every(every) => nested.push((&every.body.body, false)),
            StmtKind::Try {
                body,
                catch,
                finally,
            } => {
                nested.push((body, false));
                nested.extend(catch.iter().map(|c| (c.body.as_slice(), false)));
                nested.extend(finally.iter().map(|b| (b.as_slice(), false)));
            }
            _ => {}
        }
    }
    for (block, top) in nested {
        declared_names(block, top, out);
    }
}

/// `name` is declared at the top level only as a function without parameters (`back()`),
/// if at all, and nowhere else.
fn callback_only(body: &[Stmt], name: &str) -> bool {
    let mut others = HashSet::new();
    let mut top = Vec::new();
    for stmt in body {
        match &stmt.kind {
            StmtKind::Func { name: n, func } if n.name == name && func.params.is_empty() => {
                declared_names(&func.body, false, &mut others);
            }
            _ => top.push(stmt.clone()),
        }
    }
    declared_names(&top, true, &mut others);
    !others.contains(name)
}

/// The names of the functions and methods a file declares (`func hold(x)`, not the handler
/// `func hold("A")`): inside a class, `hold("x")` on a line of its own then calls the
/// class's own `hold` instead of starting a misplaced handler.
fn function_names(tokens: &[Token]) -> HashSet<String> {
    tokens
        .windows(4)
        .filter_map(|w| match (&w[0].kind, &w[1].kind, &w[2].kind, &w[3].kind) {
            (TokenKind::Func, TokenKind::Ident(name), TokenKind::LParen, next)
                if !matches!(next, TokenKind::Str(_)) =>
            {
                Some(name.clone())
            }
            _ => None,
        })
        .collect()
}

/// Words other languages use to declare a variable (`let x = 5`, `int x = 5`).
const VARIABLE_WORDS: &[&str] = &[
    "let", "local", "my", "dim", "auto", "int", "float", "double", "string", "bool", "boolean",
    "char", "long",
];

/// Words other languages use to declare a function (`def f():`, `fn f()`).
const FUNCTION_WORDS: &[&str] = &["def", "fn", "fun", "sub", "proc", "procedure", "void"];

/// The parentheses of an event header without `func` (`docs/m16.md` §4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeaderShape {
    /// `("A", ...)`: a handler.
    Names,
    /// `()`: `back()`, or a callback method in a class body (`pressed()`).
    Empty,
    /// `(other)` in a class body: a parameter, which needs the `func` form.
    Params,
}

/// Marker: the error was already recorded as a diagnostic.
struct ParseError;

type PResult<T> = Result<T, ParseError>;

struct Parser<'o> {
    source: SourceId,
    tokens: Vec<Token>,
    pos: usize,
    /// Top of the stack: are newlines currently ignored?
    newline_modes: Vec<bool>,
    /// How many blocks deep we are (0 = top level of the file).
    nesting: u32,
    /// Current depth of recursive productions (expressions and statements).
    depth: u32,
    /// Set when the nesting limit was hit: the parse stops without further errors.
    aborted: bool,
    prev_span: Span,
    diagnostics: Vec<Diagnostic>,
    /// Indices of the diagnostics about the block structure (shown after the others).
    cascades: Vec<usize>,
    /// How many `if` statements we are in (`elseif` is then a misspelled `elif`).
    in_if: u32,
    /// Names read as another name in expressions: (alias, target), see [`ParseOptions`].
    aliases: Vec<(String, String)>,
    /// The events whose bare headers (`pressed("A") ... end`) are recognized in this file.
    events: Vec<HandlerEvent>,
    /// Every event of the host, also those this file hides with its own name (for the
    /// message about a stray `end` after a line that looks like an event header).
    all_events: Vec<HandlerEvent>,
    /// Functions and methods the file declares (see [`function_names`]).
    functions: HashSet<String>,
    /// Inside a class body (its members and their methods).
    in_class: bool,
    /// The start of the statement whose first expression is being parsed: there, `jump -5`
    /// is a call without parentheses, not a subtraction (`docs/m16.md` §1.2).
    command_head: Option<Span>,
    /// The host's API docs ([`ParseOptions::docs`]).
    docs: Option<&'o DocIndex>,
    /// Statements of a header without `func` whose `end` is missing.
    orphans: Vec<Stmt>,
}

/// Tokens that end a block.
fn is_block_end(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::End
            | TokenKind::Elif
            | TokenKind::Else
            | TokenKind::Catch
            | TokenKind::Finally
            | TokenKind::Eof
    )
}

impl<'o> Parser<'o> {
    fn new(source: SourceId, mut tokens: Vec<Token>) -> Self {
        if tokens.last().is_none_or(|t| t.kind != TokenKind::Eof) {
            let span = tokens.last().map(|t| t.span).unwrap_or_default();
            tokens.push(Token {
                kind: TokenKind::Eof,
                span,
            });
        }
        Parser {
            source,
            tokens,
            pos: 0,
            newline_modes: Vec::new(),
            nesting: 0,
            depth: 0,
            aborted: false,
            prev_span: Span::new(1, 1, 1, 1),
            diagnostics: Vec::new(),
            cascades: Vec::new(),
            in_if: 0,
            aliases: Vec::new(),
            events: Vec::new(),
            all_events: Vec::new(),
            functions: HashSet::new(),
            in_class: false,
            command_head: None,
            docs: None,
            orphans: Vec::new(),
        }
    }

    /// The `usage:`, `example:` and note lines of a documented callee (`wait`,
    /// `Player.jump` has none: only engine names are documented).
    fn callee_hints(&self, callee: &str) -> Vec<String> {
        self.docs.map(|d| d.hints(callee)).unwrap_or_default()
    }

    /// Does the file declare `name` itself (`class X`, `var X`, `global X`, `func X`)?
    fn declares(&self, name: &str) -> bool {
        self.tokens.windows(2).any(|w| {
            matches!(
                w[0].kind,
                TokenKind::Class | TokenKind::Var | TokenKind::Global | TokenKind::Func
            ) && matches!(&w[1].kind, TokenKind::Ident(n) if n == name)
        })
    }

    // ---- token access -----------------------------------------------------------------------

    fn skipping_newlines(&self) -> bool {
        self.newline_modes.last().copied().unwrap_or(false)
    }

    fn skip_ignored_newlines(&mut self) {
        if self.skipping_newlines() {
            while self.tokens[self.pos].kind == TokenKind::Newline {
                self.pos += 1;
            }
        }
    }

    fn peek(&mut self) -> &TokenKind {
        self.skip_ignored_newlines();
        &self.tokens[self.pos].kind
    }

    fn peek_span(&mut self) -> Span {
        self.skip_ignored_newlines();
        self.tokens[self.pos].span
    }

    /// The token after the current one (same newline rules).
    fn peek_second(&mut self) -> &TokenKind {
        self.skip_ignored_newlines();
        let mut i = self.pos;
        if self.tokens[i].kind != TokenKind::Eof {
            i += 1;
        }
        if self.skipping_newlines() {
            while self.tokens[i].kind == TokenKind::Newline {
                i += 1;
            }
        }
        &self.tokens[i].kind
    }

    fn advance(&mut self) -> Token {
        self.skip_ignored_newlines();
        let token = self.tokens[self.pos].clone();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        self.prev_span = token.span;
        token
    }

    fn check(&mut self, kind: &TokenKind) -> bool {
        self.peek() == kind
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) -> ParseError {
        self.error_hints(span, message, Vec::new())
    }

    /// An error with hint lines for beginners (`example: ...`).
    fn error_hints(
        &mut self,
        span: Span,
        message: impl Into<String>,
        hints: Vec<String>,
    ) -> ParseError {
        if self.diagnostics.len() <= MAX_ERRORS && !self.aborted {
            self.diagnostics
                .push(Diagnostic::error(self.source, span, message).with_hints(hints));
        }
        ParseError
    }

    /// An error about the block structure: likely a follow-up of another error, so it is
    /// shown after the others.
    fn cascade_error(&mut self, span: Span, message: impl Into<String>, hints: Vec<String>) {
        let before = self.diagnostics.len();
        self.error_hints(span, message, hints);
        if self.diagnostics.len() > before {
            self.cascades.push(before);
        }
    }

    /// Is there an error on `line` already (a follow-up on the same line adds nothing)?
    fn error_on_line(&self, line: u32) -> bool {
        self.diagnostics.iter().any(|d| d.loc.line == line)
    }

    fn too_many_errors(&self) -> bool {
        self.aborted || self.diagnostics.len() > MAX_ERRORS
    }

    /// Enters a recursive production. Past [`MAX_NESTING`] it reports one error and aborts
    /// the whole parse (the unwinding levels add no follow-up errors).
    fn enter(&mut self) -> PResult<()> {
        if self.depth >= MAX_NESTING {
            let error = self.error_here(t!(LangLexNestedTooDeeply, limit = MAX_NESTING));
            self.aborted = true;
            return Err(error);
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Runs one recursive production one level deeper.
    fn recurse<T>(&mut self, f: fn(&mut Self) -> PResult<T>) -> PResult<T> {
        self.enter()?;
        let result = f(self);
        self.leave();
        result
    }

    /// How a token is named in "found ..." messages: `function` lexes as `func` (a
    /// synonym), but the user wrote `function`, so say that.
    fn found_text(kind: &TokenKind, span: Span) -> String {
        if *kind == TokenKind::Func && span.line == span.end_line && span.end_col - span.col == 8 {
            "'function'".to_owned()
        } else {
            kind.to_string()
        }
    }

    fn error_here(&mut self, message: impl Into<String>) -> ParseError {
        let span = self.peek_span();
        self.error(span, message)
    }

    fn expect(&mut self, kind: &TokenKind, context: impl FnOnce() -> String) -> PResult<Span> {
        if self.check(kind) {
            Ok(self.advance().span)
        } else {
            let span = self.peek_span();
            let found = Self::found_text(self.peek(), span);
            let message = t!(
                LangParseExpectedCtx,
                kind = kind.to_string(),
                context = context(),
                found = found
            );
            Err(self.error_here(message))
        }
    }

    fn expect_ident(&mut self, context: impl FnOnce() -> String) -> PResult<Ident> {
        if let TokenKind::Ident(name) = self.peek() {
            let name = name.clone();
            let span = self.advance().span;
            Ok(Ident { name, span })
        } else {
            let found = self.peek().clone();
            let message = t!(
                LangParseExpectedName,
                context = context(),
                found = Self::found_text(&found, self.peek_span())
            );
            // `function` lexes as `func` (a synonym); say so when it is used as a name.
            let span = self.peek_span();
            if found == TokenKind::Func
                && span.line == span.end_line
                && span.end_col - span.col == 8
            {
                return Err(self.error_hints(
                    span,
                    t!(LangParseFunctionKeyword),
                    vec![format!("note: {}", t!(LangParseFunctionKeywordNote))],
                ));
            }
            Err(self.error_here(message))
        }
    }

    /// A member name after `.`: a name or any keyword (`create.class`, engine-api.md §20 L9).
    fn expect_member_name(&mut self, context: impl FnOnce() -> String) -> PResult<Ident> {
        if let Some(word) = keyword_text(self.peek()) {
            let span = self.advance().span;
            // `function` lexes as `func` (a synonym), but as a member name it keeps its spelling.
            let word =
                if word == "func" && span.line == span.end_line && span.end_col - span.col == 8 {
                    "function"
                } else {
                    word
                };
            return Ok(Ident {
                name: word.to_owned(),
                span,
            });
        }
        self.expect_ident(context)
    }

    fn with_newline_mode<T>(&mut self, skip: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        self.newline_modes.push(skip);
        let result = f(self);
        self.newline_modes.pop();
        result
    }

    // ---- statements and blocks --------------------------------------------------------------

    fn parse_module_body(&mut self) -> Block {
        let mut body = Vec::new();
        // The statements after the last stray keyword (where a broken header may be).
        let mut since = 0;
        loop {
            body.extend(self.parse_block());
            if self.too_many_errors() || self.check(&TokenKind::Eof) {
                break;
            }
            // A stray `end`, `else`, ... at the top level.
            let mut hints = self.stray_hints();
            let token = self.advance();
            let mut message = t!(LangParseNothingToClose, token = token.kind.to_string());
            if token.kind == TokenKind::End {
                if let Some((own, more)) = self.stray_end_event(&body[since..]) {
                    message = own.unwrap_or(message);
                    hints = more;
                }
            }
            self.cascade_error(token.span, message, hints);
            since = body.len();
        }
        body
    }

    /// A stray `end` at the top level after a line that looks like an event header but is
    /// not one (`docs/m16.md` §4): `pressed(A)`, `pressed "A"`, `Pressed("A")`, `back`, or
    /// `pressed("A")` in a file with its own `pressed` (then it is a call). Returns the
    /// message to use instead of "nothing to close" (only for the own-name clash) and the
    /// hint lines with the right header.
    fn stray_end_event(&self, body: &[Stmt]) -> Option<(Option<String>, Vec<String>)> {
        let (stmt, event, written, args, style) = body.iter().rev().find_map(|stmt| {
            let StmtKind::Expr(expr) = &stmt.kind else {
                return None;
            };
            let (written, args, style) = match &expr.kind {
                ExprKind::Call {
                    callee,
                    args,
                    style,
                } => match &callee.kind {
                    ExprKind::Name(n) => (n, Some(args), *style),
                    _ => return None,
                },
                ExprKind::Name(n) => (n, None, CallStyle::Implicit),
                _ => return None,
            };
            let lower = written.to_lowercase();
            let event = self
                .all_events
                .iter()
                .find(|e| e.name.to_lowercase() == lower)?;
            Some((stmt, event, written, args, style))
        })?;
        let line = stmt.span.line.to_string();
        let takes_names = event.max_filters > 0;
        let first = args.and_then(|a| a.first()).map(|a| &a.kind);
        let filter = match first {
            Some(ExprKind::Str(s)) => s.clone(),
            Some(ExprKind::Name(n)) => n.clone(),
            _ => "Jump".to_owned(),
        };
        let header = if takes_names {
            format!("{}(\"{filter}\")", event.name)
        } else {
            format!("{}()", event.name)
        };
        let example = vec![
            crate::docs::example_label(),
            format!("  {header}"),
            "      print(\"ok\")".to_owned(),
            "  end".to_owned(),
        ];
        let own = *written == event.name && !self.events.iter().any(|e| e.name == event.name);
        if own {
            let message = t!(
                LangParseEventOwnName,
                name = written.as_str(),
                header = header.as_str(),
                line = line.as_str()
            );
            let mut hints = vec![crate::docs::note_line(&t!(
                LangParseEventOwnNameNote,
                name = written.as_str(),
                header = header.as_str()
            ))];
            hints.extend(example);
            return Some((Some(message), hints));
        }
        let note = if *written != event.name {
            t!(
                LangParseEventHeaderCase,
                line = line.as_str(),
                header = header.as_str()
            )
        } else if args.is_none() || style != CallStyle::Parens {
            t!(
                LangParseEventHeaderParens,
                line = line.as_str(),
                header = header.as_str()
            )
        } else if takes_names && matches!(first, Some(ExprKind::Name(_))) {
            t!(
                LangParseEventHeaderQuotes,
                line = line.as_str(),
                header = header.as_str()
            )
        } else {
            return None;
        };
        let mut hints = vec![crate::docs::note_line(&note)];
        hints.extend(example);
        Some((None, hints))
    }

    /// Parses statements until a block-ending keyword or the end of the file.
    fn parse_block(&mut self) -> Block {
        self.with_newline_mode(false, |p| {
            let mut stmts = Vec::new();
            loop {
                while matches!(p.peek(), TokenKind::Newline | TokenKind::Semicolon) {
                    p.advance();
                }
                if p.too_many_errors() || is_block_end(p.peek()) {
                    break;
                }
                if p.at_misspelled_elif() {
                    break;
                }
                let depth = p.newline_modes.len();
                match p.parse_statement() {
                    Ok(stmt) => {
                        let next = p.peek().clone();
                        if !matches!(next, TokenKind::Newline | TokenKind::Semicolon)
                            && !is_block_end(&next)
                        {
                            // `x = wait 2`: a call without parentheses inside an expression.
                            let reported = trailing_expr(&stmt.kind)
                                .is_some_and(|e| p.report_missing_parens(e));
                            if !reported {
                                p.error_here(t!(
                                    LangParseExpectedNewline,
                                    found = next.to_string()
                                ));
                            }
                            p.synchronize();
                        }
                        stmts.push(stmt);
                    }
                    Err(ParseError) => {
                        p.newline_modes.truncate(depth);
                        p.synchronize();
                    }
                }
            }
            stmts
        })
    }

    /// `elseif` / `elsif` (Lua, Ruby, Perl) inside an `if`: reported, and read as `elif`.
    fn at_misspelled_elif(&mut self) -> bool {
        if self.in_if == 0 {
            return false;
        }
        let TokenKind::Ident(word) = self.peek() else {
            return false;
        };
        if !matches!(word.as_str(), "elseif" | "elsif" | "elseIf" | "elif_") {
            return false;
        }
        let word = word.clone();
        let span = self.peek_span();
        self.error_hints(
            span,
            t!(LangParseUseElif, word = word.as_str()),
            vec!["example: elif score > 5 then".to_owned()],
        );
        self.tokens[self.pos].kind = TokenKind::Elif;
        true
    }

    /// Skips to the start of the next statement.
    fn synchronize(&mut self) {
        loop {
            match self.peek() {
                TokenKind::Newline | TokenKind::Semicolon => {
                    self.advance();
                    return;
                }
                kind if is_block_end(kind) => return,
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Skips tokens until one of `stop` (not consumed), a newline or a block end.
    fn recover_to(&mut self, stop: &[TokenKind]) {
        loop {
            let kind = self.peek();
            if stop.contains(kind) || *kind == TokenKind::Newline || is_block_end(kind) {
                return;
            }
            self.advance();
        }
    }

    /// Parses the body of a construct opened by `opener` until one of `terminators`. Stray
    /// block keywords inside are reported and skipped. Does not consume the terminator.
    fn parse_body(&mut self, opener: &str, terminators: &[TokenKind]) -> Block {
        self.nesting += 1;
        let mut body = Vec::new();
        loop {
            body.extend(self.parse_block());
            let kind = self.peek().clone();
            if terminators.contains(&kind) || kind == TokenKind::Eof || self.too_many_errors() {
                break;
            }
            let hints = self.stray_hints();
            let span = self.advance().span;
            let message = t!(
                LangParseUnexpectedInside,
                token = kind.to_string(),
                opener = opener
            );
            self.cascade_error(span, message, hints);
        }
        self.nesting -= 1;
        body
    }

    /// Hints for a stray block keyword at the current token: `elif` and `else` belong to
    /// an `if`, before its `end`.
    fn stray_hints(&mut self) -> Vec<String> {
        let kind = self.peek().clone();
        if !matches!(kind, TokenKind::Else | TokenKind::Elif) {
            return Vec::new();
        }
        let mut hints = Vec::new();
        if kind == TokenKind::Else && self.peek_second() == &TokenKind::If {
            hints.push(format!("note: {}", t!(LangParseElseIfNote)));
        }
        hints.push(format!("note: {}", t!(LangParseElifElseNote)));
        hints.extend(
            [
                "example:",
                "  if score > 10 then print(\"win\")",
                "  elif score > 5 then print(\"almost\")",
                "  end",
            ]
            .map(str::to_owned),
        );
        hints
    }

    /// Consumes the `end` of a construct, or reports that it is missing.
    fn expect_end(&mut self, opener: &str, opener_span: Span) -> PResult<Span> {
        if self.check(&TokenKind::End) {
            return Ok(self.advance().span);
        }
        let message = t!(
            LangParseNoMatchingEnd,
            opener = opener,
            found = self.peek().to_string()
        );
        self.cascade_error(opener_span, message, end_example(opener));
        Err(ParseError)
    }

    fn parse_statement(&mut self) -> PResult<Stmt> {
        self.enter()?;
        let result = self.parse_statement_inner();
        self.leave();
        result
    }

    #[inline(never)]
    fn parse_statement_inner(&mut self) -> PResult<Stmt> {
        let start = self.peek_span();
        // The arms only dispatch; the work is out of line to keep this frame small (see
        // `parse_comparison`).
        let kind = match self.peek().clone() {
            TokenKind::Var => self.parse_var()?,
            TokenKind::Const => self.parse_const()?,
            TokenKind::Func if matches!(self.peek_second(), TokenKind::Ident(_)) => {
                self.parse_func_declaration(start)?
            }
            TokenKind::Global if self.peek_second() != &TokenKind::Dot => {
                self.parse_global(start)?
            }
            TokenKind::Class => self.parse_class(start)?,
            TokenKind::Import => self.parse_import(start)?,
            TokenKind::From => self.parse_from_import(start)?,
            TokenKind::If => self.parse_if(start)?,
            TokenKind::While => self.parse_while(start)?,
            TokenKind::For => self.parse_for(start)?,
            TokenKind::Try => self.parse_try(start)?,
            TokenKind::Return => self.parse_return()?,
            TokenKind::Break => {
                self.advance();
                StmtKind::Break
            }
            TokenKind::Continue => {
                self.advance();
                StmtKind::Continue
            }
            TokenKind::Throw => {
                self.advance();
                StmtKind::Throw(self.parse_expr()?)
            }
            TokenKind::Ident(word) if word == "every" && self.at_every() => {
                self.parse_every(start)?
            }
            TokenKind::Ident(word) if word == "every" && self.at_every_without_do() => {
                let span = self.peek_span();
                return Err(self.error_hints(
                    span,
                    t!(LangParseEveryDo),
                    crate::docs::every_hints(),
                ));
            }
            TokenKind::Ident(word) if self.event_header(&word, false).is_some() => {
                self.parse_event_statement(start, &word)?
            }
            TokenKind::Ident(word) if self.at_declaration_habit(&word) => {
                self.parse_declaration_habit(start, &word)?
            }
            _ => self.parse_expr_or_assignment()?,
        };
        Ok(Stmt {
            kind,
            span: start.to(self.prev_span),
        })
    }

    /// At the word `every`: does a `do` follow later on this line, outside brackets? Then
    /// the statement is an `every` block; otherwise `every` is an ordinary name
    /// (`var every = 1.2`, `wait(every)`; `docs/m16.md` §5.2).
    fn at_every(&mut self) -> bool {
        let mut depth = 0usize;
        for token in self.tokens.iter().skip(self.pos + 1) {
            match token.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1)
                }
                TokenKind::Do if depth == 0 => return true,
                TokenKind::Newline | TokenKind::Semicolon if depth == 0 => return false,
                TokenKind::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// `every 1 s` without `do` in a file that has no `every` of its own: a timer with its
    /// `do` forgotten, not a call.
    fn at_every_without_do(&mut self) -> bool {
        let Some(next) = self.tokens.get(self.pos + 1) else {
            return false;
        };
        let here = self.tokens[self.pos].span;
        next.span.line == here.end_line
            && matches!(
                next.kind,
                TokenKind::Int(_) | TokenKind::Float(_) | TokenKind::Ident(_)
            )
            && !self.declares("every")
    }

    /// `every N [unit] do ... end` (`docs/m16.md` §5.3). The unit is a word right after the
    /// time; the expression parser stops before it (`every delay * 2 m do`).
    #[inline(never)]
    fn parse_every(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        if self.check(&TokenKind::Do) {
            let span = self.peek_span();
            self.error_hints(span, t!(LangParseEveryDo), crate::docs::every_hints());
            self.advance();
            let _ = self.parse_body("every", &[TokenKind::End]);
            let _ = self.expect_end("every", start);
            return Err(ParseError);
        }
        let interval = self.parse_expr();
        let mut ok = interval.is_ok();
        let mut unit = TimeUnit::S;
        if ok {
            match self.peek().clone() {
                TokenKind::Do => {}
                TokenKind::Ident(word) => {
                    let span = self.advance().span;
                    match TimeUnit::from_word(&word) {
                        Some(u) => unit = u,
                        None => {
                            self.error_hints(
                                span,
                                t!(LangParseEveryUnit, unit = word.as_str()),
                                crate::docs::every_hints(),
                            );
                            ok = false;
                        }
                    }
                }
                _ => {}
            }
            if ok && !self.check(&TokenKind::Do) {
                let span = self.peek_span();
                self.error_hints(span, t!(LangParseEveryDo), crate::docs::every_hints());
                ok = false;
            }
        }
        self.recover_to(&[TokenKind::Do]);
        self.eat(&TokenKind::Do);
        let body = self.parse_body("every", &[TokenKind::End]);
        let end = self.expect_end("every", start)?;
        let interval = interval?;
        if !ok {
            return Err(ParseError);
        }
        Ok(StmtKind::Every(EveryDecl {
            interval,
            unit,
            body: Function {
                params: Vec::new(),
                body,
                span: start.to(end),
            },
        }))
    }

    /// `def f()`, `fn f()`, `let x = 1`, `int x = 1`: a declaration written the way
    /// another language does it.
    fn at_declaration_habit(&mut self, word: &str) -> bool {
        let second_is_name = matches!(self.peek_second(), TokenKind::Ident(_));
        (FUNCTION_WORDS.contains(&word) || VARIABLE_WORDS.contains(&word))
            && (second_is_name || self.peek_second() == &TokenKind::Func)
    }

    /// Reports the habit with the MurkaPL way and parses the declaration as if it was
    /// written that way, so its `end` and the rest of the file make no follow-up errors.
    #[inline(never)]
    fn parse_declaration_habit(&mut self, start: Span, word: &str) -> PResult<StmtKind> {
        let span = self.peek_span();
        // `local function f()` (Lua) is a function.
        let second_is_function = match self.peek_second() {
            TokenKind::Func => true,
            TokenKind::Ident(w) => FUNCTION_WORDS.contains(&w.as_str()),
            _ => false,
        };
        if FUNCTION_WORDS.contains(&word) || second_is_function {
            let word = if second_is_function {
                "local function"
            } else {
                word
            };
            self.error_hints(
                span,
                t!(LangParseHabitFunc, word = word),
                vec![
                    "example:".to_owned(),
                    "  func jump(height)".to_owned(),
                    "      y += height".to_owned(),
                    "  end".to_owned(),
                ],
            );
            if second_is_function {
                self.advance();
            }
            return self.parse_func_declaration(start);
        }
        let typed = !matches!(word, "let" | "local" | "my" | "dim" | "auto");
        let (message, example) = if typed {
            let ty = match word {
                "float" | "double" => "float",
                "string" | "char" => "string",
                "bool" | "boolean" => "bool",
                _ => "int",
            };
            (
                t!(LangParseHabitVarTyped, ty = ty),
                format!("example: var lives: {ty} = 3"),
            )
        } else {
            (
                t!(LangParseHabitVar, word = word),
                "example: var lives = 3".to_owned(),
            )
        };
        self.error_hints(span, message, vec![example]);
        self.parse_var()
    }

    #[inline(never)]
    fn parse_var(&mut self) -> PResult<StmtKind> {
        self.advance();
        let name = self.expect_ident(|| t!(LangCtxAfter, word = "var"))?;
        let ty = self.parse_optional_type()?;
        let value = if self.eat(&TokenKind::Assign) {
            Some(self.parse_packed_value()?)
        } else {
            None
        };
        Ok(StmtKind::Var { name, ty, value })
    }

    /// The value of a declaration: `v`, or `a, b, ...` packed into one list (one target with
    /// several values makes a list, engine-api.md §4.1).
    fn parse_packed_value(&mut self) -> PResult<Expr> {
        let first = self.parse_expr()?;
        if !self.check(&TokenKind::Comma) {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(&TokenKind::Comma) {
            items.push(self.parse_expr()?);
        }
        Ok(pack(items))
    }

    /// `global [const] name [: type] [= value]` (engine-api.md §15.4).
    #[inline(never)]
    fn parse_global(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        self.require_top_level("global", start)?;
        let is_const = self.eat(&TokenKind::Const);
        let name = self.expect_ident(|| {
            if is_const {
                t!(LangCtxAfter, word = "global const")
            } else {
                t!(LangCtxAfter, word = "global")
            }
        })?;
        let ty = self.parse_optional_type()?;
        let value = if self.eat(&TokenKind::Assign) {
            Some(self.parse_packed_value()?)
        } else if is_const {
            return Err(self.error_here(t!(LangParseGlobalConstValue, name = name.name.as_str())));
        } else {
            None
        };
        Ok(StmtKind::Global {
            name,
            is_const,
            ty,
            value,
        })
    }

    #[inline(never)]
    fn parse_const(&mut self) -> PResult<StmtKind> {
        self.advance();
        let name = self.expect_ident(|| t!(LangCtxAfter, word = "const"))?;
        let ty = self.parse_optional_type()?;
        if !self.eat(&TokenKind::Assign) {
            return Err(self.error_here(t!(LangParseConstValue, name = name.name.as_str())));
        }
        let value = self.parse_packed_value()?;
        Ok(StmtKind::Const { name, ty, value })
    }

    #[inline(never)]
    fn parse_func_declaration(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let name = self.expect_ident(|| t!(LangCtxAfter, word = "func"))?;
        if self.at_handler() {
            // Checked first but reported after the body is parsed, so the handler's `end`
            // is not mistaken for the end of the enclosing block.
            let misplaced = self.nesting > 0;
            let handler = self.parse_handler_rest(start, name, true)?;
            if misplaced {
                return Err(self.error(start, t!(LangParseHandlerMisplaced)));
            }
            return Ok(StmtKind::Handler(handler));
        }
        let func = self.parse_function_rest(start)?;
        Ok(StmtKind::Func { name, func })
    }

    /// At an event name at the start of a statement (`in_class`: of a class-body line): is
    /// this a header without `func` (`docs/m16.md` §4.2), and of which shape?
    fn event_header(&mut self, word: &str, in_class: bool) -> Option<HeaderShape> {
        let event = self.events.iter().find(|e| e.name == word)?;
        let takes_names = event.max_filters > 0;
        // Inside a method, `hold("x")` calls the class's own `hold` if it has one.
        if self.in_class && !in_class && self.functions.contains(word) {
            return None;
        }
        self.skip_ignored_newlines();
        let tokens = &self.tokens;
        let mut i = self.pos + 1;
        let dotted = tokens.get(i).is_some_and(|t| t.kind == TokenKind::Dot);
        if dotted {
            let member = &tokens.get(i + 1)?.kind;
            if !matches!(member, TokenKind::Ident(_)) && keyword_text(member).is_none() {
                return None;
            }
            i += 2;
        }
        if tokens.get(i)?.kind != TokenKind::LParen {
            return None;
        }
        let open = i;
        let mut first = open + 1;
        while tokens.get(first)?.kind == TokenKind::Newline {
            first += 1;
        }
        let shape = match &tokens[first].kind {
            TokenKind::RParen => HeaderShape::Empty,
            TokenKind::Str(_) => HeaderShape::Names,
            TokenKind::Ident(_) if in_class && !dotted => HeaderShape::Params,
            _ => return None,
        };
        // The matching `)`, then the end of the line or a statement on the same line (the
        // one-line form); anything else (`.`, `[`, `=`, an operator) makes an expression.
        let mut depth = 0usize;
        let mut close = open;
        loop {
            match &tokens.get(close)?.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            close += 1;
        }
        if shape == HeaderShape::Params
            && !tokens[open + 1..close].iter().all(|t| {
                matches!(
                    t.kind,
                    TokenKind::Ident(_) | TokenKind::Comma | TokenKind::Newline
                )
            })
        {
            return None;
        }
        let after = &tokens.get(close + 1)?.kind;
        let ends_header = matches!(
            after,
            TokenKind::Newline
                | TokenKind::Semicolon
                | TokenKind::Eof
                | TokenKind::Ident(_)
                | TokenKind::SelfKw
                | TokenKind::Super
                | TokenKind::Global
                | TokenKind::Var
                | TokenKind::Const
                | TokenKind::If
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Try
                | TokenKind::Return
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Throw
        );
        if !ends_header {
            return None;
        }
        // `back()` (an event without names) anywhere at the top level; `pressed()` only in
        // a class body, or at the top level, where it is reported as a missing name. In a
        // function, `back()` and `pressed()` are calls.
        let empty_ok = in_class || (self.nesting == 0 && !dotted) || (dotted && takes_names);
        match shape {
            HeaderShape::Empty if !empty_ok => None,
            _ => Some(shape),
        }
    }

    /// A statement that starts with an event header without `func`: `pressed("A") ... end`
    /// is a handler, `back() ... end` the back callback (`docs/m16.md` §4).
    #[inline(never)]
    fn parse_event_statement(&mut self, start: Span, word: &str) -> PResult<StmtKind> {
        // Checked first but reported after the body is parsed, so the handler's `end` is
        // not mistaken for the end of the enclosing block.
        let misplaced = self.nesting > 0;
        let takes_names = self
            .events
            .iter()
            .any(|e| e.name == word && e.max_filters > 0);
        let shape = self.event_header(word, false);
        let name = self.expect_ident(String::new)?;
        match shape {
            Some(HeaderShape::Empty) if self.peek_second() == &TokenKind::RParen => {
                let func = self.parse_function_rest_as(start, word);
                if takes_names {
                    // `pressed()` at the top level: the name in quotes is missing.
                    return Err(self.error_hints(
                        name.span,
                        t!(LangNameUndefined, name = word),
                        vec![crate::docs::note_line(&t!(LangNameEventNote, name = word))],
                    ));
                }
                Ok(StmtKind::Func { name, func: func? })
            }
            _ => {
                let handler = self.parse_handler_rest(start, name, false)?;
                if misplaced {
                    return Err(self.error(start, t!(LangParseHandlerMisplaced)));
                }
                Ok(StmtKind::Handler(handler))
            }
        }
    }

    /// A class-body line that starts with an event header without `func`: `pressed() ... end`
    /// is the method `pressed`, `hold("Jump") ... end` a handler of the class.
    #[inline(never)]
    fn parse_class_event(&mut self, start: Span, word: &str) -> PResult<ClassMember> {
        let shape = self.event_header(word, true);
        let name = self.expect_ident(String::new)?;
        match shape {
            Some(HeaderShape::Empty) if self.peek_second() == &TokenKind::RParen => {
                let func = self.parse_function_rest_as(start, word)?;
                Ok(ClassMember::Method { name, func })
            }
            Some(HeaderShape::Params) => {
                // `collision(other) ... end`: a parameter needs the `func` form.
                let span = self.peek_span();
                let func = self.parse_function_rest_as(start, word);
                let params: Vec<&str> = func
                    .as_ref()
                    .map(|f| f.params.iter().map(|p| p.name.name.as_str()).collect())
                    .unwrap_or_default();
                let param = params.join(", ");
                let header = format!("func {word}({param})");
                Err(self.error_hints(
                    name.span.to(span),
                    t!(
                        LangParseClassEventParam,
                        name = word,
                        param = param.as_str()
                    ),
                    vec![format!("{} {header} ... end", crate::docs::example_label())],
                ))
            }
            _ => {
                let handler = self.parse_handler_rest(start, name, false)?;
                Ok(ClassMember::Handler(handler))
            }
        }
    }

    /// After `func name`: is this an event handler (`func name.class(...)` or a text in
    /// quotes right after `(`)?
    fn at_handler(&mut self) -> bool {
        match self.peek() {
            TokenKind::Dot => true,
            TokenKind::LParen => {
                self.with_newline_mode(true, |p| matches!(p.peek_second(), TokenKind::Str(_)))
            }
            _ => false,
        }
    }

    /// `[.class] ("A", ...) body end` after `func event`, or after `event` alone
    /// (`with_func` false, `docs/m16.md` §4) (engine-api.md §7.3).
    #[inline(never)]
    fn parse_handler_rest(
        &mut self,
        start: Span,
        event: Ident,
        with_func: bool,
    ) -> PResult<HandlerDecl> {
        // A missing `end` names the word the user started the block with.
        let opener = if with_func {
            "func".to_owned()
        } else {
            event.name.clone()
        };
        let head = if with_func {
            format!("func {}", event.name)
        } else {
            event.name.clone()
        };
        // Header errors are reported, then the body is still parsed so its `end` does not
        // confuse the enclosing block.
        let mut failed = false;
        let by_class = if self.eat(&TokenKind::Dot) {
            match self.expect_member_name(|| t!(LangCtxAfter, word = ".")) {
                Ok(member) if member.name == "class" => {}
                Ok(member) => {
                    self.error(
                        member.span,
                        t!(
                            LangParseHandlerClass,
                            event = event.name.as_str(),
                            head = head.as_str()
                        ),
                    );
                    failed = true;
                }
                Err(ParseError) => failed = true,
            }
            true
        } else {
            false
        };
        let filters = if failed {
            Err(ParseError)
        } else {
            self.parse_handler_filters(&event, &head)
        };
        let filters = match filters {
            Ok(filters) => filters,
            Err(ParseError) => {
                self.recover_to(&[]);
                let _ = self.parse_body(&opener, &[TokenKind::End]);
                self.expect_end(&opener, start)?;
                return Err(ParseError);
            }
        };
        let body = self.parse_body(&opener, &[TokenKind::End]);
        let end = match self.expect_end(&opener, start) {
            Ok(end) => end,
            Err(e) => {
                // Without its `end`, this "handler" may have been a call of the file's own
                // `pressed`: what it swallowed counts for the declarations (see
                // [`parse_with_options`]).
                if !with_func {
                    self.orphans.extend(body);
                }
                return Err(e);
            }
        };
        Ok(HandlerDecl {
            event,
            by_class,
            filters,
            func: Function {
                params: Vec::new(),
                body,
                span: start.to(end),
            },
            with_func,
        })
    }

    /// `("A", "B")` of an event handler; `head` is how the user started it (`func pressed`
    /// or `pressed`).
    fn parse_handler_filters(&mut self, event: &Ident, head: &str) -> PResult<Vec<(String, Span)>> {
        self.expect(&TokenKind::LParen, || t!(LangCtxEventName))?;
        self.with_newline_mode(true, |p| {
            let mut filters = Vec::new();
            while !p.check(&TokenKind::RParen) {
                if let TokenKind::Str(text) = p.peek() {
                    let text = text.clone();
                    let span = p.advance().span;
                    filters.push((text, span));
                } else {
                    let found = p.peek().clone();
                    return Err(p.error_here(t!(
                        LangParseHandlerNames,
                        event = event.name.as_str(),
                        head = head,
                        found = found.to_string()
                    )));
                }
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(&TokenKind::RParen, || t!(LangCtxCloseEventNames))?;
            Ok(filters)
        })
    }

    #[inline(never)]
    fn parse_while(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let cond = self.parse_header_expr(&TokenKind::Do, "the 'while' condition");
        let body = self.parse_body("while", &[TokenKind::End]);
        self.expect_end("while", start)?;
        Ok(StmtKind::While { cond: cond?, body })
    }

    #[inline(never)]
    fn parse_return(&mut self) -> PResult<StmtKind> {
        self.advance();
        let next = self.peek().clone();
        let value =
            if matches!(next, TokenKind::Newline | TokenKind::Semicolon) || is_block_end(&next) {
                None
            } else {
                Some(self.parse_expr()?)
            };
        Ok(StmtKind::Return(value))
    }

    /// Parses a condition followed by `then`/`do`. On an error, skips to the keyword so the
    /// body can still be parsed (fewer follow-up errors).
    fn parse_header_expr(&mut self, keyword: &TokenKind, what: &str) -> PResult<Expr> {
        let cond = self.parse_expr();
        if cond.is_err() {
            self.recover_to(std::slice::from_ref(keyword));
            self.eat(keyword);
            return cond;
        }
        if !self.eat(keyword) {
            let found = self.peek().clone();
            let span = self.peek_span();
            if let Ok(c) = &cond {
                // `if jump 5 then`, `while wait 1 do`.
                if self.report_missing_parens(c) {
                    self.recover_to(std::slice::from_ref(keyword));
                    self.eat(keyword);
                    return Err(ParseError);
                }
            }
            if found == TokenKind::Colon {
                // `if x == 1:` (Python): reported, then read as `then` so the body parses.
                self.advance();
                let mut hints = vec!["example:".to_owned()];
                hints.extend(
                    end_example(block_of(what))
                        .into_iter()
                        .skip(1)
                        .collect::<Vec<_>>(),
                );
                self.error_hints(
                    span,
                    t!(
                        LangParseHeaderColon,
                        keyword = keyword.to_string(),
                        what = header_phrase(what)
                    ),
                    hints,
                );
                return cond;
            }
            if found == TokenKind::Assign {
                // `if lives = 0 then`: `=` stores, `==` compares.
                self.error_hints(
                    span,
                    t!(LangParseHeaderAssign, what = header_phrase(what)),
                    vec![format!("example: {}", header_example(what, true))],
                );
            } else {
                self.error_hints(
                    span,
                    t!(
                        LangParseHeaderExpected,
                        keyword = keyword.to_string(),
                        what = header_phrase(what),
                        found = found.to_string()
                    ),
                    vec![format!("example: {}", header_example(what, false))],
                );
            }
            self.recover_to(std::slice::from_ref(keyword));
            self.eat(keyword);
            return Err(ParseError);
        }
        cond
    }

    #[inline(never)]
    fn parse_if(&mut self, start: Span) -> PResult<StmtKind> {
        self.in_if += 1;
        let result = self.parse_if_inner(start);
        self.in_if -= 1;
        result
    }

    fn parse_if_inner(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let mut branches = Vec::new();
        let mut failed = false;
        let mut else_ifs = 0;
        let cond = self.parse_header_expr(&TokenKind::Then, "the 'if' condition");
        let body = self.parse_body("if", &[TokenKind::Elif, TokenKind::Else, TokenKind::End]);
        match cond {
            Ok(c) => branches.push((c, body)),
            Err(_) => failed = true,
        }
        let mut else_body = None;
        loop {
            let else_if = self.check(&TokenKind::Else) && self.peek_second() == &TokenKind::If;
            if else_if {
                // `else if` (C, JavaScript): reported, then read as `elif`.
                let else_span = self.advance().span;
                let span = else_span.to(self.peek_span());
                self.advance();
                self.error_hints(
                    span,
                    t!(LangParseUseElif, word = "else if"),
                    vec!["example: elif score > 5 then".to_owned()],
                );
                else_ifs += 1;
            }
            if else_if || self.eat(&TokenKind::Elif) {
                let cond = self.parse_header_expr(&TokenKind::Then, "the 'elif' condition");
                let body =
                    self.parse_body("elif", &[TokenKind::Elif, TokenKind::Else, TokenKind::End]);
                match cond {
                    Ok(c) => branches.push((c, body)),
                    Err(_) => failed = true,
                }
            } else if self.eat(&TokenKind::Else) {
                if self.check(&TokenKind::Colon) {
                    // `else:` (Python).
                    let span = self.advance().span;
                    if !self.error_on_line(span.line) {
                        self.error(span, t!(LangParseElseColon));
                    }
                }
                else_body = Some(self.parse_body("else", &[TokenKind::End]));
                break;
            } else {
                break;
            }
        }
        self.expect_end("if", start)?;
        // `else if ... end end` (an `if` nested in the `else`): the extra `end`s line up
        // with this `if`; they belong to the `else if`s already reported.
        for _ in 0..else_ifs {
            let mut i = self.pos;
            while self.tokens[i].kind == TokenKind::Newline {
                i += 1;
            }
            let next = &self.tokens[i];
            if next.kind == TokenKind::End && next.span.col == start.col {
                self.pos = i + 1;
                self.prev_span = self.tokens[i].span;
            } else {
                break;
            }
        }
        if failed {
            return Err(ParseError);
        }
        Ok(StmtKind::If {
            branches,
            else_body,
        })
    }

    #[inline(never)]
    fn parse_for(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let mut vars = vec![self.expect_ident(|| t!(LangCtxAfter, word = "for"))?];
        if self.eat(&TokenKind::Comma) {
            vars.push(self.expect_ident(|| t!(LangCtxAfter, word = ","))?);
        }
        self.expect(&TokenKind::In, || t!(LangCtxLoopVars))?;
        let iterable = self.parse_header_expr(&TokenKind::Do, "the 'for' header");
        let body = self.parse_body("for", &[TokenKind::End]);
        self.expect_end("for", start)?;
        Ok(StmtKind::For {
            vars,
            iterable: iterable?,
            body,
        })
    }

    #[inline(never)]
    fn parse_try(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let terminators = [TokenKind::Catch, TokenKind::Finally, TokenKind::End];
        let body = self.parse_body("try", &terminators);
        let mut catch = None;
        if self.eat(&TokenKind::Catch) {
            let name = if let TokenKind::Ident(_) = self.peek() {
                Some(self.expect_ident(|| t!(LangCtxAfter, word = "catch"))?)
            } else {
                None
            };
            let body = self.parse_body("catch", &[TokenKind::Finally, TokenKind::End]);
            catch = Some(CatchClause { name, body });
        }
        let finally = if self.eat(&TokenKind::Finally) {
            Some(self.parse_body("finally", &[TokenKind::End]))
        } else {
            None
        };
        self.expect_end("try", start)?;
        if catch.is_none() && finally.is_none() {
            return Err(self.error(start, t!(LangParseTryNeeds)));
        }
        Ok(StmtKind::Try {
            body,
            catch,
            finally,
        })
    }

    fn require_top_level(&mut self, what: &str, span: Span) -> PResult<()> {
        if self.nesting > 0 {
            return Err(self.error(span, t!(LangParseTopLevelOnly, what = what)));
        }
        Ok(())
    }

    #[inline(never)]
    fn parse_import(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        self.require_top_level("import", start)?;
        let (path, path_span) = self.expect_string(|| t!(LangCtxAfter, word = "import"))?;
        let alias = if self.eat(&TokenKind::As) {
            Some(self.expect_ident(|| t!(LangCtxAfter, word = "as"))?)
        } else {
            None
        };
        Ok(StmtKind::Import {
            path,
            path_span,
            alias,
        })
    }

    #[inline(never)]
    fn parse_from_import(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        self.require_top_level("from", start)?;
        let (path, path_span) = self.expect_string(|| t!(LangCtxAfter, word = "from"))?;
        self.expect(&TokenKind::Import, || t!(LangCtxModulePath))?;
        let mut names = Vec::new();
        loop {
            let name = self.expect_ident(|| t!(LangCtxToImport))?;
            let alias = if self.eat(&TokenKind::As) {
                Some(self.expect_ident(|| t!(LangCtxAfter, word = "as"))?)
            } else {
                None
            };
            names.push((name, alias));
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(StmtKind::FromImport {
            path,
            path_span,
            names,
        })
    }

    fn expect_string(&mut self, context: impl FnOnce() -> String) -> PResult<(String, Span)> {
        if let TokenKind::Str(s) = self.peek() {
            let s = s.clone();
            let span = self.advance().span;
            Ok((s, span))
        } else {
            let found = self.peek().clone();
            Err(self.error_here(t!(
                LangParseExpectedString,
                context = context(),
                found = found.to_string()
            )))
        }
    }

    #[inline(never)]
    fn parse_class(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        // Checked first but reported after the body is parsed, so the class's `end` is not
        // mistaken for the end of the enclosing block.
        let misplaced = self.nesting > 0;
        let name = self.expect_ident(|| t!(LangCtxAfter, word = "class"))?;
        let extends = if self.eat(&TokenKind::Extends) {
            Some(self.parse_type()?)
        } else if matches!(
            self.peek(),
            TokenKind::LParen | TokenKind::Colon | TokenKind::Lt
        ) && matches!(self.peek_second(), TokenKind::Ident(_))
        {
            // `class P(Base)` (Python), `class P : Base` (C++, Kotlin), `class P < Base`
            // (Ruby): reported, then read as `extends`.
            let open = self.advance();
            let parent = self.parse_type()?;
            let span = open.span.to(parent.span);
            let base = parent
                .path
                .last()
                .map_or("", |i| i.name.as_str())
                .to_owned();
            self.error_hints(
                span,
                t!(
                    LangParseParentExtends,
                    name = name.name.as_str(),
                    base = base.as_str()
                ),
                vec![format!("example: class Boss extends {base}")],
            );
            if open.kind == TokenKind::LParen {
                self.eat(&TokenKind::RParen);
            }
            self.eat(&TokenKind::Colon);
            Some(parent)
        } else {
            None
        };
        self.nesting += 1;
        let was_in_class = std::mem::replace(&mut self.in_class, true);
        let members = self.with_newline_mode(false, |p| {
            let mut members = Vec::new();
            loop {
                while matches!(p.peek(), TokenKind::Newline | TokenKind::Semicolon) {
                    p.advance();
                }
                if p.too_many_errors() || is_block_end(p.peek()) {
                    break;
                }
                match p.parse_class_member() {
                    Ok(m) => members.push(m),
                    Err(ParseError) => p.synchronize(),
                }
            }
            members
        });
        self.in_class = was_in_class;
        self.nesting -= 1;
        self.expect_end("class", start)?;
        if misplaced {
            self.require_top_level("class", start)?;
        }
        Ok(StmtKind::Class(ClassDecl {
            name,
            extends,
            members,
        }))
    }

    #[inline(never)]
    fn parse_class_member(&mut self) -> PResult<ClassMember> {
        let start = self.peek_span();
        match self.peek().clone() {
            TokenKind::Var => {
                self.advance();
                let name = self.expect_ident(|| t!(LangCtxAfter, word = "var"))?;
                let ty = self.parse_optional_type()?;
                let value = if self.eat(&TokenKind::Assign) {
                    Some(self.parse_packed_value()?)
                } else {
                    None
                };
                Ok(ClassMember::Field {
                    name,
                    ty,
                    value,
                    span: start.to(self.prev_span),
                    form: FieldForm::Var,
                })
            }
            TokenKind::Const => {
                self.advance();
                let name = self.expect_ident(|| t!(LangCtxAfter, word = "const"))?;
                let ty = self.parse_optional_type()?;
                self.expect(&TokenKind::Assign, || t!(LangCtxConstantName))?;
                let value = self.parse_packed_value()?;
                Ok(ClassMember::Const {
                    name,
                    ty,
                    value,
                    span: start.to(self.prev_span),
                })
            }
            TokenKind::Func => {
                self.advance();
                let name = self.expect_ident(|| t!(LangCtxAfter, word = "func"))?;
                if self.at_handler() {
                    let handler = self.parse_handler_rest(start, name, true)?;
                    return Ok(ClassMember::Handler(handler));
                }
                let func = self.parse_function_rest(start)?;
                Ok(ClassMember::Method { name, func })
            }
            TokenKind::Ident(_) if self.peek_second() == &TokenKind::Assign => {
                let name = self.expect_ident(String::new)?;
                self.advance();
                let value = self.parse_packed_value()?;
                Ok(ClassMember::Field {
                    name,
                    ty: None,
                    value: Some(value),
                    span: start.to(self.prev_span),
                    form: FieldForm::Assign,
                })
            }
            TokenKind::Ident(word) if self.event_header(&word, true).is_some() => {
                self.parse_class_event(start, &word)
            }
            // Anything else is parsed as a statement, so the whole line (or block) is
            // skipped and the message can name it: only `self.p = value` is a class-body
            // setting (engine-api.md §3.2).
            _ => {
                let stmt = self.parse_statement()?;
                // `let speed = 5` / `def jump()` in a class (reported as a habit already):
                // a field or a method, so no second error follows.
                let stmt = match stmt.kind {
                    StmtKind::Var { name, ty, value } => {
                        return Ok(ClassMember::Field {
                            name,
                            ty,
                            value,
                            span: stmt.span,
                            form: FieldForm::Var,
                        });
                    }
                    StmtKind::Func { name, func } => {
                        return Ok(ClassMember::Method { name, func });
                    }
                    StmtKind::Every(every) => return Ok(ClassMember::Every(every)),
                    kind => Stmt {
                        kind,
                        span: stmt.span,
                    },
                };
                if let StmtKind::Assign { targets, values } = stmt.kind {
                    if let ([target], false) = (targets.as_slice(), values.is_empty()) {
                        // `self.p = v`, and part lines `texture.flipX = v` /
                        // `self.texture.flipX = v` (the member name keeps its dots; the
                        // compiler sets the part through the property).
                        if let Some((name, form)) = class_line_target(target) {
                            let mut values = values;
                            let value = if values.len() == 1 {
                                values.remove(0)
                            } else {
                                pack(values)
                            };
                            return Ok(ClassMember::Field {
                                name,
                                ty: None,
                                value: Some(value),
                                span: stmt.span,
                                form,
                            });
                        }
                    }
                }
                Err(self.error_hints(
                    stmt.span,
                    t!(LangParseClassBody),
                    [
                        "example:",
                        "  func ready()",
                        "      print(\"I am ready\")    # code that runs once at the start",
                        "  end",
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                ))
            }
        }
    }

    /// Parses `(params) body end` after `func` (and the name, if any).
    fn parse_function_rest(&mut self, start: Span) -> PResult<Function> {
        self.parse_function_rest_as(start, "func")
    }

    /// [`Self::parse_function_rest`] for a block the user opened with `opener` (`func`, or
    /// an event name: `pressed() ... end` in a class).
    #[inline(never)]
    fn parse_function_rest_as(&mut self, start: Span, opener: &str) -> PResult<Function> {
        self.expect(&TokenKind::LParen, || t!(LangCtxParamsStart))?;
        let params = self.with_newline_mode(true, |p| {
            let mut params = Vec::new();
            while !p.check(&TokenKind::RParen) {
                let name = p.expect_ident(|| t!(LangCtxForParam))?;
                if p.check(&TokenKind::LBracket) {
                    // `func pressed(Enemy[1])`: a numbered object where a handler takes a
                    // name in quotes (`docs/m15.1.md` §3.2).
                    let n = name.name.as_str();
                    return Err(p.error_hints(
                        name.span,
                        t!(LangParseParamIndex, name = n),
                        vec![crate::docs::note_line(&t!(
                            LangParseParamIndexNote,
                            name = n
                        ))],
                    ));
                }
                let ty = p.parse_optional_type()?;
                let default = if p.eat(&TokenKind::Assign) {
                    Some(p.parse_expr()?)
                } else {
                    None
                };
                params.push(Param { name, ty, default });
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(&TokenKind::RParen, || t!(LangCtxParamsClose))?;
            Ok(params)
        });
        let params = match params {
            Ok(params) => params,
            Err(ParseError) => {
                // Still parse the body so its `end` does not confuse the enclosing block.
                self.recover_to(&[]);
                Vec::new()
            }
        };
        if self.check(&TokenKind::Colon) && self.peek_second() == &TokenKind::Newline {
            // `def f():` (Python).
            let span = self.advance().span;
            if !self.error_on_line(span.line) {
                self.error(span, t!(LangParseParamsColon));
            }
        }
        let body = self.parse_body(opener, &[TokenKind::End]);
        let end = self.expect_end(opener, start)?;
        Ok(Function {
            params,
            body,
            span: start.to(end),
        })
    }

    fn parse_optional_type(&mut self) -> PResult<Option<TypeRef>> {
        if self.eat(&TokenKind::Colon) {
            Ok(Some(self.parse_type()?))
        } else {
            Ok(None)
        }
    }

    /// A type name: `int`, `func`, `Enemy`, `enemy.Enemy`.
    fn parse_type(&mut self) -> PResult<TypeRef> {
        let mut path = Vec::new();
        loop {
            // `func` and `nil` are keywords but also type names (§5.1, `x is nil`).
            let keyword = if self.check(&TokenKind::Func) {
                Some("func")
            } else if path.is_empty() && self.check(&TokenKind::Nil) {
                Some("nil")
            } else {
                None
            };
            let ident = if let Some(name) = keyword {
                let span = self.advance().span;
                Ident {
                    name: name.to_owned(),
                    span,
                }
            } else {
                self.expect_ident(|| t!(LangCtxForType))?
            };
            path.push(ident);
            if !self.eat(&TokenKind::Dot) {
                break;
            }
        }
        let span = path[0].span.to(path[path.len() - 1].span);
        Ok(TypeRef { path, span })
    }

    #[inline(never)]
    fn parse_expr_or_assignment(&mut self) -> PResult<StmtKind> {
        // Only a callee form (a name, `a.b`, `super.x`, `global.x`) can be the head of a call
        // without parentheses.
        let head = matches!(
            self.peek(),
            TokenKind::Ident(_) | TokenKind::SelfKw | TokenKind::Super | TokenKind::Global
        )
        .then(|| self.peek_span());
        let saved = std::mem::replace(&mut self.command_head, head);
        let first = self.parse_expr();
        self.command_head = saved;
        let first = first?;
        let mut targets = vec![first];
        while self.eat(&TokenKind::Comma) {
            targets.push(self.parse_expr()?);
        }
        let compound = match self.peek() {
            TokenKind::PlusEq => Some(BinaryOp::Add),
            TokenKind::MinusEq => Some(BinaryOp::Sub),
            TokenKind::StarEq => Some(BinaryOp::Mul),
            TokenKind::SlashEq => Some(BinaryOp::Div),
            TokenKind::SlashSlashEq => Some(BinaryOp::IDiv),
            TokenKind::PercentEq => Some(BinaryOp::Mod),
            TokenKind::StarStarEq => Some(BinaryOp::Pow),
            _ => None,
        };
        if self.check(&TokenKind::Assign) {
            self.advance();
            for target in &targets {
                self.check_target(target)?;
            }
            let mut values = vec![self.parse_expr()?];
            while self.eat(&TokenKind::Comma) {
                values.push(self.parse_expr()?);
            }
            // One target with several values makes a list (engine-api.md §4.1); several
            // targets need one value each.
            if targets.len() > 1 && values.len() != targets.len() {
                let span = targets[0].span.to(self.prev_span);
                return Err(self.error(
                    span,
                    t!(
                        LangParseAssignCount,
                        targets = targets.len(),
                        values = values.len()
                    ),
                ));
            }
            return self.finish_assignment(targets, values);
        }
        if let Some(op) = compound {
            let op_span = self.advance().span;
            if targets.len() != 1 {
                return Err(self.error(op_span, t!(LangParseCompoundOneTarget, op = op.symbol())));
            }
            let target = targets.remove(0);
            self.check_target(&target)?;
            match smooth_base(&target) {
                Some(SmoothBase::Property) => {
                    return Err(self.error(target.span, t!(LangParseSmoothAssign)));
                }
                Some(SmoothBase::Other) => {
                    return Err(self.error(target.span, t!(LangParseSmoothOther)));
                }
                Some(SmoothBase::Name) | None => {}
            }
            let value = self.parse_expr()?;
            if self.check(&TokenKind::Comma) {
                let message = if op == BinaryOp::Add {
                    t!(LangParseCompoundOneValueAdd, op = op.symbol())
                } else {
                    t!(LangParseCompoundOneValueUse, op = op.symbol())
                };
                return Err(self.error_here(message));
            }
            return Ok(StmtKind::CompoundAssign { target, op, value });
        }
        if targets.len() > 1 {
            let found = self.peek().clone();
            return Err(self.error_here(t!(LangParseExpectedAssign, found = found.to_string())));
        }
        let expr = targets.remove(0);
        self.expression_statement(expr)
    }

    /// `targets = values` after the checks of the counts: lowers `obj.p.smooth = ...` to a
    /// [`StmtKind::Tween`] (engine-api.md §8).
    fn finish_assignment(
        &mut self,
        mut targets: Vec<Expr>,
        values: Vec<Expr>,
    ) -> PResult<StmtKind> {
        let smooth = targets
            .iter()
            .position(|t| smooth_base(t).is_some())
            .map(|i| (i, smooth_base(&targets[i])));
        let Some((index, Some(base))) = smooth else {
            return Ok(StmtKind::Assign { targets, values });
        };
        let span = targets[index].span;
        match base {
            // `camera.smooth = 0.2`: `.smooth` right after a name is a normal property.
            SmoothBase::Name => Ok(StmtKind::Assign { targets, values }),
            SmoothBase::Other => Err(self.error(span, t!(LangParseSmoothOther))),
            SmoothBase::Property if targets.len() > 1 => {
                Err(self.error(span, t!(LangParseSmoothOnlyTarget)))
            }
            SmoothBase::Property if values.len() < 2 => Err(self.error_hints(
                span.to(self.prev_span),
                t!(LangParseSmoothNeedsValues),
                crate::docs::smooth_hints(),
            )),
            SmoothBase::Property => {
                let mut target = targets.remove(0);
                let ExprKind::Field { object, .. } =
                    std::mem::replace(&mut target.kind, ExprKind::Nil)
                else {
                    return Err(self.error(span, "internal error: bad smooth target"));
                };
                let mut property = *object;
                let ExprKind::Field { object, name } =
                    std::mem::replace(&mut property.kind, ExprKind::Nil)
                else {
                    return Err(self.error(span, "internal error: bad smooth target"));
                };
                Ok(StmtKind::Tween {
                    object: *object,
                    property: name,
                    values,
                })
            }
        }
    }

    /// A statement that is one expression: a call; a member access or a name alone is a
    /// call without arguments (engine-api.md §20 L12); followed by values on the same line,
    /// a call without parentheses (`jump 500`, `docs/m16.md` §1).
    fn expression_statement(&mut self, expr: Expr) -> PResult<StmtKind> {
        match &expr.kind {
            ExprKind::Call { .. } => Ok(StmtKind::Expr(expr)),
            _ if is_callee_form(&expr) => {
                if self.at_command_arg(&expr) {
                    return self.parse_command_call(expr);
                }
                let span = expr.span;
                Ok(StmtKind::Expr(Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args: Vec::new(),
                        style: CallStyle::Implicit,
                    },
                    span,
                }))
            }
            ExprKind::Binary {
                op: BinaryOp::Eq, ..
            } => Err(self.error(expr.span, t!(LangParseEqNothing))),
            _ => Err(self.error(expr.span, t!(LangParseExprNothing))),
        }
    }

    /// After the callee of a statement: does an argument start here (the table of
    /// `docs/m16.md` §1.2)? `-` and `~` start one only when written like a sign (`jump -5`:
    /// a space before, none after); `jump - 5` and `jump-5` are subtractions.
    fn at_command_arg(&mut self, callee: &Expr) -> bool {
        match self.peek() {
            TokenKind::Int(_)
            | TokenKind::Float(_)
            | TokenKind::Str(_)
            | TokenKind::FString(_)
            | TokenKind::Ident(_)
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Nil
            | TokenKind::SelfKw
            | TokenKind::Super
            | TokenKind::Global
            | TokenKind::Not
            | TokenKind::Func
            | TokenKind::LBrace => true,
            TokenKind::Minus | TokenKind::Tilde => self.at_sign(callee),
            _ => false,
        }
    }

    /// The current token (`-` or `~`) is written like a sign after `before`: a space
    /// before it and the next token right after it, on the same line.
    fn at_sign(&mut self, before: &Expr) -> bool {
        let sign = self.peek_span();
        let Some(next) = self.tokens.get(self.pos + 1) else {
            return false;
        };
        before.span.end_line == sign.line
            && before.span.end_col < sign.col
            && next.kind != TokenKind::Newline
            && next.span.line == sign.line
            && next.span.col == sign.end_col
    }

    /// `callee args` up to the end of the statement (`docs/m16.md` §1.2): `move 5, 0`,
    /// `wait 500 ms`. A `then` or `do` after it is reported (`wait 2 then`).
    #[inline(never)]
    fn parse_command_call(&mut self, callee: Expr) -> PResult<StmtKind> {
        let mut first = self.parse_expr()?;
        let is_wait = matches!(&callee.kind, ExprKind::Name(n) if n == "wait");
        if is_wait {
            if let Some(unit) = self.time_unit_here() {
                let unit_span = self.advance().span;
                first = with_time_unit(first, unit, unit_span);
            } else if let TokenKind::Ident(word) = self.peek().clone() {
                if self.unit_ends_value() {
                    // `wait 1 sec`, `wait 1 H`: a word after the time that is not a unit.
                    let span = self.peek_span();
                    let example = crate::docs::example_label();
                    let (usage, notes): (Vec<String>, Vec<String>) = self
                        .callee_hints("wait")
                        .into_iter()
                        .filter(|h| !h.starts_with(&example))
                        .partition(|h| h.starts_with(&crate::docs::usage_label()));
                    let mut hints = usage;
                    hints.push(format!("{example} wait 500 ms"));
                    hints.push(format!("{example} wait 2 s"));
                    hints.extend(notes);
                    return Err(self.error_hints(
                        span,
                        t!(LangParseEveryUnit, unit = word.as_str()),
                        hints,
                    ));
                }
            }
        }
        let mut args = vec![first];
        while self.eat(&TokenKind::Comma) {
            args.push(self.parse_expr()?);
        }
        if self.time_unit_here().is_some() && self.unit_ends_value() {
            // `jump 5 s`, `wait 1, 2 s`: only `wait` with one value takes a unit.
            let span = self.peek_span();
            return Err(self.error_hints(
                span,
                t!(LangParseUnitOnlyWait),
                vec![format!("{} wait 500 ms", crate::docs::example_label())],
            ));
        }
        let callee_text = short_text(&callee);
        if matches!(self.peek(), TokenKind::Then | TokenKind::Do) {
            // `wait 2 then ... end`: reported, and the block is still read so its `end`
            // closes it.
            let word = self.peek().to_string();
            let word = word.trim_matches('\'');
            let args_text: Vec<String> = args.iter().map(value_text).collect();
            let at = self.advance().span;
            self.error_hints(
                callee.span.to(at),
                t!(
                    LangParseCommandNotBlock,
                    callee = callee_text.as_str(),
                    arg = args_text.join(", "),
                    word = word
                ),
                vec![
                    crate::docs::example_label(),
                    "  wait 2".to_owned(),
                    "  print(\"2 seconds passed\")".to_owned(),
                ],
            );
            let _ = self.parse_body(&callee_text, &[TokenKind::End]);
            let _ = self.expect_end(&callee_text, callee.span);
            return Err(ParseError);
        }
        let span = callee.span.to(self.prev_span);
        Ok(StmtKind::Expr(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                args,
                style: CallStyle::Command,
            },
            span,
        }))
    }

    /// A time unit word (`ms`, `s`, `m`, `h`) at the current token.
    fn time_unit_here(&mut self) -> Option<TimeUnit> {
        match self.peek() {
            TokenKind::Ident(word) => TimeUnit::from_word(word),
            _ => None,
        }
    }

    /// The token after the current one ends a value (the unit word is the last word of a
    /// value: `jump 5 s`, not `print a s + 1`).
    fn unit_ends_value(&mut self) -> bool {
        let next = self.peek_second().clone();
        matches!(
            next,
            TokenKind::Newline
                | TokenKind::Semicolon
                | TokenKind::Comma
                | TokenKind::RParen
                | TokenKind::Then
                | TokenKind::Do
        ) || is_block_end(&next)
    }

    /// A value right after a callee inside an expression (`x = wait 2`, `if jump 5 then`):
    /// the call needs parentheses there. Reports it and returns true.
    fn report_missing_parens(&mut self, expr: &Expr) -> bool {
        if !is_callee_form(expr) || !self.at_command_arg(expr) {
            return false;
        }
        let arg = match self.peek() {
            TokenKind::Int(n) => n.to_string(),
            TokenKind::Float(f) => crate::value::format_float(*f),
            TokenKind::Str(text) => format!("{text:?}"),
            TokenKind::Ident(name) => name.clone(),
            _ => "...".to_owned(),
        };
        let callee = short_text(expr);
        let span = self.peek_span();
        let mut hints = self.callee_hints(&callee);
        if hints.is_empty() {
            hints.push(format!("{} {callee}({arg})", crate::docs::example_label()));
        }
        self.error_hints(
            span,
            t!(
                LangParseMissingParens,
                callee = callee.as_str(),
                arg = arg.as_str()
            ),
            hints,
        );
        true
    }

    fn check_target(&mut self, target: &Expr) -> PResult<()> {
        match target.kind {
            ExprKind::Name(_)
            | ExprKind::Field { .. }
            | ExprKind::Index { .. }
            | ExprKind::Global(_) => Ok(()),
            _ => Err(self.error(target.span, t!(LangParseCannotAssign))),
        }
    }

    // ---- expressions ------------------------------------------------------------------------

    fn parse_expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let result = self.parse_or();
        self.leave();
        result
    }

    fn parse_or(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_and()?;
        while self.eat(&TokenKind::Or) {
            let rhs = self.parse_and()?;
            lhs = logical(LogicalOp::Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_not()?;
        while self.eat(&TokenKind::And) {
            let rhs = self.parse_not()?;
            lhs = logical(LogicalOp::And, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> PResult<Expr> {
        if self.check(&TokenKind::Not) {
            let start = self.advance().span;
            let operand = self.recurse(Self::parse_not)?;
            let span = start.to(operand.span);
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                },
                span,
            });
        }
        self.parse_comparison()
    }

    /// Returns true if the current token starts a comparison operator.
    fn at_comparison(&mut self) -> bool {
        match self.peek() {
            TokenKind::EqEq
            | TokenKind::NotEq
            | TokenKind::Lt
            | TokenKind::Le
            | TokenKind::Gt
            | TokenKind::Ge
            | TokenKind::Is
            | TokenKind::In => true,
            TokenKind::Not => self.peek_second() == &TokenKind::In,
            _ => false,
        }
    }

    fn parse_comparison(&mut self) -> PResult<Expr> {
        let lhs = self.parse_binary(0)?;
        if !self.at_comparison() {
            return Ok(lhs);
        }
        self.parse_comparison_rest(lhs)
    }

    // The recursive productions are kept small and the rare parts out of line: every nested
    // `(` costs one set of these frames (`MAX_NESTING` levels must fit in a 1 MiB stack).
    #[inline(never)]
    fn parse_comparison_rest(&mut self, lhs: Expr) -> PResult<Expr> {
        let op_token = self.advance();
        let expr = match op_token.kind {
            TokenKind::Is => {
                let negated = self.eat(&TokenKind::Not);
                let ty = self.parse_type()?;
                let span = lhs.span.to(ty.span);
                Expr {
                    kind: ExprKind::Is {
                        value: Box::new(lhs),
                        ty,
                        negated,
                    },
                    span,
                }
            }
            TokenKind::In | TokenKind::Not => {
                let negated = op_token.kind == TokenKind::Not;
                if negated {
                    self.advance(); // `in`
                }
                let container = self.parse_binary(0)?;
                let span = lhs.span.to(container.span);
                Expr {
                    kind: ExprKind::In {
                        value: Box::new(lhs),
                        container: Box::new(container),
                        negated,
                    },
                    span,
                }
            }
            kind => {
                let op = match kind {
                    TokenKind::EqEq => BinaryOp::Eq,
                    TokenKind::NotEq => BinaryOp::Ne,
                    TokenKind::Lt => BinaryOp::Lt,
                    TokenKind::Le => BinaryOp::Le,
                    TokenKind::Gt => BinaryOp::Gt,
                    _ => BinaryOp::Ge,
                };
                let rhs = self.parse_binary(0)?;
                binary(op, lhs, rhs)
            }
        };
        if self.at_comparison() {
            return Err(self.error_here(t!(LangParseChainedComparison)));
        }
        Ok(expr)
    }

    /// The binary operator at the current token and its precedence level (0 binds weakest:
    /// `|`, `^`, `&`, shifts, additive, multiplicative).
    fn binary_operator(&mut self) -> Option<(u8, BinaryOp)> {
        Some(match self.peek() {
            TokenKind::Pipe => (0, BinaryOp::BitOr),
            TokenKind::Caret => (1, BinaryOp::BitXor),
            TokenKind::Amp => (2, BinaryOp::BitAnd),
            TokenKind::Shl => (3, BinaryOp::Shl),
            TokenKind::Shr => (3, BinaryOp::Shr),
            TokenKind::Plus => (4, BinaryOp::Add),
            TokenKind::Minus => (4, BinaryOp::Sub),
            TokenKind::Star => (5, BinaryOp::Mul),
            TokenKind::Slash => (5, BinaryOp::Div),
            TokenKind::SlashSlash => (5, BinaryOp::IDiv),
            TokenKind::Percent => (5, BinaryOp::Mod),
            _ => return None,
        })
    }

    /// Precedence climbing over the left-associative binary levels `|` ... `*`. One function
    /// instead of one per level keeps the stack use per nested `(`, `[` or call small
    /// (`MAX_NESTING` levels must fit in a 1 MiB thread stack).
    fn parse_binary(&mut self, min_level: u8) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        while let Some((level, op)) = self.binary_operator() {
            if level < min_level {
                break;
            }
            if op == BinaryOp::Sub && self.at_command_sign(&lhs) {
                // `jump -5` at the start of a statement: a call (`docs/m16.md` §1.2).
                break;
            }
            self.advance();
            let rhs = self.parse_binary(level + 1)?;
            lhs = binary(op, lhs, rhs);
        }
        Ok(lhs)
    }

    /// `lhs` is the callee at the head of a statement and the current `-` is written like a
    /// sign (`jump -5`).
    fn at_command_sign(&mut self, lhs: &Expr) -> bool {
        let Some(head) = self.command_head else {
            return false;
        };
        lhs.span.line == head.line
            && lhs.span.col == head.col
            && is_callee_form(lhs)
            && self.at_sign(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        let op = match self.peek() {
            TokenKind::Minus => UnaryOp::Neg,
            TokenKind::Tilde => UnaryOp::BitNot,
            _ => return self.parse_power(),
        };
        let start = self.advance().span;
        // `-9223372036854775808` is the one literal that only fits when negated.
        if op == UnaryOp::Neg
            && self.peek() == &TokenKind::Int(1u64 << 63)
            && !matches!(
                self.peek_second(),
                TokenKind::StarStar | TokenKind::LParen | TokenKind::LBracket | TokenKind::Dot
            )
        {
            let end = self.advance().span;
            return Ok(Expr {
                kind: ExprKind::Int(i64::MIN),
                span: start.to(end),
            });
        }
        let operand = self.recurse(Self::parse_unary)?;
        let span = start.to(operand.span);
        Ok(Expr {
            kind: ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
            span,
        })
    }

    fn parse_power(&mut self) -> PResult<Expr> {
        let base = self.parse_postfix()?;
        if self.eat(&TokenKind::StarStar) {
            // Right-associative, and the exponent may carry a sign: `2 ** -1`.
            let exponent = self.recurse(Self::parse_unary)?;
            return Ok(binary(BinaryOp::Pow, base, exponent));
        }
        Ok(base)
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                TokenKind::LParen => {
                    self.advance();
                    let args =
                        self.parse_comma_list(&TokenKind::RParen, || t!(LangCtxCloseArguments))?;
                    let span = expr.span.to(self.prev_span);
                    expr = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                            style: CallStyle::Parens,
                        },
                        span,
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.with_newline_mode(true, |p| {
                        let index = p.parse_expr()?;
                        p.expect(&TokenKind::RBracket, || t!(LangCtxCloseIndex))?;
                        Ok(index)
                    })?;
                    let span = expr.span.to(self.prev_span);
                    expr = Expr {
                        kind: ExprKind::Index {
                            object: Box::new(expr),
                            index: Box::new(index),
                        },
                        span,
                    };
                }
                TokenKind::Dot => {
                    self.advance();
                    let name = self.expect_member_name(|| t!(LangCtxAfter, word = "."))?;
                    let span = expr.span.to(name.span);
                    expr = Expr {
                        kind: ExprKind::Field {
                            object: Box::new(expr),
                            name,
                        },
                        span,
                    };
                }
                _ => return Ok(expr),
            }
        }
    }

    /// Parses `a, b, c` up to `close` (consumed); newlines are ignored, a trailing comma is
    /// allowed.
    fn parse_comma_list(
        &mut self,
        close: &TokenKind,
        what: impl FnOnce() -> String,
    ) -> PResult<Vec<Expr>> {
        self.with_newline_mode(true, |p| {
            let mut items = Vec::new();
            while !p.check(close) {
                items.push(p.parse_expr()?);
                if p.time_unit_here().is_some() && p.unit_ends_value() {
                    // `wait(500 ms)`: units work only without parentheses.
                    let span = p.peek_span();
                    return Err(p.error_hints(
                        span,
                        t!(LangParseUnitOnlyWait),
                        vec![format!("{} wait 500 ms", crate::docs::example_label())],
                    ));
                }
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(close, what)?;
            Ok(items)
        })
    }

    #[inline(never)]
    fn parse_primary(&mut self) -> PResult<Expr> {
        let token = self.advance();
        let span = token.span;
        let kind = match token.kind {
            TokenKind::Nil => ExprKind::Nil,
            TokenKind::True => ExprKind::Bool(true),
            TokenKind::False => ExprKind::Bool(false),
            TokenKind::Int(n) => match i64::try_from(n) {
                Ok(n) => ExprKind::Int(n),
                Err(_) => return Err(self.int_literal_too_large(span)),
            },
            TokenKind::Float(f) => ExprKind::Float(f),
            TokenKind::Str(s) => ExprKind::Str(s),
            TokenKind::FString(pieces) => ExprKind::FString(self.parse_fstring(pieces)?),
            TokenKind::Ident(name) => match self.aliases.iter().find(|(alias, _)| *alias == name) {
                Some((_, target)) => ExprKind::Name(target.clone()),
                None => ExprKind::Name(name),
            },
            TokenKind::SelfKw => ExprKind::SelfRef,
            TokenKind::Super => return self.parse_super(span),
            TokenKind::Global => return self.parse_global_ref(span),
            TokenKind::LParen => return self.parse_paren(span),
            TokenKind::LBracket => {
                let items = self.parse_comma_list(&TokenKind::RBracket, || t!(LangCtxCloseList))?;
                ExprKind::List(items)
            }
            TokenKind::LBrace => ExprKind::Map(self.parse_map_entries()?),
            TokenKind::Func => {
                let func = self.parse_function_rest(span)?;
                ExprKind::Func(Box::new(func))
            }
            other => return Err(self.unexpected_in_expression(other, span)),
        };
        Ok(Expr {
            kind,
            span: span.to(self.prev_span),
        })
    }

    #[inline(never)]
    fn parse_super(&mut self, span: Span) -> PResult<Expr> {
        self.expect(&TokenKind::Dot, || t!(LangCtxSuper))?;
        let name = self.expect_member_name(|| t!(LangCtxAfter, word = "super."))?;
        let span = span.to(name.span);
        Ok(Expr {
            kind: ExprKind::Super(name),
            span,
        })
    }

    /// `global.name` (engine-api.md §15.4).
    #[inline(never)]
    fn parse_global_ref(&mut self, span: Span) -> PResult<Expr> {
        self.expect(&TokenKind::Dot, || t!(LangCtxGlobal))?;
        let name = self.expect_ident(|| t!(LangCtxAfter, word = "global."))?;
        let span = span.to(name.span);
        Ok(Expr {
            kind: ExprKind::Global(name),
            span,
        })
    }

    fn parse_paren(&mut self, span: Span) -> PResult<Expr> {
        let mut inner = self.with_newline_mode(true, |p| {
            let inner = p.parse_expr()?;
            p.expect(&TokenKind::RParen, || t!(LangCtxCloseParen))?;
            Ok(inner)
        })?;
        Ok(Expr {
            kind: std::mem::replace(&mut inner.kind, ExprKind::Nil),
            span: span.to(self.prev_span),
        })
    }

    #[inline(never)]
    fn int_literal_too_large(&mut self, span: Span) -> ParseError {
        self.error(span, t!(LangLexIntTooLarge))
    }

    #[inline(never)]
    fn unexpected_in_expression(&mut self, found: TokenKind, span: Span) -> ParseError {
        // Do not swallow tokens that end the statement or the block.
        if matches!(found, TokenKind::Newline | TokenKind::Semicolon) || is_block_end(&found) {
            self.pos -= usize::from(found != TokenKind::Eof);
        }
        let text = Self::found_text(&found, span);
        self.error(span, t!(LangParseExpectedExpr, found = text))
    }

    fn parse_map_entries(&mut self) -> PResult<Vec<MapEntry>> {
        self.with_newline_mode(true, |p| {
            let mut entries = Vec::new();
            while !p.check(&TokenKind::RBrace) {
                let key_token = p.advance();
                let span = key_token.span;
                let key = match key_token.kind {
                    TokenKind::Ident(name) => MapKey::Str(name, span),
                    TokenKind::Str(s) => MapKey::Str(s, span),
                    TokenKind::Int(n) => match i64::try_from(n) {
                        Ok(n) => MapKey::Expr(Expr {
                            kind: ExprKind::Int(n),
                            span,
                        }),
                        Err(_) => {
                            return Err(p.error(span, t!(LangParseIntTooLarge)));
                        }
                    },
                    TokenKind::Float(f) => MapKey::Expr(Expr {
                        kind: ExprKind::Float(f),
                        span,
                    }),
                    TokenKind::True | TokenKind::False => MapKey::Expr(Expr {
                        kind: ExprKind::Bool(key_token.kind == TokenKind::True),
                        span,
                    }),
                    TokenKind::LBracket => {
                        let key = p.parse_expr()?;
                        p.expect(&TokenKind::RBracket, || t!(LangCtxCloseKey))?;
                        MapKey::Expr(key)
                    }
                    other => {
                        let found = Self::found_text(&other, span);
                        return Err(p.error(span, t!(LangParseExpectedMapKey, found = found)));
                    }
                };
                p.expect(&TokenKind::Colon, || t!(LangCtxMapKey))?;
                let value = p.parse_expr()?;
                entries.push(MapEntry { key, value });
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(&TokenKind::RBrace, || t!(LangCtxCloseMap))?;
            Ok(entries)
        })
    }

    #[inline(never)]
    fn parse_fstring(&mut self, pieces: Vec<FStringPiece>) -> PResult<Vec<FStringPart>> {
        let mut parts = Vec::new();
        let mut failed = false;
        for piece in pieces {
            match piece {
                FStringPiece::Text(t) => parts.push(FStringPart::Text(t)),
                FStringPiece::Expr { tokens, .. } => {
                    let mut sub = Parser::new(self.source, tokens);
                    sub.docs = self.docs;
                    sub.depth = self.depth;
                    sub.newline_modes.push(true);
                    let result = sub.parse_expr();
                    if result.is_ok() && !sub.check(&TokenKind::Eof) {
                        let found = sub.peek().clone();
                        sub.error_here(t!(LangParseFstringUnexpected, found = found.to_string()));
                    }
                    let ok = sub.diagnostics.is_empty();
                    self.aborted |= sub.aborted;
                    self.diagnostics.append(&mut sub.diagnostics);
                    match result {
                        Ok(expr) if ok => parts.push(FStringPart::Expr(expr)),
                        _ => failed = true,
                    }
                }
            }
        }
        if failed {
            return Err(ParseError);
        }
        Ok(parts)
    }
}

/// What a `.smooth` assignment target stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SmoothBase {
    /// `obj.p.smooth`: a smooth change of `obj.p`.
    Property,
    /// `camera.smooth`, `self.smooth`: a normal property named `smooth`.
    Name,
    /// `a[0].smooth`, `f().smooth`: an error.
    Other,
}

fn smooth_base(target: &Expr) -> Option<SmoothBase> {
    let ExprKind::Field { object, name } = &target.kind else {
        return None;
    };
    if name.name != "smooth" {
        return None;
    }
    Some(match object.kind {
        ExprKind::Field { .. } => SmoothBase::Property,
        ExprKind::Name(_) | ExprKind::SelfRef | ExprKind::Global(_) => SmoothBase::Name,
        _ => SmoothBase::Other,
    })
}

/// The member a class-body assignment target sets: `self.p` (a self line), `a.b` or
/// `self.a.b` (a part line, the name joined with dots: `texture.flipX`). `None` for any
/// other target (then the line is an error).
fn class_line_target(target: &Expr) -> Option<(Ident, FieldForm)> {
    let mut parts: Vec<&Ident> = Vec::new();
    let mut head: Option<&str> = None;
    let mut e = target;
    loop {
        match &e.kind {
            ExprKind::Field { object, name } => {
                parts.push(name);
                e = object;
            }
            ExprKind::SelfRef => break,
            ExprKind::Name(n) if !parts.is_empty() => {
                head = Some(n);
                break;
            }
            _ => return None,
        }
    }
    parts.reverse();
    match (head, parts.as_slice()) {
        // `self.p = v`: the member's own name and span.
        (None, [one]) => Some(((*one).clone(), FieldForm::SelfAssign)),
        (None, [first, ..]) => {
            let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
            Some((
                Ident {
                    name: names.join("."),
                    span: first.span.to(target.span),
                },
                FieldForm::SelfAssign,
            ))
        }
        (Some(head), [_, ..]) => {
            let mut names = vec![head];
            names.extend(parts.iter().map(|p| p.name.as_str()));
            Some((
                Ident {
                    name: names.join("."),
                    span: target.span,
                },
                FieldForm::Assign,
            ))
        }
        _ => None,
    }
}

/// The forms that may be called without parentheses (murkapl.md §6.2): a name, `a.b`,
/// `super.x`, `global.x`.
fn is_callee_form(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Name(_) | ExprKind::Field { .. } | ExprKind::Super(_) | ExprKind::Global(_)
    )
}

/// The last expression of a statement, where a value written after it on the same line
/// means a call that needs parentheses (`x = wait 2`).
fn trailing_expr(kind: &StmtKind) -> Option<&Expr> {
    match kind {
        StmtKind::Assign { values, .. } => values.last(),
        StmtKind::CompoundAssign { value, .. } => Some(value),
        StmtKind::Var {
            value: Some(value), ..
        }
        | StmtKind::Const { value, .. }
        | StmtKind::Global {
            value: Some(value), ..
        }
        | StmtKind::Return(Some(value))
        | StmtKind::Throw(value) => Some(match &value.kind {
            ExprKind::List(items) => items.last()?,
            _ => value,
        }),
        _ => None,
    }
}

/// `value unit` in seconds: a number literal is converted here (`500 ms` → `0.5`), any
/// other value becomes a call of the hidden native [`crate::compiler::WAIT_UNIT_NATIVE`]
/// (`<wait unit>(value, "ms")`), which checks that it is a number, so `wait nil ms` is a
/// `wait` error and not "cannot apply '/' to nil".
fn with_time_unit(value: Expr, unit: TimeUnit, unit_span: Span) -> Expr {
    let span = value.span.to(unit_span);
    let number = match value.kind {
        ExprKind::Int(n) => Some(n as f64),
        ExprKind::Float(f) => Some(f),
        _ => None,
    };
    if unit == TimeUnit::S {
        let mut value = value;
        value.span = span;
        return value;
    }
    if let Some(n) = number {
        return Expr {
            kind: ExprKind::Float(unit.to_seconds(n)),
            span,
        };
    }
    let callee = Expr {
        kind: ExprKind::Name(crate::compiler::WAIT_UNIT_NATIVE.to_owned()),
        span: unit_span,
    };
    let unit = Expr {
        kind: ExprKind::Str(unit.word().to_owned()),
        span: unit_span,
    };
    Expr {
        kind: ExprKind::Call {
            callee: Box::new(callee),
            args: vec![value, unit],
            style: CallStyle::Parens,
        },
        span,
    }
}

/// `a, b, c` as one list expression.
fn pack(items: Vec<Expr>) -> Expr {
    let span = match (items.first(), items.last()) {
        (Some(first), Some(last)) => first.span.to(last.span),
        _ => Span::default(),
    };
    Expr {
        kind: ExprKind::List(items),
        span,
    }
}

fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    let span = lhs.span.to(rhs.span);
    Expr {
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

fn logical(op: LogicalOp, lhs: Expr, rhs: Expr) -> Expr {
    let span = lhs.span.to(rhs.span);
    Expr {
        kind: ExprKind::Logical {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

/// The example under a "no matching 'end'" error.
fn end_example(opener: &str) -> Vec<String> {
    let lines: &[&str] = match opener {
        "if" => &["if score > 10 then", "    print(\"win\")", "end"],
        "while" => &["while lives > 0 do", "    wait(1)", "end"],
        "for" => &["for i in range(3) do", "    print(i)", "end"],
        "func" => &["func jump()", "    y += 100", "end"],
        "class" => &["class Player", "    var speed = 200", "end"],
        "every" => &["every 1 s do", "    timer += 1", "end"],
        "try" => &[
            "try",
            "    risky()",
            "catch e",
            "    print(e.message)",
            "end",
        ],
        _ => {
            return vec![format!("note: {}", t!(LangParseEndNote, opener = opener))];
        }
    };
    let mut out = vec!["example:".to_owned()];
    out.extend(lines.iter().map(|l| format!("  {l}")));
    out
}

/// A header description in the process language: `what` is one of the English identifiers
/// below, which [`block_of`] and [`header_example`] also match on.
fn header_phrase(what: &str) -> String {
    if what.contains("while") {
        t!(LangHeaderWhile)
    } else if what.contains("elif") {
        t!(LangHeaderElif)
    } else if what.contains("for") {
        t!(LangHeaderFor)
    } else {
        t!(LangHeaderIf)
    }
}

/// The block keyword of a header description (`the 'while' condition` → `while`).
fn block_of(what: &str) -> &'static str {
    if what.contains("while") {
        "while"
    } else if what.contains("for") {
        "for"
    } else {
        "if"
    }
}

/// A correct header for "expected 'then' after the 'if' condition".
fn header_example(what: &str, compare: bool) -> &'static str {
    match (what, compare) {
        (w, true) if w.contains("while") => "while lives == 0 do",
        (_, true) => "if lives == 0 then",
        (w, false) if w.contains("while") => "while lives > 0 do",
        (w, false) if w.contains("for") => "for i in range(10) do",
        (w, false) if w.contains("elif") => "elif score > 5 then",
        _ => "if score > 10 then",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump_ok(text: &str) -> String {
        match parse(SourceId(0), text) {
            Ok(module) => dump(&module),
            Err(d) => panic!("unexpected errors: {d:?}"),
        }
    }

    fn errors(text: &str) -> Vec<(u32, String)> {
        match parse(SourceId(0), text) {
            Ok(m) => panic!("expected errors, got {}", dump(&m)),
            Err(d) => d.into_iter().map(|d| (d.loc.line, d.message)).collect(),
        }
    }

    #[test]
    fn precedence_and_associativity() {
        assert_eq!(dump_ok("x = 1 + 2 * 3"), "(= (x) ((+ 1 (* 2 3))))\n");
        assert_eq!(dump_ok("x = -2 ** 2"), "(= (x) ((- (** 2 2))))\n");
        assert_eq!(dump_ok("x = 2 ** 3 ** 2"), "(= (x) ((** 2 (** 3 2))))\n");
        assert_eq!(dump_ok("x = 2 ** -1"), "(= (x) ((** 2 (- 1))))\n");
        assert_eq!(dump_ok("x = 10 - 3 - 2"), "(= (x) ((- (- 10 3) 2)))\n");
        assert_eq!(
            dump_ok("x = not a == b and c or d"),
            "(= (x) ((or (and (not (== a b)) c) d)))\n"
        );
        assert_eq!(
            dump_ok("x = 1 | 2 ^ 3 & 4 << 5 + 6"),
            "(= (x) ((| 1 (^ 2 (& 3 (<< 4 (+ 5 6)))))))\n"
        );
        assert_eq!(dump_ok("x = (1 + 2) * 3"), "(= (x) ((* (+ 1 2) 3)))\n");
        assert_eq!(
            dump_ok("x = ~-a // b % c"),
            "(= (x) ((% (// (~ (- a)) b) c)))\n"
        );
        assert_eq!(
            dump_ok("x = -9223372036854775808"),
            "(= (x) (-9223372036854775808))\n"
        );
    }

    #[test]
    fn postfix_and_literals() {
        assert_eq!(
            dump_ok("f(a, b.c[1], \"s\", 1.5, nil, true)(2)"),
            "(call (call f a ([] (. b c) 1) \"s\" 1.5 nil true) 2)\n"
        );
        assert_eq!(
            dump_ok("x = [1, 2,]\ny = {a: 1, \"b c\": 2, [k]: 3, 4: 5}"),
            "(= (x) ([1 2]))\n(= (y) ({\"a\":1 \"b c\":2 [k]:3 [4]:5}))\n"
        );
        assert_eq!(
            dump_ok("x = f\"hp {self.hp + 1}!\""),
            "(= (x) ((f \"hp \" (+ (. self hp) 1) \"!\")))\n"
        );
        assert_eq!(
            dump_ok("x = a is not enemy.Enemy or b in c or d not in e"),
            "(= (x) ((or (or (is-not a enemy.Enemy) (in b c)) (not-in d e))))\n"
        );
        assert_eq!(dump_ok("super.hit(1)"), "(call super.hit 1)\n");
    }

    #[test]
    fn statements() {
        let text = "\
var speed: float = 200
var hp: int
const MAX = 10
a, b = b, a
self.hp -= 10
func add(a, b = 1)
    return a + b
end
if x then y() elif z then w() else v() end
while true do break; continue end
for i, v in xs do print(v) end
try
    f()
catch err
    g()
finally
    h()
end
throw \"bad\"
return
";
        let expected = "\
(var speed: float 200)
(var hp: int)
(const MAX 10)
(= (a b) (b a))
(-= (. self hp) 10)
func add(a b=1)
  (return (+ a b))
if x
  (call y)
elif z
  (call w)
else
  (call v)
while true
  (break)
  (continue)
for i, v in xs
  (call print v)
try
  (call f)
catch err
  (call g)
finally
  (call h)
(throw \"bad\")
(return)
";
        assert_eq!(dump_ok(text), expected);
    }

    #[test]
    fn classes_and_imports() {
        let text = "\
import \"enemy\"
import \"ai/path\" as path
from \"utils\" import clamp as c, lerp
class Player extends enemy.Base
    var speed: float = 200
    hp = 100
    const MAX = 3
    func hit(n: int)
        self.hp -= n
    end
end
";
        let expected = "\
(import \"enemy\")
(import \"ai/path\" as path)
(from \"utils\" import clamp as c lerp)
class Player extends enemy.Base
  (field speed: float 200)
  (field hp 100)
  (const MAX 3)
  method hit(n: int)
    (-= (. self hp) n)
";
        assert_eq!(dump_ok(text), expected);
    }

    #[test]
    fn newlines_inside_brackets_and_function_literals() {
        assert_eq!(
            dump_ok("x = f(\n  1,\n  2\n)\ny = (a\n + b)"),
            "(= (x) ((call f 1 2)))\n(= (y) ((+ a b)))\n"
        );
        // Statements inside a function literal that is an argument still need separators.
        assert_eq!(
            dump_ok("call(func(x)\n  print(x)\n  print(1)\nend)"),
            "(call call (func(x) 2 stmts))\n"
        );
        assert_eq!(dump_ok("if dead then return end"), "if dead\n  (return)\n");
        // `return` value must start on the same line.
        assert_eq!(
            dump_ok("func f()\n return\n g()\nend"),
            "func f()\n  (return)\n  (call g)\n"
        );
    }

    #[test]
    fn spans_cover_expressions() {
        let module = parse(SourceId(0), "x = foo(1) + 2").unwrap();
        let StmtKind::Assign { values, .. } = &module.body[0].kind else {
            panic!()
        };
        assert_eq!(values[0].span, Span::new(1, 5, 1, 15));
        assert_eq!(module.body[0].span, Span::new(1, 1, 1, 15));
    }

    #[test]
    fn reports_chained_comparison() {
        assert_eq!(
            errors("x = a < b < c"),
            vec![(
                1,
                "comparisons cannot be chained (write 'a < b and b < c' instead of 'a < b < c')"
                    .to_owned()
            )]
        );
    }

    #[test]
    fn reports_bad_statements() {
        assert_eq!(
            errors("x == 1"),
            vec![(
                1,
                "this comparison does nothing (did you mean '=' instead of '=='?)".to_owned()
            )]
        );
        assert_eq!(
            errors("1 + 2"),
            vec![(
                1,
                "this expression does nothing: only a call can be used as a statement".to_owned()
            )]
        );
        assert_eq!(
            errors("f() = 1"),
            vec![(
                1,
                "cannot assign to this (only to a name, a field or an index)".to_owned()
            )]
        );
        assert_eq!(
            errors("a, b = 1"),
            vec![(1, "assignment has 2 target(s) but 1 value(s)".to_owned())]
        );
        assert_eq!(
            errors("x = 1 y = 2"),
            vec![(
                1,
                "expected a new line or ';' after the statement, found name 'y'".to_owned()
            )]
        );
        assert_eq!(
            errors("const X"),
            vec![(1, "a constant needs a value: const X = ...".to_owned())]
        );
        assert_eq!(
            errors("x = 9223372036854775808"),
            vec![(
                1,
                "integer literal is too large (the maximum is 9223372036854775807)".to_owned()
            )]
        );
    }

    #[test]
    fn recovers_and_reports_several_errors() {
        let text = "\
x = (1 +
y = 2
if a === b then
    print(1)
end
while x do
    z = )
end
print(3
";
        let errs = errors(text);
        let lines: Vec<u32> = errs.iter().map(|e| e.0).collect();
        assert!(lines.contains(&3), "{errs:?}");
        assert!(lines.contains(&7), "{errs:?}");
        assert!(errs.len() >= 3, "{errs:?}");
        // No cascade: `end` on line 5 and 8 close their blocks.
        assert!(
            !errs.iter().any(|e| e.1.contains("nothing to close")),
            "{errs:?}"
        );
    }

    #[test]
    fn missing_end_and_keywords() {
        assert_eq!(
            errors("if x then\n  y()\n"),
            vec![(
                1,
                "this 'if' has no matching 'end' (found end of file instead)".to_owned()
            )]
        );
        assert_eq!(
            errors("while x\n  y()\nend"),
            vec![(
                1,
                "expected 'do' after the 'while' condition, found end of line".to_owned()
            )]
        );
        // Both forms: `else if` read as `elif` (one `end`), or nested (two `end`s).
        assert_eq!(
            errors("if x then\nelse if y then\nend\nend"),
            vec![(2, "use 'elif' instead of 'else if'".to_owned())]
        );
        assert_eq!(
            errors("if x then\n  a()\nelse if y then\n  b()\nelse\n  c()\nend\nz()"),
            vec![(3, "use 'elif' instead of 'else if'".to_owned())]
        );
        assert_eq!(
            errors("end"),
            vec![(1, "unexpected 'end' (nothing to close here)".to_owned())]
        );
        assert_eq!(
            errors("func f()\n  class A end\nend"),
            vec![(
                2,
                "'class' is only allowed at the top level of a file".to_owned()
            )]
        );
        assert_eq!(
            errors("try\n f()\nend"),
            vec![(1, "'try' needs a 'catch' or a 'finally' block".to_owned())]
        );
    }

    #[test]
    fn habits_of_other_languages_parse_the_murka_way() {
        // One error each, and the rest of the file parses (no follow-up errors).
        for (text, line, message) in [
            (
                "fn f()\n  a()\nend\nf()",
                1,
                "MurkaPL declares functions with 'func'",
            ),
            (
                "def f(x)\n  a()\nend",
                1,
                "MurkaPL declares functions with 'func'",
            ),
            ("local function f()\nend", 1, "not 'local function'"),
            (
                "let x = 5\nx += 1",
                1,
                "MurkaPL declares variables with 'var', not 'let'",
            ),
            ("int x = 5", 1, "write var name: int = value"),
            ("string s = \"a\"", 1, "write var name: string = value"),
            ("class P(Q)\nend", 1, "class P extends Q"),
            ("class P : Q\nend", 1, "class P extends Q"),
            ("class P < Q\nend", 1, "class P extends Q"),
            (
                "if a then\nelseif b then\nend",
                2,
                "use 'elif' instead of 'elseif'",
            ),
            ("if a:\n  b()\nend", 1, "use 'then' instead of ':'"),
            ("while a:\n  b()\nend", 1, "use 'do' instead of ':'"),
            (
                "for i in range(3):\n  b()\nend",
                1,
                "use 'do' instead of ':'",
            ),
            ("if a then\nelse:\n  b()\nend", 2, "no ':' after 'else'"),
        ] {
            let errs = errors(text);
            assert_eq!(errs.len(), 1, "{text:?}: {errs:?}");
            assert_eq!(errs[0].0, line, "{text:?}: {errs:?}");
            assert!(errs[0].1.contains(message), "{text:?}: {errs:?}");
        }
        // In a class body too.
        let errs = errors("class P\n  let speed = 5\n  def jump()\n  end\nend");
        assert_eq!(errs.len(), 2, "{errs:?}");
        // `x` named like a habit word is still a normal name.
        dump_ok("let = 1\nint(\"5\")\ndef = let + 1");
    }

    #[test]
    fn block_structure_errors_come_after_their_likely_cause() {
        let errs = errors("if a == 1:\n  b()\n");
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(
            errs[0].1.starts_with("use 'then' instead of ':'"),
            "{errs:?}"
        );
        assert!(errs[1].1.contains("no matching 'end'"), "{errs:?}");
        let errs = errors("def f():\n  b()\n");
        assert!(errs[0].1.contains("'func'"), "{errs:?}");
        // After an unterminated string only the lexer's error is left.
        assert_eq!(
            errors("if x then\n  print(\"abc)\nend\n"),
            vec![(
                2,
                "unterminated string (use \"\"\" for strings that span lines)".to_owned()
            )]
        );
        // A stray `else` after the `end` says where it belongs.
        let d = parse(SourceId(0), "if a then b() end\nelse if c then end\n").unwrap_err();
        assert!(
            d[0].hints
                .iter()
                .any(|h| h.contains("use 'elif' instead of 'else if'")),
            "{d:?}"
        );
    }

    #[test]
    fn lexer_and_parser_errors_are_merged() {
        let errs = errors("x = 1 $\ny = \"abc");
        assert_eq!(errs[0], (1, "unexpected character '$'".to_owned()));
        assert!(errs.iter().any(|e| e.1.starts_with("unterminated string")));
    }

    #[test]
    fn engine_api_forms() {
        // Keywords as member names (L9) and `global.x`.
        assert_eq!(
            dump_ok("create.class.Player(\"P\", 1)\nx = find.class(\"E\")\nglobal.score += 1"),
            "(call (. (. create class) Player) \"P\" 1)\n(= (x) ((call (. find class) \"E\")))\n\
             (+= global.score 1)\n"
        );
        assert_eq!(dump_ok("super.end"), "(call! super.end)\n");
        // Statement-level calls (L12): a member access or a name alone is a call.
        assert_eq!(
            dump_ok("Music.pause\nrestart\nPlayer.animation.stop\ncamera.reset()"),
            "(call! (. Music pause))\n(call! restart)\n(call! (. (. Player animation) stop))\n\
             (call (. camera reset))\n"
        );
        // Elsewhere the method is a value.
        assert_eq!(dump_ok("f = Music.pause"), "(= (f) ((. Music pause)))\n");
        // One target, several values (L6): kept apart in assignments, packed in declarations.
        assert_eq!(
            dump_ok("obj.size = 100, 500\nvar s = 1, 2\nconst K = 3, 4"),
            "(= ((. obj size)) (100 500))\n(var s [1 2])\n(const K [3 4])\n"
        );
        // Smooth changes (L7).
        assert_eq!(
            dump_ok("InLeft.scale.smooth = 0.2, 1\nPlayer.size.smooth = 200, 100, 0.5"),
            "(smooth InLeft scale (0.2 1))\n(smooth Player size (200 100 0.5))\n"
        );
        assert_eq!(
            dump_ok("a.b.c.smooth = 1, 2\ncamera.smooth = 0.2\nself.smooth = 1"),
            "(smooth (. a b) c (1 2))\n(= ((. camera smooth)) (0.2))\n(= ((. self smooth)) (1))\n"
        );
        // Globals (L10) and `static` as a name (L11).
        assert_eq!(
            dump_ok("global score = 0\nglobal const MAX = 1\nglobal lives: int\nstatic = 1"),
            "(global score 0)\n(global const MAX 1)\n(global lives: int)\n(= (static) (1))\n"
        );
        // Event handlers (L8).
        let text = "\
func pressed(\"Play\")
    go()
end
func collision.class(\"A\", \"B\") end
class P
    func pressed() end
    func hold(\"Left\") end
end
";
        let expected = "\
handler pressed(\"Play\")
  (call go)
handler collision.class(\"A\" \"B\")
class P
  method pressed()
  handler hold(\"Left\")
";
        assert_eq!(dump_ok(text), expected);
    }

    #[test]
    fn engine_api_form_errors() {
        // `wait 2 then ... end`: one error, and the block's `end` closes it.
        assert_eq!(
            errors("wait 2 then\n  print(1)\nend\nx = 1"),
            vec![(
                1,
                "wait 2 then: a call does not start a block; write the lines that come after \
                 it below it"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("a += 1, 2"),
            vec![(
                1,
                "'+=' takes exactly one value (to add a list, write [a, b])".to_owned()
            )]
        );
        assert_eq!(
            errors("a, b = 1, 2, 3"),
            vec![(1, "assignment has 2 target(s) but 3 value(s)".to_owned())]
        );
        assert_eq!(
            errors("x.p.smooth = 1"),
            vec![(
                1,
                "a smooth change needs the new value and the time in seconds: \
                 object.property.smooth = value, seconds"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("xs[0].smooth = 1, 2"),
            vec![(1, "smooth works on object properties only".to_owned())]
        );
        assert_eq!(
            errors("x.p.smooth, y = 1, 2"),
            vec![(
                1,
                "a smooth change must be the only target of the assignment".to_owned()
            )]
        );
        assert_eq!(
            errors("x.p.smooth += 1"),
            vec![(
                1,
                "a smooth change is written with '=': object.property.smooth = value, seconds"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("func f()\n  func pressed(\"A\") end\nend"),
            vec![(
                2,
                "event handlers are only allowed at the top level of a file or in a class"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("func pressed(\"A\", b) end"),
            vec![(
                1,
                "an event handler takes names in quotes: func pressed(\"Name\"), found name 'b'"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("func collision.other(\"A\") end"),
            vec![(
                1,
                "expected 'class' after 'collision.' (write func collision.class(\"Name\"))"
                    .to_owned()
            )]
        );
        assert_eq!(
            errors("if x then\n  global y = 1\nend"),
            vec![(
                2,
                "'global' is only allowed at the top level of a file".to_owned()
            )]
        );
        assert_eq!(
            errors("global const K"),
            vec![(
                1,
                "a global constant needs a value: global const K = ...".to_owned()
            )]
        );
        assert_eq!(
            errors("x = global"),
            vec![(
                1,
                "expected '.' after 'global' (write global.name), found end of file".to_owned()
            )]
        );
    }

    #[test]
    fn fstring_expression_errors() {
        assert_eq!(
            errors("x = f\"{a b}\""),
            vec![(1, "unexpected name 'b' in f-string expression".to_owned())]
        );
        assert_eq!(
            errors("x = f\"{load.data(\"best\" 0)}\""),
            vec![(
                1,
                "expected ')' to close the arguments, found integer".to_owned()
            )]
        );
    }

    #[test]
    fn fstring_braces_with_quoted_strings() {
        // Same quote inside the braces, and that quote escaped.
        let plain = dump_ok("x = f\"Record: {load.data(\"best\", 0)}\"");
        assert_eq!(plain, dump_ok(r#"x = f"Record: {load.data(\"best\", 0)}""#));
        assert!(
            plain.contains("\"Record: \"") && plain.contains("\"best\""),
            "{plain}"
        );
        // Maps and nested f-strings inside the braces.
        assert_eq!(
            dump_ok(r#"x = f"{ {"a": f"{1}"}["a"] }""#),
            dump_ok(r#"x = f"{ {\"a\": f"{1}"}[\"a\"] }""#)
        );
    }
}
