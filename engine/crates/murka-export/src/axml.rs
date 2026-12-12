//! Android binary XML (the compiled `AndroidManifest.xml`): reading and patching
//! (`docs/export.md` §7).
//!
//! Attributes of the `android:` namespace are found by their resource id (from the resource
//! map), never by their name string. Patches change attribute records in place (they have a
//! fixed size) and **append** new strings to the string pool, so the indices of the
//! resource-mapped strings never move. A file parsed and written without changes comes out
//! byte for byte the same.

use crate::{ErrorKind, ExportError};
use murka_i18n::t;

const RES_XML_TYPE: u16 = 0x0003;
const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_RESOURCE_MAP_TYPE: u16 = 0x0180;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const RES_XML_CDATA_TYPE: u16 = 0x0104;

const UTF8_FLAG: u32 = 1 << 8;
/// The most bytes all decoded strings of a pool may take together. Many offsets may point at
/// one long string, so a small hostile manifest (`murka apk-check` of an APK from anyone)
/// could otherwise decode to gigabytes. Real manifests hold a few kilobytes of text.
const MAX_DECODED_STRINGS: usize = 64 << 20;
const SORTED_FLAG: u32 = 1 << 0;
const NO_INDEX: u32 = 0xffff_ffff;

pub const TYPE_REFERENCE: u8 = 0x01;
pub const TYPE_STRING: u8 = 0x03;
pub const TYPE_INT_DEC: u8 = 0x10;
pub const TYPE_INT_HEX: u8 = 0x11;
pub const TYPE_INT_BOOLEAN: u8 = 0x12;

/// Resource ids of the `android:` attributes export reads or patches.
pub mod attr {
    pub const LABEL: u32 = 0x0101_0001;
    pub const NAME: u32 = 0x0101_0003;
    pub const DEBUGGABLE: u32 = 0x0101_000f;
    pub const SCREEN_ORIENTATION: u32 = 0x0101_001e;
    pub const MIN_SDK_VERSION: u32 = 0x0101_020c;
    pub const VERSION_CODE: u32 = 0x0101_021b;
    pub const VERSION_NAME: u32 = 0x0101_021c;
    pub const TEST_ONLY: u32 = 0x0101_0272;
}

/// `android:screenOrientation` values (`ActivityInfo.SCREEN_ORIENTATION_*`).
pub const SENSOR_LANDSCAPE: u32 = 6;
pub const SENSOR_PORTRAIT: u32 = 7;
/// `fullUser`: any of the four orientations, but the user's rotation lock is respected
/// (`display.orientation = "auto"`, answer 91a).
pub const FULL_USER: u32 = 13;

/// The manifest name of an `android:screenOrientation` value export writes, `None` for
/// values it never writes.
pub fn orientation_name(value: u32) -> Option<&'static str> {
    match value {
        SENSOR_LANDSCAPE => Some("sensorLandscape"),
        SENSOR_PORTRAIT => Some("sensorPortrait"),
        FULL_USER => Some("fullUser"),
        _ => None,
    }
}

/// The template's placeholder package.
pub const PLACEHOLDER_PACKAGE: &str = "com.kbs.murkaengine.player";
/// Fully qualified class names of the template's components: they may keep the placeholder
/// prefix (they name classes, not the app).
pub const KNOWN_CLASSES: [&str; 1] = ["com.kbs.murkaengine.player.core.PlayerActivity"];

// Offsets come from the file: checked additions, so one near `usize::MAX` (reachable on
// 32-bit Android) is "out of bounds", not an overflow panic.
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([
        *b.get(at)?,
        *b.get(at.checked_add(1)?)?,
    ]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn bad(what: &str) -> String {
    format!("not a valid binary XML file ({what})")
}

#[derive(Clone, Debug)]
struct StringPool {
    /// The chunk as read.
    raw: Vec<u8>,
    header_size: usize,
    flags: u32,
    style_count: usize,
    strings_start: usize,
    styles_start: usize,
    /// The original strings, then the appended ones.
    strings: Vec<String>,
    original: usize,
}

impl StringPool {
    fn utf8(&self) -> bool {
        self.flags & UTF8_FLAG != 0
    }

    fn parse(raw: &[u8]) -> Result<StringPool, String> {
        let header_size = u16_at(raw, 2).ok_or_else(|| bad("string pool"))? as usize;
        let count = u32_at(raw, 8).ok_or_else(|| bad("string pool"))? as usize;
        let style_count = u32_at(raw, 12).ok_or_else(|| bad("string pool"))? as usize;
        let flags = u32_at(raw, 16).ok_or_else(|| bad("string pool"))?;
        let strings_start = u32_at(raw, 20).ok_or_else(|| bad("string pool"))? as usize;
        let styles_start = u32_at(raw, 24).ok_or_else(|| bad("string pool"))? as usize;
        if header_size < 28
            || count > raw.len() / 4
            || style_count > raw.len() / 4
            || header_size + 4 * (count + style_count) > raw.len()
            || strings_start > raw.len()
            || (style_count > 0 && (styles_start < strings_start || styles_start > raw.len()))
        {
            return Err(bad("string pool header"));
        }
        let end = if style_count > 0 {
            styles_start
        } else {
            raw.len()
        };
        let data = &raw[strings_start..end];
        let utf8 = flags & UTF8_FLAG != 0;
        let mut strings = Vec::with_capacity(count);
        let mut decoded = 0usize;
        for i in 0..count {
            let offset = u32_at(raw, header_size + 4 * i).ok_or_else(|| bad("string offset"))?;
            let s = decode_string(data, offset as usize, utf8)
                .ok_or_else(|| bad(&format!("string {i}")))?;
            decoded = decoded.saturating_add(s.len());
            if decoded > MAX_DECODED_STRINGS {
                return Err(bad("string pool too large"));
            }
            strings.push(s);
        }
        Ok(StringPool {
            raw: raw.to_vec(),
            header_size,
            flags,
            style_count,
            strings_start,
            styles_start,
            original: count,
            strings,
        })
    }

    fn add(&mut self, text: &str) -> u32 {
        if let Some(i) = self.strings.iter().position(|s| s == text) {
            return i as u32;
        }
        self.strings.push(text.to_owned());
        (self.strings.len() - 1) as u32
    }

    fn to_bytes(&self, utf8: bool) -> Vec<u8> {
        if self.strings.len() == self.original && utf8 == self.utf8() {
            return self.raw.clone();
        }
        let raw = &self.raw;
        let (old_data, new_strings): (Vec<u8>, &[String]) = if utf8 == self.utf8() {
            let end = if self.style_count > 0 {
                self.styles_start
            } else {
                raw.len()
            };
            (
                raw[self.strings_start..end].to_vec(),
                &self.strings[self.original..],
            )
        } else {
            // Re-encoding every string (tests of both pool encodings).
            (Vec::new(), &self.strings[..])
        };
        let mut offsets: Vec<u32> = if utf8 == self.utf8() {
            (0..self.original)
                .map(|i| u32_at(raw, self.header_size + 4 * i).unwrap_or(0))
                .collect()
        } else {
            Vec::new()
        };
        let mut data = old_data;
        for s in new_strings {
            offsets.push(data.len() as u32);
            encode_string(&mut data, s, utf8);
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let count = self.strings.len();
        let style_offsets = &raw[self.header_size + 4 * self.original
            ..self.header_size + 4 * (self.original + self.style_count)];
        let styles = if self.style_count > 0 {
            &raw[self.styles_start..]
        } else {
            &[][..]
        };
        let strings_start = self.header_size + 4 * (count + self.style_count);
        let styles_start = if self.style_count > 0 {
            strings_start + data.len()
        } else {
            0
        };
        let size = strings_start + data.len() + styles.len();
        let mut flags = self.flags & !SORTED_FLAG;
        if utf8 {
            flags |= UTF8_FLAG;
        } else {
            flags &= !UTF8_FLAG;
        }
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
        out.extend_from_slice(&(self.header_size as u16).to_le_bytes());
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&(count as u32).to_le_bytes());
        out.extend_from_slice(&(self.style_count as u32).to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(strings_start as u32).to_le_bytes());
        out.extend_from_slice(&(styles_start as u32).to_le_bytes());
        // A longer header (never written by aapt2) keeps its extra bytes.
        out.extend_from_slice(&raw[28..self.header_size]);
        for o in offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        out.extend_from_slice(style_offsets);
        out.extend_from_slice(&data);
        out.extend_from_slice(styles);
        out
    }
}

fn decode_string(data: &[u8], at: usize, utf8: bool) -> Option<String> {
    if utf8 {
        let (_, at) = utf8_length(data, at)?;
        let (bytes, at) = utf8_length(data, at)?;
        let s = data.get(at..at.checked_add(bytes)?)?;
        Some(String::from_utf8_lossy(s).into_owned())
    } else {
        let mut len = u16_at(data, at)? as usize;
        let mut at = at.checked_add(2)?;
        if len & 0x8000 != 0 {
            len = ((len & 0x7fff) << 16) | u16_at(data, at)? as usize;
            at = at.checked_add(2)?;
        }
        // Checked: a 31-bit length times two overflows `usize` on 32-bit Android.
        let end = len.checked_mul(2).and_then(|n| at.checked_add(n))?;
        let bytes = data.get(at..end)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

fn utf8_length(data: &[u8], at: usize) -> Option<(usize, usize)> {
    let first = *data.get(at)? as usize;
    if first & 0x80 != 0 {
        let second = *data.get(at + 1)? as usize;
        Some((((first & 0x7f) << 8) | second, at + 2))
    } else {
        Some((first, at + 1))
    }
}

fn encode_string(out: &mut Vec<u8>, s: &str, utf8: bool) {
    let units = s.encode_utf16().count();
    if utf8 {
        for len in [units, s.len()] {
            // Callers keep strings far below 0x7fff bytes (labels, versions, packages).
            let len = len.min(0x7fff);
            if len > 0x7f {
                out.push(0x80 | (len >> 8) as u8);
                out.push(len as u8);
            } else {
                out.push(len as u8);
            }
        }
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    } else {
        if units > 0x7fff {
            out.extend_from_slice(&(0x8000 | (units >> 16) as u16).to_le_bytes());
            out.extend_from_slice(&(units as u16).to_le_bytes());
        } else {
            out.extend_from_slice(&(units as u16).to_le_bytes());
        }
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
}

/// An attribute record of a start element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attribute {
    /// Namespace string index, or `None`.
    pub ns: Option<u32>,
    pub name: u32,
    pub raw_value: Option<u32>,
    pub value_type: u8,
    pub data: u32,
    /// Where the record is in its chunk.
    offset: usize,
}

/// A start element.
#[derive(Clone, Debug)]
pub struct Element {
    chunk: usize,
    pub name: String,
    pub attributes: Vec<Attribute>,
}

/// A typed attribute value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    String(String),
    Int(i64),
    Bool(bool),
    Reference(u32),
    Other { value_type: u8, data: u32 },
}

/// A parsed binary XML document.
#[derive(Clone, Debug)]
pub struct Axml {
    header: Vec<u8>,
    pool: StringPool,
    /// Every chunk after the string pool, in order.
    chunks: Vec<Vec<u8>>,
    resource_ids: Vec<u32>,
    elements: Vec<Element>,
    /// Write the pool in this encoding (tests switch it).
    utf8: bool,
}

impl Axml {
    pub fn parse(bytes: &[u8]) -> Result<Axml, String> {
        if u16_at(bytes, 0) != Some(RES_XML_TYPE) {
            return Err(bad("not an XML chunk"));
        }
        let header_size = u16_at(bytes, 2).ok_or_else(|| bad("header"))? as usize;
        let size = u32_at(bytes, 4).ok_or_else(|| bad("header"))? as usize;
        if header_size < 8 || size > bytes.len() || header_size > size {
            return Err(bad("header sizes"));
        }
        let mut at = header_size;
        let mut pool = None;
        let mut chunks = Vec::new();
        let mut resource_ids = Vec::new();
        let mut elements = Vec::new();
        while at < size {
            let chunk_type = u16_at(bytes, at).ok_or_else(|| bad("chunk"))?;
            let chunk_header = u16_at(bytes, at + 2).ok_or_else(|| bad("chunk"))? as usize;
            let chunk_size = u32_at(bytes, at + 4).ok_or_else(|| bad("chunk"))? as usize;
            if chunk_size < 8
                || chunk_header < 8
                || chunk_header > chunk_size
                || at + chunk_size > size
            {
                return Err(bad("chunk size"));
            }
            let chunk = &bytes[at..at + chunk_size];
            match chunk_type {
                RES_STRING_POOL_TYPE if pool.is_none() => {
                    if !chunks.is_empty() {
                        return Err(bad("string pool after other chunks"));
                    }
                    pool = Some(StringPool::parse(chunk)?);
                }
                RES_STRING_POOL_TYPE => return Err(bad("two string pools")),
                RES_XML_RESOURCE_MAP_TYPE => {
                    resource_ids = chunk[chunk_header..]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect();
                    chunks.push(chunk.to_vec());
                }
                RES_XML_START_ELEMENT_TYPE => {
                    let pool = pool.as_ref().ok_or_else(|| bad("element before strings"))?;
                    elements.push(parse_element(chunk, chunks.len(), pool)?);
                    chunks.push(chunk.to_vec());
                }
                _ => chunks.push(chunk.to_vec()),
            }
            at += chunk_size;
        }
        let pool = pool.ok_or_else(|| bad("no string pool"))?;
        let utf8 = pool.utf8();
        Ok(Axml {
            header: bytes[..header_size].to_vec(),
            pool,
            chunks,
            resource_ids,
            elements,
            utf8,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let pool = self.pool.to_bytes(self.utf8);
        let size = self.header.len() + pool.len() + self.chunks.iter().map(Vec::len).sum::<usize>();
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&self.header);
        out[4..8].copy_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&pool);
        for c in &self.chunks {
            out.extend_from_slice(c);
        }
        out
    }

    /// Writes the string pool as UTF-8 (`true`) or UTF-16.
    pub fn set_utf8(&mut self, utf8: bool) {
        self.utf8 = utf8;
    }

    pub fn is_utf8(&self) -> bool {
        self.utf8
    }

    pub fn string(&self, index: u32) -> Option<&str> {
        self.pool.strings.get(index as usize).map(String::as_str)
    }

    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// The resource id of an attribute name, if it has one.
    pub fn resource_id(&self, a: &Attribute) -> Option<u32> {
        self.resource_ids
            .get(a.name as usize)
            .copied()
            .filter(|&id| id != 0)
    }

    /// Element `element`'s attribute with resource id `id`.
    pub fn android_attr(&self, element: usize, id: u32) -> Option<Attribute> {
        let el = self.elements.get(element)?;
        el.attributes
            .iter()
            .find(|a| self.resource_id(a) == Some(id))
            .copied()
    }

    /// Element `element`'s attribute without namespace named `name` (`package`).
    pub fn plain_attr(&self, element: usize, name: &str) -> Option<Attribute> {
        let el = self.elements.get(element)?;
        el.attributes
            .iter()
            .find(|a| a.ns.is_none() && self.string(a.name) == Some(name))
            .copied()
    }

    /// Indices of the elements named `name`.
    pub fn find(&self, name: &str) -> Vec<usize> {
        (0..self.elements.len())
            .filter(|&i| self.elements[i].name == name)
            .collect()
    }

    pub fn value(&self, a: &Attribute) -> Value {
        match a.value_type {
            TYPE_STRING => Value::String(self.string(a.data).unwrap_or_default().to_owned()),
            TYPE_INT_DEC | TYPE_INT_HEX => Value::Int(a.data as i32 as i64),
            TYPE_INT_BOOLEAN => Value::Bool(a.data != 0),
            TYPE_REFERENCE => Value::Reference(a.data),
            _ => match a.raw_value.and_then(|r| self.string(r)) {
                Some(s) => Value::String(s.to_owned()),
                None => Value::Other {
                    value_type: a.value_type,
                    data: a.data,
                },
            },
        }
    }

    fn write_attr(&mut self, element: usize, a: &Attribute, raw: u32, value_type: u8, data: u32) {
        let chunk = self.elements[element].chunk;
        let bytes = &mut self.chunks[chunk];
        let at = a.offset;
        bytes[at + 8..at + 12].copy_from_slice(&raw.to_le_bytes());
        bytes[at + 12..at + 14].copy_from_slice(&8u16.to_le_bytes());
        bytes[at + 14] = 0;
        bytes[at + 15] = value_type;
        bytes[at + 16..at + 20].copy_from_slice(&data.to_le_bytes());
        let el = &mut self.elements[element];
        if let Some(stored) = el.attributes.iter_mut().find(|x| x.offset == at) {
            stored.raw_value = (raw != NO_INDEX).then_some(raw);
            stored.value_type = value_type;
            stored.data = data;
        }
    }

    pub fn set_string(&mut self, element: usize, a: &Attribute, text: &str) {
        let index = self.pool.add(text);
        self.write_attr(element, a, index, TYPE_STRING, index);
    }

    pub fn set_int(&mut self, element: usize, a: &Attribute, value: u32) {
        self.write_attr(element, a, NO_INDEX, TYPE_INT_DEC, value);
    }

    /// Every string value in the document: attribute values and text.
    pub fn string_values(&self) -> Vec<String> {
        let mut out = Vec::new();
        for el in &self.elements {
            for a in &el.attributes {
                if let Value::String(s) = self.value(a) {
                    out.push(s);
                }
            }
        }
        for c in &self.chunks {
            if u16_at(c, 0) == Some(RES_XML_CDATA_TYPE)
                && let Some(s) = u32_at(c, 16).and_then(|i| self.string(i))
            {
                out.push(s.to_owned());
            }
        }
        out
    }
}

fn parse_element(chunk: &[u8], index: usize, pool: &StringPool) -> Result<Element, String> {
    let h = u16_at(chunk, 2).ok_or_else(|| bad("element"))? as usize;
    let name = u32_at(chunk, h + 4).ok_or_else(|| bad("element"))?;
    let attr_start = u16_at(chunk, h + 8).ok_or_else(|| bad("element"))? as usize;
    let attr_size = u16_at(chunk, h + 10).ok_or_else(|| bad("element"))? as usize;
    let attr_count = u16_at(chunk, h + 12).ok_or_else(|| bad("element"))? as usize;
    if attr_size < 20 || h + attr_start + attr_size * attr_count > chunk.len() {
        return Err(bad("attributes"));
    }
    let mut attributes = Vec::with_capacity(attr_count);
    for i in 0..attr_count {
        let at = h + attr_start + i * attr_size;
        let ns = u32_at(chunk, at).ok_or_else(|| bad("attribute"))?;
        let raw = u32_at(chunk, at + 8).ok_or_else(|| bad("attribute"))?;
        attributes.push(Attribute {
            ns: (ns != NO_INDEX).then_some(ns),
            name: u32_at(chunk, at + 4).ok_or_else(|| bad("attribute"))?,
            raw_value: (raw != NO_INDEX).then_some(raw),
            value_type: chunk[at + 15],
            data: u32_at(chunk, at + 16).ok_or_else(|| bad("attribute"))?,
            offset: at,
        });
    }
    Ok(Element {
        chunk: index,
        name: pool
            .strings
            .get(name as usize)
            .cloned()
            .ok_or_else(|| bad("element name"))?,
        attributes,
    })
}

// ---- the manifest ---------------------------------------------------------------------------

/// What a manifest says (for `murka apk-check` and the tests).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManifestInfo {
    pub package: Option<String>,
    pub version_code: Option<i64>,
    pub version_name: Option<String>,
    /// The label text, or `@0x7f...` for a resource reference.
    pub label: Option<String>,
    pub min_sdk: Option<i64>,
    /// `android:screenOrientation` of every activity that has one.
    pub orientations: Vec<i64>,
    pub debuggable: bool,
    pub test_only: bool,
}

fn first(axml: &Axml, element: &str) -> Option<usize> {
    axml.find(element).into_iter().next()
}

fn text_of(axml: &Axml, a: Option<Attribute>) -> Option<String> {
    match axml.value(&a?) {
        Value::String(s) => Some(s),
        Value::Reference(r) => Some(format!("@0x{r:08x}")),
        Value::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

fn int_of(axml: &Axml, a: Option<Attribute>) -> Option<i64> {
    match axml.value(&a?) {
        Value::Int(i) => Some(i),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn true_of(axml: &Axml, a: Option<Attribute>) -> bool {
    a.is_some_and(|a| matches!(axml.value(&a), Value::Bool(true)))
}

pub fn read_info(axml: &Axml) -> ManifestInfo {
    let manifest = first(axml, "manifest");
    let application = first(axml, "application");
    let uses_sdk = first(axml, "uses-sdk");
    let attr = |el: Option<usize>, id| el.and_then(|e| axml.android_attr(e, id));
    ManifestInfo {
        package: text_of(axml, manifest.and_then(|m| axml.plain_attr(m, "package"))),
        version_code: int_of(axml, attr(manifest, attr::VERSION_CODE)),
        version_name: text_of(axml, attr(manifest, attr::VERSION_NAME)),
        label: text_of(axml, attr(application, attr::LABEL)),
        min_sdk: int_of(axml, attr(uses_sdk, attr::MIN_SDK_VERSION)),
        orientations: axml
            .find("activity")
            .into_iter()
            .filter_map(|e| int_of(axml, axml.android_attr(e, attr::SCREEN_ORIENTATION)))
            .collect(),
        debuggable: true_of(axml, attr(application, attr::DEBUGGABLE)),
        test_only: true_of(axml, attr(application, attr::TEST_ONLY)),
    }
}

/// The values export writes into the template's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestPatch {
    pub package: String,
    pub version_code: u32,
    pub version_name: String,
    pub label: String,
    /// [`SENSOR_LANDSCAPE`], [`SENSOR_PORTRAIT`] or [`FULL_USER`] (auto).
    pub orientation: u32,
}

fn broken(what: String) -> ExportError {
    ExportError::new(
        ErrorKind::BrokenTemplate,
        t!(ExportTemplateUnusableShort, reason = what),
    )
    .hint(t!(ExportTemplateHint))
}

/// Patches a template manifest. Refuses debuggable or test-only templates, and checks
/// afterwards that no value is still derived from the placeholder package (two exported
/// games would conflict on install otherwise).
pub fn patch_manifest(bytes: &[u8], patch: &ManifestPatch) -> Result<Vec<u8>, ExportError> {
    let mut axml = Axml::parse(bytes).map_err(|e| broken(format!("AndroidManifest.xml is {e}")))?;
    let manifest = first(&axml, "manifest").ok_or_else(|| broken("no <manifest>".into()))?;
    let application =
        first(&axml, "application").ok_or_else(|| broken("no <application>".into()))?;
    let info = read_info(&axml);
    if info.debuggable {
        return Err(broken("it is debuggable (android:debuggable)".into()));
    }
    if info.test_only {
        return Err(broken("it is test-only (android:testOnly)".into()));
    }
    let need = |a: Option<Attribute>, what: &str| {
        a.ok_or_else(|| broken(format!("its manifest has no {what}")))
    };
    let package = need(axml.plain_attr(manifest, "package"), "package")?;
    let code = need(
        axml.android_attr(manifest, attr::VERSION_CODE),
        "android:versionCode",
    )?;
    let name = need(
        axml.android_attr(manifest, attr::VERSION_NAME),
        "android:versionName",
    )?;
    let label = need(axml.android_attr(application, attr::LABEL), "android:label")?;
    axml.set_string(manifest, &package, &patch.package);
    axml.set_int(manifest, &code, patch.version_code);
    axml.set_string(manifest, &name, &patch.version_name);
    axml.set_string(application, &label, &patch.label);
    let activities = axml.find("activity");
    let mut oriented = 0;
    for e in activities {
        if let Some(a) = axml.android_attr(e, attr::SCREEN_ORIENTATION) {
            axml.set_int(e, &a, patch.orientation);
            oriented += 1;
        }
    }
    if oriented == 0 {
        return Err(broken("no activity has android:screenOrientation".into()));
    }
    check_not_package_derived(&axml)?;
    Ok(axml.to_bytes())
}

/// No string value may equal the placeholder package or start with it, except the known
/// component class names.
pub fn check_not_package_derived(axml: &Axml) -> Result<(), ExportError> {
    match package_derived(axml.string_values()) {
        Some(value) => Err(broken(package_derived_text(&value))),
        None => Ok(()),
    }
}

/// The first value that equals the placeholder package or starts with it and is not a known
/// component class name (shared with the AAB's protobuf manifest).
pub(crate) fn package_derived(values: impl IntoIterator<Item = String>) -> Option<String> {
    let prefix = format!("{PLACEHOLDER_PACKAGE}.");
    values.into_iter().find(|value| {
        value == PLACEHOLDER_PACKAGE
            || (value.starts_with(&prefix) && !KNOWN_CLASSES.contains(&value.as_str()))
    })
}

pub(crate) fn package_derived_text(value: &str) -> String {
    format!(
        "its manifest has the value \"{value}\", made from the placeholder package; \
         two exported games would conflict on install"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string pool chunk: `count` offsets, all `offset`, then `data`.
    fn pool(utf8: bool, count: u32, offset: u32, data: &[u8]) -> Vec<u8> {
        let strings_start = 28 + 4 * count;
        let size = strings_start as usize + data.len();
        let mut raw = Vec::with_capacity(size);
        raw.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
        raw.extend_from_slice(&28u16.to_le_bytes());
        raw.extend_from_slice(&(size as u32).to_le_bytes());
        raw.extend_from_slice(&count.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&(if utf8 { UTF8_FLAG } else { 0 }).to_le_bytes());
        raw.extend_from_slice(&strings_start.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        for _ in 0..count {
            raw.extend_from_slice(&offset.to_le_bytes());
        }
        raw.extend_from_slice(data);
        raw
    }

    #[test]
    fn many_offsets_to_one_long_string_are_refused() {
        // One string of 0x7fff bytes, referenced 2100 times: 68 MB decoded from 40 KB.
        let mut data = vec![0xff, 0xff, 0xff, 0xff];
        data.extend(std::iter::repeat_n(b'a', 0x7fff));
        data.push(0);
        let e = StringPool::parse(&pool(true, 2100, 0, &data)).unwrap_err();
        assert!(e.contains("too large"), "{e}");
        // A few references are fine.
        let p = StringPool::parse(&pool(true, 3, 0, &data)).unwrap();
        assert_eq!(p.strings.len(), 3);
        assert_eq!(p.strings[2].len(), 0x7fff);
    }

    #[test]
    fn huge_lengths_and_offsets_are_errors_not_panics() {
        // UTF-16 length 0x7fffffff (two units), far beyond the data.
        let data = [0xff, 0xff, 0xff, 0xff, b'a', 0];
        assert!(StringPool::parse(&pool(false, 1, 0, &data)).is_err());
        // An offset near u32::MAX.
        assert!(StringPool::parse(&pool(false, 1, u32::MAX - 1, &data)).is_err());
        assert!(StringPool::parse(&pool(true, 1, u32::MAX, &data)).is_err());
        assert_eq!(u16_at(&[1, 2], usize::MAX), None);
        assert_eq!(u32_at(&[1, 2, 3, 4], usize::MAX - 2), None);
    }
}
