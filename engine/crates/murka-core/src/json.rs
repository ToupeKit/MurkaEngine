//! A tiny JSON writer for the editor's JNI functions (`docs/ARCHITECTURE.md` §13.2: "JSON is
//! produced by a small hand-written writer in murka-core", no serde). Only what the editor
//! reads is supported: objects, arrays, strings, integers and booleans.

use std::fmt::Write as _;

/// `text` as a JSON string literal (with quotes). Control characters and the characters
/// JSON requires are escaped; everything else (including non-ASCII text) stays as it is.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON array of strings.
pub fn string_array<S: AsRef<str>>(items: &[S]) -> String {
    let parts: Vec<String> = items.iter().map(|s| string(s.as_ref())).collect();
    format!("[{}]", parts.join(","))
}

/// Builds one JSON object field by field (`{"a":1,"b":"x"}`).
#[derive(Debug, Default)]
pub struct Object {
    fields: Vec<String>,
}

impl Object {
    pub fn new() -> Self {
        Object::default()
    }

    /// A field whose value is already JSON (a nested object or array).
    pub fn raw(mut self, key: &str, json: impl Into<String>) -> Self {
        self.fields.push(format!("{}:{}", string(key), json.into()));
        self
    }

    pub fn str(self, key: &str, value: &str) -> Self {
        let v = string(value);
        self.raw(key, v)
    }

    pub fn int(self, key: &str, value: i64) -> Self {
        self.raw(key, value.to_string())
    }

    pub fn bool(self, key: &str, value: bool) -> Self {
        self.raw(key, if value { "true" } else { "false" })
    }

    pub fn build(self) -> String {
        format!("{{{}}}", self.fields.join(","))
    }
}

/// A JSON array of values that are already JSON.
pub fn array(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string("a\"b\\c"), r#""a\"b\\c""#);
        assert_eq!(string("1\n2\t3\r"), r#""1\n2\t3\r""#);
        assert_eq!(string("\u{1}"), r#""\u0001""#);
        assert_eq!(string("кот 🐱"), "\"кот 🐱\"");
        assert_eq!(string("\u{2028}"), r#""\u2028""#);
    }

    #[test]
    fn objects_and_arrays() {
        let o = Object::new()
            .str("file", "main.murka")
            .int("line", 3)
            .bool("ok", false)
            .raw("hints", string_array(&["usage: x"]))
            .build();
        assert_eq!(
            o,
            r#"{"file":"main.murka","line":3,"ok":false,"hints":["usage: x"]}"#
        );
        assert_eq!(array(&[]), "[]");
        assert_eq!(array(&["1".into(), "{}".into()]), "[1,{}]");
        assert_eq!(Object::new().build(), "{}");
    }

    #[test]
    fn escapes_every_control_character_and_stays_parsable() {
        for c in 0u32..0x20 {
            let ch = char::from_u32(c).unwrap();
            let j = string(&ch.to_string());
            assert!(!j.chars().any(|x| (x as u32) < 0x20), "{c}: {j:?}");
            assert!(j.starts_with('"') && j.ends_with('"') && j.len() > 2);
        }
        assert_eq!(string("\u{7f}"), "\"\u{7f}\"");
        assert_eq!(string(""), "\"\"");
        assert_eq!(string("\u{0}"), r#""\u0000""#);
        assert_eq!(string("\u{1f}"), r#""\u001f""#);
        // Backslash before a quote must not merge into one escape.
        assert_eq!(string("\\\""), r#""\\\"""#);
        // Lone-quote-and-newline mix.
        assert_eq!(string("\"\n\""), r#""\"\n\"""#);
        assert_eq!(string("\u{10ffff}\u{ffff}"), "\"\u{10ffff}\u{ffff}\"");
    }

    #[test]
    fn object_keys_are_escaped_and_integers_are_extreme_safe() {
        let o = Object::new()
            .int("a\"b", i64::MIN)
            .int("c", i64::MAX)
            .build();
        assert_eq!(o, format!("{{\"a\\\"b\":{},\"c\":{}}}", i64::MIN, i64::MAX));
        assert_eq!(string_array::<&str>(&[]), "[]");
        assert_eq!(string_array(&["a\"", "b\n"]), r#"["a\"","b\n"]"#);
    }
}
