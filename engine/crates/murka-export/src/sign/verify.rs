//! A verifier of APK Signature Scheme v2 and v3 (tests and `murka apk-check`): content
//! digests, signatures (RSA PKCS#1 v1.5 SHA-256, the scheme export signs with), certificates
//! and the v2 → v3 stripping protection.

use std::io::{Read, Seek, SeekFrom};

use rsa::pkcs8::DecodePublicKey;

use super::{
    BLOCK_MAGIC, ChunkDigest, STRIPPING_PROTECTION_ID, V2_BLOCK_ID, V3_BLOCK_ID, V3_SCHEME_ID,
};
use crate::keys::{cert, sha256};
use crate::zip::{EOCD_LEN, find_eocd, u32_at};
use crate::{Progress, hex};

/// What a valid signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub v2: bool,
    pub v3: bool,
    /// The signer's certificate (DER) and its SHA-256.
    pub cert: Vec<u8>,
    pub cert_sha256: [u8; 32],
    /// The v3 signer's SDK range.
    pub v3_sdk: Option<(u32, u32)>,
}

/// Reads length-prefixed values.
struct Lp<'a> {
    data: &'a [u8],
}

impl<'a> Lp<'a> {
    fn u32(&mut self) -> Result<u32, String> {
        if self.data.len() < 4 {
            return Err("signature block cut short".into());
        }
        let v = u32_at(self.data, 0);
        self.data = &self.data[4..];
        Ok(v)
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        if self.data.len() < len {
            return Err("signature block cut short".into());
        }
        let (v, rest) = self.data.split_at(len);
        self.data = rest;
        Ok(v)
    }

    fn items(mut self) -> Result<Vec<&'a [u8]>, String> {
        let mut out = Vec::new();
        while !self.data.is_empty() {
            out.push(self.bytes()?);
        }
        Ok(out)
    }
}

struct SignerResult {
    cert: Vec<u8>,
    sdk: Option<(u32, u32)>,
    strip_attr: Option<u32>,
}

fn check_signer(signer: &[u8], v3: bool, digest: &[u8; 32]) -> Result<SignerResult, String> {
    let mut r = Lp { data: signer };
    let signed = r.bytes()?;
    let sdk = if v3 { Some((r.u32()?, r.u32()?)) } else { None };
    let signatures = Lp { data: r.bytes()? }.items()?;
    let public_key = r.bytes()?;
    let key = rsa::PublicKey::from_public_key_der(public_key).map_err(|e| {
        format!("the signer's public key is not an RSA key MurkaEngine can check ({e})")
    })?;

    let mut s = Lp { data: signed };
    let digests = Lp { data: s.bytes()? }.items()?;
    let certs = Lp { data: s.bytes()? }.items()?;
    let signed_sdk = if v3 { Some((s.u32()?, s.u32()?)) } else { None };
    let attrs = Lp { data: s.bytes()? }.items()?;
    if signed_sdk != sdk {
        return Err("the v3 SDK range differs inside and outside the signed data".into());
    }

    let mut checked = false;
    for sig in signatures {
        let mut sr = Lp { data: sig };
        let alg = sr.u32()?;
        let value = sr.bytes()?;
        if alg != 0x0103 {
            continue;
        }
        key.pkcs1v15_verify::<sha2::Sha256>(signed, value)
            .map_err(|_| "a signature does not match the signed data".to_owned())?;
        checked = true;
    }
    if !checked {
        return Err("no RSA PKCS#1 SHA-256 signature (algorithm 0x0103) to check".into());
    }
    let mut digest_ok = false;
    for d in digests {
        let mut dr = Lp { data: d };
        let alg = dr.u32()?;
        let value = dr.bytes()?;
        if alg == 0x0103 {
            if value != digest {
                return Err(format!(
                    "the contents changed after signing (digest {} instead of {})",
                    hex(value),
                    hex(digest)
                ));
            }
            digest_ok = true;
        }
    }
    if !digest_ok {
        return Err("no SHA-256 content digest".into());
    }
    let cert_der = certs.first().ok_or("no certificate")?.to_vec();
    let info = cert::parse(&cert_der).map_err(|e| format!("the certificate is damaged ({e})"))?;
    if info.spki != public_key {
        return Err("the public key is not the certificate's".into());
    }
    let mut strip_attr = None;
    for a in attrs {
        let mut ar = Lp { data: a };
        if ar.u32()? == STRIPPING_PROTECTION_ID {
            strip_attr = Some(ar.u32()?);
        }
    }
    Ok(SignerResult {
        cert: cert_der,
        sdk,
        strip_attr,
    })
}

fn only_signer(value: &[u8]) -> Result<&[u8], String> {
    let mut r = Lp { data: value };
    let signers = Lp { data: r.bytes()? }.items()?;
    match signers.as_slice() {
        [one] => Ok(one),
        [] => Err("no signer".into()),
        _ => Err("more than one signer (MurkaEngine checks single-signer APKs)".into()),
    }
}

/// Checks the v2/v3 signatures of an APK. `Err` explains the first problem.
pub fn verify_apk<R: Read + Seek>(file: &mut R) -> Result<Verified, String> {
    let io = |e: std::io::Error| format!("cannot read the APK: {e}");
    let len = file.seek(SeekFrom::End(0)).map_err(io)?;
    let tail_len = len.min(EOCD_LEN as u64 + 65_535);
    file.seek(SeekFrom::Start(len - tail_len)).map_err(io)?;
    let mut tail = vec![0u8; tail_len as usize];
    file.read_exact(&mut tail).map_err(io)?;
    let at = find_eocd(&tail).ok_or("not a ZIP/APK file")?;
    let mut eocd = tail[at..].to_vec();
    let eocd_offset = len - tail_len + at as u64;
    let cd_offset = u32_at(&eocd, 16) as u64;
    let cd_size = u32_at(&eocd, 12) as u64;
    if cd_offset + cd_size != eocd_offset {
        return Err("there are bytes between the central directory and its end record".into());
    }
    if cd_offset < 32 {
        return Err("not signed with APK Signature Scheme v2/v3 (no APK Signing Block)".into());
    }
    let mut footer = [0u8; 24];
    file.seek(SeekFrom::Start(cd_offset - 24)).map_err(io)?;
    file.read_exact(&mut footer).map_err(io)?;
    if &footer[8..] != BLOCK_MAGIC {
        return Err("not signed with APK Signature Scheme v2/v3 (no APK Signing Block)".into());
    }
    let size = u64::from_le_bytes(footer[..8].try_into().map_err(|_| "bad block size")?);
    if size < 24 || size > cd_offset - 8 || size > 64 << 20 {
        return Err("the APK Signing Block has a bad size".into());
    }
    let block_start = cd_offset - size - 8;
    let mut block = vec![0u8; (size + 8) as usize];
    file.seek(SeekFrom::Start(block_start)).map_err(io)?;
    file.read_exact(&mut block).map_err(io)?;
    if u64::from_le_bytes(block[..8].try_into().map_err(|_| "bad block size")?) != size {
        return Err("the APK Signing Block's two sizes differ".into());
    }
    let mut pairs = &block[8..block.len() - 24];
    let (mut v2, mut v3) = (None, None);
    while !pairs.is_empty() {
        if pairs.len() < 12 {
            return Err("the APK Signing Block is cut short".into());
        }
        let pair_len = u64::from_le_bytes(pairs[..8].try_into().map_err(|_| "bad pair")?);
        if pair_len < 4 || pair_len > (pairs.len() - 8) as u64 {
            return Err("the APK Signing Block has a bad entry".into());
        }
        let id = u32_at(pairs, 8);
        let value = &pairs[12..8 + pair_len as usize];
        match id {
            V2_BLOCK_ID => v2 = Some(value),
            V3_BLOCK_ID => v3 = Some(value),
            _ => {}
        }
        pairs = &pairs[8 + pair_len as usize..];
    }
    if v2.is_none() && v3.is_none() {
        return Err("the APK Signing Block has no v2 or v3 signature".into());
    }

    // The digest covers the entries, the central directory and the end record whose
    // central-directory offset is the signing block's start.
    let mut digest = ChunkDigest::default();
    let progress = Progress::new();
    let mut done = 0;
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    digest
        .section(file, block_start, &progress, &mut done, len)
        .map_err(|e| e.message)?;
    let mut cd = vec![0u8; cd_size as usize];
    file.seek(SeekFrom::Start(cd_offset)).map_err(io)?;
    file.read_exact(&mut cd).map_err(io)?;
    digest.bytes(&cd);
    eocd[16..20].copy_from_slice(&(block_start as u32).to_le_bytes());
    digest.bytes(&eocd);
    let digest = digest.finish();

    let v2_result = match v2 {
        Some(value) => Some(
            check_signer(only_signer(value)?, false, &digest).map_err(|e| format!("v2: {e}"))?,
        ),
        None => None,
    };
    let v3_result = match v3 {
        Some(value) => {
            Some(check_signer(only_signer(value)?, true, &digest).map_err(|e| format!("v3: {e}"))?)
        }
        None => None,
    };
    if let Some(v2) = &v2_result
        && v2.strip_attr == Some(V3_SCHEME_ID)
        && v3_result.is_none()
    {
        return Err(
            "v2 says the APK was signed with v3 too, but the v3 signature is missing (stripped?)"
                .into(),
        );
    }
    if let (Some(a), Some(b)) = (&v2_result, &v3_result)
        && a.cert != b.cert
    {
        return Err("the v2 and v3 signers have different certificates".into());
    }
    let main = v3_result
        .as_ref()
        .or(v2_result.as_ref())
        .ok_or("no signer")?;
    Ok(Verified {
        v2: v2_result.is_some(),
        v3: v3_result.is_some(),
        cert_sha256: sha256(&main.cert),
        cert: main.cert.clone(),
        v3_sdk: v3_result.as_ref().and_then(|r| r.sdk),
    })
}
