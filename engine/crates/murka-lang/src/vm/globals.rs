//! Global variables (`docs/engine-api.md` §15.4): one VM-wide table shared by every module.
//!
//! A module refers to globals through its own table ([`crate::bytecode::GlobalProto`]); when
//! its module object is created, each entry is mapped to the VM's global of that name (made
//! on first use) and the module's declarations set the global's `const` flag and lock. A
//! global has no value until a declaration (or any store) gives it one: the initializer of
//! `global x = 0` runs only then, so a scene script that runs again keeps the value. The
//! host keeps the table across scene switches and clears it with [`Vm::reset_globals`]
//! (`game.restart()`); [`Vm::globals`] lists the values for `save.all()`.

use std::collections::HashMap;
use std::rc::Rc;

use super::{RuntimeError, Vm};
use crate::bytecode::{LockType, ModuleProto};
use crate::compiler::lock_error;
use crate::resolver::GlobalInfo;
use crate::value::{GcRef, Value};

/// One global variable.
#[derive(Debug)]
pub(super) struct GlobalVar {
    pub name: String,
    pub value: Value,
    /// A declaration or a store gave it a value (reading it before is an error).
    pub defined: bool,
    pub is_const: bool,
    pub lock: Option<LockType>,
    /// The declaring module: class names in the lock are looked up there.
    pub lock_module: Option<GcRef>,
}

/// The globals of a VM and what the compiler knows about them.
#[derive(Debug, Default)]
pub(super) struct Globals {
    pub vars: Vec<GlobalVar>,
    pub index: HashMap<String, u32>,
    /// The `global` declarations of every compiled module, by module path (a module that is
    /// compiled again replaces its entry).
    pub declared: HashMap<String, Vec<(String, GlobalInfo)>>,
}

impl<H> Vm<H> {
    /// The VM's global number for every global of `proto`, made on first use; the module's
    /// declarations set `const` and the lock. Called when the module object is created.
    pub(super) fn register_globals(&mut self, proto: &ModuleProto, module: GcRef) -> Vec<u32> {
        let mut slots = Vec::with_capacity(proto.globals.len());
        for global in &proto.globals {
            let slot = match self.globals.index.get(&global.name) {
                Some(&slot) => slot,
                None => {
                    // The number of globals is bounded by the compiled code, far below u32.
                    let slot = u32::try_from(self.globals.vars.len()).unwrap_or(u32::MAX);
                    self.globals.vars.push(GlobalVar {
                        name: global.name.clone(),
                        value: Value::Nil,
                        defined: false,
                        is_const: false,
                        lock: None,
                        lock_module: None,
                    });
                    self.globals.index.insert(global.name.clone(), slot);
                    slot
                }
            };
            if let (Some(decl), Some(var)) =
                (&global.decl, self.globals.vars.get_mut(slot as usize))
            {
                var.is_const = decl.is_const;
                var.lock = decl.lock.clone();
                var.lock_module = Some(module);
            }
            slots.push(slot);
        }
        slots
    }

    /// The globals declared by compiled modules, for the compile environment of the modules
    /// in `exclude` (which are being compiled now and bring their own declarations).
    pub(super) fn declared_globals(
        &self,
        exclude: &dyn Fn(&str) -> bool,
    ) -> HashMap<String, Vec<GlobalInfo>> {
        let mut out: HashMap<String, Vec<GlobalInfo>> = HashMap::new();
        let mut paths: Vec<&String> = self.globals.declared.keys().collect();
        // Deterministic order for messages that name "the other declaration".
        paths.sort();
        for path in paths {
            if exclude(path) {
                continue;
            }
            for (name, info) in &self.globals.declared[path] {
                out.entry(name.clone()).or_default().push(info.clone());
            }
        }
        out
    }

    /// The VM's global number for entry `i` of the running module's globals.
    fn global_slot(&self, module: GcRef, i: u32) -> Result<usize, String> {
        self.heap
            .module(module)
            .and_then(|m| m.global_slots.get(i as usize))
            .map(|&s| s as usize)
            .filter(|&s| s < self.globals.vars.len())
            .ok_or_else(|| "internal error: bad global".to_owned())
    }

    /// `GetGlobal(i)`.
    #[inline(never)]
    pub(super) fn get_global_instr(&mut self, module: GcRef, i: u32) -> Result<(), String> {
        let var = &self.globals.vars[self.global_slot(module, i)?];
        if !var.defined {
            return Err(format!(
                "global '{}' has no value yet (its 'global' declaration has not run)",
                var.name
            ));
        }
        let v = var.value;
        self.push(v);
        Ok(())
    }

    /// `SetGlobal(i)`: pops the value; checks `const` and the lock.
    #[inline(never)]
    pub(super) fn set_global_instr(&mut self, module: GcRef, i: u32) -> Result<(), String> {
        let slot = self.global_slot(module, i)?;
        let v = self.pop();
        self.store_global(slot, v, false)
    }

    /// `GlobalInit(i, _)`: true if the global has a value (the initializer is skipped).
    pub(super) fn global_defined(&self, module: GcRef, i: u16) -> Result<bool, String> {
        let slot = self.global_slot(module, u32::from(i))?;
        Ok(self.globals.vars[slot].defined)
    }

    /// `DefineGlobal(i)`: pops the declaration's value (also into a constant).
    #[inline(never)]
    pub(super) fn define_global(&mut self, module: GcRef, i: u32) -> Result<(), String> {
        let slot = self.global_slot(module, i)?;
        let v = self.pop();
        self.store_global(slot, v, true)
    }

    fn store_global(&mut self, slot: usize, v: Value, declaring: bool) -> Result<(), String> {
        let var = &self.globals.vars[slot];
        if var.is_const && !declaring {
            return Err(format!("cannot assign to constant '{}'", var.name));
        }
        let v = match (&var.lock, var.lock_module) {
            (Some(lock), Some(module)) => self
                .check_lock(v, lock, module)
                .map_err(|found| lock_error(&found, &var.name, lock.name()))?,
            _ => v,
        };
        let var = &mut self.globals.vars[slot];
        var.value = v;
        var.defined = true;
        Ok(())
    }

    /// Marks the values of the globals (GC roots: they outlive modules and scenes).
    pub(super) fn mark_globals(&mut self) {
        for var in &self.globals.vars {
            self.heap.mark_value(var.value);
            if let Some(m) = var.lock_module {
                self.heap.mark_ref(m);
            }
        }
    }

    // ---- host API ---------------------------------------------------------------------------

    /// The globals that have a value, in the order they became known: name and value (for
    /// `save.all()`). The values are not rooted.
    pub fn globals(&self) -> Vec<(String, Value)> {
        self.globals
            .vars
            .iter()
            .filter(|v| v.defined)
            .map(|v| (v.name.clone(), v.value))
            .collect()
    }

    /// The value of global `name`, if it has one.
    pub fn global(&self, name: &str) -> Option<Value> {
        let &slot = self.globals.index.get(name)?;
        let var = self.globals.vars.get(slot as usize)?;
        var.defined.then_some(var.value)
    }

    /// Stores `value` into global `name` (for example a loaded save) with the lock check;
    /// the global's `global` declaration then keeps it. Only globals that a compiled module
    /// declares or uses exist; constants cannot be set.
    pub fn set_global(&mut self, name: &str, value: Value) -> Result<(), RuntimeError> {
        let slot = self
            .globals
            .index
            .get(name)
            .copied()
            .ok_or_else(|| RuntimeError::new(format!("there is no global '{name}'")))?;
        self.store_global(slot as usize, value, false)
            .map_err(RuntimeError::new)
    }

    /// Removes the values of all globals (`game.restart()`): the next run of each `global`
    /// declaration uses its initializer again. Declarations (`const`, locks) stay.
    pub fn reset_globals(&mut self) {
        for var in &mut self.globals.vars {
            var.value = Value::Nil;
            var.defined = false;
        }
    }

    /// What the compiler knows about the globals declared so far, by name (the declarations
    /// of every compiled module).
    pub fn global_declarations(&self) -> Rc<HashMap<String, Vec<GlobalInfo>>> {
        Rc::new(self.declared_globals(&|_| false))
    }
}
