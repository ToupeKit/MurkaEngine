//! The protobuf XML of an Android App Bundle's manifest (aapt2 `--proto-format`,
//! `base/manifest/AndroidManifest.xml`, `docs/export.md` §16): a small protobuf wire-format
//! reader/writer and the manifest patch, the counterpart of [`crate::axml`] for APKs.
//!
//! Messages are kept as ordered lists of raw fields, so whatever is not touched is written
//! back byte for byte (aapt2 and protobuf-java write canonical encodings, so an unchanged
//! manifest round-trips to identical bytes). Only the fields the patch needs are named here,
//! from aapt2's `Resources.proto` (`XmlNode`, `XmlElement`, `XmlAttribute`, `Item`,
//! `Primitive`). Attributes of the `android:` namespace are found by their resource id, like
//! in the binary manifest.

use crate::axml::{self, ManifestInfo, ManifestPatch, attr};
use crate::{ErrorKind, ExportError};
use murka_i18n::t;

// XmlNode
const NODE_ELEMENT: u32 = 1;
const NODE_TEXT: u32 = 2;
// XmlElement
const ELEMENT_NAME: u32 = 3;
const ELEMENT_ATTRIBUTE: u32 = 4;
const ELEMENT_CHILD: u32 = 5;
// XmlAttribute
const ATTR_NAMESPACE: u32 = 1;
const ATTR_NAME: u32 = 2;
const ATTR_VALUE: u32 = 3;
const ATTR_RESOURCE_ID: u32 = 5;
const ATTR_ITEM: u32 = 6;
// Item
const ITEM_REF: u32 = 1;
const ITEM_STR: u32 = 2;
const ITEM_RAW_STR: u32 = 3;
const ITEM_PRIM: u32 = 7;
// String, RawString
const STRING_VALUE: u32 = 1;
// Reference
const REF_ID: u32 = 2;
// Primitive
const PRIM_INT_DECIMAL: u32 = 6;
const PRIM_INT_HEX: u32 = 7;
const PRIM_BOOLEAN: u32 = 8;

/// Deeper nesting is refused (a damaged file must not overflow the stack).
const MAX_DEPTH: usize = 64;

/// The value of one field on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wire {
    Varint(u64),
    Fixed64([u8; 8]),
    Bytes(Vec<u8>),
    Fixed32([u8; 4]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub number: u32,
    pub value: Wire,
}

/// A protobuf message as its fields in file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub fields: Vec<Field>,
}

fn read_varint(data: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *data.get(*at).ok_or("a number is cut short")?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("a number is too long".into())
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

impl Message {
    pub fn parse(data: &[u8]) -> Result<Message, String> {
        let mut fields = Vec::new();
        let mut at = 0usize;
        while at < data.len() {
            let key = read_varint(data, &mut at)?;
            let number = u32::try_from(key >> 3)
                .ok()
                .filter(|&n| n != 0)
                .ok_or("a field number is out of range")?;
            let value = match key & 7 {
                0 => Wire::Varint(read_varint(data, &mut at)?),
                1 => {
                    let bytes = data.get(at..at + 8).ok_or("a field is cut short")?;
                    at += 8;
                    Wire::Fixed64(bytes.try_into().map_err(|_| "a field is cut short")?)
                }
                2 => {
                    let len = usize::try_from(read_varint(data, &mut at)?)
                        .map_err(|_| "a field is too long")?;
                    let end = at.checked_add(len).ok_or("a field is too long")?;
                    let bytes = data.get(at..end).ok_or("a field is cut short")?;
                    at = end;
                    Wire::Bytes(bytes.to_vec())
                }
                5 => {
                    let bytes = data.get(at..at + 4).ok_or("a field is cut short")?;
                    at += 4;
                    Wire::Fixed32(bytes.try_into().map_err(|_| "a field is cut short")?)
                }
                other => return Err(format!("unsupported wire type {other}")),
            };
            fields.push(Field { number, value });
        }
        Ok(Message { fields })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for f in &self.fields {
            let wire = match f.value {
                Wire::Varint(_) => 0,
                Wire::Fixed64(_) => 1,
                Wire::Bytes(_) => 2,
                Wire::Fixed32(_) => 5,
            };
            write_varint(&mut out, (u64::from(f.number) << 3) | wire);
            match &f.value {
                Wire::Varint(v) => write_varint(&mut out, *v),
                Wire::Fixed64(b) => out.extend_from_slice(b),
                Wire::Bytes(b) => {
                    write_varint(&mut out, b.len() as u64);
                    out.extend_from_slice(b);
                }
                Wire::Fixed32(b) => out.extend_from_slice(b),
            }
        }
        out
    }

    /// A singular field: its last occurrence (the protobuf rule).
    fn last(&self, number: u32) -> Option<&Wire> {
        self.fields
            .iter()
            .rev()
            .find(|f| f.number == number)
            .map(|f| &f.value)
    }

    pub fn bytes(&self, number: u32) -> Option<&[u8]> {
        match self.last(number)? {
            Wire::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn string(&self, number: u32) -> Option<String> {
        self.bytes(number)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn varint(&self, number: u32) -> Option<u64> {
        match self.last(number)? {
            Wire::Varint(v) => Some(*v),
            _ => None,
        }
    }

    pub fn message(&self, number: u32) -> Option<Result<Message, String>> {
        self.bytes(number).map(Message::parse)
    }

    pub fn has(&self, number: u32) -> bool {
        self.fields.iter().any(|f| f.number == number)
    }

    /// Sets a singular field: replaces its first occurrence and drops the others, or inserts
    /// it before the first field with a higher number (canonical order).
    pub fn set(&mut self, number: u32, value: Wire) {
        if let Some(i) = self.fields.iter().position(|f| f.number == number) {
            self.fields[i].value = value;
            let mut seen = false;
            self.fields.retain(|f| {
                if f.number != number {
                    return true;
                }
                let keep = !seen;
                seen = true;
                keep
            });
        } else {
            let at = self
                .fields
                .iter()
                .position(|f| f.number > number)
                .unwrap_or(self.fields.len());
            self.fields.insert(at, Field { number, value });
        }
    }

    pub fn set_string(&mut self, number: u32, text: &str) {
        self.set(number, Wire::Bytes(text.as_bytes().to_vec()));
    }

    pub fn set_message(&mut self, number: u32, m: &Message) {
        self.set(number, Wire::Bytes(m.to_bytes()));
    }
}

/// Calls `f(element name, attribute)` for every attribute of every element under `node` (an
/// `XmlNode`) and `text(t)` for every text node, and returns the node written back with the
/// attributes as `f` left them.
fn walk(
    node: &[u8],
    depth: usize,
    f: &mut dyn FnMut(&str, &mut Message) -> Result<(), String>,
    text: &mut dyn FnMut(String),
) -> Result<Vec<u8>, String> {
    if depth > MAX_DEPTH {
        return Err("the XML is nested too deeply".into());
    }
    let mut n = Message::parse(node)?;
    if let Some(t) = n.string(NODE_TEXT) {
        text(t);
    }
    let Some(element) = n.message(NODE_ELEMENT) else {
        return Ok(n.to_bytes());
    };
    let mut element = element?;
    let name = element.string(ELEMENT_NAME).unwrap_or_default();
    for field in &mut element.fields {
        let Wire::Bytes(bytes) = &mut field.value else {
            continue;
        };
        match field.number {
            ELEMENT_ATTRIBUTE => {
                let mut a = Message::parse(bytes)?;
                f(&name, &mut a)?;
                *bytes = a.to_bytes();
            }
            ELEMENT_CHILD => *bytes = walk(bytes, depth + 1, f, text)?,
            _ => {}
        }
    }
    n.set_message(NODE_ELEMENT, &element);
    Ok(n.to_bytes())
}

/// Is `a` the `android:` attribute with resource id `id`?
fn is_android(a: &Message, id: u32) -> bool {
    a.varint(ATTR_RESOURCE_ID) == Some(u64::from(id))
}

/// A plain attribute (no namespace) called `name`.
fn is_plain(a: &Message, name: &str) -> bool {
    a.string(ATTR_NAMESPACE).unwrap_or_default().is_empty()
        && a.string(ATTR_NAME).as_deref() == Some(name)
}

fn item(a: &Message) -> Option<Message> {
    a.message(ATTR_ITEM).and_then(Result::ok)
}

fn primitive(a: &Message) -> Option<Message> {
    item(a)?.message(ITEM_PRIM).and_then(Result::ok)
}

fn int_of(a: &Message) -> Option<i64> {
    if let Some(p) = primitive(a) {
        if let Some(v) = p.varint(PRIM_INT_DECIMAL) {
            // int32 on the wire: negative numbers are sign-extended to 64 bits.
            return Some(i64::from(v as u32 as i32));
        }
        if let Some(v) = p.varint(PRIM_INT_HEX) {
            return Some(i64::from(v as u32));
        }
    }
    a.string(ATTR_VALUE)?.trim().parse().ok()
}

fn true_of(a: &Message) -> bool {
    match primitive(a) {
        Some(p) if p.has(PRIM_BOOLEAN) => p.varint(PRIM_BOOLEAN) == Some(1),
        _ => a.string(ATTR_VALUE).as_deref() == Some("true"),
    }
}

/// The text of an attribute, `@0x7f...` for a resource reference (like [`axml::read_info`]).
fn text_of(a: &Message) -> Option<String> {
    if let Some(r) = item(a)
        .and_then(|i| i.message(ITEM_REF))
        .and_then(Result::ok)
    {
        return Some(format!("@0x{:08x}", r.varint(REF_ID).unwrap_or(0)));
    }
    a.string(ATTR_VALUE)
}

/// What a protobuf manifest says (`murka aab-check`, tests).
pub fn read_info(bytes: &[u8]) -> Result<ManifestInfo, String> {
    let mut info = ManifestInfo::default();
    walk(
        bytes,
        0,
        &mut |element, a| {
            match element {
                "manifest" if is_plain(a, "package") => info.package = a.string(ATTR_VALUE),
                "manifest" if is_android(a, attr::VERSION_CODE) => info.version_code = int_of(a),
                "manifest" if is_android(a, attr::VERSION_NAME) => info.version_name = text_of(a),
                "application" if is_android(a, attr::LABEL) => info.label = text_of(a),
                "application" if is_android(a, attr::DEBUGGABLE) => info.debuggable = true_of(a),
                "application" if is_android(a, attr::TEST_ONLY) => info.test_only = true_of(a),
                "uses-sdk" if is_android(a, attr::MIN_SDK_VERSION) => info.min_sdk = int_of(a),
                "activity" if is_android(a, attr::SCREEN_ORIENTATION) => {
                    if let Some(o) = int_of(a) {
                        info.orientations.push(o);
                    }
                }
                _ => {}
            }
            Ok(())
        },
        &mut |_| {},
    )?;
    Ok(info)
}

/// Every attribute value and text of the manifest (the package-derived guard).
pub fn string_values(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut values = Vec::new();
    let mut texts = Vec::new();
    walk(
        bytes,
        0,
        &mut |_, a| {
            if let Some(v) = a.string(ATTR_VALUE) {
                values.push(v);
            }
            if let Some(i) = item(a) {
                for n in [ITEM_STR, ITEM_RAW_STR] {
                    if let Some(Ok(s)) = i.message(n)
                        && let Some(v) = s.string(STRING_VALUE)
                    {
                        values.push(v);
                    }
                }
            }
            Ok(())
        },
        &mut |t| texts.push(t),
    )?;
    values.extend(texts);
    Ok(values)
}

/// Sets a text attribute (and its compiled string, if aapt2 wrote one).
fn set_text(a: &mut Message, text: &str) -> Result<(), String> {
    a.set_string(ATTR_VALUE, text);
    if let Some(mut i) = item(a) {
        let which = [ITEM_STR, ITEM_RAW_STR]
            .into_iter()
            .find(|&n| i.has(n))
            .ok_or("a text attribute has a compiled value that is not a text")?;
        let mut s = Message::default();
        s.set_string(STRING_VALUE, text);
        i.set_message(which, &s);
        a.set_message(ATTR_ITEM, &i);
    }
    Ok(())
}

/// Sets a number attribute: `shown` as its text and `value` as its compiled int.
fn set_int(a: &mut Message, shown: &str, value: u32) {
    a.set_string(ATTR_VALUE, shown);
    let mut i = item(a).unwrap_or_default();
    let mut p = Message::default();
    p.set(PRIM_INT_DECIMAL, Wire::Varint(u64::from(value)));
    // The value is one of a oneof: the old kind (reference, string, ...) must go.
    i.fields.retain(|f| f.number > ITEM_PRIM);
    i.set_message(ITEM_PRIM, &p);
    a.set_message(ATTR_ITEM, &i);
}

fn broken(what: impl std::fmt::Display) -> ExportError {
    ExportError::new(
        ErrorKind::BrokenTemplate,
        t!(ExportAabKitUnusableShort, reason = what.to_string()),
    )
    .hint(t!(ExportAabKitHint))
}

/// Patches the kit's protobuf manifest like [`axml::patch_manifest`] patches the binary one:
/// refuses debuggable or test-only kits and checks afterwards that no value is still made
/// from the placeholder package.
pub fn patch_manifest(bytes: &[u8], patch: &ManifestPatch) -> Result<Vec<u8>, ExportError> {
    let info = read_info(bytes).map_err(|e| broken(format!("its manifest is damaged ({e})")))?;
    if info.debuggable {
        return Err(broken("it is debuggable (android:debuggable)"));
    }
    if info.test_only {
        return Err(broken("it is test-only (android:testOnly)"));
    }
    let orientation_name = axml::orientation_name(patch.orientation).ok_or_else(|| {
        ExportError::new(
            ErrorKind::BadProject,
            t!(ExportAabBadOrientation, value = patch.orientation),
        )
    })?;
    let version_code = patch.version_code.to_string();
    let (mut package, mut code, mut name, mut label, mut oriented) = (0, 0, 0, 0, 0);
    let patched = walk(
        bytes,
        0,
        &mut |element, a| {
            match element {
                "manifest" if is_plain(a, "package") => {
                    set_text(a, &patch.package)?;
                    package += 1;
                }
                "manifest" if is_android(a, attr::VERSION_CODE) => {
                    set_int(a, &version_code, patch.version_code);
                    code += 1;
                }
                "manifest" if is_android(a, attr::VERSION_NAME) => {
                    set_text(a, &patch.version_name)?;
                    name += 1;
                }
                "application" if is_android(a, attr::LABEL) => {
                    set_text(a, &patch.label)?;
                    label += 1;
                }
                "activity" if is_android(a, attr::SCREEN_ORIENTATION) => {
                    set_int(a, orientation_name, patch.orientation);
                    oriented += 1;
                }
                _ => {}
            }
            Ok(())
        },
        &mut |_| {},
    )
    .map_err(|e| broken(format!("its manifest cannot be patched ({e})")))?;
    for (count, what) in [
        (package, "package"),
        (code, "android:versionCode"),
        (name, "android:versionName"),
        (label, "android:label"),
    ] {
        if count == 0 {
            return Err(broken(format!("its manifest has no {what}")));
        }
    }
    if oriented == 0 {
        return Err(broken("no activity has android:screenOrientation"));
    }
    let values = string_values(&patched).map_err(broken)?;
    if let Some(value) = axml::package_derived(values) {
        return Err(broken(axml::package_derived_text(&value)));
    }
    Ok(patched)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr_msg(
        ns: &str,
        name: &str,
        value: &str,
        id: Option<u32>,
        item: Option<Message>,
    ) -> Message {
        let mut a = Message::default();
        if !ns.is_empty() {
            a.set_string(ATTR_NAMESPACE, ns);
        }
        a.set_string(ATTR_NAME, name);
        a.set_string(ATTR_VALUE, value);
        if let Some(id) = id {
            a.set(ATTR_RESOURCE_ID, Wire::Varint(u64::from(id)));
        }
        if let Some(i) = item {
            a.set_message(ATTR_ITEM, &i);
        }
        a
    }

    fn prim_int(v: u32) -> Message {
        let mut p = Message::default();
        p.set(PRIM_INT_DECIMAL, Wire::Varint(u64::from(v)));
        let mut i = Message::default();
        i.set_message(ITEM_PRIM, &p);
        i
    }

    fn element(name: &str, attrs: &[Message], children: &[Vec<u8>]) -> Vec<u8> {
        let mut e = Message::default();
        e.set_string(ELEMENT_NAME, name);
        for a in attrs {
            e.fields.push(Field {
                number: ELEMENT_ATTRIBUTE,
                value: Wire::Bytes(a.to_bytes()),
            });
        }
        for c in children {
            e.fields.push(Field {
                number: ELEMENT_CHILD,
                value: Wire::Bytes(c.clone()),
            });
        }
        let mut n = Message::default();
        n.set_message(NODE_ELEMENT, &e);
        n.to_bytes()
    }

    const NS: &str = "http://schemas.android.com/apk/res/android";

    fn manifest(extra_app: &[Message]) -> Vec<u8> {
        let activity = element(
            "activity",
            &[
                attr_msg(
                    NS,
                    "name",
                    "com.kbs.murkaengine.player.core.PlayerActivity",
                    Some(0x0101_0003),
                    None,
                ),
                attr_msg(
                    NS,
                    "screenOrientation",
                    "sensorPortrait",
                    Some(attr::SCREEN_ORIENTATION),
                    Some(prim_int(7)),
                ),
            ],
            &[],
        );
        let mut app_attrs = vec![attr_msg(NS, "label", "MurkaGame", Some(attr::LABEL), None)];
        app_attrs.extend_from_slice(extra_app);
        let application = element("application", &app_attrs, &[activity]);
        let mut text = Message::default();
        text.set_string(NODE_TEXT, "\n  ");
        element(
            "manifest",
            &[
                attr_msg("", "package", "com.kbs.murkaengine.player", None, None),
                attr_msg(
                    NS,
                    "versionCode",
                    "1",
                    Some(attr::VERSION_CODE),
                    Some(prim_int(1)),
                ),
                attr_msg(NS, "versionName", "0.1.0", Some(attr::VERSION_NAME), None),
            ],
            &[text.to_bytes(), application],
        )
    }

    fn patch() -> ManifestPatch {
        ManifestPatch {
            package: "com.cat.runner".into(),
            version_code: 2_000_000_000,
            version_name: "1.2.3".into(),
            label: "Котик и рыбки".into(),
            orientation: axml::SENSOR_LANDSCAPE,
        }
    }

    #[test]
    fn varints_and_messages_round_trip() {
        for v in [0u64, 1, 127, 128, 300, u32::MAX as u64, u64::MAX] {
            let mut out = Vec::new();
            write_varint(&mut out, v);
            let mut at = 0;
            assert_eq!(read_varint(&out, &mut at).unwrap(), v);
            assert_eq!(at, out.len());
        }
        let m = manifest(&[]);
        assert_eq!(Message::parse(&m).unwrap().to_bytes(), m);
        assert!(Message::parse(&[0x0a, 5, 1]).is_err());
        assert!(Message::parse(&[0x0b]).is_err(), "groups are refused");
        assert!(Message::parse(&[0x80; 11]).is_err());
    }

    #[test]
    fn set_keeps_canonical_order() {
        let mut m = Message::default();
        m.set(5, Wire::Varint(5));
        m.set(1, Wire::Varint(1));
        m.set(3, Wire::Varint(3));
        m.set(3, Wire::Varint(4));
        let numbers: Vec<u32> = m.fields.iter().map(|f| f.number).collect();
        assert_eq!(numbers, [1, 3, 5]);
        assert_eq!(m.varint(3), Some(4));
    }

    #[test]
    fn unchanged_walk_is_identical() {
        let m = manifest(&[]);
        let same = walk(&m, 0, &mut |_, _| Ok(()), &mut |_| {}).unwrap();
        assert_eq!(same, m);
    }

    #[test]
    fn patches_and_reads_back() {
        let before = read_info(&manifest(&[])).unwrap();
        assert_eq!(
            before.package.as_deref(),
            Some("com.kbs.murkaengine.player")
        );
        assert_eq!(before.version_code, Some(1));
        assert_eq!(before.orientations, [7]);
        let patched = patch_manifest(&manifest(&[]), &patch()).unwrap();
        let info = read_info(&patched).unwrap();
        assert_eq!(info.package.as_deref(), Some("com.cat.runner"));
        assert_eq!(info.version_code, Some(2_000_000_000));
        assert_eq!(info.version_name.as_deref(), Some("1.2.3"));
        assert_eq!(info.label.as_deref(), Some("Котик и рыбки"));
        assert_eq!(info.orientations, [6]);
        assert!(
            string_values(&patched)
                .unwrap()
                .contains(&"sensorLandscape".to_owned())
        );
        // Patching again gives the same bytes (nothing grows).
        assert_eq!(patch_manifest(&patched, &patch()).unwrap(), patched);
    }

    #[test]
    fn refuses_debuggable_and_package_derived_values() {
        let mut t = Message::default();
        let mut p = Message::default();
        p.set(PRIM_BOOLEAN, Wire::Varint(1));
        t.set_message(ITEM_PRIM, &p);
        let debuggable = attr_msg(NS, "debuggable", "true", Some(attr::DEBUGGABLE), Some(t));
        let e = patch_manifest(&manifest(&[debuggable]), &patch()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::BrokenTemplate);
        assert!(e.message.contains("debuggable"), "{e}");
        let authority = attr_msg(
            NS,
            "authorities",
            "com.kbs.murkaengine.player.files",
            Some(0x0101_018f),
            None,
        );
        let e = patch_manifest(&manifest(&[authority]), &patch()).unwrap_err();
        assert!(
            e.message.contains("com.kbs.murkaengine.player.files"),
            "{e}"
        );
    }

    #[test]
    fn missing_attributes_are_reported() {
        let bare = element("manifest", &[], &[]);
        let e = patch_manifest(&bare, &patch()).unwrap_err();
        assert!(e.message.contains("package"), "{e}");
        assert!(e.to_string().contains("aabKit"), "{e}");
    }
}
