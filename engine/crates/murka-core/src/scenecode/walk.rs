//! Walking the syntax tree: every expression of a block with where it is (top level or
//! inside a function, class, `if`, ...).

use murka_i18n::t;
use murka_lang::ast::{
    Block, ClassMember, Expr, ExprKind, FStringPart, Function, MapKey, Stmt, StmtKind,
};

/// Calls `f(expr, inside, root)` for every expression in `block`, children after their
/// parent. `inside` is `None` at the top level of the file, otherwise what the expression
/// is inside of (`func ready()`, `if`, ...). `root` is true for the whole expression of an
/// expression statement.
pub(crate) fn walk_block<'a>(
    block: &'a Block,
    inside: Option<&str>,
    f: &mut dyn FnMut(&'a Expr, Option<&str>, bool),
) {
    for stmt in block {
        walk_stmt(stmt, inside, f);
    }
}

fn walk_function<'a>(
    func: &'a Function,
    inside: &str,
    f: &mut dyn FnMut(&'a Expr, Option<&str>, bool),
) {
    for p in &func.params {
        if let Some(d) = &p.default {
            walk_expr(d, Some(inside), f);
        }
    }
    walk_block(&func.body, Some(inside), f);
}

/// [`walk_block`] for one statement.
pub(crate) fn walk_stmt<'a>(
    stmt: &'a Stmt,
    inside: Option<&str>,
    f: &mut dyn FnMut(&'a Expr, Option<&str>, bool),
) {
    let nested = |what: &str| inside.map_or_else(|| what.to_owned(), |i| i.to_owned());
    match &stmt.kind {
        StmtKind::Expr(e) => {
            f(e, inside, true);
            walk_children(e, inside, f);
        }
        StmtKind::Assign { targets, values } => {
            for e in targets.iter().chain(values) {
                walk_expr(e, inside, f);
            }
        }
        StmtKind::CompoundAssign { target, value, .. } => {
            walk_expr(target, inside, f);
            walk_expr(value, inside, f);
        }
        StmtKind::Var { value, .. } | StmtKind::Global { value, .. } => {
            if let Some(v) = value {
                walk_expr(v, inside, f);
            }
        }
        StmtKind::Const { value, .. } | StmtKind::Throw(value) => walk_expr(value, inside, f),
        StmtKind::Return(value) => {
            if let Some(v) = value {
                walk_expr(v, inside, f);
            }
        }
        StmtKind::Func { name, func } => {
            walk_function(func, &nested(&format!("func {}()", name.name)), f)
        }
        StmtKind::Handler(h) => {
            let filters: Vec<String> = h.filters.iter().map(|(t, _)| format!("{t:?}")).collect();
            let what = format!(
                "func {}{}({})",
                h.event.name,
                if h.by_class { ".class" } else { "" },
                filters.join(", ")
            );
            walk_function(&h.func, &nested(&what), f);
        }
        StmtKind::Tween { object, values, .. } => {
            walk_expr(object, inside, f);
            for v in values {
                walk_expr(v, inside, f);
            }
        }
        StmtKind::Class(class) => {
            let what = nested(&format!("class {}", class.name.name));
            for m in &class.members {
                match m {
                    ClassMember::Field { value, .. } => {
                        if let Some(v) = value {
                            walk_expr(v, Some(&what), f);
                        }
                    }
                    ClassMember::Const { value, .. } => walk_expr(value, Some(&what), f),
                    ClassMember::Method { func, .. } => walk_function(func, &what, f),
                    ClassMember::Handler(h) => walk_function(&h.func, &what, f),
                    ClassMember::Every(e) => {
                        walk_expr(&e.interval, Some(&what), f);
                        walk_function(&e.body, &what, f);
                    }
                }
            }
        }
        StmtKind::Import { .. }
        | StmtKind::FromImport { .. }
        | StmtKind::Break
        | StmtKind::Continue => {}
        StmtKind::If {
            branches,
            else_body,
        } => {
            let what = nested("if");
            for (cond, body) in branches {
                walk_expr(cond, inside, f);
                walk_block(body, Some(&what), f);
            }
            if let Some(b) = else_body {
                walk_block(b, Some(&what), f);
            }
        }
        StmtKind::While { cond, body } => {
            walk_expr(cond, inside, f);
            walk_block(body, Some(&nested("while")), f);
        }
        StmtKind::Every(e) => {
            walk_expr(&e.interval, inside, f);
            walk_block(&e.body.body, Some(&nested("every")), f);
        }
        StmtKind::For { iterable, body, .. } => {
            walk_expr(iterable, inside, f);
            walk_block(body, Some(&nested("for")), f);
        }
        StmtKind::Try {
            body,
            catch,
            finally,
        } => {
            let what = nested("try");
            walk_block(body, Some(&what), f);
            if let Some(c) = catch {
                walk_block(&c.body, Some(&what), f);
            }
            if let Some(b) = finally {
                walk_block(b, Some(&what), f);
            }
        }
    }
}

/// Calls `f` for `e` and everything inside it.
pub(crate) fn walk_expr<'a>(
    e: &'a Expr,
    inside: Option<&str>,
    f: &mut dyn FnMut(&'a Expr, Option<&str>, bool),
) {
    f(e, inside, false);
    walk_children(e, inside, f);
}

fn walk_children<'a>(
    e: &'a Expr,
    inside: Option<&str>,
    f: &mut dyn FnMut(&'a Expr, Option<&str>, bool),
) {
    match &e.kind {
        ExprKind::Unary { operand, .. } => walk_expr(operand, inside, f),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
            walk_expr(lhs, inside, f);
            walk_expr(rhs, inside, f);
        }
        ExprKind::Is { value, .. } => walk_expr(value, inside, f),
        ExprKind::In {
            value, container, ..
        } => {
            walk_expr(value, inside, f);
            walk_expr(container, inside, f);
        }
        ExprKind::Call { callee, args, .. } => {
            walk_expr(callee, inside, f);
            for a in args {
                walk_expr(a, inside, f);
            }
        }
        ExprKind::Field { object, .. } => walk_expr(object, inside, f),
        ExprKind::Index { object, index } => {
            walk_expr(object, inside, f);
            walk_expr(index, inside, f);
        }
        ExprKind::List(items) => {
            for i in items {
                walk_expr(i, inside, f);
            }
        }
        ExprKind::Map(entries) => {
            for entry in entries {
                if let MapKey::Expr(k) = &entry.key {
                    walk_expr(k, inside, f);
                }
                walk_expr(&entry.value, inside, f);
            }
        }
        ExprKind::FString(parts) => {
            for p in parts {
                if let FStringPart::Expr(x) = p {
                    walk_expr(x, inside, f);
                }
            }
        }
        ExprKind::Func(func) => {
            let what = inside.map_or_else(|| t!(SceneHiddenAFunction), str::to_owned);
            walk_function(func, &what, f);
        }
        ExprKind::Nil
        | ExprKind::Bool(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::Name(_)
        | ExprKind::SelfRef
        | ExprKind::Super(_)
        | ExprKind::Global(_) => {}
    }
}

/// True if a call happens when the statement runs (function literals and declarations do
/// not call anything by being defined).
pub(crate) fn runs_a_call(stmt: &Stmt) -> bool {
    let mut found = false;
    let mut check = |e: &Expr, inside: Option<&str>, _root: bool| {
        if inside.is_none() && matches!(e.kind, ExprKind::Call { .. }) {
            found = true;
        }
    };
    match &stmt.kind {
        StmtKind::Func { .. } | StmtKind::Handler(_) | StmtKind::Class(_) => {}
        _ => walk_stmt(stmt, None, &mut check),
    }
    found
}

/// Every bare name read or written in `stmt` (with the names inside f-strings), outside
/// function bodies when `skip_bodies`.
pub(crate) fn bare_names(stmt: &Stmt, skip_bodies: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut collect = |e: &Expr, inside: Option<&str>, _root: bool| {
        if skip_bodies && inside.is_some() {
            return;
        }
        if let ExprKind::Name(n) = &e.kind {
            out.push(n.clone());
        }
    };
    walk_stmt(stmt, None, &mut collect);
    out
}
