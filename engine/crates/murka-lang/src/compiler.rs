//! Compiler: AST to bytecode (`docs/murkapl.md` §20).
//!
//! One pass over the AST in source order, driving the [`Resolver`] for names. Errors are
//! collected (not fatal), so one compile reports as many problems as possible.
//!
//! Milestone M1 compiles expressions, variables, `if`/`while`, functions and calls. Constructs
//! that parse but belong to later milestones produce a "not supported yet" diagnostic.

use std::collections::HashMap;
use std::rc::Rc;

use crate::ast::*;
use crate::bytecode::{Constant, FunctionProto, Instr, LineTable, ModuleProto};
use crate::diagnostic::{Diagnostic, MAX_ERRORS, limit_errors};
use crate::resolver::{Binding, CompileEnv, ModuleScope, Resolver};
use crate::source::{SourceId, Span};

/// Maximum number of arguments in a call and parameters of a function (`Call(u8)`).
pub const MAX_ARGS: usize = 255;

/// Compiles a parsed module. Returns every error found, sorted by position.
pub fn compile(module: &Module, env: &CompileEnv) -> Result<ModuleProto, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let scope = ModuleScope::collect(module, &mut diagnostics);
    let mut compiler = Compiler {
        source: module.source,
        resolver: Resolver::new(scope, env),
        diagnostics,
        constants: Vec::new(),
        constant_index: HashMap::new(),
        functions: Vec::new(),
        states: vec![FnState::new("<module>".to_owned())],
        depth: 0,
        too_deep: false,
    };
    compiler.compile_block(&module.body);
    let end = module.body.last().map_or(Span::new(1, 1, 1, 1), |s| s.span);
    compiler.emit(Instr::ReturnNil, end);

    let mut diagnostics = compiler.diagnostics;
    if !diagnostics.is_empty() {
        limit_errors(&mut diagnostics);
        return Err(diagnostics);
    }
    let main_state = compiler
        .states
        .pop()
        .unwrap_or_else(|| FnState::new(String::new()));
    let main = FunctionProto {
        name: main_state.name,
        source: module.source,
        arity: 0,
        required: 0,
        local_count: 1,
        code: main_state.code,
        lines: main_state.lines,
        local_names: vec![String::new()],
    };
    Ok(ModuleProto {
        source: module.source,
        main: Rc::new(main),
        functions: compiler.functions,
        constants: compiler.constants,
        module_vars: compiler
            .resolver
            .module
            .vars
            .iter()
            .map(|v| v.name.clone())
            .collect(),
    })
}

#[derive(Hash, PartialEq, Eq)]
enum ConstantKey {
    Int(i64),
    Float(u64),
    Str(String),
}

struct LoopCtx {
    start: usize,
    breaks: Vec<usize>,
}

/// Code being generated for one function.
struct FnState {
    name: String,
    code: Vec<Instr>,
    lines: LineTable,
    loops: Vec<LoopCtx>,
}

impl FnState {
    fn new(name: String) -> Self {
        FnState {
            name,
            code: Vec::new(),
            lines: LineTable::default(),
            loops: Vec::new(),
        }
    }
}

struct Compiler<'e> {
    source: SourceId,
    resolver: Resolver<'e>,
    diagnostics: Vec<Diagnostic>,
    constants: Vec<Constant>,
    constant_index: HashMap<ConstantKey, u32>,
    functions: Vec<Rc<FunctionProto>>,
    /// Functions being compiled, innermost last; `states[0]` is the module's top-level code.
    states: Vec<FnState>,
    /// Current recursion depth over statements and expressions.
    depth: u32,
    /// Set once the tree was found to be nested more than [`MAX_NESTING`] levels; the rest of
    /// the module is skipped. A parsed file never gets here, but other front-ends could build
    /// any tree, and the compiler must not overflow the stack on one.
    too_deep: bool,
}

impl Compiler<'_> {
    // ---- emission ---------------------------------------------------------------------------

    fn state(&mut self) -> &mut FnState {
        // `states` always holds at least the module state while compiling.
        let last = self.states.len() - 1;
        &mut self.states[last]
    }

    fn emit(&mut self, instr: Instr, span: Span) -> usize {
        let state = self.state();
        let at = state.code.len();
        state.lines.push(at as u32, span);
        state.code.push(instr);
        at
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        // One more than the cap is kept, so `limit_errors` can tell that errors were dropped.
        if self.diagnostics.len() > MAX_ERRORS {
            return;
        }
        self.diagnostics
            .push(Diagnostic::error(self.source, span, message));
    }

    fn unsupported(&mut self, span: Span, what: &str, milestone: &str) {
        self.error(
            span,
            format!("{what} not supported yet (planned for milestone {milestone})"),
        );
    }

    /// Offset from the instruction after `from` to `to`.
    fn jump_offset(&mut self, from: usize, to: usize, span: Span) -> i32 {
        let offset = to as i64 - (from as i64 + 1);
        match i32::try_from(offset) {
            Ok(o) => o,
            Err(_) => {
                self.error(span, "function is too large to compile");
                0
            }
        }
    }

    /// Points the jump at `at` to the current end of the code.
    fn patch_jump(&mut self, at: usize, span: Span) {
        let target = self.state().code.len();
        let offset = self.jump_offset(at, target, span);
        let code = &mut self.state().code;
        code[at] = match code[at] {
            Instr::Jump(_) => Instr::Jump(offset),
            Instr::JumpIfFalse(_) => Instr::JumpIfFalse(offset),
            Instr::JumpIfFalseKeep(_) => Instr::JumpIfFalseKeep(offset),
            Instr::JumpIfTrueKeep(_) => Instr::JumpIfTrueKeep(offset),
            Instr::DefaultArg(param, _) => Instr::DefaultArg(param, offset),
            other => other,
        };
    }

    fn emit_loop(&mut self, start: usize, span: Span) {
        let from = self.state().code.len();
        let offset = self.jump_offset(from, start, span);
        self.emit(Instr::Jump(offset), span);
    }

    fn constant(&mut self, key: ConstantKey, value: Constant) -> u32 {
        if let Some(&i) = self.constant_index.get(&key) {
            return i;
        }
        let i = u32::try_from(self.constants.len()).unwrap_or(u32::MAX);
        self.constants.push(value);
        self.constant_index.insert(key, i);
        i
    }

    // ---- statements -------------------------------------------------------------------------

    fn compile_block(&mut self, block: &[Stmt]) {
        for stmt in block {
            self.compile_stmt(stmt);
        }
    }

    /// Enters one level of the tree; false (and one error) if it is nested too deeply.
    fn enter(&mut self, span: Span) -> bool {
        if self.too_deep {
            return false;
        }
        if self.depth >= MAX_NESTING {
            self.too_deep = true;
            self.error(
                span,
                format!("expression or block is nested too deeply (limit {MAX_NESTING})"),
            );
            return false;
        }
        self.depth += 1;
        true
    }

    fn compile_stmt(&mut self, stmt: &Stmt) {
        if self.enter(stmt.span) {
            self.compile_stmt_inner(stmt);
            self.depth -= 1;
        }
    }

    fn compile_expr(&mut self, expr: &Expr) {
        if self.enter(expr.span) {
            self.compile_expr_inner(expr);
            self.depth -= 1;
        }
    }

    fn compile_stmt_inner(&mut self, stmt: &Stmt) {
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Expr(e) => {
                self.compile_expr(e);
                self.emit(Instr::Pop, span);
            }
            StmtKind::Assign { targets, values } => self.compile_assign(targets, values),
            StmtKind::CompoundAssign { target, op, value } => {
                self.compile_compound_assign(target, *op, value, span)
            }
            StmtKind::Var { name, ty, value } => {
                if let Some(ty) = ty {
                    self.unsupported(ty.span, "type-locked variables are", "M3");
                }
                match value {
                    Some(v) => self.compile_expr(v),
                    None => {
                        self.emit(Instr::Nil, span);
                    }
                }
                self.declare_and_store(name, false, span);
            }
            StmtKind::Const { name, ty, value } => {
                if let Some(ty) = ty {
                    self.unsupported(ty.span, "type-locked constants are", "M3");
                }
                self.compile_expr(value);
                self.declare_and_store(name, true, span);
            }
            StmtKind::Func { name, func } => {
                // Declared before the body is compiled, so the function can refer to itself
                // (a nested function does that through a closure, M2).
                let slot = if self.resolver.in_function() {
                    match self.resolver.declare_local(&name.name, false) {
                        Ok(slot) => Some(slot),
                        Err(message) => {
                            self.error(name.span, message);
                            None
                        }
                    }
                } else {
                    None
                };
                let index = self.compile_function(name.name.clone(), func);
                self.emit(Instr::Closure(index), span);
                match slot {
                    Some(slot) => {
                        self.emit(Instr::SetLocal(slot), span);
                    }
                    None if self.resolver.in_function() => {
                        self.emit(Instr::Pop, span);
                    }
                    None => self.store_module(&name.name, name.span, span),
                }
            }
            StmtKind::Class(class) => self.unsupported(class.name.span, "classes are", "M3"),
            StmtKind::Import { .. } | StmtKind::FromImport { .. } => {
                self.unsupported(span, "imports are", "M4")
            }
            StmtKind::If {
                branches,
                else_body,
            } => self.compile_if(branches, else_body.as_deref(), span),
            StmtKind::While { cond, body } => {
                let start = self.state().code.len();
                self.compile_expr(cond);
                let exit = self.emit(Instr::JumpIfFalse(0), cond.span);
                self.state().loops.push(LoopCtx {
                    start,
                    breaks: Vec::new(),
                });
                self.compile_block(body);
                self.emit_loop(start, span);
                self.patch_jump(exit, span);
                if let Some(ctx) = self.state().loops.pop() {
                    for at in ctx.breaks {
                        self.patch_jump(at, span);
                    }
                }
            }
            StmtKind::For { .. } => self.unsupported(span, "'for' loops are", "M2"),
            StmtKind::Try { .. } => self.unsupported(span, "'try' blocks are", "M3"),
            StmtKind::Throw(_) => self.unsupported(span, "'throw' is", "M3"),
            StmtKind::Return(value) => {
                if !self.resolver.in_function() {
                    self.error(span, "'return' outside a function");
                    return;
                }
                match value {
                    Some(v) => {
                        self.compile_expr(v);
                        self.emit(Instr::Return, span);
                    }
                    None => {
                        self.emit(Instr::ReturnNil, span);
                    }
                }
            }
            StmtKind::Break => {
                if self.state().loops.is_empty() {
                    self.error(span, "'break' outside a loop");
                    return;
                }
                let at = self.emit(Instr::Jump(0), span);
                if let Some(ctx) = self.state().loops.last_mut() {
                    ctx.breaks.push(at);
                }
            }
            StmtKind::Continue => match self.state().loops.last().map(|l| l.start) {
                Some(start) => self.emit_loop(start, span),
                None => self.error(span, "'continue' outside a loop"),
            },
        }
    }

    fn compile_if(&mut self, branches: &[(Expr, Block)], else_body: Option<&[Stmt]>, span: Span) {
        let mut end_jumps = Vec::new();
        for (i, (cond, body)) in branches.iter().enumerate() {
            self.compile_expr(cond);
            let next = self.emit(Instr::JumpIfFalse(0), cond.span);
            self.compile_block(body);
            let is_last = i + 1 == branches.len() && else_body.is_none();
            if !is_last {
                end_jumps.push(self.emit(Instr::Jump(0), span));
            }
            self.patch_jump(next, span);
        }
        if let Some(body) = else_body {
            self.compile_block(body);
        }
        for at in end_jumps {
            self.patch_jump(at, span);
        }
    }

    /// `var`/`const`: the value is on the stack; declare the name and store it.
    fn declare_and_store(&mut self, name: &Ident, is_const: bool, span: Span) {
        if self.resolver.in_function() {
            match self.resolver.declare_local(&name.name, is_const) {
                Ok(slot) => {
                    self.emit(Instr::SetLocal(slot), span);
                }
                Err(message) => {
                    self.error(name.span, message);
                    self.emit(Instr::Pop, span);
                }
            }
        } else {
            self.store_module(&name.name, name.span, span);
        }
    }

    /// Stores the top of the stack into a module variable collected by the resolver.
    fn store_module(&mut self, name: &str, name_span: Span, span: Span) {
        match self.resolver.module.lookup(name) {
            Some((index, _)) => {
                self.emit(Instr::SetModule(index), span);
            }
            None => {
                self.error(
                    name_span,
                    format!("internal error: '{name}' was not collected"),
                );
            }
        }
    }

    fn compile_assign(&mut self, targets: &[Expr], values: &[Expr]) {
        for target in targets {
            if !matches!(target.kind, ExprKind::Name(_)) {
                self.unsupported_target(target);
                return;
            }
        }
        // All right-hand values are evaluated before any store (§7.1).
        for value in values {
            self.compile_expr(value);
        }
        // The values are on the stack, the last one on top, so the stores run right to left.
        // For a repeated target only the rightmost store counts (`a, a = 1, 2` gives 2, as
        // if the stores ran left to right): the others just drop their value.
        for (i, target) in targets.iter().enumerate().rev() {
            if let ExprKind::Name(name) = &target.kind {
                let repeated = targets[i + 1..]
                    .iter()
                    .any(|t| matches!(&t.kind, ExprKind::Name(n) if n == name));
                if repeated {
                    self.emit(Instr::Pop, target.span);
                } else {
                    self.store_name(name, target.span);
                }
            }
        }
    }

    fn unsupported_target(&mut self, target: &Expr) {
        match target.kind {
            ExprKind::Field { .. } => self.unsupported(target.span, "assigning to fields is", "M3"),
            _ => self.unsupported(target.span, "assigning to an index is", "M2"),
        }
    }

    fn store_name(&mut self, name: &str, span: Span) {
        match self.resolver.resolve_assign(name) {
            Ok(Binding::Local(slot)) => {
                self.emit(Instr::SetLocal(slot), span);
            }
            Ok(Binding::Module(index)) => {
                self.emit(Instr::SetModule(index), span);
            }
            Ok(Binding::Enclosing) => self.enclosing_error(name, span),
            Ok(Binding::Prelude(_)) => self.error(
                span,
                format!("internal error: cannot store to prelude '{name}'"),
            ),
            Err(message) => self.error(span, message),
        }
    }

    fn enclosing_error(&mut self, name: &str, span: Span) {
        self.error(
            span,
            format!(
                "'{name}' belongs to an enclosing function; using it here needs closures, \
                 which are not supported yet (planned for milestone M2)"
            ),
        );
    }

    fn compile_compound_assign(&mut self, target: &Expr, op: BinaryOp, value: &Expr, span: Span) {
        let ExprKind::Name(name) = &target.kind else {
            self.unsupported_target(target);
            return;
        };
        if !self.compile_name(name, target.span) {
            return;
        }
        self.compile_expr(value);
        self.emit(binary_instr(op), span);
        self.store_name(name, target.span);
    }

    // ---- functions --------------------------------------------------------------------------

    /// Compiles a function body into a new prototype and returns its index.
    fn compile_function(&mut self, name: String, func: &Function) -> u32 {
        self.resolver.begin_function();
        self.states.push(FnState::new(name));
        if func.params.len() > MAX_ARGS {
            self.error(
                func.span,
                format!("a function can have at most {MAX_ARGS} parameters"),
            );
        }
        let mut required: u16 = 0;
        let mut seen_default = false;
        let mut slots = Vec::with_capacity(func.params.len());
        for param in &func.params {
            if let Some(ty) = &param.ty {
                self.unsupported(ty.span, "type-locked parameters are", "M3");
            }
            match self.resolver.declare_local(&param.name.name, false) {
                Ok(slot) => slots.push(slot),
                Err(_) => {
                    self.error(
                        param.name.span,
                        format!("duplicate parameter '{}'", param.name.name),
                    );
                    slots.push(0);
                }
            }
            if param.default.is_some() {
                seen_default = true;
            } else if seen_default {
                self.error(
                    param.name.span,
                    format!(
                        "parameter '{}' needs a default value because an earlier parameter has one",
                        param.name.name
                    ),
                );
            } else {
                required = required.saturating_add(1);
            }
        }
        // Prologue: defaults are evaluated on each call, only for missing arguments (§8).
        for (i, param) in func.params.iter().enumerate() {
            if let Some(default) = &param.default {
                let index = u16::try_from(i).unwrap_or(u16::MAX);
                let at = self.emit(Instr::DefaultArg(index, 0), default.span);
                self.compile_expr(default);
                self.emit(Instr::SetLocal(slots[i]), default.span);
                self.patch_jump(at, default.span);
            }
        }
        self.compile_block(&func.body);
        let end = Span::new(
            func.span.end_line,
            func.span.end_col.saturating_sub(3),
            func.span.end_line,
            func.span.end_col,
        );
        self.emit(Instr::ReturnNil, end);

        let state = self
            .states
            .pop()
            .unwrap_or_else(|| FnState::new(String::new()));
        let scope = self.resolver.end_function();
        let local_names = scope.map(|s| s.slot_names).unwrap_or_default();
        let proto = FunctionProto {
            name: state.name,
            source: self.source,
            arity: u16::try_from(func.params.len()).unwrap_or(u16::MAX),
            required,
            local_count: u16::try_from(local_names.len()).unwrap_or(u16::MAX),
            code: state.code,
            lines: state.lines,
            local_names,
        };
        let index = u32::try_from(self.functions.len()).unwrap_or(u32::MAX);
        self.functions.push(Rc::new(proto));
        index
    }

    // ---- expressions ------------------------------------------------------------------------

    /// Emits a read of `name`. Returns false (after reporting) if it cannot be resolved.
    fn compile_name(&mut self, name: &str, span: Span) -> bool {
        match self.resolver.resolve_read(name) {
            Some(Binding::Local(slot)) => {
                self.emit(Instr::GetLocal(slot), span);
                true
            }
            Some(Binding::Module(index)) => {
                self.emit(Instr::GetModule(index), span);
                true
            }
            Some(Binding::Prelude(index)) => {
                self.emit(Instr::GetPrelude(index), span);
                true
            }
            Some(Binding::Enclosing) => {
                self.enclosing_error(name, span);
                false
            }
            None => {
                let message = match self.resolver.suggest(name) {
                    Some(s) => format!("undefined name '{name}' (did you mean '{s}'?)"),
                    None => format!("undefined name '{name}'"),
                };
                self.error(span, message);
                false
            }
        }
    }

    fn compile_expr_inner(&mut self, expr: &Expr) {
        let span = expr.span;
        match &expr.kind {
            ExprKind::Nil => {
                self.emit(Instr::Nil, span);
            }
            ExprKind::Bool(true) => {
                self.emit(Instr::True, span);
            }
            ExprKind::Bool(false) => {
                self.emit(Instr::False, span);
            }
            ExprKind::Int(n) => {
                let instr = match i32::try_from(*n) {
                    Ok(small) => Instr::SmallInt(small),
                    Err(_) => Instr::Const(self.constant(ConstantKey::Int(*n), Constant::Int(*n))),
                };
                self.emit(instr, span);
            }
            ExprKind::Float(f) => {
                let i = self.constant(ConstantKey::Float(f.to_bits()), Constant::Float(*f));
                self.emit(Instr::Const(i), span);
            }
            ExprKind::Str(s) => {
                let i = self.constant(ConstantKey::Str(s.clone()), Constant::Str(s.clone()));
                self.emit(Instr::Const(i), span);
            }
            ExprKind::Name(name) => {
                self.compile_name(name, span);
            }
            ExprKind::Func(func) => {
                let index = self.compile_function("<anonymous>".to_owned(), func);
                self.emit(Instr::Closure(index), span);
            }
            ExprKind::Unary { op, operand } => {
                self.compile_expr(operand);
                let instr = match op {
                    UnaryOp::Neg => Instr::Neg,
                    UnaryOp::BitNot => Instr::BitNot,
                    UnaryOp::Not => Instr::Not,
                };
                self.emit(instr, span);
            }
            ExprKind::Binary { .. } => {
                // Left-leaning chains (`a + b + c + ...`) are walked in a loop, so a long sum
                // does not need one stack frame per term.
                let mut chain = Vec::new();
                let mut first = expr;
                while let ExprKind::Binary { op, lhs, rhs } = &first.kind {
                    chain.push((*op, &**rhs, first.span));
                    first = lhs;
                }
                self.compile_expr(first);
                for (op, rhs, span) in chain.into_iter().rev() {
                    self.compile_expr(rhs);
                    self.emit(binary_instr(op), span);
                }
            }
            ExprKind::Logical { op, lhs, rhs } => {
                self.compile_expr(lhs);
                let jump = match op {
                    LogicalOp::And => Instr::JumpIfFalseKeep(0),
                    LogicalOp::Or => Instr::JumpIfTrueKeep(0),
                };
                let at = self.emit(jump, span);
                self.compile_expr(rhs);
                self.patch_jump(at, span);
            }
            ExprKind::Call { callee, args } => {
                if args.len() > MAX_ARGS {
                    self.error(
                        span,
                        format!("a call can pass at most {MAX_ARGS} arguments"),
                    );
                    return;
                }
                self.compile_expr(callee);
                for arg in args {
                    self.compile_expr(arg);
                }
                self.emit(Instr::Call(args.len() as u8), span);
            }
            ExprKind::FString(_) => self.unsupported(span, "f-strings are", "M2"),
            ExprKind::List(_) => self.unsupported(span, "lists are", "M2"),
            ExprKind::Map(_) => self.unsupported(span, "maps are", "M2"),
            ExprKind::Index { .. } => self.unsupported(span, "indexing is", "M2"),
            ExprKind::In { .. } => self.unsupported(span, "'in' is", "M2"),
            ExprKind::Field { .. } => {
                self.unsupported(span, "fields and methods ('.') are", "M2-M4")
            }
            ExprKind::SelfRef => self.unsupported(span, "'self' (classes) is", "M3"),
            ExprKind::Super(_) => self.unsupported(span, "'super' (classes) is", "M3"),
            ExprKind::Is { .. } => self.unsupported(span, "'is' is", "M3"),
        }
    }
}

fn binary_instr(op: BinaryOp) -> Instr {
    match op {
        BinaryOp::Add => Instr::Add,
        BinaryOp::Sub => Instr::Sub,
        BinaryOp::Mul => Instr::Mul,
        BinaryOp::Div => Instr::Div,
        BinaryOp::IDiv => Instr::IDiv,
        BinaryOp::Mod => Instr::Mod,
        BinaryOp::Pow => Instr::Pow,
        BinaryOp::BitAnd => Instr::BitAnd,
        BinaryOp::BitOr => Instr::BitOr,
        BinaryOp::BitXor => Instr::BitXor,
        BinaryOp::Shl => Instr::Shl,
        BinaryOp::Shr => Instr::Shr,
        BinaryOp::Eq => Instr::Eq,
        BinaryOp::Ne => Instr::Ne,
        BinaryOp::Lt => Instr::Lt,
        BinaryOp::Le => Instr::Le,
        BinaryOp::Gt => Instr::Gt,
        BinaryOp::Ge => Instr::Ge,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn env() -> CompileEnv {
        CompileEnv::new(["print", "len"])
    }

    fn compile_ok(text: &str) -> ModuleProto {
        let module = parse(SourceId(0), text).unwrap();
        match compile(&module, &env()) {
            Ok(m) => m,
            Err(d) => panic!("unexpected errors: {d:?}"),
        }
    }

    fn errors(text: &str) -> Vec<(u32, String)> {
        let module = parse(SourceId(0), text).unwrap();
        match compile(&module, &env()) {
            Ok(m) => panic!("expected errors, got\n{}", m.disassemble()),
            Err(d) => d.into_iter().map(|d| (d.loc.line, d.message)).collect(),
        }
    }

    #[test]
    fn module_code_uses_module_variables() {
        let m = compile_ok("x = 1\ny = x + 2.5\nprint(y)");
        assert_eq!(m.module_vars, vec!["x", "y"]);
        assert_eq!(
            m.main.code,
            vec![
                Instr::SmallInt(1),
                Instr::SetModule(0),
                Instr::GetModule(0),
                Instr::Const(0),
                Instr::Add,
                Instr::SetModule(1),
                Instr::GetPrelude(0),
                Instr::GetModule(1),
                Instr::Call(1),
                Instr::Pop,
                Instr::ReturnNil,
            ]
        );
        assert_eq!(m.constants, vec![Constant::Float(2.5)]);
    }

    #[test]
    fn function_locals_and_defaults() {
        let m = compile_ok("func f(a, b = a)\n  c = a + b\n  return c\nend");
        let f = &m.functions[0];
        assert_eq!((f.arity, f.required, f.local_count), (2, 1, 4));
        assert_eq!(f.local_names, vec!["", "a", "b", "c"]);
        assert_eq!(
            f.code,
            vec![
                Instr::DefaultArg(1, 2),
                Instr::GetLocal(1),
                Instr::SetLocal(2),
                Instr::GetLocal(1),
                Instr::GetLocal(2),
                Instr::Add,
                Instr::SetLocal(3),
                Instr::GetLocal(3),
                Instr::Return,
                Instr::ReturnNil,
            ]
        );
    }

    #[test]
    fn control_flow_jumps() {
        let m = compile_ok("i = 0\nwhile i < 3 do\n  if i == 1 then break end\n  i += 1\nend");
        let code = &m.main.code;
        // The backward jump of the loop goes to the condition at instruction 2.
        let back = code
            .iter()
            .enumerate()
            .find_map(|(at, i)| match i {
                Instr::Jump(o) if *o < 0 => Some(at as i64 + 1 + i64::from(*o)),
                _ => None,
            })
            .unwrap();
        assert_eq!(back, 2);
        let listing = m.disassemble();
        assert!(listing.contains("JumpIfFalse"), "{listing}");
    }

    #[test]
    fn constants_are_deduplicated() {
        let m = compile_ok("a = \"s\"\nb = \"s\"\nc = 10000000000\nd = 10000000000");
        assert_eq!(
            m.constants,
            vec![Constant::Str("s".into()), Constant::Int(10_000_000_000)]
        );
    }

    #[test]
    fn name_errors() {
        assert_eq!(
            errors("speed = 1\nprint(spead)"),
            vec![(
                2,
                "undefined name 'spead' (did you mean 'speed'?)".to_owned()
            )]
        );
        assert_eq!(
            errors("func f()\n  print(later)\n  later = 1\nend"),
            vec![(2, "undefined name 'later'".to_owned())]
        );
        assert_eq!(
            errors("const K = 1\nK = 2"),
            vec![(2, "cannot assign to constant 'K'".to_owned())]
        );
        assert_eq!(
            errors("func f()\n  var a = 1\n  var a = 2\nend"),
            vec![(3, "'a' is already declared in this function".to_owned())]
        );
        assert_eq!(
            errors("func f(a, a) end"),
            vec![(1, "duplicate parameter 'a'".to_owned())]
        );
        assert_eq!(
            errors("func f(a = 1, b) end"),
            vec![(
                1,
                "parameter 'b' needs a default value because an earlier parameter has one"
                    .to_owned()
            )]
        );
    }

    #[test]
    fn misplaced_control_flow() {
        assert_eq!(
            errors("break\ncontinue\nreturn 1"),
            vec![
                (1, "'break' outside a loop".to_owned()),
                (2, "'continue' outside a loop".to_owned()),
                (3, "'return' outside a function".to_owned()),
            ]
        );
    }

    #[test]
    fn later_milestones_are_reported() {
        let errs = errors("x = [1]\nfor i in x do end\nclass A end\nimport \"m\"");
        assert_eq!(
            errs,
            vec![
                (
                    1,
                    "lists are not supported yet (planned for milestone M2)".to_owned()
                ),
                (
                    2,
                    "'for' loops are not supported yet (planned for milestone M2)".to_owned()
                ),
                (
                    3,
                    "classes are not supported yet (planned for milestone M3)".to_owned()
                ),
                (
                    4,
                    "imports are not supported yet (planned for milestone M4)".to_owned()
                ),
            ]
        );
        assert_eq!(
            errors("func outer()\n  n = 1\n  func inner() return n end\nend"),
            vec![(
                3,
                "'n' belongs to an enclosing function; using it here needs closures, which are \
                 not supported yet (planned for milestone M2)"
                    .to_owned()
            )]
        );
    }
}
