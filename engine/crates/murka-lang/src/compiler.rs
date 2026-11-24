//! Compiler: AST to bytecode (`docs/murkapl.md` §20).
//!
//! One pass over the AST in source order, driving the [`Resolver`] for names. Errors are
//! collected (not fatal), so one compile reports as many problems as possible.
//!
//! Milestones M1 and M2 compile expressions, variables, `if`/`while`/`for`, functions and
//! closures, calls, lists, maps, f-strings, indexing and built-in methods. Constructs that
//! parse but belong to later milestones (classes, `try`, imports, type locks) produce a
//! "not supported yet" diagnostic.

use std::collections::HashMap;
use std::rc::Rc;

use crate::ast::*;
use crate::bytecode::{Constant, FunctionProto, Instr, LineTable, ModuleProto};
use crate::diagnostic::{Diagnostic, MAX_ERRORS, limit_errors};
use crate::resolver::LocalVar;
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
    // Top-level code has locals too: `for` variables and hidden slots.
    let local_names = compiler.resolver.main_scope().slot_names.clone();
    let main = FunctionProto {
        name: main_state.name,
        source: module.source,
        arity: 0,
        required: 0,
        local_count: u16::try_from(local_names.len()).unwrap_or(u16::MAX),
        code: main_state.code,
        lines: main_state.lines,
        local_names,
        upvalues: Vec::new(),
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
    /// Where `continue` jumps (backward).
    start: usize,
    breaks: Vec<usize>,
    /// `for` variables whose upvalues must be closed when an iteration ends, also through
    /// `break` and `continue` (§21.2).
    close_slots: Vec<u16>,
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
            Instr::IterNext(slot, _) => Instr::IterNext(slot, offset),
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

    fn string_constant(&mut self, text: &str) -> u32 {
        self.constant(
            ConstantKey::Str(text.to_owned()),
            Constant::Str(text.to_owned()),
        )
    }

    /// A count operand (`NewList`, `BuildString`, ...); reports absurdly large literals.
    fn count_operand(&mut self, n: usize, span: Span) -> u32 {
        u32::try_from(n).unwrap_or_else(|_| {
            self.error(span, "literal has too many elements");
            0
        })
    }

    /// Temporary slot `i` of the current statement (see `Resolver::temp_slot`).
    fn temp(&mut self, i: usize, span: Span) -> Option<u16> {
        let result = self.resolver.temp_slot(i);
        self.check(result, span)
    }

    /// Reports a resolver error at `span`; returns the value if there was none.
    fn check<T>(&mut self, result: Result<T, String>, span: Span) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(message) => {
                self.error(span, message);
                None
            }
        }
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
                    close_slots: Vec::new(),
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
            StmtKind::For {
                vars,
                iterable,
                body,
            } => self.compile_for(vars, iterable, body, span),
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
                let Some(close) = self.state().loops.last().map(|l| l.close_slots.clone()) else {
                    self.error(span, "'break' outside a loop");
                    return;
                };
                for slot in close {
                    self.emit(Instr::CloseUpvalue(slot), span);
                }
                let at = self.emit(Instr::Jump(0), span);
                if let Some(ctx) = self.state().loops.last_mut() {
                    ctx.breaks.push(at);
                }
            }
            StmtKind::Continue => {
                let Some((start, close)) = self
                    .state()
                    .loops
                    .last()
                    .map(|l| (l.start, l.close_slots.clone()))
                else {
                    self.error(span, "'continue' outside a loop");
                    return;
                };
                for slot in close {
                    self.emit(Instr::CloseUpvalue(slot), span);
                }
                self.emit_loop(start, span);
            }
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

    /// `for a[, b] in iterable do body end` (§7.4). The loop variables are block-scoped and
    /// fresh for every iteration: their upvalues are closed when an iteration ends.
    fn compile_for(&mut self, vars: &[Ident], iterable: &Expr, body: &[Stmt], span: Span) {
        if vars.len() == 2 && vars[0].name == vars[1].name {
            self.error(
                vars[1].span,
                format!("duplicate loop variable '{}'", vars[1].name),
            );
            return;
        }
        // The iterable is evaluated before the loop variables exist (`for i in i` reads the
        // outer `i`).
        self.compile_expr(iterable);
        self.emit(Instr::IterInit(vars.len() as u8), iterable.span);
        let result = self.resolver.hidden_slot("(for)");
        let Some(iter_slot) = self.check(result, span) else {
            return;
        };
        self.emit(Instr::SetLocal(iter_slot), span);
        let mut declared: Vec<(String, u16, Option<LocalVar>)> = Vec::new();
        for var in vars {
            let result = self.resolver.declare_block_local(&var.name);
            if let Some((slot, previous)) = self.check(result, var.span) {
                declared.push((var.name.clone(), slot, previous));
            }
        }
        let close_slots: Vec<u16> = declared.iter().map(|d| d.1).collect();
        let start = self.state().code.len();
        // Errors while advancing (a map changed) point at the iterable in the header.
        let next = self.emit(Instr::IterNext(iter_slot, 0), iterable.span);
        for &slot in close_slots.iter().rev() {
            self.emit(Instr::SetLocal(slot), span);
        }
        self.state().loops.push(LoopCtx {
            start,
            breaks: Vec::new(),
            close_slots: close_slots.clone(),
        });
        self.compile_block(body);
        for &slot in &close_slots {
            self.emit(Instr::CloseUpvalue(slot), span);
        }
        self.emit_loop(start, span);
        self.patch_jump(next, span);
        if let Some(ctx) = self.state().loops.pop() {
            for at in ctx.breaks {
                self.patch_jump(at, span);
            }
        }
        // Release the iterator, and with it the container, once the loop is over.
        self.emit(Instr::Nil, span);
        self.emit(Instr::SetLocal(iter_slot), span);
        for (name, _, previous) in declared.into_iter().rev() {
            self.resolver.end_block_local(&name, previous);
        }
    }

    fn compile_assign(&mut self, targets: &[Expr], values: &[Expr]) {
        if targets.len() == 1 && values.len() == 1 {
            // The right-hand side is evaluated first, then the target's object and index.
            self.compile_expr(&values[0]);
            self.store_target(&targets[0]);
            return;
        }
        if targets.iter().all(|t| matches!(t.kind, ExprKind::Name(_))) {
            self.compile_parallel_names(targets, values);
            return;
        }
        // All right-hand values are evaluated before any store (§7.1). They go to temporary
        // slots, then the stores run left to right, evaluating each target as they go.
        for value in values {
            self.compile_expr(value);
        }
        let mut temps = Vec::with_capacity(values.len());
        for (i, value) in values.iter().enumerate() {
            match self.temp(i, value.span) {
                Some(slot) => temps.push(slot),
                None => return,
            }
        }
        for (&slot, value) in temps.iter().zip(values).rev() {
            self.emit(Instr::SetLocal(slot), value.span);
        }
        for (&slot, target) in temps.iter().zip(targets) {
            self.emit(Instr::GetLocal(slot), target.span);
            self.store_target(target);
        }
    }

    fn compile_parallel_names(&mut self, targets: &[Expr], values: &[Expr]) {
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

    /// Stores the value on top of the stack into `target`.
    fn store_target(&mut self, target: &Expr) {
        match &target.kind {
            ExprKind::Name(name) => self.store_name(name, target.span),
            ExprKind::Index { object, index } => {
                self.compile_expr(object);
                self.compile_expr(index);
                self.emit(Instr::SetIndex, target.span);
            }
            ExprKind::Field { object, name } => {
                self.compile_expr(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::SetField(k), target.span);
            }
            // The parser only accepts the forms above.
            _ => self.error(target.span, "internal error: invalid assignment target"),
        }
    }

    fn store_name(&mut self, name: &str, span: Span) {
        match self.resolver.resolve_assign(name) {
            Ok(Binding::Local(slot)) => {
                self.emit(Instr::SetLocal(slot), span);
            }
            Ok(Binding::Upvalue(index)) => {
                self.emit(Instr::SetUpvalue(index), span);
            }
            Ok(Binding::Module(index)) => {
                self.emit(Instr::SetModule(index), span);
            }
            Ok(Binding::Prelude(_)) => self.error(
                span,
                format!("internal error: cannot store to prelude '{name}'"),
            ),
            Err(message) => self.error(span, message),
        }
    }

    fn compile_compound_assign(&mut self, target: &Expr, op: BinaryOp, value: &Expr, span: Span) {
        match &target.kind {
            ExprKind::Name(name) => {
                if !self.compile_name(name, target.span) {
                    return;
                }
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.store_name(name, target.span);
            }
            // The object and the index are evaluated once (§7.1) and kept in temporaries.
            ExprKind::Index { object, index } => {
                let (Some(t_obj), Some(t_idx)) = (self.temp(0, span), self.temp(1, span)) else {
                    return;
                };
                self.compile_expr(object);
                self.emit(Instr::SetLocal(t_obj), object.span);
                self.compile_expr(index);
                self.emit(Instr::SetLocal(t_idx), index.span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetLocal(t_idx), target.span);
                self.emit(Instr::GetIndex, target.span);
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetLocal(t_idx), target.span);
                self.emit(Instr::SetIndex, target.span);
            }
            ExprKind::Field { object, name } => {
                let Some(t_obj) = self.temp(0, span) else {
                    return;
                };
                let k = self.string_constant(&name.name);
                self.compile_expr(object);
                self.emit(Instr::SetLocal(t_obj), object.span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::GetField(k), target.span);
                self.compile_expr(value);
                self.emit(binary_instr(op), span);
                self.emit(Instr::GetLocal(t_obj), target.span);
                self.emit(Instr::SetField(k), target.span);
            }
            _ => self.error(target.span, "internal error: invalid assignment target"),
        }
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
        let (local_names, upvalues) = match self.resolver.end_function() {
            Some(scope) => (scope.slot_names, scope.upvalues),
            None => (Vec::new(), Vec::new()),
        };
        let proto = FunctionProto {
            name: state.name,
            source: self.source,
            arity: u16::try_from(func.params.len()).unwrap_or(u16::MAX),
            required,
            local_count: u16::try_from(local_names.len()).unwrap_or(u16::MAX),
            code: state.code,
            lines: state.lines,
            local_names,
            upvalues,
        };
        let index = u32::try_from(self.functions.len()).unwrap_or(u32::MAX);
        self.functions.push(Rc::new(proto));
        index
    }

    // ---- expressions ------------------------------------------------------------------------

    /// Emits a read of `name`. Returns false (after reporting) if it cannot be resolved.
    fn compile_name(&mut self, name: &str, span: Span) -> bool {
        let result = self.resolver.resolve_read(name);
        let Some(binding) = self.check(result, span) else {
            return false;
        };
        match binding {
            Some(Binding::Local(slot)) => {
                self.emit(Instr::GetLocal(slot), span);
                true
            }
            Some(Binding::Upvalue(index)) => {
                self.emit(Instr::GetUpvalue(index), span);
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
                // `obj.name(args)` calls the method directly, without a bound method value.
                if let ExprKind::Field { object, name } = &callee.kind {
                    self.compile_expr(object);
                    for arg in args {
                        self.compile_expr(arg);
                    }
                    let k = self.string_constant(&name.name);
                    self.emit(Instr::Invoke(k, args.len() as u8), span);
                    return;
                }
                self.compile_expr(callee);
                for arg in args {
                    self.compile_expr(arg);
                }
                self.emit(Instr::Call(args.len() as u8), span);
            }
            ExprKind::FString(parts) => {
                for part in parts {
                    match part {
                        FStringPart::Text(text) => {
                            let k = self.string_constant(text);
                            self.emit(Instr::Const(k), span);
                        }
                        FStringPart::Expr(e) => self.compile_expr(e),
                    }
                }
                let n = self.count_operand(parts.len(), span);
                self.emit(Instr::BuildString(n), span);
            }
            ExprKind::List(items) => {
                for item in items {
                    self.compile_expr(item);
                }
                let n = self.count_operand(items.len(), span);
                self.emit(Instr::NewList(n), span);
            }
            ExprKind::Map(entries) => {
                for entry in entries {
                    match &entry.key {
                        MapKey::Str(text, key_span) => {
                            let k = self.string_constant(text);
                            self.emit(Instr::Const(k), *key_span);
                        }
                        MapKey::Expr(e) => self.compile_expr(e),
                    }
                    self.compile_expr(&entry.value);
                }
                let n = self.count_operand(entries.len(), span);
                self.emit(Instr::NewMap(n), span);
            }
            ExprKind::Index { object, index } => {
                self.compile_expr(object);
                self.compile_expr(index);
                self.emit(Instr::GetIndex, span);
            }
            ExprKind::In {
                value,
                container,
                negated,
            } => {
                self.compile_expr(value);
                self.compile_expr(container);
                self.emit(Instr::In, span);
                if *negated {
                    self.emit(Instr::Not, span);
                }
            }
            ExprKind::Field { object, name } => {
                self.compile_expr(object);
                let k = self.string_constant(&name.name);
                self.emit(Instr::GetField(k), span);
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
    use crate::bytecode::UpvalueDesc;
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
        let errs = errors("x = [1]\nfor i in x do end\nclass A end\nimport \"m\"\nq = 1 is int");
        assert_eq!(
            errs,
            vec![
                (
                    3,
                    "classes are not supported yet (planned for milestone M3)".to_owned()
                ),
                (
                    4,
                    "imports are not supported yet (planned for milestone M4)".to_owned()
                ),
                (
                    5,
                    "'is' is not supported yet (planned for milestone M3)".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn closures_capture_through_upvalues() {
        let m = compile_ok(
            "func outer()\n  n = 1\n  func mid()\n    return func() n += 1; return n end\n  end\n  return mid\nend",
        );
        // Functions are stored innermost first.
        let (inner, mid, outer) = (&m.functions[0], &m.functions[1], &m.functions[2]);
        assert_eq!(
            inner.upvalues,
            vec![UpvalueDesc {
                is_local: false,
                index: 0
            }]
        );
        assert_eq!(
            mid.upvalues,
            vec![UpvalueDesc {
                is_local: true,
                index: 1
            }]
        );
        assert!(outer.upvalues.is_empty());
        assert_eq!(
            inner.code[..4],
            [
                Instr::GetUpvalue(0),
                Instr::SmallInt(1),
                Instr::Add,
                Instr::SetUpvalue(0)
            ]
        );
    }

    #[test]
    fn for_loops_close_their_variables() {
        let m = compile_ok(
            "for i in [1] do\n  if i then continue end\n  break\nend\nprint(i2)\ni2 = 0",
        );
        let code = &m.main.code;
        // Slot 1 is the hidden iterator, slot 2 the loop variable.
        assert_eq!(m.main.local_names, vec!["", "(for)", "i"]);
        assert!(code.contains(&Instr::IterInit(1)));
        assert_eq!(
            code.iter()
                .filter(|&&i| i == Instr::CloseUpvalue(2))
                .count(),
            3,
            "continue, break and the end of the body close the variable\n{}",
            m.disassemble()
        );
        // The loop variable is not visible after the loop.
        assert_eq!(
            errors("for i in [1] do end\nfunc f() return i end"),
            vec![(2, "undefined name 'i'".to_owned())]
        );
        assert_eq!(
            errors("for a, a in [1] do end"),
            vec![(1, "duplicate loop variable 'a'".to_owned())]
        );
    }

    #[test]
    fn index_and_field_targets() {
        let m = compile_ok("xs = [1, 2]\nxs[0] += 5\nxs[0], xs[1] = xs[1], xs[0]\ny = xs.copy()");
        let listing = m.disassemble();
        assert!(listing.contains("SetIndex"), "{listing}");
        assert!(
            listing.contains("Invoke(") && listing.contains("\"copy\""),
            "{listing}"
        );
        // Two temporaries are shared by the compound and the parallel assignment.
        assert_eq!(m.main.local_names, vec!["", "(temp)", "(temp)"]);
    }
}
