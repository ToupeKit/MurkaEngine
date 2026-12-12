//! Reads the central directory of a ZIP and the raw or inflated data of its entries.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

use super::{
    CENTRAL_HEADER_SIG, DEFLATED, EOCD_LEN, LOCAL_HEADER_SIG, STORED, ZipError, find_eocd, u16_at,
    u32_at,
};

/// One entry of the central directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZipEntry {
    /// The name as UTF-8 (lossy for other encodings).
    pub name: String,
    pub flags: u16,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub size: u32,
    /// Offset of the local header.
    pub local_offset: u32,
}

impl ZipEntry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

/// A ZIP opened for reading.
#[derive(Debug)]
pub struct ZipArchive<R> {
    reader: R,
    entries: Vec<ZipEntry>,
    cd_offset: u64,
    cd_size: u64,
    eocd_offset: u64,
}

impl<R: Read + Seek> ZipArchive<R> {
    /// Reads the central directory. Refuses ZIP64, multi-disk archives and duplicate names
    /// (two entries with one name are a known APK attack).
    pub fn new(mut reader: R) -> Result<Self, ZipError> {
        let len = reader.seek(SeekFrom::End(0))?;
        let tail_len = len.min(EOCD_LEN as u64 + 65_535);
        reader.seek(SeekFrom::Start(len - tail_len))?;
        let mut tail = vec![0u8; tail_len as usize];
        reader.read_exact(&mut tail)?;
        let at = find_eocd(&tail)
            .ok_or_else(|| ZipError::Malformed("no end of central directory".into()))?;
        let eocd = &tail[at..at + EOCD_LEN];
        let eocd_offset = len - tail_len + at as u64;
        if u16_at(eocd, 4) != 0 || u16_at(eocd, 6) != 0 {
            return Err(ZipError::Unsupported("multi-disk archive".into()));
        }
        let count = u16_at(eocd, 10) as usize;
        let cd_size = u32_at(eocd, 12) as u64;
        let cd_offset = u32_at(eocd, 16) as u64;
        if count == 0xffff || cd_offset == 0xffff_ffff || cd_size == 0xffff_ffff {
            return Err(ZipError::Unsupported("ZIP64".into()));
        }
        if cd_offset + cd_size > eocd_offset {
            return Err(ZipError::Malformed(
                "central directory outside the file".into(),
            ));
        }
        reader.seek(SeekFrom::Start(cd_offset))?;
        let mut cd = vec![0u8; cd_size as usize];
        reader.read_exact(&mut cd)?;
        let mut entries = Vec::with_capacity(count);
        let mut names = HashSet::new();
        let mut at = 0usize;
        for _ in 0..count {
            if at + 46 > cd.len() || u32_at(&cd, at) != CENTRAL_HEADER_SIG {
                return Err(ZipError::Malformed("bad central directory entry".into()));
            }
            let h = &cd[at..];
            let name_len = u16_at(h, 28) as usize;
            let extra_len = u16_at(h, 30) as usize;
            let comment_len = u16_at(h, 32) as usize;
            if at + 46 + name_len + extra_len + comment_len > cd.len() {
                return Err(ZipError::Malformed("bad central directory entry".into()));
            }
            let name = String::from_utf8_lossy(&h[46..46 + name_len]).into_owned();
            let entry = ZipEntry {
                flags: u16_at(h, 8),
                method: u16_at(h, 10),
                crc32: u32_at(h, 16),
                compressed_size: u32_at(h, 20),
                size: u32_at(h, 24),
                local_offset: u32_at(h, 42),
                name,
            };
            if entry.compressed_size == 0xffff_ffff
                || entry.size == 0xffff_ffff
                || entry.local_offset == 0xffff_ffff
            {
                return Err(ZipError::Unsupported("ZIP64".into()));
            }
            if !names.insert(entry.name.clone()) {
                return Err(ZipError::Duplicate(entry.name));
            }
            entries.push(entry);
            at += 46 + name_len + extra_len + comment_len;
        }
        Ok(ZipArchive {
            reader,
            entries,
            cd_offset,
            cd_size,
            eocd_offset,
        })
    }

    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    pub fn find(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn cd_offset(&self) -> u64 {
        self.cd_offset
    }

    pub fn cd_size(&self) -> u64 {
        self.cd_size
    }

    pub fn eocd_offset(&self) -> u64 {
        self.eocd_offset
    }

    pub fn reader_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    /// Where the entry's data starts (after its local header).
    pub fn data_offset(&mut self, entry: &ZipEntry) -> Result<u64, ZipError> {
        let offset = entry.local_offset as u64;
        self.reader.seek(SeekFrom::Start(offset))?;
        let mut header = [0u8; 30];
        self.reader.read_exact(&mut header)?;
        if u32_at(&header, 0) != LOCAL_HEADER_SIG {
            return Err(ZipError::Malformed(format!(
                "no local header for {}",
                entry.name
            )));
        }
        let data = offset + 30 + u16_at(&header, 26) as u64 + u16_at(&header, 28) as u64;
        if data + entry.compressed_size as u64 > self.cd_offset {
            return Err(ZipError::Malformed(format!(
                "{} runs past the entries",
                entry.name
            )));
        }
        Ok(data)
    }

    /// The entry's bytes as stored in the archive (compressed if deflated).
    pub fn raw_reader(&mut self, entry: &ZipEntry) -> Result<impl Read + '_, ZipError> {
        if entry.flags & 1 != 0 {
            return Err(ZipError::Unsupported(format!(
                "{} is encrypted",
                entry.name
            )));
        }
        let start = self.data_offset(entry)?;
        self.reader.seek(SeekFrom::Start(start))?;
        Ok((&mut self.reader).take(entry.compressed_size as u64))
    }

    /// The entry's uncompressed bytes (at most `limit`), checked against its CRC.
    pub fn read(&mut self, entry: &ZipEntry, limit: u64) -> Result<Vec<u8>, ZipError> {
        if entry.size as u64 > limit {
            return Err(ZipError::Malformed(format!(
                "{} is too large ({} bytes)",
                entry.name, entry.size
            )));
        }
        let method = entry.method;
        // The listed size is only a hint until the data is read: reserve at most 16 MB up
        // front, so a damaged entry claiming 4 GB cannot abort a 32-bit process.
        let mut out = Vec::with_capacity((entry.size as usize).min(16 << 20));
        let raw = self.raw_reader(entry)?;
        match method {
            STORED => {
                raw.take(limit + 1).read_to_end(&mut out)?;
            }
            DEFLATED => {
                flate2::read::DeflateDecoder::new(raw)
                    .take(limit + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| ZipError::Malformed(format!("{}: {e}", entry.name)))?;
            }
            other => {
                return Err(ZipError::Unsupported(format!(
                    "compression method {other} of {}",
                    entry.name
                )));
            }
        }
        if out.len() as u64 != entry.size as u64 || crc32fast::hash(&out) != entry.crc32 {
            return Err(ZipError::Malformed(format!(
                "{} is damaged (size or CRC)",
                entry.name
            )));
        }
        Ok(out)
    }
}
