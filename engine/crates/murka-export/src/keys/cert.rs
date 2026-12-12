//! X.509 certificates: what export shows about one, and self-signed certificates for new keys.

use std::time::{SystemTime, UNIX_EPOCH};

use rsa::pkcs8::EncodePublicKey;
use rsa::traits::PublicKeyParts;

use crate::der::{self, Reader};

pub const RSA_ENCRYPTION: &str = "1.2.840.113549.1.1.1";
pub const EC_PUBLIC_KEY: &str = "1.2.840.10045.2.1";
pub const DSA: &str = "1.2.840.10040.4.1";
pub const ED25519: &str = "1.3.101.112";
pub const SHA256_WITH_RSA: &str = "1.2.840.113549.1.1.11";
const COMMON_NAME: &str = "2.5.4.3";
const SUBJECT_KEY_ID: &str = "2.5.29.14";

/// The parts of a certificate export uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertInfo {
    /// `CN=Name, O=Studio` (the usual attribute names; others as dotted OIDs).
    pub subject: String,
    /// `YYYY-MM-DD`.
    pub not_after: String,
    /// The SubjectPublicKeyInfo, DER.
    pub spki: Vec<u8>,
    /// The public key algorithm OID.
    pub key_algorithm: String,
    /// Modulus bits for RSA keys, 0 otherwise.
    pub bits: u32,
}

impl CertInfo {
    /// A short name of the key algorithm (`RSA`, `EC`, ...).
    pub fn algorithm_name(&self) -> String {
        algorithm_name(&self.key_algorithm)
    }
}

pub fn algorithm_name(oid: &str) -> String {
    match oid {
        RSA_ENCRYPTION => "RSA".into(),
        EC_PUBLIC_KEY => "EC".into(),
        DSA => "DSA".into(),
        ED25519 => "Ed25519".into(),
        other => other.into(),
    }
}

pub fn parse(cert: &[u8]) -> der::Result<CertInfo> {
    let mut outer = Reader::new(cert);
    let certificate = outer.expect(der::SEQUENCE, "certificate")?;
    let mut c = certificate.reader();
    let tbs = c.expect(der::SEQUENCE, "TBSCertificate")?;
    let mut t = tbs.reader();
    t.optional(der::CONTEXT_0)?; // version
    t.expect(der::INTEGER, "serial number")?;
    t.expect(der::SEQUENCE, "signature algorithm")?;
    t.expect(der::SEQUENCE, "issuer")?;
    let validity = t.expect(der::SEQUENCE, "validity")?;
    let subject = t.expect(der::SEQUENCE, "subject")?;
    let spki = t.expect(der::SEQUENCE, "public key")?;
    let mut v = validity.reader();
    v.next()?;
    let not_after = time_to_date(&v.next()?)?;
    let mut s = spki.reader();
    let alg = s.expect(der::SEQUENCE, "public key algorithm")?;
    let key_algorithm = alg.reader().oid("public key algorithm")?;
    let key_bits = s.expect(der::BIT_STRING, "public key")?;
    let bits = if key_algorithm == RSA_ENCRYPTION {
        let body = key_bits.body.get(1..).unwrap_or_default();
        let rsa_key = Reader::new(body).expect(der::SEQUENCE, "RSA public key")?;
        der::bit_length(rsa_key.reader().expect(der::INTEGER, "modulus")?.body)
    } else {
        0
    };
    Ok(CertInfo {
        subject: name_to_string(subject.body)?,
        not_after,
        spki: spki.raw.to_vec(),
        key_algorithm,
        bits,
    })
}

fn attribute_name(oid: &str) -> String {
    match oid {
        "2.5.4.3" => "CN".into(),
        "2.5.4.6" => "C".into(),
        "2.5.4.7" => "L".into(),
        "2.5.4.8" => "ST".into(),
        "2.5.4.10" => "O".into(),
        "2.5.4.11" => "OU".into(),
        "1.2.840.113549.1.9.1" => "E".into(),
        other => other.into(),
    }
}

/// `CN=..., O=...` in the order of the certificate (the way `keytool -list -v` prints it).
fn name_to_string(rdns: &[u8]) -> der::Result<String> {
    let mut parts = Vec::new();
    let mut r = Reader::new(rdns);
    while !r.is_empty() {
        let set = r.expect(der::SET, "name part")?;
        let mut s = set.reader();
        while !s.is_empty() {
            let atv = s.expect(der::SEQUENCE, "name attribute")?;
            let mut a = atv.reader();
            let oid = a.oid("name attribute")?;
            let value = der::string_value(&a.next()?).unwrap_or_else(|_| "?".into());
            parts.push(format!("{}={value}", attribute_name(&oid)));
        }
    }
    // keytool prints the most specific part first, the reverse of the DER order.
    parts.reverse();
    Ok(parts.join(", "))
}

fn time_to_date(tlv: &der::Tlv) -> der::Result<String> {
    let text = String::from_utf8_lossy(tlv.body);
    let digits = |s: &str| s.len() >= 2 && s.bytes().all(|b| b.is_ascii_digit());
    match tlv.tag {
        der::UTC_TIME if text.len() >= 6 && digits(&text[..6]) => {
            let yy: u32 = text[..2].parse().unwrap_or(0);
            let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
            Ok(format!("{year}-{}-{}", &text[2..4], &text[4..6]))
        }
        der::GENERALIZED_TIME if text.len() >= 8 && digits(&text[..8]) => {
            Ok(format!("{}-{}-{}", &text[..4], &text[4..6], &text[6..8]))
        }
        _ => Err(der::DerError("bad certificate time".into())),
    }
}

/// Days since 1970-01-01 → (year, month, day) (H. Hinnant's civil-from-days).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// UTCTime before 2050, GeneralizedTime from 2050 (RFC 5280 §4.1.2.5).
fn time(seconds: i64) -> Vec<u8> {
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if (1950..2050).contains(&y) {
        let text = format!("{:02}{m:02}{d:02}{hh:02}{mm:02}{ss:02}Z", y % 100);
        der::tlv(der::UTC_TIME, text.as_bytes())
    } else {
        let text = format!("{y:04}{m:02}{d:02}{hh:02}{mm:02}{ss:02}Z");
        der::tlv(der::GENERALIZED_TIME, text.as_bytes())
    }
}

pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `CN=<name>` as a DER Name.
fn common_name(name: &str) -> Vec<u8> {
    der::seq(&[&der::set_of(&[&der::seq(&[
        &der::oid(COMMON_NAME),
        &der::tlv(der::UTF8_STRING, name.as_bytes()),
    ])])])
}

/// A self-signed X.509 v3 certificate for `key`: subject and issuer `CN=<name>`, valid from
/// `now` for `days` days, SHA-256 with RSA.
pub fn self_signed(
    key: &rsa::PrivateKey,
    name: &str,
    now: i64,
    days: u32,
) -> Result<Vec<u8>, String> {
    let end = now + i64::from(days) * 86_400;
    // GeneralizedTime has four year digits.
    if civil_from_days(end.div_euclid(86_400)).0 > 9999 {
        return Err(format!("{days} days end past the year 9999"));
    }
    let public = key.to_public_key();
    let spki = public
        .to_public_key_der()
        .map_err(|e| format!("cannot encode the public key: {e}"))?;
    let mut serial = [0u8; 16];
    getrandom::fill(&mut serial).map_err(|e| format!("no randomness: {e}"))?;
    serial[0] &= 0x7f;
    serial[0] |= 0x01; // positive and never shortened to fewer bytes
    let algorithm = der::seq(&[&der::oid(SHA256_WITH_RSA), &der::null()]);
    let dn = common_name(name);
    let key_id = crate::keys::pbe::Hash::Sha1.digest(&[&public.n_bytes()]);
    let extensions = der::tlv(
        der::CONTEXT_3,
        &der::seq(&[&der::seq(&[
            &der::oid(SUBJECT_KEY_ID),
            &der::octets(&der::octets(&key_id)),
        ])]),
    );
    let tbs = der::seq(&[
        &der::explicit0(&der::uint(2)),
        &der::uint_bytes(&serial),
        &algorithm,
        &dn,
        &der::seq(&[&time(now), &time(end)]),
        &dn,
        spki.as_bytes(),
        &extensions,
    ]);
    let signature = key
        .pkcs1v15_sign::<sha2::Sha256>(&tbs)
        .map_err(|e| format!("cannot sign the certificate: {e}"))?;
    Ok(der::seq(&[&tbs, &algorithm, &der::bits(&signature)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 2054-04-17, past the UTCTime range.
        let t = time(2_660_000_000);
        assert_eq!(t[0], der::GENERALIZED_TIME);
        assert_eq!(&t[2..10], b"20540417");
        let t = time(1_700_000_000);
        assert_eq!((t[0], &t[2..]), (der::UTC_TIME, &b"231114221320Z"[..]));
    }
}
