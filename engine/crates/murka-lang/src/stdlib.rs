//! Core library natives available in every module's prelude (`docs/murkapl.md` §14, §23):
//! `print`, `str`, `int`, `float`, `type`, `len`, `assert`, `range`, `input`, plus the
//! built-in methods ([`crate::methods`]) and the `math` and `random` modules
//! ([`crate::corelib`]).

use crate::heap::{Object, RangeObj};
use crate::value::Value;
use crate::vm::{RuntimeError, Vm, WaitRequest};

pub(crate) fn register_core<H>(vm: &mut Vm<H>) {
    vm.register_native("print", 0, None, print);
    vm.register_native("str", 1, Some(1), str_);
    vm.register_native("int", 1, Some(1), int);
    vm.register_native("float", 1, Some(1), float);
    vm.register_native("type", 1, Some(1), type_);
    vm.register_native("len", 1, Some(1), len);
    vm.register_native("assert", 1, Some(2), assert);
    vm.register_native("range", 1, Some(3), range);
    vm.register_native("input", 0, Some(1), input);
    vm.register_native("wait", 0, Some(1), wait);
    crate::methods::register(vm);
    crate::corelib::register(vm);
}

// ---- argument helpers (uniform messages: "f() expects ..., got <type>") --------------------

pub(crate) fn expect_int<H>(vm: &Vm<H>, func: &str, v: Value) -> Result<i64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i),
        _ => Err(RuntimeError::new(format!(
            "{func}() expects an int, got {}",
            vm.type_name(v)
        ))),
    }
}

pub(crate) fn expect_number<H>(vm: &Vm<H>, func: &str, v: Value) -> Result<f64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i as f64),
        Value::Float(f) => Ok(f),
        _ => Err(RuntimeError::new(format!(
            "{func}() expects a number, got {}",
            vm.type_name(v)
        ))),
    }
}

pub(crate) fn expect_str<'a, H>(
    vm: &'a Vm<H>,
    func: &str,
    v: Value,
) -> Result<&'a str, RuntimeError> {
    vm.as_str(v).ok_or_else(|| {
        RuntimeError::new(format!(
            "{func}() expects a string, got {}",
            vm.type_name(v)
        ))
    })
}

pub(crate) fn expect_list<H>(
    vm: &Vm<H>,
    func: &str,
    v: Value,
) -> Result<crate::value::GcRef, RuntimeError> {
    match v.as_obj() {
        Some(r) if vm.heap.list(r).is_some() => Ok(r),
        _ => Err(RuntimeError::new(format!(
            "{func}() expects a list, got {}",
            vm.type_name(v)
        ))),
    }
}

/// `print(a, b, ...)`: the `str()` forms separated by spaces, then a newline.
fn print<H>(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let mut line = String::new();
    for (i, &arg) in args.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        line.push_str(&vm.str_value(host, arg)?);
    }
    line.push('\n');
    vm.write_output(&line);
    Ok(Value::Nil)
}

/// `str(x)`: instances whose class defines `toString()` are converted by calling it (§9.3).
fn str_<H>(vm: &mut Vm<H>, host: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    if vm.as_str(args[0]).is_some() {
        return Ok(args[0]);
    }
    let text = vm.str_value(host, args[0])?;
    vm.new_string(text)
}

/// `int(x)`: truncates floats toward zero and parses strings (§3.3).
fn int<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    match args[0] {
        Value::Int(i) => Ok(Value::Int(i)),
        Value::Float(f) => float_to_int(f).map(Value::Int).ok_or_else(|| {
            RuntimeError::new(format!(
                "cannot convert {} to int",
                crate::value::format_float(f)
            ))
        }),
        v => match vm.as_str(v) {
            Some(s) => s.trim().parse::<i64>().map(Value::Int).map_err(|_| {
                RuntimeError::new(format!("cannot convert the string \"{s}\" to int"))
            }),
            None => Err(RuntimeError::new(format!(
                "cannot convert {} to int",
                vm.type_name(v)
            ))),
        },
    }
}

/// Truncates toward zero; `None` for NaN, infinities and values outside the int range.
pub(crate) fn float_to_int(f: f64) -> Option<i64> {
    // -2^63 is representable exactly; 2^63 is the first value that is too large.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    let t = f.trunc();
    if (-LIMIT..LIMIT).contains(&t) {
        Some(t as i64)
    } else {
        None
    }
}

fn float<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    match args[0] {
        Value::Int(i) => Ok(Value::Float(i as f64)),
        Value::Float(f) => Ok(Value::Float(f)),
        v => match vm.as_str(v) {
            Some(s) => s.trim().parse::<f64>().map(Value::Float).map_err(|_| {
                RuntimeError::new(format!("cannot convert the string \"{s}\" to float"))
            }),
            None => Err(RuntimeError::new(format!(
                "cannot convert {} to float",
                vm.type_name(v)
            ))),
        },
    }
}

fn type_<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let name = vm.type_name(args[0]).to_owned();
    Ok(vm.intern(&name))
}

/// `len(x)`: characters of a string (§11.2), items of a list, entries of a map, values of a
/// range.
fn len<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let n = match args[0].as_obj().map(|r| vm.heap.get(r)) {
        Some(Object::String(s)) => i64::from(s.char_count()),
        // Lists and maps hold at most u32::MAX items, so the count fits in an i64.
        Some(Object::List(items)) => items.len() as i64,
        Some(Object::Map(m)) => m.len() as i64,
        Some(Object::Range(r)) => r
            .len()
            .ok_or_else(|| RuntimeError::new("range is too long"))?,
        _ => {
            return Err(RuntimeError::new(format!(
                "len() expects a string, list, map or range, got {}",
                vm.type_name(args[0])
            )));
        }
    };
    Ok(Value::Int(n))
}

/// `range(stop)`, `range(start, stop)`, `range(start, stop, step)`: ints, end exclusive.
fn range<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let mut ints = [0i64; 3];
    for (slot, &arg) in ints.iter_mut().zip(args) {
        *slot = match arg {
            Value::Int(i) => i,
            _ => {
                return Err(RuntimeError::new(format!(
                    "range() expects int arguments, got {}",
                    vm.type_name(arg)
                )));
            }
        };
    }
    let range = match args.len() {
        1 => RangeObj {
            start: 0,
            stop: ints[0],
            step: 1,
        },
        2 => RangeObj {
            start: ints[0],
            stop: ints[1],
            step: 1,
        },
        _ => RangeObj {
            start: ints[0],
            stop: ints[1],
            step: ints[2],
        },
    };
    if range.step == 0 {
        return Err(RuntimeError::new("range() step cannot be 0"));
    }
    Ok(Value::Obj(vm.heap.alloc(Object::Range(range))))
}

/// `input(prompt = "")`: prints the prompt (no newline), then reads one line from the host's
/// input source. Returns the line without its line ending, or `nil` at the end of the input
/// or when the host has no input source.
fn input<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    if let Some(&prompt) = args.first() {
        let text = vm.display(prompt);
        vm.write_output(&text);
    }
    vm.flush_output();
    match vm.read_input_line() {
        Some(line) => vm.new_string(line),
        None => Ok(Value::Nil),
    }
}

fn assert<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    if args[0].is_truthy() {
        return Ok(Value::Nil);
    }
    Err(RuntimeError::new(match args.get(1) {
        Some(&msg) => format!("assertion failed: {}", vm.display(msg)),
        None => "assertion failed".to_owned(),
    }))
}

/// `wait(seconds)` (engine-api.md §9): suspends the running fiber; `wait`, `wait()` and
/// `wait(0)` wait until the next frame.
fn wait<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let seconds = match args.first() {
        None => 0.0,
        Some(&Value::Int(i)) => i as f64,
        Some(&Value::Float(f)) => f,
        Some(&v) => {
            return Err(RuntimeError::new(format!(
                "wait() expects a number of seconds, got {}",
                vm.type_name(v)
            )));
        }
    };
    if seconds.is_nan() {
        return Err(RuntimeError::new(
            "wait() expects a number of seconds, got nan",
        ));
    }
    if seconds < 0.0 {
        return Err(RuntimeError::new(format!(
            "wait() cannot wait a negative time ({} seconds)",
            vm.display(args[0])
        )));
    }
    if seconds.is_infinite() {
        return Err(RuntimeError::new("wait() needs a finite number of seconds"));
    }
    vm.suspend(WaitRequest { seconds })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_to_int_bounds() {
        assert_eq!(float_to_int(3.9), Some(3));
        assert_eq!(float_to_int(-3.9), Some(-3));
        assert_eq!(float_to_int(-9_223_372_036_854_775_808.0), Some(i64::MIN));
        assert_eq!(float_to_int(9_223_372_036_854_775_808.0), None);
        assert_eq!(float_to_int(f64::NAN), None);
        assert_eq!(float_to_int(f64::INFINITY), None);
    }
}
