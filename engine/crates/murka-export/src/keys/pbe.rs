//! Password-based encryption and MACs of keystores: PBES2 (PBKDF2 + AES/3DES-CBC), the legacy
//! PKCS#12 PBE schemes (SHA-1 key derivation + 3DES or RC2), and the PKCS#12 MAC.

use aes::{Aes128, Aes192, Aes256};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, InnerIvInit, KeyInit};
use des::{TdesEde2, TdesEde3};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};
use zeroize::Zeroizing;

use crate::der::{self, Reader, Tlv};

pub const PBES2: &str = "1.2.840.113549.1.5.13";
pub const PBKDF2: &str = "1.2.840.113549.1.5.12";
pub const PBMAC1: &str = "1.2.840.113549.1.5.14";
pub const HMAC_SHA1: &str = "1.2.840.113549.2.7";
pub const HMAC_SHA224: &str = "1.2.840.113549.2.8";
pub const HMAC_SHA256: &str = "1.2.840.113549.2.9";
pub const HMAC_SHA384: &str = "1.2.840.113549.2.10";
pub const HMAC_SHA512: &str = "1.2.840.113549.2.11";
pub const AES128_CBC: &str = "2.16.840.1.101.3.4.1.2";
pub const AES192_CBC: &str = "2.16.840.1.101.3.4.1.22";
pub const AES256_CBC: &str = "2.16.840.1.101.3.4.1.42";
pub const DES_EDE3_CBC: &str = "1.2.840.113549.3.7";
pub const PBE_SHA1_RC2_128: &str = "1.2.840.113549.1.12.1.5";
pub const PBE_SHA1_RC2_40: &str = "1.2.840.113549.1.12.1.6";
pub const PBE_SHA1_3DES: &str = "1.2.840.113549.1.12.1.3";
pub const PBE_SHA1_2DES: &str = "1.2.840.113549.1.12.1.4";
pub const SHA1: &str = "1.3.14.3.2.26";
pub const SHA224: &str = "2.16.840.1.101.3.4.2.4";
pub const SHA256: &str = "2.16.840.1.101.3.4.2.1";
pub const SHA384: &str = "2.16.840.1.101.3.4.2.2";
pub const SHA512: &str = "2.16.840.1.101.3.4.2.3";

/// More iterations than any real keystore uses: a guard against files made to hang us.
const MAX_ITERATIONS: u64 = 10_000_000;

/// Why something could not be decrypted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PbeError {
    /// The padding did not check out: almost always a wrong password.
    WrongPassword,
    Unsupported(String),
    Malformed(String),
}

impl From<der::DerError> for PbeError {
    fn from(e: der::DerError) -> Self {
        PbeError::Malformed(e.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn from_digest_oid(oid: &str) -> Option<Hash> {
        Some(match oid {
            SHA1 => Hash::Sha1,
            SHA224 => Hash::Sha224,
            SHA256 => Hash::Sha256,
            SHA384 => Hash::Sha384,
            SHA512 => Hash::Sha512,
            _ => return None,
        })
    }

    pub fn from_hmac_oid(oid: &str) -> Option<Hash> {
        Some(match oid {
            HMAC_SHA1 => Hash::Sha1,
            HMAC_SHA224 => Hash::Sha224,
            HMAC_SHA256 => Hash::Sha256,
            HMAC_SHA384 => Hash::Sha384,
            HMAC_SHA512 => Hash::Sha512,
            _ => return None,
        })
    }

    pub fn output_len(self) -> usize {
        match self {
            Hash::Sha1 => 20,
            Hash::Sha224 => 28,
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }

    fn block_len(self) -> usize {
        match self {
            Hash::Sha1 | Hash::Sha224 | Hash::Sha256 => 64,
            Hash::Sha384 | Hash::Sha512 => 128,
        }
    }

    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            for p in parts {
                d.update(p);
            }
            d.finalize().to_vec()
        }
        match self {
            Hash::Sha1 => run::<Sha1>(parts),
            Hash::Sha224 => run::<Sha224>(parts),
            Hash::Sha256 => run::<Sha256>(parts),
            Hash::Sha384 => run::<Sha384>(parts),
            Hash::Sha512 => run::<Sha512>(parts),
        }
    }

    pub fn hmac(self, key: &[u8], data: &[u8]) -> Vec<u8> {
        macro_rules! mac {
            ($d:ty) => {{
                // HMAC takes keys of any length.
                let mut m = <Hmac<$d> as KeyInit>::new_from_slice(key)
                    .unwrap_or_else(|_| unreachable!("HMAC accepts any key length"));
                m.update(data);
                m.finalize().into_bytes().to_vec()
            }};
        }
        match self {
            Hash::Sha1 => mac!(Sha1),
            Hash::Sha224 => mac!(Sha224),
            Hash::Sha256 => mac!(Sha256),
            Hash::Sha384 => mac!(Sha384),
            Hash::Sha512 => mac!(Sha512),
        }
    }

    pub fn pbkdf2(self, password: &[u8], salt: &[u8], rounds: u32, out: &mut [u8]) {
        match self {
            Hash::Sha1 => pbkdf2::pbkdf2_hmac::<Sha1>(password, salt, rounds, out),
            Hash::Sha224 => pbkdf2::pbkdf2_hmac::<Sha224>(password, salt, rounds, out),
            Hash::Sha256 => pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, rounds, out),
            Hash::Sha384 => pbkdf2::pbkdf2_hmac::<Sha384>(password, salt, rounds, out),
            Hash::Sha512 => pbkdf2::pbkdf2_hmac::<Sha512>(password, salt, rounds, out),
        }
    }
}

/// The PKCS#12 password: UTF-16BE with a terminating zero character (RFC 7292 B.1).
pub fn bmp_password(password: &str) -> Zeroizing<Vec<u8>> {
    let mut out = der::utf16be(password);
    out.extend_from_slice(&[0, 0]);
    Zeroizing::new(out)
}

/// The PKCS#12 key derivation (RFC 7292 Appendix B.2). `id` 1 = key, 2 = IV, 3 = MAC key.
pub fn pkcs12_kdf(
    hash: Hash,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    id: u8,
    len: usize,
) -> Zeroizing<Vec<u8>> {
    let u = hash.output_len();
    let v = hash.block_len();
    let fill = |src: &[u8]| -> Vec<u8> {
        if src.is_empty() {
            return Vec::new();
        }
        let n = v * src.len().div_ceil(v);
        (0..n).map(|i| src[i % src.len()]).collect()
    };
    let d = vec![id; v];
    let mut i_block = fill(salt);
    i_block.extend(fill(password));
    let mut i_block = Zeroizing::new(i_block);
    let mut out = Zeroizing::new(Vec::with_capacity(len + u));
    while out.len() < len {
        let mut a = hash.digest(&[&d, &i_block]);
        for _ in 1..iterations.max(1) {
            a = hash.digest(&[&a]);
        }
        out.extend_from_slice(&a);
        if out.len() >= len {
            break;
        }
        let b: Vec<u8> = (0..v).map(|k| a[k % u]).collect();
        for chunk in i_block.chunks_mut(v) {
            // chunk = (chunk + b + 1) mod 2^(8v), big-endian.
            let mut carry = 1u16;
            for k in (0..v).rev() {
                let sum = chunk[k] as u16 + b[k] as u16 + carry;
                chunk[k] = sum as u8;
                carry = sum >> 8;
            }
        }
    }
    out.truncate(len);
    out
}

fn iterations(value: u64) -> Result<u32, PbeError> {
    if value == 0 || value > MAX_ITERATIONS {
        return Err(PbeError::Unsupported(format!(
            "{value} key derivation iterations"
        )));
    }
    Ok(value as u32)
}

macro_rules! cbc_decrypt {
    ($cipher:expr, $iv:expr, $data:expr) => {{
        let mode = cbc::Decryptor::inner_iv_slice_init($cipher, $iv)
            .map_err(|_| PbeError::Malformed("bad IV length".into()))?;
        mode.decrypt_padded_vec::<Pkcs7>($data)
            .map(Zeroizing::new)
            .map_err(|_| PbeError::WrongPassword)
    }};
}

fn key_err<E>(_: E) -> PbeError {
    PbeError::Malformed("bad key length".into())
}

/// Decrypts with a block cipher in CBC mode named by its OID.
fn decrypt_cbc(
    cipher: &str,
    key: &[u8],
    iv: &[u8],
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>, PbeError> {
    match cipher {
        AES128_CBC => cbc_decrypt!(Aes128::new_from_slice(key).map_err(key_err)?, iv, data),
        AES192_CBC => cbc_decrypt!(Aes192::new_from_slice(key).map_err(key_err)?, iv, data),
        AES256_CBC => cbc_decrypt!(Aes256::new_from_slice(key).map_err(key_err)?, iv, data),
        DES_EDE3_CBC | PBE_SHA1_3DES => {
            cbc_decrypt!(TdesEde3::new_from_slice(key).map_err(key_err)?, iv, data)
        }
        PBE_SHA1_2DES => cbc_decrypt!(TdesEde2::new_from_slice(key).map_err(key_err)?, iv, data),
        PBE_SHA1_RC2_40 | PBE_SHA1_RC2_128 => {
            let bits = key.len() * 8;
            cbc_decrypt!(rc2::Rc2::new_with_eff_key_len(key, bits), iv, data)
        }
        other => Err(PbeError::Unsupported(format!("cipher {other}"))),
    }
}

/// Key length of a PBES2 cipher.
fn pbes2_key_len(cipher: &str) -> Option<usize> {
    Some(match cipher {
        AES128_CBC => 16,
        AES192_CBC => 24,
        AES256_CBC => 32,
        DES_EDE3_CBC => 24,
        _ => return None,
    })
}

/// Decrypts `data` encrypted with the algorithm `alg` (an AlgorithmIdentifier) and
/// `password`.
pub fn decrypt(alg: &Tlv, password: &str, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, PbeError> {
    let mut r = alg.reader();
    let oid = r.oid("encryption algorithm")?;
    match oid.as_str() {
        PBES2 => {
            let params = r.expect(der::SEQUENCE, "PBES2 parameters")?;
            let mut p = params.reader();
            let kdf = p.expect(der::SEQUENCE, "key derivation")?;
            let scheme = p.expect(der::SEQUENCE, "encryption scheme")?;
            let mut k = kdf.reader();
            let kdf_oid = k.oid("key derivation")?;
            if kdf_oid != PBKDF2 {
                return Err(PbeError::Unsupported(format!("key derivation {kdf_oid}")));
            }
            let (salt, rounds, key_len, prf) = pbkdf2_params(&k.expect(der::SEQUENCE, "PBKDF2")?)?;
            let mut s = scheme.reader();
            let cipher = s.oid("cipher")?;
            let iv = s.octets("IV")?;
            let len = key_len
                .or_else(|| pbes2_key_len(&cipher))
                .ok_or_else(|| PbeError::Unsupported(format!("cipher {cipher}")))?;
            let mut key = Zeroizing::new(vec![0u8; len]);
            prf.pbkdf2(password.as_bytes(), salt, rounds, &mut key);
            decrypt_cbc(&cipher, &key, iv, data)
        }
        PBE_SHA1_3DES | PBE_SHA1_2DES | PBE_SHA1_RC2_40 | PBE_SHA1_RC2_128 => {
            let params = r.expect(der::SEQUENCE, "PBE parameters")?;
            let mut p = params.reader();
            let salt = p.octets("salt")?;
            let rounds = iterations(p.small_uint("iterations")?)?;
            let key_len = match oid.as_str() {
                PBE_SHA1_3DES => 24,
                PBE_SHA1_2DES => 16,
                PBE_SHA1_RC2_40 => 5,
                _ => 16,
            };
            let pw = bmp_password(password);
            let key = pkcs12_kdf(Hash::Sha1, &pw, salt, rounds, 1, key_len);
            let iv = pkcs12_kdf(Hash::Sha1, &pw, salt, rounds, 2, 8);
            decrypt_cbc(&oid, &key, &iv, data)
        }
        other => Err(PbeError::Unsupported(format!("encryption {other}"))),
    }
}

/// The fields of a PBKDF2-params SEQUENCE: salt, iterations, key length and PRF.
pub type Pbkdf2Params<'a> = (&'a [u8], u32, Option<usize>, Hash);

pub fn pbkdf2_params<'a>(params: &Tlv<'a>) -> Result<Pbkdf2Params<'a>, PbeError> {
    let mut k = params.reader();
    let salt = k.octets("PBKDF2 salt")?;
    let rounds = iterations(k.small_uint("PBKDF2 iterations")?)?;
    let key_len = match k.optional(der::INTEGER)? {
        Some(t) => Some(der::uint_value(t.body, "key length")? as usize),
        None => None,
    };
    let prf = match k.optional(der::SEQUENCE)? {
        Some(t) => {
            let oid = t.reader().oid("PRF")?;
            Hash::from_hmac_oid(&oid).ok_or_else(|| PbeError::Unsupported(format!("PRF {oid}")))?
        }
        None => Hash::Sha1,
    };
    if key_len.is_some_and(|l| l == 0 || l > 64) {
        return Err(PbeError::Malformed("bad key length".into()));
    }
    Ok((salt, rounds, key_len, prf))
}

/// Encryption parameters of new files: PBES2 with PBKDF2-HMAC-SHA256 and AES-256-CBC.
pub struct Pbes2 {
    pub salt: [u8; 16],
    pub iv: [u8; 16],
    pub iterations: u32,
}

impl Pbes2 {
    pub fn random(iterations: u32) -> Result<Pbes2, getrandom::Error> {
        let mut salt = [0u8; 16];
        let mut iv = [0u8; 16];
        getrandom::fill(&mut salt)?;
        getrandom::fill(&mut iv)?;
        Ok(Pbes2 {
            salt,
            iv,
            iterations,
        })
    }

    /// The AlgorithmIdentifier.
    pub fn algorithm(&self) -> Vec<u8> {
        der::seq(&[
            &der::oid(PBES2),
            &der::seq(&[
                &der::seq(&[
                    &der::oid(PBKDF2),
                    &der::seq(&[
                        &der::octets(&self.salt),
                        &der::uint(self.iterations as u64),
                        &der::seq(&[&der::oid(HMAC_SHA256), &der::null()]),
                    ]),
                ]),
                &der::seq(&[&der::oid(AES256_CBC), &der::octets(&self.iv)]),
            ]),
        ])
    }

    pub fn encrypt(&self, password: &str, data: &[u8]) -> Vec<u8> {
        let mut key = Zeroizing::new([0u8; 32]);
        Hash::Sha256.pbkdf2(
            password.as_bytes(),
            &self.salt,
            self.iterations,
            &mut key[..],
        );
        let cipher = Aes256::new_from_slice(&key[..])
            .unwrap_or_else(|_| unreachable!("a 32-byte key fits AES-256"));
        cbc::Encryptor::inner_iv_slice_init(cipher, &self.iv)
            .unwrap_or_else(|_| unreachable!("a 16-byte IV fits AES"))
            .encrypt_padded_vec::<Pkcs7>(data)
    }
}

/// Reads a DigestInfo-like `SEQUENCE { AlgorithmIdentifier, OCTET STRING }`.
pub fn digest_info<'a>(tlv: &Tlv<'a>) -> Result<(String, &'a [u8]), PbeError> {
    let mut r: Reader<'a> = tlv.reader();
    let alg = r.expect(der::SEQUENCE, "digest algorithm")?;
    let oid = alg.reader().oid("digest algorithm")?;
    let value = r.octets("digest")?;
    Ok((oid, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// OpenSSL's PKCS12_key_gen_uni for password "smeg", salt 0A58CF64530D823F, 1 iteration,
    /// id 1, 24 bytes (a test vector from the BouncyCastle/OpenSSL test suites).
    #[test]
    fn pkcs12_kdf_matches_a_known_vector() {
        let salt = [0x0a, 0x58, 0xcf, 0x64, 0x53, 0x0d, 0x82, 0x3f];
        let key = pkcs12_kdf(Hash::Sha1, &bmp_password("smeg"), &salt, 1, 1, 24);
        assert_eq!(
            crate::hex(&key),
            "8aaae6297b6cb04642ab5b077851284eb7128f1a2a7fbca3"
        );
        let iv = pkcs12_kdf(Hash::Sha1, &bmp_password("smeg"), &salt, 1, 2, 8);
        assert_eq!(crate::hex(&iv), "79993dfe048d3b76");
    }

    #[test]
    fn pbes2_round_trip_and_wrong_password() {
        let p = Pbes2 {
            salt: [1; 16],
            iv: [2; 16],
            iterations: 10,
        };
        let enc = p.encrypt("secret", b"hello key");
        let alg = p.algorithm();
        let tlv = Reader::new(&alg).next().unwrap();
        assert_eq!(&decrypt(&tlv, "secret", &enc).unwrap()[..], b"hello key");
        // A wrong password almost always breaks the padding; rarely the padding survives and
        // the plaintext is garbage, which callers catch when parsing.
        match decrypt(&tlv, "Secret", &enc) {
            Err(PbeError::WrongPassword) => {}
            Ok(plain) => assert_ne!(&plain[..], b"hello key"),
            Err(e) => panic!("{e:?}"),
        }
    }
}
