//! Writes a ZIP entry by entry, with aligned stored entries and raw copies of compressed ones.

use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom, Write};

use flate2::Compression;

use super::{
    ALIGNMENT_EXTRA_ID, CENTRAL_HEADER_SIG, DEFLATED, EOCD_SIG, FLAG_UTF8, LOCAL_HEADER_SIG,
    MAX_ENTRIES, MAX_SIZE, STORED, ZipError,
};

/// 1981-01-01 00:00, the time Android's build tools write: the output does not depend on the
/// clock.
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = (1 << 9) | (1 << 5) | 1;

/// The deflate level of game files.
const LEVEL: u32 = 6;

/// A finished ZIP whose central directory is not written yet (the signer inserts the APK
/// Signing Block in front of it).
#[derive(Debug)]
pub struct Written<W> {
    pub out: W,
    /// Where the entries end and the central directory starts.
    pub cd_offset: u64,
    pub central_directory: Vec<u8>,
    /// The end-of-central-directory record pointing at `cd_offset`.
    pub eocd: Vec<u8>,
}

impl<W: Write> Written<W> {
    /// Writes the central directory and the end record (an unsigned ZIP).
    pub fn write_unsigned(mut self) -> io::Result<W> {
        self.out.write_all(&self.central_directory)?;
        self.out.write_all(&self.eocd)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Writes entries at the end of `out`, which must be positioned at its start.
pub struct ZipWriter<W: Write + Seek> {
    out: W,
    offset: u64,
    central: Vec<u8>,
    count: usize,
    names: HashSet<String>,
}

/// Counts and hashes what goes through it.
struct Hashing<R> {
    inner: R,
    crc: crc32fast::Hasher,
    len: u64,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.crc.update(&buf[..n]);
        self.len += n as u64;
        Ok(n)
    }
}

/// Counts the bytes written through it.
struct Counting<'a, W> {
    inner: &'a mut W,
    len: u64,
}

impl<W: Write> Write for Counting<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.len += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn utf8_flag(name: &str) -> u16 {
    if name.is_ascii() { 0 } else { FLAG_UTF8 }
}

fn too_big(len: u64) -> Result<u32, ZipError> {
    u32::try_from(len).map_err(|_| ZipError::TooBig)
}

impl<W: Write + Seek> ZipWriter<W> {
    pub fn new(out: W) -> Self {
        ZipWriter {
            out,
            offset: 0,
            central: Vec::new(),
            count: 0,
            names: HashSet::new(),
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Bytes written so far.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    fn start(&mut self, name: &str) -> Result<(), ZipError> {
        if self.count >= MAX_ENTRIES {
            return Err(ZipError::TooManyEntries);
        }
        if self.offset > MAX_SIZE {
            return Err(ZipError::TooBig);
        }
        if name.len() > u16::MAX as usize {
            return Err(ZipError::Unsupported(format!(
                "a file name of {} bytes",
                name.len()
            )));
        }
        if !self.names.insert(name.to_owned()) {
            return Err(ZipError::Duplicate(name.to_owned()));
        }
        Ok(())
    }

    /// The extra field that puts the data of an entry whose local header starts at
    /// `self.offset` on a multiple of `align`.
    fn alignment_extra(&self, name: &str, align: u16) -> Vec<u8> {
        if align <= 1 {
            return Vec::new();
        }
        // Header (30) + name + the extra field's own id, size and alignment value (6).
        let data_without_padding = self.offset + 30 + name.len() as u64 + 6;
        let padding = (align as u64 - data_without_padding % align as u64) % align as u64;
        let mut extra = Vec::with_capacity(6 + padding as usize);
        extra.extend_from_slice(&ALIGNMENT_EXTRA_ID.to_le_bytes());
        extra.extend_from_slice(&(2 + padding as u16).to_le_bytes());
        extra.extend_from_slice(&align.to_le_bytes());
        extra.resize(6 + padding as usize, 0);
        extra
    }

    #[allow(clippy::too_many_arguments)]
    fn header(
        &self,
        name: &str,
        flags: u16,
        method: u16,
        crc: u32,
        csize: u32,
        size: u32,
        extra: &[u8],
    ) -> Vec<u8> {
        let mut h = Vec::with_capacity(30 + name.len() + extra.len());
        h.extend_from_slice(&LOCAL_HEADER_SIG.to_le_bytes());
        h.extend_from_slice(&version_needed(method).to_le_bytes());
        h.extend_from_slice(&flags.to_le_bytes());
        h.extend_from_slice(&method.to_le_bytes());
        h.extend_from_slice(&DOS_TIME.to_le_bytes());
        h.extend_from_slice(&DOS_DATE.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&csize.to_le_bytes());
        h.extend_from_slice(&size.to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        h.extend_from_slice(name.as_bytes());
        h.extend_from_slice(extra);
        h
    }

    #[allow(clippy::too_many_arguments)]
    fn central_entry(
        &mut self,
        name: &str,
        flags: u16,
        method: u16,
        crc: u32,
        csize: u32,
        size: u32,
        local_offset: u32,
    ) {
        let c = &mut self.central;
        c.extend_from_slice(&CENTRAL_HEADER_SIG.to_le_bytes());
        c.extend_from_slice(&version_needed(method).to_le_bytes()); // made by
        c.extend_from_slice(&version_needed(method).to_le_bytes());
        c.extend_from_slice(&flags.to_le_bytes());
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&DOS_TIME.to_le_bytes());
        c.extend_from_slice(&DOS_DATE.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&csize.to_le_bytes());
        c.extend_from_slice(&size.to_le_bytes());
        c.extend_from_slice(&(name.len() as u16).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // extra
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        c.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        c.extend_from_slice(&local_offset.to_le_bytes());
        c.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    /// Copies an entry whose data is already compressed (or stored) with its CRC and sizes,
    /// e.g. from the template. `align` applies to stored entries only.
    #[allow(clippy::too_many_arguments)]
    pub fn add_raw(
        &mut self,
        name: &str,
        method: u16,
        source_flags: u16,
        crc: u32,
        compressed_size: u32,
        size: u32,
        align: u16,
        data: &mut dyn Read,
    ) -> Result<(), ZipError> {
        self.start(name)?;
        if method != STORED && method != DEFLATED {
            return Err(ZipError::Unsupported(format!(
                "compression method {method} of {name}"
            )));
        }
        // Keep the deflate option bits, drop data descriptors (sizes are in the header).
        let flags = (source_flags & 0x0006) | utf8_flag(name);
        let local_offset = too_big(self.offset)?;
        let extra = if method == STORED {
            self.alignment_extra(name, align)
        } else {
            Vec::new()
        };
        let header = self.header(name, flags, method, crc, compressed_size, size, &extra);
        self.out.write_all(&header)?;
        let copied = io::copy(&mut data.take(compressed_size as u64), &mut self.out)?;
        if copied != compressed_size as u64 {
            return Err(ZipError::Malformed(format!("{name} is cut short")));
        }
        self.offset += header.len() as u64 + copied;
        self.central_entry(
            name,
            flags,
            method,
            crc,
            compressed_size,
            size,
            local_offset,
        );
        if self.offset > MAX_SIZE {
            return Err(ZipError::TooBig);
        }
        Ok(())
    }

    /// Adds an entry from uncompressed data, deflated or stored (aligned to `align`). The
    /// header is written first and its CRC and sizes are filled in afterwards, so any size
    /// streams through a small buffer.
    pub fn add_file(
        &mut self,
        name: &str,
        deflate: bool,
        align: u16,
        data: &mut dyn Read,
    ) -> Result<(), ZipError> {
        self.start(name)?;
        let method = if deflate { DEFLATED } else { STORED };
        let flags = utf8_flag(name);
        let local_offset = too_big(self.offset)?;
        let extra = if deflate {
            Vec::new()
        } else {
            self.alignment_extra(name, align)
        };
        let header = self.header(name, flags, method, 0, 0, 0, &extra);
        self.out.write_all(&header)?;
        let mut source = Hashing {
            inner: data,
            crc: crc32fast::Hasher::new(),
            len: 0,
        };
        let written = if deflate {
            let mut counting = Counting {
                inner: &mut self.out,
                len: 0,
            };
            let mut encoder =
                flate2::write::DeflateEncoder::new(&mut counting, Compression::new(LEVEL));
            io::copy(&mut source, &mut encoder)?;
            encoder.finish()?;
            counting.len
        } else {
            io::copy(&mut source, &mut self.out)?
        };
        let size = too_big(source.len)?;
        let csize = too_big(written)?;
        let crc = source.crc.finalize();
        // Fill in CRC and sizes (offsets 14..26 of the local header).
        let end = self.offset + header.len() as u64 + written;
        self.out.seek(SeekFrom::Start(self.offset + 14))?;
        let mut fields = [0u8; 12];
        fields[0..4].copy_from_slice(&crc.to_le_bytes());
        fields[4..8].copy_from_slice(&csize.to_le_bytes());
        fields[8..12].copy_from_slice(&size.to_le_bytes());
        self.out.write_all(&fields)?;
        self.out.seek(SeekFrom::Start(end))?;
        self.offset = end;
        self.central_entry(name, flags, method, crc, csize, size, local_offset);
        if self.offset > MAX_SIZE {
            return Err(ZipError::TooBig);
        }
        Ok(())
    }

    pub fn add_bytes(
        &mut self,
        name: &str,
        deflate: bool,
        align: u16,
        bytes: &[u8],
    ) -> Result<(), ZipError> {
        self.add_file(name, deflate, align, &mut &bytes[..])
    }

    /// Ends the entries: returns the central directory and end record without writing them.
    pub fn finish(mut self) -> Result<Written<W>, ZipError> {
        self.out.flush()?;
        let cd_offset = self.offset;
        let cd_len = too_big(self.central.len() as u64)?;
        let mut eocd = Vec::with_capacity(22);
        eocd.extend_from_slice(&EOCD_SIG.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        eocd.extend_from_slice(&(self.count as u16).to_le_bytes());
        eocd.extend_from_slice(&(self.count as u16).to_le_bytes());
        eocd.extend_from_slice(&cd_len.to_le_bytes());
        eocd.extend_from_slice(&too_big(cd_offset)?.to_le_bytes());
        eocd.extend_from_slice(&0u16.to_le_bytes());
        Ok(Written {
            out: self.out,
            cd_offset,
            central_directory: self.central,
            eocd,
        })
    }
}

fn version_needed(method: u16) -> u16 {
    if method == DEFLATED { 20 } else { 10 }
}
