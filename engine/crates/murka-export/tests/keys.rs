//! Keystores (docs/export.md §11, §19.5): our PKCS#12 writer and reader always; JKS and
//! PKCS#12 files of `keytool` and `openssl` when those tools exist (skipped otherwise). Every
//! key file is made at test time in a temp folder.

mod common;

use std::path::Path;
use std::process::Command;

use murka_export::keys::{self, inspect, open_signer};
use murka_export::{ErrorKind, Signer};

fn check_signer(signer: &dyn Signer) {
    let sig = signer.sign(b"hello").unwrap();
    assert_eq!(sig.len(), 256, "RSA 2048");
    assert!(!signer.certificate_der().is_empty());
}

#[test]
fn our_pkcs12_reads_back() {
    let file = common::test_key();
    let infos = inspect(file, common::PASSWORD).unwrap();
    assert_eq!(infos.len(), 1);
    let k = &infos[0];
    assert_eq!(
        (k.alias.as_str(), k.algorithm.as_str(), k.bits),
        ("game", "RSA", 2048)
    );
    assert_eq!(k.subject, "CN=Murka Test");
    assert!(
        k.not_after.len() == 10 && k.not_after.as_bytes()[4] == b'-',
        "{}",
        k.not_after
    );
    check_signer(
        open_signer(file, None, common::PASSWORD, None)
            .unwrap()
            .as_ref(),
    );
    check_signer(
        open_signer(file, Some("GAME"), common::PASSWORD, None)
            .unwrap()
            .as_ref(),
    );
    // A key password that is not needed is ignored.
    check_signer(
        open_signer(file, None, common::PASSWORD, Some("whatever"))
            .unwrap()
            .as_ref(),
    );
}

#[test]
fn wrong_passwords_and_aliases_explain_themselves() {
    let file = common::test_key();
    let e = inspect(file, "wrong-password").unwrap_err();
    assert_eq!(e.kind, ErrorKind::WrongPassword);
    assert_eq!(
        e.to_string(),
        "the password does not open this key file\n  hint: type the keystore password you \
         chose when the key was made; passwords are case-sensitive"
    );
    let e = open_signer(file, Some("release"), common::PASSWORD, None).unwrap_err();
    assert_eq!(
        e.kind,
        ErrorKind::AliasNotFound {
            aliases: vec!["game".into()]
        }
    );
    assert_eq!(
        e.to_string(),
        "the key file has no key named \"release\"\n  hint: keys in this file: game"
    );
}

#[test]
fn unknown_formats_are_refused_with_a_hint() {
    let e = inspect(&[0xce, 0xce, 0xce, 0xce, 0, 0, 0, 2], "x").unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnsupportedKey);
    assert!(e.message.contains("JCEKS"), "{e}");
    assert!(e.to_string().contains("-deststoretype pkcs12"), "{e}");
    let e = inspect(b"-----BEGIN PRIVATE KEY-----", "x").unwrap_err();
    assert!(e.to_string().contains("openssl pkcs12 -export"), "{e}");
    let e = inspect(b"hello", "x").unwrap_err();
    assert!(e.to_string().contains("hint:"), "{e}");
    let e = inspect(&common::test_key()[..200], common::PASSWORD).unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnsupportedKey, "{e}");
}

#[test]
fn new_keys_are_checked() {
    let e = keys::create_pkcs12("Me", "bad alias", "secret", 10).unwrap_err();
    assert!(e.to_string().contains("--alias game"), "{e}");
}

// ---- interop with keytool and openssl -------------------------------------------------------

fn keytool() -> Option<std::path::PathBuf> {
    let found = common::program("keytool", &["-help"]);
    if found.is_none() {
        common::skip("keytool (JDK)");
    }
    found
}

fn openssl() -> Option<std::path::PathBuf> {
    let found = common::program("openssl", &["version"]);
    if found.is_none() {
        common::skip("openssl");
    }
    found
}

fn run(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{cmd:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `keytool -genkeypair` into `file` (passwords through keytool's environment).
fn genkeypair(keytool: &Path, file: &Path, alias: &str, extra: &[&str], key_pass: &str) {
    run(Command::new(keytool)
        .args(extra)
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
            "CN=Keytool Test, O=Murka",
        ])
        .arg("-keystore")
        .arg(file)
        .args([
            "-alias",
            alias,
            "-storepass:env",
            "STORE",
            "-keypass:env",
            "KEY",
        ])
        .env("STORE", common::PASSWORD)
        .env("KEY", key_pass));
}

#[test]
fn reads_keytool_pkcs12_modern_and_legacy() {
    let Some(keytool) = keytool() else { return };
    let dir = common::tmp("keys_keytool_p12");
    for (name, extra) in [
        ("modern.p12", &["-storetype", "PKCS12"][..]),
        (
            "legacy.p12",
            &["-storetype", "PKCS12", "-J-Dkeystore.pkcs12.legacy"][..],
        ),
    ] {
        let file = dir.join(name);
        genkeypair(&keytool, &file, "upload", extra, common::PASSWORD);
        let bytes = std::fs::read(&file).unwrap();
        let infos = inspect(&bytes, common::PASSWORD).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(infos.len(), 1, "{name}");
        assert_eq!(infos[0].alias, "upload", "{name}");
        assert_eq!(infos[0].subject, "CN=Keytool Test, O=Murka", "{name}");
        check_signer(
            open_signer(&bytes, None, common::PASSWORD, None)
                .unwrap_or_else(|e| panic!("{name}: {e}"))
                .as_ref(),
        );
        assert_eq!(
            inspect(&bytes, "nope-nope").unwrap_err().kind,
            ErrorKind::WrongPassword,
            "{name}"
        );
    }
}

#[test]
fn reads_keytool_jks_with_two_keys_and_a_separate_key_password() {
    let Some(keytool) = keytool() else { return };
    let dir = common::tmp("keys_keytool_jks");
    let file = dir.join("old.jks");
    genkeypair(
        &keytool,
        &file,
        "first",
        &["-storetype", "JKS"],
        common::PASSWORD,
    );
    genkeypair(
        &keytool,
        &file,
        "second",
        &["-storetype", "JKS"],
        "other-key-pass",
    );
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[..4], &[0xfe, 0xed, 0xfe, 0xed], "a real JKS");
    let mut aliases: Vec<String> = inspect(&bytes, common::PASSWORD)
        .unwrap()
        .into_iter()
        .map(|k| k.alias)
        .collect();
    aliases.sort();
    assert_eq!(aliases, ["first", "second"]);
    // Two keys: an alias is needed.
    let e = open_signer(&bytes, None, common::PASSWORD, None).unwrap_err();
    assert!(matches!(e.kind, ErrorKind::AliasNotFound { .. }), "{e}");
    assert!(e.to_string().contains("--alias"), "{e}");
    check_signer(
        open_signer(&bytes, Some("first"), common::PASSWORD, None)
            .unwrap()
            .as_ref(),
    );
    // The second key has its own password.
    let e = open_signer(&bytes, Some("second"), common::PASSWORD, None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::KeyPasswordNeeded, "{e}");
    let e = open_signer(&bytes, Some("second"), common::PASSWORD, Some("wrong")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::WrongPassword, "{e}");
    check_signer(
        open_signer(
            &bytes,
            Some("second"),
            common::PASSWORD,
            Some("other-key-pass"),
        )
        .unwrap()
        .as_ref(),
    );
    assert_eq!(
        inspect(&bytes, "wrong-store").unwrap_err().kind,
        ErrorKind::WrongPassword
    );
}

#[test]
fn keytool_reads_our_pkcs12() {
    let Some(keytool) = keytool() else { return };
    let dir = common::tmp("keys_keytool_reads");
    let file = common::key_file(&dir);
    let out = Command::new(&keytool)
        .args(["-list", "-v", "-storepass:env", "STORE", "-keystore"])
        .arg(&file)
        .env("STORE", common::PASSWORD)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("game"), "{text}");
    assert!(text.contains("PrivateKeyEntry"), "{text}");
    assert!(text.contains("CN=Murka Test"), "{text}");
    let sha = murka_export::fingerprint(
        &inspect(common::test_key(), common::PASSWORD).unwrap()[0].cert_sha256,
    );
    assert!(text.contains(&sha), "keytool shows SHA-256 {sha}: {text}");
}

#[test]
fn reads_openssl_pkcs12_modern_and_legacy() {
    let Some(openssl) = openssl() else { return };
    let dir = common::tmp("keys_openssl");
    let key = dir.join("key.pem");
    let cert = dir.join("cert.pem");
    run(Command::new(&openssl)
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "30",
            "-subj",
            "/CN=OpenSSL Test",
        ])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert));
    let mut legacy_ok = true;
    for (name, extra) in [("modern.p12", &[][..]), ("legacy.p12", &["-legacy"][..])] {
        let file = dir.join(name);
        let out = Command::new(&openssl)
            .args([
                "pkcs12",
                "-export",
                "-name",
                "ossl",
                "-passout",
                "env:STORE",
            ])
            .args(extra)
            .arg("-inkey")
            .arg(&key)
            .arg("-in")
            .arg(&cert)
            .arg("-out")
            .arg(&file)
            .env("STORE", common::PASSWORD)
            .output()
            .unwrap();
        if !out.status.success() {
            // OpenSSL builds without the legacy provider cannot write RC2/3DES files.
            eprintln!("SKIPPED {name}: {}", String::from_utf8_lossy(&out.stderr));
            legacy_ok = false;
            continue;
        }
        let bytes = std::fs::read(&file).unwrap();
        let infos = inspect(&bytes, common::PASSWORD).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(infos[0].alias, "ossl", "{name}");
        assert_eq!(infos[0].subject, "CN=OpenSSL Test", "{name}");
        check_signer(
            open_signer(&bytes, Some("ossl"), common::PASSWORD, None)
                .unwrap_or_else(|e| panic!("{name}: {e}"))
                .as_ref(),
        );
    }
    let _ = legacy_ok;
    // openssl reads our file and its MAC.
    let ours = common::key_file(&dir);
    run(Command::new(&openssl)
        .args(["pkcs12", "-noout", "-passin", "env:STORE", "-in"])
        .arg(&ours)
        .env("STORE", common::PASSWORD));
}
