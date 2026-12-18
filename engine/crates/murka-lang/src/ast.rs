//! The MurkaPL abstract syntax tree.
//!
//! **The AST is the contract between front-ends and the compiler** (`docs/murkapl.md` §17):
//! the text parser builds it today and visual scripts will build it later, so nothing after
//! the parser looks at tokens or text. Every node carries a [`Span`]; for visual scripts the
//! span will point at a graph block.

use std::fmt::Write as _;

use crate::source::{SourceId, Span};

/// Maximum nesting of expressions, blocks and f-string expressions (`docs/murkapl.md` §25).
/// The lexer, the parser and the compiler recurse over such nesting; this keeps all of them
/// within a 1 MiB thread stack (Android game threads may be that small).
pub const MAX_NESTING: u32 = 128;

/// One source file.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub source: SourceId,
    pub body: Vec<Stmt>,
}

pub type Block = Vec<Stmt>;

/// A name with its location.
#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// A type in a lock annotation: `int`, `Enemy`, `enemy.Enemy`.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeRef {
    pub path: Vec<Ident>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    /// An expression statement (always a call; the parser checks it).
    Expr(Expr),
    /// `a = 1` or the parallel form `a, b = b, a`. One target with several values stores
    /// them as one list (`size = 100, 500`, engine-api.md §4.1); otherwise the counts match.
    Assign {
        targets: Vec<Expr>,
        values: Vec<Expr>,
    },
    /// `x += 1`: one target, evaluated once.
    CompoundAssign {
        target: Expr,
        op: BinaryOp,
        value: Expr,
    },
    Var {
        name: Ident,
        ty: Option<TypeRef>,
        value: Option<Expr>,
    },
    Const {
        name: Ident,
        ty: Option<TypeRef>,
        value: Expr,
    },
    Func {
        name: Ident,
        func: Function,
    },
    /// An event handler: `func pressed("PlayButton") ... end` (engine-api.md §7).
    Handler(HandlerDecl),
    /// `global x = 0`, `global const X = 1`, `global x: int` (engine-api.md §15.4).
    Global {
        name: Ident,
        is_const: bool,
        ty: Option<TypeRef>,
        value: Option<Expr>,
    },
    /// A smooth change: `object.property.smooth = targets..., seconds` (engine-api.md §8).
    /// `values` holds the targets and, last, the time in seconds (at least two values).
    Tween {
        object: Expr,
        property: Ident,
        values: Vec<Expr>,
    },
    Class(ClassDecl),
    Import {
        path: String,
        path_span: Span,
        alias: Option<Ident>,
    },
    FromImport {
        path: String,
        path_span: Span,
        names: Vec<(Ident, Option<Ident>)>,
    },
    If {
        branches: Vec<(Expr, Block)>,
        else_body: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    For {
        vars: Vec<Ident>,
        iterable: Expr,
        body: Block,
    },
    Try {
        body: Block,
        catch: Option<CatchClause>,
        finally: Option<Block>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    Throw(Expr),
    /// `every 1 s do ... end`: a timer (`docs/m16.md` §5).
    Every(EveryDecl),
}

/// `every N unit do ... end` (`docs/m16.md` §5): runs `body` every `interval` `unit`s of
/// game time, first after one interval. In the body `break` stops the timer and `continue`
/// ends this run. A statement and a class-body member.
#[derive(Clone, Debug, PartialEq)]
pub struct EveryDecl {
    /// The time, read once when the `every` line runs.
    pub interval: Expr,
    pub unit: TimeUnit,
    /// A function without parameters; its span runs from `every` to `end`.
    pub body: Function,
}

/// A time unit after a value: `every 30 ms`, `wait 500 ms` (`docs/m16.md` §1.5, §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeUnit {
    Ms,
    S,
    M,
    H,
}

impl TimeUnit {
    /// The unit a word names: `ms`, `s`, `m` or `h`.
    pub fn from_word(word: &str) -> Option<TimeUnit> {
        Some(match word {
            "ms" => TimeUnit::Ms,
            "s" => TimeUnit::S,
            "m" => TimeUnit::M,
            "h" => TimeUnit::H,
            _ => return None,
        })
    }

    /// The word of the unit.
    pub fn word(self) -> &'static str {
        match self {
            TimeUnit::Ms => "ms",
            TimeUnit::S => "s",
            TimeUnit::M => "m",
            TimeUnit::H => "h",
        }
    }

    /// `n` of this unit in seconds (`500 ms` → `0.5`: milliseconds are divided, so whole
    /// numbers of them give the exact decimal).
    pub fn to_seconds(self, n: f64) -> f64 {
        match self {
            TimeUnit::Ms => n / 1000.0,
            TimeUnit::S => n,
            TimeUnit::M => n * 60.0,
            TimeUnit::H => n * 3600.0,
        }
    }

    /// Seconds in one unit.
    pub fn seconds(self) -> f64 {
        match self {
            TimeUnit::Ms => 0.001,
            TimeUnit::S => 1.0,
            TimeUnit::M => 60.0,
            TimeUnit::H => 3600.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CatchClause {
    pub name: Option<Ident>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassDecl {
    pub name: Ident,
    pub extends: Option<TypeRef>,
    pub members: Vec<ClassMember>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClassMember {
    /// `var name: type = default` (locked when `ty` is set), `name = default` or
    /// `self.name = value`. The last two set a property instead of declaring a field when
    /// `name` is already a member (engine-api.md §3.2); the compiler decides (see
    /// [`FieldForm`]).
    Field {
        name: Ident,
        ty: Option<TypeRef>,
        value: Option<Expr>,
        span: Span,
        form: FieldForm,
    },
    Const {
        name: Ident,
        ty: Option<TypeRef>,
        value: Expr,
        span: Span,
    },
    Method {
        name: Ident,
        func: Function,
    },
    /// An event handler of the class (`func pressed("A")` inside the class body).
    Handler(HandlerDecl),
    /// `every 1 s do ... end` in the class body: a timer of each object, started with the
    /// class-body lines (`docs/m16.md` §5.2).
    Every(EveryDecl),
}

/// How a class-body line that may declare a field was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldForm {
    /// `var name ...`: always declares a field.
    Var,
    /// `name = value`: sets the property when `name` is an inherited or engine member,
    /// otherwise declares a field.
    Assign,
    /// `self.name = value`: sets the property when `name` is any member of the class,
    /// otherwise declares a field.
    SelfAssign,
}

/// `func event("A", ...)` or `func event.class("A", ...)`: an entry of a handler table, not a
/// name binding. The compiler adds the hidden parameter `event`.
#[derive(Clone, Debug, PartialEq)]
pub struct HandlerDecl {
    /// The event name (`pressed`, `collision`, ...).
    pub event: Ident,
    /// `func collision.class(...)`: the filters are class names, not object names.
    pub by_class: bool,
    /// The texts in quotes.
    pub filters: Vec<(String, Span)>,
    pub func: Function,
    /// Written with `func` (`func pressed("A")`) rather than as a bare header
    /// (`pressed("A")`, `docs/m16.md` §4). Only messages look at it.
    pub with_func: bool,
}

/// A function body shared by declarations, methods and function literals.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub params: Vec<Param>,
    pub body: Block,
    /// From `func` to `end`.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: Option<TypeRef>,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

/// Dropping runs in a loop, not by recursion: the parser builds long left-leaning chains
/// (`1 + 1 + ... + 1`) iteratively, and their derived drop would recurse once per link and
/// overflow the stack. (Statement nesting is limited by the parser instead.)
impl Drop for Expr {
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.take_children(&mut pending);
        while let Some(mut expr) = pending.pop() {
            expr.take_children(&mut pending);
        }
    }
}

impl Expr {
    /// Moves the direct sub-expressions out into `out`, leaving a cheap placeholder behind.
    fn take_children(&mut self, out: &mut Vec<Expr>) {
        fn take(boxed: &mut Expr) -> Expr {
            let span = boxed.span;
            std::mem::replace(
                boxed,
                Expr {
                    kind: ExprKind::Nil,
                    span,
                },
            )
        }
        match &mut self.kind {
            ExprKind::Unary { operand, .. } => out.push(take(operand)),
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
                out.push(take(lhs));
                out.push(take(rhs));
            }
            ExprKind::Is { value, .. } => out.push(take(value)),
            ExprKind::In {
                value, container, ..
            } => {
                out.push(take(value));
                out.push(take(container));
            }
            ExprKind::Call { callee, args, .. } => {
                out.push(take(callee));
                out.append(args);
            }
            ExprKind::Field { object, .. } => out.push(take(object)),
            ExprKind::Index { object, index } => {
                out.push(take(object));
                out.push(take(index));
            }
            ExprKind::List(items) => out.append(items),
            ExprKind::Map(entries) => {
                for entry in std::mem::take(entries) {
                    let MapEntry { mut key, value } = entry;
                    if let MapKey::Expr(k) = &mut key {
                        out.push(take(k));
                    }
                    out.push(value);
                }
            }
            ExprKind::FString(parts) => {
                for part in std::mem::take(parts) {
                    if let FStringPart::Expr(e) = part {
                        out.push(e);
                    }
                }
            }
            ExprKind::Nil
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Name(_)
            | ExprKind::SelfRef
            | ExprKind::Super(_)
            | ExprKind::Global(_)
            | ExprKind::Func(_) => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    FString(Vec<FStringPart>),
    Name(String),
    SelfRef,
    /// `super.name`
    Super(Ident),
    /// `global.name`: always the global variable (engine-api.md §15.4).
    Global(Ident),
    List(Vec<Expr>),
    Map(Vec<MapEntry>),
    Func(Box<Function>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `and` / `or`: short-circuit, kept apart from [`ExprKind::Binary`] because they compile
    /// to jumps.
    Logical {
        op: LogicalOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `x is T` / `x is not T`
    Is {
        value: Box<Expr>,
        ty: TypeRef,
        negated: bool,
    },
    /// `x in c` / `x not in c`
    In {
        value: Box<Expr>,
        container: Box<Expr>,
        negated: bool,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        /// How the call was written; only messages and the formatter look at it.
        style: CallStyle,
    },
    Field {
        object: Box<Expr>,
        name: Ident,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
}

/// How a call was written (`docs/m16.md` §1.3). The compiled code is the same for every
/// style; the style only picks the wording of errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallStyle {
    /// `jump(500)`.
    Parens,
    /// A statement that is only a member access or a name (`Music.pause`, `restart`): a
    /// call without arguments that the parser added (engine-api.md §20 L12). Errors then
    /// say "this line does nothing" instead of "cannot call".
    Implicit,
    /// A call statement without parentheses: `jump 500`, `move 5, 0` (`docs/m16.md` §1).
    Command,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FStringPart {
    Text(String),
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapEntry {
    pub key: MapKey,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MapKey {
    /// `name: v` and `"name": v` both give a string key.
    Str(String, Span),
    /// Any other literal key or `[expr]`.
    Expr(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    BitNot,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
}

impl UnaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::BitNot => "~",
            UnaryOp::Not => "not",
        }
    }
}

impl BinaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::IDiv => "//",
            BinaryOp::Mod => "%",
            BinaryOp::Pow => "**",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitOr => "|",
            BinaryOp::BitXor => "^",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
        }
    }
}

impl LogicalOp {
    pub fn symbol(self) -> &'static str {
        match self {
            LogicalOp::And => "and",
            LogicalOp::Or => "or",
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pretty-printer: a compact, stable S-expression form for golden tests and debugging.

/// Prints a module as one S-expression per statement, indented by nesting.
pub fn dump(module: &Module) -> String {
    let mut out = String::new();
    for stmt in &module.body {
        dump_stmt(&mut out, stmt, 0);
    }
    out
}

/// A short source-like form of an expression for messages: `Player.isGrounded`,
/// `self.hp`, `items[...]`. Parts that would make it long become `...`.
pub fn short_text(expr: &Expr) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current = expr;
    loop {
        match &current.kind {
            ExprKind::Field { object, name } => {
                parts.push(format!(".{}", name.name));
                current = object;
            }
            ExprKind::Index { object, .. } => {
                parts.push("[...]".to_owned());
                current = object;
            }
            ExprKind::Call { callee, .. } => {
                parts.push("(...)".to_owned());
                current = callee;
            }
            ExprKind::Name(n) => {
                parts.push(n.clone());
                break;
            }
            ExprKind::SelfRef => {
                parts.push("self".to_owned());
                break;
            }
            ExprKind::Super(name) => {
                parts.push(format!("super.{}", name.name));
                break;
            }
            ExprKind::Global(name) => {
                parts.push(format!("global.{}", name.name));
                break;
            }
            _ => {
                parts.push("...".to_owned());
                break;
            }
        }
    }
    parts.reverse();
    parts.concat()
}

/// A value as the user may have written it, for messages about calls without parentheses
/// (`wait 2`, `jump -5`, `print "hi"`). Longer expressions become `...`.
pub fn value_text(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(f) => crate::value::format_float(*f),
        ExprKind::Str(s) => format!("{s:?}"),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Nil => "nil".to_owned(),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => format!("-{}", value_text(operand)),
        ExprKind::Name(_)
        | ExprKind::Field { .. }
        | ExprKind::SelfRef
        | ExprKind::Super(_)
        | ExprKind::Global(_) => short_text(expr),
        _ => "...".to_owned(),
    }
}

/// Prints one expression as an S-expression.
pub fn dump_expr(expr: &Expr) -> String {
    let mut out = String::new();
    write_expr(&mut out, expr);
    out
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn dump_block(out: &mut String, label: &str, block: &Block, depth: usize) {
    indent(out, depth);
    out.push_str(label);
    out.push('\n');
    for stmt in block {
        dump_stmt(out, stmt, depth + 1);
    }
}

fn write_type(out: &mut String, ty: &Option<TypeRef>) {
    if let Some(ty) = ty {
        out.push_str(": ");
        let names: Vec<&str> = ty.path.iter().map(|i| i.name.as_str()).collect();
        out.push_str(&names.join("."));
    }
}

fn write_params(out: &mut String, params: &[Param]) {
    out.push('(');
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&p.name.name);
        write_type(out, &p.ty);
        if let Some(d) = &p.default {
            out.push('=');
            write_expr(out, d);
        }
    }
    out.push(')');
}

fn dump_function(out: &mut String, head: &str, func: &Function, depth: usize) {
    indent(out, depth);
    out.push_str(head);
    write_params(out, &func.params);
    out.push('\n');
    for stmt in &func.body {
        dump_stmt(out, stmt, depth + 1);
    }
}

fn dump_handler(out: &mut String, handler: &HandlerDecl, depth: usize) {
    let filters: Vec<String> = handler
        .filters
        .iter()
        .map(|(f, _)| format!("{f:?}"))
        .collect();
    let head = format!(
        "handler {}{}({})",
        handler.event.name,
        if handler.by_class { ".class" } else { "" },
        filters.join(" ")
    );
    indent(out, depth);
    out.push_str(&head);
    out.push('\n');
    for stmt in &handler.func.body {
        dump_stmt(out, stmt, depth + 1);
    }
}

fn dump_stmt(out: &mut String, stmt: &Stmt, depth: usize) {
    match &stmt.kind {
        StmtKind::Expr(e) => {
            indent(out, depth);
            write_expr(out, e);
            out.push('\n');
        }
        StmtKind::Assign { targets, values } => {
            indent(out, depth);
            out.push_str("(= (");
            write_list(out, targets);
            out.push_str(") (");
            write_list(out, values);
            out.push_str("))\n");
        }
        StmtKind::CompoundAssign { target, op, value } => {
            indent(out, depth);
            let _ = write!(out, "({}= ", op.symbol());
            write_expr(out, target);
            out.push(' ');
            write_expr(out, value);
            out.push_str(")\n");
        }
        StmtKind::Var { name, ty, value } => {
            indent(out, depth);
            out.push_str("(var ");
            out.push_str(&name.name);
            write_type(out, ty);
            if let Some(v) = value {
                out.push(' ');
                write_expr(out, v);
            }
            out.push_str(")\n");
        }
        StmtKind::Const { name, ty, value } => {
            indent(out, depth);
            out.push_str("(const ");
            out.push_str(&name.name);
            write_type(out, ty);
            out.push(' ');
            write_expr(out, value);
            out.push_str(")\n");
        }
        StmtKind::Func { name, func } => {
            dump_function(out, &format!("func {}", name.name), func, depth)
        }
        StmtKind::Handler(handler) => dump_handler(out, handler, depth),
        StmtKind::Global {
            name,
            is_const,
            ty,
            value,
        } => {
            indent(out, depth);
            out.push_str(if *is_const {
                "(global const "
            } else {
                "(global "
            });
            out.push_str(&name.name);
            write_type(out, ty);
            if let Some(v) = value {
                out.push(' ');
                write_expr(out, v);
            }
            out.push_str(")\n");
        }
        StmtKind::Tween {
            object,
            property,
            values,
        } => {
            indent(out, depth);
            out.push_str("(smooth ");
            write_expr(out, object);
            let _ = write!(out, " {} (", property.name);
            write_list(out, values);
            out.push_str("))\n");
        }
        StmtKind::Class(class) => {
            indent(out, depth);
            out.push_str("class ");
            out.push_str(&class.name.name);
            if let Some(ext) = &class.extends {
                let names: Vec<&str> = ext.path.iter().map(|i| i.name.as_str()).collect();
                let _ = write!(out, " extends {}", names.join("."));
            }
            out.push('\n');
            for member in &class.members {
                match member {
                    ClassMember::Field {
                        name,
                        ty,
                        value,
                        form,
                        ..
                    } => {
                        indent(out, depth + 1);
                        out.push_str(if *form == FieldForm::SelfAssign {
                            "(field self."
                        } else {
                            "(field "
                        });
                        out.push_str(&name.name);
                        write_type(out, ty);
                        if let Some(v) = value {
                            out.push(' ');
                            write_expr(out, v);
                        }
                        out.push_str(")\n");
                    }
                    ClassMember::Const {
                        name, ty, value, ..
                    } => {
                        indent(out, depth + 1);
                        out.push_str("(const ");
                        out.push_str(&name.name);
                        write_type(out, ty);
                        out.push(' ');
                        write_expr(out, value);
                        out.push_str(")\n");
                    }
                    ClassMember::Method { name, func } => {
                        dump_function(out, &format!("method {}", name.name), func, depth + 1)
                    }
                    ClassMember::Handler(handler) => dump_handler(out, handler, depth + 1),
                    ClassMember::Every(every) => dump_every(out, every, depth + 1),
                }
            }
        }
        StmtKind::Import { path, alias, .. } => {
            indent(out, depth);
            let _ = write!(out, "(import {path:?}");
            if let Some(a) = alias {
                let _ = write!(out, " as {}", a.name);
            }
            out.push_str(")\n");
        }
        StmtKind::FromImport { path, names, .. } => {
            indent(out, depth);
            let _ = write!(out, "(from {path:?} import");
            for (name, alias) in names {
                let _ = write!(out, " {}", name.name);
                if let Some(a) = alias {
                    let _ = write!(out, " as {}", a.name);
                }
            }
            out.push_str(")\n");
        }
        StmtKind::If {
            branches,
            else_body,
        } => {
            for (i, (cond, body)) in branches.iter().enumerate() {
                let mut label = String::from(if i == 0 { "if " } else { "elif " });
                write_expr(&mut label, cond);
                dump_block(out, &label, body, depth);
            }
            if let Some(body) = else_body {
                dump_block(out, "else", body, depth);
            }
        }
        StmtKind::While { cond, body } => {
            let mut label = String::from("while ");
            write_expr(&mut label, cond);
            dump_block(out, &label, body, depth);
        }
        StmtKind::For {
            vars,
            iterable,
            body,
        } => {
            let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
            let mut label = format!("for {} in ", names.join(", "));
            write_expr(&mut label, iterable);
            dump_block(out, &label, body, depth);
        }
        StmtKind::Try {
            body,
            catch,
            finally,
        } => {
            dump_block(out, "try", body, depth);
            if let Some(c) = catch {
                let label = match &c.name {
                    Some(n) => format!("catch {}", n.name),
                    None => "catch".to_owned(),
                };
                dump_block(out, &label, &c.body, depth);
            }
            if let Some(f) = finally {
                dump_block(out, "finally", f, depth);
            }
        }
        StmtKind::Return(value) => {
            indent(out, depth);
            out.push_str("(return");
            if let Some(v) = value {
                out.push(' ');
                write_expr(out, v);
            }
            out.push_str(")\n");
        }
        StmtKind::Break => {
            indent(out, depth);
            out.push_str("(break)\n");
        }
        StmtKind::Continue => {
            indent(out, depth);
            out.push_str("(continue)\n");
        }
        StmtKind::Throw(v) => {
            indent(out, depth);
            out.push_str("(throw ");
            write_expr(out, v);
            out.push_str(")\n");
        }
        StmtKind::Every(every) => dump_every(out, every, depth),
    }
}

fn dump_every(out: &mut String, every: &EveryDecl, depth: usize) {
    let mut label = String::from("every ");
    write_expr(&mut label, &every.interval);
    label.push(' ');
    label.push_str(every.unit.word());
    dump_block(out, &label, &every.body.body, depth);
}

fn write_list(out: &mut String, exprs: &[Expr]) {
    for (i, e) in exprs.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_expr(out, e);
    }
}

fn write_expr(out: &mut String, expr: &Expr) {
    match &expr.kind {
        ExprKind::Nil => out.push_str("nil"),
        ExprKind::Bool(b) => {
            let _ = write!(out, "{b}");
        }
        ExprKind::Int(i) => {
            let _ = write!(out, "{i}");
        }
        ExprKind::Float(f) => out.push_str(&crate::value::format_float(*f)),
        ExprKind::Str(s) => {
            let _ = write!(out, "{s:?}");
        }
        ExprKind::FString(parts) => {
            out.push_str("(f");
            for part in parts {
                out.push(' ');
                match part {
                    FStringPart::Text(t) => {
                        let _ = write!(out, "{t:?}");
                    }
                    FStringPart::Expr(e) => write_expr(out, e),
                }
            }
            out.push(')');
        }
        ExprKind::Name(n) => out.push_str(n),
        ExprKind::SelfRef => out.push_str("self"),
        ExprKind::Super(name) => {
            let _ = write!(out, "super.{}", name.name);
        }
        ExprKind::Global(name) => {
            let _ = write!(out, "global.{}", name.name);
        }
        ExprKind::List(items) => {
            out.push('[');
            write_list(out, items);
            out.push(']');
        }
        ExprKind::Map(entries) => {
            out.push('{');
            for (i, entry) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                match &entry.key {
                    MapKey::Str(s, _) => {
                        let _ = write!(out, "{s:?}");
                    }
                    MapKey::Expr(e) => {
                        out.push('[');
                        write_expr(out, e);
                        out.push(']');
                    }
                }
                out.push(':');
                write_expr(out, &entry.value);
            }
            out.push('}');
        }
        ExprKind::Func(func) => {
            out.push_str("(func");
            write_params(out, &func.params);
            let _ = write!(out, " {} stmts)", func.body.len());
        }
        ExprKind::Unary { op, operand } => {
            let _ = write!(out, "({} ", op.symbol());
            write_expr(out, operand);
            out.push(')');
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let _ = write!(out, "({} ", op.symbol());
            write_expr(out, lhs);
            out.push(' ');
            write_expr(out, rhs);
            out.push(')');
        }
        ExprKind::Logical { op, lhs, rhs } => {
            let _ = write!(out, "({} ", op.symbol());
            write_expr(out, lhs);
            out.push(' ');
            write_expr(out, rhs);
            out.push(')');
        }
        ExprKind::Is { value, ty, negated } => {
            out.push_str(if *negated { "(is-not " } else { "(is " });
            write_expr(out, value);
            let names: Vec<&str> = ty.path.iter().map(|i| i.name.as_str()).collect();
            let _ = write!(out, " {})", names.join("."));
        }
        ExprKind::In {
            value,
            container,
            negated,
        } => {
            out.push_str(if *negated { "(not-in " } else { "(in " });
            write_expr(out, value);
            out.push(' ');
            write_expr(out, container);
            out.push(')');
        }
        ExprKind::Call {
            callee,
            args,
            style,
        } => {
            out.push_str(match style {
                CallStyle::Parens => "(call ",
                CallStyle::Implicit => "(call! ",
                CallStyle::Command => "(cmd ",
            });
            write_expr(out, callee);
            for a in args {
                out.push(' ');
                write_expr(out, a);
            }
            out.push(')');
        }
        ExprKind::Field { object, name } => {
            out.push_str("(. ");
            write_expr(out, object);
            let _ = write!(out, " {})", name.name);
        }
        ExprKind::Index { object, index } => {
            out.push_str("([] ");
            write_expr(out, object);
            out.push(' ');
            write_expr(out, index);
            out.push(')');
        }
    }
}
