//! M15 tester: the editor's JNI-side export logic (`src/export.rs`: request parsing, JSON
//! answers, key files). The crate is a cdylib, so the module is compiled into this test
//! with `#[path]` instead of being linked.
#![allow(dead_code)]

#[path = "../src/export.rs"]
mod export;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use export::*;
use murka_export::{ErrorKind, ExportError, Progress, Zeroizing};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m15t_android_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Validates JSON with python3 when installed (None when it is not).
fn json_ok(text: &str) -> Option<bool> {
    let mut child = Command::new("python3")
        .args([
            "-I",
            "-c",
            "import json,sys; json.loads(sys.stdin.buffer.read().decode('utf-8'))",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .ok()?;
    Some(child.wait().ok()?.success())
}

fn quote(p: &str) -> String {
    murka_core::format::syntax::quote(p)
}

#[test]
fn error_answers_are_valid_json_for_hostile_text() {
    for msg in [
        "plain",
        "quote \" backslash \\ slash /",
        "line\nbreak\ttab\r",
        "\u{0}\u{1}\u{1f}\u{7f}",
        "Ж 日本 \u{1F431} \u{2028}\u{2029}",
        &"x".repeat(100_000),
    ] {
        let e = ExportError::new(ErrorKind::BadProject, msg).hint(msg);
        let j = error_json(&e);
        if let Some(ok) = json_ok(&j) {
            assert!(
                ok,
                "invalid JSON for {:?}: {}",
                &msg[..msg.len().min(20)],
                &j[..j.len().min(200)]
            );
        }
        let e = ExportError::new(
            ErrorKind::AliasNotFound {
                aliases: vec![msg.to_owned(), "b".into()],
            },
            msg,
        );
        if let Some(ok) = json_ok(&error_json(&e)) {
            assert!(ok);
        }
    }
}

#[test]
fn hostile_requests_are_errors_with_hints_not_panics() {
    let base = "mexport 1\n\nproject = \"/p\"\ntemplate = \"/t.apk\"\nlibs = []\nabis = [\"arm64-v8a\"]\nkey = \"/k.p12\"\noutputDir = \"/out\"\n";
    assert!(Request::parse(base).is_ok());
    let bad: Vec<String> = vec![
        String::new(),
        "mexport 2\n".into(),
        "export 1\n".into(),
        base.replace("mexport 1", "mexport 1\nmexport 1"),
        base.replace("libs = []", "libs = \"x\""),
        base.replace("libs = []", "libs = [1, 2]"),
        base.replace("[\"arm64-v8a\"]", "[]"),
        base.replace("[\"arm64-v8a\"]", "[1]"),
        base.replace("[\"arm64-v8a\"]", "[\"x86_64\"]"),
        base.replace("[\"arm64-v8a\"]", "[\"ARM64-V8A\"]"),
        format!("{base}defaultKey = 1\n"),
        format!("{base}defaultKey = \"true\"\n"),
        format!("{base}format = \"AAB\"\n"),
        format!("{base}format = 5\n"),
        format!("{base}extra = 1\n"),
        format!("{base}alias = 5\n"),
        base.replace("project = \"/p\"", "project = \"\""),
        base.replace("project = \"/p\"", "project = nil"),
        base.replace("outputDir = \"/out\"", "outputDir = [\"/out\"]"),
        format!("{base}project = \"/other\"\n"),
        "mexport 1\n\nproject = \"unterminated\n".into(),
        format!("{base}\u{0}"),
        "\u{feff}mexport 1\n".into(),
    ];
    for (i, text) in bad.iter().enumerate() {
        let r = std::panic::catch_unwind(|| Request::parse(text));
        let r = r.unwrap_or_else(|_| panic!("panic on bad request #{i}"));
        match r {
            Err(e) => assert!(!e.hints.is_empty(), "request #{i} error has no hint: {e}"),
            Ok(r) => panic!("bad request #{i} accepted: {r:?}"),
        }
    }
    // a huge request
    let big = format!("{base}libs = [{}]\n", "\"/x\", ".repeat(200_000) + "\"/y\"");
    let r = Request::parse(&big);
    eprintln!(
        "huge request: {}",
        if r.is_ok() { "accepted" } else { "refused" }
    );
}

fn setup(dir: &Path) -> (PathBuf, String) {
    std::fs::create_dir_all(dir.join("libs/arm64-v8a")).unwrap();
    std::fs::create_dir_all(dir.join("libs/armeabi-v7a")).unwrap();
    for abi in ["arm64-v8a", "armeabi-v7a"] {
        std::fs::write(
            dir.join("libs").join(abi).join("libmurka.so"),
            [b"\x7fELF".as_slice(), &[3; 4000]].concat(),
        )
        .unwrap();
    }
    let key = dir.join("keys/k.p12");
    let a = keystore_create_json(&key, "secret1", "game", "Test", 30);
    assert!(a.contains("\"ok\":true"), "{a}");
    let request = format!(
        "mexport 1\n\nproject = {}\ntemplate = {}\nlibs = [{}]\nabis = [\"arm64-v8a\", \"armeabi-v7a\"]\nkey = {}\noutputDir = {}\n",
        quote(
            &root()
                .join("../../tests/projects/two-buttons")
                .to_string_lossy()
        ),
        quote(
            &root()
                .join("../murka-export/tests/fixtures/template.zip")
                .to_string_lossy()
        ),
        quote(&dir.join("libs").to_string_lossy()),
        quote(&key.to_string_lossy()),
        quote(&dir.join("out").to_string_lossy()),
    );
    (key, request)
}

#[test]
fn run_export_answers_for_every_failure_are_valid_json_and_leave_no_files() {
    let dir = tmp("run");
    let (key, request) = setup(&dir);
    let p = Progress::new();
    let ok = run_export_json(&p, &request, Zeroizing::new("secret1".into()), None);
    assert!(ok.starts_with("{\"ok\":true"), "{ok}");
    if let Some(v) = json_ok(&ok) {
        assert!(v, "{ok}");
    }
    assert!(
        ok.contains("\"warningKinds\":[\"examplePackage\",\"noIcon\"]"),
        "{ok}"
    );
    // wrong password, with the answer naming no password
    for pw in ["", "nope", "secret1 "] {
        let a = run_export_json(&Progress::new(), &request, Zeroizing::new(pw.into()), None);
        assert!(a.contains("\"kind\":\"wrongPassword\""), "{pw:?}: {a}");
        assert!(
            pw.is_empty() || !a.contains(pw) || pw == "nope" && !a.contains("\"nope\""),
            "{a}"
        );
    }
    // a missing key, a key replaced by garbage, a missing template, a missing project
    let cases: Vec<(String, &str)> = vec![
        (
            request.replace(&key.to_string_lossy().to_string(), "/nonexistent/k.p12"),
            "io",
        ),
        (
            request.replace("template.zip", "nothing.zip"),
            "brokenTemplate",
        ),
        (request.replace("two-buttons", "no-such-game"), "badProject"),
    ];
    for (r, kind) in cases {
        let a = run_export_json(&Progress::new(), &r, Zeroizing::new("secret1".into()), None);
        assert!(a.contains("\"ok\":false"), "{a}");
        assert!(
            a.contains(&format!("\"kind\":\"{kind}\"")),
            "expected {kind}: {a}"
        );
        assert!(json_ok(&a).unwrap_or(true), "{a}");
    }
    std::fs::write(dir.join("garbage.p12"), b"garbage").unwrap();
    let a = run_export_json(
        &Progress::new(),
        &request.replace(
            &key.to_string_lossy().to_string(),
            &dir.join("garbage.p12").to_string_lossy(),
        ),
        Zeroizing::new("secret1".into()),
        None,
    );
    assert!(
        a.contains("\"ok\":false") && a.contains("unsupportedKey"),
        "{a}"
    );
    // nothing but the one good APK in out/
    let files: Vec<String> = std::fs::read_dir(dir.join("out"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
}

#[test]
fn hostile_game_names_stay_inside_the_output_folder() {
    let dir = tmp("names");
    let (_key, request) = setup(&dir);
    for name in [
        "../../evil",
        "a/b\\c",
        "..",
        ".",
        "\u{1F431}\u{1F431}",
        &"Я".repeat(400),
        "con:",
        "-rf",
        "CON",
        "name\nwith newline",
        "x\u{202e}gpa.exe",
    ] {
        let game = dir.join("game");
        let _ = std::fs::remove_dir_all(&game);
        std::fs::create_dir_all(game.join("sprites")).unwrap();
        let src = root().join("../../tests/projects/two-buttons");
        for f in ["main.murka", "sprites/player.jpg"] {
            std::fs::copy(src.join(f), game.join(f)).unwrap();
        }
        let m = std::fs::read_to_string(src.join("project.mproj"))
            .unwrap()
            .replace(
                "Two Buttons",
                &name.replace('\\', "\\\\").replace('\n', " "),
            );
        std::fs::write(game.join("project.mproj"), m).unwrap();
        let req = request.replace(
            &root()
                .join("../../tests/projects/two-buttons")
                .to_string_lossy()
                .to_string(),
            &game.to_string_lossy(),
        );
        let a = run_export_json(
            &Progress::new(),
            &req,
            Zeroizing::new("secret1".into()),
            None,
        );
        assert!(a.contains("\"ok\":true"), "name {name:?}: {a}");
        assert!(json_ok(&a).unwrap_or(true), "{a}");
        let produced: Vec<PathBuf> = std::fs::read_dir(dir.join("out"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        for f in &produced {
            let fname = f.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                fname.len() <= 255,
                "file name too long ({}): {name:?}",
                fname.len()
            );
            assert_eq!(f.parent().unwrap(), dir.join("out"));
        }
        assert!(!dir.join("evil-1.0.0.apk").exists() && !dir.join("../evil-1.0.0.apk").exists());
        let _ = std::fs::remove_dir_all(dir.join("out"));
    }
}

#[test]
fn key_files_are_never_replaced_and_inputs_are_checked() {
    let dir = tmp("keys");
    let key = dir.join("a/b/k.p12");
    let a = keystore_create_json(&key, "secret1", "game", "Me", 30);
    assert!(a.contains("\"ok\":true"), "{a}");
    let before = std::fs::read(&key).unwrap();
    let a = keystore_create_json(&key, "secret2", "game", "Me", 30);
    assert!(a.contains("\"ok\":false"), "{a}");
    assert_eq!(std::fs::read(&key).unwrap(), before);
    for (pw, alias) in [
        ("short", "game"),
        ("", "game"),
        ("secret1", ""),
        ("secret1", "bad alias"),
        ("secret1", "x/y"),
    ] {
        let f = dir.join(format!("n_{}_{}.p12", pw.len(), alias.len()));
        let a = keystore_create_json(&f, pw, alias, "Me", 30);
        assert!(a.contains("\"ok\":false"), "pw {pw:?} alias {alias:?}: {a}");
        assert!(!f.exists(), "a file was made for pw {pw:?} alias {alias:?}");
        assert!(!f.with_extension("part").exists());
    }
    // inspect: wrong password, directory, missing
    assert!(keystore_inspect_json(&key, "wrong1").contains("wrongPassword"));
    assert!(keystore_inspect_json(&dir, "x").contains("\"ok\":false"));
    assert!(keystore_inspect_json(&dir.join("none"), "x").contains("\"ok\":false"));
    // a non-ASCII password (Java char[] with surrogates and a lone surrogate)
    let units: Vec<u16> = "пароль\u{1F511}".encode_utf16().collect();
    let pw = password_from_utf16(&units);
    assert_eq!(&*pw, "пароль\u{1F511}");
    let lone = password_from_utf16(&[0x61, 0xD800, 0x62]);
    assert_eq!(&*lone, "a\u{FFFD}b");
    let f = dir.join("uni.p12");
    assert!(keystore_create_json(&f, &pw, "game", "U", 30).contains("\"ok\":true"));
    assert!(keystore_inspect_json(&f, &pw).contains("\"ok\":true"));
}

#[test]
fn key_staging_file_does_not_touch_neighbours() {
    let dir = tmp("staging");
    std::fs::write(dir.join("k.part"), b"someone else's data").unwrap();
    let a = keystore_create_json(&dir.join("k.p12"), "secret1", "game", "Me", 30);
    assert!(a.contains("\"ok\":true"), "{a}");
    assert_eq!(
        std::fs::read(dir.join("k.part")).unwrap(),
        b"someone else's data"
    );
    // A file in the way of the staging name is never overwritten or deleted.
    std::fs::write(dir.join("j.p12.part"), b"in the way").unwrap();
    let a = keystore_create_json(&dir.join("j.p12"), "secret1", "game", "Me", 30);
    assert!(
        a.contains("\"ok\":false") && a.contains("j.p12.part"),
        "{a}"
    );
    assert_eq!(
        std::fs::read(dir.join("j.p12.part")).unwrap(),
        b"in the way"
    );
    assert!(!dir.join("j.p12").exists());
}

#[test]
fn key_validity_days_out_of_range_are_refused() {
    let dir = tmp("days");
    for days in [0, -1, i32::MIN, 36_501, i32::MAX] {
        let f = dir.join(format!("d{days}.p12"));
        let a = keystore_create_json(&f, "secret1", "game", "Me", days);
        assert!(
            a.contains("\"ok\":false") && a.contains("1 to 36500 days"),
            "{days}: {a}"
        );
        assert!(!f.exists());
    }
    let f = dir.join("max.p12");
    assert!(keystore_create_json(&f, "secret1", "game", "Me", 36_500).contains("\"ok\":true"));
}

#[test]
fn progress_codes_stay_in_range() {
    let p = Progress::new();
    assert_eq!(progress_code(&p), 0);
    p.cancel();
    assert!(progress_code(&p) >= 0);
}
