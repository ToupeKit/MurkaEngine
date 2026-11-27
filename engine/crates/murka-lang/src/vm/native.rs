//! The native interface (`docs/murkapl.md` §24, `docs/engine-api.md` §19): engine classes,
//! engine modules, host objects and the host hooks. Nothing here knows engine names.
//!
//! Everything the engine exposes is a **native class**, described by a [`NativeClassDesc`]:
//! properties (lock type, getter, optional setter), methods, constants, an optional
//! constructor and optional [`NativeHooks`]. An engine module (`game`, `camera`) is the
//! singleton object of a module class ([`Vm::register_native_module`]). In the VM an engine
//! object is a **host object** (its class, an opaque [`NativeHandle`] and, for a part such as
//! `obj.texture`, a part id), or an instance of a script class that extends an engine class
//! (the engine object is created first, §9.2).
//!
//! Rules for the host:
//!
//! - **Identity**: keep at most one VM object per engine object. Store its value when it is
//!   created ([`NativeHooks::on_create`], [`Vm::new_native_object`]) and keep it rooted
//!   ([`Vm::root`]) while the engine needs it (for example while a node is in the scene).
//! - **Dead handles**: with [`NativeHooks::is_alive`] the VM raises "the X object was freed"
//!   before any native member of a dead object is used; otherwise the getters and methods
//!   must check the handle themselves.
//! - **Off-scene objects**: when the VM object of an engine object is collected, the class's
//!   [`NativeHooks::finalize`] receives the handle (parts are never finalized). Finalizers run
//!   when a call from the host into the VM returns, and in [`Vm::run_finalizers`].
//! - Getters, setters, methods and hooks follow the rules of [`NativeFn`]: no collection
//!   happens while they run unless they call back into the VM; their receiver and arguments
//!   stay rooted.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::{CallOutcome, FrameKind, NativeEntry, NativeFn, Raise, RuntimeError, Vm};
use crate::bytecode::LockType;
use crate::compiler::{lock_error, native_clash};
use crate::heap::{
    ClassKind, ClassObj, HostObj, Member, NativeClassId, NativeHandle, NativeLink, Object,
};
use crate::ops::ArithOp;
use crate::resolver::{HostInfo, NativeClassInfo};
use crate::value::{GcRef, Value};

/// A host-backed value as natives see it.
#[derive(Clone, Copy, Debug)]
pub struct NativeRef {
    /// The script value: a host object, or an instance of a script class with an engine
    /// base class.
    pub value: Value,
    /// The engine class of the object (for an instance: its engine base class).
    pub class: NativeClassId,
    pub handle: NativeHandle,
    /// The part id of a part object (`obj.texture`), `None` for the object itself.
    pub part: Option<u32>,
}

/// The operators an engine value type may implement (§24.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeOp {
    /// A binary arithmetic or bitwise operator. One of the operands is a host object of the
    /// class or an instance of a script subclass; the operands are given in source order.
    Arith(ArithOp),
    /// Unary `-` (the second operand is `nil`).
    Neg,
    /// `==` and `!=` (the result's truthiness is used; `!=` negates it).
    Eq,
}

/// Reads a property.
pub type NativeGetter<H> = fn(&mut Vm<H>, &mut H, NativeRef) -> Result<Value, RuntimeError>;
/// Writes a property; the value already fits the property's lock type.
pub type NativeSetter<H> = fn(&mut Vm<H>, &mut H, NativeRef, Value) -> Result<(), RuntimeError>;
/// Creates the engine object for `Class(args)` (direct construction) or for a new instance
/// of a script class that extends the class (then `args` is empty; the arguments go to the
/// script's `init`). The class id is the class being created.
pub type NativeConstructor<H> =
    fn(&mut Vm<H>, &mut H, NativeClassId, &[Value]) -> Result<NativeHandle, RuntimeError>;
/// Members that are not in the descriptor (`audio.Jump`): `Ok(None)` if there is none.
pub type NativeGetMember<H> =
    fn(&mut Vm<H>, &mut H, NativeRef, Value) -> Result<Option<Value>, RuntimeError>;
/// Assignments to members that are not in the descriptor: `Ok(false)` if there is none.
pub type NativeSetMember<H> =
    fn(&mut Vm<H>, &mut H, NativeRef, Value, Value) -> Result<bool, RuntimeError>;
/// Calling the object itself (`obj(args)`); the host checks the arguments.
pub type NativeCall<H> = fn(&mut Vm<H>, &mut H, NativeRef, &[Value]) -> Result<Value, RuntimeError>;
/// `obj[index]`.
pub type NativeGetIndex<H> =
    fn(&mut Vm<H>, &mut H, NativeRef, Value) -> Result<Value, RuntimeError>;
/// `obj[index] = value`.
pub type NativeSetIndex<H> =
    fn(&mut Vm<H>, &mut H, NativeRef, Value, Value) -> Result<(), RuntimeError>;
/// An operator with a host-backed operand (§24.4): `Ok(None)` if the class does not support
/// it for these operands (the usual type error follows).
pub type NativeOperator<H> =
    fn(&mut Vm<H>, &mut H, NativeOp, Value, Value) -> Result<Option<Value>, RuntimeError>;
/// How `print`, `str` and f-strings show an engine object (`<GameObject "Player">`):
/// `Ok(None)` for the default (`<GameObject>`). Values inside lists and maps keep the default.
pub type NativeToString<H> =
    fn(&mut Vm<H>, &mut H, NativeRef) -> Result<Option<String>, RuntimeError>;
/// Explains why property `name` of an engine object read as `nil`, for the error when the
/// very next step uses that `nil` (`A.texture.scale = 2` on an object without a texture):
/// `None` keeps the VM's message.
pub type NativeNilHint<H> = fn(&H, NativeClassId, NativeHandle, &str) -> Option<String>;
/// False when the engine object behind `handle` no longer exists.
pub type NativeIsAlive<H> = fn(&H, NativeHandle) -> bool;
/// Called right after the VM object of a new engine object is created (by `Class(...)` or
/// for an instance of a script subclass), so the host can record its identity.
pub type NativeOnCreate<H> = fn(&mut Vm<H>, &mut H, NativeRef) -> Result<(), RuntimeError>;
/// The construction of a script object whose engine object was already created (and
/// `on_create` called) failed: `on_create`, a field initializer or `init` raised an error, or
/// `init` could not start. The object is never returned to the script; the host may destroy
/// or unroot the engine object. Its VM object is still a normal value (an `init` may have
/// stored `self` somewhere), so `finalize` still runs when it is collected.
pub type NativeConstructFailed<H> = fn(&mut Vm<H>, &mut H, NativeRef);
/// The VM object of an engine object was collected (engine-api.md §19 item 7).
pub type NativeFinalizer<H> = fn(&mut H, NativeClassId, NativeHandle);
/// Gives the value of a known host name (an object name, engine-api.md §2) at run time.
pub type HostNameHook<H> = fn(&mut Vm<H>, &mut H, Value) -> Result<Value, RuntimeError>;

/// A property of a native class.
pub struct NativeProperty<H> {
    pub name: String,
    /// Checked (and an int converted for `float`) before the setter runs. Only the
    /// built-in lock types are used; a class type acts as `any` (the setter checks it).
    pub ty: LockType,
    pub get: NativeGetter<H>,
    /// `None`: read-only.
    pub set: Option<NativeSetter<H>>,
}

/// A method of a native class: `args[0]` is the receiver (not counted by the arity).
pub struct NativeMethod<H> {
    pub name: String,
    pub min_args: u8,
    pub max_args: Option<u8>,
    pub func: NativeFn<H>,
}

/// Optional behavior of a native class. A class without a hook uses its parent's.
pub struct NativeHooks<H> {
    pub get_member: Option<NativeGetMember<H>>,
    pub set_member: Option<NativeSetMember<H>>,
    pub call: Option<NativeCall<H>>,
    pub get_index: Option<NativeGetIndex<H>>,
    pub set_index: Option<NativeSetIndex<H>>,
    pub operator: Option<NativeOperator<H>>,
    pub to_string: Option<NativeToString<H>>,
    pub nil_hint: Option<NativeNilHint<H>>,
    pub is_alive: Option<NativeIsAlive<H>>,
    pub on_create: Option<NativeOnCreate<H>>,
    pub on_construct_failed: Option<NativeConstructFailed<H>>,
    pub finalize: Option<NativeFinalizer<H>>,
}

impl<H> Default for NativeHooks<H> {
    fn default() -> Self {
        NativeHooks {
            get_member: None,
            set_member: None,
            call: None,
            get_index: None,
            set_index: None,
            operator: None,
            to_string: None,
            nil_hint: None,
            is_alive: None,
            on_create: None,
            on_construct_failed: None,
            finalize: None,
        }
    }
}

impl<H> Clone for NativeHooks<H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<H> Copy for NativeHooks<H> {}

impl<H> NativeHooks<H> {
    /// These hooks, with the parent's where this class has none.
    fn inherit(self, parent: &NativeHooks<H>) -> Self {
        NativeHooks {
            get_member: self.get_member.or(parent.get_member),
            set_member: self.set_member.or(parent.set_member),
            call: self.call.or(parent.call),
            get_index: self.get_index.or(parent.get_index),
            set_index: self.set_index.or(parent.set_index),
            operator: self.operator.or(parent.operator),
            to_string: self.to_string.or(parent.to_string),
            nil_hint: self.nil_hint.or(parent.nil_hint),
            is_alive: self.is_alive.or(parent.is_alive),
            on_create: self.on_create.or(parent.on_create),
            on_construct_failed: self.on_construct_failed.or(parent.on_construct_failed),
            finalize: self.finalize.or(parent.finalize),
        }
    }
}

/// Describes an engine class or an engine module (§24.2).
pub struct NativeClassDesc<H> {
    pub name: String,
    /// An engine class registered earlier: its properties, methods, constants and hooks are
    /// inherited, and `x is Parent` is true for objects of this class.
    pub parent: Option<NativeClassId>,
    pub properties: Vec<NativeProperty<H>>,
    pub methods: Vec<NativeMethod<H>>,
    /// Read-only values (`Class.NAME`, `module.NAME`). Values made with the VM (strings) are
    /// kept alive by the class.
    pub constants: Vec<(String, Value)>,
    /// Scripts may create objects with `Class(args)`. Script subclasses only need
    /// `construct`.
    pub constructible: bool,
    /// Inherited from the parent when `None` (and then `constructible` too, if the parent
    /// is constructible).
    pub construct: Option<NativeConstructor<H>>,
    pub hooks: NativeHooks<H>,
}

impl<H> NativeClassDesc<H> {
    pub fn new(name: impl Into<String>) -> Self {
        NativeClassDesc {
            name: name.into(),
            parent: None,
            properties: Vec::new(),
            methods: Vec::new(),
            constants: Vec::new(),
            constructible: false,
            construct: None,
            hooks: NativeHooks::default(),
        }
    }

    pub fn parent(mut self, parent: NativeClassId) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn property(
        mut self,
        name: impl Into<String>,
        ty: LockType,
        get: NativeGetter<H>,
        set: Option<NativeSetter<H>>,
    ) -> Self {
        self.properties.push(NativeProperty {
            name: name.into(),
            ty,
            get,
            set,
        });
        self
    }

    pub fn method(
        mut self,
        name: impl Into<String>,
        min_args: u8,
        max_args: Option<u8>,
        func: NativeFn<H>,
    ) -> Self {
        self.methods.push(NativeMethod {
            name: name.into(),
            min_args,
            max_args,
            func,
        });
        self
    }

    pub fn constant(mut self, name: impl Into<String>, value: Value) -> Self {
        self.constants.push((name.into(), value));
        self
    }

    /// Makes the class constructible by scripts with `construct`.
    pub fn constructor(mut self, construct: NativeConstructor<H>) -> Self {
        self.constructible = true;
        self.construct = Some(construct);
        self
    }

    pub fn hooks(mut self, hooks: NativeHooks<H>) -> Self {
        self.hooks = hooks;
        self
    }
}

/// A property as the VM keeps it.
struct PropertyEntry<H> {
    ty: LockType,
    get: NativeGetter<H>,
    set: Option<NativeSetter<H>>,
}

impl<H> Clone for PropertyEntry<H> {
    fn clone(&self) -> Self {
        PropertyEntry {
            ty: self.ty.clone(),
            get: self.get,
            set: self.set,
        }
    }
}

/// A registered native class, with the members and hooks of its parents merged in.
pub(crate) struct NativeClassEntry<H> {
    name: String,
    class_obj: GcRef,
    module: bool,
    /// By interned name (the names are kept alive by `Vm::permanent`).
    properties: HashMap<GcRef, PropertyEntry<H>>,
    constructible: bool,
    construct: Option<NativeConstructor<H>>,
    hooks: NativeHooks<H>,
    /// `super.init()` of a script subclass when no engine class of the chain has an `init`
    /// method: a native that takes no arguments and does nothing (§9.3).
    empty_init: Value,
}

impl<H> NativeClassEntry<H> {
    pub(crate) fn is_module(&self) -> bool {
        self.module
    }

    pub(crate) fn class_obj(&self) -> GcRef {
        self.class_obj
    }
}

impl<H> Vm<H> {
    // ---- registration -----------------------------------------------------------------------

    /// Registers an engine class. Scripts see it once the host puts it in the prelude:
    /// `vm.set_prelude("Sprite", vm.native_class(id).unwrap())`. Errors describe a bad
    /// descriptor (a member declared twice, an unknown parent).
    pub fn register_native_class(
        &mut self,
        desc: NativeClassDesc<H>,
    ) -> Result<NativeClassId, String> {
        self.add_native_class(desc, false)
    }

    /// Registers an engine module (§24.5): a class whose only object is put in the prelude
    /// under `desc.name` (no `import` needed), with `handle` as its engine handle. Its
    /// properties work like object properties (`game.paused = true`). Returns the object.
    pub fn register_native_module(
        &mut self,
        desc: NativeClassDesc<H>,
        handle: NativeHandle,
    ) -> Result<Value, String> {
        let name = desc.name.clone();
        let id = self.add_native_class(desc, true)?;
        let class = self.native_classes[id.0 as usize].class_obj;
        let object = Value::Obj(self.heap.alloc(Object::Host(HostObj {
            class,
            native: id,
            handle,
            part: None,
            owner: id,
        })));
        self.permanent.push(object);
        self.set_prelude(&name, object);
        Ok(object)
    }

    fn add_native_class(
        &mut self,
        desc: NativeClassDesc<H>,
        module: bool,
    ) -> Result<NativeClassId, String> {
        let name = desc.name.clone();
        let mut own = HashSet::new();
        let names = desc
            .properties
            .iter()
            .map(|p| &p.name)
            .chain(desc.methods.iter().map(|m| &m.name))
            .chain(desc.constants.iter().map(|c| &c.0));
        for member in names {
            if !own.insert(member.as_str()) {
                return Err(format!("engine class {name}: '{member}' is declared twice"));
            }
        }
        let parent = match desc.parent {
            None => None,
            Some(p) => {
                let entry = self
                    .native_classes
                    .get(p.0 as usize)
                    .ok_or_else(|| format!("engine class {name}: unknown parent class"))?;
                if entry.module {
                    return Err(format!(
                        "engine class {name} cannot extend engine module {}",
                        entry.name
                    ));
                }
                Some(p)
            }
        };
        // An inherited member may not change its kind (a parent's method cannot become a
        // child's property): lookups would depend on the level.
        if let Some(p) = parent {
            let entry = &self.native_classes[p.0 as usize];
            let class = self.heap.class(entry.class_obj);
            let is_method_or_constant = |n: &str| {
                class.is_some_and(|c| {
                    c.methods
                        .keys()
                        .chain(c.constants.keys())
                        .any(|&k| self.as_str(Value::Obj(k)) == Some(n))
                })
            };
            let is_property = |n: &str| {
                entry
                    .properties
                    .keys()
                    .any(|&k| self.as_str(Value::Obj(k)) == Some(n))
            };
            let changed = desc
                .properties
                .iter()
                .map(|p| &p.name)
                .find(|n| is_method_or_constant(n))
                .or_else(|| {
                    desc.methods
                        .iter()
                        .map(|m| &m.name)
                        .chain(desc.constants.iter().map(|c| &c.0))
                        .find(|n| is_property(n))
                });
            if let Some(member) = changed {
                return Err(format!(
                    "engine class {name}: '{member}' is a different kind of member in engine \
                     class {}",
                    entry.name
                ));
            }
        }
        let id = NativeClassId(
            u32::try_from(self.native_classes.len()).map_err(|_| "too many engine classes")?,
        );
        let core = self
            .core_module
            .ok_or("internal error: the core module is missing")?;

        let parent_entry = parent.map(|p| &self.native_classes[p.0 as usize]);
        let superclass = parent_entry.map(|e| e.class_obj);
        let mut properties = parent_entry.map_or_else(HashMap::new, |e| e.properties.clone());
        let hooks = match parent_entry {
            Some(e) => desc.hooks.inherit(&e.hooks),
            None => desc.hooks,
        };
        // A class without its own constructor uses its parent's, as the parent allows it.
        let constructible = match (desc.construct, parent_entry) {
            (None, Some(e)) => desc.constructible || e.constructible,
            _ => desc.constructible,
        };
        let construct = desc.construct.or(parent_entry.and_then(|e| e.construct));
        let (mut methods, mut constants) = match superclass.and_then(|c| self.heap.class(c)) {
            Some(c) => (c.methods.clone(), c.constants.clone()),
            None => (HashMap::new(), HashMap::new()),
        };
        let parent_info = parent_entry.and_then(|e| self.host_info.native_classes.get(&e.name));
        let mut info = NativeClassInfo {
            name: name.clone(),
            parent: parent_entry.map(|e| e.name.clone()),
            module,
            ..parent_info.cloned().unwrap_or_default()
        };
        info.name = name.clone();
        info.dynamic_members = hooks.get_member.is_some() || hooks.set_member.is_some();
        info.callable = hooks.call.is_some();

        let class_obj = self.heap.alloc(Object::Class(ClassObj {
            name: name.clone(),
            kind: if module {
                ClassKind::Module
            } else {
                ClassKind::Native
            },
            superclass,
            native_base: Some(id),
            module: core,
            fields: Vec::new(),
            field_index: HashMap::new(),
            methods: HashMap::new(),
            constants: HashMap::new(),
            field_init: None,
            callback_mask: 0,
            handlers: Vec::new(),
        }));
        self.permanent.push(Value::Obj(class_obj));

        for p in desc.properties {
            let sym = self.heap.intern(&p.name);
            self.permanent.push(Value::Obj(sym));
            info.properties.retain(|(n, _)| *n != p.name);
            info.properties.push((p.name.clone(), p.set.is_some()));
            properties.insert(
                sym,
                PropertyEntry {
                    ty: p.ty,
                    get: p.get,
                    set: p.set,
                },
            );
        }
        for m in desc.methods {
            let native = self.add_native_entry(NativeEntry {
                name: format!("{name}.{}", m.name),
                min_args: m.min_args,
                max_args: m.max_args,
                func: m.func,
                method: true,
                native_class: Some(id),
            });
            let f = self.heap.alloc(Object::Native(native));
            let sym = self.heap.intern(&m.name);
            self.permanent.push(Value::Obj(sym));
            if !info.methods.contains(&m.name) {
                info.methods.push(m.name.clone());
            }
            methods.insert(
                sym,
                Member {
                    value: Value::Obj(f),
                    owner: class_obj,
                },
            );
        }
        for (constant, value) in desc.constants {
            let sym = self.heap.intern(&constant);
            self.permanent.push(Value::Obj(sym));
            if !info.constants.contains(&constant) {
                info.constants.push(constant);
            }
            constants.insert(
                sym,
                Member {
                    value,
                    owner: class_obj,
                },
            );
        }
        let empty_init = self.add_native_entry(NativeEntry {
            name: format!("{name}.init"),
            min_args: 0,
            max_args: Some(0),
            func: |_, _, _| Ok(Value::Nil),
            method: true,
            native_class: None,
        });
        let empty_init = Value::Obj(self.heap.alloc(Object::Native(empty_init)));
        self.permanent.push(empty_init);
        let callback_mask = self
            .callback_syms
            .iter()
            .enumerate()
            .filter(|(_, sym)| methods.contains_key(sym))
            .fold(0u32, |mask, (bit, _)| mask | (1 << bit));
        if let Some(c) = self.heap.class_mut(class_obj) {
            c.methods = methods;
            c.constants = constants;
            c.callback_mask = callback_mask;
        }
        Rc::make_mut(&mut self.host_info)
            .native_classes
            .insert(name.clone(), info);
        self.native_classes.push(NativeClassEntry {
            name,
            class_obj,
            module,
            properties,
            constructible: constructible && !module,
            construct,
            hooks,
            empty_init,
        });
        Ok(id)
    }

    /// The class value of an engine class (for the prelude, `extends`, `is` and locks), or
    /// `None` for an unknown id or an engine module.
    pub fn native_class(&self, id: NativeClassId) -> Option<Value> {
        self.native_classes
            .get(id.0 as usize)
            .filter(|e| !e.module)
            .map(|e| Value::Obj(e.class_obj))
    }

    /// The name of an engine class.
    pub fn native_class_name(&self, id: NativeClassId) -> Option<&str> {
        self.native_classes
            .get(id.0 as usize)
            .map(|e| e.name.as_str())
    }

    /// A new VM object for an engine object (no constructor or `on_create` hook runs). The
    /// host keeps it as the object's identity (see the module docs).
    pub fn new_native_object(
        &mut self,
        class: NativeClassId,
        handle: NativeHandle,
    ) -> Result<Value, RuntimeError> {
        self.new_host_object(class, handle, None, class)
    }

    /// A part of the engine object `owner` (`obj.texture`): an object of the part's class
    /// with the owner's handle and a part id. The owner's `is_alive` hook is checked before
    /// the part is used ("the Sprite object was freed"); a part of a part belongs to the
    /// same object. Parts compare by identity like other objects; the host may cache them.
    pub fn new_native_part(
        &mut self,
        class: NativeClassId,
        owner: NativeRef,
        part: u32,
    ) -> Result<Value, RuntimeError> {
        let owner_class = match owner.part {
            Some(_) => owner
                .value
                .as_obj()
                .and_then(|r| self.heap.host(r))
                .map_or(owner.class, |h| h.owner),
            None => owner.class,
        };
        self.new_host_object(class, owner.handle, Some(part), owner_class)
    }

    fn new_host_object(
        &mut self,
        class: NativeClassId,
        handle: NativeHandle,
        part: Option<u32>,
        owner: NativeClassId,
    ) -> Result<Value, RuntimeError> {
        let entry = self
            .native_classes
            .get(class.0 as usize)
            .filter(|e| !e.module)
            .ok_or_else(|| RuntimeError::new("internal error: unknown engine class"))?;
        let class_obj = entry.class_obj;
        Ok(Value::Obj(self.heap.alloc(Object::Host(HostObj {
            class: class_obj,
            native: class,
            handle,
            part,
            owner,
        }))))
    }

    /// The engine object behind a value: a host object, or an instance of a script class
    /// with an engine base.
    pub fn native_ref(&self, value: Value) -> Option<NativeRef> {
        match self.heap.get(value.as_obj()?) {
            Object::Host(h) => Some(NativeRef {
                value,
                class: h.native,
                handle: h.handle,
                part: h.part,
            }),
            Object::Instance(i) => i.native.map(|link| NativeRef {
                value,
                class: link.class,
                handle: link.handle,
                part: None,
            }),
            _ => None,
        }
    }

    /// Sets the hook that gives the values of known host names at run time (names listed in
    /// [`HostInfo::host_names`]).
    pub fn set_host_name_hook(&mut self, hook: Option<HostNameHook<H>>) {
        self.host_name_hook = hook;
    }

    /// The compile-time host information given to every module compiled from now on.
    pub fn host_info(&self) -> &HostInfo {
        &self.host_info
    }

    /// Changes the host information. The project index (which collects names from the
    /// host's name-defining calls) is rebuilt when the next module is compiled.
    pub fn host_info_mut(&mut self) -> &mut HostInfo {
        self.project = None;
        Rc::make_mut(&mut self.host_info)
    }

    /// Runs the finalizers of engine objects whose VM objects were collected. Also runs
    /// automatically when a call from the host into the VM returns.
    #[inline(never)]
    pub fn run_finalizers(&mut self, host: &mut H) {
        let queue = std::mem::take(&mut self.finalize_queue);
        for link in queue {
            if let Some(f) = self
                .native_classes
                .get(link.class.0 as usize)
                .and_then(|e| e.hooks.finalize)
            {
                f(host, link.class, link.handle);
            }
        }
    }

    /// Number of finalizers waiting for [`Vm::run_finalizers`].
    pub fn pending_finalizers(&self) -> usize {
        self.finalize_queue.len()
    }

    /// Moves the engine objects freed by the last sweep whose class has a finalizer to the
    /// finalizer queue.
    pub(super) fn queue_finalizers(&mut self) {
        for link in self.heap.take_freed_natives() {
            let has_finalizer = self
                .native_classes
                .get(link.class.0 as usize)
                .is_some_and(|e| e.hooks.finalize.is_some());
            if has_finalizer {
                self.finalize_queue.push(link);
            }
        }
    }

    // ---- use from the dispatch loop ---------------------------------------------------------

    /// The engine class's [`NativeHooks::to_string`] text for `v`, if it has one.
    pub(super) fn native_to_string(
        &mut self,
        host: &mut H,
        v: Value,
    ) -> Result<Option<String>, RuntimeError> {
        let Some(r) = self.native_ref(v) else {
            return Ok(None);
        };
        match self.entry(r.class).ok().and_then(|e| e.hooks.to_string) {
            Some(hook) => hook(self, host, r),
            None => Ok(None),
        }
    }

    /// Remembers that `object.name` (an engine object) just read as `nil` (see
    /// [`NativeHooks::nil_hint`]); called by `GetField` with the frame position.
    pub(super) fn note_nil_member(&mut self, object: Value, name: Value) {
        let Some(r) = self.native_ref(object).filter(|r| r.part.is_none()) else {
            return;
        };
        let has_hook = self
            .native_classes
            .get(r.class.0 as usize)
            .is_some_and(|e| e.hooks.nil_hint.is_some());
        let Some(frame) = self.fiber.frames.last().filter(|_| has_hook) else {
            return;
        };
        self.nil_member = Some(super::NilMember {
            reason: super::NilReason::Member {
                class: r.class,
                handle: r.handle,
                name: self.as_str(name).unwrap_or_default().to_owned(),
            },
            fiber: self.fiber_key,
            depth: self.fiber.frames.len(),
            code: std::rc::Rc::as_ptr(&frame.proto) as usize,
            ip: frame.ip,
        });
    }

    /// For a native that returns `nil`: when the very next instruction fails because of
    /// that `nil` (`find.object("Nope").x = 5`, `touch[0].x`), its error is
    /// `explain(&detail)` ("find.object found no object named 'Nope'"). The text is only
    /// made when that error happens, so a `nil` result in a loop costs nothing more.
    pub fn explain_nil(&mut self, explain: fn(&str) -> String, detail: String) {
        let Some(frame) = self.fiber.frames.last() else {
            return;
        };
        self.nil_member = Some(super::NilMember {
            reason: super::NilReason::Explain(explain, detail),
            fiber: self.fiber_key,
            depth: self.fiber.frames.len(),
            code: std::rc::Rc::as_ptr(&frame.proto) as usize,
            ip: frame.ip,
        });
    }

    /// The engine's explanation for a `nil` receiver, when that `nil` was read by the
    /// instruction right before this one (see [`Vm::note_nil_member`]).
    pub(super) fn nil_hint(&self, host: &H, noted: Option<super::NilMember>) -> Option<String> {
        let noted = noted?;
        let frame = self.fiber.frames.last()?;
        let adjacent = noted.fiber == self.fiber_key
            && noted.depth == self.fiber.frames.len()
            && noted.code == std::rc::Rc::as_ptr(&frame.proto) as usize
            && frame.ip == noted.ip + 1;
        if !adjacent {
            return None;
        }
        match noted.reason {
            super::NilReason::Member {
                class,
                handle,
                name,
            } => {
                let hook = self.entry(class).ok()?.hooks.nil_hint?;
                hook(host, class, handle, &name)
            }
            super::NilReason::Explain(explain, detail) => Some(explain(&detail)),
        }
    }

    fn entry(&self, class: NativeClassId) -> Result<&NativeClassEntry<H>, String> {
        self.native_classes
            .get(class.0 as usize)
            .ok_or_else(|| "internal error: unknown engine class".to_owned())
    }

    /// How messages name a host-backed value: `module 'game'` or the class name.
    pub(super) fn describe(&self, v: Value) -> String {
        match v.as_obj().and_then(|r| self.heap.host(r)) {
            Some(h) if self.is_module_class(h.native) => {
                format!(
                    "module '{}'",
                    self.native_class_name(h.native).unwrap_or("?")
                )
            }
            _ => self.type_name(v).to_owned(),
        }
    }

    /// True for an engine module's class.
    pub(super) fn is_module_class(&self, class: NativeClassId) -> bool {
        self.native_classes
            .get(class.0 as usize)
            .is_some_and(|e| e.module)
    }

    /// "the Sprite object was freed" when the class's `is_alive` hook says so. A part is
    /// checked with its owner's hook first (the message names the owner's class).
    #[inline(never)]
    pub(super) fn check_alive(&self, host: &H, target: NativeRef) -> Result<(), String> {
        let owner = target
            .part
            .and(target.value.as_obj())
            .and_then(|r| self.heap.host(r))
            .map(|h| h.owner)
            .filter(|&owner| owner != target.class);
        if let Some(owner) = owner {
            let entry = self.entry(owner)?;
            if entry
                .hooks
                .is_alive
                .is_some_and(|alive| !alive(host, target.handle))
            {
                return Err(format!("the {} object was freed", entry.name));
            }
        }
        let alive = self.entry(target.class)?.hooks.is_alive;
        match alive {
            Some(is_alive) if !is_alive(host, target.handle) => Err(format!(
                "the {} object was freed",
                self.type_name(target.value)
            )),
            _ => Ok(()),
        }
    }

    /// The native side of `object.name` (after methods and constants): a property or the
    /// dynamic member hook. `None` if neither has the name.
    #[inline(never)]
    pub(super) fn native_get(
        &mut self,
        host: &mut H,
        target: NativeRef,
        name: Value,
    ) -> Result<Option<Value>, Raise> {
        let entry = self.entry(target.class)?;
        let getter = name
            .as_obj()
            .and_then(|n| entry.properties.get(&n))
            .map(|p| p.get);
        let hook = entry.hooks.get_member;
        if getter.is_none() && hook.is_none() {
            return Ok(None);
        }
        self.check_alive(host, target)?;
        match (getter, hook) {
            (Some(get), _) => Ok(Some(get(self, host, target)?)),
            (None, Some(hook)) => Ok(hook(self, host, target, name)?),
            (None, None) => Ok(None),
        }
    }

    /// The native side of `object.name = value`: a property (type-checked) or the dynamic
    /// member hook. False if neither takes the name.
    #[inline(never)]
    pub(super) fn native_set(
        &mut self,
        host: &mut H,
        target: NativeRef,
        name: Value,
        value: Value,
    ) -> Result<bool, Raise> {
        let entry = self.entry(target.class)?;
        let property = name
            .as_obj()
            .and_then(|n| entry.properties.get(&n))
            .cloned();
        let hook = entry.hooks.set_member;
        if let Some(property) = property {
            self.check_alive(host, target)?;
            let name_text = self.as_str(name).unwrap_or("?");
            let Some(set) = property.set else {
                return Err(format!(
                    "cannot assign to read-only property '{name_text}' of {}",
                    self.describe(target.value)
                )
                .into());
            };
            let lock = if matches!(property.ty, LockType::Class(_)) {
                LockType::Any
            } else {
                property.ty
            };
            let core = self
                .core_module
                .ok_or_else(|| "internal error: the core module is missing".to_owned())?;
            let value = self
                .check_lock(value, &lock, core)
                .map_err(|found| lock_error(&found, name_text, lock.name()))?;
            set(self, host, target, value)?;
            return Ok(true);
        }
        match hook {
            Some(hook) => {
                self.check_alive(host, target)?;
                Ok(hook(self, host, target, name, value)?)
            }
            None => Ok(false),
        }
    }

    /// True if the engine class has a property named `name`.
    pub(super) fn has_native_property(&self, class: NativeClassId, name: GcRef) -> bool {
        self.native_classes
            .get(class.0 as usize)
            .is_some_and(|e| e.properties.contains_key(&name))
    }

    /// Property names of an engine class, for "did you mean" hints.
    pub(super) fn native_property_names(&self, class: NativeClassId) -> Vec<&str> {
        self.native_classes
            .get(class.0 as usize)
            .map(|e| {
                e.properties
                    .keys()
                    .filter_map(|&k| self.as_str(Value::Obj(k)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The error for a script class member that reuses a property name of its engine base.
    pub(super) fn native_property_clash(
        &self,
        native: NativeClassId,
        kind: &str,
        name: &str,
        class: &str,
    ) -> String {
        let engine = self.native_class_name(native).unwrap_or("?");
        native_clash(kind, name, class, "property", engine)
    }

    /// Calls a host object (the call hook); the object is in stack slot `base`, the
    /// arguments above it.
    #[inline(never)]
    pub(super) fn call_host_object(
        &mut self,
        host: &mut H,
        target: NativeRef,
        base: usize,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let Some(call) = self.entry(target.class)?.hooks.call else {
            return Err(self.not_callable(target.value).into());
        };
        self.check_alive(host, target)?;
        // The arguments stay on the stack (rooted) while the hook runs.
        let args: Vec<Value> = self.fiber.stack[base + 1..base + 1 + argc].to_vec();
        let result = call(self, host, target, &args)?;
        self.fiber.stack.truncate(base);
        self.fiber.stack.push(result);
        Ok(CallOutcome::Done)
    }

    /// True if objects of the engine class can be called (it has a call hook).
    pub(super) fn has_call_hook(&self, class: NativeClassId) -> bool {
        self.native_classes
            .get(class.0 as usize)
            .is_some_and(|e| e.hooks.call.is_some())
    }

    /// `object[index]` on a host object (the index hook).
    #[inline(never)]
    pub(super) fn host_get_index(
        &mut self,
        host: &mut H,
        target: NativeRef,
        index: Value,
    ) -> Result<Value, Raise> {
        let Some(get) = self.entry(target.class)?.hooks.get_index else {
            return Err(format!("cannot index {}", self.describe(target.value)).into());
        };
        self.check_alive(host, target)?;
        Ok(get(self, host, target, index)?)
    }

    /// `object[index] = value` on a host object (the index hook).
    #[inline(never)]
    pub(super) fn host_set_index(
        &mut self,
        host: &mut H,
        target: NativeRef,
        index: Value,
        value: Value,
    ) -> Result<(), Raise> {
        let Some(set) = self.entry(target.class)?.hooks.set_index else {
            return Err(format!(
                "cannot assign to an index of {}",
                self.describe(target.value)
            )
            .into());
        };
        self.check_alive(host, target)?;
        Ok(set(self, host, target, index, value)?)
    }

    /// The empty `init` of an engine class (see `NativeClassEntry::empty_init`).
    pub(super) fn native_empty_init(&self, class: NativeClassId) -> Option<Value> {
        self.native_classes
            .get(class.0 as usize)
            .map(|e| e.empty_init)
    }

    /// The operator hook of a host-backed value's engine class (a host object, or an
    /// instance of a script class with an engine base).
    pub(super) fn operator_hook(&self, v: Value) -> Option<NativeOperator<H>> {
        let target = self.native_ref(v)?;
        self.native_classes
            .get(target.class.0 as usize)?
            .hooks
            .operator
    }

    /// Runs the operator hook of the first host-backed operand that has one.
    #[inline(never)]
    pub(super) fn native_operator(
        &mut self,
        host: &mut H,
        op: NativeOp,
        a: Value,
        b: Value,
    ) -> Result<Option<Value>, Raise> {
        let Some(hook) = self.operator_hook(a).or_else(|| self.operator_hook(b)) else {
            return Ok(None);
        };
        Ok(hook(self, host, op, a, b)?)
    }

    /// Creates the engine object of a new instance of `class` (a script class whose engine
    /// base is `native`).
    #[inline(never)]
    pub(super) fn construct_native_base(
        &mut self,
        host: &mut H,
        native: NativeClassId,
        class: &str,
    ) -> Result<NativeLink, Raise> {
        let entry = self.entry(native)?;
        let Some(construct) = entry.construct else {
            return Err(format!(
                "cannot create {class}: engine class {} cannot be created by scripts",
                entry.name
            )
            .into());
        };
        let handle = construct(self, host, native, &[])?;
        Ok(NativeLink {
            class: native,
            handle,
        })
    }

    /// `EngineClass(args)`: creates the engine object and its host object, which replaces the
    /// class in stack slot `base`.
    #[inline(never)]
    pub(super) fn construct_host_object(
        &mut self,
        host: &mut H,
        class_obj: GcRef,
        native: NativeClassId,
        base: usize,
        argc: usize,
    ) -> Result<CallOutcome, Raise> {
        let entry = self.entry(native)?;
        let construct = entry.construct.filter(|_| entry.constructible);
        let Some(construct) = construct else {
            return Err(format!("engine class {} cannot be created by scripts", entry.name).into());
        };
        // The arguments stay on the stack (rooted) while the constructor runs.
        let args: Vec<Value> = self.fiber.stack[base + 1..base + 1 + argc].to_vec();
        let handle = construct(self, host, native, &args)?;
        let object = Value::Obj(self.heap.alloc(Object::Host(HostObj {
            class: class_obj,
            native,
            handle,
            part: None,
            owner: native,
        })));
        self.fiber.stack[base] = object;
        let created = self.native_created(
            host,
            NativeRef {
                value: object,
                class: native,
                handle,
                part: None,
            },
        );
        if created.is_err() {
            self.construction_failed(host, vec![object], Value::Nil);
        }
        created?;
        self.fiber.stack.truncate(base + 1);
        Ok(CallOutcome::Done)
    }

    /// The engine-backed instances whose construction the frames above `depth` belong to
    /// (the receivers of their `init` and field initializer frames), for
    /// [`Vm::construction_failed`] when those frames are dropped by an error.
    pub(super) fn failed_constructions(&self, depth: usize) -> Vec<Value> {
        let mut failed: Vec<Value> = Vec::new();
        for frame in self.fiber.frames.iter().skip(depth) {
            if frame.kind == FrameKind::Normal {
                continue;
            }
            let receiver = self.fiber.stack[frame.base];
            let new = !failed.iter().any(|v| v.as_obj() == receiver.as_obj());
            if new && self.native_ref(receiver).is_some() {
                failed.push(receiver);
            }
        }
        failed
    }

    /// Runs `on_construct_failed` for objects whose construction failed after their engine
    /// object was created (§24.7). The objects and `keep` stay on the stack (rooted) while the
    /// hooks run.
    #[inline(never)]
    pub(super) fn construction_failed(&mut self, host: &mut H, objects: Vec<Value>, keep: Value) {
        if objects.is_empty() {
            return;
        }
        let height = self.fiber.stack.len();
        self.fiber.stack.push(keep);
        self.fiber.stack.extend_from_slice(&objects);
        for object in objects {
            let Some(target) = self.native_ref(object) else {
                continue;
            };
            let hook = self
                .native_classes
                .get(target.class.0 as usize)
                .and_then(|e| e.hooks.on_construct_failed);
            if let Some(hook) = hook {
                hook(self, host, target);
            }
        }
        self.truncate_stack(height);
    }

    /// Runs the `on_create` hook for a new object (which is rooted on the stack).
    #[inline(never)]
    pub(super) fn native_created(&mut self, host: &mut H, target: NativeRef) -> Result<(), Raise> {
        if let Some(hook) = self.entry(target.class)?.hooks.on_create {
            hook(self, host, target)?;
        }
        Ok(())
    }
}
