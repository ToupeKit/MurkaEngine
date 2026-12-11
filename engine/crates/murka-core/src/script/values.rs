//! Conversions between script values and engine data, and small helpers shared by the
//! native classes and modules.

use murka_i18n::{Msg, t};
use murka_lang::{RuntimeError, Value, Vm};

use crate::classdb::Range;
use crate::engine::World;
use crate::tree::NodeId;
use crate::value::{Color, DataValue};

/// Containers nested deeper than this are refused (saves, property values).
const MAX_DEPTH: usize = 64;

pub(crate) fn err(message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(message)
}

/// A slot arena for engine values that live as long as their VM object (colors made with
/// `RGB(...)`, event objects). The VM object's handle is the slot index; its finalizer
/// frees the slot.
pub(crate) struct Slab<T> {
    items: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T> Default for Slab<T> {
    fn default() -> Self {
        Slab {
            items: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Slab<T> {
    pub(crate) fn insert(&mut self, item: T) -> u64 {
        let index = match self.free.pop() {
            Some(i) => {
                self.items[i] = Some(item);
                i
            }
            None => {
                self.items.push(Some(item));
                self.items.len() - 1
            }
        };
        index as u64
    }

    pub(crate) fn get(&self, handle: u64) -> Option<&T> {
        self.items.get(usize::try_from(handle).ok()?)?.as_ref()
    }

    pub(crate) fn get_mut(&mut self, handle: u64) -> Option<&mut T> {
        self.items.get_mut(usize::try_from(handle).ok()?)?.as_mut()
    }

    pub(crate) fn remove(&mut self, handle: u64) {
        let Ok(i) = usize::try_from(handle) else {
            return;
        };
        if let Some(slot) = self.items.get_mut(i) {
            if slot.take().is_some() {
                self.free.push(i);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.items.len() - self.free.len()
    }
}

/// A number argument or value; ints convert.
pub(crate) fn number(vm: &Vm<World>, v: Value, what: &str) -> Result<f64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i as f64),
        Value::Float(f) => Ok(f),
        other => Err(err(t!(
            CoreValueMustBeNumber,
            what = what,
            found = vm.type_name(other)
        ))),
    }
}

/// Argument `i` of an engine function as a number (for a method `args[0]` is the receiver,
/// so `i` is also the argument's number). A wrong value names the argument and the VM adds
/// the function's usage (`docs/murkapl.md` §22.1).
pub(crate) fn arg_number(vm: &Vm<World>, args: &[Value], i: usize) -> Result<f64, RuntimeError> {
    match args.get(i).copied().unwrap_or(Value::Nil) {
        Value::Int(n) => Ok(n as f64),
        Value::Float(f) => Ok(f),
        other => Err(RuntimeError::bad_argument(
            i,
            &t!(CoreArgNumber),
            vm.type_name(other),
        )),
    }
}

/// Argument `i` as a text (see [`arg_number`]).
pub(crate) fn arg_text(vm: &Vm<World>, args: &[Value], i: usize) -> Result<String, RuntimeError> {
    let v = args.get(i).copied().unwrap_or(Value::Nil);
    vm.as_str(v)
        .map(str::to_owned)
        .ok_or_else(|| RuntimeError::bad_argument(i, &t!(CoreArgTextQuotes), vm.type_name(v)))
}

pub(crate) fn text(vm: &Vm<World>, v: Value, what: &str) -> Result<String, RuntimeError> {
    vm.as_str(v).map(str::to_owned).ok_or_else(|| {
        err(t!(
            CoreValueMustBeText,
            what = what,
            found = vm.type_name(v)
        ))
    })
}

/// NaN and infinity become 0 (the engine never stores a non-finite number).
pub(crate) fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// A script value as data for a property (numbers, texts, booleans, `nil`, lists).
pub(crate) fn to_property_data(vm: &Vm<World>, v: Value) -> Result<DataValue, String> {
    to_data(vm, v, 0, false)
}

/// A script value as save data: `nil`, booleans, numbers, texts, lists and maps with text
/// keys (`docs/mscn.md` §8.2).
pub(crate) fn to_save_data(vm: &Vm<World>, v: Value) -> Result<DataValue, String> {
    to_data(vm, v, 0, true)
}

fn to_data(vm: &Vm<World>, v: Value, depth: usize, maps: bool) -> Result<DataValue, String> {
    if depth > MAX_DEPTH {
        return Err(t!(CoreValueNestedTooDeeply));
    }
    Ok(match v {
        Value::Nil => DataValue::Nil,
        Value::Bool(b) => DataValue::Bool(b),
        Value::Int(i) => DataValue::Int(i),
        Value::Float(f) if f.is_finite() => DataValue::Float(f),
        // Property values clamp NaN and infinity; saves cannot store them.
        Value::Float(f) if !maps => DataValue::Float(f),
        Value::Float(f) => return Err(t!(CoreValueNotFinite, value = f)),
        Value::Obj(_) => {
            if let Some(s) = vm.as_str(v) {
                DataValue::Str(s.to_owned())
            } else if let Some(items) = vm.list_items(v) {
                let mut out = Vec::with_capacity(items.len());
                for &item in items {
                    out.push(to_data(vm, item, depth + 1, maps)?);
                }
                DataValue::List(out)
            } else if let Some(entries) = vm.map_entries(v).filter(|_| maps) {
                let mut out = Vec::with_capacity(entries.len());
                for (k, item) in entries {
                    let Some(key) = vm.as_str(k) else {
                        return Err(t!(CoreValueMapKeysTexts, found = vm.type_name(k)));
                    };
                    out.push((key.to_owned(), to_data(vm, item, depth + 1, maps)?));
                }
                DataValue::Map(out)
            } else {
                return Err(t!(CoreValueCannotStore, found = vm.type_name(v)));
            }
        }
    })
}

/// Data (from a save file or a `.mscn` `fields` block) as a script value.
pub(crate) fn from_data(vm: &mut Vm<World>, d: &DataValue) -> Result<Value, RuntimeError> {
    Ok(match d {
        DataValue::Nil => Value::Nil,
        DataValue::Bool(b) => Value::Bool(*b),
        DataValue::Int(i) => Value::Int(*i),
        DataValue::Float(f) => Value::Float(*f),
        DataValue::Str(s) => vm.new_string(s.clone())?,
        DataValue::Res(p) => vm.new_string(p.as_str().to_owned())?,
        DataValue::LocalRes(name) => vm.new_string(format!("${name}"))?,
        DataValue::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(from_data(vm, item)?);
            }
            vm.new_list(out)
        }
        DataValue::Map(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for (k, item) in entries {
                let key = vm.new_string(k.clone())?;
                out.push((key, from_data(vm, item)?));
            }
            vm.make_map(&out)?
        }
        DataValue::Typed(_) => match Color::from_data(d) {
            Ok(c) => vm.new_list(vec![
                Value::Float(c.r),
                Value::Float(c.g),
                Value::Float(c.b),
                Value::Float(c.a),
            ]),
            Err(e) => return Err(err(e)),
        },
    })
}

/// Out of range in a run that stops on errors (the editor, `murka run`): a number set by a
/// script outside `range` is an error with `hints` (the property's usage), "alpha must be 0
/// to 100, got 500". Exported games clamp it instead (`engine-api.md` §4.3). `data` is a
/// number or a list of numbers (one range for each).
pub(crate) fn check_range(
    w: &World,
    name: &str,
    range: Option<Range>,
    data: &DataValue,
    hints: impl FnOnce() -> Vec<String>,
) -> Result<(), RuntimeError> {
    let Some(range) = range.filter(|_| w.script.strict_ranges) else {
        return Ok(());
    };
    let single = [data.clone()];
    let values: &[DataValue] = match data {
        DataValue::List(items) => items,
        _ => &single,
    };
    for v in values {
        if let Some(n) = v.as_f64().filter(|n| !range.contains(*n)) {
            let mut lines = hints();
            lines.push(t!(CoreValueNoteExportedClamps));
            return Err(out_of_range(name, &range.describe(), n).with_hints(lines));
        }
    }
    Ok(())
}

/// "alpha must be 0 to 100, got 500" (with a note that exported games clamp).
pub(crate) fn out_of_range(name: &str, range: &str, got: f64) -> RuntimeError {
    let got = if got.is_nan() {
        "nan".to_owned()
    } else if got.fract() == 0.0 && got.abs() < 1e15 {
        format!("{}", got as i64)
    } else {
        format!("{got}")
    };
    err(t!(CoreRangeMustBe, name = name, range = range, got = got))
}

/// The channels of a color set by a script (see [`check_range`]): red, green and blue 0 to
/// 255, alpha 0 to 100. `what` starts the message: "color: red must be 0 to 255, got 300".
pub(crate) fn check_color_range(w: &World, what: &str, c: &Color) -> Result<(), RuntimeError> {
    if !w.script.strict_ranges {
        return Ok(());
    }
    let channels = [
        ("red", c.r, 255.0),
        ("green", c.g, 255.0),
        ("blue", c.b, 255.0),
        ("alpha", c.a, 100.0),
    ];
    for (channel, v, max) in channels {
        if !(0.0..=max).contains(&v) {
            let e = out_of_range(
                &format!("{what}: {channel}"),
                &t!(CoreRangeBetween, min = 0, max = max),
                v,
            );
            return Err(e.with_hints(vec![t!(CoreRangeNoteColorChannels)]));
        }
    }
    Ok(())
}

/// The message for a destroyed object (`engine-api.md` §6.2).
pub(crate) fn destroyed(w: &World, id: NodeId) -> RuntimeError {
    let name = w
        .tree
        .name_any(id)
        .map(str::to_owned)
        .or_else(|| w.script.graveyard.get(&id.to_bits()).cloned());
    match name {
        Some(name) => err(t!(CoreObjectDestroyedNamed, name = name)),
        None => err(t!(CoreObjectDestroyed)),
    }
}

/// Engine changes are not allowed while `draw()` runs (`engine-api.md` §6.6).
pub(crate) fn check_not_drawing(w: &World, what: &str) -> Result<(), RuntimeError> {
    not_in_draw(w, || t!(CoreDrawNotAllowed, what = what))
}

/// [`check_not_drawing`] for a change of a property: `thing` is `'x'` or `game.x`.
pub(crate) fn check_not_drawing_changing(w: &World, thing: &str) -> Result<(), RuntimeError> {
    not_in_draw(w, || t!(CoreDrawChangingNotAllowed, thing = thing))
}

/// [`check_not_drawing`] with its own sentence (`msg` takes no placeholders).
pub(crate) fn check_not_drawing_with(w: &World, msg: Msg) -> Result<(), RuntimeError> {
    not_in_draw(w, || murka_i18n::tr(msg, &[]))
}

fn not_in_draw(w: &World, message: impl FnOnce() -> String) -> Result<(), RuntimeError> {
    if w.script.draw.active {
        Err(err(message()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slab_reuses_slots() {
        let mut s: Slab<u8> = Slab::default();
        let a = s.insert(1);
        let b = s.insert(2);
        s.remove(a);
        s.remove(a);
        assert_eq!(s.len(), 1);
        let c = s.insert(3);
        assert_eq!(c, a);
        assert_eq!(s.get(b), Some(&2));
        assert_eq!(s.get(99), None);
        *s.get_mut(c).unwrap() = 4;
        assert_eq!(s.get(c), Some(&4));
    }
}
