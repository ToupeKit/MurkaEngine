//! Script values (`docs/murkapl.md` §18).

/// A reference to a heap object: an index into the heap arena.
///
/// Debug builds also carry the slot's generation, so using a reference to a freed (and maybe
/// reused) slot panics immediately instead of silently reading another object (§19).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GcRef {
    pub(crate) index: u32,
    #[cfg(debug_assertions)]
    pub(crate) generation: u32,
}

impl GcRef {
    /// The arena slot index (stable for the lifetime of the object).
    pub fn index(self) -> u32 {
        self.index
    }
}

/// A MurkaPL value. Plain enum, `Copy`, 16 bytes on 64-bit and 32-bit targets.
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Obj(GcRef),
}

// The VM's memory layout and performance assumptions depend on this (§18).
const _: () = assert!(std::mem::size_of::<Value>() == 16);

impl Value {
    /// Lua-style truthiness: only `nil` and `false` are false (§3.1).
    pub fn is_truthy(self) -> bool {
        !matches!(self, Value::Nil | Value::Bool(false))
    }

    pub fn is_nil(self) -> bool {
        matches!(self, Value::Nil)
    }

    pub fn as_obj(self) -> Option<GcRef> {
        match self {
            Value::Obj(r) => Some(r),
            _ => None,
        }
    }
}

/// Formats a float the MurkaPL way: shortest round-trip representation that always shows a
/// decimal point or an exponent (`1.0`, `0.1`, `1e20`, `-0.0`), plus `inf`, `-inf`, `nan`.
pub fn format_float(f: f64) -> String {
    if f.is_nan() {
        "nan".to_owned()
    } else if f.is_infinite() {
        if f > 0.0 { "inf" } else { "-inf" }.to_owned()
    } else {
        // Rust's Debug output for f64 is the shortest round-trip form and keeps ".0" on
        // integral values, which is exactly the rule in §3.3.
        format!("{f:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_is_16_bytes() {
        assert_eq!(std::mem::size_of::<Value>(), 16);
    }

    #[test]
    fn truthiness_is_lua_style() {
        assert!(!Value::Nil.is_truthy());
        assert!(!Value::Bool(false).is_truthy());
        assert!(Value::Bool(true).is_truthy());
        assert!(Value::Int(0).is_truthy());
        assert!(Value::Float(0.0).is_truthy());
    }

    #[test]
    fn floats_always_look_like_floats() {
        assert_eq!(format_float(1.0), "1.0");
        assert_eq!(format_float(0.1), "0.1");
        assert_eq!(format_float(-0.0), "-0.0");
        assert_eq!(format_float(2.5e-8), "2.5e-8");
        assert_eq!(format_float(1e20), "1e20");
        assert_eq!(format_float(123456.75), "123456.75");
        assert_eq!(format_float(f64::INFINITY), "inf");
        assert_eq!(format_float(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_float(f64::NAN), "nan");
    }
}
