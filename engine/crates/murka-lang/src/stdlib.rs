//! Core library natives available in every module's prelude (`docs/murkapl.md` §14, §23):
//! `print`, `str`, `int`, `float`, `type`, `len`, `assert`, `range`, `input`, plus the
//! built-in methods ([`crate::methods`]) and the `math` and `random` modules
//! ([`crate::corelib`]).

use murka_i18n::t;

use crate::docs::Doc;
use crate::heap::{Object, RangeObj};
use crate::value::Value;
use crate::vm::{RuntimeError, Vm, WaitRequest};

/// Documentation of the prelude functions (`docs/murkapl.md` §22.1).
pub(crate) static DOCS: &[Doc] = &[
    Doc::function(
        "print",
        "print(value, ...)",
        "shows values in the log, separated by spaces",
        "print(\"score:\", score)",
    ),
    Doc::function(
        "str",
        "str(value)",
        "the value as text",
        "var label = \"Lives: \" + str(lives)",
    )
    .aliases(&["string", "tostring"]),
    Doc::function(
        "int",
        "int(value)",
        "a whole number (cuts off decimals, reads texts)",
        "var n = int(\"42\")",
    )
    .notes(&["to round a number use math.round(x)"]),
    Doc::function(
        "float",
        "float(value)",
        "a number with decimals (also reads texts)",
        "var f = float(\"2.5\")",
    ),
    Doc::function(
        "type",
        "type(value)",
        "the type name: \"int\", \"string\", \"list\", ...",
        "if type(x) == \"int\" then print(\"whole\") end",
    ),
    Doc::function(
        "len",
        "len(value)",
        "number of characters of a text or items of a list or map",
        "var count = len(enemies)",
    )
    .aliases(&["length"]),
    Doc::function(
        "assert",
        "assert(condition, message = \"assertion failed\")",
        "stops with an error when the condition is false",
        "assert(lives >= 0, \"lives cannot be negative\")",
    ),
    Doc::function(
        "range",
        "range(stop) / range(start, stop, step = 1)",
        "whole numbers from start up to (not including) stop",
        "for i in range(10) do print(i) end",
    ),
    Doc::function(
        "input",
        "input(prompt = \"\")",
        "reads a line typed by the user (murka script)",
        "var name = input(\"name? \")",
    ),
    Doc::function(
        "wait",
        "wait(seconds)",
        "pauses this code; the game goes on meanwhile",
        "wait(2)",
    )
    .notes(&["on a line of its own also without parentheses: wait 2, wait 500 ms (ms, s, m, h)"])
    .aliases(&["sleep", "delay"]),
    Doc::function(
        "every",
        "every time unit do ... end",
        "runs the lines inside again and again, once every time of game time",
        "every 1 s do score += 1 end",
    )
    .notes(&[
        "units: ms, s, m, h; no unit means seconds; break inside stops it",
        "write it at the top level of a file, in a class body or in ready()",
    ]),
];

/// Common mistakes of beginners and of people who know another language (`True`, `null`,
/// `x.length`, `math.pow`, `s.contains(...)`): errors about them say what to write instead
/// ([`crate::docs::DocKind::Mistake`]).
pub(crate) static MISTAKES: &[Doc] = &[
    // ---- undefined bare names ----------------------------------------------------------
    Doc::mistake(
        "mistake.name.True",
        "true",
        "use true: true, false and nil are written in lowercase",
        "var alive = true",
    ),
    Doc::mistake(
        "mistake.name.False",
        "false",
        "use false: true, false and nil are written in lowercase",
        "var done = false",
    ),
    Doc::mistake(
        "mistake.name.None",
        "nil",
        "use nil for \"no value\"",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.null",
        "nil",
        "use nil for \"no value\"",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.NULL",
        "nil",
        "use nil for \"no value\"",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.Nil",
        "nil",
        "use nil for \"no value\" (in lowercase)",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.undefined",
        "nil",
        "use nil for \"no value\"",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.nullptr",
        "nil",
        "use nil for \"no value\"",
        "var target = nil",
    ),
    Doc::mistake(
        "mistake.name.toString",
        "str(value)",
        "use str(value) to make a text",
        "var label = \"Lives: \" + str(lives)",
    ),
    Doc::mistake(
        "mistake.name.tostring",
        "str(value)",
        "use str(value) to make a text",
        "var label = \"Lives: \" + str(lives)",
    ),
    Doc::mistake(
        "mistake.name.to_string",
        "str(value)",
        "use str(value) to make a text",
        "var label = \"Lives: \" + str(lives)",
    ),
    Doc::mistake(
        "mistake.name.String",
        "str(value)",
        "use str(value) to make a text",
        "var label = \"Lives: \" + str(lives)",
    ),
    Doc::mistake(
        "mistake.name.length",
        "len(value)",
        "use len(value) for the length of a text, list or map",
        "var count = len(enemies)",
    ),
    Doc::mistake(
        "mistake.name.size",
        "len(value)",
        "use len(value) for the length of a text, list or map",
        "var count = len(enemies)",
    ),
    Doc::mistake(
        "mistake.name.strlen",
        "len(value)",
        "use len(value) for the length of a text, list or map",
        "var count = len(name)",
    ),
    Doc::mistake(
        "mistake.name.pow",
        "a ** b",
        "use a ** b for powers",
        "var area = 2 ** 3",
    )
    .notes(&["'^' is not a power in MurkaPL: it is the bitwise xor"]),
    Doc::mistake(
        "mistake.name.this",
        "self",
        "use self for the object itself (inside a class)",
        "x += 5    # in a method, the same as self.x += 5",
    ),
    Doc::mistake(
        "mistake.name.console",
        "print(value, ...)",
        "use print(...) to show values in the log",
        "print(\"score:\", score)",
    ),
    Doc::mistake(
        "mistake.name.echo",
        "print(value, ...)",
        "use print(...) to show values in the log",
        "print(\"score:\", score)",
    ),
    Doc::mistake(
        "mistake.name.puts",
        "print(value, ...)",
        "use print(...) to show values in the log",
        "print(\"score:\", score)",
    ),
    Doc::mistake(
        "mistake.name.println",
        "print(value, ...)",
        "use print(...) to show values in the log",
        "print(\"score:\", score)",
    ),
    Doc::mistake(
        "mistake.name.printf",
        "print(value, ...)",
        "use print(...) with an f-string",
        "print(f\"score: {score}\")",
    ),
    // ---- methods of lists, texts and maps ---------------------------------------------
    Doc::mistake(
        "mistake.list.length",
        "len(list)",
        "use len(list) for the number of items",
        "print(len(items))",
    ),
    Doc::mistake(
        "mistake.list.size",
        "len(list)",
        "use len(list) for the number of items",
        "print(len(items))",
    ),
    Doc::mistake(
        "mistake.list.len",
        "len(list)",
        "use len(list) for the number of items",
        "print(len(items))",
    ),
    Doc::mistake(
        "mistake.list.count",
        "len(list)",
        "use len(list) for the number of items",
        "print(len(items))",
    ),
    Doc::mistake(
        "mistake.string.length",
        "len(text)",
        "use len(text) for the number of characters",
        "print(len(name))",
    ),
    Doc::mistake(
        "mistake.string.size",
        "len(text)",
        "use len(text) for the number of characters",
        "print(len(name))",
    ),
    Doc::mistake(
        "mistake.string.len",
        "len(text)",
        "use len(text) for the number of characters",
        "print(len(name))",
    ),
    Doc::mistake(
        "mistake.map.length",
        "len(map)",
        "use len(map) for the number of keys",
        "print(len(stats))",
    ),
    Doc::mistake(
        "mistake.map.size",
        "len(map)",
        "use len(map) for the number of keys",
        "print(len(stats))",
    ),
    Doc::mistake(
        "mistake.map.len",
        "len(map)",
        "use len(map) for the number of keys",
        "print(len(stats))",
    ),
    Doc::mistake(
        "mistake.map.count",
        "len(map)",
        "use len(map) for the number of keys",
        "print(len(stats))",
    ),
    Doc::mistake(
        "mistake.string.contains",
        "part in text",
        "use \"a\" in text, or text.find(\"a\") which is nil when it is not there",
        "if \"_\" in name then print(\"found\") end",
    ),
    Doc::mistake(
        "mistake.string.includes",
        "part in text",
        "use \"a\" in text, or text.find(\"a\") which is nil when it is not there",
        "if \"_\" in name then print(\"found\") end",
    ),
    Doc::mistake(
        "mistake.list.toString",
        "str(value)",
        "use str(value) to make a text",
        "print(str(items))",
    ),
    Doc::mistake(
        "mistake.string.toString",
        "str(value)",
        "a text is a text already; str(value) makes a text of any value",
        "print(str(score))",
    ),
    Doc::mistake(
        "mistake.map.toString",
        "str(value)",
        "use str(value) to make a text",
        "print(str(stats))",
    ),
    // ---- math --------------------------------------------------------------------------
    Doc::mistake(
        "mistake.math.pow",
        "a ** b",
        "use a ** b for powers",
        "var area = 2 ** 3",
    )
    .notes(&["'^' is not a power in MurkaPL: it is the bitwise xor"]),
    Doc::mistake(
        "mistake.math.power",
        "a ** b",
        "use a ** b for powers",
        "var area = 2 ** 3",
    )
    .notes(&["'^' is not a power in MurkaPL: it is the bitwise xor"]),
    Doc::mistake(
        "mistake.math.random",
        "random.int(min, max) / random.float()",
        "random numbers are in the random module: random.int(min, max) or random.float()",
        "var n = random.int(1, 6)",
    ),
];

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
        _ => Err(
            RuntimeError::new(t!(LangExpectInt, func = func, ty = vm.type_name(v))).with_usage(),
        ),
    }
}

pub(crate) fn expect_number<H>(vm: &Vm<H>, func: &str, v: Value) -> Result<f64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i as f64),
        Value::Float(f) => Ok(f),
        _ => Err(
            RuntimeError::new(t!(LangExpectNumber, func = func, ty = vm.type_name(v))).with_usage(),
        ),
    }
}

pub(crate) fn expect_str<'a, H>(
    vm: &'a Vm<H>,
    func: &str,
    v: Value,
) -> Result<&'a str, RuntimeError> {
    vm.as_str(v).ok_or_else(|| {
        RuntimeError::new(t!(LangExpectString, func = func, ty = vm.type_name(v))).with_usage()
    })
}

pub(crate) fn expect_list<H>(
    vm: &Vm<H>,
    func: &str,
    v: Value,
) -> Result<crate::value::GcRef, RuntimeError> {
    match v.as_obj() {
        Some(r) if vm.heap.list(r).is_some() => Ok(r),
        _ => Err(
            RuntimeError::new(t!(LangExpectList, func = func, ty = vm.type_name(v))).with_usage(),
        ),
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
            RuntimeError::new(t!(LangConvertToInt, value = crate::value::format_float(f)))
        }),
        v => match vm.as_str(v) {
            Some(s) => s
                .trim()
                .parse::<i64>()
                .map(Value::Int)
                .map_err(|_| RuntimeError::new(t!(LangConvertStringToInt, text = s))),
            None => Err(RuntimeError::new(t!(
                LangConvertToInt,
                value = vm.type_name(v)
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
            Some(s) => s
                .trim()
                .parse::<f64>()
                .map(Value::Float)
                .map_err(|_| RuntimeError::new(t!(LangConvertStringToFloat, text = s))),
            None => Err(RuntimeError::new(t!(
                LangConvertToFloat,
                value = vm.type_name(v)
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
            .ok_or_else(|| RuntimeError::new(t!(LangRangeTooLong)))?,
        _ => {
            return Err(
                RuntimeError::new(t!(LangLenExpects, ty = vm.type_name(args[0]))).with_usage(),
            );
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
                return Err(
                    RuntimeError::new(t!(LangRangeExpectsInt, ty = vm.type_name(arg))).with_usage(),
                );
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
        return Err(RuntimeError::new(t!(LangRangeStepZero)));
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
        Some(&msg) => t!(LangAssertFailedWith, message = vm.display(msg)),
        None => t!(LangAssertFailed),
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
            return Err(RuntimeError::new(t!(
                LangWaitExpectsNumber,
                ty = vm.type_name(v)
            )));
        }
    };
    if seconds.is_nan() {
        return Err(RuntimeError::new(t!(LangWaitNan)));
    }
    if seconds < 0.0 {
        return Err(RuntimeError::new(t!(
            LangWaitNegative,
            seconds = vm.display(args[0])
        )));
    }
    if seconds.is_infinite() {
        return Err(RuntimeError::new(t!(LangWaitInfinite)));
    }
    vm.suspend(WaitRequest { seconds })
}

/// The hidden native [`crate::compiler::WAIT_UNIT_NATIVE`]: `[value, unit word]` of `wait
/// delay ms` → the value in seconds. A value that is not a number is a `wait` error with the
/// usage (`wait nil ms`); `wait()` itself checks the seconds after that.
pub(crate) fn wait_unit<H>(
    vm: &mut Vm<H>,
    _: &mut H,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let &[value, unit] = args else {
        return Err(RuntimeError::new(
            "internal error: a wait unit takes two values",
        ));
    };
    let n = match value {
        Value::Int(i) => i as f64,
        Value::Float(f) => f,
        other => {
            let hints = vm.docs().hints("wait");
            return Err(
                RuntimeError::new(t!(LangWaitExpectsNumber, ty = vm.type_name(other)))
                    .with_hints(hints),
            );
        }
    };
    let unit = vm
        .as_str(unit)
        .and_then(crate::ast::TimeUnit::from_word)
        .unwrap_or(crate::ast::TimeUnit::S);
    Ok(Value::Float(unit.to_seconds(n)))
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
