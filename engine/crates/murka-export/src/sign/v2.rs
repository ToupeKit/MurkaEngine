//! Signing: builds the APK Signing Block with a v2 and a v3 block and inserts it between the
//! ZIP entries and the central directory.

use murka_i18n::t;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

use super::{
    BLOCK_MAGIC, ChunkDigest, STRIPPING_PROTECTION_ID, V2_BLOCK_ID, V3_BLOCK_ID, V3_SCHEME_ID, lp,
    lp_seq,
};
use crate::keys::{Signer, cert};
use crate::zip::Written;
use crate::{ErrorKind, ExportError, Progress, Stage};

/// The v3 signer covers every platform from `min_sdk` on (no key rotation).
pub const V3_MAX_SDK: u32 = i32::MAX as u32;

/// Builds the v2 and v3 blocks for a content digest.
pub fn signature_blocks(
    digest: &[u8; 32],
    signer: &dyn Signer,
    min_sdk: u32,
) -> Result<Vec<(u32, Vec<u8>)>, ExportError> {
    let alg = signer.algorithm().id();
    let cert_der = signer.certificate_der();
    let spki = cert::parse(cert_der)
        .map_err(|e| {
            ExportError::new(
                ErrorKind::UnsupportedKey,
                t!(ExportKeySigningCertUnreadable, error = e.to_string()),
            )
        })?
        .spki;
    let mut digest_item = alg.to_le_bytes().to_vec();
    digest_item.extend(lp(digest));
    let digests = lp_seq(&[digest_item]);
    let certs = lp_seq(&[cert_der.to_vec()]);
    let signature_item = |signed: &[u8]| -> Result<Vec<u8>, ExportError> {
        let mut item = alg.to_le_bytes().to_vec();
        item.extend(lp(&signer.sign(signed)?));
        Ok(item)
    };

    // v2: digests, certificates, attributes (stripping protection: v3 is present too).
    let mut strip = STRIPPING_PROTECTION_ID.to_le_bytes().to_vec();
    strip.extend_from_slice(&V3_SCHEME_ID.to_le_bytes());
    let signed_v2 = [digests.clone(), certs.clone(), lp_seq(&[strip])].concat();
    let signer_v2 = [
        lp(&signed_v2),
        lp_seq(&[signature_item(&signed_v2)?]),
        lp(&spki),
    ]
    .concat();

    // v3: digests, certificates, min/max SDK, attributes (none: no rotation lineage).
    let sdk = [min_sdk.to_le_bytes(), V3_MAX_SDK.to_le_bytes()].concat();
    let signed_v3 = [digests, certs, sdk.clone(), lp_seq(&[])].concat();
    let signer_v3 = [
        lp(&signed_v3),
        sdk,
        lp_seq(&[signature_item(&signed_v3)?]),
        lp(&spki),
    ]
    .concat();

    Ok(vec![
        (V2_BLOCK_ID, lp_seq(&[signer_v2])),
        (V3_BLOCK_ID, lp_seq(&[signer_v3])),
    ])
}

/// The APK Signing Block holding `pairs`.
pub fn signing_block(pairs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, value) in pairs {
        body.extend_from_slice(&(4 + value.len() as u64).to_le_bytes());
        body.extend_from_slice(&id.to_le_bytes());
        body.extend_from_slice(value);
    }
    let size = (body.len() + 8 + BLOCK_MAGIC.len()) as u64;
    let mut block = Vec::with_capacity(size as usize + 8);
    block.extend_from_slice(&size.to_le_bytes());
    block.extend(body);
    block.extend_from_slice(&size.to_le_bytes());
    block.extend_from_slice(BLOCK_MAGIC);
    block
}

/// Signs a ZIP whose entries are written to `written.out` and whose central directory is not
/// written yet: digests the entries, writes the signing block, the central directory and the
/// end record. Returns the file and its final size.
pub fn sign_written(
    written: Written<File>,
    signer: &dyn Signer,
    min_sdk: u32,
    progress: &Progress,
) -> Result<(File, u64), ExportError> {
    let Written {
        out: mut file,
        cd_offset,
        central_directory,
        mut eocd,
    } = written;
    let io = |e: std::io::Error| ExportError::io(&t!(ExportWhatWritingApk), &e);
    let total = cd_offset + central_directory.len() as u64 + eocd.len() as u64;
    let mut done = 0;
    progress.set(Stage::Signing, 0, total);
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut digest = ChunkDigest::default();
    {
        let mut reader = std::io::BufReader::new(&mut file);
        digest.section(&mut reader, cd_offset, progress, &mut done, total)?;
    }
    // The end record points at the central directory now, where the signing block will
    // start: exactly what the digest must cover.
    digest.bytes(&central_directory);
    digest.bytes(&eocd);
    let digest = digest.finish();

    let block = signing_block(&signature_blocks(&digest, signer, min_sdk)?);
    let new_cd = cd_offset + block.len() as u64;
    let new_cd32 = u32::try_from(new_cd)
        .map_err(|_| ExportError::new(ErrorKind::TooBig, t!(ExportTooBigApk)))?;
    eocd[16..20].copy_from_slice(&new_cd32.to_le_bytes());
    file.seek(SeekFrom::Start(cd_offset)).map_err(io)?;
    file.write_all(&block).map_err(io)?;
    file.write_all(&central_directory).map_err(io)?;
    file.write_all(&eocd).map_err(io)?;
    let size = new_cd + central_directory.len() as u64 + eocd.len() as u64;
    file.set_len(size).map_err(io)?;
    file.flush().map_err(io)?;
    file.sync_all().map_err(io)?;
    progress.set(Stage::Signing, total, total);
    Ok((file, size))
}
