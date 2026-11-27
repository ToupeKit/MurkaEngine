//! The `math` and `random` core library modules (`docs/murkapl.md` §14, §26).
//!
//! Number rules follow §3.3: functions that keep a value (`abs`, `min`, `max`, `clamp`) keep
//! ints as ints; `floor`, `ceil` and `round` return ints; the rest return floats. `random`
//! uses its own small generator (SplitMix64), so seeded sequences are identical on every
//! platform and in every build.

use std::cmp::Ordering;

use crate::docs::Doc;
use crate::ops;
use crate::stdlib::{expect_int, expect_list, expect_number, float_to_int};
use crate::value::{Value, format_float};
use crate::vm::{RuntimeError, Vm};

/// The members of the `math` module, for the compiler's "did you mean math.round?" hint.
pub(crate) const MATH_NAMES: &[&str] = &[
    "pi", "inf", "nan", "sqrt", "sin", "cos", "tan", "atan2", "abs", "floor", "ceil", "round",
    "min", "max", "clamp", "lerp",
];

/// Documentation of `math` and `random` (`docs/murkapl.md` §22.1).
pub(crate) static DOCS: &[Doc] = &[
    Doc::module(
        "math",
        "math functions and constants",
        "var d = math.sqrt(dx * dx + dy * dy)",
        &["math.round", "math.abs", "math.clamp"],
    ),
    Doc::constant("math.pi", "math.pi", "3.14159...", "var turn = 2 * math.pi"),
    Doc::constant(
        "math.inf",
        "math.inf",
        "a number bigger than every other",
        "var best = math.inf",
    ),
    Doc::constant(
        "math.nan",
        "math.nan",
        "\"not a number\"",
        "var unknown = math.nan",
    ),
    Doc::function(
        "math.sqrt",
        "math.sqrt(x)",
        "square root",
        "var d = math.sqrt(16)",
    ),
    Doc::function(
        "math.sin",
        "math.sin(radians)",
        "sine",
        "var s = math.sin(math.pi / 2)",
    ),
    Doc::function(
        "math.cos",
        "math.cos(radians)",
        "cosine",
        "var c = math.cos(0)",
    ),
    Doc::function(
        "math.tan",
        "math.tan(radians)",
        "tangent",
        "var t = math.tan(0.5)",
    ),
    Doc::function(
        "math.atan2",
        "math.atan2(y, x)",
        "the angle of the point (x, y) in radians",
        "var a = math.atan2(dy, dx)",
    ),
    Doc::function(
        "math.abs",
        "math.abs(x)",
        "the value without its sign",
        "var d = math.abs(-5)",
    ),
    Doc::function(
        "math.floor",
        "math.floor(x)",
        "rounds down to a whole number",
        "var n = math.floor(2.7)",
    ),
    Doc::function(
        "math.ceil",
        "math.ceil(x)",
        "rounds up to a whole number",
        "var n = math.ceil(2.1)",
    ),
    Doc::function(
        "math.round",
        "math.round(x)",
        "rounds to the nearest whole number",
        "var n = math.round(2.5)",
    ),
    Doc::function(
        "math.min",
        "math.min(value, ...)",
        "the smallest of the numbers, or of the items of one list",
        "var low = math.min(a, b)",
    )
    .notes(&["one list works too: math.min(scores)"]),
    Doc::function(
        "math.max",
        "math.max(value, ...)",
        "the biggest of the numbers, or of the items of one list",
        "var high = math.max(a, b)",
    )
    .notes(&["one list works too: math.max(scores)"]),
    Doc::function(
        "math.clamp",
        "math.clamp(x, min, max)",
        "keeps x between min and max",
        "hp = math.clamp(hp, 0, 100)",
    ),
    Doc::function(
        "math.lerp",
        "math.lerp(a, b, t)",
        "the value at t (0 to 1) between a and b",
        "var mid = math.lerp(0, 100, 0.5)",
    ),
    Doc::module(
        "random",
        "random numbers",
        "var n = random.int(100, 400)",
        &["random.int", "random.float", "random.choice"],
    ),
    Doc::function(
        "random.seed",
        "random.seed(n)",
        "restarts the numbers; the same seed gives the same numbers",
        "random.seed(42)",
    ),
    Doc::function(
        "random.int",
        "random.int(min, max)",
        "whole number from min to max",
        "var n = random.int(1, 6)",
    )
    .aliases(&["randint", "randInt", "randomInt"]),
    Doc::function(
        "random.float",
        "random.float()",
        "number from 0 to 1",
        "var f = random.float()",
    )
    .aliases(&["rand", "randFloat"]),
    Doc::function(
        "random.choice",
        "random.choice(list)",
        "random item of a list",
        "var c = random.choice([\"red\", \"blue\"])",
    )
    .aliases(&["pick"]),
];

pub(crate) fn register<H>(vm: &mut Vm<H>) {
    let math = vec![
        ("pi", Value::Float(std::f64::consts::PI)),
        ("inf", Value::Float(f64::INFINITY)),
        ("nan", Value::Float(f64::NAN)),
        ("sqrt", vm.new_native("math.sqrt", 1, Some(1), sqrt)),
        ("sin", vm.new_native("math.sin", 1, Some(1), sin)),
        ("cos", vm.new_native("math.cos", 1, Some(1), cos)),
        ("tan", vm.new_native("math.tan", 1, Some(1), tan)),
        ("atan2", vm.new_native("math.atan2", 2, Some(2), atan2)),
        ("abs", vm.new_native("math.abs", 1, Some(1), abs)),
        ("floor", vm.new_native("math.floor", 1, Some(1), floor)),
        ("ceil", vm.new_native("math.ceil", 1, Some(1), ceil)),
        ("round", vm.new_native("math.round", 1, Some(1), round)),
        ("min", vm.new_native("math.min", 1, None, min)),
        ("max", vm.new_native("math.max", 1, None, max)),
        ("clamp", vm.new_native("math.clamp", 3, Some(3), clamp)),
        ("lerp", vm.new_native("math.lerp", 3, Some(3), lerp)),
    ];
    debug_assert!(math.iter().map(|(n, _)| *n).eq(MATH_NAMES.iter().copied()));
    let math = vm.new_builtin_module("math", math);
    vm.set_prelude("math", math);

    let random = vec![
        ("seed", vm.new_native("random.seed", 1, Some(1), seed)),
        ("int", vm.new_native("random.int", 2, Some(2), random_int)),
        (
            "float",
            vm.new_native("random.float", 0, Some(0), random_float),
        ),
        ("choice", vm.new_native("random.choice", 1, Some(1), choice)),
    ];
    let random = vm.new_builtin_module("random", random);
    vm.set_prelude("random", random);
}

// ---- math -----------------------------------------------------------------------------------

fn float_fn<H>(
    vm: &Vm<H>,
    name: &str,
    args: &[Value],
    f: fn(f64) -> f64,
) -> Result<Value, RuntimeError> {
    Ok(Value::Float(f(expect_number(vm, name, args[0])?)))
}

fn sqrt<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    float_fn(vm, "math.sqrt", args, f64::sqrt)
}

fn sin<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    float_fn(vm, "math.sin", args, f64::sin)
}

fn cos<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    float_fn(vm, "math.cos", args, f64::cos)
}

fn tan<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    float_fn(vm, "math.tan", args, f64::tan)
}

fn atan2<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let y = expect_number(vm, "math.atan2", args[0])?;
    let x = expect_number(vm, "math.atan2", args[1])?;
    Ok(Value::Float(y.atan2(x)))
}

fn abs<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    match args[0] {
        Value::Int(i) => i.checked_abs().map(Value::Int).ok_or_else(|| {
            RuntimeError::new(format!(
                "integer overflow: math.abs({i}) does not fit in an int"
            ))
        }),
        v => Ok(Value::Float(expect_number(vm, "math.abs", v)?.abs())),
    }
}

/// `floor`, `ceil`, `round`: an int (ints pass through), or an error for NaN, infinities and
/// floats outside the int range.
fn to_int<H>(vm: &Vm<H>, name: &str, v: Value, f: fn(f64) -> f64) -> Result<Value, RuntimeError> {
    if let Value::Int(i) = v {
        return Ok(Value::Int(i));
    }
    let x = expect_number(vm, name, v)?;
    float_to_int(f(x)).map(Value::Int).ok_or_else(|| {
        RuntimeError::new(format!(
            "{name}() cannot convert {} to int",
            format_float(x)
        ))
    })
}

fn floor<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    to_int(vm, "math.floor", args[0], f64::floor)
}

fn ceil<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    to_int(vm, "math.ceil", args[0], f64::ceil)
}

/// Rounds half away from zero (`round(2.5) == 3`, `round(-2.5) == -3`).
fn round<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    to_int(vm, "math.round", args[0], f64::round)
}

/// Exact comparison of two numbers (no rounding of large ints); `None` with NaN.
fn cmp_numbers(a: Value, b: Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Some(x.cmp(&y)),
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(&y),
        (Value::Int(i), Value::Float(f)) => ops::cmp_int_float(i, f),
        (Value::Float(f), Value::Int(i)) => ops::cmp_int_float(i, f).map(Ordering::reverse),
        _ => None,
    }
}

/// `min`/`max`: the first argument that is smallest/largest, unchanged (ints stay ints); if
/// any argument is NaN the result is NaN. One list argument means its items
/// (`math.max(scores)`).
fn extreme<H>(
    vm: &Vm<H>,
    name: &str,
    args: &[Value],
    want: Ordering,
) -> Result<Value, RuntimeError> {
    let args = match args {
        [one] => match vm.list_items(*one) {
            Some([]) => {
                return Err(RuntimeError::new(format!(
                    "{name}() of an empty list: the list has no items"
                )));
            }
            Some(items) => items,
            None => args,
        },
        _ => args,
    };
    let mut best = args[0];
    let mut nan = None;
    for &v in args {
        if expect_number(vm, name, v)?.is_nan() {
            nan.get_or_insert(v);
        }
    }
    if let Some(nan) = nan {
        return Ok(nan);
    }
    for &v in &args[1..] {
        if cmp_numbers(v, best) == Some(want) {
            best = v;
        }
    }
    Ok(best)
}

fn min<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    extreme(vm, "math.min", args, Ordering::Less)
}

fn max<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    extreme(vm, "math.max", args, Ordering::Greater)
}

/// `clamp(x, lo, hi)`: `lo` if `x < lo`, `hi` if `x > hi`, else `x` (types unchanged). A NaN
/// `x` gives NaN; a NaN bound is an error.
fn clamp<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    for &v in args {
        expect_number(vm, "math.clamp", v)?;
    }
    let (x, lo, hi) = (args[0], args[1], args[2]);
    if [lo, hi]
        .iter()
        .any(|b| matches!(b, Value::Float(f) if f.is_nan()))
    {
        return Err(RuntimeError::new("clamp bounds must not be nan"));
    }
    if cmp_numbers(lo, hi) == Some(Ordering::Greater) {
        return Err(RuntimeError::new(format!(
            "math.clamp() needs lo <= hi, got lo = {} and hi = {}",
            vm.display(lo),
            vm.display(hi)
        )));
    }
    Ok(if cmp_numbers(x, lo) == Some(Ordering::Less) {
        lo
    } else if cmp_numbers(x, hi) == Some(Ordering::Greater) {
        hi
    } else {
        x
    })
}

/// `lerp(a, b, t)`: `a + (b - a) * t`, as a float.
fn lerp<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let a = expect_number(vm, "math.lerp", args[0])?;
    let b = expect_number(vm, "math.lerp", args[1])?;
    let t = expect_number(vm, "math.lerp", args[2])?;
    Ok(Value::Float(a + (b - a) * t))
}

// ---- random ---------------------------------------------------------------------------------

/// SplitMix64: one 64-bit state word, good statistical quality for games, identical results
/// on 32-bit and 64-bit targets.
pub(crate) fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A uniform integer in `0..span` (`span > 0`), without modulo bias (Lemire's method).
fn below(state: &mut u64, span: u64) -> u64 {
    let mut m = u128::from(next_u64(state)) * u128::from(span);
    if (m as u64) < span {
        let threshold = span.wrapping_neg() % span;
        while (m as u64) < threshold {
            m = u128::from(next_u64(state)) * u128::from(span);
        }
    }
    (m >> 64) as u64
}

/// `random.seed(n)`: restarts the sequence; the same seed gives the same numbers.
fn seed<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let n = expect_int(vm, "random.seed", args[0])?;
    vm.rng_state = n as u64;
    Ok(Value::Nil)
}

/// `random.int(a, b)`: a uniform int with `a <= n <= b`.
fn random_int<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let a = expect_int(vm, "random.int", args[0])?;
    let b = expect_int(vm, "random.int", args[1])?;
    if a > b {
        return Err(RuntimeError::new(format!(
            "random.int() needs min <= max, got min = {a} and max = {b}"
        )));
    }
    // b - a fits in a u64 (it is at most 2^64 - 1).
    let width = b.wrapping_sub(a) as u64;
    let offset = match width.checked_add(1) {
        Some(span) => below(&mut vm.rng_state, span),
        // The whole int range.
        None => next_u64(&mut vm.rng_state),
    };
    Ok(Value::Int(a.wrapping_add(offset as i64)))
}

/// `random.float()`: a uniform float with `0.0 <= x < 1.0` (53 random bits).
fn random_float<H>(vm: &mut Vm<H>, _: &mut H, _: &[Value]) -> Result<Value, RuntimeError> {
    let bits = next_u64(&mut vm.rng_state) >> 11;
    Ok(Value::Float(bits as f64 * (1.0 / (1u64 << 53) as f64)))
}

/// `random.choice(list)`: a uniformly chosen item.
fn choice<H>(vm: &mut Vm<H>, _: &mut H, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = expect_list(vm, "random.choice", args[0])?;
    let len = vm.heap.list(r).map_or(0, Vec::len);
    if len == 0 {
        return Err(RuntimeError::new("random.choice() on an empty list"));
    }
    // A list length fits in a u64 and the result is below it.
    let i = below(&mut vm.rng_state, len as u64) as usize;
    Ok(vm.heap.list(r).map_or(Value::Nil, |items| items[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_reference_values() {
        // First outputs for seed 0 from the reference implementation.
        let mut s = 0u64;
        assert_eq!(next_u64(&mut s), 0xe220_a839_7b1d_cdaf);
        assert_eq!(next_u64(&mut s), 0x6e78_9e6a_a1b9_65f4);
    }

    #[test]
    fn below_stays_in_range() {
        let mut s = 42u64;
        for span in [1u64, 2, 3, 7, 1000, u64::MAX] {
            for _ in 0..100 {
                assert!(below(&mut s, span) < span);
            }
        }
    }
}
