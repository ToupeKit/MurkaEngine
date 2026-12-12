//! Built-in methods of lists, maps and strings (`docs/murkapl.md` §10, §11.2).
//!
//! Each method is a native whose `args[0]` is the receiver (the VM checked its type when it
//! looked the method up); the declared arity excludes the receiver.

use std::cmp::Ordering;

use murka_i18n::t;

use crate::docs::Doc;
use crate::heap::{Heap, Object};
use crate::ops::{self, check_list_len};
use crate::stdlib::{expect_int, expect_str};
use crate::value::{GcRef, Value};
use crate::vm::{MethodOwner, RuntimeError, Vm, sequence_index};

/// Documentation of the built-in methods (`docs/murkapl.md` §22.1).
pub(crate) static DOCS: &[Doc] = &[
    Doc::method(
        "list.push",
        "list.push(item)",
        "adds an item at the end",
        "enemies.push(\"Bat\")",
    )
    .aliases(&["add", "append"]),
    Doc::method(
        "list.pop",
        "list.pop()",
        "removes and returns the last item",
        "var last = items.pop()",
    ),
    Doc::method(
        "list.insert",
        "list.insert(index, item)",
        "puts an item at the index",
        "items.insert(0, \"first\")",
    ),
    Doc::method(
        "list.removeAt",
        "list.removeAt(index)",
        "removes the item at the index and returns it",
        "items.removeAt(0)",
    )
    .aliases(&["delete"]),
    Doc::method(
        "list.remove",
        "list.remove(item)",
        "removes the first item equal to this one",
        "items.remove(\"Bat\")",
    )
    .aliases(&["delete"]),
    Doc::method(
        "list.clear",
        "list.clear()",
        "removes every item",
        "items.clear()",
    ),
    Doc::method(
        "list.contains",
        "list.contains(item)",
        "true if the item is in the list",
        "if items.contains(\"key\") then print(\"open\") end",
    )
    .aliases(&["has", "includes"]),
    Doc::method(
        "list.indexOf",
        "list.indexOf(item)",
        "the index of the item, or nil",
        "var i = items.indexOf(\"key\")",
    )
    .aliases(&["find", "index"]),
    Doc::method(
        "list.slice",
        "list.slice(start, end = len)",
        "the items from start up to end",
        "var firstThree = items.slice(0, 3)",
    ),
    Doc::method(
        "list.sort",
        "list.sort(key = nil)",
        "sorts the list (numbers or texts)",
        "scores.sort()",
    ),
    Doc::method(
        "list.reverse",
        "list.reverse()",
        "reverses the order",
        "items.reverse()",
    ),
    Doc::method(
        "list.copy",
        "list.copy()",
        "a new list with the same items",
        "var backup = items.copy()",
    ),
    Doc::method(
        "list.join",
        "list.join(separator = \"\")",
        "the items as one text",
        "print(names.join(\", \"))",
    ),
    Doc::method(
        "map.get",
        "map.get(key, default = nil)",
        "the value of the key, or the default",
        "var hp = stats.get(\"hp\", 100)",
    ),
    Doc::method(
        "map.set",
        "map.set(key, value)",
        "stores a value under the key",
        "stats.set(\"hp\", 50)",
    )
    .aliases(&["put"]),
    Doc::method(
        "map.remove",
        "map.remove(key)",
        "removes the key and returns its value",
        "stats.remove(\"hp\")",
    )
    .aliases(&["delete"]),
    Doc::method(
        "map.contains",
        "map.contains(key)",
        "true if the key is in the map",
        "if stats.contains(\"hp\") then print(\"ok\") end",
    )
    .aliases(&["has"]),
    Doc::method(
        "map.keys",
        "map.keys()",
        "a list of the keys",
        "for k in stats.keys() do print(k) end",
    ),
    Doc::method(
        "map.values",
        "map.values()",
        "a list of the values",
        "var all = stats.values()",
    ),
    Doc::method(
        "map.clear",
        "map.clear()",
        "removes every entry",
        "stats.clear()",
    ),
    Doc::method(
        "map.copy",
        "map.copy()",
        "a new map with the same entries",
        "var backup = stats.copy()",
    ),
    Doc::method(
        "string.sub",
        "string.sub(start, end = len)",
        "the characters from start up to end",
        "var first = name.sub(0, 1)",
    )
    .aliases(&["substring", "slice"]),
    Doc::method(
        "string.find",
        "string.find(text, start = 0)",
        "the index where the text is, or nil",
        "var at = line.find(\":\")",
    )
    .aliases(&["indexOf"]),
    Doc::method(
        "string.split",
        "string.split(separator = spaces)",
        "the parts between the separators, as a list",
        "var words = line.split(\" \")",
    ),
    Doc::method(
        "string.replace",
        "string.replace(old, new)",
        "replaces every old text with the new one",
        "var s = name.replace(\"_\", \" \")",
    ),
    Doc::method(
        "string.trim",
        "string.trim()",
        "the text without spaces at both ends",
        "var clean = answer.trim()",
    )
    .aliases(&["strip"]),
    Doc::method(
        "string.upper",
        "string.upper()",
        "the text in CAPITALS",
        "print(name.upper())",
    )
    .aliases(&["toUpper", "uppercase"]),
    Doc::method(
        "string.lower",
        "string.lower()",
        "the text in small letters",
        "print(name.lower())",
    )
    .aliases(&["toLower", "lowercase"]),
    Doc::method(
        "string.startsWith",
        "string.startsWith(text)",
        "true if the text starts with this",
        "if name.startsWith(\"Enemy\") then print(\"!\") end",
    ),
    Doc::method(
        "string.endsWith",
        "string.endsWith(text)",
        "true if the text ends with this",
        "if file.endsWith(\".png\") then print(\"picture\") end",
    ),
];

pub(crate) fn register<H>(vm: &mut Vm<H>) {
    use MethodOwner::{List, Map, Str};
    vm.register_method(List, "push", 1, Some(1), list_push);
    vm.register_method(List, "pop", 0, Some(0), list_pop);
    vm.register_method(List, "insert", 2, Some(2), list_insert);
    vm.register_method(List, "removeAt", 1, Some(1), list_remove_at);
    vm.register_method(List, "remove", 1, Some(1), list_remove);
    vm.register_method(List, "clear", 0, Some(0), list_clear);
    vm.register_method(List, "contains", 1, Some(1), list_contains);
    vm.register_method(List, "indexOf", 1, Some(1), list_index_of);
    vm.register_method(List, "slice", 1, Some(2), list_slice);
    vm.register_method(List, "sort", 0, Some(1), list_sort);
    vm.register_method(List, "reverse", 0, Some(0), list_reverse);
    vm.register_method(List, "copy", 0, Some(0), list_copy);
    vm.register_method(List, "join", 0, Some(1), list_join);

    vm.register_method(Map, "get", 1, Some(2), map_get);
    vm.register_method(Map, "set", 2, Some(2), map_set);
    vm.register_method(Map, "remove", 1, Some(1), map_remove);
    vm.register_method(Map, "contains", 1, Some(1), map_contains);
    vm.register_method(Map, "keys", 0, Some(0), map_keys);
    vm.register_method(Map, "values", 0, Some(0), map_values);
    vm.register_method(Map, "clear", 0, Some(0), map_clear);
    vm.register_method(Map, "copy", 0, Some(0), map_copy);

    vm.register_method(Str, "sub", 1, Some(2), str_sub);
    vm.register_method(Str, "find", 1, Some(2), str_find);
    vm.register_method(Str, "split", 0, Some(1), str_split);
    vm.register_method(Str, "replace", 2, Some(2), str_replace);
    vm.register_method(Str, "trim", 0, Some(0), str_trim);
    vm.register_method(Str, "upper", 0, Some(0), str_upper);
    vm.register_method(Str, "lower", 0, Some(0), str_lower);
    vm.register_method(Str, "startsWith", 1, Some(1), str_starts_with);
    vm.register_method(Str, "endsWith", 1, Some(1), str_ends_with);
}

fn err(message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(message)
}

/// The receiver as a heap reference (always an object: the VM dispatched on its type).
fn receiver(args: &[Value]) -> Result<GcRef, RuntimeError> {
    args[0]
        .as_obj()
        .ok_or_else(|| err("internal error: method receiver is not an object"))
}

fn list<'a, H>(vm: &'a Vm<H>, args: &[Value]) -> Result<(GcRef, &'a Vec<Value>), RuntimeError> {
    let r = receiver(args)?;
    let items = vm
        .heap
        .list(r)
        .ok_or_else(|| err("internal error: receiver is not a list"))?;
    Ok((r, items))
}

fn list_mut<H>(vm: &mut Vm<H>, r: GcRef) -> Result<&mut Vec<Value>, RuntimeError> {
    vm.heap
        .list_mut(r)
        .ok_or_else(|| err("internal error: receiver is not a list"))
}

/// `slice(a, b)` / `sub(a, b)` bounds: negative values count from the end, then both are
/// clamped to `0..=len` (like Python slices); an empty range if `start >= end`.
fn slice_bounds<H>(
    vm: &Vm<H>,
    func: &str,
    args: &[Value],
    len: usize,
) -> Result<(usize, usize), RuntimeError> {
    // Lengths are below 2^32, so they fit in an i64 on every target.
    let n = len as i64;
    let clamp = |i: i64| -> usize {
        let i = if i < 0 { i.saturating_add(n) } else { i };
        // In 0..=n after clamping, so it fits in usize.
        i.clamp(0, n) as usize
    };
    let start = clamp(expect_int(vm, func, args[1])?);
    let end = match args.get(2) {
        Some(&v) => clamp(expect_int(vm, func, v)?),
        None => len,
    };
    Ok((start, end.max(start)))
}

// ---- lists ----------------------------------------------------------------------------------

fn list_push<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(args)?;
    let items = list_mut(vm, r)?;
    check_list_len(items.len() + 1).map_err(err)?;
    let before = items.capacity();
    items.push(args[1]);
    let grown = items.capacity() - before;
    vm.heap.note_growth(grown * std::mem::size_of::<Value>());
    Ok(Value::Nil)
}

fn list_pop<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(args)?;
    list_mut(vm, r)?
        .pop()
        .ok_or_else(|| err(t!(LangListPopEmpty)))
}

/// `insert(i, v)`: `v` ends up at index `i`; `i` may be the length (append) or negative.
fn list_insert<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (r, items) = list(vm, args)?;
    let len = items.len();
    let i = expect_int(vm, "list.insert", args[1])?;
    let n = len as i64;
    let pos = if i < 0 { i.checked_add(n) } else { Some(i) };
    let pos = match pos {
        Some(p) if (0..=n).contains(&p) => p as usize,
        _ => {
            return Err(err(t!(LangListInsertRange, index = i, len = len)));
        }
    };
    check_list_len(len + 1).map_err(err)?;
    let items = list_mut(vm, r)?;
    let before = items.capacity();
    items.insert(pos, args[2]);
    let grown = items.capacity() - before;
    vm.heap.note_growth(grown * std::mem::size_of::<Value>());
    Ok(Value::Nil)
}

fn list_remove_at<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (r, items) = list(vm, args)?;
    let i = sequence_index(&vm.heap, "list", args[1], items.len()).map_err(err)?;
    Ok(list_mut(vm, r)?.remove(i))
}

fn position<H>(vm: &Vm<H>, items: &[Value], v: Value) -> Option<usize> {
    items.iter().position(|&x| vm.values_equal(x, v))
}

/// `remove(v)`: removes the first item equal to `v`; true if one was found.
fn list_remove<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (r, items) = list(vm, args)?;
    match position(vm, items, args[1]) {
        Some(i) => {
            list_mut(vm, r)?.remove(i);
            Ok(Value::Bool(true))
        }
        None => Ok(Value::Bool(false)),
    }
}

fn list_clear<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(args)?;
    list_mut(vm, r)?.clear();
    Ok(Value::Nil)
}

fn list_contains<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (_, items) = list(vm, args)?;
    Ok(Value::Bool(position(vm, items, args[1]).is_some()))
}

/// `indexOf(v)`: the index of the first item equal to `v`, or `nil` (not -1: with Lua-style
/// truthiness `if xs.indexOf(v) then` must work, and 0 is a valid index).
fn list_index_of<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (_, items) = list(vm, args)?;
    Ok(match position(vm, items, args[1]) {
        Some(i) => Value::Int(i as i64),
        None => Value::Nil,
    })
}

fn list_slice<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (_, items) = list(vm, args)?;
    let (start, end) = slice_bounds(vm, "list.slice", args, items.len())?;
    let part = items[start..end].to_vec();
    Ok(vm.new_list(part))
}

fn list_reverse<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(args)?;
    list_mut(vm, r)?.reverse();
    Ok(Value::Nil)
}

fn list_copy<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (_, items) = list(vm, args)?;
    let items = items.clone();
    Ok(vm.new_list(items))
}

/// `join(sep = "")`: the `str()` forms of the items, separated by `sep`.
fn list_join<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (_, items) = list(vm, args)?;
    let sep = match args.get(1) {
        Some(&s) => expect_str(vm, "list.join", s)?,
        None => "",
    };
    let mut text = String::new();
    for (i, &item) in items.iter().enumerate() {
        if i > 0 {
            text.push_str(sep);
        }
        text.push_str(&vm.display(item));
        if text.len() > ops::MAX_STRING_BYTES {
            return Err(err(t!(LangOpStringTooLong)));
        }
    }
    vm.new_string(text)
}

/// What a list of sort keys contains; sorting needs one kind so the order is total.
enum SortKind {
    Numbers,
    Strings,
}

fn sort_kind(heap: &Heap, keys: &[Value]) -> Result<SortKind, RuntimeError> {
    let mut kind = None;
    for &k in keys {
        let this = match k {
            Value::Int(_) | Value::Float(_) => SortKind::Numbers,
            _ if heap.as_string(k).is_some() => SortKind::Strings,
            _ => {
                return Err(err(t!(LangListSortKind, ty = ops::type_name(heap, k))));
            }
        };
        match (&kind, &this) {
            (None, _) => kind = Some(this),
            (Some(SortKind::Numbers), SortKind::Strings)
            | (Some(SortKind::Strings), SortKind::Numbers) => {
                return Err(err(t!(LangListSortMixed)));
            }
            _ => {}
        }
    }
    Ok(kind.unwrap_or(SortKind::Numbers))
}

/// A total order on numbers (NaN sorts last, equal to other NaNs) or on strings, so the
/// standard library sort never sees an inconsistent comparator.
fn compare_keys(heap: &Heap, kind: &SortKind, a: Value, b: Value) -> Ordering {
    match kind {
        SortKind::Strings => match (heap.as_string(a), heap.as_string(b)) {
            (Some(x), Some(y)) => x.as_str().cmp(y.as_str()),
            _ => Ordering::Equal,
        },
        SortKind::Numbers => {
            let nan_last = |x: f64, y: f64| x.is_nan().cmp(&y.is_nan());
            match (a, b) {
                (Value::Int(x), Value::Int(y)) => x.cmp(&y),
                (Value::Float(x), Value::Float(y)) => {
                    x.partial_cmp(&y).unwrap_or_else(|| nan_last(x, y))
                }
                (Value::Int(i), Value::Float(f)) => {
                    ops::cmp_int_float(i, f).unwrap_or(Ordering::Less)
                }
                (Value::Float(f), Value::Int(i)) => ops::cmp_int_float(i, f)
                    .map(Ordering::reverse)
                    .unwrap_or(Ordering::Greater),
                _ => Ordering::Equal,
            }
        }
    }
}

/// `sort()` / `sort(key_func)`: stable, in place. Items (or their keys) must be all numbers
/// or all strings.
fn list_sort<H>(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let (r, items) = list(vm, args)?;
    let items = items.clone();
    let key_func = args.get(1).copied().filter(|v| !v.is_nil());
    let Some(key_func) = key_func else {
        let kind = sort_kind(&vm.heap, &items)?;
        let mut sorted = items;
        sorted.sort_by(|&a, &b| compare_keys(&vm.heap, &kind, a, b));
        *list_mut(vm, r)? = sorted;
        return Ok(Value::Nil);
    };
    // The key function runs scripts, so a collection may happen: the items (the key function
    // may change the list) and the keys computed so far are kept in a rooted list.
    let n = items.len();
    let holder = vm.new_list(items);
    let handle = vm.root(holder);
    let result = compute_keys(vm, host, holder, key_func, n);
    let all = holder
        .as_obj()
        .and_then(|h| vm.heap.list(h))
        .cloned()
        .unwrap_or_default();
    vm.unroot(handle);
    result?;
    let (items, keys) = all.split_at(n.min(all.len()));
    let kind = sort_kind(&vm.heap, keys)?;
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| compare_keys(&vm.heap, &kind, keys[a], keys[b]));
    let sorted: Vec<Value> = order.into_iter().map(|i| items[i]).collect();
    *list_mut(vm, r)? = sorted;
    Ok(Value::Nil)
}

/// Calls `key_func` on the first `n` items of `holder` and appends the keys to it.
fn compute_keys<H>(
    vm: &mut Vm<H>,
    host: &mut H,
    holder: Value,
    key_func: Value,
    n: usize,
) -> Result<(), RuntimeError> {
    let h = receiver(&[holder])?;
    for i in 0..n {
        let item = vm.heap.list(h).and_then(|xs| xs.get(i).copied());
        let item = item.ok_or_else(|| err("internal error: sort snapshot changed"))?;
        let key = vm.call(host, key_func, &[item])?;
        list_mut(vm, h)?.push(key);
    }
    Ok(())
}

// ---- maps -----------------------------------------------------------------------------------

fn map_ref<H>(vm: &Vm<H>, args: &[Value]) -> Result<GcRef, RuntimeError> {
    let r = receiver(args)?;
    match vm.heap.get(r) {
        Object::Map(_) => Ok(r),
        _ => Err(err("internal error: receiver is not a map")),
    }
}

fn map_lookup<H>(vm: &Vm<H>, args: &[Value]) -> Result<Option<Value>, RuntimeError> {
    let r = map_ref(vm, args)?;
    let found = vm
        .heap
        .lookup_key(args[1])
        .and_then(|k| vm.heap.map(r).and_then(|m| m.get(k)));
    Ok(found)
}

/// `get(key, default = nil)`.
fn map_get<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    Ok(map_lookup(vm, args)?.unwrap_or(args.get(2).copied().unwrap_or(Value::Nil)))
}

fn map_set<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    let (key, key_value) = vm.heap.insert_key(args[1]).map_err(err)?;
    if let Some(m) = vm.heap.map_mut(r) {
        let before = m.byte_size();
        m.insert(key, key_value, args[2]).map_err(err)?;
        let grown = m.byte_size().saturating_sub(before);
        vm.heap.note_growth(grown);
    }
    Ok(Value::Nil)
}

/// `remove(key)`: the removed value, or `nil` if the key was missing.
fn map_remove<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    let Some(key) = vm.heap.lookup_key(args[1]) else {
        return Ok(Value::Nil);
    };
    Ok(vm
        .heap
        .map_mut(r)
        .and_then(|m| m.remove(key))
        .unwrap_or(Value::Nil))
}

fn map_contains<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    Ok(Value::Bool(map_lookup(vm, args)?.is_some()))
}

fn map_keys<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    let keys: Vec<Value> = vm
        .heap
        .map(r)
        .map(|m| m.iter().map(|(k, _)| k).collect())
        .unwrap_or_default();
    Ok(vm.new_list(keys))
}

fn map_values<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    let values: Vec<Value> = vm
        .heap
        .map(r)
        .map(|m| m.iter().map(|(_, v)| v).collect())
        .unwrap_or_default();
    Ok(vm.new_list(values))
}

fn map_clear<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    if let Some(m) = vm.heap.map_mut(r) {
        m.clear();
    }
    Ok(Value::Nil)
}

fn map_copy<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = map_ref(vm, args)?;
    let copy = vm.heap.map(r).map(|m| m.copy()).unwrap_or_default();
    Ok(Value::Obj(vm.heap.alloc(Object::Map(copy))))
}

// ---- strings --------------------------------------------------------------------------------

fn text<H>(vm: &Vm<H>, args: &[Value]) -> Result<String, RuntimeError> {
    vm.as_str(args[0])
        .map(str::to_owned)
        .ok_or_else(|| err("internal error: receiver is not a string"))
}

/// Character index of byte offset `byte` in `s`.
fn char_index(s: &str, byte: usize) -> usize {
    if s.is_ascii() {
        byte
    } else {
        s[..byte].chars().count()
    }
}

/// `sub(a, b = len)`: characters `a` up to (not including) `b`, with the bounds rules of
/// `list.slice`.
fn str_sub<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = vm
        .heap
        .as_string(args[0])
        .ok_or_else(|| err("internal error: receiver is not a string"))?;
    let len = s.char_count() as usize;
    let (start, end) = slice_bounds(vm, "string.sub", args, len)?;
    if start == 0 && end == len {
        return Ok(args[0]);
    }
    let (a, b) = (s.byte_offset(start), s.byte_offset(end));
    let part = s.as_str()[a..b].to_owned();
    vm.new_string(part)
}

/// `find(needle, start = 0)`: the character index of the first occurrence at or after
/// `start`, or `nil` (see `list.indexOf`).
fn str_find<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let needle = expect_str(vm, "string.find", args[1])?;
    let s = vm
        .heap
        .as_string(args[0])
        .ok_or_else(|| err("internal error: receiver is not a string"))?;
    let len = s.char_count() as usize;
    let start = match args.get(2) {
        Some(&v) => {
            let i = expect_int(vm, "string.find", v)?;
            let n = len as i64;
            let i = if i < 0 { i.saturating_add(n) } else { i };
            i.clamp(0, n) as usize
        }
        None => 0,
    };
    let from = s.byte_offset(start);
    Ok(match s.as_str()[from..].find(needle) {
        Some(at) => Value::Int(char_index(s.as_str(), from + at) as i64),
        None => Value::Nil,
    })
}

/// `split(sep)`: the parts between occurrences of `sep`. Without `sep`: the words between
/// runs of whitespace (no empty parts).
fn str_split<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = text(vm, args)?;
    let parts: Vec<String> = match args.get(1) {
        None => s.split_whitespace().map(str::to_owned).collect(),
        Some(&sep) => {
            let sep = expect_str(vm, "string.split", sep)?;
            if sep.is_empty() {
                return Err(err(t!(LangStringSplitEmpty)));
            }
            s.split(sep).map(str::to_owned).collect()
        }
    };
    check_list_len(parts.len()).map_err(err)?;
    let mut items = Vec::with_capacity(parts.len());
    for p in parts {
        items.push(vm.new_string(p)?);
    }
    Ok(vm.new_list(items))
}

/// `replace(old, new)`: every occurrence.
fn str_replace<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = text(vm, args)?;
    let old = expect_str(vm, "string.replace", args[1])?;
    if old.is_empty() {
        return Err(err(t!(LangStringReplaceEmpty)));
    }
    let new = expect_str(vm, "string.replace", args[2])?;
    // Check the size before building the result: a large replacement can multiply it.
    let count = s.matches(old).count();
    let len = (s.len() - count * old.len()) as u128 + count as u128 * new.len() as u128;
    if len > ops::MAX_STRING_BYTES as u128 {
        return Err(err(t!(LangOpStringTooLong)));
    }
    let result = s.replace(old, new);
    vm.new_string(result)
}

/// Returns the receiver itself when a transformation changed nothing.
fn same_or_new<H>(vm: &mut Vm<H>, args: &[Value], result: String) -> Result<Value, RuntimeError> {
    if vm.as_str(args[0]) == Some(result.as_str()) {
        return Ok(args[0]);
    }
    vm.new_string(result)
}

fn str_trim<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = text(vm, args)?;
    same_or_new(vm, args, s.trim().to_owned())
}

fn str_upper<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = text(vm, args)?;
    same_or_new(vm, args, s.to_uppercase())
}

fn str_lower<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let s = text(vm, args)?;
    same_or_new(vm, args, s.to_lowercase())
}

fn str_starts_with<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let prefix = expect_str(vm, "string.startsWith", args[1])?;
    let s = vm.as_str(args[0]).unwrap_or("");
    Ok(Value::Bool(s.starts_with(prefix)))
}

fn str_ends_with<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let suffix = expect_str(vm, "string.endsWith", args[1])?;
    let s = vm.as_str(args[0]).unwrap_or("");
    Ok(Value::Bool(s.ends_with(suffix)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::GcConfig;

    #[test]
    fn number_order_is_total_with_nan_last() {
        let h = Heap::new(GcConfig::default());
        let mut v = [
            Value::Float(f64::NAN),
            Value::Int(3),
            Value::Float(-0.5),
            Value::Float(f64::NAN),
            Value::Int(-2),
            Value::Float(3.0),
        ];
        v.sort_by(|&a, &b| compare_keys(&h, &SortKind::Numbers, a, b));
        let shown: Vec<String> = v
            .iter()
            .map(|x| match x {
                Value::Int(i) => i.to_string(),
                Value::Float(f) => crate::value::format_float(*f),
                _ => String::new(),
            })
            .collect();
        // Stable: 3 stays before 3.0.
        assert_eq!(shown, vec!["-2", "-0.5", "3", "3.0", "nan", "nan"]);
    }

    #[test]
    fn char_index_counts_characters() {
        assert_eq!(char_index("abc", 2), 2);
        assert_eq!(char_index("кот", 4), 2);
    }
}
