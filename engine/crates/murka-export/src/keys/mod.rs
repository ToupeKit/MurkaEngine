//! Signing keys (`docs/export.md` §11): reading PKCS#12 and JKS keystores, writing PKCS#12,
//! making new keys, and the [`Signer`] that signs APKs.
//!
//! The format is detected from the file's first bytes, never from its name. Passwords are only
//! borrowed; decrypted keys are wiped when dropped.

pub mod cert;
pub mod jks;
pub mod pbe;
pub mod pkcs12;

use murka_i18n::t;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey};
use zeroize::Zeroizing;

use crate::der::{self, Reader};
use crate::names::check_alias;
use crate::{ErrorKind, ExportError};

/// The APK signature algorithms export can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureAlgorithm {
    /// RSASSA-PKCS1-v1_5 with SHA-256 (APK signature algorithm id 0x0103).
    RsaPkcs1Sha256,
}

impl SignatureAlgorithm {
    /// The id in APK Signature Scheme v2/v3 blocks.
    pub fn id(self) -> u32 {
        match self {
            SignatureAlgorithm::RsaPkcs1Sha256 => 0x0103,
        }
    }
}

/// Signs APKs. A trait, so a hardware-backed or ECDSA signer can be added later.
pub trait Signer {
    fn algorithm(&self) -> SignatureAlgorithm;
    /// The signer's X.509 certificate, DER.
    fn certificate_der(&self) -> &[u8];
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, ExportError>;
}

impl std::fmt::Debug for dyn Signer {
    // Never shows key material.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signer")
            .field("algorithm", &self.algorithm())
            .finish_non_exhaustive()
    }
}

/// What a key file holds, shown before choosing a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub alias: String,
    /// `RSA`, `EC`, ...
    pub algorithm: String,
    /// Key size (RSA modulus bits; 0 when unknown).
    pub bits: u32,
    /// `CN=Name, O=Studio`.
    pub subject: String,
    /// `YYYY-MM-DD`.
    pub not_after: String,
    pub cert_sha256: [u8; 32],
}

/// A key entry of a keystore, its private key still protected.
#[derive(Clone, Debug)]
pub(crate) struct StoreEntry {
    pub alias: String,
    /// The certificate chain, the key's own certificate first.
    pub certs: Vec<Vec<u8>>,
    pub key: ProtectedKey,
}

#[derive(Clone)]
pub(crate) enum ProtectedKey {
    /// An unencrypted PKCS#8 key.
    Plain(Zeroizing<Vec<u8>>),
    /// PKCS#12 shrouded key bag: AlgorithmIdentifier and encrypted bytes.
    Pbe { algorithm: Vec<u8>, data: Vec<u8> },
    /// JKS key protector blob.
    Jks(Vec<u8>),
}

impl std::fmt::Debug for ProtectedKey {
    // Never prints key bytes: `Plain` is an unencrypted private key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ProtectedKey::Plain(_) => "Plain(..)",
            ProtectedKey::Pbe { .. } => "Pbe(..)",
            ProtectedKey::Jks(_) => "Jks(..)",
        })
    }
}

/// The formats of key files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFormat {
    Pkcs12,
    Jks,
}

pub(crate) fn wrong_password() -> ExportError {
    ExportError::new(ErrorKind::WrongPassword, t!(ExportKeyWrongPassword))
        .hint(t!(ExportKeyWrongPasswordHint))
}

pub(crate) fn bad_file(what: &str) -> ExportError {
    ExportError::new(
        ErrorKind::UnsupportedKey,
        t!(ExportKeyUnreadable, what = what),
    )
    .hint(t!(ExportKeyUnreadableHint))
}

fn convert_hint(old: &str) -> String {
    t!(ExportKeyConvertHint, old = old)
}
fn new_key_hint() -> String {
    t!(ExportKeyNewKeyHint)
}

/// Detects the format from the first bytes.
pub fn detect(file: &[u8]) -> Result<KeyFormat, ExportError> {
    let magic = file
        .get(..4)
        .map(|m| u32::from_be_bytes([m[0], m[1], m[2], m[3]]));
    match magic {
        Some(jks::MAGIC) => Ok(KeyFormat::Jks),
        Some(jks::JCEKS_MAGIC) => Err(ExportError::new(
            ErrorKind::UnsupportedKey,
            t!(ExportKeyJceks),
        )
        .hint(convert_hint("old.keystore"))),
        Some(1 | 2) => Err(
            ExportError::new(ErrorKind::UnsupportedKey, t!(ExportKeyBks))
                .hint(convert_hint("old.bks -srcstoretype BKS")),
        ),
        _ if file.first() == Some(&der::SEQUENCE) => Ok(KeyFormat::Pkcs12),
        _ if file.starts_with(b"-----BEGIN") => Err(ExportError::new(
            ErrorKind::UnsupportedKey,
            t!(ExportKeyPem),
        )
        .hint(t!(ExportKeyPemHint))),
        _ => Err(
            ExportError::new(ErrorKind::UnsupportedKey, t!(ExportKeyUnknownFile))
                .hint(t!(ExportKeyUnknownFileHint)),
        ),
    }
}

fn read_store(file: &[u8], store_password: &str) -> Result<Vec<StoreEntry>, ExportError> {
    let entries = match detect(file)? {
        KeyFormat::Pkcs12 => pkcs12::read(file, store_password)?,
        KeyFormat::Jks => jks::read(file, store_password)?,
    };
    if entries.is_empty() {
        return Err(
            ExportError::new(ErrorKind::UnsupportedKey, t!(ExportKeyOnlyCerts))
                .hint(new_key_hint()),
        );
    }
    Ok(entries)
}

fn key_info(entry: &StoreEntry) -> Result<KeyInfo, ExportError> {
    let cert = &entry.certs[0];
    let info = cert::parse(cert)
        .map_err(|e| bad_file(&t!(ExportKeyWhyCertDamaged, error = e.to_string())))?;
    Ok(KeyInfo {
        alias: entry.alias.clone(),
        algorithm: info.algorithm_name(),
        bits: info.bits,
        subject: info.subject,
        not_after: info.not_after,
        cert_sha256: sha256(cert),
    })
}

/// SHA-256 of `data` (certificate fingerprints, JAR digests).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(data).into()
}

/// The keys of a key file (opened with the keystore password).
pub fn inspect(file: &[u8], store_password: &str) -> Result<Vec<KeyInfo>, ExportError> {
    read_store(file, store_password)?
        .iter()
        .map(key_info)
        .collect()
}

fn choose<'a>(
    entries: &'a [StoreEntry],
    alias: Option<&str>,
) -> Result<&'a StoreEntry, ExportError> {
    let aliases: Vec<String> = entries.iter().map(|e| e.alias.clone()).collect();
    let list = aliases.join(", ");
    match alias {
        Some(alias) => entries
            .iter()
            .find(|e| e.alias == alias)
            // keytool treats aliases without case.
            .or_else(|| entries.iter().find(|e| e.alias.eq_ignore_ascii_case(alias)))
            .ok_or_else(|| {
                ExportError::new(
                    ErrorKind::AliasNotFound {
                        aliases: aliases.clone(),
                    },
                    t!(ExportKeyNoAlias, alias = alias),
                )
                .hint(t!(ExportKeyListHint, list = &list))
            }),
        None if entries.len() == 1 => Ok(&entries[0]),
        None => Err(ExportError::new(
            ErrorKind::AliasNotFound {
                aliases: aliases.clone(),
            },
            t!(ExportKeyChooseOne, count = entries.len()),
        )
        .hint(t!(ExportKeyListHint, list = &list))
        .hint(t!(ExportKeyChooseExample, alias = &aliases[0]))),
    }
}

fn decrypt(
    entry: &StoreEntry,
    store_password: &str,
    key_password: Option<&str>,
) -> Result<Zeroizing<Vec<u8>>, ExportError> {
    match &entry.key {
        ProtectedKey::Plain(k) => Ok(k.clone()),
        ProtectedKey::Pbe { algorithm, data } => {
            // PKCS#12 keys normally have the store's password (keytool ignores another).
            if let Some(key_password) = key_password.filter(|k| *k != store_password)
                && let Ok(k) = pkcs12::decrypt_key(algorithm, data, key_password)
            {
                return Ok(k);
            }
            pkcs12::decrypt_key(algorithm, data, store_password)
        }
        ProtectedKey::Jks(blob) => {
            match jks::decrypt_key(blob, key_password.unwrap_or(store_password))? {
                Some(k) => Ok(k),
                None if key_password.is_none() => Err(ExportError::new(
                    ErrorKind::KeyPasswordNeeded,
                    t!(ExportKeyNeedsKeyPassword, alias = &entry.alias),
                )
                .hint(t!(ExportKeyNeedsKeyPasswordHint))),
                None => Err(ExportError::new(
                    ErrorKind::WrongPassword,
                    t!(ExportKeyKeyPasswordWrong, alias = &entry.alias),
                )
                .hint(t!(ExportKeyKeyPasswordWrongHint))),
            }
        }
    }
}

/// The signer of a key in a key file.
pub fn open_signer(
    file: &[u8],
    alias: Option<&str>,
    store_password: &str,
    key_password: Option<&str>,
) -> Result<Box<dyn Signer>, ExportError> {
    let entries = read_store(file, store_password)?;
    let entry = choose(&entries, alias)?;
    let cert_info = cert::parse(&entry.certs[0])
        .map_err(|e| bad_file(&t!(ExportKeyWhyCertDamaged, error = e.to_string())))?;
    if cert_info.key_algorithm != cert::RSA_ENCRYPTION {
        return Err(not_rsa(&cert_info.algorithm_name()));
    }
    let pkcs8 = decrypt(entry, store_password, key_password)?;
    let algorithm = pkcs8_algorithm(&pkcs8).map_err(|_| wrong_password())?;
    if algorithm != cert::RSA_ENCRYPTION {
        return Err(not_rsa(&cert::algorithm_name(&algorithm)));
    }
    // A wrong password whose padding happened to check out gives garbage here.
    let key = rsa::PrivateKey::from_pkcs8_der(&pkcs8).map_err(|_| wrong_password())?;
    let public = rsa::PublicKey::from_public_key_der(&cert_info.spki)
        .map_err(|e| bad_file(&t!(ExportKeyWhyCertKey, error = e.to_string())))?;
    if public != key.to_public_key() {
        return Err(bad_file(&t!(ExportKeyWhyNotMatch, alias = &entry.alias)));
    }
    if cert_info.bits < 2048 {
        return Err(ExportError::new(
            ErrorKind::UnsupportedKey,
            t!(
                ExportKeyTooSmall,
                alias = &entry.alias,
                bits = cert_info.bits
            ),
        )
        .hint(new_key_hint()));
    }
    Ok(Box::new(RsaSigner {
        key,
        cert: entry.certs[0].clone(),
    }))
}

fn not_rsa(algorithm: &str) -> ExportError {
    ExportError::new(
        ErrorKind::UnsupportedKey,
        t!(ExportKeyNotRsa, algorithm = algorithm),
    )
    .hint(new_key_hint())
}

/// The algorithm OID of a PKCS#8 PrivateKeyInfo.
fn pkcs8_algorithm(pkcs8: &[u8]) -> der::Result<String> {
    let info = Reader::new(pkcs8).expect(der::SEQUENCE, "PrivateKeyInfo")?;
    let mut r = info.reader();
    r.expect(der::INTEGER, "version")?;
    let alg = r.expect(der::SEQUENCE, "algorithm")?;
    alg.reader().oid("algorithm")
}

struct RsaSigner {
    key: rsa::PrivateKey,
    cert: Vec<u8>,
}

impl Signer for RsaSigner {
    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::RsaPkcs1Sha256
    }

    fn certificate_der(&self) -> &[u8] {
        &self.cert
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, ExportError> {
        self.key.pkcs1v15_sign::<sha2::Sha256>(data).map_err(|e| {
            ExportError::new(
                ErrorKind::Io,
                t!(ExportKeySignFailed, error = e.to_string()),
            )
        })
    }
}

/// Validity of new keys: about 27 years (Google Play needs keys valid past 2033).
pub const DEFAULT_DAYS: u32 = 10_000;
/// The validity range of new keys in days: at most about 100 years, so the end date always
/// fits the certificate's date format (years up to 9999).
pub const VALIDITY_DAYS: std::ops::RangeInclusive<u32> = 1..=36_500;
pub const KEY_BITS: usize = 2048;

/// Makes an RSA 2048 key with a self-signed certificate `CN=<name>` valid for `days` days and
/// returns it as a PKCS#12 file protected by `password` (the caller checks the password
/// rules). `days` must be in [`VALIDITY_DAYS`]. Takes a few seconds on a slow phone.
pub fn create_pkcs12(
    name: &str,
    alias: &str,
    password: &str,
    days: u32,
) -> Result<Vec<u8>, ExportError> {
    check_validity_days(i64::from(days))?;
    check_alias(alias).map_err(|e| ExportError::from_text(ErrorKind::BadProject, &e))?;
    let failed = |e: String| ExportError::new(ErrorKind::Io, t!(ExportKeyMakeFailed, error = e));
    let key = rsa::PrivateKey::new(&mut getrandom::SysRng, KEY_BITS)
        .map_err(|e| failed(e.to_string()))?;
    let name = name.trim();
    let name = if name.is_empty() { "Unknown" } else { name };
    let cert = cert::self_signed(&key, name, cert::now_seconds(), days).map_err(failed)?;
    let pkcs8 = key.to_pkcs8_der().map_err(|e| failed(e.to_string()))?;
    pkcs12::write(alias, pkcs8.as_bytes(), &cert, password, pkcs12::ITERATIONS).map_err(failed)
}

/// Is `days` a validity a new key may have ([`VALIDITY_DAYS`])?
pub fn check_validity_days(days: i64) -> Result<(), ExportError> {
    let (min, max) = (*VALIDITY_DAYS.start(), *VALIDITY_DAYS.end());
    if (i64::from(min)..=i64::from(max)).contains(&days) {
        return Ok(());
    }
    Err(
        ExportError::new(ErrorKind::BadProject, t!(ExportKeyDaysBad, days = days))
            .hint(t!(
                ExportKeyDaysHint,
                min = min,
                max = max,
                usual = DEFAULT_DAYS
            ))
            .hint(t!(ExportKeyDaysPlayHint)),
    )
}

/// Like [`create_pkcs12`] from an existing PKCS#8 key and certificate (tests, imports).
pub fn write_pkcs12(
    alias: &str,
    pkcs8: &[u8],
    cert: &[u8],
    password: &str,
) -> Result<Vec<u8>, ExportError> {
    pkcs12::write(alias, pkcs8, cert, password, pkcs12::ITERATIONS)
        .map_err(|e| ExportError::new(ErrorKind::Io, t!(ExportKeyWriteFailed, error = e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_never_shows_key_bytes() {
        let entry = StoreEntry {
            alias: "game".into(),
            certs: vec![],
            key: ProtectedKey::Plain(Zeroizing::new(vec![0x42; 4])),
        };
        let shown = format!("{entry:?}");
        assert!(shown.contains("Plain(..)"), "{shown}");
        assert!(!shown.contains("66"), "{shown}");
    }
}
