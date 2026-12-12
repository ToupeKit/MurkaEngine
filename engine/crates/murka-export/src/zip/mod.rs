//! A minimal ZIP reader and writer for APKs (`docs/export.md` §9).
//!
//! The writer builds every local header from scratch (no data descriptors, a fixed DOS time,
//! so the same input gives the same bytes), aligns entry data through the `0xD935` extra field
//! the way `zipalign` and `apksigner` do, and copies compressed entries raw (the template is
//! never recompressed). No ZIP64: at most [`MAX_ENTRIES`] entries and [`MAX_SIZE`] bytes.

pub mod read;
pub mod write;

use std::fmt;

pub use read::{ZipArchive, ZipEntry};
pub use write::{Written, ZipWriter};

pub const LOCAL_HEADER_SIG: u32 = 0x0403_4b50;
pub const CENTRAL_HEADER_SIG: u32 = 0x0201_4b50;
pub const EOCD_SIG: u32 = 0x0605_4b50;
pub const EOCD_LEN: usize = 22;

pub const STORED: u16 = 0;
pub const DEFLATED: u16 = 8;

/// General purpose flag bit 11: the name is UTF-8.
pub const FLAG_UTF8: u16 = 1 << 11;
/// The extra field id of `zipalign`/`apksigner` alignment padding.
pub const ALIGNMENT_EXTRA_ID: u16 = 0xd935;

/// The most entries an export writes (a ZIP without ZIP64 holds 65 535).
pub const MAX_ENTRIES: usize = 60_000;
/// The largest APK an export writes (2 GB; offsets of a ZIP without ZIP64 are 32-bit).
pub const MAX_SIZE: u64 = 2 * 1024 * 1024 * 1024;

/// Alignment of native libraries: 16 KB pages (Android 15+ devices).
pub const LIB_ALIGNMENT: u16 = 16384;
/// Alignment of every other stored entry.
pub const DEFAULT_ALIGNMENT: u16 = 4;

/// A ZIP problem.
#[derive(Debug)]
pub enum ZipError {
    Io(std::io::Error),
    /// Not a ZIP, or a damaged one.
    Malformed(String),
    /// Encrypted entries, ZIP64 or unknown compression.
    Unsupported(String),
    TooManyEntries,
    TooBig,
    Duplicate(String),
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::Io(e) => write!(f, "{e}"),
            ZipError::Malformed(what) => write!(f, "not a valid ZIP/APK file ({what})"),
            ZipError::Unsupported(what) => write!(f, "unsupported ZIP feature: {what}"),
            ZipError::TooManyEntries => write!(f, "more than {MAX_ENTRIES} files"),
            ZipError::TooBig => write!(f, "larger than 2 GB"),
            ZipError::Duplicate(name) => write!(f, "the file {name} is in it twice"),
        }
    }
}

impl std::error::Error for ZipError {}

impl From<std::io::Error> for ZipError {
    fn from(e: std::io::Error) -> Self {
        ZipError::Io(e)
    }
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Finds the end-of-central-directory record in the last bytes of a file: its offset in
/// `tail`. The comment may be up to 65 535 bytes, so the record is searched backwards.
pub(crate) fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < EOCD_LEN {
        return None;
    }
    (0..=tail.len() - EOCD_LEN).rev().find(|&at| {
        u32_at(tail, at) == EOCD_SIG && at + EOCD_LEN + u16_at(tail, at + 20) as usize == tail.len()
    })
}
