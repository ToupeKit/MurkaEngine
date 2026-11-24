//! The garbage-collected heap (`docs/murkapl.md` §19).
//!
//! An arena `Vec<Slot>` with a free list; [`GcRef`] is a slot index. The collector is a
//! precise, non-moving, stop-the-world mark and sweep. The VM marks the roots and then calls
//! [`Heap::trace`] and [`Heap::sweep`]; collection only happens at VM safe points, never
//! inside a native function, so native code can hold unrooted references to fresh objects.

use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::{FunctionProto, ModuleProto};
use crate::value::{GcRef, Value};

/// An immutable string with cached metadata.
#[derive(Debug)]
pub struct StrObj {
    text: Box<str>,
    hash: u32,
    char_count: u32,
    ascii: bool,
}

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

    pub fn is_ascii(&self) -> bool {
        self.ascii
    }

    pub fn hash(&self) -> u32 {
        self.hash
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

/// A script function value: a prototype plus the module whose variables it uses.
#[derive(Debug)]
pub struct Closure {
    pub proto: Rc<FunctionProto>,
    pub module: GcRef,
}

/// A loaded module.
#[derive(Debug)]
pub struct ModuleObj {
    /// The path it was loaded from (its identity).
    pub path: String,
    pub proto: Rc<ModuleProto>,
    pub vars: Vec<Value>,
    /// `proto.constants` turned into values (strings interned).
    pub constants: Vec<Value>,
}

/// A native function value; the id indexes the VM's native function table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeId(pub u32);

#[derive(Debug)]
pub enum Object {
    String(StrObj),
    Closure(Closure),
    Module(ModuleObj),
    Native(NativeId),
}

impl Object {
    /// Approximate heap bytes owned by the object, for the allocation-debt trigger.
    fn extra_bytes(&self) -> usize {
        match self {
            Object::String(s) => s.text.len(),
            Object::Module(m) => {
                (m.vars.len() + m.constants.len()) * std::mem::size_of::<Value>() + m.path.len()
            }
            Object::Closure(_) | Object::Native(_) => 0,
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
    /// Interned strings (constants, names). They are roots: interned strings live forever.
    interned: HashMap<Box<str>, GcRef>,
    gray: Vec<GcRef>,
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
        }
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
        let r = self.alloc_string(text);
        self.interned.insert(text.into(), r);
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

    /// Marks the interned strings and everything reachable from the marked objects.
    pub fn trace(&mut self) {
        let interned: Vec<GcRef> = self.interned.values().copied().collect();
        for r in interned {
            self.mark_ref(r);
        }
        let mut children: Vec<Value> = Vec::new();
        while let Some(r) = self.gray.pop() {
            children.clear();
            match self.get(r) {
                Object::String(_) | Object::Native(_) => {}
                Object::Closure(c) => children.push(Value::Obj(c.module)),
                Object::Module(m) => {
                    children.extend_from_slice(&m.vars);
                    children.extend_from_slice(&m.constants);
                }
            }
            for &child in &children {
                self.mark_value(child);
            }
        }
    }

    /// Frees every unmarked object and schedules the next collection.
    pub fn sweep(&mut self) {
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
                Some(_) => {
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
    fn interned_strings_survive_and_are_shared() {
        let mut h = heap();
        let a = h.intern("name");
        let b = h.intern("name");
        assert_eq!(a, b);
        collect(&mut h, &[]);
        assert_eq!(h.as_string(Value::Obj(a)).unwrap().as_str(), "name");
    }

    #[test]
    fn modules_keep_their_values_alive() {
        let mut h = heap();
        let s = h.alloc_string("kept");
        let proto = Rc::new(ModuleProto {
            source: crate::source::SourceId(0),
            main: Rc::new(FunctionProto {
                name: "<module>".into(),
                source: crate::source::SourceId(0),
                arity: 0,
                required: 0,
                local_count: 1,
                code: Vec::new(),
                lines: Default::default(),
                local_names: Vec::new(),
            }),
            functions: Vec::new(),
            constants: Vec::new(),
            module_vars: vec!["x".into()],
        });
        let m = h.alloc(Object::Module(ModuleObj {
            path: "m".into(),
            proto: proto.clone(),
            vars: vec![Value::Obj(s)],
            constants: Vec::new(),
        }));
        let c = h.alloc(Object::Closure(Closure {
            proto: proto.main.clone(),
            module: m,
        }));
        collect(&mut h, &[Value::Obj(c)]);
        assert_eq!(h.stats().live_objects, 3);
        collect(&mut h, &[]);
        assert_eq!(h.stats().live_objects, 0);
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
    }
}
