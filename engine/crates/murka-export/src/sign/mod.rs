//! APK Signature Scheme v2 + v3 (`docs/export.md` §10): signing ([`v2`]) and checking
//! ([`verify`]).
//!
//! Both schemes sign SHA-256 digests of the APK's contents in 1 MB chunks: the ZIP entries,
//! the central directory, and the end-of-central-directory record whose central-directory
//! offset points at the APK Signing Block.

pub mod v2;
pub mod verify;

use murka_i18n::t;
use std::io::Read;

use sha2::{Digest, Sha256};

use crate::{ExportError, Progress, Stage};

pub const BLOCK_MAGIC: &[u8; 16] = b"APK Sig Block 42";
pub const V2_BLOCK_ID: u32 = 0x7109_871a;
pub const V3_BLOCK_ID: u32 = 0xf053_68c0;
/// v2 signed-data attribute: "a newer scheme (v3) signed this APK too", so v3 cannot be
/// stripped to fall back to v2 alone.
pub const STRIPPING_PROTECTION_ID: u32 = 0xbeef_f00d;
pub const V3_SCHEME_ID: u32 = 3;
const CHUNK: usize = 1 << 20;

/// The top-level content digest of APK Signature Scheme v2/v3 (SHA-256 chunked).
#[derive(Default)]
pub(crate) struct ChunkDigest {
    chunks: Vec<u8>,
    count: u32,
}

impl ChunkDigest {
    fn chunk(&mut self, data: &[u8]) {
        let mut h = Sha256::new();
        h.update([0xa5]);
        h.update((data.len() as u32).to_le_bytes());
        h.update(data);
        self.chunks.extend_from_slice(&h.finalize());
        self.count += 1;
    }

    /// Adds a section of `len` bytes read from `reader`, checking for cancellation and
    /// reporting progress between chunks.
    pub(crate) fn section(
        &mut self,
        reader: &mut dyn Read,
        len: u64,
        progress: &Progress,
        done: &mut u64,
        total: u64,
    ) -> Result<(), ExportError> {
        let mut buf = vec![0u8; CHUNK];
        let mut left = len;
        while left > 0 {
            progress.check()?;
            let n = left.min(CHUNK as u64) as usize;
            reader
                .read_exact(&mut buf[..n])
                .map_err(|e| ExportError::io(&t!(ExportWhatReadingApkToSign), &e))?;
            self.chunk(&buf[..n]);
            left -= n as u64;
            *done += n as u64;
            progress.set(Stage::Signing, *done, total);
        }
        Ok(())
    }

    pub(crate) fn bytes(&mut self, data: &[u8]) {
        for c in data.chunks(CHUNK) {
            self.chunk(c);
        }
    }

    pub(crate) fn finish(self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update([0x5a]);
        h.update(self.count.to_le_bytes());
        h.update(&self.chunks);
        h.finalize().into()
    }
}

/// `u32` little-endian length, then the bytes.
pub(crate) fn lp(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 4);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

/// A length-prefixed sequence of length-prefixed items.
pub(crate) fn lp_seq(items: &[Vec<u8>]) -> Vec<u8> {
    let inner: Vec<u8> = items.iter().flat_map(|i| lp(i)).collect();
    lp(&inner)
}
