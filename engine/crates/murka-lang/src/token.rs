//! Tokens produced by the lexer (`docs/murkapl.md` §2).

use std::fmt;

use murka_i18n::t;

use crate::source::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    // Names and literals.
    Ident(String),
    /// Integer literal. Kept unsigned so that `-9223372036854775808` can be folded by the
    /// parser; the parser rejects values above `i64::MAX` everywhere else.
    Int(u64),
    Float(f64),
    Str(String),
    FString(Vec<FStringPiece>),

    // Keywords (§2.3).
    And,
    As,
    Break,
    Catch,
    Class,
    Const,
    Continue,
    Do,
    Elif,
    Else,
    End,
    Extends,
    False,
    Finally,
    For,
    From,
    Func,
    Global,
    If,
    Import,
    In,
    Is,
    Nil,
    Not,
    Or,
    Return,
    SelfKw,
    Super,
    Then,
    Throw,
    True,
    Try,
    Var,
    While,

    // Operators and punctuation (§2.5).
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
    /// `$`, only produced by [`crate::lexer::tokenize_data`] (local resource references in
    /// `.mscn` files, `docs/mscn.md` §3.5). Script code never sees it.
    Dollar,

    /// End of a statement (§2.6). Never emitted twice in a row.
    Newline,
    Eof,
}

/// One piece of an f-string literal.
#[derive(Clone, Debug, PartialEq)]
pub enum FStringPiece {
    /// Literal text with escapes and `{{`/`}}` already resolved.
    Text(String),
    /// The tokens of one `{expr}`, terminated by an `Eof` token. `span` covers the braces.
    Expr { tokens: Vec<Token>, span: Span },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Words reserved for future use (§2.3): errors when used as names.
pub const RESERVED_WORDS: &[&str] = &["await", "enum", "export", "match", "signal", "yield"];

/// Looks up a keyword.
pub fn keyword(word: &str) -> Option<TokenKind> {
    use TokenKind::*;
    Some(match word {
        "and" => And,
        "as" => As,
        "break" => Break,
        "catch" => Catch,
        "class" => Class,
        "const" => Const,
        "continue" => Continue,
        "do" => Do,
        "elif" => Elif,
        "else" => Else,
        "end" => End,
        "extends" => Extends,
        "false" => False,
        "finally" => Finally,
        "for" => For,
        "from" => From,
        // `function` is a full synonym of `func` (docs/m15.1.md §1); the canonical spelling in
        // messages and docs stays `func`.
        "func" | "function" => Func,
        "global" => Global,
        "if" => If,
        "import" => Import,
        "in" => In,
        "is" => Is,
        "nil" => Nil,
        "not" => Not,
        "or" => Or,
        "return" => Return,
        "self" => SelfKw,
        "super" => Super,
        "then" => Then,
        "throw" => Throw,
        "true" => True,
        "try" => Try,
        "var" => Var,
        "while" => While,
        _ => return None,
    })
}

/// The word of a keyword token (`class` for [`TokenKind::Class`]); `None` for other tokens.
/// Keywords may be member names after `.` (`create.class`, engine-api.md §20 L9).
pub fn keyword_text(kind: &TokenKind) -> Option<&'static str> {
    use TokenKind::*;
    Some(match kind {
        And => "and",
        As => "as",
        Break => "break",
        Catch => "catch",
        Class => "class",
        Const => "const",
        Continue => "continue",
        Do => "do",
        Elif => "elif",
        Else => "else",
        End => "end",
        Extends => "extends",
        False => "false",
        Finally => "finally",
        For => "for",
        From => "from",
        Func => "func",
        Global => "global",
        If => "if",
        Import => "import",
        In => "in",
        Is => "is",
        Nil => "nil",
        Not => "not",
        Or => "or",
        Return => "return",
        SelfKw => "self",
        Super => "super",
        Then => "then",
        Throw => "throw",
        True => "true",
        Try => "try",
        Var => "var",
        While => "while",
        _ => return None,
    })
}

impl TokenKind {
    /// True for tokens after which a newline does not end the statement (§2.6): binary
    /// operators, `,`, `=`, compound assignments and `.`.
    pub fn continues_line(&self) -> bool {
        use TokenKind::*;
        matches!(
            self,
            Plus | Minus
                | Star
                | Slash
                | SlashSlash
                | Percent
                | StarStar
                | Amp
                | Pipe
                | Caret
                | Tilde
                | Shl
                | Shr
                | EqEq
                | NotEq
                | Lt
                | Le
                | Gt
                | Ge
                | Assign
                | PlusEq
                | MinusEq
                | StarEq
                | SlashEq
                | SlashSlashEq
                | PercentEq
                | StarStarEq
                | Comma
                | Dot
                | Arrow
                | And
                | Or
                | Not
                | In
                | Is
        )
    }
}

impl fmt::Display for TokenKind {
    /// How a token is named in error messages ("expected 'then', found 'end'").
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use TokenKind::*;
        let text = match self {
            Ident(name) => return f.write_str(&t!(LangTokenName, name = name)),
            Int(_) => return f.write_str(&t!(LangTokenInteger)),
            Float(_) => return f.write_str(&t!(LangTokenFloat)),
            Str(_) => return f.write_str(&t!(LangTokenString)),
            FString(_) => return f.write_str(&t!(LangTokenFstring)),
            And => "'and'",
            As => "'as'",
            Break => "'break'",
            Catch => "'catch'",
            Class => "'class'",
            Const => "'const'",
            Continue => "'continue'",
            Do => "'do'",
            Elif => "'elif'",
            Else => "'else'",
            End => "'end'",
            Extends => "'extends'",
            False => "'false'",
            Finally => "'finally'",
            For => "'for'",
            From => "'from'",
            Func => "'func'",
            Global => "'global'",
            If => "'if'",
            Import => "'import'",
            In => "'in'",
            Is => "'is'",
            Nil => "'nil'",
            Not => "'not'",
            Or => "'or'",
            Return => "'return'",
            SelfKw => "'self'",
            Super => "'super'",
            Then => "'then'",
            Throw => "'throw'",
            True => "'true'",
            Try => "'try'",
            Var => "'var'",
            While => "'while'",
            Plus => "'+'",
            Minus => "'-'",
            Star => "'*'",
            Slash => "'/'",
            SlashSlash => "'//'",
            Percent => "'%'",
            StarStar => "'**'",
            Amp => "'&'",
            Pipe => "'|'",
            Caret => "'^'",
            Tilde => "'~'",
            Shl => "'<<'",
            Shr => "'>>'",
            EqEq => "'=='",
            NotEq => "'!='",
            Lt => "'<'",
            Le => "'<='",
            Gt => "'>'",
            Ge => "'>='",
            Assign => "'='",
            PlusEq => "'+='",
            MinusEq => "'-='",
            StarEq => "'*='",
            SlashEq => "'/='",
            SlashSlashEq => "'//='",
            PercentEq => "'%='",
            StarStarEq => "'**='",
            LParen => "'('",
            RParen => "')'",
            LBracket => "'['",
            RBracket => "']'",
            LBrace => "'{'",
            RBrace => "'}'",
            Comma => "','",
            Dot => "'.'",
            Colon => "':'",
            Arrow => "'->'",
            Semicolon => "';'",
            Dollar => "'$'",
            Newline => return f.write_str(&t!(LangTokenEndOfLine)),
            Eof => return f.write_str(&t!(LangTokenEndOfFile)),
        };
        f.write_str(text)
    }
}
