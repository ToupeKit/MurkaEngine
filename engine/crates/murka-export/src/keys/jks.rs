//! JKS keystores (magic `FEEDFEED`): old `keytool` and older Android Studio keys. Android itself
//! cannot read JKS, so this is the only way such a key works on the phone.
//!
//! Format: magic, version (1 or 2), entry count, entries, then a SHA-1 over
//! `password (UTF-16BE) || "Mighty Aphrodite" || everything before`. A private key entry holds
//! an `EncryptedPrivateKeyInfo` with Sun's key protector (OID 1.3.6.1.4.1.42.2.17.1.1): a
//! 20-byte salt, the PKCS#8 key XORed with a SHA-1 keystream of the password, and a SHA-1
//! check of password and key.

use zeroize::Zeroizing;

use super::pbe::Hash;
use super::{ProtectedKey, StoreEntry, bad_file, wrong_password};
use crate::der::{self, Reader};
use crate::{ErrorKind, ExportError};

pub const MAGIC: u32 = 0xfeed_feed;
pub const JCEKS_MAGIC: u32 = 0xcece_cece;
const KEY_PROTECTOR: &str = "1.3.6.1.4.1.42.2.17.1.1";
const PRIVATE_KEY_TAG: u32 = 1;
const TRUSTED_CERT_TAG: u32 = 2;

/// More entries than any real keystore: a guard against damaged counts.
const MAX_ENTRIES: u32 = 10_000;

struct Input<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ExportError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len());
        let Some(end) = end else {
            return Err(bad_file("the JKS file is cut short"));
        };
        let s = &self.data[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn u16(&mut self) -> Result<u16, ExportError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, ExportError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Java's modified UTF-8 (`DataOutput.writeUTF`); aliases are plain text in practice.
    fn utf(&mut self) -> Result<String, ExportError> {
        let len = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    fn cert(&mut self, version: u32) -> Result<Vec<u8>, ExportError> {
        if version == 2 {
            let kind = self.utf()?;
            if kind != "X.509" {
                return Err(bad_file(&format!("a certificate of type {kind}")));
            }
        }
        let len = self.u32()? as usize;
        Ok(self.take(len)?.to_vec())
    }
}

/// The password as the JKS hashes use it: each UTF-16 unit as two big-endian bytes.
fn password_bytes(password: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(der::utf16be(password))
}

/// Reads the keys of a JKS file and checks its integrity hash with `password`.
pub(crate) fn read(file: &[u8], password: &str) -> Result<Vec<StoreEntry>, ExportError> {
    if file.len() < 32 {
        return Err(bad_file("the JKS file is cut short"));
    }
    let (body, digest) = file.split_at(file.len() - 20);
    let expected = Hash::Sha1.digest(&[&password_bytes(password), b"Mighty Aphrodite", body]);
    if expected != digest {
        return Err(wrong_password());
    }
    let mut input = Input { data: body, at: 0 };
    if input.u32()? != MAGIC {
        return Err(bad_file("not a JKS file"));
    }
    let version = input.u32()?;
    if version != 1 && version != 2 {
        return Err(bad_file(&format!("JKS version {version}")));
    }
    let count = input.u32()?;
    if count > MAX_ENTRIES {
        return Err(bad_file("too many entries"));
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let tag = input.u32()?;
        let alias = input.utf()?;
        input.take(8)?; // creation time
        match tag {
            PRIVATE_KEY_TAG => {
                let len = input.u32()? as usize;
                let protected = input.take(len)?.to_vec();
                let chain = input.u32()?;
                if chain > MAX_ENTRIES {
                    return Err(bad_file("too many certificates"));
                }
                let mut certs = Vec::new();
                for _ in 0..chain {
                    certs.push(input.cert(version)?);
                }
                if !certs.is_empty() {
                    entries.push(StoreEntry {
                        alias,
                        certs,
                        key: ProtectedKey::Jks(protected),
                    });
                }
            }
            TRUSTED_CERT_TAG => {
                input.cert(version)?;
            }
            other => return Err(bad_file(&format!("an entry of type {other}"))),
        }
    }
    Ok(entries)
}

/// Opens a key protected by Sun's key protector. `Ok(None)`: the password is not this key's.
pub(crate) fn decrypt_key(
    protected: &[u8],
    password: &str,
) -> Result<Option<Zeroizing<Vec<u8>>>, ExportError> {
    let malformed = |e: der::DerError| bad_file(&format!("its key is damaged ({e})"));
    let info = Reader::new(protected)
        .expect(der::SEQUENCE, "EncryptedPrivateKeyInfo")
        .map_err(malformed)?;
    let mut r = info.reader();
    let alg = r.expect(der::SEQUENCE, "algorithm").map_err(malformed)?;
    let oid = alg.reader().oid("algorithm").map_err(malformed)?;
    if oid != KEY_PROTECTOR {
        return Err(ExportError::new(
            ErrorKind::UnsupportedKey,
            format!("this JKS key is protected with {oid}, which MurkaEngine cannot read"),
        )
        .hint(
            "hint: convert it on a computer: keytool -importkeystore -srckeystore old.jks \
             -destkeystore new.p12 -deststoretype pkcs12",
        ));
    }
    let data = r.octets("encrypted key").map_err(malformed)?;
    if data.len() < 40 {
        return Err(bad_file("its key is too short"));
    }
    let (salt, rest) = data.split_at(20);
    let (encrypted, check) = rest.split_at(rest.len() - 20);
    let pw = password_bytes(password);
    let mut plain = Zeroizing::new(Vec::with_capacity(encrypted.len()));
    let mut digest = salt.to_vec();
    for chunk in encrypted.chunks(20) {
        digest = Hash::Sha1.digest(&[&pw, &digest]);
        plain.extend(chunk.iter().zip(&digest).map(|(c, k)| c ^ k));
    }
    if Hash::Sha1.digest(&[&pw, &plain]) != check {
        return Ok(None);
    }
    Ok(Some(plain))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{inspect, open_signer};

    /// Sun's key protector, the inverse of [`decrypt_key`].
    fn protect(pkcs8: &[u8], password: &str) -> Vec<u8> {
        let pw = password_bytes(password);
        let salt = [7u8; 20];
        let mut out = salt.to_vec();
        let mut digest = salt.to_vec();
        for chunk in pkcs8.chunks(20) {
            digest = Hash::Sha1.digest(&[&pw, &digest]);
            out.extend(chunk.iter().zip(&digest).map(|(c, k)| c ^ k));
        }
        out.extend(Hash::Sha1.digest(&[&pw, pkcs8]));
        der::seq(&[
            &der::seq(&[&der::oid(KEY_PROTECTOR), &der::null()]),
            &der::octets(&out),
        ])
    }

    fn utf(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u16).to_be_bytes());
        out.extend(s.as_bytes());
    }

    /// A JKS with one key (`key_password`) and one trusted certificate.
    fn jks(store_password: &str, key_password: &str) -> Vec<u8> {
        let p12 = crate::keys::create_pkcs12("Jks Test", "x", "pass-123", 30).unwrap();
        let entry = crate::keys::pkcs12::read(&p12, "pass-123")
            .unwrap()
            .remove(0);
        let ProtectedKey::Pbe { algorithm, data } = &entry.key else {
            panic!("shrouded")
        };
        let pkcs8 = crate::keys::pkcs12::decrypt_key(algorithm, data, "pass-123").unwrap();
        let cert = &entry.certs[0];
        let mut out = Vec::new();
        out.extend(MAGIC.to_be_bytes());
        out.extend(2u32.to_be_bytes());
        out.extend(2u32.to_be_bytes());
        out.extend(PRIVATE_KEY_TAG.to_be_bytes());
        utf(&mut out, "mykey");
        out.extend(0u64.to_be_bytes());
        let protected = protect(&pkcs8, key_password);
        out.extend((protected.len() as u32).to_be_bytes());
        out.extend(protected);
        out.extend(1u32.to_be_bytes());
        utf(&mut out, "X.509");
        out.extend((cert.len() as u32).to_be_bytes());
        out.extend(cert);
        out.extend(TRUSTED_CERT_TAG.to_be_bytes());
        utf(&mut out, "ca");
        out.extend(0u64.to_be_bytes());
        utf(&mut out, "X.509");
        out.extend((cert.len() as u32).to_be_bytes());
        out.extend(cert);
        let digest =
            Hash::Sha1.digest(&[&password_bytes(store_password), b"Mighty Aphrodite", &out]);
        out.extend(digest);
        out
    }

    #[test]
    fn reads_jks_keys_and_their_passwords() {
        let file = jks("store-pw", "store-pw");
        let infos = inspect(&file, "store-pw").unwrap();
        assert_eq!(infos.len(), 1, "the trusted certificate is not a key");
        assert_eq!((infos[0].alias.as_str(), infos[0].bits), ("mykey", 2048));
        assert!(open_signer(&file, None, "store-pw", None).is_ok());
        assert_eq!(
            inspect(&file, "nope").unwrap_err().kind,
            ErrorKind::WrongPassword
        );

        let file = jks("store-pw", "key-pw");
        let e = open_signer(&file, None, "store-pw", None).unwrap_err();
        assert_eq!(e.kind, ErrorKind::KeyPasswordNeeded);
        assert!(e.to_string().contains("MURKA_KEY_PASSWORD"), "{e}");
        assert!(open_signer(&file, None, "store-pw", Some("key-pw")).is_ok());
        let e = open_signer(&file, None, "store-pw", Some("bad")).unwrap_err();
        assert_eq!(e.kind, ErrorKind::WrongPassword);
        // Cut short: an error, not a panic.
        assert!(inspect(&file[..file.len() / 2], "store-pw").is_err());
    }
}
