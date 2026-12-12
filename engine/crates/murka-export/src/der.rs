//! A small DER reader and writer for the ASN.1 structures of PKCS#12, JKS and X.509.
//!
//! Only definite lengths are accepted (DER, what OpenSSL, the JDK and Android write). Keys are
//! converted with the `rsa` crate's PKCS#8/SPKI codecs (built on the `der` crate); this module
//! covers the container structures around them, which those crates do not model.

use std::fmt;

pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const UTF8_STRING: u8 = 0x0c;
pub const PRINTABLE_STRING: u8 = 0x13;
pub const T61_STRING: u8 = 0x14;
pub const IA5_STRING: u8 = 0x16;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;
pub const BMP_STRING: u8 = 0x1e;
/// `[0]` constructed (EXPLICIT tagging).
pub const CONTEXT_0: u8 = 0xa0;
/// `[0]` primitive (IMPLICIT OCTET STRING).
pub const CONTEXT_0_PRIMITIVE: u8 = 0x80;
pub const CONTEXT_3: u8 = 0xa3;

/// A malformed or unexpected structure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerError(pub String);

impl fmt::Display for DerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Result<T> = std::result::Result<T, DerError>;

fn err<T>(what: impl Into<String>) -> Result<T> {
    Err(DerError(what.into()))
}

/// One tag-length-value element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tlv<'a> {
    pub tag: u8,
    /// The value bytes.
    pub body: &'a [u8],
    /// The whole encoding (tag, length and value).
    pub raw: &'a [u8],
}

impl<'a> Tlv<'a> {
    /// A reader over the children of a constructed element.
    pub fn reader(&self) -> Reader<'a> {
        Reader::new(self.body)
    }

    pub fn expect(self, tag: u8, what: &str) -> Result<Tlv<'a>> {
        if self.tag == tag {
            Ok(self)
        } else {
            err(format!(
                "{what}: expected tag 0x{tag:02x}, found 0x{:02x}",
                self.tag
            ))
        }
    }
}

/// Reads consecutive elements from a byte slice.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data }
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn peek_tag(&self) -> Option<u8> {
        self.data.first().copied()
    }

    // Not `Iterator::next`: a malformed TLV is an error, not the end.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Tlv<'a>> {
        let data = self.data;
        let (&tag, rest) = data
            .split_first()
            .ok_or_else(|| DerError("unexpected end of data".into()))?;
        if tag & 0x1f == 0x1f {
            return err("multi-byte tags are not supported");
        }
        let (&first, rest) = rest
            .split_first()
            .ok_or_else(|| DerError("missing length".into()))?;
        let (len, rest) = if first < 0x80 {
            (first as usize, rest)
        } else if first == 0x80 {
            return err("indefinite lengths are not DER");
        } else {
            let n = (first & 0x7f) as usize;
            if n > 4 || rest.len() < n {
                return err("bad length");
            }
            let mut len = 0usize;
            for &b in &rest[..n] {
                len = len
                    .checked_mul(256)
                    .and_then(|l| l.checked_add(b as usize))
                    .ok_or_else(|| DerError("length too large".into()))?;
            }
            (len, &rest[n..])
        };
        if rest.len() < len {
            return err("element longer than its data");
        }
        let header = data.len() - rest.len();
        let tlv = Tlv {
            tag,
            body: &rest[..len],
            raw: &data[..header + len],
        };
        self.data = &rest[len..];
        Ok(tlv)
    }

    /// The next element, which must have `tag`.
    pub fn expect(&mut self, tag: u8, what: &str) -> Result<Tlv<'a>> {
        self.next()?.expect(tag, what)
    }

    /// The next element if it has `tag`.
    pub fn optional(&mut self, tag: u8) -> Result<Option<Tlv<'a>>> {
        if self.peek_tag() == Some(tag) {
            self.next().map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn oid(&mut self, what: &str) -> Result<String> {
        let tlv = self.expect(OID, what)?;
        oid_to_string(tlv.body)
    }

    pub fn octets(&mut self, what: &str) -> Result<&'a [u8]> {
        Ok(self.expect(OCTET_STRING, what)?.body)
    }

    /// A non-negative INTEGER that fits in a `u64`.
    pub fn small_uint(&mut self, what: &str) -> Result<u64> {
        uint_value(self.expect(INTEGER, what)?.body, what)
    }
}

/// The value of a non-negative INTEGER body that fits in a `u64`.
pub fn uint_value(body: &[u8], what: &str) -> Result<u64> {
    if body.is_empty() || body[0] & 0x80 != 0 {
        return err(format!("{what}: not a non-negative integer"));
    }
    let digits = strip_zeros(body);
    if digits.len() > 8 {
        return err(format!("{what}: integer too large"));
    }
    Ok(digits.iter().fold(0u64, |v, &b| (v << 8) | b as u64))
}

fn strip_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[start..]
}

/// The number of significant bits of an unsigned big-endian INTEGER body.
pub fn bit_length(body: &[u8]) -> u32 {
    let digits = strip_zeros(body);
    match digits.first() {
        None => 0,
        Some(&b) => (digits.len() as u32 - 1) * 8 + (8 - b.leading_zeros()),
    }
}

/// `1.2.840.113549` from an OID body.
pub fn oid_to_string(body: &[u8]) -> Result<String> {
    if body.is_empty() {
        return err("empty object identifier");
    }
    let mut arcs: Vec<u64> = Vec::new();
    let mut value: u64 = 0;
    for (i, &b) in body.iter().enumerate() {
        if value > (u64::MAX >> 7) {
            return err("object identifier arc too large");
        }
        value = (value << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            if arcs.is_empty() {
                let first = (value / 40).min(2);
                arcs.push(first);
                arcs.push(value - first * 40);
            } else {
                arcs.push(value);
            }
            value = 0;
        } else if i + 1 == body.len() {
            return err("truncated object identifier");
        }
    }
    Ok(arcs
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join("."))
}

/// The DER body of a dotted OID. The OIDs are constants of this crate, so a malformed one is a
/// programming error caught by the tests.
pub fn oid_body(dotted: &str) -> Vec<u8> {
    let arcs: Vec<u64> = dotted.split('.').map(|a| a.parse().unwrap_or(0)).collect();
    let mut out = Vec::new();
    let mut push = |mut v: u64| {
        let mut tmp = vec![(v & 0x7f) as u8];
        v >>= 7;
        while v > 0 {
            tmp.push(0x80 | (v & 0x7f) as u8);
            v >>= 7;
        }
        tmp.reverse();
        out.extend(tmp);
    };
    match arcs.as_slice() {
        [a, b, rest @ ..] => {
            push(a * 40 + b);
            for &r in rest {
                push(r);
            }
        }
        [a] => push(a * 40),
        [] => {}
    }
    out
}

// ---- writing --------------------------------------------------------------------------------

/// One element: tag, DER length, value.
pub fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 6);
    out.push(tag);
    let len = body.len();
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = (len as u64).to_be_bytes();
        let digits = strip_zeros(&bytes);
        out.push(0x80 | digits.len() as u8);
        out.extend_from_slice(digits);
    }
    out.extend_from_slice(body);
    out
}

pub fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(SEQUENCE, &parts.concat())
}

/// A SET OF, with its elements in DER order (sorted by their encodings).
pub fn set_of(parts: &[&[u8]]) -> Vec<u8> {
    let mut sorted: Vec<&[u8]> = parts.to_vec();
    sorted.sort();
    tlv(SET, &sorted.concat())
}

pub fn oid(dotted: &str) -> Vec<u8> {
    tlv(OID, &oid_body(dotted))
}

pub fn octets(bytes: &[u8]) -> Vec<u8> {
    tlv(OCTET_STRING, bytes)
}

pub fn null() -> Vec<u8> {
    vec![NULL, 0]
}

/// `[0] EXPLICIT`.
pub fn explicit0(inner: &[u8]) -> Vec<u8> {
    tlv(CONTEXT_0, inner)
}

pub fn uint(value: u64) -> Vec<u8> {
    uint_bytes(&value.to_be_bytes())
}

/// A non-negative INTEGER from big-endian bytes.
pub fn uint_bytes(bytes: &[u8]) -> Vec<u8> {
    let digits = strip_zeros(bytes);
    let mut body = Vec::with_capacity(digits.len() + 1);
    if digits.first().is_none_or(|&b| b & 0x80 != 0) {
        body.push(0);
    }
    body.extend_from_slice(digits);
    tlv(INTEGER, &body)
}

/// A BIT STRING with no unused bits.
pub fn bits(bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 1);
    body.push(0);
    body.extend_from_slice(bytes);
    tlv(BIT_STRING, &body)
}

/// UTF-16BE, as BMPString and the PKCS#12 password encoding use it.
pub fn utf16be(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

pub fn bmp_string(text: &str) -> Vec<u8> {
    tlv(BMP_STRING, &utf16be(text))
}

/// The text of a string element of any of the usual string types.
pub fn string_value(tlv: &Tlv) -> Result<String> {
    match tlv.tag {
        UTF8_STRING | PRINTABLE_STRING | IA5_STRING => Ok(String::from_utf8_lossy(tlv.body).into()),
        // T61 is close enough to Latin-1 for names.
        T61_STRING => Ok(tlv.body.iter().map(|&b| b as char).collect()),
        BMP_STRING => {
            if !tlv.body.len().is_multiple_of(2) {
                return err("odd BMPString length");
            }
            let units: Vec<u16> = tlv
                .body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        }
        other => err(format!("tag 0x{other:02x} is not a string")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oids_round_trip() {
        for dotted in [
            "1.2.840.113549.1.12.10.1.2",
            "2.16.840.1.101.3.4.1.42",
            "1.3.14.3.2.26",
            "2.5.4.3",
            "1.3.6.1.4.1.42.2.17.1.1",
        ] {
            let body = oid_body(dotted);
            assert_eq!(oid_to_string(&body).unwrap(), dotted);
        }
        assert_eq!(
            oid("1.2.840.113549.1.1.1")[2..],
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]
        );
        assert!(oid_to_string(&[0x86]).is_err());
    }

    #[test]
    fn elements_round_trip() {
        let long = vec![7u8; 300];
        let s = seq(&[&uint(0), &uint(128), &octets(&long), &null()]);
        let mut r = Reader::new(&s);
        let outer = r.expect(SEQUENCE, "outer").unwrap();
        assert!(r.is_empty());
        assert_eq!(outer.raw, &s[..]);
        let mut inner = outer.reader();
        assert_eq!(inner.small_uint("a").unwrap(), 0);
        assert_eq!(inner.small_uint("b").unwrap(), 128);
        assert_eq!(inner.octets("c").unwrap(), &long[..]);
        assert_eq!(inner.next().unwrap().tag, NULL);
        assert!(inner.next().is_err());
        // INTEGER 128 needs a leading zero byte.
        assert_eq!(uint(128), [INTEGER, 2, 0, 128]);
        assert_eq!(uint(0), [INTEGER, 1, 0]);
        assert_eq!(bit_length(&[0, 0x80, 0]), 16);
        assert_eq!(bit_length(&[0x01, 0xff]), 9);
    }

    #[test]
    fn rejects_bad_lengths() {
        assert!(Reader::new(&[0x30, 0x80, 0, 0]).next().is_err());
        assert!(Reader::new(&[0x30, 5, 1]).next().is_err());
        assert!(Reader::new(&[0x30, 0x85, 1, 1, 1, 1, 1]).next().is_err());
        assert!(Reader::new(&[0x02, 0x01, 0x80]).small_uint("x").is_err());
    }

    #[test]
    fn sets_are_sorted_and_strings_decode() {
        let a = octets(&[2]);
        let b = octets(&[1]);
        assert_eq!(set_of(&[&a, &b]), [SET, 6, 4, 1, 1, 4, 1, 2]);
        let bmp = bmp_string("Кот");
        let t = Reader::new(&bmp).next().unwrap();
        assert_eq!(string_value(&t).unwrap(), "Кот");
    }
}
