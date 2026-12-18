//! The engine API forms that the VM only carries out for the host
//! (`docs/engine-api.md` §7, §8, §20 L12): event handler tables, smooth changes (the tween
//! hook) and statement-level calls without `()`.
//!
//! The VM stores the handler tables and calls a handler when the host asks; which events
//! exist and when they fire is the engine's business. Likewise `obj.p.smooth = ...` only
//! calls the host's tween hook.

use std::rc::Rc;

use murka_i18n::t;

use super::fibers::NoWait;
use super::{CallOutcome, NativeFn, Raise, RuntimeError, Target, Vm};
use crate::bytecode::{HandlerProto, ModuleProto};
use crate::diagnostic::ScriptError;
use crate::heap::{ClassHandler, Closure, Object};
use crate::value::{GcRef, Value};

/// One entry of a module's or class's handler table (engine-api.md §7.3).
#[derive(Clone, Debug)]
pub struct EventHandler {
    /// Event name, filter kind and filter texts.
    pub decl: Rc<HandlerProto>,
    /// The handler's function: `func(event)`, a method for a class handler.
    pub function: Value,
    /// The module or class that declares it.
    pub owner: Value,
}

impl<H> Vm<H> {
    /// The functions of the top-level handlers of a new module (no captures: handlers are
    /// top level only).
    pub(super) fn module_handler_functions(
        &mut self,
        module: GcRef,
        proto: &ModuleProto,
    ) -> Vec<Value> {
        let mut out = Vec::with_capacity(proto.handlers.len());
        for handler in &proto.handlers {
            // The compiler only records handlers whose function exists.
            if let Some(f) = proto.functions.get(handler.function as usize) {
                let closure = self.heap.alloc(Object::Closure(Closure {
                    proto: f.clone(),
                    module,
                    upvalues: Box::new([]),
                }));
                out.push(Value::Obj(closure));
            }
        }
        out
    }

    /// The handlers of a class: the parent's, then the class's own.
    pub(super) fn class_handler_table(
        &mut self,
        parent: Option<GcRef>,
        module: GcRef,
        proto: &ModuleProto,
        own: &[Rc<HandlerProto>],
    ) -> Result<Vec<ClassHandler>, String> {
        let mut table = parent
            .and_then(|p| self.heap.class(p))
            .map(|p| p.handlers.clone())
            .unwrap_or_default();
        for decl in own {
            let function = self.method_closure(module, proto, decl.function)?;
            table.push(ClassHandler {
                decl: decl.clone(),
                function,
            });
        }
        Ok(table)
    }

    /// The top-level event handlers of a loaded module, in source order.
    pub fn module_handlers(&self, module: Value) -> Vec<EventHandler> {
        let Some(m) = module.as_obj().and_then(|r| self.heap.module(r)) else {
            return Vec::new();
        };
        m.proto
            .handlers
            .iter()
            .zip(&m.handlers)
            .map(|(decl, &function)| EventHandler {
                decl: decl.clone(),
                function,
                owner: module,
            })
            .collect()
    }

    /// The event handlers of a class (inherited ones first), in source order.
    pub fn class_handlers(&self, class: Value) -> Vec<EventHandler> {
        let Some(c) = class.as_obj().and_then(|r| self.heap.class(r)) else {
            return Vec::new();
        };
        c.handlers
            .iter()
            .map(|h| EventHandler {
                decl: h.decl.clone(),
                function: Value::Obj(h.function),
                owner: class,
            })
            .collect()
    }

    /// Runs an event handler with its hidden `event` parameter. A class handler needs the
    /// object (`self`) it runs for; a module handler takes none. Same rules as [`Vm::call`].
    pub fn call_handler(
        &mut self,
        host: &mut H,
        handler: &EventHandler,
        receiver: Option<Value>,
        event: Value,
    ) -> Result<Value, ScriptError> {
        let target = self.handler_target(handler, receiver)?;
        self.reenter(host, target, &[event])
    }

    /// What running `handler` for `receiver` calls.
    pub(super) fn handler_target(
        &self,
        handler: &EventHandler,
        receiver: Option<Value>,
    ) -> Result<Target, ScriptError> {
        let is_class = handler
            .owner
            .as_obj()
            .is_some_and(|r| self.heap.class(r).is_some());
        let target = match (is_class, receiver) {
            (true, Some(object)) => Target::Bound(object, handler.function),
            (false, None) => Target::Func(handler.function),
            (true, None) | (false, Some(_)) => {
                return Err(ScriptError {
                    error_value: Value::Nil,
                    message: format!(
                        "internal error: the '{}' handler {} an object to run for",
                        handler.decl.event,
                        if is_class { "needs" } else { "takes no" }
                    ),
                    trace: Vec::new(),
                    catchable: true,
                    hints: Vec::new(),
                });
            }
        };
        Ok(target)
    }

    /// Sets the function that starts smooth changes: `obj.p.smooth = targets..., seconds`
    /// calls it with `[obj, "p", [targets], seconds]` (engine-api.md §8). Without one, a
    /// smooth change is an error.
    pub fn set_tween_hook(&mut self, hook: Option<NativeFn<H>>) {
        self.tween_hook = hook;
    }

    /// `Tween(k)`: the object, the targets and the seconds are on the stack.
    #[inline(never)]
    pub(super) fn tween_instr(&mut self, host: &mut H, module: GcRef, k: u32) -> Result<(), Raise> {
        let property = self.constant(module, k)?;
        let Some(hook) = self.tween_hook else {
            let name = self.as_str(property).unwrap_or("?").to_owned();
            return Err(t!(LangSmoothNoEngine, name = name).into());
        };
        let len = self.fiber.stack.len();
        let [object, targets, seconds] = [
            self.fiber.stack[len - 3],
            self.fiber.stack[len - 2],
            self.fiber.stack[len - 1],
        ];
        // The values stay on the stack (rooted) while the hook runs; the property name is
        // a constant of the running module.
        hook(self, host, &[object, property, targets, seconds])?;
        self.fiber.stack.truncate(len - 3);
        Ok(())
    }

    /// Sets the function that starts `every` timers (`docs/m16.md` §5.4): `every N unit do
    /// ... end` calls it with `[owner, seconds, body]`, where `owner` is the object of a
    /// class-body `every` or `nil` (the owner of the running code), `seconds` a finite float
    /// greater than 0 and `body` a function without parameters that returns `true` when the
    /// timer must stop (`break`). Without one, `every` is an error.
    pub fn set_timer_hook(&mut self, hook: Option<NativeFn<H>>) {
        self.timer_hook = hook;
    }

    /// `CallAction(k)`: calls the value on top with no arguments if it can be called;
    /// otherwise the statement does nothing, which is an error (engine-api.md §20 L12).
    #[inline(never)]
    pub(super) fn call_action(
        &mut self,
        host: &mut H,
        module: GcRef,
        k: u32,
    ) -> Result<CallOutcome, Raise> {
        let callee = self.peek();
        if !self.is_action(callee) {
            let text = self.constant(module, k)?;
            let text = self.as_str(text).unwrap_or("?");
            let is_class = callee
                .as_obj()
                .is_some_and(|r| self.heap.class(r).is_some());
            let message = if is_class {
                t!(LangActionNothingClass, name = text)
            } else {
                t!(LangActionNothingValue, name = text)
            };
            return Err(message.into());
        }
        self.call_value(host, 0)
    }

    /// True for values a statement may call: functions, methods and callable host objects.
    fn is_action(&self, v: Value) -> bool {
        let Some(r) = v.as_obj() else {
            return false;
        };
        match self.heap.get(r) {
            Object::Closure(_) | Object::Native(_) | Object::BoundMethod(_) => true,
            Object::Host(h) => self.has_call_hook(h.native),
            _ => false,
        }
    }
}

/// The hidden native [`crate::compiler::EVERY_NATIVE`]: `[owner, time, unit seconds, body]`.
/// Checks the time and hands the timer to the host's timer hook.
pub(super) fn every_native<H>(
    vm: &mut Vm<H>,
    host: &mut H,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let &[owner, time, factor, body] = args else {
        return Err(RuntimeError::new("internal error: every takes four values"));
    };
    let hints = crate::docs::every_hints;
    let n = match time {
        Value::Int(i) => i as f64,
        Value::Float(f) => f,
        other => {
            return Err(
                RuntimeError::new(t!(LangEveryNotNumber, ty = vm.type_name(other)))
                    .with_hints(hints()),
            );
        }
    };
    let factor = match factor {
        Value::Float(f) => f,
        _ => 1.0,
    };
    if n.is_infinite() {
        return Err(RuntimeError::new(t!(LangEveryNotFinite)).with_hints(hints()));
    }
    let seconds = n * factor;
    // NaN fails this test too; a tiny time that becomes 0 in seconds as well.
    if seconds.is_nan() || seconds <= 0.0 {
        return Err(
            RuntimeError::new(t!(LangEveryNotPositive, value = vm.display(time)))
                .with_hints(hints()),
        );
    }
    if !seconds.is_finite() {
        return Err(RuntimeError::new(t!(LangEveryNotFinite)).with_hints(hints()));
    }
    let Some(hook) = vm.timer_hook else {
        return Err(RuntimeError::new(t!(LangEveryNoEngine)).with_hints(hints()));
    };
    // `ready()` called by hand from `update(dt)`: a new timer every frame (answer 118b
    // allows `every` only where the code runs once). A class-body timer belongs to its new
    // object, so creating objects there is fine.
    if owner.is_nil() && matches!(vm.wait_block, Some(NoWait::Host(_))) {
        return Err(RuntimeError::new(t!(LangCompileEveryPlace)).with_hints(hints()));
    }
    hook(vm, host, &[owner, Value::Float(seconds), body])?;
    Ok(Value::Nil)
}
