//! The garbage-collected heap (`docs/murkapl.md` §19).
//!
//! An arena `Vec<Slot>` with a free list; [`GcRef`] is a slot index. The collector is a
//! precise, non-moving, stop-the-world mark and sweep. The VM marks the roots and then calls
//! [`Heap::trace`] and [`Heap::sweep`]; collection only happens at VM safe points, never
//! inside a native function (unless the native calls back into the VM, see `Vm::call`), so
//! native code can hold unrooted references to fresh objects.
//!
//! The string intern table is **weak**: an interned string lives as long as something else
//! references it (a module constant, a map key, a VM root). Runtime strings become interned
//! when they are used as map keys, so a game that builds many distinct keys over time does
//! not leak them.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use murka_i18n::t;

use crate::bytecode::{FunctionProto, HandlerProto, LockType, ModuleProto};
use crate::diagnostic::TraceEntry;
use crate::map::{Key, MapObj};
use crate::value::{GcRef, Value};

/// An immutable string with cached metadata.
#[derive(Debug)]
pub struct StrObj {
    text: Box<str>,
    hash: u32,
    char_count: u32,
    ascii: bool,
    /// This object is the canonical copy in the intern table.
    interned: bool,
    /// Byte offsets of every [`CHAR_INDEX_STRIDE`]-th character, built on the first indexed
    /// access to a long non-ASCII string (never for ASCII strings).
    char_index: OnceCell<Box<[u32]>>,
}

/// Distance in characters between two entries of [`StrObj::char_index`]: a 4-byte entry per
/// 32 characters is under 7% of the text for Cyrillic.
const CHAR_INDEX_STRIDE: usize = 32;
/// Non-ASCII strings with fewer characters are scanned from the start (no index).
const CHAR_INDEX_MIN_CHARS: usize = 4 * CHAR_INDEX_STRIDE;

impl StrObj {
    /// Wraps `text`. Callers check the length limit first; longer text is clamped in the
    /// cached character count only.
    pub fn new(text: impl Into<Box<str>>) -> Self {
        let text: Box<str> = text.into();
        let ascii = text.is_ascii();
        let char_count = if ascii {
            text.len()
        } else {
            text.chars().count()
        };
        StrObj {
            hash: fnv1a(text.as_bytes()),
            char_count: u32::try_from(char_count).unwrap_or(u32::MAX),
            ascii,
            interned: false,
            char_index: OnceCell::new(),
            text,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Length in characters (Unicode scalar values), as `len()` reports it (§11.2).
    pub fn char_count(&self) -> u32 {
        self.char_count
    }

    /// Only ASCII characters: character positions are byte positions (the O(1) fast path).
    pub fn is_ascii(&self) -> bool {
        self.ascii
    }

    pub fn hash(&self) -> u32 {
        self.hash
    }

    /// Byte offset of character number `index` (`index >= char_count` gives the length).
    /// O(1) for ASCII; for other strings a short scan from the nearest indexed character.
    pub fn byte_offset(&self, index: usize) -> usize {
        if self.ascii {
            return index.min(self.text.len());
        }
        if index >= self.char_count as usize {
            return self.text.len();
        }
        let (from, skip) = if self.char_count as usize >= CHAR_INDEX_MIN_CHARS {
            let table = self.char_index.get_or_init(|| self.build_char_index());
            let entry = index / CHAR_INDEX_STRIDE;
            (table[entry] as usize, index % CHAR_INDEX_STRIDE)
        } else {
            (0, index)
        };
        self.text[from..]
            .char_indices()
            .nth(skip)
            .map_or(self.text.len(), |(b, _)| from + b)
    }

    /// The character number `index`, or `None` past the end.
    pub fn char_at(&self, index: usize) -> Option<char> {
        if self.ascii {
            return self.text.as_bytes().get(index).map(|&b| char::from(b));
        }
        self.text.get(self.byte_offset(index)..)?.chars().next()
    }

    fn build_char_index(&self) -> Box<[u32]> {
        self.text
            .char_indices()
            .step_by(CHAR_INDEX_STRIDE)
            // Strings are limited to `i32::MAX` bytes, so offsets fit in a u32.
            .map(|(b, _)| u32::try_from(b).unwrap_or(u32::MAX))
            .collect()
    }
}

/// FNV-1a: deterministic across runs and platforms (no hash-order effects visible, §26).
fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// How a closure finds one captured variable (`docs/murkapl.md` §21.2).
#[derive(Clone, Copy, Debug)]
pub enum Upvalue {
    /// The variable still lives on a fiber stack: the fiber's slot (`Vm::fiber_key`, the
    /// root fiber has its own key) and the absolute stack index.
    Open(u32, usize),
    /// The variable's frame (or `for` iteration) ended; the value moved here.
    Closed(Value),
}

/// A script function value: a prototype, the module whose variables it uses and the
/// captured variables of enclosing functions.
#[derive(Debug)]
pub struct Closure {
    pub proto: Rc<FunctionProto>,
    pub module: GcRef,
    /// `Object::Upvalue` references, in the order of `proto.upvalues`.
    pub upvalues: Box<[GcRef]>,
}

/// Where a module is in its life (§13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleState {
    /// Its top-level code is running; a cyclic import sees it like this.
    Loading,
    Loaded,
    /// Its top-level code raised an error. The VM forgets it, but modules that imported it
    /// in a cycle may still hold the object.
    Failed,
}

/// A loaded module.
#[derive(Debug)]
pub struct ModuleObj {
    /// The path it was loaded from (its identity).
    pub path: String,
    pub proto: Rc<ModuleProto>,
    pub vars: Vec<Value>,
    /// `defined[i]`: variable `i` was stored at least once. While the module is loading, other
    /// modules may only read defined names (§13.4).
    pub defined: Vec<bool>,
    pub state: ModuleState,
    /// `proto.constants` turned into values (strings interned).
    pub constants: Vec<Value>,
    /// `proto.globals[i]` is the VM's global number `global_slots[i]`.
    pub global_slots: Vec<u32>,
    /// The functions of `proto.handlers`, in the same order.
    pub handlers: Vec<Value>,
}

/// A core-library module such as `math` (a fixed set of named members). The general native
/// module mechanism comes with the engine bindings (§24.1).
#[derive(Debug)]
pub struct BuiltinModule {
    pub name: String,
    pub members: HashMap<String, Value>,
}

/// A native function value; the id indexes the VM's native function table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeId(pub u32);

/// The function of a bound method.
#[derive(Clone, Copy, Debug)]
pub enum BoundTarget {
    /// A built-in method of lists, maps or strings.
    Native(NativeId),
    /// A class method (a closure or native function value).
    Func(Value),
}

/// A method taken as a value (`f = xs.push`, `f = player.hit`): the receiver plus the method.
#[derive(Clone, Copy, Debug)]
pub struct BoundMethod {
    pub receiver: Value,
    pub method: BoundTarget,
}

/// An engine class registered by the host (§24.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeClassId(pub u32);

/// The engine object behind a host object or an instance of a class with a native base
/// (§24.2), opaque to the VM (the engine packs, for example, a node id and its generation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeHandle(pub u64);

/// The engine object of a host-backed value: its engine class and handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeLink {
    pub class: NativeClassId,
    pub handle: NativeHandle,
}

/// What kind of class a class object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    /// Declared in a script (`class Player ... end`).
    Script,
    /// An engine class registered by the host (§24.2).
    Native,
    /// The class of an engine module's singleton object (`game`, `camera`); never visible
    /// to scripts as a class.
    Module,
}

/// An object owned by the host (§24.2): an engine object, an engine module's singleton, or a
/// part of an engine object (`obj.texture`: the owner's handle plus a part id).
#[derive(Clone, Copy, Debug)]
pub struct HostObj {
    /// The class object (kind `Native` or `Module`).
    pub class: GcRef,
    pub native: NativeClassId,
    pub handle: NativeHandle,
    /// `Some` for a part of the object `handle` refers to. Parts are never finalized.
    pub part: Option<u32>,
    /// The engine class of the object `handle` refers to: `native` itself, or for a part the
    /// owner's class (its `is_alive` hook says whether the part is still usable).
    pub owner: NativeClassId,
}

/// A field slot of a class (§21.3). Inherited fields come first.
#[derive(Clone, Debug)]
pub struct FieldDesc {
    /// Interned field name.
    pub name: GcRef,
    pub lock: Option<LockType>,
    /// The class that declared the field.
    pub owner: GcRef,
}

/// A method or constant of a class, with the class that declared it.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub value: Value,
    pub owner: GcRef,
}

/// A class (§21.3). Methods and constants of the parents are copied into the child when it
/// is created, so lookups never walk the parent chain; `super` starts from `superclass`.
#[derive(Debug)]
pub struct ClassObj {
    pub name: String,
    pub kind: ClassKind,
    pub superclass: Option<GcRef>,
    /// Engine base class: the class itself for an engine class, inherited from the parent
    /// for a script class.
    pub native_base: Option<NativeClassId>,
    /// The module that declared the class; class names in its field locks are looked up
    /// there.
    pub module: GcRef,
    pub fields: Vec<FieldDesc>,
    /// Interned name to index into `fields` and into the instances' field slots.
    pub field_index: HashMap<GcRef, u16>,
    pub methods: HashMap<GcRef, Member>,
    pub constants: HashMap<GcRef, Member>,
    /// Closure that stores this class's declared field defaults into a new instance.
    pub field_init: Option<GcRef>,
    /// Bit `i` is set when the class (or a parent) defines engine callback `i` (see
    /// `vm::CALLBACK_NAMES`), so the engine skips calls into the VM for undefined ones.
    pub callback_mask: u32,
    /// Event handlers: the parents' first, then the class's own (engine-api.md §7.1).
    pub handlers: Vec<ClassHandler>,
}

/// An event handler of a class: its declaration and its method.
#[derive(Clone, Debug)]
pub struct ClassHandler {
    pub decl: Rc<HandlerProto>,
    pub function: GcRef,
}

/// An instance of a class.
#[derive(Debug)]
pub struct InstanceObj {
    pub class: GcRef,
    /// One value per entry of the class's `fields`.
    pub fields: Vec<Value>,
    /// Engine object of an instance whose class has a native base (created before the
    /// instance, §9.2).
    pub native: Option<NativeLink>,
    /// For `Error` instances: where the error was first raised. Kept here (not only as the
    /// script-visible `trace` list of strings) so an error that is caught, rethrown and
    /// finally not caught is still reported with its original locations.
    pub origin: Option<Box<ErrorOrigin>>,
}

/// Where an `Error` was first raised, and the hint lines of the VM or native error that
/// made it (shown under the uncaught error, never part of its `message`).
#[derive(Clone, Debug, Default)]
pub struct ErrorOrigin {
    pub trace: Vec<TraceEntry>,
    pub hints: Vec<String>,
}

/// `range(start, stop, step)`: immutable, `step != 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeObj {
    pub start: i64,
    pub stop: i64,
    pub step: i64,
}

impl RangeObj {
    /// Number of values (computed without overflow), or `None` if it does not fit in an int.
    pub fn len(&self) -> Option<i64> {
        let (start, stop, step) = (
            i128::from(self.start),
            i128::from(self.stop),
            i128::from(self.step),
        );
        let n = if step > 0 {
            (stop - start + step - 1) / step
        } else {
            (start - stop - step - 1) / -step
        };
        // At most 2^64 values.
        i64::try_from(n.max(0)).ok()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    pub fn contains(&self, v: i64) -> bool {
        let in_bounds = if self.step > 0 {
            self.start <= v && v < self.stop
        } else {
            self.stop < v && v <= self.start
        };
        in_bounds && (i128::from(v) - i128::from(self.start)) % i128::from(self.step) == 0
    }
}

/// The state of one `for` loop (`IterInit` / `IterNext`).
#[derive(Clone, Copy, Debug)]
pub enum IterState {
    /// Reads the list's current length on every step (§7.4).
    List { list: GcRef, index: usize },
    /// `pos` is an entry position; `version` the map's version when the loop started.
    Map {
        map: GcRef,
        pos: usize,
        version: u32,
    },
    Range {
        next: i64,
        stop: i64,
        step: i64,
        index: i64,
    },
    Str {
        string: GcRef,
        byte: usize,
        index: i64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct IterObj {
    pub state: IterState,
    /// Two loop variables: (index, value) for sequences, (key, value) for maps.
    pub pairs: bool,
}

#[derive(Debug)]
pub enum Object {
    String(StrObj),
    List(Vec<Value>),
    Map(MapObj),
    Closure(Closure),
    Upvalue(Upvalue),
    Module(ModuleObj),
    BuiltinModule(BuiltinModule),
    Native(NativeId),
    BoundMethod(BoundMethod),
    Range(RangeObj),
    Iterator(IterObj),
    Class(ClassObj),
    Instance(InstanceObj),
    Host(HostObj),
}

impl Object {
    /// Approximate heap bytes owned by the object, for the allocation-debt trigger.
    fn extra_bytes(&self) -> usize {
        const VALUE: usize = std::mem::size_of::<Value>();
        match self {
            Object::String(s) => s.text.len(),
            Object::List(items) => items.capacity() * VALUE,
            Object::Map(m) => m.byte_size(),
            Object::Module(m) => {
                (m.vars.len() + m.constants.len() + m.handlers.len()) * VALUE
                    + m.defined.len()
                    + m.path.len()
                    + m.global_slots.len() * 4
            }
            Object::BuiltinModule(m) => m.members.len() * (VALUE + 32),
            Object::Closure(c) => c.upvalues.len() * std::mem::size_of::<GcRef>(),
            Object::Class(c) => {
                c.name.len()
                    + (c.fields.len() + c.methods.len() + c.constants.len() + c.handlers.len()) * 48
            }
            Object::Instance(i) => {
                i.fields.capacity() * VALUE
                    + i.origin.as_ref().map_or(0, |o| {
                        o.trace.len() * std::mem::size_of::<TraceEntry>()
                            + o.trace.iter().map(|e| e.function.len()).sum::<usize>()
                            + o.hints.iter().map(String::len).sum::<usize>()
                    })
            }
            Object::Upvalue(_)
            | Object::Native(_)
            | Object::BoundMethod(_)
            | Object::Range(_)
            | Object::Iterator(_)
            | Object::Host(_) => 0,
        }
    }
}

struct Slot {
    object: Option<Object>,
    marked: bool,
    /// Incremented every time the slot is freed; debug builds compare it with the reference.
    generation: u32,
}

/// Collector tuning.
#[derive(Clone, Copy, Debug)]
pub struct GcConfig {
    /// Collect at every safe point after any allocation (for tests).
    pub stress: bool,
    /// No collection is requested while fewer bytes than this are allocated.
    pub min_heap_bytes: usize,
    /// The next collection is requested when the heap grows to `live × growth_factor`.
    pub growth_factor: usize,
}

impl Default for GcConfig {
    fn default() -> Self {
        GcConfig {
            stress: cfg!(feature = "gc-stress"),
            min_heap_bytes: 1 << 20,
            growth_factor: 2,
        }
    }
}

/// Counters for tests and tooling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapStats {
    pub live_objects: usize,
    pub bytes: usize,
    pub collections: u64,
}

pub struct Heap {
    slots: Vec<Slot>,
    free: Vec<u32>,
    bytes: usize,
    next_gc: usize,
    config: GcConfig,
    pending: bool,
    collections: u64,
    live_objects: usize,
    /// Interned strings (constants, names, map keys). Weak: see the module docs.
    interned: HashMap<Box<str>, GcRef>,
    gray: Vec<GcRef>,
    /// Engine objects whose VM object was freed by the last sweeps, for the host's
    /// finalizers (engine-api.md §19 item 7). Parts are not included.
    freed_natives: Vec<NativeLink>,
}

const SLOT_BYTES: usize = std::mem::size_of::<Slot>();

impl Heap {
    pub fn new(config: GcConfig) -> Self {
        Heap {
            slots: Vec::new(),
            free: Vec::new(),
            bytes: 0,
            next_gc: config.min_heap_bytes,
            config,
            pending: false,
            collections: 0,
            live_objects: 0,
            interned: HashMap::new(),
            gray: Vec::new(),
            freed_natives: Vec::new(),
        }
    }

    /// Takes the engine objects whose VM objects were freed since the last call.
    pub fn take_freed_natives(&mut self) -> Vec<NativeLink> {
        std::mem::take(&mut self.freed_natives)
    }

    pub fn stats(&self) -> HeapStats {
        HeapStats {
            live_objects: self.live_objects,
            bytes: self.bytes,
            collections: self.collections,
        }
    }

    /// True when the VM should collect at its next safe point.
    pub fn gc_pending(&self) -> bool {
        self.pending
    }

    /// Counts `bytes` a list or map gained after it was allocated (`push`, a new key). Only
    /// counted bytes schedule collections, so without this a loop that fills a fresh list
    /// each time (one allocation, megabytes of items) would pile up garbage without bound.
    pub fn note_growth(&mut self, bytes: usize) {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > self.next_gc {
            self.pending = true;
        }
    }

    pub fn alloc(&mut self, object: Object) -> GcRef {
        self.bytes = self.bytes.saturating_add(SLOT_BYTES + object.extra_bytes());
        if self.config.stress || self.bytes > self.next_gc {
            self.pending = true;
        }
        self.live_objects += 1;
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.object = Some(object);
            slot.marked = false;
            return self.make_ref(index);
        }
        // More than u32::MAX live objects cannot fit in memory on any target we support.
        let index = u32::try_from(self.slots.len()).expect("heap slot index overflow");
        self.slots.push(Slot {
            object: Some(object),
            marked: false,
            generation: 0,
        });
        self.make_ref(index)
    }

    fn make_ref(&self, index: u32) -> GcRef {
        #[cfg(debug_assertions)]
        {
            GcRef {
                index,
                generation: self.slots[index as usize].generation,
            }
        }
        #[cfg(not(debug_assertions))]
        {
            GcRef { index }
        }
    }

    fn slot(&self, r: GcRef) -> &Slot {
        let slot = &self.slots[r.index as usize];
        #[cfg(debug_assertions)]
        assert_eq!(
            slot.generation, r.generation,
            "stale GcRef {r:?}: the object was freed"
        );
        slot
    }

    /// The object behind a reference.
    ///
    /// # Panics
    /// On a reference to a freed object (a VM bug: something was not rooted).
    pub fn get(&self, r: GcRef) -> &Object {
        self.slot(r)
            .object
            .as_ref()
            .expect("GcRef points to a freed object")
    }

    pub fn get_mut(&mut self, r: GcRef) -> &mut Object {
        #[cfg(debug_assertions)]
        {
            let _ = self.slot(r);
        }
        self.slots[r.index as usize]
            .object
            .as_mut()
            .expect("GcRef points to a freed object")
    }

    pub fn alloc_string(&mut self, text: impl Into<Box<str>>) -> GcRef {
        self.alloc(Object::String(StrObj::new(text)))
    }

    /// Returns the interned string object for `text`, creating it if needed.
    pub fn intern(&mut self, text: &str) -> GcRef {
        if let Some(&r) = self.interned.get(text) {
            return r;
        }
        let mut s = StrObj::new(text);
        s.interned = true;
        let r = self.alloc(Object::String(s));
        self.interned.insert(text.into(), r);
        r
    }

    /// The canonical (interned) copy of the string `r`, interning `r` itself if no copy
    /// exists yet. `r` must be a string.
    pub fn intern_ref(&mut self, r: GcRef) -> GcRef {
        let text: Box<str> = match self.get(r) {
            Object::String(s) if s.interned => return r,
            Object::String(s) => match self.interned.get(s.as_str()) {
                Some(&canonical) => return canonical,
                None => s.as_str().into(),
            },
            _ => return r,
        };
        if let Object::String(s) = self.get_mut(r) {
            s.interned = true;
        }
        self.interned.insert(text, r);
        r
    }

    /// The string object behind a value, if it is one.
    pub fn as_string(&self, v: Value) -> Option<&StrObj> {
        match v {
            Value::Obj(r) => match self.get(r) {
                Object::String(s) => Some(s),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn module(&self, r: GcRef) -> Option<&ModuleObj> {
        match self.get(r) {
            Object::Module(m) => Some(m),
            _ => None,
        }
    }

    pub fn module_mut(&mut self, r: GcRef) -> Option<&mut ModuleObj> {
        match self.get_mut(r) {
            Object::Module(m) => Some(m),
            _ => None,
        }
    }

    pub fn list(&self, r: GcRef) -> Option<&Vec<Value>> {
        match self.get(r) {
            Object::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn list_mut(&mut self, r: GcRef) -> Option<&mut Vec<Value>> {
        match self.get_mut(r) {
            Object::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn map(&self, r: GcRef) -> Option<&MapObj> {
        match self.get(r) {
            Object::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn map_mut(&mut self, r: GcRef) -> Option<&mut MapObj> {
        match self.get_mut(r) {
            Object::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn class(&self, r: GcRef) -> Option<&ClassObj> {
        match self.get(r) {
            Object::Class(c) => Some(c),
            _ => None,
        }
    }

    pub fn class_mut(&mut self, r: GcRef) -> Option<&mut ClassObj> {
        match self.get_mut(r) {
            Object::Class(c) => Some(c),
            _ => None,
        }
    }

    pub fn instance(&self, r: GcRef) -> Option<&InstanceObj> {
        match self.get(r) {
            Object::Instance(i) => Some(i),
            _ => None,
        }
    }

    pub fn instance_mut(&mut self, r: GcRef) -> Option<&mut InstanceObj> {
        match self.get_mut(r) {
            Object::Instance(i) => Some(i),
            _ => None,
        }
    }

    /// True if class `class` is `ancestor` or inherits from it.
    pub fn is_subclass(&self, class: GcRef, ancestor: GcRef) -> bool {
        let mut current = Some(class);
        while let Some(c) = current {
            if c == ancestor {
                return true;
            }
            current = self.class(c).and_then(|c| c.superclass);
        }
        false
    }

    /// True if `v` is an instance of `class` or of a subclass (script or engine objects).
    pub fn is_instance_of(&self, v: Value, class: GcRef) -> bool {
        match v {
            Value::Obj(r) => match self.get(r) {
                Object::Instance(i) => self.is_subclass(i.class, class),
                Object::Host(h) => self.is_subclass(h.class, class),
                _ => false,
            },
            _ => false,
        }
    }

    pub fn host(&self, r: GcRef) -> Option<&HostObj> {
        match self.get(r) {
            Object::Host(h) => Some(h),
            _ => None,
        }
    }

    /// The key to look `v` up with, or `None` if no map can contain it (nil, NaN, or a string
    /// that is not interned: every string key in a map is interned).
    pub fn lookup_key(&self, v: Value) -> Option<Key> {
        match v {
            Value::Nil => None,
            Value::Bool(b) => Some(Key::Bool(b)),
            Value::Int(i) => Some(Key::Int(i)),
            Value::Float(f) => float_key(f).map(|(k, _)| k),
            Value::Obj(r) => match self.get(r) {
                Object::String(s) if s.interned => Some(Key::Obj(r.index)),
                Object::String(s) => self.interned.get(s.as_str()).map(|c| Key::Obj(c.index)),
                _ => Some(Key::Obj(r.index)),
            },
        }
    }

    /// The key to store `v` under and the normalized key value to keep in the map. Strings
    /// are interned; integral floats become ints (§10.2).
    pub fn insert_key(&mut self, v: Value) -> Result<(Key, Value), String> {
        match v {
            Value::Nil => Err(t!(LangMapKeyNil)),
            Value::Bool(b) => Ok((Key::Bool(b), v)),
            Value::Int(i) => Ok((Key::Int(i), v)),
            Value::Float(f) => float_key(f).ok_or_else(|| t!(LangMapKeyNan)),
            Value::Obj(r) => {
                let r = self.intern_ref(r);
                Ok((Key::Obj(r.index), Value::Obj(r)))
            }
        }
    }

    // ---- collection -------------------------------------------------------------------------

    /// Marks a root value.
    pub fn mark_value(&mut self, v: Value) {
        if let Value::Obj(r) = v {
            self.mark_ref(r);
        }
    }

    pub fn mark_ref(&mut self, r: GcRef) {
        let slot = &self.slots[r.index as usize];
        #[cfg(debug_assertions)]
        assert_eq!(
            slot.generation, r.generation,
            "stale GcRef {r:?} reached by GC"
        );
        if slot.marked || slot.object.is_none() {
            return;
        }
        self.slots[r.index as usize].marked = true;
        self.gray.push(r);
    }

    /// Marks everything reachable from the marked objects.
    pub fn trace(&mut self) {
        let mut children: Vec<Value> = Vec::new();
        while let Some(r) = self.gray.pop() {
            children.clear();
            match self.get(r) {
                Object::String(_) | Object::Native(_) | Object::Range(_) => {}
                Object::List(items) => children.extend_from_slice(items),
                Object::Map(m) => {
                    for (k, v) in m.iter() {
                        children.push(k);
                        children.push(v);
                    }
                }
                Object::Closure(c) => {
                    children.push(Value::Obj(c.module));
                    children.extend(c.upvalues.iter().map(|&u| Value::Obj(u)));
                }
                // An open upvalue's variable is on the stack, which is a root.
                Object::Upvalue(Upvalue::Open(..)) => {}
                Object::Upvalue(Upvalue::Closed(v)) => children.push(*v),
                Object::Module(m) => {
                    children.extend_from_slice(&m.vars);
                    children.extend_from_slice(&m.constants);
                    children.extend_from_slice(&m.handlers);
                }
                Object::BuiltinModule(m) => children.extend(m.members.values().copied()),
                Object::BoundMethod(b) => {
                    children.push(b.receiver);
                    if let BoundTarget::Func(f) = b.method {
                        children.push(f);
                    }
                }
                Object::Class(c) => {
                    children.push(Value::Obj(c.module));
                    children.extend(c.superclass.map(Value::Obj));
                    children.extend(c.field_init.map(Value::Obj));
                    for f in &c.fields {
                        children.push(Value::Obj(f.name));
                        children.push(Value::Obj(f.owner));
                    }
                    for (&name, m) in c.methods.iter().chain(c.constants.iter()) {
                        children.push(Value::Obj(name));
                        children.push(m.value);
                        children.push(Value::Obj(m.owner));
                    }
                    children.extend(c.handlers.iter().map(|h| Value::Obj(h.function)));
                }
                Object::Instance(i) => {
                    children.push(Value::Obj(i.class));
                    children.extend_from_slice(&i.fields);
                }
                Object::Host(h) => children.push(Value::Obj(h.class)),
                Object::Iterator(it) => children.push(Value::Obj(match it.state {
                    IterState::List { list, .. } => list,
                    IterState::Map { map, .. } => map,
                    IterState::Str { string, .. } => string,
                    IterState::Range { .. } => continue,
                })),
            }
            for &child in &children {
                self.mark_value(child);
            }
        }
    }

    /// Frees every unmarked object and schedules the next collection.
    pub fn sweep(&mut self) {
        // The intern table is weak: forget strings that are about to be freed.
        let slots = &self.slots;
        self.interned.retain(|_, r| slots[r.index as usize].marked);
        let mut live_bytes = 0usize;
        let mut live_objects = 0usize;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            match &slot.object {
                None => {}
                Some(object) if slot.marked => {
                    slot.marked = false;
                    live_bytes += SLOT_BYTES + object.extra_bytes();
                    live_objects += 1;
                }
                Some(object) => {
                    match object {
                        Object::Host(h) if h.part.is_none() => {
                            self.freed_natives.push(NativeLink {
                                class: h.native,
                                handle: h.handle,
                            });
                        }
                        Object::Instance(InstanceObj {
                            native: Some(link), ..
                        }) => self.freed_natives.push(*link),
                        _ => {}
                    }
                    slot.object = None;
                    slot.generation = slot.generation.wrapping_add(1);
                    // `index` came from a u32 when the slot was created.
                    self.free.push(index as u32);
                }
            }
        }
        self.bytes = live_bytes;
        self.live_objects = live_objects;
        self.next_gc = self
            .config
            .min_heap_bytes
            .max(live_bytes.saturating_mul(self.config.growth_factor));
        self.pending = false;
        self.collections += 1;
    }
}

/// The key of a float: integral values in the int range are the int key; NaN has none.
fn float_key(f: f64) -> Option<(Key, Value)> {
    // 2^63: the first float above the int range.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if f.is_nan() {
        None
    } else if f.trunc() == f && (-LIMIT..LIMIT).contains(&f) {
        // Integral and in range, so the conversion is exact (-0.0 becomes 0).
        let i = f as i64;
        Some((Key::Int(i), Value::Int(i)))
    } else {
        Some((Key::Float(f.to_bits()), Value::Float(f)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heap() -> Heap {
        Heap::new(GcConfig {
            stress: false,
            min_heap_bytes: 1 << 20,
            growth_factor: 2,
        })
    }

    fn collect(h: &mut Heap, roots: &[Value]) {
        for &r in roots {
            h.mark_value(r);
        }
        h.trace();
        h.sweep();
    }

    #[test]
    fn unreachable_objects_are_freed_and_slots_reused() {
        let mut h = heap();
        let a = h.alloc_string("a");
        let b = h.alloc_string("b");
        collect(&mut h, &[Value::Obj(a)]);
        assert_eq!(h.stats().live_objects, 1);
        assert_eq!(h.as_string(Value::Obj(a)).unwrap().as_str(), "a");
        let c = h.alloc_string("c");
        assert_eq!(c.index(), b.index(), "freed slot is reused");
        assert_eq!(h.stats().collections, 1);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "stale GcRef")]
    fn stale_reference_panics_in_debug() {
        let mut h = heap();
        let a = h.alloc_string("a");
        collect(&mut h, &[]);
        let _ = h.alloc_string("b"); // reuses the slot with a new generation
        let _ = h.get(a);
    }

    #[test]
    fn interned_strings_are_shared_and_weak() {
        let mut h = heap();
        let a = h.intern("name");
        let b = h.intern("name");
        assert_eq!(a, b);
        collect(&mut h, &[Value::Obj(a)]);
        assert_eq!(h.as_string(Value::Obj(a)).unwrap().as_str(), "name");
        assert_eq!(h.intern("name"), a);
        // Unreferenced interned strings are freed and forgotten by the table.
        collect(&mut h, &[]);
        assert_eq!(h.stats().live_objects, 0);
        let c = h.intern("name");
        assert_eq!(h.as_string(Value::Obj(c)).unwrap().as_str(), "name");
    }

    #[test]
    fn map_keys_are_normalized_and_strings_interned() {
        let mut h = heap();
        let s1 = h.alloc_string("k");
        let s2 = h.alloc_string("k");
        assert_eq!(h.lookup_key(Value::Obj(s1)), None, "not interned yet");
        let (k1, v1) = h.insert_key(Value::Obj(s1)).unwrap();
        assert_eq!(h.lookup_key(Value::Obj(s2)), Some(k1));
        let (k2, _) = h.insert_key(Value::Obj(s2)).unwrap();
        assert_eq!(k1, k2);
        assert!(matches!(v1, Value::Obj(r) if r == s1));
        assert_eq!(
            h.insert_key(Value::Float(2.0)).unwrap().0,
            h.insert_key(Value::Int(2)).unwrap().0
        );
        assert_eq!(h.lookup_key(Value::Float(-0.0)), Some(Key::Int(0)));
        assert!(matches!(
            h.lookup_key(Value::Float(0.5)),
            Some(Key::Float(_))
        ));
        assert!(h.insert_key(Value::Nil).is_err());
        assert!(h.insert_key(Value::Float(f64::NAN)).is_err());
        assert_eq!(h.lookup_key(Value::Nil), None);
    }

    #[test]
    fn containers_and_closures_are_traced() {
        let mut h = heap();
        let s = h.alloc_string("in list");
        let up_val = h.alloc_string("captured");
        let list = h.alloc(Object::List(vec![Value::Obj(s), Value::Int(1)]));
        let mut m = MapObj::new();
        let (k, kv) = h.insert_key(Value::Int(1)).unwrap();
        m.insert(k, kv, Value::Obj(list)).unwrap();
        let map = h.alloc(Object::Map(m));
        let up = h.alloc(Object::Upvalue(Upvalue::Closed(Value::Obj(up_val))));
        let it = h.alloc(Object::Iterator(IterObj {
            state: IterState::Map {
                map,
                pos: 0,
                version: 0,
            },
            pairs: false,
        }));
        let bound = h.alloc(Object::BoundMethod(BoundMethod {
            receiver: Value::Obj(it),
            method: BoundTarget::Native(NativeId(0)),
        }));
        let proto = Rc::new(FunctionProto::empty("f", crate::source::SourceId(0)));
        let module = empty_module(&mut h);
        let c = h.alloc(Object::Closure(Closure {
            proto,
            module,
            upvalues: vec![up].into_boxed_slice(),
        }));
        collect(&mut h, &[Value::Obj(bound), Value::Obj(c)]);
        assert_eq!(h.stats().live_objects, 9);
        collect(&mut h, &[]);
        assert_eq!(h.stats().live_objects, 0);
    }

    #[test]
    fn ranges() {
        let r = |start, stop, step| RangeObj { start, stop, step };
        assert_eq!(r(0, 10, 1).len(), Some(10));
        assert_eq!(r(2, 10, 2).len(), Some(4));
        assert_eq!(r(2, 9, 2).len(), Some(4));
        assert_eq!(r(10, 0, -3).len(), Some(4));
        assert_eq!(r(5, 0, 1).len(), Some(0));
        assert_eq!(r(i64::MIN, i64::MAX, 1).len(), None);
        assert!(r(2, 10, 2).contains(4));
        assert!(!r(2, 10, 2).contains(5));
        assert!(!r(2, 10, 2).contains(10));
        assert!(r(10, 0, -3).contains(1));
        assert!(!r(10, 0, -3).contains(0));
    }

    fn empty_module(h: &mut Heap) -> GcRef {
        let proto = Rc::new(ModuleProto::empty(crate::source::SourceId(0)));
        h.alloc(Object::Module(ModuleObj {
            path: "m".into(),
            proto,
            vars: Vec::new(),
            defined: Vec::new(),
            state: ModuleState::Loaded,
            constants: Vec::new(),
            global_slots: Vec::new(),
            handlers: Vec::new(),
        }))
    }

    #[test]
    fn modules_keep_their_values_alive() {
        let mut h = heap();
        let s = h.alloc_string("kept");
        let proto = Rc::new(ModuleProto {
            module_vars: vec!["x".into()],
            ..ModuleProto::empty(crate::source::SourceId(0))
        });
        let m = h.alloc(Object::Module(ModuleObj {
            path: "m".into(),
            proto: proto.clone(),
            vars: vec![Value::Obj(s)],
            defined: vec![true],
            state: ModuleState::Loaded,
            constants: Vec::new(),
            global_slots: Vec::new(),
            handlers: Vec::new(),
        }));
        let c = h.alloc(Object::Closure(Closure {
            proto: proto.main.clone(),
            module: m,
            upvalues: Box::new([]),
        }));
        collect(&mut h, &[Value::Obj(c)]);
        assert_eq!(h.stats().live_objects, 3);
        collect(&mut h, &[]);
        assert_eq!(h.stats().live_objects, 0);
    }

    #[test]
    fn long_non_ascii_strings_use_the_char_index() {
        // Mixed 1-, 2-, 3- and 4-byte characters, long enough to be indexed.
        let text: String = "aж€😀".chars().cycle().take(1000).collect();
        let s = StrObj::new(text.as_str());
        assert!(s.char_count() as usize >= CHAR_INDEX_MIN_CHARS);
        for (i, (byte, c)) in text.char_indices().enumerate() {
            assert_eq!(s.byte_offset(i), byte);
            assert_eq!(s.char_at(i), Some(c));
        }
        assert_eq!(s.byte_offset(1000), text.len());
        assert_eq!(s.byte_offset(5000), text.len());
        assert_eq!(s.char_at(1000), None);
    }

    #[test]
    fn allocation_debt_requests_collection() {
        let mut h = Heap::new(GcConfig {
            stress: false,
            min_heap_bytes: 100,
            growth_factor: 2,
        });
        assert!(!h.gc_pending());
        h.alloc_string("x".repeat(200));
        assert!(h.gc_pending());
        collect(&mut h, &[]);
        assert!(!h.gc_pending());

        let mut stress = Heap::new(GcConfig {
            stress: true,
            ..GcConfig::default()
        });
        stress.alloc_string("x");
        assert!(stress.gc_pending());
    }

    #[test]
    fn string_metadata() {
        let s = StrObj::new("кот");
        assert_eq!(s.char_count(), 3);
        assert!(!s.is_ascii());
        let t = StrObj::new("cat");
        assert_eq!(t.char_count(), 3);
        assert!(t.is_ascii());
        assert_eq!(StrObj::new("cat").hash(), t.hash());
        assert_eq!(s.byte_offset(1), 2);
        assert_eq!(s.byte_offset(3), 6);
        assert_eq!(s.byte_offset(9), 6);
        assert_eq!(s.char_at(1), Some('о'));
        assert_eq!(s.char_at(3), None);
        assert_eq!(t.byte_offset(2), 2);
    }

    #[test]
    fn classes_and_instances_are_traced() {
        let mut h = heap();
        let module = empty_module(&mut h);
        let name = h.intern("hp");
        let method_name = h.intern("m");
        let class = h.alloc(Object::Class(ClassObj {
            name: "P".into(),
            kind: ClassKind::Script,
            superclass: None,
            native_base: None,
            module,
            fields: Vec::new(),
            field_index: HashMap::new(),
            methods: HashMap::new(),
            constants: HashMap::new(),
            field_init: None,
            callback_mask: 0,
            handlers: Vec::new(),
        }));
        let proto = Rc::new(FunctionProto::empty("P.m", crate::source::SourceId(0)));
        let method = h.alloc(Object::Closure(Closure {
            proto,
            module,
            upvalues: Box::new([]),
        }));
        if let Some(c) = h.class_mut(class) {
            c.fields.push(FieldDesc {
                name,
                lock: None,
                owner: class,
            });
            c.field_index.insert(name, 0);
            c.methods.insert(
                method_name,
                Member {
                    value: Value::Obj(method),
                    owner: class,
                },
            );
        }
        let child = h.alloc(Object::Class(ClassObj {
            name: "C".into(),
            kind: ClassKind::Script,
            superclass: Some(class),
            native_base: None,
            module,
            fields: Vec::new(),
            field_index: HashMap::new(),
            methods: HashMap::new(),
            constants: HashMap::new(),
            field_init: None,
            callback_mask: 0,
            handlers: Vec::new(),
        }));
        let value = h.alloc_string("field value");
        let inst = h.alloc(Object::Instance(InstanceObj {
            class: child,
            fields: vec![Value::Obj(value)],
            native: None,
            origin: None,
        }));
        assert!(h.is_instance_of(Value::Obj(inst), class));
        assert!(!h.is_subclass(class, child));
        // Instance, both classes, the module, two names, the method and the field value.
        collect(&mut h, &[Value::Obj(inst)]);
        assert_eq!(h.stats().live_objects, 8);
        collect(&mut h, &[]);
        assert_eq!(h.stats().live_objects, 0);
    }

    #[test]
    fn host_objects_are_traced_and_freed_engine_objects_recorded() {
        let mut h = heap();
        let module = empty_module(&mut h);
        let class = h.alloc(Object::Class(ClassObj {
            name: "Sprite".into(),
            kind: ClassKind::Native,
            superclass: None,
            native_base: Some(NativeClassId(3)),
            module,
            fields: Vec::new(),
            field_index: HashMap::new(),
            methods: HashMap::new(),
            constants: HashMap::new(),
            field_init: None,
            callback_mask: 0,
            handlers: Vec::new(),
        }));
        let host = |part| HostObj {
            class,
            native: NativeClassId(3),
            handle: NativeHandle(7),
            part,
            owner: NativeClassId(3),
        };
        let object = h.alloc(Object::Host(host(None)));
        let part = h.alloc(Object::Host(host(Some(1))));
        let instance = h.alloc(Object::Instance(InstanceObj {
            class,
            fields: Vec::new(),
            native: Some(NativeLink {
                class: NativeClassId(3),
                handle: NativeHandle(8),
            }),
            origin: None,
        }));
        assert!(h.is_instance_of(Value::Obj(object), class));
        assert!(h.is_instance_of(Value::Obj(part), class));
        // The host object keeps its class (and the class its module) alive.
        collect(&mut h, &[Value::Obj(object)]);
        assert_eq!(h.stats().live_objects, 3);
        assert_eq!(
            h.take_freed_natives(),
            vec![NativeLink {
                class: NativeClassId(3),
                handle: NativeHandle(8),
            }],
            "the instance's engine object; parts are never reported"
        );
        collect(&mut h, &[]);
        assert_eq!(
            h.take_freed_natives(),
            vec![NativeLink {
                class: NativeClassId(3),
                handle: NativeHandle(7),
            }]
        );
        assert!(h.take_freed_natives().is_empty());
        let _ = instance;
    }
}
