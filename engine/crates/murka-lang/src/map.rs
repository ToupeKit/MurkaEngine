//! The insertion-ordered hash map behind script maps (`docs/murkapl.md` §10.2, §26).
//!
//! Entries live in a `Vec` in insertion order (removed entries leave a hole that is compacted
//! away later), and a hash index maps normalized [`Key`]s to entry positions. Iteration
//! follows the entry order, so nothing hash-order dependent is visible to scripts.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use murka_i18n::t;

use crate::value::Value;

/// A normalized map key. The heap builds it from a value (see `Heap::map_key`): integral
/// floats become `Int` (so `m[1]` and `m[1.0]` are one entry) and strings are interned, so
/// `Obj` compares strings by content and every other reference by identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Bool(bool),
    Int(i64),
    /// Bits of a non-integral, non-NaN float.
    Float(u64),
    /// Arena index of a live object (for strings: the interned copy).
    Obj(u32),
}

/// A small, fast, deterministic hasher (the FxHash mixing step). Map keys are not
/// attacker-controlled, so a DoS-resistant hasher is not needed.
#[derive(Clone, Copy, Default)]
pub struct FxHasher {
    hash: u64,
}

impl FxHasher {
    fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(u64::from(b));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    fn write_i64(&mut self, n: i64) {
        self.add(n as u64);
    }
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    fn write_isize(&mut self, n: isize) {
        self.add(n as u64);
    }
    fn finish(&self) -> u64 {
        self.hash
    }
}

type Index = HashMap<Key, u32, BuildHasherDefault<FxHasher>>;

#[derive(Debug, Default)]
pub struct MapObj {
    /// `(key, value)` in insertion order; `None` marks a removed entry.
    entries: Vec<Option<(Value, Value)>>,
    index: Index,
    /// Bumped whenever a key is added or removed (not when a value changes); iterators
    /// compare it to detect changes during iteration (§7.4).
    version: u32,
}

impl MapObj {
    pub fn new() -> Self {
        MapObj::default()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn get(&self, key: Key) -> Option<Value> {
        let &i = self.index.get(&key)?;
        self.entries[i as usize].map(|(_, v)| v)
    }

    pub fn contains(&self, key: Key) -> bool {
        self.index.contains_key(&key)
    }

    /// Sets `key` (whose normalized value is `key_value`) to `value`. A new key goes to the
    /// end of the order; an existing key keeps its place. Fails only when the map is full.
    pub fn insert(&mut self, key: Key, key_value: Value, value: Value) -> Result<(), String> {
        if let Some(&i) = self.index.get(&key) {
            if let Some(entry) = &mut self.entries[i as usize] {
                entry.1 = value;
            }
            return Ok(());
        }
        let i = u32::try_from(self.entries.len())
            .ok()
            .filter(|&i| i < u32::MAX)
            .ok_or_else(|| t!(LangMapTooLarge))?;
        self.entries.push(Some((key_value, value)));
        self.index.insert(key, i);
        self.version = self.version.wrapping_add(1);
        Ok(())
    }

    /// Removes `key`, returning its value.
    pub fn remove(&mut self, key: Key) -> Option<Value> {
        let i = self.index.remove(&key)?;
        let removed = self.entries[i as usize].take().map(|(_, v)| v);
        self.version = self.version.wrapping_add(1);
        // Compact when holes outnumber live entries, so removal stays amortized O(1) and a
        // map used as a queue does not grow without bound.
        let holes = self.entries.len() - self.index.len();
        if holes > 8 && holes > self.index.len() {
            self.compact();
        }
        removed
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.version = self.version.wrapping_add(1);
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        // Positions changed: re-point the index. Keys are found by position, so walk the
        // index and look each key's entry up by its old order.
        let mut by_old: Vec<(u32, Key)> = self.index.iter().map(|(&k, &i)| (i, k)).collect();
        by_old.sort_unstable_by_key(|&(i, _)| i);
        for (new, (_, key)) in by_old.into_iter().enumerate() {
            // `new` < previous length, which fit in u32.
            self.index.insert(key, new as u32);
        }
    }

    /// The entry at position `pos` of the internal order: `None` past the end,
    /// `Some(None)` for a removed entry. Used by iterators.
    pub fn entry_at(&self, pos: usize) -> Option<Option<(Value, Value)>> {
        self.entries.get(pos).copied()
    }

    /// Live entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (Value, Value)> + '_ {
        self.entries.iter().filter_map(|e| *e)
    }

    /// A shallow copy (same keys and values, same order, no holes).
    pub fn copy(&self) -> MapObj {
        let mut m = MapObj {
            entries: self.entries.clone(),
            index: self.index.clone(),
            version: 0,
        };
        m.compact();
        m
    }

    /// Approximate heap bytes, for the GC's allocation accounting.
    pub fn byte_size(&self) -> usize {
        self.entries.capacity() * std::mem::size_of::<Option<(Value, Value)>>()
            + self.index.capacity() * (std::mem::size_of::<Key>() + 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int_map(keys: &[i64]) -> MapObj {
        let mut m = MapObj::new();
        for &k in keys {
            m.insert(Key::Int(k), Value::Int(k), Value::Int(k * 10))
                .unwrap();
        }
        m
    }

    fn keys(m: &MapObj) -> Vec<i64> {
        m.iter()
            .map(|(k, _)| match k {
                Value::Int(i) => i,
                _ => panic!(),
            })
            .collect()
    }

    #[test]
    fn insertion_order_and_update_in_place() {
        let mut m = int_map(&[3, 1, 2]);
        let v = m.version();
        m.insert(Key::Int(1), Value::Int(1), Value::Int(99))
            .unwrap();
        assert_eq!(
            m.version(),
            v,
            "updating a value is not a structural change"
        );
        assert_eq!(keys(&m), vec![3, 1, 2]);
        assert!(matches!(m.get(Key::Int(1)), Some(Value::Int(99))));
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn remove_and_compact_keep_order() {
        let mut m = int_map(&(0..40).collect::<Vec<_>>());
        for k in (0..40).filter(|k| k % 3 != 0) {
            assert!(m.remove(Key::Int(k)).is_some());
        }
        assert!(m.remove(Key::Int(1)).is_none());
        assert_eq!(keys(&m), (0..40).filter(|k| k % 3 == 0).collect::<Vec<_>>());
        for k in (0..40).filter(|k| k % 3 == 0) {
            assert!(matches!(m.get(Key::Int(k)), Some(Value::Int(v)) if v == k * 10));
        }
        m.insert(Key::Int(1), Value::Int(1), Value::Nil).unwrap();
        assert_eq!(keys(&m).last(), Some(&1));
        let c = m.copy();
        assert_eq!(keys(&c), keys(&m));
        assert!(c.contains(Key::Int(39)));
        m.clear();
        assert!(m.is_empty());
    }

    #[test]
    fn hasher_is_deterministic() {
        use std::hash::Hash;
        let h = |k: Key| {
            let mut s = FxHasher::default();
            k.hash(&mut s);
            s.finish()
        };
        assert_eq!(h(Key::Int(5)), h(Key::Int(5)));
        assert_ne!(h(Key::Int(5)), h(Key::Obj(5)));
    }
}
