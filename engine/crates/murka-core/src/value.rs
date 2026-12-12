//! Data values of the shared value syntax (`docs/mscn.md` §4) and the engine color type.
//!
//! A [`DataValue`] is what a data file *says*; converting it to the type a property needs
//! (int → float, `"#ff0000"` → color, ...) is the class registry's job
//! ([`crate::classdb::PropType::convert`]).

use crate::vfs::ResPath;
use murka_i18n::t;

/// A value read from (or written to) a `.mscn`, `project.mproj` or save file.
#[derive(Clone, Debug, PartialEq)]
pub enum DataValue {
    Nil,
    Bool(bool),
    Int(i64),
    /// Always finite (the syntax has no `inf`/`nan`).
    Float(f64),
    Str(String),
    List(Vec<DataValue>),
    /// Identifier or string keys; insertion order is kept and keys are unique.
    Map(Vec<(String, DataValue)>),
    /// `res("path")`: a file in the project.
    Res(ResPath),
    /// `$name`: a local resource of the same `.mscn` file.
    LocalRes(String),
    /// `Name(args)`: a registered value constructor such as `RGB(255, 0, 0)`.
    Typed(TypedValue),
}

/// A value constructor call: positional arguments first, then named ones.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedValue {
    pub name: String,
    pub args: Vec<DataValue>,
    pub named: Vec<(String, DataValue)>,
}

/// The registered value constructors (`docs/mscn.md` §4). They are data, not code: the
/// parser only accepts these names, and the registry converts them per property type.
pub const VALUE_CONSTRUCTORS: &[&str] = &["RGB", "RGBA"];

impl DataValue {
    /// The value of `key` in a map.
    pub fn get(&self, key: &str) -> Option<&DataValue> {
        match self {
            DataValue::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// A number as `f64` (ints convert).
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            DataValue::Int(i) => Some(i as f64),
            DataValue::Float(f) => Some(f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            DataValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// A short type name for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            DataValue::Nil => "nil",
            DataValue::Bool(_) => "bool",
            DataValue::Int(_) => "int",
            DataValue::Float(_) => "float",
            DataValue::Str(_) => "string",
            DataValue::List(_) => "list",
            DataValue::Map(_) => "map",
            DataValue::Res(_) => "res(...)",
            DataValue::LocalRes(_) => "local resource",
            DataValue::Typed(_) => "typed value",
        }
    }
}

/// A color in the units of the engine API (`docs/engine-api.md` §4.3, §4.4): `r`, `g`, `b`
/// are 0–255 and `a` is 0–100 (percent). Channels may be fractional; constructors clamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    pub const WHITE: Color = Color::rgb(255.0, 255.0, 255.0);
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);

    /// An opaque color (no clamping; use [`Color::clamped`] for user input).
    pub const fn rgb(r: f64, g: f64, b: f64) -> Color {
        Color { r, g, b, a: 100.0 }
    }

    /// Clamps every channel into its range. In games out-of-range values are clamped, never
    /// errors (`engine-api.md` §4.3).
    pub fn clamped(self) -> Color {
        Color {
            r: clamp_finite(self.r, 0.0, 255.0),
            g: clamp_finite(self.g, 0.0, 255.0),
            b: clamp_finite(self.b, 0.0, 255.0),
            a: clamp_finite(self.a, 0.0, 100.0),
        }
    }

    /// Parses `"#rgb"`, `"#rrggbb"` or `"#rrggbbaa"` (the alpha byte 0–255 maps to 0–100).
    pub fn from_hex(text: &str) -> Option<Color> {
        let hex = text.strip_prefix('#')?;
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(f64::from);
        match hex.len() {
            3 => {
                let nibble = |i: usize| {
                    u8::from_str_radix(&hex[i..i + 1], 16)
                        .ok()
                        .map(|n| f64::from(n * 17))
                };
                Some(Color::rgb(nibble(0)?, nibble(1)?, nibble(2)?))
            }
            6 => Some(Color::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Color {
                a: byte(6)? * 100.0 / 255.0,
                ..Color::rgb(byte(0)?, byte(2)?, byte(4)?)
            }),
            _ => None,
        }
    }

    /// The canonical data form: `"#rrggbb"` for opaque colors with whole channels, otherwise
    /// `RGBA(r, g, b, a)`, so writing never loses precision.
    pub fn to_data(self) -> DataValue {
        let whole = |v: f64| v.fract() == 0.0;
        if self.a == 100.0 && whole(self.r) && whole(self.g) && whole(self.b) {
            // In range and whole after the check above, so the casts are exact.
            DataValue::Str(format!(
                "#{:02x}{:02x}{:02x}",
                self.r as u8, self.g as u8, self.b as u8
            ))
        } else {
            let num = |v: f64| {
                if whole(v) {
                    DataValue::Int(v as i64)
                } else {
                    DataValue::Float(v)
                }
            };
            DataValue::Typed(TypedValue {
                name: "RGBA".to_owned(),
                args: vec![num(self.r), num(self.g), num(self.b), num(self.a)],
                named: Vec::new(),
            })
        }
    }

    /// Reads a color from data: `"#hex"`, `[r, g, b]`, `[r, g, b, a]`, `RGB(r, g, b)` or
    /// `RGBA(r, g, b, a)`. Channels are clamped.
    pub fn from_data(value: &DataValue) -> Result<Color, String> {
        Color::from_data_unclamped(value).map(Color::clamped)
    }

    /// Like [`Color::from_data`], without clamping the channels.
    pub fn from_data_unclamped(value: &DataValue) -> Result<Color, String> {
        let channels = |values: &[DataValue], what: &str| -> Result<Color, String> {
            let mut out = [0.0f64; 4];
            out[3] = 100.0;
            if values.len() != 3 && values.len() != 4 {
                return Err(t!(CoreColorNeedsCount, what = what, found = values.len()));
            }
            for (slot, value) in out.iter_mut().zip(values) {
                *slot = value.as_f64().ok_or_else(|| {
                    t!(
                        CoreColorNeedsNumbers,
                        what = what,
                        found = value.type_name()
                    )
                })?;
            }
            Ok(Color {
                r: out[0],
                g: out[1],
                b: out[2],
                a: out[3],
            })
        };
        match value {
            DataValue::Str(text) => {
                Color::from_hex(text).ok_or_else(|| t!(CoreValueNotAColor, text = text))
            }
            DataValue::List(values) => channels(values, &t!(CoreColorListName)),
            DataValue::Typed(t) if t.named.is_empty() && t.name == "RGB" => {
                if t.args.len() != 3 {
                    return Err(t!(
                        CoreColorRgbCount,
                        name = "RGB",
                        expected = 3,
                        found = t.args.len()
                    ));
                }
                channels(&t.args, "RGB")
            }
            DataValue::Typed(t) if t.named.is_empty() && t.name == "RGBA" => {
                if t.args.len() != 4 {
                    return Err(t!(
                        CoreColorRgbCount,
                        name = "RGBA",
                        expected = 4,
                        found = t.args.len()
                    ));
                }
                channels(&t.args, "RGBA")
            }
            other => Err(t!(CoreColorExpected, found = other.type_name())),
        }
    }
}

/// Clamps `v` into `[min, max]`; NaN becomes `min`.
pub(crate) fn clamp_finite(v: f64, min: f64, max: f64) -> f64 {
    if v.is_nan() { min } else { v.clamp(min, max) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors() {
        assert_eq!(
            Color::from_hex("#ff8000"),
            Some(Color::rgb(255.0, 128.0, 0.0))
        );
        assert_eq!(Color::from_hex("#f80"), Some(Color::rgb(255.0, 136.0, 0.0)));
        let c = Color::from_hex("#ff000080").unwrap();
        assert!((c.a - 50.196).abs() < 0.01);
        assert_eq!(Color::from_hex("ff0000"), None);
        assert_eq!(Color::from_hex("#ff00"), None);
        assert_eq!(Color::from_hex("#gg0000"), None);
    }

    #[test]
    fn color_data_round_trip() {
        let red = Color::rgb(255.0, 0.0, 0.0);
        assert_eq!(red.to_data(), DataValue::Str("#ff0000".into()));
        assert_eq!(Color::from_data(&red.to_data()), Ok(red));
        let half = Color { a: 50.0, ..red };
        assert_eq!(Color::from_data(&half.to_data()), Ok(half));
        let odd = Color { r: 12.5, ..red };
        assert_eq!(Color::from_data(&odd.to_data()), Ok(odd));
    }

    #[test]
    fn color_forms_and_clamping() {
        let list = DataValue::List(vec![
            DataValue::Int(300),
            DataValue::Int(-5),
            DataValue::Int(0),
        ]);
        assert_eq!(Color::from_data(&list), Ok(Color::rgb(255.0, 0.0, 0.0)));
        let rgba = DataValue::Typed(TypedValue {
            name: "RGBA".into(),
            args: vec![
                DataValue::Int(0),
                DataValue::Int(255),
                DataValue::Int(0),
                DataValue::Int(150),
            ],
            named: vec![],
        });
        assert_eq!(Color::from_data(&rgba).unwrap().a, 100.0);
        assert!(Color::from_data(&DataValue::Int(1)).is_err());
        assert!(Color::from_data(&DataValue::List(vec![DataValue::Int(1)])).is_err());
        assert!(Color::from_data(&DataValue::Str("red".into())).is_err());
    }
}
