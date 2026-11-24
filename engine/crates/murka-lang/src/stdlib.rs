//! Core library natives available in every module's prelude (`docs/murkapl.md` §14, §23).
//!
//! M1 provides `print`, `str`, `int`, `float`, `type`, `len` (strings) and `assert`.

use crate::value::Value;
use crate::vm::{RuntimeError, Vm};

pub(crate) fn register_core<H>(vm: &mut Vm<H>) {
    vm.register_native("print", 0, None, print);
    vm.register_native("str", 1, Some(1), str_);
    vm.register_native("int", 1, Some(1), int);
    vm.register_native("float", 1, Some(1), float);
    vm.register_native("type", 1, Some(1), type_);
    vm.register_native("len", 1, Some(1), len);
    vm.register_native("assert", 1, Some(2), assert);
}

/// `print(a, b, ...)`: the `str()` forms separated by spaces, then a newline.
fn print<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let mut line = String::new();
    for (i, &arg) in args.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        line.push_str(&vm.display(arg));
    }
    line.push('\n');
    vm.write_output(&line);
    Ok(Value::Nil)
}

fn str_<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    if vm.as_str(args[0]).is_some() {
        return Ok(args[0]);
    }
    let text = vm.display(args[0]);
    Ok(vm.alloc_string(text))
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
fn float_to_int(f: f64) -> Option<i64> {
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
    let name = vm.type_name(args[0]);
    Ok(vm.intern(name))
}

/// `len(x)`: characters of a string. Lists and maps arrive in M2.
fn len<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    match vm.str_char_count(args[0]) {
        Some(n) => Ok(Value::Int(i64::from(n))),
        None => Err(RuntimeError::new(format!(
            "len() expects a string, got {}",
            vm.type_name(args[0])
        ))),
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
