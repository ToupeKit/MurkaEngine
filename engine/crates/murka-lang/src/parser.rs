//! Parser: tokens to [`ast::Module`](crate::ast::Module) (`docs/murkapl.md` §15).
//!
//! Recursive descent with precedence climbing for expressions (§6.1). On an error the parser
//! records a diagnostic and resynchronizes at the next statement boundary, so one run reports
//! many errors (up to [`MAX_ERRORS`], then it stops).
//!
//! Newlines inside `( )`, `[ ]` and `{ }` are ignored (§2.6). This is done here, not in the
//! lexer, with a stack of modes: brackets push "skip newlines", and a block (for example the
//! body of a function literal passed as an argument) pushes "newlines matter" again.

use crate::ast::*;
use crate::diagnostic::{Diagnostic, MAX_ERRORS, limit_errors};
use crate::lexer::tokenize_checked;
use crate::source::{SourceId, Span};
use crate::token::{FStringPiece, Token, TokenKind, keyword_text};

/// Parses a whole source file. Returns all lexer and parser errors, sorted by position.
pub fn parse(source: SourceId, text: &str) -> Result<Module, Vec<Diagnostic>> {
    let (tokens, mut diagnostics, lexer_aborted) = tokenize_checked(source, text);
    let mut parser = Parser::new(source, tokens);
    parser.aborted = lexer_aborted;
    let body = parser.parse_module_body();
    diagnostics.append(&mut parser.diagnostics);
    if diagnostics.is_empty() {
        Ok(Module { source, body })
    } else {
        limit_errors(&mut diagnostics);
        Err(diagnostics)
    }
}

/// Marker: the error was already recorded as a diagnostic.
struct ParseError;

type PResult<T> = Result<T, ParseError>;

struct Parser {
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

impl Parser {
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
        }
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
        if self.diagnostics.len() <= MAX_ERRORS && !self.aborted {
            self.diagnostics
                .push(Diagnostic::error(self.source, span, message));
        }
        ParseError
    }

    fn too_many_errors(&self) -> bool {
        self.aborted || self.diagnostics.len() > MAX_ERRORS
    }

    /// Enters a recursive production. Past [`MAX_NESTING`] it reports one error and aborts
    /// the whole parse (the unwinding levels add no follow-up errors).
    fn enter(&mut self) -> PResult<()> {
        if self.depth >= MAX_NESTING {
            let error = self.error_here(format!(
                "expression or block is nested too deeply (limit {MAX_NESTING})"
            ));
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

    fn error_here(&mut self, message: impl Into<String>) -> ParseError {
        let span = self.peek_span();
        self.error(span, message)
    }

    fn expect(&mut self, kind: &TokenKind, context: &str) -> PResult<Span> {
        if self.check(kind) {
            Ok(self.advance().span)
        } else {
            let found = self.peek().clone();
            let message = format!("expected {kind} {context}, found {found}");
            Err(self.error_here(message))
        }
    }

    fn expect_ident(&mut self, context: &str) -> PResult<Ident> {
        if let TokenKind::Ident(name) = self.peek() {
            let name = name.clone();
            let span = self.advance().span;
            Ok(Ident { name, span })
        } else {
            let found = self.peek().clone();
            let message = format!("expected a name {context}, found {found}");
            Err(self.error_here(message))
        }
    }

    /// A member name after `.`: a name or any keyword (`create.class`, engine-api.md §20 L9).
    fn expect_member_name(&mut self, context: &str) -> PResult<Ident> {
        if let Some(word) = keyword_text(self.peek()) {
            let span = self.advance().span;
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
        loop {
            body.extend(self.parse_block());
            if self.too_many_errors() || self.check(&TokenKind::Eof) {
                break;
            }
            // A stray `end`, `else`, ... at the top level.
            let token = self.advance();
            self.error(
                token.span,
                format!("unexpected {} (nothing to close here)", token.kind),
            );
        }
        body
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
                let depth = p.newline_modes.len();
                match p.parse_statement() {
                    Ok(stmt) => {
                        stmts.push(stmt);
                        let next = p.peek().clone();
                        if !matches!(next, TokenKind::Newline | TokenKind::Semicolon)
                            && !is_block_end(&next)
                        {
                            p.error_here(format!(
                                "expected a new line or ';' after the statement, found {next}"
                            ));
                            p.synchronize();
                        }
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
            let span = self.advance().span;
            self.error(span, format!("unexpected {kind} inside '{opener}'"));
        }
        self.nesting -= 1;
        body
    }

    /// Consumes the `end` of a construct, or reports that it is missing.
    fn expect_end(&mut self, opener: &str, opener_span: Span) -> PResult<Span> {
        if self.check(&TokenKind::End) {
            return Ok(self.advance().span);
        }
        let message = format!(
            "this '{opener}' has no matching 'end' (found {} instead)",
            self.peek().clone()
        );
        Err(self.error(opener_span, message))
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
            _ => self.parse_expr_or_assignment()?,
        };
        Ok(Stmt {
            kind,
            span: start.to(self.prev_span),
        })
    }

    #[inline(never)]
    fn parse_var(&mut self) -> PResult<StmtKind> {
        self.advance();
        let name = self.expect_ident("after 'var'")?;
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
        let name = self.expect_ident(if is_const {
            "after 'global const'"
        } else {
            "after 'global'"
        })?;
        let ty = self.parse_optional_type()?;
        let value = if self.eat(&TokenKind::Assign) {
            Some(self.parse_packed_value()?)
        } else if is_const {
            return Err(self.error_here(format!(
                "a global constant needs a value: global const {} = ...",
                name.name
            )));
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
        let name = self.expect_ident("after 'const'")?;
        let ty = self.parse_optional_type()?;
        if !self.eat(&TokenKind::Assign) {
            return Err(self.error_here(format!(
                "a constant needs a value: const {} = ...",
                name.name
            )));
        }
        let value = self.parse_packed_value()?;
        Ok(StmtKind::Const { name, ty, value })
    }

    #[inline(never)]
    fn parse_func_declaration(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let name = self.expect_ident("after 'func'")?;
        if self.at_handler() {
            // Checked first but reported after the body is parsed, so the handler's `end`
            // is not mistaken for the end of the enclosing block.
            let misplaced = self.nesting > 0;
            let handler = self.parse_handler_rest(start, name)?;
            if misplaced {
                return Err(self.error(
                    start,
                    "event handlers are only allowed at the top level of a file or in a class",
                ));
            }
            return Ok(StmtKind::Handler(handler));
        }
        let func = self.parse_function_rest(start)?;
        Ok(StmtKind::Func { name, func })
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

    /// `[.class] ("A", ...) body end` after `func event` (engine-api.md §7.3).
    #[inline(never)]
    fn parse_handler_rest(&mut self, start: Span, event: Ident) -> PResult<HandlerDecl> {
        // Header errors are reported, then the body is still parsed so its `end` does not
        // confuse the enclosing block.
        let mut failed = false;
        let by_class = if self.eat(&TokenKind::Dot) {
            match self.expect_member_name("after '.'") {
                Ok(member) if member.name == "class" => {}
                Ok(member) => {
                    self.error(
                        member.span,
                        format!(
                            "expected 'class' after '{}.' (write func {}.class(\"Name\"))",
                            event.name, event.name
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
            self.parse_handler_filters(&event)
        };
        let filters = match filters {
            Ok(filters) => filters,
            Err(ParseError) => {
                self.recover_to(&[]);
                let _ = self.parse_body("func", &[TokenKind::End]);
                self.expect_end("func", start)?;
                return Err(ParseError);
            }
        };
        let body = self.parse_body("func", &[TokenKind::End]);
        let end = self.expect_end("func", start)?;
        Ok(HandlerDecl {
            event,
            by_class,
            filters,
            func: Function {
                params: Vec::new(),
                body,
                span: start.to(end),
            },
        })
    }

    /// `("A", "B")` of an event handler.
    fn parse_handler_filters(&mut self, event: &Ident) -> PResult<Vec<(String, Span)>> {
        self.expect(&TokenKind::LParen, "after the event name")?;
        self.with_newline_mode(true, |p| {
            let mut filters = Vec::new();
            while !p.check(&TokenKind::RParen) {
                if let TokenKind::Str(text) = p.peek() {
                    let text = text.clone();
                    let span = p.advance().span;
                    filters.push((text, span));
                } else {
                    let found = p.peek().clone();
                    return Err(p.error_here(format!(
                        "an event handler takes names in quotes: func {}(\"Name\"), found {found}",
                        event.name
                    )));
                }
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(&TokenKind::RParen, "to close the event handler's names")?;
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
            self.error_here(format!("expected {keyword} after {what}, found {found}"));
            self.recover_to(std::slice::from_ref(keyword));
            self.eat(keyword);
            return Err(ParseError);
        }
        cond
    }

    #[inline(never)]
    fn parse_if(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        let mut branches = Vec::new();
        let mut failed = false;
        let cond = self.parse_header_expr(&TokenKind::Then, "the 'if' condition");
        let body = self.parse_body("if", &[TokenKind::Elif, TokenKind::Else, TokenKind::End]);
        match cond {
            Ok(c) => branches.push((c, body)),
            Err(_) => failed = true,
        }
        let mut else_body = None;
        loop {
            if self.eat(&TokenKind::Elif) {
                let cond = self.parse_header_expr(&TokenKind::Then, "the 'elif' condition");
                let body =
                    self.parse_body("elif", &[TokenKind::Elif, TokenKind::Else, TokenKind::End]);
                match cond {
                    Ok(c) => branches.push((c, body)),
                    Err(_) => failed = true,
                }
            } else if self.check(&TokenKind::Else) {
                let else_span = self.advance().span;
                if self.check(&TokenKind::If) {
                    let span = else_span.to(self.peek_span());
                    self.error(span, "use 'elif' instead of 'else if'");
                    failed = true;
                }
                else_body = Some(self.parse_body("else", &[TokenKind::End]));
                break;
            } else {
                break;
            }
        }
        self.expect_end("if", start)?;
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
        let mut vars = vec![self.expect_ident("after 'for'")?];
        if self.eat(&TokenKind::Comma) {
            vars.push(self.expect_ident("after ','")?);
        }
        self.expect(&TokenKind::In, "after the loop variables")?;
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
                Some(self.expect_ident("after 'catch'")?)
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
            return Err(self.error(start, "'try' needs a 'catch' or a 'finally' block"));
        }
        Ok(StmtKind::Try {
            body,
            catch,
            finally,
        })
    }

    fn require_top_level(&mut self, what: &str, span: Span) -> PResult<()> {
        if self.nesting > 0 {
            return Err(self.error(
                span,
                format!("'{what}' is only allowed at the top level of a file"),
            ));
        }
        Ok(())
    }

    #[inline(never)]
    fn parse_import(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        self.require_top_level("import", start)?;
        let (path, path_span) = self.expect_string("after 'import'")?;
        let alias = if self.eat(&TokenKind::As) {
            Some(self.expect_ident("after 'as'")?)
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
        let (path, path_span) = self.expect_string("after 'from'")?;
        self.expect(&TokenKind::Import, "after the module path")?;
        let mut names = Vec::new();
        loop {
            let name = self.expect_ident("to import")?;
            let alias = if self.eat(&TokenKind::As) {
                Some(self.expect_ident("after 'as'")?)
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

    fn expect_string(&mut self, context: &str) -> PResult<(String, Span)> {
        if let TokenKind::Str(s) = self.peek() {
            let s = s.clone();
            let span = self.advance().span;
            Ok((s, span))
        } else {
            let found = self.peek().clone();
            Err(self.error_here(format!("expected a string {context}, found {found}")))
        }
    }

    #[inline(never)]
    fn parse_class(&mut self, start: Span) -> PResult<StmtKind> {
        self.advance();
        // Checked first but reported after the body is parsed, so the class's `end` is not
        // mistaken for the end of the enclosing block.
        let misplaced = self.nesting > 0;
        let name = self.expect_ident("after 'class'")?;
        let extends = if self.eat(&TokenKind::Extends) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.nesting += 1;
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
                let name = self.expect_ident("after 'var'")?;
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
                let name = self.expect_ident("after 'const'")?;
                let ty = self.parse_optional_type()?;
                self.expect(&TokenKind::Assign, "after the constant name")?;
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
                let name = self.expect_ident("after 'func'")?;
                if self.at_handler() {
                    let handler = self.parse_handler_rest(start, name)?;
                    return Ok(ClassMember::Handler(handler));
                }
                let func = self.parse_function_rest(start)?;
                Ok(ClassMember::Method { name, func })
            }
            TokenKind::Ident(_) if self.peek_second() == &TokenKind::Assign => {
                let name = self.expect_ident("")?;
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
            // Anything else is parsed as a statement, so the whole line (or block) is
            // skipped and the message can name it: only `self.p = value` is a class-body
            // setting (engine-api.md §3.2).
            _ => {
                let stmt = self.parse_statement()?;
                if let StmtKind::Assign { targets, values } = stmt.kind {
                    if let ([target], false) = (targets.as_slice(), values.is_empty()) {
                        if let ExprKind::Field { object, name } = &target.kind {
                            if matches!(object.kind, ExprKind::SelfRef) {
                                let name = name.clone();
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
                                    form: FieldForm::SelfAssign,
                                });
                            }
                        }
                    }
                }
                Err(self.error(
                    stmt.span,
                    "only fields, constants, methods and property settings are allowed in a \
                     class body: put this code into func ready()",
                ))
            }
        }
    }

    /// Parses `(params) body end` after `func` (and the name, if any).
    #[inline(never)]
    fn parse_function_rest(&mut self, start: Span) -> PResult<Function> {
        self.expect(&TokenKind::LParen, "to start the parameter list")?;
        let params = self.with_newline_mode(true, |p| {
            let mut params = Vec::new();
            while !p.check(&TokenKind::RParen) {
                let name = p.expect_ident("for a parameter")?;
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
            p.expect(&TokenKind::RParen, "to close the parameter list")?;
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
        let body = self.parse_body("func", &[TokenKind::End]);
        let end = self.expect_end("func", start)?;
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
                self.expect_ident("for a type")?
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
        let first = self.parse_expr()?;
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
                    format!(
                        "assignment has {} target(s) but {} value(s)",
                        targets.len(),
                        values.len()
                    ),
                ));
            }
            return self.finish_assignment(targets, values);
        }
        if let Some(op) = compound {
            let op_span = self.advance().span;
            if targets.len() != 1 {
                return Err(self.error(
                    op_span,
                    format!("'{}=' takes exactly one target", op.symbol()),
                ));
            }
            let target = targets.remove(0);
            self.check_target(&target)?;
            match smooth_base(&target) {
                Some(SmoothBase::Property) => {
                    return Err(self.error(
                        target.span,
                        "a smooth change is written with '=': object.property.smooth = value, \
                         seconds",
                    ));
                }
                Some(SmoothBase::Other) => {
                    return Err(self.error(target.span, "smooth works on object properties only"));
                }
                Some(SmoothBase::Name) | None => {}
            }
            let value = self.parse_expr()?;
            if self.check(&TokenKind::Comma) {
                return Err(self.error_here(format!(
                    "'{}=' takes exactly one value (to {} a list, write [a, b])",
                    op.symbol(),
                    if op == BinaryOp::Add { "add" } else { "use" }
                )));
            }
            return Ok(StmtKind::CompoundAssign { target, op, value });
        }
        if targets.len() > 1 {
            let found = self.peek().clone();
            return Err(self.error_here(format!(
                "expected '=' after the assignment targets, found {found}"
            )));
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
            SmoothBase::Other => Err(self.error(span, "smooth works on object properties only")),
            SmoothBase::Property if targets.len() > 1 => Err(self.error(
                span,
                "a smooth change must be the only target of the assignment",
            )),
            SmoothBase::Property if values.len() < 2 => Err(self.error(
                span.to(self.prev_span),
                "a smooth change needs the new value and the time in seconds: \
                 object.property.smooth = value, seconds",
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
    /// call without arguments (engine-api.md §20 L12).
    fn expression_statement(&mut self, expr: Expr) -> PResult<StmtKind> {
        match &expr.kind {
            ExprKind::Call { .. } => Ok(StmtKind::Expr(expr)),
            ExprKind::Field { .. }
            | ExprKind::Super(_)
            | ExprKind::Name(_)
            | ExprKind::Global(_) => {
                self.check_missing_parentheses(&expr)?;
                let span = expr.span;
                Ok(StmtKind::Expr(Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args: Vec::new(),
                        implicit: true,
                    },
                    span,
                }))
            }
            ExprKind::Binary {
                op: BinaryOp::Eq, ..
            } => Err(self.error(
                expr.span,
                "this comparison does nothing (did you mean '=' instead of '=='?)",
            )),
            _ => Err(self.error(
                expr.span,
                "this expression does nothing: only a call can be used as a statement",
            )),
        }
    }

    /// `wait 2 then`: a value right after an action on the same line.
    fn check_missing_parentheses(&mut self, expr: &Expr) -> PResult<()> {
        let arg = match self.peek() {
            TokenKind::Int(n) => n.to_string(),
            TokenKind::Float(f) => crate::value::format_float(*f),
            TokenKind::Str(text) => format!("{text:?}"),
            TokenKind::Ident(name) => name.clone(),
            _ => return Ok(()),
        };
        let callee = short_text(expr);
        Err(self.error_here(format!(
            "missing parentheses: write {callee}({arg}) to call '{callee}' with a value"
        )))
    }

    fn check_target(&mut self, target: &Expr) -> PResult<()> {
        match target.kind {
            ExprKind::Name(_)
            | ExprKind::Field { .. }
            | ExprKind::Index { .. }
            | ExprKind::Global(_) => Ok(()),
            _ => Err(self.error(
                target.span,
                "cannot assign to this (only to a name, a field or an index)",
            )),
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
            return Err(self.error_here(
                "comparisons cannot be chained (write 'a < b and b < c' instead of 'a < b < c')",
            ));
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
            self.advance();
            let rhs = self.parse_binary(level + 1)?;
            lhs = binary(op, lhs, rhs);
        }
        Ok(lhs)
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
                    let args = self.parse_comma_list(&TokenKind::RParen, "the arguments")?;
                    let span = expr.span.to(self.prev_span);
                    expr = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                            implicit: false,
                        },
                        span,
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.with_newline_mode(true, |p| {
                        let index = p.parse_expr()?;
                        p.expect(&TokenKind::RBracket, "to close the index")?;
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
                    let name = self.expect_member_name("after '.'")?;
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
    fn parse_comma_list(&mut self, close: &TokenKind, what: &str) -> PResult<Vec<Expr>> {
        self.with_newline_mode(true, |p| {
            let mut items = Vec::new();
            while !p.check(close) {
                items.push(p.parse_expr()?);
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(close, &format!("to close {what}"))?;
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
            TokenKind::Ident(name) => ExprKind::Name(name),
            TokenKind::SelfKw => ExprKind::SelfRef,
            TokenKind::Super => return self.parse_super(span),
            TokenKind::Global => return self.parse_global_ref(span),
            TokenKind::LParen => return self.parse_paren(span),
            TokenKind::LBracket => {
                let items = self.parse_comma_list(&TokenKind::RBracket, "the list")?;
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
        self.expect(&TokenKind::Dot, "after 'super' (write super.method(...))")?;
        let name = self.expect_member_name("after 'super.'")?;
        let span = span.to(name.span);
        Ok(Expr {
            kind: ExprKind::Super(name),
            span,
        })
    }

    /// `global.name` (engine-api.md §15.4).
    #[inline(never)]
    fn parse_global_ref(&mut self, span: Span) -> PResult<Expr> {
        self.expect(&TokenKind::Dot, "after 'global' (write global.name)")?;
        let name = self.expect_ident("after 'global.'")?;
        let span = span.to(name.span);
        Ok(Expr {
            kind: ExprKind::Global(name),
            span,
        })
    }

    fn parse_paren(&mut self, span: Span) -> PResult<Expr> {
        let mut inner = self.with_newline_mode(true, |p| {
            let inner = p.parse_expr()?;
            p.expect(&TokenKind::RParen, "to close '('")?;
            Ok(inner)
        })?;
        Ok(Expr {
            kind: std::mem::replace(&mut inner.kind, ExprKind::Nil),
            span: span.to(self.prev_span),
        })
    }

    #[inline(never)]
    fn int_literal_too_large(&mut self, span: Span) -> ParseError {
        self.error(
            span,
            "integer literal is too large (the maximum is 9223372036854775807)",
        )
    }

    #[inline(never)]
    fn unexpected_in_expression(&mut self, found: TokenKind, span: Span) -> ParseError {
        // Do not swallow tokens that end the statement or the block.
        if matches!(found, TokenKind::Newline | TokenKind::Semicolon) || is_block_end(&found) {
            self.pos -= usize::from(found != TokenKind::Eof);
        }
        self.error(span, format!("expected an expression, found {found}"))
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
                            return Err(p.error(span, "integer literal is too large"));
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
                        p.expect(&TokenKind::RBracket, "to close the computed key")?;
                        MapKey::Expr(key)
                    }
                    other => {
                        return Err(p.error(
                            span,
                            format!(
                                "expected a map key (a name, a literal or [expr]), found {other}"
                            ),
                        ));
                    }
                };
                p.expect(&TokenKind::Colon, "after the map key")?;
                let value = p.parse_expr()?;
                entries.push(MapEntry { key, value });
                if !p.eat(&TokenKind::Comma) {
                    break;
                }
            }
            p.expect(&TokenKind::RBrace, "to close the map")?;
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
                    sub.depth = self.depth;
                    sub.newline_modes.push(true);
                    let result = sub.parse_expr();
                    if result.is_ok() && !sub.check(&TokenKind::Eof) {
                        let found = sub.peek().clone();
                        sub.error_here(format!("unexpected {found} in f-string expression"));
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
        assert_eq!(
            errors("if x then\nelse if y then\nend\nend"),
            vec![(2, "use 'elif' instead of 'else if'".to_owned())]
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
        assert_eq!(
            errors("wait 2 then"),
            vec![(
                1,
                "missing parentheses: write wait(2) to call 'wait' with a value".to_owned()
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
    }
}
