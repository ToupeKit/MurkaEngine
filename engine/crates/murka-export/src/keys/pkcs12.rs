//! PKCS#12 (RFC 7292) keystores: `.p12`, `.pfx`, and the `.jks`/`.keystore` files that JDK 9+
//! `keytool` and Android Studio make (PKCS#12 is their default).
//!
//! Reads the modern encoding (PBES2 with PBKDF2 and AES, MAC HMAC-SHA-256 or PBMAC1) and the
//! legacy one (PKCS#12 PBE with 3DES or RC2, MAC HMAC-SHA-1). Writes the modern one.

use zeroize::Zeroizing;

use super::pbe::{self, Hash, PbeError, Pbes2};
use super::{ProtectedKey, StoreEntry, bad_file, wrong_password};
use crate::der::{self, Reader, Tlv};
use crate::{ErrorKind, ExportError};

const DATA: &str = "1.2.840.113549.1.7.1";
const ENCRYPTED_DATA: &str = "1.2.840.113549.1.7.6";
const KEY_BAG: &str = "1.2.840.113549.1.12.10.1.1";
const SHROUDED_KEY_BAG: &str = "1.2.840.113549.1.12.10.1.2";
const CERT_BAG: &str = "1.2.840.113549.1.12.10.1.3";
const X509_CERTIFICATE: &str = "1.2.840.113549.1.9.22.1";
const FRIENDLY_NAME: &str = "1.2.840.113549.1.9.20";
const LOCAL_KEY_ID: &str = "1.2.840.113549.1.9.21";

/// Key derivation iterations of new files (the JDK's default too).
pub const ITERATIONS: u32 = 10_000;

fn malformed(e: der::DerError) -> ExportError {
    bad_file(&format!("its PKCS#12 structure is damaged ({e})"))
}

fn pbe_error(e: PbeError) -> ExportError {
    match e {
        PbeError::WrongPassword => wrong_password(),
        PbeError::Unsupported(what) => ExportError::new(
            ErrorKind::UnsupportedKey,
            format!("this key file is protected with {what}, which MurkaEngine cannot read"),
        )
        .hint(
            "hint: convert it on a computer: keytool -importkeystore -srckeystore old.p12 \
             -destkeystore new.p12 -deststoretype pkcs12",
        ),
        PbeError::Malformed(what) => bad_file(&what),
    }
}

/// The bytes of an OCTET STRING, also in its constructed (BER) form.
fn octet_string(tlv: &Tlv) -> der::Result<Vec<u8>> {
    match tlv.tag {
        der::OCTET_STRING | der::CONTEXT_0_PRIMITIVE => Ok(tlv.body.to_vec()),
        0x24 | der::CONTEXT_0 => {
            let mut out = Vec::new();
            let mut r = tlv.reader();
            while !r.is_empty() {
                out.extend(octet_string(&r.next()?)?);
            }
            Ok(out)
        }
        other => Err(der::DerError(format!(
            "expected an OCTET STRING, found tag 0x{other:02x}"
        ))),
    }
}

/// `ContentInfo { contentType, [0] content }` → (type, content element).
fn content_info<'a>(tlv: &Tlv<'a>) -> der::Result<(String, Tlv<'a>)> {
    let mut r = tlv.reader();
    let oid = r.oid("content type")?;
    let wrapper = r.expect(der::CONTEXT_0, "content")?;
    Ok((oid, wrapper.reader().next()?))
}

fn verify_mac(mac_data: &Tlv, password: &str, content: &[u8]) -> Result<(), ExportError> {
    let mut m = mac_data.reader();
    let digest_info = m.expect(der::SEQUENCE, "MAC").map_err(malformed)?;
    let salt = m.octets("MAC salt").map_err(malformed)?;
    let iterations = match m.optional(der::INTEGER).map_err(malformed)? {
        Some(t) => der::uint_value(t.body, "MAC iterations").map_err(malformed)?,
        None => 1,
    };
    if iterations == 0 || iterations > 10_000_000 {
        return Err(bad_file("its MAC iteration count is out of range"));
    }
    let mut d = digest_info.reader();
    let alg = d
        .expect(der::SEQUENCE, "MAC algorithm")
        .map_err(malformed)?;
    let expected = d.octets("MAC value").map_err(malformed)?;
    let mut a = alg.reader();
    let oid = a.oid("MAC algorithm").map_err(malformed)?;
    let matches = |key: &[u8], hash: Hash| hash.hmac(key, content) == expected;
    let ok = if oid == pbe::PBMAC1 {
        // RFC 9579: PBKDF2 + HMAC; the MacData salt and iterations are not used.
        let params = a.expect(der::SEQUENCE, "PBMAC1").map_err(malformed)?;
        let mut p = params.reader();
        let kdf = p
            .expect(der::SEQUENCE, "PBMAC1 key derivation")
            .map_err(malformed)?;
        let scheme = p
            .expect(der::SEQUENCE, "PBMAC1 scheme")
            .map_err(malformed)?;
        let mut k = kdf.reader();
        let kdf_oid = k.oid("key derivation").map_err(malformed)?;
        if kdf_oid != pbe::PBKDF2 {
            return Err(pbe_error(PbeError::Unsupported(format!(
                "MAC key derivation {kdf_oid}"
            ))));
        }
        let (salt, rounds, len, prf) =
            pbe::pbkdf2_params(&k.expect(der::SEQUENCE, "PBKDF2").map_err(malformed)?)
                .map_err(pbe_error)?;
        let mac_oid = scheme.reader().oid("MAC").map_err(malformed)?;
        let hash = Hash::from_hmac_oid(&mac_oid)
            .ok_or_else(|| pbe_error(PbeError::Unsupported(format!("MAC {mac_oid}"))))?;
        let mut key = Zeroizing::new(vec![0u8; len.unwrap_or(hash.output_len())]);
        prf.pbkdf2(password.as_bytes(), salt, rounds, &mut key);
        matches(&key, hash)
    } else {
        let hash = Hash::from_digest_oid(&oid)
            .ok_or_else(|| pbe_error(PbeError::Unsupported(format!("MAC digest {oid}"))))?;
        let key = pbe::pkcs12_kdf(
            hash,
            &pbe::bmp_password(password),
            salt,
            iterations as u32,
            3,
            hash.output_len(),
        );
        // OpenSSL may write an empty password as no password at all.
        matches(&key, hash)
            || (password.is_empty()
                && matches(
                    &pbe::pkcs12_kdf(hash, &[], salt, iterations as u32, 3, hash.output_len()),
                    hash,
                ))
    };
    if ok { Ok(()) } else { Err(wrong_password()) }
}

struct Bag {
    key: Option<ProtectedKey>,
    cert: Option<Vec<u8>>,
    name: Option<String>,
    local_id: Option<Vec<u8>>,
}

fn parse_bags(safe_contents: &[u8], out: &mut Vec<Bag>) -> Result<(), ExportError> {
    let seq = Reader::new(safe_contents)
        .expect(der::SEQUENCE, "SafeContents")
        .map_err(malformed)?;
    let mut r = seq.reader();
    while !r.is_empty() {
        let bag = r.expect(der::SEQUENCE, "SafeBag").map_err(malformed)?;
        let mut b = bag.reader();
        let id = b.oid("bag type").map_err(malformed)?;
        let value = b.expect(der::CONTEXT_0, "bag value").map_err(malformed)?;
        let value = value.reader().next().map_err(malformed)?;
        let mut parsed = Bag {
            key: None,
            cert: None,
            name: None,
            local_id: None,
        };
        if let Some(attrs) = b.optional(der::SET).map_err(malformed)? {
            let mut a = attrs.reader();
            while !a.is_empty() {
                let attr = a.expect(der::SEQUENCE, "attribute").map_err(malformed)?;
                let mut at = attr.reader();
                let oid = at.oid("attribute").map_err(malformed)?;
                let values = at.expect(der::SET, "attribute values").map_err(malformed)?;
                let first = values.reader().next().map_err(malformed)?;
                match oid.as_str() {
                    FRIENDLY_NAME => parsed.name = der::string_value(&first).ok(),
                    LOCAL_KEY_ID => parsed.local_id = Some(first.body.to_vec()),
                    _ => {}
                }
            }
        }
        match id.as_str() {
            KEY_BAG => parsed.key = Some(ProtectedKey::Plain(Zeroizing::new(value.raw.to_vec()))),
            SHROUDED_KEY_BAG => {
                let mut e = value.reader();
                let alg = e
                    .expect(der::SEQUENCE, "key encryption")
                    .map_err(malformed)?;
                let data = e.octets("encrypted key").map_err(malformed)?;
                parsed.key = Some(ProtectedKey::Pbe {
                    algorithm: alg.raw.to_vec(),
                    data: data.to_vec(),
                });
            }
            CERT_BAG => {
                let mut c = value.reader();
                let kind = c.oid("certificate type").map_err(malformed)?;
                if kind == X509_CERTIFICATE {
                    let wrapped = c.expect(der::CONTEXT_0, "certificate").map_err(malformed)?;
                    let inner = wrapped.reader().next().map_err(malformed)?;
                    parsed.cert = Some(octet_string(&inner).map_err(malformed)?);
                }
            }
            // Bags inside bags (rare, but allowed).
            "1.2.840.113549.1.12.10.1.6" => {
                parse_bags(value.raw, out)?;
                continue;
            }
            _ => continue,
        }
        out.push(parsed);
    }
    Ok(())
}

/// Reads the keys of a PKCS#12 file (their private keys stay encrypted).
pub(crate) fn read(file: &[u8], password: &str) -> Result<Vec<StoreEntry>, ExportError> {
    let pfx = Reader::new(file)
        .expect(der::SEQUENCE, "PFX")
        .map_err(malformed)?;
    let mut p = pfx.reader();
    let version = p.small_uint("version").map_err(malformed)?;
    if version != 3 {
        return Err(bad_file(&format!("PKCS#12 version {version}")));
    }
    let auth_safe = p.expect(der::SEQUENCE, "authSafe").map_err(malformed)?;
    let mac = p.optional(der::SEQUENCE).map_err(malformed)?;
    let (kind, content) = content_info(&auth_safe).map_err(malformed)?;
    if kind != DATA {
        return Err(ExportError::new(
            ErrorKind::UnsupportedKey,
            "this key file is signed with a public key (PKCS#12 public-key integrity mode), \
             which MurkaEngine cannot read",
        )
        .hint("hint: export the key again with a password from the program that made it"));
    }
    let content = octet_string(&content).map_err(malformed)?;
    if let Some(mac) = &mac {
        verify_mac(mac, password, &content)?;
    }
    let mut bags = Vec::new();
    let auth = Reader::new(&content)
        .expect(der::SEQUENCE, "AuthenticatedSafe")
        .map_err(malformed)?;
    let mut r = auth.reader();
    while !r.is_empty() {
        let ci = r.expect(der::SEQUENCE, "ContentInfo").map_err(malformed)?;
        let (kind, inner) = content_info(&ci).map_err(malformed)?;
        match kind.as_str() {
            DATA => {
                let safe = octet_string(&inner).map_err(malformed)?;
                parse_bags(&safe, &mut bags)?;
            }
            ENCRYPTED_DATA => {
                let mut e = inner.reader();
                e.small_uint("version").map_err(malformed)?;
                let eci = e
                    .expect(der::SEQUENCE, "EncryptedContentInfo")
                    .map_err(malformed)?;
                let mut ec = eci.reader();
                ec.oid("content type").map_err(malformed)?;
                let alg = ec.expect(der::SEQUENCE, "encryption").map_err(malformed)?;
                let Some(data) = ec.next().ok() else { continue };
                let data = octet_string(&data).map_err(malformed)?;
                let plain = pbe::decrypt(&alg, password, &data).map_err(pbe_error)?;
                parse_bags(&plain, &mut bags)?;
            }
            // Public-key encrypted parts cannot be opened with a password.
            _ => continue,
        }
    }
    let certs: Vec<&Bag> = bags.iter().filter(|b| b.cert.is_some()).collect();
    let keys: Vec<&Bag> = bags.iter().filter(|b| b.key.is_some()).collect();
    let mut entries = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let cert = key
            .local_id
            .as_ref()
            .and_then(|id| certs.iter().find(|c| c.local_id.as_ref() == Some(id)))
            .or_else(|| (keys.len() == 1).then(|| certs.first()).flatten());
        let Some(cert) = cert.and_then(|c| c.cert.clone()) else {
            continue;
        };
        let (Some(key_data), alias) = (&key.key, key.name.clone()) else {
            continue;
        };
        entries.push(StoreEntry {
            alias: alias.unwrap_or_else(|| (i + 1).to_string()),
            certs: vec![cert],
            key: key_data.clone(),
        });
    }
    Ok(entries)
}

/// Decrypts a PKCS#12 key bag with `password`.
pub(crate) fn decrypt_key(
    algorithm: &[u8],
    data: &[u8],
    password: &str,
) -> Result<Zeroizing<Vec<u8>>, ExportError> {
    let alg = Reader::new(algorithm).next().map_err(malformed)?;
    pbe::decrypt(&alg, password, data).map_err(pbe_error)
}

fn attributes(alias: &str, local_id: &[u8]) -> Vec<u8> {
    der::set_of(&[
        &der::seq(&[
            &der::oid(FRIENDLY_NAME),
            &der::set_of(&[&der::bmp_string(alias)]),
        ]),
        &der::seq(&[
            &der::oid(LOCAL_KEY_ID),
            &der::set_of(&[&der::octets(local_id)]),
        ]),
    ])
}

/// Writes a PKCS#12 file with one key and its certificate: PBES2 (PBKDF2-HMAC-SHA256,
/// AES-256-CBC) for both, MAC HMAC-SHA-256, readable by `keytool`, `apksigner`, OpenSSL and
/// Android Studio.
pub(crate) fn write(
    alias: &str,
    pkcs8: &[u8],
    cert: &[u8],
    password: &str,
    iterations: u32,
) -> Result<Vec<u8>, String> {
    let random = |what: &str| {
        Pbes2::random(iterations).map_err(|e| format!("no randomness for the {what}: {e}"))
    };
    let local_id = Hash::Sha1.digest(&[cert]);
    let attrs = attributes(alias, &local_id);

    let key_pbe = random("key")?;
    let encrypted_key = der::seq(&[
        &key_pbe.algorithm(),
        &der::octets(&key_pbe.encrypt(password, pkcs8)),
    ]);
    let key_bag = der::seq(&[
        &der::oid(SHROUDED_KEY_BAG),
        &der::explicit0(&encrypted_key),
        &attrs,
    ]);
    let key_contents = der::seq(&[&key_bag]);

    let cert_bag = der::seq(&[
        &der::oid(CERT_BAG),
        &der::explicit0(&der::seq(&[
            &der::oid(X509_CERTIFICATE),
            &der::explicit0(&der::octets(cert)),
        ])),
        &attrs,
    ]);
    let cert_contents = der::seq(&[&cert_bag]);
    let cert_pbe = random("certificate")?;
    let encrypted_certs = der::seq(&[
        &der::oid(ENCRYPTED_DATA),
        &der::explicit0(&der::seq(&[
            &der::uint(0),
            &der::seq(&[
                &der::oid(DATA),
                &cert_pbe.algorithm(),
                &der::tlv(
                    der::CONTEXT_0_PRIMITIVE,
                    &cert_pbe.encrypt(password, &cert_contents),
                ),
            ]),
        ])),
    ]);
    let plain_keys = der::seq(&[
        &der::oid(DATA),
        &der::explicit0(&der::octets(&key_contents)),
    ]);
    let auth_safe = der::seq(&[&encrypted_certs, &plain_keys]);

    let mut mac_salt = [0u8; 16];
    getrandom::fill(&mut mac_salt).map_err(|e| format!("no randomness for the MAC: {e}"))?;
    let mac_key = pbe::pkcs12_kdf(
        Hash::Sha256,
        &pbe::bmp_password(password),
        &mac_salt,
        iterations,
        3,
        32,
    );
    let mac = Hash::Sha256.hmac(&mac_key, &auth_safe);
    let mac_data = der::seq(&[
        &der::seq(&[
            &der::seq(&[&der::oid(pbe::SHA256), &der::null()]),
            &der::octets(&mac),
        ]),
        &der::octets(&mac_salt),
        &der::uint(iterations as u64),
    ]);
    Ok(der::seq(&[
        &der::uint(3),
        &der::seq(&[&der::oid(DATA), &der::explicit0(&der::octets(&auth_safe))]),
        &mac_data,
    ]))
}
