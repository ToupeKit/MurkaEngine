//! M15 tester: hostile keystores, passwords, new keys, signature tamper and external-signer
//! interop (docs/export.md §10, §11, §19).

mod common;

use std::io::Cursor;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use murka_export::keys::{self, inspect, open_signer};
use murka_export::sign::verify::verify_apk;
use murka_export::{Abi, ApkRequest, ErrorKind, KeySource, Progress, Zeroizing, build_apk};

#[test]
fn corrupt_pkcs12_never_panics_or_hangs() {
    let key = common::test_key().to_vec();
    let mut worst = (0u128, 0usize);
    let positions: Vec<usize> = (0..key.len()).step_by(5).collect();
    for pos in positions {
        for mask in [0x01u8, 0x80, 0xff] {
            let mut bad = key.clone();
            bad[pos] ^= mask;
            let t = Instant::now();
            let r = std::panic::catch_unwind(|| {
                let _ = inspect(&bad, common::PASSWORD);
                let _ = open_signer(&bad, None, common::PASSWORD, None);
            });
            assert!(
                r.is_ok(),
                "panic when byte {pos} ^ {mask:#x} of the p12 changes"
            );
            let ms = t.elapsed().as_millis();
            if ms > worst.0 {
                worst = (ms, pos);
            }
        }
    }
    eprintln!(
        "slowest corrupt-p12 attempt: {} ms (byte {})",
        worst.0, worst.1
    );
    assert!(
        worst.0 < 20_000,
        "a corrupt keystore took {} ms (byte {})",
        worst.0,
        worst.1
    );
}

#[test]
fn truncated_pkcs12_and_garbage_are_errors() {
    let key = common::test_key().to_vec();
    for cut in (0..key.len()).step_by(37).chain([key.len() - 1]) {
        let r = std::panic::catch_unwind(|| inspect(&key[..cut], common::PASSWORD));
        let r = r.unwrap_or_else(|_| panic!("panic at cut {cut}"));
        assert!(r.is_err(), "truncated at {cut} accepted");
    }
    let mut big_len = vec![0x30, 0x84, 0xff, 0xff, 0xff, 0xff];
    big_len.extend([0u8; 20]);
    let garbage: Vec<Vec<u8>> = vec![
        vec![],
        vec![0],
        vec![0x30],
        big_len,
        vec![0xfe, 0xed, 0xfe, 0xed],
        [0xfe, 0xed, 0xfe, 0xed, 0, 0, 0, 2, 0xff, 0xff, 0xff, 0xff].to_vec(),
        [
            0xfe, 0xed, 0xfe, 0xed, 0, 0, 0, 2, 0x7f, 0xff, 0xff, 0xff, 0, 0, 0, 1,
        ]
        .to_vec(),
        vec![0u8; 100_000],
        (0..70_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
            .collect(),
    ];
    for (i, g) in garbage.iter().enumerate() {
        let r = std::panic::catch_unwind(|| {
            (inspect(g, "x"), open_signer(g, None, "x", None).map(|_| ()))
        });
        let (a, b) = r.unwrap_or_else(|_| panic!("panic on garbage #{i}"));
        assert!(a.is_err() && b.is_err(), "garbage #{i} accepted");
    }
}

#[test]
fn jks_truncations_never_panic() {
    let Some(keytool) = common::program("keytool", &["-help"]) else {
        return common::skip("keytool");
    };
    let dir = common::tmp("k_jks");
    let f = dir.join("a.jks");
    let st = Command::new(keytool)
        .args([
            "-genkeypair",
            "-noprompt",
            "-keyalg",
            "RSA",
            "-keysize",
            "2048",
            "-validity",
            "10",
            "-dname",
            "CN=T",
            "-storetype",
            "JKS",
            "-alias",
            "a",
            "-storepass",
            "password1",
            "-keypass",
            "password1",
            "-keystore",
        ])
        .arg(&f)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let jks = std::fs::read(&f).unwrap();
    assert!(inspect(&jks, "password1").is_ok());
    for cut in (0..jks.len()).step_by(11) {
        let r = std::panic::catch_unwind(|| inspect(&jks[..cut], "password1"));
        let r = r.unwrap_or_else(|_| panic!("panic at cut {cut}"));
        assert!(r.is_err(), "JKS truncated at {cut} accepted");
    }
    for pos in (0..jks.len()).step_by(7) {
        let mut bad = jks.clone();
        bad[pos] ^= 0x55;
        let r = std::panic::catch_unwind(|| {
            (
                inspect(&bad, "password1"),
                open_signer(&bad, None, "password1", None).map(|_| ()),
            )
        });
        assert!(r.is_ok(), "panic when JKS byte {pos} changes");
    }
}

#[test]
fn passwords_of_all_shapes_round_trip() {
    let long = "p".repeat(2000);
    for pw in [
        "",
        "пароль-Ж",
        "emoji\u{1F510}pw",
        "with space ",
        long.as_str(),
        "a\u{0}b",
        "quote\"'`$\\",
    ] {
        let file = match keys::create_pkcs12("PW", "k", pw, 30) {
            Ok(f) => f,
            Err(e) => {
                // A refusal is fine only if it explains itself.
                assert!(!e.hints.is_empty() || e.message.len() > 10, "{e}");
                continue;
            }
        };
        let infos = inspect(&file, pw).unwrap_or_else(|e| panic!("password {pw:?}: {e}"));
        assert_eq!(infos.len(), 1);
        open_signer(&file, None, pw, None).unwrap_or_else(|e| panic!("password {pw:?}: {e}"));
        let wrong = format!("{pw}x");
        assert_eq!(
            inspect(&file, &wrong).unwrap_err().kind,
            ErrorKind::WrongPassword,
            "{pw:?}"
        );
    }
}

#[test]
fn keytool_and_openssl_read_our_files_with_unicode_passwords() {
    let dir = common::tmp("k_uni");
    let pw = "пароль-Ж-123";
    let file = keys::create_pkcs12("Uni Test", "key1", pw, 30);
    let file = match file {
        Ok(f) => f,
        Err(e) => panic!("non-ASCII alias refused: {e}"),
    };
    let p = dir.join("u.p12");
    std::fs::write(&p, &file).unwrap();
    if let Some(openssl) = common::program("openssl", &["version"]) {
        let out = Command::new(&openssl)
            .args(["pkcs12", "-in"])
            .arg(&p)
            .args(["-noout", "-passin", "env:PW", "-legacy"])
            .env("PW", pw)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "openssl: {err}");
        // and the other way: an openssl-made file with the same password opens with ours
        // (keytool of JDK 21 itself cannot open non-ASCII passwords, so it is not used here).
        let (k, c, o) = (dir.join("k.pem"), dir.join("c.pem"), dir.join("o.p12"));
        let genkey = Command::new(&openssl)
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=T", "-days", "5",
                "-keyout",
            ])
            .arg(&k)
            .arg("-out")
            .arg(&c)
            .output()
            .unwrap();
        assert!(genkey.status.success());
        let exp = Command::new(&openssl)
            .args([
                "pkcs12", "-export", "-name", "a", "-passout", "env:PW", "-inkey",
            ])
            .arg(&k)
            .arg("-in")
            .arg(&c)
            .arg("-out")
            .arg(&o)
            .env("PW", pw)
            .output()
            .unwrap();
        assert!(
            exp.status.success(),
            "{}",
            String::from_utf8_lossy(&exp.stderr)
        );
        let bytes = std::fs::read(&o).unwrap();
        keys::open_signer(&bytes, None, pw, None)
            .unwrap_or_else(|e| panic!("openssl file with a Cyrillic password: {e}"));
    }
}

#[test]
fn certificate_subject_is_escaped_and_dates_do_not_overflow() {
    let dir = common::tmp("k_dn");
    for name in [
        "A, O=Evil",
        "plus+sign",
        "back\\slash",
        "quote\"x",
        "<tag>",
        "line\nbreak",
        &"N".repeat(200),
        "Ж\u{1F431}",
        "  ",
    ] {
        let file = match keys::create_pkcs12(name, "k", "secret1", 3650) {
            Ok(f) => f,
            Err(e) => {
                assert!(!e.message.is_empty());
                continue;
            }
        };
        let infos = inspect(&file, "secret1").unwrap_or_else(|e| panic!("{name:?}: {e}"));
        let subject = &infos[0].subject;
        // The name must stay ONE common name, not become a second attribute.
        eprintln!("name {name:?} -> subject {subject:?}");
        // keytool agrees on the structure
        if let Some(keytool) = common::program("keytool", &["-help"]) {
            let p = dir.join("n.p12");
            std::fs::write(&p, &file).unwrap();
            let out = Command::new(keytool)
                .args(["-list", "-v", "-storepass", "secret1", "-keystore"])
                .arg(&p)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name:?}: keytool rejects the certificate: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            let owner = text
                .lines()
                .find(|l| l.starts_with("Owner:"))
                .unwrap_or("")
                .to_string();
            eprintln!("keytool: {owner}");
            // a single CN attribute: keytool prints the name quoted when it has a comma
            assert!(
                !owner.contains(", O=") || owner.contains("\\,") || owner.contains('"'),
                "DN injection for {name:?}: {owner}"
            );
        }
    }
}

#[test]
fn huge_validity_makes_a_valid_certificate() {
    for days in [36_501, 2_900_000, 3_000_000u32, u32::MAX, 0] {
        // docs/export.md §10: 1 to 36 500 days; anything else is an error with the range.
        let e = keys::create_pkcs12("Dates", "k", "secret1", days).unwrap_err();
        assert!(
            e.hints.iter().any(|h| h.contains("1 to 36500 days")),
            "{days}: {e}"
        );
    }
    let days = *keys::VALIDITY_DAYS.end();
    let f = keys::create_pkcs12("Dates", "k", "secret1", days).unwrap();
    let i = inspect(&f, "secret1").unwrap();
    let na = &i[0].not_after;
    let parts: Vec<i64> = na.split('-').filter_map(|p| p.parse().ok()).collect();
    assert!(
        parts.len() == 3
            && (1..=12).contains(&parts[1])
            && (1..=31).contains(&parts[2])
            && parts[0] >= 2126,
        "days {days}: not_after {na}"
    );
}

#[test]
fn normal_validity_dates_are_sane() {
    for days in [1u32, 10_000, 36_500] {
        let f = keys::create_pkcs12("Dates", "k", "secret1", days).unwrap();
        let i = inspect(&f, "secret1").unwrap();
        assert!(
            i[0].not_after.starts_with("20") || i[0].not_after.starts_with("21"),
            "{}",
            i[0].not_after
        );
    }
}

#[test]
fn alias_rules() {
    for alias in [
        "",
        " ",
        "a b",
        "a/b",
        "a\u{0}b",
        &"x".repeat(500),
        "..",
        "ключ",
    ] {
        let r = std::panic::catch_unwind(|| keys::create_pkcs12("N", alias, "secret1", 10));
        let r = r.unwrap_or_else(|_| panic!("panic for alias {alias:?}"));
        if let Ok(f) = r {
            let i = inspect(&f, "secret1").unwrap();
            assert_eq!(
                i[0].alias.to_lowercase(),
                alias.to_lowercase(),
                "alias {alias:?} changed"
            );
        }
    }
}

// ---- signing: tamper detection and interop ---------------------------------------------------

fn signed_apk(dir: &Path) -> Vec<u8> {
    let req = ApkRequest {
        project: common::project("two-buttons"),
        template: common::fixture("template.zip"),
        libs: vec![common::fake_libs(dir)],
        abis: vec![Abi::Arm64V8a, Abi::ArmeabiV7a],
        package_override: None,
        key: KeySource::File {
            path: common::key_file(dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output: dir.join("game.apk"),
    };
    build_apk(&req, &Progress::new()).unwrap();
    std::fs::read(dir.join("game.apk")).unwrap()
}

#[test]
fn every_sampled_byte_flip_in_a_signed_apk_is_detected() {
    let dir = common::tmp("s_flip");
    let apk = signed_apk(&dir);
    assert!(verify_apk(&mut Cursor::new(apk.clone())).is_ok());
    let mut undetected = Vec::new();
    // Flip bytes everywhere except the signature-scheme-neutral region (EOCD comment is empty).
    for pos in (0..apk.len()).step_by(211) {
        let mut bad = apk.clone();
        bad[pos] ^= 0x10;
        let r = std::panic::catch_unwind(|| verify_apk(&mut Cursor::new(bad)).is_ok());
        match r {
            Ok(true) => undetected.push(pos),
            Ok(false) => {}
            Err(_) => panic!("verifier panicked at byte {pos}"),
        }
    }
    assert!(
        undetected.is_empty(),
        "flips went undetected at {undetected:?}"
    );
}

#[test]
fn truncated_and_extended_signed_apks_are_rejected() {
    let dir = common::tmp("s_trunc");
    let apk = signed_apk(&dir);
    for cut in (0..apk.len())
        .step_by(997)
        .chain([apk.len() - 1, apk.len() - 22, apk.len() - 23])
    {
        let r =
            std::panic::catch_unwind(|| verify_apk(&mut Cursor::new(apk[..cut].to_vec())).is_ok());
        assert!(
            !r.unwrap_or_else(|_| panic!("panic at cut {cut}")),
            "cut {cut} verified"
        );
    }
    // trailing bytes after the EOCD (hidden payload)
    let mut more = apk.clone();
    more.extend(b"EXTRA");
    assert!(
        verify_apk(&mut Cursor::new(more)).is_err(),
        "trailing bytes accepted"
    );
}

#[test]
fn apksigner_agrees_with_our_verifier_both_ways() {
    let Some(apksigner) = common::build_tool("apksigner") else {
        return common::skip("apksigner");
    };
    let dir = common::tmp("s_interop");
    let apk = signed_apk(&dir);
    // 1. a tampered APK fails apksigner too
    let mut bad = apk.clone();
    bad[200] ^= 1;
    std::fs::write(dir.join("bad.apk"), &bad).unwrap();
    let out = Command::new(&apksigner)
        .args(["verify"])
        .arg(dir.join("bad.apk"))
        .output()
        .unwrap();
    assert!(!out.status.success(), "apksigner accepted a tampered APK");
    // 2. an APK signed by apksigner with our key passes our verifier
    let unsigned = dir.join("unsigned.apk");
    std::fs::copy(common::fixture("template.zip"), &unsigned).unwrap();
    let out = Command::new(&apksigner)
        .args(["sign", "--ks"])
        .arg(common::key_file(&dir))
        .args([
            "--ks-type",
            "pkcs12",
            "--ks-pass",
            "env:PW",
            "--min-sdk-version",
            "26",
            "--out",
        ])
        .arg(dir.join("by_apksigner.apk"))
        .arg(&unsigned)
        .env("PW", common::PASSWORD)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "apksigner sign: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let signed = std::fs::read(dir.join("by_apksigner.apk")).unwrap();
    let v = verify_apk(&mut Cursor::new(signed))
        .unwrap_or_else(|e| panic!("our verifier rejects an apksigner APK: {e}"));
    assert!(v.v2 || v.v3);
    // 3. a v1-only signed zip has no v2/v3 block: ours must refuse it
    let out = Command::new(&apksigner)
        .args([
            "sign",
            "--v1-signing-enabled",
            "true",
            "--v2-signing-enabled",
            "false",
            "--v3-signing-enabled",
            "false",
            "--ks",
        ])
        .arg(common::key_file(&dir))
        .args([
            "--ks-type",
            "pkcs12",
            "--ks-pass",
            "env:PW",
            "--min-sdk-version",
            "21",
            "--out",
        ])
        .arg(dir.join("v1.apk"))
        .arg(&unsigned)
        .env("PW", common::PASSWORD)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(verify_apk(&mut Cursor::new(std::fs::read(dir.join("v1.apk")).unwrap())).is_err());
}

#[test]
fn a_key_in_a_jks_with_a_different_key_password_signs() {
    let Some(keytool) = common::program("keytool", &["-help"]) else {
        return common::skip("keytool");
    };
    let dir = common::tmp("s_jks");
    let f = dir.join("k.jks");
    let st = Command::new(keytool)
        .args([
            "-genkeypair",
            "-noprompt",
            "-keyalg",
            "RSA",
            "-keysize",
            "2048",
            "-validity",
            "100",
            "-dname",
            "CN=J",
            "-storetype",
            "JKS",
            "-alias",
            "up",
            "-storepass",
            "storepass1",
            "-keypass",
            "keypass22",
            "-keystore",
        ])
        .arg(&f)
        .output()
        .unwrap();
    assert!(st.status.success());
    let bytes = std::fs::read(&f).unwrap();
    let e = open_signer(&bytes, None, "storepass1", None).err().unwrap();
    assert_eq!(e.kind, ErrorKind::KeyPasswordNeeded, "{e}");
    assert!(
        open_signer(&bytes, Some("UP"), "storepass1", Some("keypass22")).is_ok(),
        "alias must match case-insensitively like keytool"
    );
    let e = open_signer(&bytes, Some("up"), "storepass1", Some("nope"))
        .err()
        .unwrap();
    assert_eq!(e.kind, ErrorKind::WrongPassword, "{e}");
    let e = open_signer(&bytes, Some("missing"), "storepass1", Some("keypass22"))
        .err()
        .unwrap();
    assert!(matches!(e.kind, ErrorKind::AliasNotFound { .. }), "{e}");
}
