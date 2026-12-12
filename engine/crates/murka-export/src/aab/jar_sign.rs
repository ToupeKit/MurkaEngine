//! JAR signing (v1) of Android App Bundles, the signature Google Play checks on an uploaded
//! AAB ("You cannot use apksigner to sign your app bundle", developer.android.com, *Build your
//! app from the command line*; `jarsigner` is the documented tool). Written the way the JAR
//! File Specification describes it, with SHA-256 digests:
//!
//! - `META-INF/MANIFEST.MF`: a main section, then one section per entry with the SHA-256 of
//!   its uncompressed bytes;
//! - `META-INF/CERT.SF`: the SHA-256 of the whole manifest, of its main section, and of each
//!   entry's manifest section (its raw bytes, including the blank line that ends it, which is
//!   what the JDK's `ManifestDigester` hashes);
//! - `META-INF/CERT.RSA`: a PKCS#7 `SignedData` with the signer's certificate and an RSA
//!   PKCS#1 v1.5 SHA-256 signature of the `.SF` file. No signed attributes (like `apksigner`'s
//!   v1 signer): the JDK and Android accept both forms.
//!
//! Lines end with CR LF and are at most 72 bytes; longer ones go on continuation lines that
//! start with a space, never splitting a UTF-8 character.
//!
//! [`verify`] checks such a signature (tests and `murka aab-check`).

use murka_i18n::t;
use std::collections::BTreeMap;

use rsa::pkcs8::DecodePublicKey;
use sha2::{Digest, Sha256};

use crate::der::{self, Reader};
use crate::keys::{Signer, cert, sha256};
use crate::{ErrorKind, ExportError};

pub const MANIFEST_NAME: &str = "META-INF/MANIFEST.MF";
pub const SF_NAME: &str = "META-INF/CERT.SF";
pub const BLOCK_NAME: &str = "META-INF/CERT.RSA";
const CREATED_BY: &str = "1.0 (MurkaEngine)";
const DIGEST_HEADER: &str = "SHA-256-Digest";
const LINE_LIMIT: usize = 72;

const OID_SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
const OID_DATA: &str = "1.2.840.113549.1.7.1";
const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";

/// The three signature files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JarSignature {
    pub manifest: Vec<u8>,
    pub sf: Vec<u8>,
    pub block: Vec<u8>,
}

/// Is `name` a JAR signature file (`META-INF/MANIFEST.MF`, `*.SF`, `*.RSA`, `*.DSA`, `*.EC`
/// directly in `META-INF/`)? These are made by signing, never copied.
pub fn is_signature_file(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("META-INF/") else {
        return false;
    };
    if rest.contains('/') {
        return false;
    }
    let upper = rest.to_ascii_uppercase();
    upper == "MANIFEST.MF"
        || [".SF", ".RSA", ".DSA", ".EC"]
            .iter()
            .any(|ext| upper.ends_with(ext))
}

// ---- base64 ---------------------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (RFC 4648 §4), as JAR digests are written.
pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---- writing --------------------------------------------------------------------------------

/// `Name: value` as manifest lines of at most 72 bytes, CR LF after each.
fn header(out: &mut Vec<u8>, name: &str, value: &str) {
    let line = format!("{name}: {value}");
    let mut rest = line.as_str();
    let mut limit = LINE_LIMIT;
    let mut first = true;
    loop {
        let mut cut = rest.len().min(limit);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        if !first {
            out.push(b' ');
        }
        out.extend_from_slice(&rest.as_bytes()[..cut]);
        out.extend_from_slice(b"\r\n");
        rest = &rest[cut..];
        if rest.is_empty() {
            break;
        }
        first = false;
        limit = LINE_LIMIT - 1;
    }
}

/// Each entry's name and the raw bytes of its manifest section.
type Sections = Vec<(String, Vec<u8>)>;

/// `META-INF/MANIFEST.MF` for `entries` (name, SHA-256 of the uncompressed bytes), with the
/// byte length of its main section and the raw bytes of each entry's section.
fn manifest(entries: &[(String, [u8; 32])]) -> (Vec<u8>, usize, Sections) {
    let mut out = Vec::new();
    header(&mut out, "Manifest-Version", "1.0");
    header(&mut out, "Created-By", CREATED_BY);
    out.extend_from_slice(b"\r\n");
    let main_len = out.len();
    let mut sections = Vec::with_capacity(entries.len());
    for (name, digest) in entries {
        let mut section = Vec::new();
        header(&mut section, "Name", name);
        header(&mut section, DIGEST_HEADER, &base64(digest));
        section.extend_from_slice(b"\r\n");
        out.extend_from_slice(&section);
        sections.push((name.clone(), section));
    }
    (out, main_len, sections)
}

fn signature_file(manifest: &[u8], main_len: usize, sections: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    header(&mut out, "Signature-Version", "1.0");
    header(&mut out, "Created-By", CREATED_BY);
    header(
        &mut out,
        "SHA-256-Digest-Manifest",
        &base64(&sha256(manifest)),
    );
    header(
        &mut out,
        "SHA-256-Digest-Manifest-Main-Attributes",
        &base64(&sha256(&manifest[..main_len])),
    );
    out.extend_from_slice(b"\r\n");
    for (name, section) in sections {
        header(&mut out, "Name", name);
        header(&mut out, DIGEST_HEADER, &base64(&sha256(section)));
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// The issuer Name and serial number INTEGER of a certificate, as DER.
fn issuer_and_serial(cert: &[u8]) -> der::Result<(Vec<u8>, Vec<u8>)> {
    let certificate = Reader::new(cert).expect(der::SEQUENCE, "certificate")?;
    let tbs = certificate
        .reader()
        .expect(der::SEQUENCE, "TBSCertificate")?;
    let mut t = tbs.reader();
    t.optional(der::CONTEXT_0)?;
    let serial = t.expect(der::INTEGER, "serial number")?;
    t.expect(der::SEQUENCE, "signature algorithm")?;
    let issuer = t.expect(der::SEQUENCE, "issuer")?;
    Ok((issuer.raw.to_vec(), serial.raw.to_vec()))
}

/// PKCS#7 `ContentInfo { signedData }` signing `sf` (detached).
fn signature_block(sf: &[u8], signer: &dyn Signer) -> Result<Vec<u8>, ExportError> {
    let cert_der = signer.certificate_der();
    let (issuer, serial) = issuer_and_serial(cert_der).map_err(|e| {
        ExportError::new(
            ErrorKind::UnsupportedKey,
            t!(ExportKeyCertUnreadable, error = e.to_string()),
        )
    })?;
    let signature = signer.sign(sf)?;
    let sha256_alg = der::seq(&[&der::oid(OID_SHA256), &der::null()]);
    let rsa_alg = der::seq(&[&der::oid(cert::RSA_ENCRYPTION), &der::null()]);
    let signer_info = der::seq(&[
        &der::uint(1),
        &der::seq(&[&issuer, &serial]),
        &sha256_alg,
        &rsa_alg,
        &der::octets(&signature),
    ]);
    let signed_data = der::seq(&[
        &der::uint(1),
        &der::set_of(&[&sha256_alg]),
        &der::seq(&[&der::oid(OID_DATA)]),
        // certificates [0] IMPLICIT SET OF Certificate
        &der::tlv(der::CONTEXT_0, cert_der),
        &der::set_of(&[&signer_info]),
    ]);
    Ok(der::seq(&[
        &der::oid(OID_SIGNED_DATA),
        &der::explicit0(&signed_data),
    ]))
}

/// Signs a bundle whose entries (in the order they are written) have these SHA-256 digests.
pub fn sign(
    entries: &[(String, [u8; 32])],
    signer: &dyn Signer,
) -> Result<JarSignature, ExportError> {
    let (manifest, main_len, sections) = manifest(entries);
    let sf = signature_file(&manifest, main_len, &sections);
    let block = signature_block(&sf, signer)?;
    Ok(JarSignature {
        manifest,
        sf,
        block,
    })
}

// ---- reading and checking -------------------------------------------------------------------

/// One section of a manifest or signature file: its headers (continuation lines joined) and
/// its raw bytes including the blank line that ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub headers: Vec<(String, String)>,
    pub raw: Vec<u8>,
}

impl Section {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Splits a manifest into sections (the first is the main section). Lines may end with CR LF
/// or LF.
pub fn sections(data: &[u8]) -> Result<Vec<Section>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < data.len() {
        let start = at;
        let mut lines: Vec<Vec<u8>> = Vec::new();
        loop {
            if at >= data.len() {
                break;
            }
            let end = data[at..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(data.len(), |p| at + p);
            let mut line = &data[at..end];
            at = (end + 1).min(data.len());
            if let Some(stripped) = line.strip_suffix(b"\r") {
                line = stripped;
            }
            if line.is_empty() {
                break;
            }
            if let Some(more) = line.strip_prefix(b" ") {
                let last = lines.last_mut().ok_or("a continuation line comes first")?;
                last.extend_from_slice(more);
            } else {
                lines.push(line.to_vec());
            }
        }
        if lines.is_empty() {
            continue;
        }
        let mut headers = Vec::with_capacity(lines.len());
        for line in lines {
            let text = String::from_utf8(line).map_err(|_| "a line is not UTF-8")?;
            let (name, value) = text
                .split_once(": ")
                .ok_or_else(|| format!("a line has no \"name: value\": {text}"))?;
            headers.push((name.to_owned(), value.to_owned()));
        }
        out.push(Section {
            headers,
            raw: data[start..at].to_vec(),
        });
    }
    Ok(out)
}

/// What a valid JAR signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JarVerified {
    /// The signer's certificate (DER) and its SHA-256.
    pub cert: Vec<u8>,
    pub cert_sha256: [u8; 32],
    /// How many entries the manifest covers.
    pub entries: usize,
}

/// The certificate and checked signature of a PKCS#7 signature block over `sf`.
fn check_block(block: &[u8], sf: &[u8]) -> Result<Vec<u8>, String> {
    let bad = |e: der::DerError| format!("the signature block is damaged ({e})");
    let info = Reader::new(block)
        .expect(der::SEQUENCE, "ContentInfo")
        .map_err(bad)?;
    let mut ci = info.reader();
    if ci.oid("content type").map_err(bad)? != OID_SIGNED_DATA {
        return Err("the signature block is not PKCS#7 signed data".into());
    }
    let wrapped = ci.expect(der::CONTEXT_0, "content").map_err(bad)?;
    let sd = wrapped
        .reader()
        .expect(der::SEQUENCE, "SignedData")
        .map_err(bad)?;
    let mut s = sd.reader();
    s.expect(der::INTEGER, "version").map_err(bad)?;
    s.expect(der::SET, "digest algorithms").map_err(bad)?;
    let content = s.expect(der::SEQUENCE, "content info").map_err(bad)?;
    if content.reader().oid("content type").map_err(bad)? != OID_DATA {
        return Err("the signed content is not data".into());
    }
    let mut certs = Vec::new();
    if let Some(list) = s.optional(der::CONTEXT_0).map_err(bad)? {
        let mut r = list.reader();
        while !r.is_empty() {
            certs.push(r.next().map_err(bad)?.raw.to_vec());
        }
    }
    s.optional(0xa1).map_err(bad)?; // CRLs
    let infos = s.expect(der::SET, "signer infos").map_err(bad)?;
    let mut infos = infos.reader();
    let si = infos.expect(der::SEQUENCE, "SignerInfo").map_err(bad)?;
    if !infos.is_empty() {
        return Err("more than one signer (MurkaEngine checks single-signer bundles)".into());
    }
    let mut r = si.reader();
    r.expect(der::INTEGER, "version").map_err(bad)?;
    let sid = r
        .expect(der::SEQUENCE, "issuer and serial number")
        .map_err(bad)?;
    let digest_alg = r.expect(der::SEQUENCE, "digest algorithm").map_err(bad)?;
    if digest_alg.reader().oid("digest algorithm").map_err(bad)? != OID_SHA256 {
        return Err(
            "the signature does not use SHA-256 (MurkaEngine checks SHA-256 signatures)".into(),
        );
    }
    if r.peek_tag() == Some(der::CONTEXT_0) {
        return Err(
            "the signature has signed attributes, which this checker does not read (MurkaEngine signs without them)".into(),
        );
    }
    let sig_alg = r
        .expect(der::SEQUENCE, "signature algorithm")
        .map_err(bad)?;
    let sig_oid = sig_alg.reader().oid("signature algorithm").map_err(bad)?;
    if sig_oid != cert::RSA_ENCRYPTION && sig_oid != cert::SHA256_WITH_RSA {
        return Err(format!(
            "the signature algorithm {sig_oid} is not RSA (MurkaEngine checks RSA signatures)"
        ));
    }
    let signature = r.octets("signature").map_err(bad)?;
    let cert_der = certs
        .into_iter()
        .find(|c| {
            issuer_and_serial(c)
                .map(|(issuer, serial)| [issuer, serial].concat() == sid.body)
                .unwrap_or(false)
        })
        .ok_or("the signer's certificate is not in the signature block")?;
    let info = cert::parse(&cert_der).map_err(|e| format!("the certificate is damaged ({e})"))?;
    let key = rsa::PublicKey::from_public_key_der(&info.spki).map_err(|e| {
        format!("the signer's public key is not an RSA key MurkaEngine can check ({e})")
    })?;
    key.pkcs1v15_verify::<Sha256>(sf, signature)
        .map_err(|_| "the signature does not match the .SF file".to_owned())?;
    Ok(cert_der)
}

/// Checks a JAR signature: `digests` holds every entry of the archive that is not a signature
/// file (name → SHA-256 of its uncompressed bytes); `files` the archive's signature files
/// (name → bytes).
pub fn verify(
    digests: &BTreeMap<String, [u8; 32]>,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<JarVerified, String> {
    let manifest = files
        .get(MANIFEST_NAME)
        .ok_or("not signed (no META-INF/MANIFEST.MF)")?;
    let sf_names: Vec<&String> = files
        .keys()
        .filter(|n| n.to_ascii_uppercase().ends_with(".SF"))
        .collect();
    let sf_name = match sf_names.as_slice() {
        [one] => *one,
        [] => return Err("not signed (no META-INF/*.SF)".into()),
        _ => return Err("more than one signer (MurkaEngine checks single-signer bundles)".into()),
    };
    let base = &sf_name[..sf_name.len() - 3];
    let block = files
        .iter()
        .find(|(n, _)| {
            // `get`, not slicing: a name with a multi-byte character where the .SF name ends
            // must not panic.
            n.len() > base.len()
                && n.get(..base.len()) == Some(base)
                && n.get(base.len()..).is_some_and(|ext| {
                    [".RSA", ".DSA", ".EC"].contains(&ext.to_ascii_uppercase().as_str())
                })
        })
        .map(|(_, b)| b)
        .ok_or_else(|| format!("{sf_name} has no signature block ({base}.RSA)"))?;
    let sf = &files[sf_name];
    let cert = check_block(block, sf)?;

    let manifest_sections = sections(manifest).map_err(|e| format!("META-INF/MANIFEST.MF: {e}"))?;
    let sf_sections = sections(sf).map_err(|e| format!("{sf_name}: {e}"))?;
    let (sf_main, sf_entries) = sf_sections.split_first().ok_or("the .SF file is empty")?;
    let (mf_main, mf_entries) = manifest_sections
        .split_first()
        .ok_or("META-INF/MANIFEST.MF is empty")?;
    if sf_main.get("Signature-Version").is_none() {
        return Err(format!("{sf_name} has no Signature-Version"));
    }
    if mf_main.get("Manifest-Version").is_none() {
        return Err("META-INF/MANIFEST.MF has no Manifest-Version".into());
    }
    let whole = sf_main
        .get("SHA-256-Digest-Manifest")
        .ok_or_else(|| format!("{sf_name} has no SHA-256-Digest-Manifest"))?;
    if whole != base64(&sha256(manifest)) {
        return Err("META-INF/MANIFEST.MF changed after signing".into());
    }
    if let Some(main) = sf_main.get("SHA-256-Digest-Manifest-Main-Attributes")
        && main != base64(&sha256(&mf_main.raw))
    {
        return Err("the main section of META-INF/MANIFEST.MF changed after signing".into());
    }
    let mut by_name: BTreeMap<&str, &Section> = BTreeMap::new();
    for s in mf_entries {
        let name = s.get("Name").ok_or("a manifest section has no Name")?;
        if by_name.insert(name, s).is_some() {
            return Err(format!("the manifest lists {name} twice"));
        }
    }
    for s in sf_entries {
        let name = s.get("Name").ok_or("a .SF section has no Name")?;
        let section = by_name
            .get(name)
            .ok_or_else(|| format!("{sf_name} signs {name}, which the manifest does not list"))?;
        if s.get(DIGEST_HEADER) != Some(base64(&sha256(&section.raw)).as_str()) {
            return Err(format!(
                "the manifest section of {name} changed after signing"
            ));
        }
    }
    for (name, digest) in digests {
        let section = by_name
            .get(name.as_str())
            .ok_or_else(|| format!("{name} is not signed (added after signing)"))?;
        let listed = section
            .get(DIGEST_HEADER)
            .ok_or_else(|| format!("the manifest has no SHA-256 digest for {name}"))?;
        if listed != base64(digest) {
            return Err(format!("{name} changed after signing"));
        }
    }
    if let Some(name) = by_name.keys().find(|n| !digests.contains_key(**n)) {
        return Err(format!("{name} is signed but missing from the bundle"));
    }
    Ok(JarVerified {
        cert_sha256: sha256(&cert),
        cert,
        entries: digests.len(),
    })
}

/// SHA-256 of a byte stream (entries being written or checked).
pub(crate) struct Sha256Reader<R> {
    pub inner: R,
    pub hash: Sha256,
}

impl<R: std::io::Read> std::io::Read for Sha256Reader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}

impl<R> Sha256Reader<R> {
    pub fn new(inner: R) -> Self {
        Sha256Reader {
            inner,
            hash: Sha256::new(),
        }
    }

    pub fn finish(self) -> [u8; 32] {
        self.hash.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_name_with_a_multibyte_character_does_not_panic() {
        // "META-INF/A" ends inside the two bytes of "Ä": slicing there used to panic.
        let mut files = BTreeMap::new();
        files.insert(
            MANIFEST_NAME.to_owned(),
            b"Manifest-Version: 1.0\r\n\r\n".to_vec(),
        );
        files.insert(
            "META-INF/A.SF".to_owned(),
            b"Signature-Version: 1.0\r\n".to_vec(),
        );
        files.insert("META-INF/\u{c4}.RSA".to_owned(), vec![0x30, 0]);
        let e = verify(&BTreeMap::new(), &files).unwrap_err();
        assert!(e.contains("no signature block"), "{e}");
    }

    #[test]
    fn base64_matches_rfc_4648() {
        for (input, out) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), out);
        }
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn long_lines_are_wrapped_on_character_boundaries() {
        let name = format!("base/assets/game/{}.png", "котик".repeat(10));
        let mut out = Vec::new();
        header(&mut out, "Name", &name);
        let text = String::from_utf8(out.clone()).unwrap();
        for (i, line) in text.split_terminator("\r\n").enumerate() {
            assert!(line.len() <= LINE_LIMIT, "{line:?}");
            assert_eq!(i > 0, line.starts_with(' '));
        }
        out.extend_from_slice(b"\r\n");
        let parsed = sections(&out).unwrap();
        assert_eq!(parsed[0].get("Name"), Some(name.as_str()));
        assert_eq!(parsed[0].raw, out);
    }

    #[test]
    fn signature_files_are_recognised() {
        for yes in [
            "META-INF/MANIFEST.MF",
            "META-INF/CERT.SF",
            "META-INF/upload.rsa",
            "META-INF/A.EC",
        ] {
            assert!(is_signature_file(yes), "{yes}");
        }
        for no in [
            "base/root/META-INF/MANIFEST.MF",
            "META-INF/services/x.SF",
            "META-INF/notes.txt",
            "BundleConfig.pb",
        ] {
            assert!(!is_signature_file(no), "{no}");
        }
    }

    #[test]
    fn manifest_sections_cover_the_whole_file() {
        let entries = vec![
            ("a.txt".to_owned(), [1u8; 32]),
            ("dir/b.txt".to_owned(), [2u8; 32]),
        ];
        let (mf, main_len, secs) = manifest(&entries);
        let parsed = sections(&mf).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].raw.len(), main_len);
        assert_eq!(parsed[2].raw, secs[1].1);
        assert_eq!(
            parsed[0].raw.len() + secs.iter().map(|s| s.1.len()).sum::<usize>(),
            mf.len()
        );
        assert!(mf.starts_with(b"Manifest-Version: 1.0\r\nCreated-By: "));
    }
}
