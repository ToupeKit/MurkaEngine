//! ZIP writer and reader (docs/export.md §19.1).

use std::io::{Cursor, Read};

use murka_export::zip::{
    DEFAULT_ALIGNMENT, DEFLATED, LIB_ALIGNMENT, STORED, ZipArchive, ZipError, ZipWriter,
};

fn sample() -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_bytes("AndroidManifest.xml", true, 4, b"<manifest/>")
        .unwrap();
    zip.add_bytes("resources.arsc", false, DEFAULT_ALIGNMENT, &[1, 2, 3])
        .unwrap();
    zip.add_bytes(
        "lib/arm64-v8a/libmurka.so",
        false,
        LIB_ALIGNMENT,
        &[7; 5000],
    )
    .unwrap();
    zip.add_bytes("assets/game/котик.png", false, 4, &[9; 33])
        .unwrap();
    zip.add_bytes(
        "assets/game/main.murka",
        true,
        4,
        "print(1)\n".repeat(50).as_bytes(),
    )
    .unwrap();
    zip.add_bytes("assets/game/empty.txt", true, 4, b"")
        .unwrap();
    zip.finish().unwrap().write_unsigned().unwrap().into_inner()
}

#[test]
fn round_trip_with_alignment_and_utf8_names() {
    let bytes = sample();
    let mut z = ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
    let names: Vec<String> = z.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(
        names,
        [
            "AndroidManifest.xml",
            "resources.arsc",
            "lib/arm64-v8a/libmurka.so",
            "assets/game/котик.png",
            "assets/game/main.murka",
            "assets/game/empty.txt",
        ]
    );
    for e in z.entries().to_vec() {
        let data = z.read(&e, 1 << 20).unwrap();
        assert_eq!(data.len() as u32, e.size, "{}", e.name);
        let offset = z.data_offset(&e).unwrap();
        if e.method == STORED {
            let align = if e.name.ends_with(".so") { 16384 } else { 4 };
            assert_eq!(offset % align, 0, "{} at {offset}", e.name);
        }
        // Non-ASCII names carry the UTF-8 flag.
        assert_eq!(e.flags & (1 << 11) != 0, !e.name.is_ascii(), "{}", e.name);
    }
    let main = z.find("assets/game/main.murka").unwrap().clone();
    assert_eq!(main.method, DEFLATED);
    assert!(main.compressed_size < main.size);
    assert_eq!(
        z.read(&main, 1 << 20).unwrap(),
        "print(1)\n".repeat(50).as_bytes()
    );
    // The size limit of `read` holds.
    assert!(z.read(&main, 10).is_err());
}

#[test]
fn output_is_deterministic() {
    assert_eq!(sample(), sample());
}

#[test]
fn raw_copies_keep_crc_and_sizes() {
    let bytes = sample();
    let mut src = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    // A one-byte name first, so every later offset changes.
    out.add_bytes("x", true, 4, b"x").unwrap();
    for e in src.entries().to_vec() {
        let mut raw = src.raw_reader(&e).unwrap();
        let align = if e.name.ends_with(".so") {
            LIB_ALIGNMENT
        } else {
            4
        };
        out.add_raw(
            &e.name,
            e.method,
            e.flags,
            e.crc32,
            e.compressed_size,
            e.size,
            align,
            &mut raw,
        )
        .unwrap();
    }
    let copy = out.finish().unwrap().write_unsigned().unwrap().into_inner();
    let mut z = ZipArchive::new(Cursor::new(copy)).unwrap();
    for e in src.entries() {
        let c = z.find(&e.name).unwrap().clone();
        assert_eq!(
            (c.crc32, c.size, c.compressed_size, c.method),
            (e.crc32, e.size, e.compressed_size, e.method)
        );
        let offset = z.data_offset(&c).unwrap();
        if c.method == STORED {
            let align = if c.name.ends_with(".so") { 16384 } else { 4 };
            assert_eq!(offset % align, 0, "{}", c.name);
        }
        let mut data = Vec::new();
        z.raw_reader(&c).unwrap().read_to_end(&mut data).unwrap();
        assert_eq!(data.len() as u32, c.compressed_size);
    }
}

#[test]
fn duplicates_and_damage_are_refused() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_bytes("a", true, 4, b"1").unwrap();
    assert!(matches!(
        zip.add_bytes("a", true, 4, b"2"),
        Err(ZipError::Duplicate(_))
    ));
    assert!(ZipArchive::new(Cursor::new(b"not a zip at all, just text".to_vec())).is_err());
    let mut bytes = sample();
    // Break the CRC of the first entry's data.
    let at = 30 + "AndroidManifest.xml".len() + 2;
    bytes[at] ^= 0xff;
    let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let e = z.entries()[0].clone();
    assert!(z.read(&e, 1 << 20).is_err());
}

#[test]
fn entry_limit() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..murka_export::zip::MAX_ENTRIES {
        zip.add_raw(&format!("{i}"), STORED, 0, 0, 0, 0, 1, &mut &[][..])
            .unwrap();
    }
    assert!(matches!(
        zip.add_bytes("one more", true, 4, b""),
        Err(ZipError::TooManyEntries)
    ));
}
