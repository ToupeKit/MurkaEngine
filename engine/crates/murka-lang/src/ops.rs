//! Operators on values: the exact number, string, equality and ordering rules of
//! `docs/murkapl.md` §3.2, §3.3 and §11.2. Errors are runtime error messages.

use std::cmp::Ordering;

use crate::heap::{ClassKind, Heap, Object};
use crate::value::Value;

/// Longest string a script can build (§25): 2^31 − 1 bytes.
pub const MAX_STRING_BYTES: usize = i32::MAX as usize;

/// Longest list a script can build (§25). Checked in `u64` so 32-bit targets agree.
pub const MAX_LIST_LEN: u64 = u32::MAX as u64;

/// Fails when a list would grow beyond [`MAX_LIST_LEN`].
pub fn check_list_len(len: usize) -> Result<(), String> {
    if len as u64 > MAX_LIST_LEN {
        Err("list is too long".to_owned())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl ArithOp {
    fn symbol(self) -> &'static str {
        match self {
            ArithOp::Add => "+",
            ArithOp::Sub => "-",
            ArithOp::Mul => "*",
            ArithOp::Div => "/",
            ArithOp::IDiv => "//",
            ArithOp::Mod => "%",
            ArithOp::Pow => "**",
            ArithOp::BitAnd => "&",
            ArithOp::BitOr => "|",
            ArithOp::BitXor => "^",
            ArithOp::Shl => "<<",
            ArithOp::Shr => ">>",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOp {
    Lt,
    Le,
    Gt,
    Ge,
}

impl CompareOp {
    fn symbol(self) -> &'static str {
        match self {
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
        }
    }
}

/// The script-visible type name of a value (`type(v)`): the class name for instances.
pub fn type_name(heap: &Heap, v: Value) -> &str {
    match v {
        Value::Nil => "nil",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Obj(r) => match heap.get(r) {
            Object::String(_) => "string",
            Object::List(_) => "list",
            Object::Map(_) => "map",
            Object::Range(_) => "range",
            Object::Closure(_) | Object::Native(_) | Object::BoundMethod(_) => "func",
            Object::Module(_) | Object::BuiltinModule(_) => "module",
            Object::Class(_) => "class",
            Object::Instance(i) => heap.class(i.class).map_or("instance", |c| c.name.as_str()),
            Object::Host(h) => match heap.class(h.class) {
                Some(c) if c.kind == ClassKind::Module => "module",
                Some(c) => c.name.as_str(),
                None => "object",
            },
            // Internal objects; scripts never hold them as values.
            Object::Upvalue(_) => "upvalue",
            Object::Iterator(_) => "iterator",
        },
    }
}

fn overflow(a: i64, op: ArithOp, b: i64) -> String {
    format!(
        "integer overflow: {a} {} {b} does not fit in an int",
        op.symbol()
    )
}

/// Applies a binary arithmetic or bitwise operator.
pub fn arith(heap: &mut Heap, op: ArithOp, a: Value, b: Value) -> Result<Value, String> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => int_arith(op, x, y),
        (Value::Int(x), Value::Float(y)) if is_float_op(op) => Ok(float_arith(op, x as f64, y)),
        (Value::Float(x), Value::Int(y)) if is_float_op(op) => Ok(float_arith(op, x, y as f64)),
        (Value::Float(x), Value::Float(y)) if is_float_op(op) => Ok(float_arith(op, x, y)),
        _ => string_arith(heap, op, a, b),
    }
}

fn is_float_op(op: ArithOp) -> bool {
    !matches!(
        op,
        ArithOp::BitAnd | ArithOp::BitOr | ArithOp::BitXor | ArithOp::Shl | ArithOp::Shr
    )
}

fn int_arith(op: ArithOp, a: i64, b: i64) -> Result<Value, String> {
    let checked = |r: Option<i64>| r.map(Value::Int).ok_or_else(|| overflow(a, op, b));
    match op {
        ArithOp::Add => checked(a.checked_add(b)),
        ArithOp::Sub => checked(a.checked_sub(b)),
        ArithOp::Mul => checked(a.checked_mul(b)),
        // `/` always gives a float (§3.3); division by zero follows IEEE.
        ArithOp::Div => Ok(Value::Float(a as f64 / b as f64)),
        ArithOp::IDiv => {
            if b == 0 {
                return Err("integer division by zero".to_owned());
            }
            checked(floor_div(a, b))
        }
        ArithOp::Mod => {
            if b == 0 {
                return Err("integer modulo by zero".to_owned());
            }
            Ok(Value::Int(floor_mod(a, b)))
        }
        ArithOp::Pow => {
            if b < 0 {
                Ok(Value::Float((a as f64).powf(b as f64)))
            } else {
                checked(int_pow(a, b))
            }
        }
        ArithOp::BitAnd => Ok(Value::Int(a & b)),
        ArithOp::BitOr => Ok(Value::Int(a | b)),
        ArithOp::BitXor => Ok(Value::Int(a ^ b)),
        ArithOp::Shl => {
            if b < 0 {
                return Err(format!("negative shift count {b}"));
            }
            if a == 0 {
                return Ok(Value::Int(0));
            }
            if b >= 64 {
                return Err(overflow(a, op, b));
            }
            // Shifting must not drop any significant bit (§3: overflow is an error).
            let r = a << b;
            if r >> b == a {
                Ok(Value::Int(r))
            } else {
                Err(overflow(a, op, b))
            }
        }
        ArithOp::Shr => {
            if b < 0 {
                return Err(format!("negative shift count {b}"));
            }
            // Arithmetic shift; shifting by 64 or more leaves only the sign.
            Ok(Value::Int(a >> b.min(63)))
        }
    }
}

/// Floor division (rounds toward negative infinity). `None` on overflow (`MIN // -1`).
fn floor_div(a: i64, b: i64) -> Option<i64> {
    let q = a.checked_div(b)?;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        Some(q - 1)
    } else {
        Some(q)
    }
}

/// Floored modulo: the result has the sign of the divisor (Python style).
fn floor_mod(a: i64, b: i64) -> i64 {
    // `checked_rem` fails only for MIN % -1, whose mathematical result is 0.
    let r = a.checked_rem(b).unwrap_or(0);
    if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    }
}

fn int_pow(base: i64, exp: i64) -> Option<i64> {
    match base {
        0 => Some(if exp == 0 { 1 } else { 0 }),
        1 => Some(1),
        -1 => Some(if exp % 2 == 0 { 1 } else { -1 }),
        _ => base.checked_pow(u32::try_from(exp).ok()?),
    }
}

fn float_arith(op: ArithOp, a: f64, b: f64) -> Value {
    Value::Float(match op {
        ArithOp::Add => a + b,
        ArithOp::Sub => a - b,
        ArithOp::Mul => a * b,
        ArithOp::Div => a / b,
        ArithOp::IDiv => (a / b).floor(),
        ArithOp::Mod => {
            let r = a % b;
            if r != 0.0 && ((r < 0.0) != (b < 0.0)) {
                r + b
            } else {
                r
            }
        }
        ArithOp::Pow => a.powf(b),
        // Bitwise operators never reach here (see `is_float_op`).
        _ => f64::NAN,
    })
}

/// String `+` and `*`, and the error for everything else.
fn string_arith(heap: &mut Heap, op: ArithOp, a: Value, b: Value) -> Result<Value, String> {
    let built: Option<Result<String, String>> = match (op, heap.as_string(a), b) {
        (ArithOp::Add, Some(x), _) => heap.as_string(b).map(|y| {
            let len = x.as_str().len() + y.as_str().len();
            if len > MAX_STRING_BYTES {
                return Err("string is too long".to_owned());
            }
            let mut s = String::with_capacity(len);
            s.push_str(x.as_str());
            s.push_str(y.as_str());
            Ok(s)
        }),
        (ArithOp::Mul, Some(x), Value::Int(n)) => Some(if n < 0 {
            Err(format!("cannot repeat a string {n} times"))
        } else {
            match usize::try_from(n).ok().filter(|&n| {
                n.checked_mul(x.as_str().len())
                    .is_some_and(|t| t <= MAX_STRING_BYTES)
            }) {
                Some(n) => Ok(x.as_str().repeat(n)),
                None => Err("string is too long".to_owned()),
            }
        }),
        _ => None,
    };
    match built {
        Some(Ok(s)) => return Ok(Value::Obj(heap.alloc_string(s))),
        Some(Err(e)) => return Err(e),
        None => {}
    }
    if let (ArithOp::Add, Value::Obj(x), Value::Obj(y)) = (op, a, b) {
        if let (Some(xs), Some(ys)) = (heap.list(x), heap.list(y)) {
            check_list_len(xs.len() + ys.len())?;
            let mut items = Vec::with_capacity(xs.len() + ys.len());
            items.extend_from_slice(xs);
            items.extend_from_slice(ys);
            return Ok(Value::Obj(heap.alloc(Object::List(items))));
        }
    }
    let (ta, tb) = (type_name(heap, a), type_name(heap, b));
    let message = match op {
        ArithOp::Add => format!("cannot add {ta} and {tb}"),
        _ => format!("cannot apply '{}' to {ta} and {tb}", op.symbol()),
    };
    if op == ArithOp::Add && is_text_and_number(ta, tb) {
        return Err(with_text_number_note(message));
    }
    Err(with_call_note(message, heap, &[a, b]))
}

/// `"Score: " + 5` or `5 + " lives"`: a text and a number (or a bool), in either order.
fn is_text_and_number(ta: &str, tb: &str) -> bool {
    let is_number = |t: &str| matches!(t, "int" | "float" | "bool");
    (ta == "string" && is_number(tb)) || (is_number(ta) && tb == "string")
}

/// The hint lines of a text joined with a number: `+` never turns a number into text
/// (`docs/murkapl.md` §5.3). Hint lines ([`crate::vm::join_hints`]), never part of the
/// `Error` object's message.
#[cold]
#[inline(never)]
fn with_text_number_note(message: String) -> String {
    crate::vm::join_hints(
        message,
        &[
            "usage: f\"Score: {score}\" or \"Score: \" + str(score)".to_owned(),
            "example: print(f\"Lives: {lives}\")".to_owned(),
            "note: + joins two texts only: put a number into an f-string or turn it into a \
             text with str(...)"
                .to_owned(),
        ],
    )
}

/// An operator error with a function as an operand: the function was probably meant to
/// be called (`math.floor + 1`, `"a" + str`). The note is a hint line
/// ([`crate::vm::join_hints`]), never part of the `Error` object's message.
#[cold]
#[inline(never)]
fn with_call_note(message: String, heap: &Heap, values: &[Value]) -> String {
    if !values.iter().any(|&v| type_name(heap, v) == "func") {
        return message;
    }
    crate::vm::join_hints(
        message,
        &[
            "note: a function is used as a value here: did you forget the () to call it, \
           like random.float() or str(score)?"
                .to_owned(),
        ],
    )
}

/// Unary minus.
pub fn negate(heap: &Heap, v: Value) -> Result<Value, String> {
    match v {
        Value::Int(i) => i
            .checked_neg()
            .map(Value::Int)
            .ok_or_else(|| format!("integer overflow: -({i}) does not fit in an int")),
        Value::Float(f) => Ok(Value::Float(-f)),
        _ => Err(format!("cannot negate {}", type_name(heap, v))),
    }
}

/// Unary `~`.
pub fn bit_not(heap: &Heap, v: Value) -> Result<Value, String> {
    match v {
        Value::Int(i) => Ok(Value::Int(!i)),
        _ => Err(format!("cannot apply '~' to {}", type_name(heap, v))),
    }
}

/// Compares an int with a float exactly (no rounding of large ints). `None` for NaN.
pub(crate) fn cmp_int_float(i: i64, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    // 2^63 as a float; every finite float at or above it is larger than any i64.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if f >= LIMIT {
        return Some(Ordering::Less);
    }
    if f < -LIMIT {
        return Some(Ordering::Greater);
    }
    let floor = f.floor();
    // In range, so the conversion is exact.
    let fi = floor as i64;
    match i.cmp(&fi) {
        Ordering::Equal if f > floor => Some(Ordering::Less),
        other => Some(other),
    }
}

/// `==` (§3.2): by value for nil, bool, numbers and strings, by identity otherwise; values of
/// different types are never equal.
pub fn values_equal(heap: &Heap, a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Nil, Value::Nil) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(i), Value::Float(f)) | (Value::Float(f), Value::Int(i)) => {
            cmp_int_float(i, f) == Some(Ordering::Equal)
        }
        (Value::Obj(x), Value::Obj(y)) => {
            if x == y {
                return true;
            }
            match (heap.as_string(a), heap.as_string(b)) {
                (Some(s), Some(t)) => s.hash() == t.hash() && s.as_str() == t.as_str(),
                _ => false,
            }
        }
        _ => false,
    }
}

/// `value in container` (§6.1): an element of a list, a key of a map, a substring of a
/// string, a value of a range.
pub fn contains(heap: &Heap, value: Value, container: Value) -> Result<bool, String> {
    let Value::Obj(r) = container else {
        return Err(format!(
            "cannot use 'in' with {} (expected a list, map, string or range)",
            type_name(heap, container)
        ));
    };
    match heap.get(r) {
        Object::List(items) => Ok(items.iter().any(|&x| values_equal(heap, x, value))),
        Object::Map(m) => Ok(heap.lookup_key(value).is_some_and(|k| m.contains(k))),
        Object::String(s) => match heap.as_string(value) {
            Some(needle) => Ok(s.as_str().contains(needle.as_str())),
            None => Err(format!(
                "'in' with a string needs a string on the left, got {}",
                type_name(heap, value)
            )),
        },
        Object::Range(range) => Ok(match value {
            Value::Int(i) => range.contains(i),
            Value::Float(f) if f.trunc() == f && f.abs() < 9.2e18 => range.contains(f as i64),
            _ => false,
        }),
        _ => Err(format!(
            "cannot use 'in' with {} (expected a list, map, string or range)",
            type_name(heap, container)
        )),
    }
}

/// `<`, `<=`, `>`, `>=` on two numbers or two strings (by code point); anything else is an
/// error. Comparisons with NaN are false.
pub fn compare(heap: &Heap, op: CompareOp, a: Value, b: Value) -> Result<bool, String> {
    let ordering = match (a, b) {
        (Value::Int(x), Value::Int(y)) => Some(x.cmp(&y)),
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(&y),
        (Value::Int(i), Value::Float(f)) => cmp_int_float(i, f),
        (Value::Float(f), Value::Int(i)) => cmp_int_float(i, f).map(Ordering::reverse),
        _ => match (heap.as_string(a), heap.as_string(b)) {
            // UTF-8 byte order is code point order.
            (Some(s), Some(t)) => Some(s.as_str().cmp(t.as_str())),
            _ => {
                return Err(with_call_note(
                    format!(
                        "cannot compare {} and {} with '{}'",
                        type_name(heap, a),
                        type_name(heap, b),
                        op.symbol()
                    ),
                    heap,
                    &[a, b],
                ));
            }
        },
    };
    Ok(match ordering {
        None => false,
        Some(o) => match op {
            CompareOp::Lt => o == Ordering::Less,
            CompareOp::Le => o != Ordering::Greater,
            CompareOp::Gt => o == Ordering::Greater,
            CompareOp::Ge => o != Ordering::Less,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::GcConfig;

    fn heap() -> Heap {
        Heap::new(GcConfig::default())
    }

    fn int(op: ArithOp, a: i64, b: i64) -> Result<Value, String> {
        arith(&mut heap(), op, Value::Int(a), Value::Int(b))
    }

    fn as_int(r: Result<Value, String>) -> i64 {
        match r {
            Ok(Value::Int(i)) => i,
            other => panic!("not an int: {other:?}"),
        }
    }

    fn as_float(r: Result<Value, String>) -> f64 {
        match r {
            Ok(Value::Float(f)) => f,
            other => panic!("not a float: {other:?}"),
        }
    }

    #[test]
    fn integer_arithmetic_is_checked() {
        assert_eq!(as_int(int(ArithOp::Add, 2, 3)), 5);
        assert!(
            int(ArithOp::Add, i64::MAX, 1)
                .unwrap_err()
                .starts_with("integer overflow")
        );
        assert!(int(ArithOp::Sub, i64::MIN, 1).is_err());
        assert!(int(ArithOp::Mul, i64::MAX, 2).is_err());
        assert!(int(ArithOp::IDiv, i64::MIN, -1).is_err());
        assert_eq!(as_int(int(ArithOp::Mod, i64::MIN, -1)), 0);
        assert!(negate(&heap(), Value::Int(i64::MIN)).is_err());
    }

    #[test]
    fn floor_division_and_modulo() {
        assert_eq!(as_int(int(ArithOp::IDiv, 7, 2)), 3);
        assert_eq!(as_int(int(ArithOp::IDiv, -7, 2)), -4);
        assert_eq!(as_int(int(ArithOp::IDiv, 7, -2)), -4);
        assert_eq!(as_int(int(ArithOp::IDiv, -7, -2)), 3);
        assert_eq!(as_int(int(ArithOp::Mod, 7, 3)), 1);
        assert_eq!(as_int(int(ArithOp::Mod, -7, 3)), 2);
        assert_eq!(as_int(int(ArithOp::Mod, 7, -3)), -2);
        assert_eq!(as_int(int(ArithOp::Mod, -7, -3)), -1);
        assert_eq!(
            int(ArithOp::IDiv, 1, 0).unwrap_err(),
            "integer division by zero"
        );
        assert_eq!(
            int(ArithOp::Mod, 1, 0).unwrap_err(),
            "integer modulo by zero"
        );
        let mut h = heap();
        assert_eq!(
            as_float(arith(
                &mut h,
                ArithOp::Mod,
                Value::Float(-7.5),
                Value::Int(2)
            )),
            0.5
        );
        assert_eq!(
            as_float(arith(
                &mut h,
                ArithOp::IDiv,
                Value::Float(-7.0),
                Value::Float(2.0)
            )),
            -4.0
        );
    }

    #[test]
    fn division_and_power() {
        assert_eq!(as_float(int(ArithOp::Div, 7, 2)), 3.5);
        assert_eq!(as_float(int(ArithOp::Div, 1, 0)), f64::INFINITY);
        assert_eq!(as_int(int(ArithOp::Pow, 2, 10)), 1024);
        assert_eq!(as_int(int(ArithOp::Pow, -1, i64::MAX)), -1);
        assert_eq!(as_int(int(ArithOp::Pow, 0, 0)), 1);
        assert_eq!(as_float(int(ArithOp::Pow, 2, -1)), 0.5);
        assert!(int(ArithOp::Pow, 2, 63).is_err());
        assert!(int(ArithOp::Pow, 3, 1 << 40).is_err());
    }

    #[test]
    fn bitwise_and_shifts() {
        assert_eq!(as_int(int(ArithOp::BitAnd, 6, 3)), 2);
        assert_eq!(as_int(int(ArithOp::BitOr, 6, 3)), 7);
        assert_eq!(as_int(int(ArithOp::BitXor, 6, 3)), 5);
        assert_eq!(as_int(int(ArithOp::Shl, 1, 62)), 1 << 62);
        assert!(int(ArithOp::Shl, 1, 63).is_err());
        assert!(int(ArithOp::Shl, 1, -1).is_err());
        assert_eq!(as_int(int(ArithOp::Shr, -8, 1)), -4);
        assert_eq!(as_int(int(ArithOp::Shr, -8, 100)), -1);
        let mut h = heap();
        assert_eq!(
            arith(&mut h, ArithOp::BitAnd, Value::Float(1.0), Value::Int(1)).unwrap_err(),
            "cannot apply '&' to float and int"
        );
    }

    #[test]
    fn strings() {
        let mut h = heap();
        let a = Value::Obj(h.alloc_string("ab"));
        let b = Value::Obj(h.alloc_string("cd"));
        let ab_cd = arith(&mut h, ArithOp::Add, a, b).unwrap();
        assert_eq!(h.as_string(ab_cd).unwrap().as_str(), "abcd");
        let rep = arith(&mut h, ArithOp::Mul, a, Value::Int(3)).unwrap();
        assert_eq!(h.as_string(rep).unwrap().as_str(), "ababab");
        // The message, then hint lines (`vm::join_hints`) about str() and f-strings.
        let e = arith(&mut h, ArithOp::Add, a, Value::Int(1)).unwrap_err();
        let (message, hints) = crate::vm::split_hints(e);
        assert_eq!(message, "cannot add string and int");
        assert_eq!(hints.len(), 3);
        assert!(
            hints[0].starts_with("usage: f\"Score: {score}\""),
            "{hints:?}"
        );
        assert_eq!(
            arith(&mut h, ArithOp::Mul, Value::Int(3), a).unwrap_err(),
            "cannot apply '*' to int and string"
        );
        assert!(arith(&mut h, ArithOp::Mul, a, Value::Int(-1)).is_err());
        assert_eq!(
            arith(&mut h, ArithOp::Mul, a, Value::Int(i64::MAX)).unwrap_err(),
            "string is too long"
        );
    }

    #[test]
    fn equality_rules() {
        let mut h = heap();
        let s1 = Value::Obj(h.alloc_string("x"));
        let s2 = Value::Obj(h.alloc_string("x"));
        assert!(values_equal(&h, s1, s2));
        assert!(values_equal(&h, Value::Int(1), Value::Float(1.0)));
        assert!(!values_equal(&h, Value::Int(1), Value::Float(1.5)));
        assert!(!values_equal(&h, Value::Int(1), Value::Bool(true)));
        assert!(!values_equal(&h, Value::Nil, Value::Bool(false)));
        assert!(!values_equal(
            &h,
            Value::Float(f64::NAN),
            Value::Float(f64::NAN)
        ));
        // 2^53 + 1 is not representable as a float: no false equality from rounding.
        let big = (1i64 << 53) + 1;
        assert!(!values_equal(
            &h,
            Value::Int(big),
            Value::Float((1u64 << 53) as f64)
        ));
    }

    #[test]
    fn ordering_rules() {
        let mut h = heap();
        let lt = |h: &Heap, a, b| compare(h, CompareOp::Lt, a, b).unwrap();
        assert!(lt(&h, Value::Int(1), Value::Float(1.5)));
        assert!(!lt(&h, Value::Float(1.5), Value::Int(1)));
        assert!(lt(&h, Value::Int(i64::MAX), Value::Float(9.3e18)));
        assert!(lt(&h, Value::Float(-0.5), Value::Int(0)));
        assert!(!lt(&h, Value::Float(f64::NAN), Value::Int(0)));
        assert!(compare(&h, CompareOp::Ge, Value::Int(2), Value::Int(2)).unwrap());
        let a = Value::Obj(h.alloc_string("apple"));
        let b = Value::Obj(h.alloc_string("banana"));
        assert!(lt(&h, a, b));
        assert_eq!(
            compare(&h, CompareOp::Lt, a, Value::Int(1)).unwrap_err(),
            "cannot compare string and int with '<'"
        );
    }
}
