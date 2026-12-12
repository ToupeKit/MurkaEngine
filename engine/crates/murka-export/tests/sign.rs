//! APK Signature Scheme v2 + v3: signing and our verifier (docs/export.md §10, §19.4).

mod common;

use std::io::Cursor;

use murka_export::sign::verify::verify_apk;
use murka_export::{Abi, ApkRequest, KeySource, Progress, Zeroizing, build_apk};

fn signed_apk(name: &str) -> (Vec<u8>, std::path::PathBuf) {
    let dir = common::tmp(name);
    let req = ApkRequest {
        project: common::project("two-buttons"),
        template: common::fixture("template.zip"),
        libs: vec![common::fake_libs(&dir)],
        abis: vec![Abi::Arm64V8a],
        package_override: None,
        key: KeySource::File {
            path: common::key_file(&dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output: dir.join("game.apk"),
    };
    let report = build_apk(&req, &Progress::new()).unwrap();
    (std::fs::read(&report.output).unwrap(), dir)
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn signed_apks_verify_and_any_change_breaks_them() {
    let (apk, _) = signed_apk("sign_tamper");
    let ok = verify_apk(&mut Cursor::new(apk.clone())).unwrap();
    assert!(ok.v2 && ok.v3);
    assert_eq!(ok.v3_sdk, Some((26, i32::MAX as u32)));

    let eocd = apk.len() - 22;
    let cd = u32_at(&apk, eocd + 16);
    let block_size = u64::from_le_bytes(apk[cd - 24..cd - 16].try_into().unwrap()) as usize;
    let block = cd - block_size - 8;
    for (what, at) in [
        ("an entry's data", 100),
        ("the last entry byte", block - 1),
        ("the signing block (a signature)", cd - 40),
        ("the central directory", cd + 20),
        ("the end record (disk number)", eocd + 4),
    ] {
        let mut bad = apk.clone();
        bad[at] ^= 0x01;
        assert!(
            verify_apk(&mut Cursor::new(bad)).is_err(),
            "changing {what} at {at} went unnoticed"
        );
    }
    // An unsigned zip has no signing block.
    let unsigned = std::fs::read(common::fixture("template.zip")).unwrap();
    let e = verify_apk(&mut Cursor::new(unsigned)).unwrap_err();
    assert!(e.contains("no APK Signing Block"), "{e}");
}

#[test]
fn stripping_v3_is_detected() {
    let (apk, _) = signed_apk("sign_strip");
    let eocd = apk.len() - 22;
    let cd = u32_at(&apk, eocd + 16);
    let block_size = u64::from_le_bytes(apk[cd - 24..cd - 16].try_into().unwrap()) as usize;
    let block = cd - block_size - 8;
    // Rename the v3 block's id: the v2 block's stripping protection must notice.
    let mut at = block + 8;
    let mut bad = apk.clone();
    while at < cd - 24 {
        let len = u64::from_le_bytes(apk[at..at + 8].try_into().unwrap()) as usize;
        if u32_at(&apk, at + 8) == 0xf053_68c0 {
            bad[at + 8..at + 12].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        }
        at += 8 + len;
    }
    let e = verify_apk(&mut Cursor::new(bad)).unwrap_err();
    assert!(e.contains("stripped"), "{e}");
}
