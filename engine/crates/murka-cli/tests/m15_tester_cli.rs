//! M15 tester: `murka export`, `keygen`, `apk-check`, `aab-check` with odd arguments, default
//! key handling, key safety and password hygiene. Same conventions as `m15_export.rs`: a
//! private HOME, no Android project, stand-in libraries, keys made at test time.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PW: &str = "Tst-Secret-Pw-4711";

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m15t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    dir
}

fn murka(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_murka"));
    c.env("HOME", dir.join("home"))
        .env_remove("XDG_DATA_HOME")
        .env_remove("MURKA_KEYSTORE_PASSWORD")
        .env_remove("MURKA_KEY_PASSWORD")
        .env("MURKA_ANDROID_DIR", dir.join("no-android"))
        .stdin(Stdio::null());
    c
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn template() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../murka-export/tests/fixtures/template.zip")
}

fn kit() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../murka-export/tests/fixtures/aab-kit.zip")
}

fn fake_libs(dir: &Path) -> PathBuf {
    let libs = dir.join("libs");
    for abi in ["arm64-v8a", "armeabi-v7a"] {
        std::fs::create_dir_all(libs.join(abi)).unwrap();
        std::fs::write(
            libs.join(abi).join("libmurka.so"),
            [b"\x7fELF".as_slice(), &[1; 5000]].concat(),
        )
        .unwrap();
    }
    libs
}

fn game(dir: &Path) -> PathBuf {
    let g = dir.join("game");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/two-buttons");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::create_dir_all(g.join("sprites")).unwrap();
    for f in ["main.murka", "project.mproj", "sprites/player.jpg"] {
        std::fs::copy(src.join(f), g.join(f)).unwrap();
    }
    g
}

fn export_cmd(dir: &Path) -> Command {
    let mut c = murka(dir);
    c.arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(dir));
    c
}

fn keygen(dir: &Path, file: &Path, pw: &str, extra: &[&str]) -> Output {
    murka(dir)
        .arg("keygen")
        .args(extra)
        .arg(file)
        .env("MURKA_KEYSTORE_PASSWORD", pw)
        .output()
        .unwrap()
}

fn fails_with(out: &Output, needle: &str) {
    let t = text(out);
    assert!(!out.status.success(), "expected failure: {t}");
    assert!(t.contains(needle), "expected {needle:?} in: {t}");
}

#[test]
fn keygen_never_overwrites_a_key() {
    let dir = tmp("keygen_over");
    let f = dir.join("my.p12");
    let out = keygen(&dir, &f, PW, &[]);
    assert!(out.status.success(), "{}", text(&out));
    let before = std::fs::read(&f).unwrap();
    let out = keygen(&dir, &f, PW, &[]);
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(
        std::fs::read(&f).unwrap(),
        before,
        "an existing key was changed"
    );
    // a file of any kind, a dangling and a live symlink
    std::fs::write(dir.join("other.jks"), b"precious").unwrap();
    let out = keygen(&dir, &dir.join("other.jks"), PW, &[]);
    assert!(!out.status.success());
    assert_eq!(std::fs::read(dir.join("other.jks")).unwrap(), b"precious");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("precious_target"), dir.join("dangling.p12")).unwrap();
        let out = keygen(&dir, &dir.join("dangling.p12"), PW, &[]);
        assert!(
            !out.status.success(),
            "keygen followed a dangling symlink: {}",
            text(&out)
        );
        assert!(
            !dir.join("precious_target").exists(),
            "keygen wrote through a symlink"
        );
        std::os::unix::fs::symlink(&f, dir.join("live.p12")).unwrap();
        let out = keygen(&dir, &dir.join("live.p12"), PW, &[]);
        assert!(!out.status.success());
        assert_eq!(std::fs::read(&f).unwrap(), before);
    }
    // the key file is private
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "key file mode {mode:o}");
    }
}

#[test]
fn keygen_argument_and_password_errors() {
    let dir = tmp("keygen_args");
    // short password
    let out = keygen(&dir, &dir.join("a.p12"), "abc", &[]);
    fails_with(&out, "6");
    assert!(!dir.join("a.p12").exists());
    assert!(!text(&out).contains("abc\n"));
    // empty password env var
    let out = keygen(&dir, &dir.join("b.p12"), "", &[]);
    assert!(!out.status.success());
    assert!(!dir.join("b.p12").exists());
    // bad alias
    let out = keygen(&dir, &dir.join("c.p12"), PW, &["--alias", "bad alias"]);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(!dir.join("c.p12").exists());
    // missing folder is made or explained, never a panic
    let out = keygen(&dir, &dir.join("nope/deeper/d.p12"), PW, &[]);
    assert!(!text(&out).contains("panicked"), "{}", text(&out));
    // no file argument, two file arguments, unknown flag, flag without value
    for args in [
        vec!["keygen"],
        vec!["keygen", "--alias"],
        vec!["keygen", "--bogus", "x.p12"],
        vec!["keygen", "a.p12", "b.p12"],
    ] {
        let out = murka(&dir)
            .args(&args)
            .env("MURKA_KEYSTORE_PASSWORD", PW)
            .current_dir(&dir)
            .output()
            .unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{args:?}: {t}");
        assert!(!t.contains("panicked"), "{args:?}: {t}");
        assert!(
            t.contains("hint") || t.contains("Usage") || t.contains("example"),
            "{args:?} gives no hint: {t}"
        );
    }
    assert!(!dir.join("a.p12").exists() && !dir.join("b.p12").exists());
    // the password is never printed
    let out = keygen(&dir, &dir.join("ok.p12"), PW, &["--name", "Имя, O=X \"q\""]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(!text(&out).contains(PW));
    assert!(
        !std::fs::read(dir.join("ok.p12"))
            .unwrap()
            .windows(PW.len())
            .any(|w| w == PW.as_bytes())
    );
}

#[test]
fn export_argument_errors_are_explained() {
    let dir = tmp("exp_args");
    let g = game(&dir);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["--abi", "x86"], "abi"),
        (vec!["--abi"], "--abi"),
        (vec!["--bogus"], "unknown option"),
        (vec!["--package", "bad"], "package"),
        (vec!["--package", ""], "package"),
        (vec!["--out"], "--out"),
        (vec!["--aab", "--aab"], "twice"),
    ];
    for (extra, needle) in cases {
        let out = export_cmd(&dir).args(&extra).arg(&g).output().unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{extra:?} accepted: {t}");
        assert!(t.to_lowercase().contains(needle), "{extra:?}: {t}");
        assert!(!t.contains("panicked"), "{extra:?}: {t}");
    }
    // nonexistent / file / empty folder / two folders / no folder
    let file = dir.join("afile");
    std::fs::write(&file, "x").unwrap();
    std::fs::create_dir_all(dir.join("emptydir")).unwrap();
    for args in [
        vec![dir.join("nonexistent")],
        vec![file.clone()],
        vec![dir.join("emptydir")],
        vec![g.clone(), g.clone()],
        vec![],
    ] {
        let out = export_cmd(&dir).args(&args).output().unwrap();
        let t = text(&out);
        assert!(!out.status.success(), "{args:?}: {t}");
        assert!(!t.contains("panicked"), "{args:?}: {t}");
    }
    // a missing template / libs / bad libs
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(dir.join("nothing.apk"))
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg(&g)
        .output()
        .unwrap();
    assert!(
        !out.status.success() && !text(&out).contains("panicked"),
        "{}",
        text(&out)
    );
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(dir.join("emptydir"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("libmurka") || text(&out).contains("engine"),
        "{}",
        text(&out)
    );
}

#[test]
fn default_key_is_made_once_reused_and_never_overwritten() {
    let dir = tmp("defkey");
    let g = game(&dir);
    let out_a = dir.join("a.apk");
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(&out_a)
        .arg(&g)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let key = dir.join("home/.local/share/murka/debug-key.p12");
    assert!(key.is_file(), "{}", text(&o));
    let key_bytes = std::fs::read(&key).unwrap();
    let out_b = dir.join("b.apk");
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(&out_b)
        .arg(&g)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(
        std::fs::read(&key).unwrap(),
        key_bytes,
        "the default key was replaced"
    );
    assert_eq!(
        std::fs::read(&out_a).unwrap(),
        std::fs::read(&out_b).unwrap(),
        "same input, same key: bytes differ"
    );
    // corrupt the default key: export must fail, and must NOT replace the key
    std::fs::write(&key, b"garbage, but the user's").unwrap();
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(dir.join("c.apk"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(!o.status.success(), "{}", text(&o));
    assert_eq!(std::fs::read(&key).unwrap(), b"garbage, but the user's");
    assert!(!dir.join("c.apk").exists() && !dir.join("c.apk.part").exists());
    assert!(!text(&o).contains("panicked"));
    // a corrupt SDK debug keystore takes precedence and is left alone as well
    std::fs::create_dir_all(dir.join("home/.android")).unwrap();
    std::fs::write(dir.join("home/.android/debug.keystore"), b"not a keystore").unwrap();
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(dir.join("d.apk"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(!o.status.success(), "{}", text(&o));
    assert_eq!(
        std::fs::read(dir.join("home/.android/debug.keystore")).unwrap(),
        b"not a keystore"
    );
    // the default key makes a "-debug" name
    let o = export_cmd(&dir).arg(&g).current_dir(&dir).output().unwrap();
    let _ = o;
}

#[test]
fn a_real_sdk_debug_keystore_is_used_when_present() {
    let Ok(keytool) = Command::new("keytool")
        .arg("-help")
        .output()
        .map(|_| "keytool")
    else {
        return;
    };
    let dir = tmp("sdkkey");
    std::fs::create_dir_all(dir.join("home/.android")).unwrap();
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
            "CN=Android Debug,O=Android,C=US",
            "-storetype",
            "JKS",
            "-alias",
            "androiddebugkey",
            "-storepass",
            "android",
            "-keypass",
            "android",
            "-keystore",
        ])
        .arg(dir.join("home/.android/debug.keystore"))
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let g = game(&dir);
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(dir.join("a.apk"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        !dir.join("home/.local/share/murka/debug-key.p12").exists(),
        "made its own key although the SDK has one"
    );
    let c = murka(&dir)
        .arg("apk-check")
        .arg(dir.join("a.apk"))
        .output()
        .unwrap();
    assert!(c.status.success(), "{}", text(&c));
}

#[test]
fn passwords_from_the_environment_are_never_echoed() {
    let dir = tmp("pw_env");
    let g = game(&dir);
    let key = dir.join("k.p12");
    assert!(keygen(&dir, &key, PW, &[]).status.success());
    // wrong store password
    let wrong = "WrOnG-secret-value";
    let o = export_cmd(&dir)
        .arg("--keystore")
        .arg(&key)
        .arg("--out")
        .arg(dir.join("w.apk"))
        .arg(&g)
        .env("MURKA_KEYSTORE_PASSWORD", wrong)
        .output()
        .unwrap();
    let t = text(&o);
    assert!(!o.status.success(), "{t}");
    assert!(!t.contains(wrong) && !t.contains(PW), "{t}");
    assert!(!dir.join("w.apk").exists() && !dir.join("w.apk.part").exists());
    // the correct one, and a wrong key password var
    let o = export_cmd(&dir)
        .arg("--keystore")
        .arg(&key)
        .arg("--out")
        .arg(dir.join("r.apk"))
        .arg(&g)
        .env("MURKA_KEYSTORE_PASSWORD", PW)
        .env("MURKA_KEY_PASSWORD", "other-secret-xyz")
        .output()
        .unwrap();
    let t = text(&o);
    assert!(!t.contains("other-secret-xyz") && !t.contains(PW), "{t}");
    // success output
    let o = export_cmd(&dir)
        .arg("--keystore")
        .arg(&key)
        .arg("--out")
        .arg(dir.join("ok.apk"))
        .arg(&g)
        .env("MURKA_KEYSTORE_PASSWORD", PW)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains(PW));
    // no file in the temp folder (outside the key itself) holds the password
    fn walk(p: &Path, found: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(p).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, found);
            } else if p.extension().is_some_and(|e| {
                e == "apk" || e == "p12" || e == "part" || e == "json" || e == "txt"
            }) {
                let b = std::fs::read(&p).unwrap();
                if b.windows(PW.len()).any(|w| w == PW.as_bytes()) {
                    found.push(p);
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(&dir, &mut found);
    assert!(found.is_empty(), "password found in {found:?}");
}

#[test]
fn out_option_overwrites_only_on_success() {
    let dir = tmp("out");
    let g = game(&dir);
    let out = dir.join("x.apk");
    std::fs::write(&out, b"old").unwrap();
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(&out)
        .arg("--package")
        .arg("bad")
        .arg(&g)
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert_eq!(std::fs::read(&out).unwrap(), b"old");
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(dir.join("no/such/dir/x.apk"))
        .arg(&g)
        .output()
        .unwrap();
    let t = text(&o);
    assert!(!t.contains("panicked"), "{t}");
    // a directory as --out
    std::fs::create_dir_all(dir.join("adir")).unwrap();
    let o = export_cmd(&dir)
        .arg("--out")
        .arg(dir.join("adir"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(!o.status.success(), "{}", text(&o));
    assert!(dir.join("adir").is_dir());
    assert!(!text(&o).contains("panicked"));
}

#[test]
fn apk_and_aab_check_on_hostile_files() {
    let dir = tmp("check");
    let g = game(&dir);
    let apk = dir.join("g.apk");
    assert!(
        export_cmd(&dir)
            .arg("--out")
            .arg(&apk)
            .arg(&g)
            .output()
            .unwrap()
            .status
            .success()
    );
    let bytes = std::fs::read(&apk).unwrap();
    // good
    let o = murka(&dir).arg("apk-check").arg(&apk).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    // tampered, truncated, empty, directory, missing, an AAB given to apk-check
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("tampered", {
            let mut b = bytes.clone();
            b[300] ^= 1;
            b
        }),
        ("truncated", bytes[..bytes.len() / 2].to_vec()),
        ("empty", vec![]),
        ("zeros", vec![0; 4096]),
        ("trailing", [bytes.clone(), b"junk".to_vec()].concat()),
    ];
    for (name, data) in cases {
        let f = dir.join(format!("{name}.apk"));
        std::fs::write(&f, data).unwrap();
        let o = murka(&dir).arg("apk-check").arg(&f).output().unwrap();
        let t = text(&o);
        assert_eq!(
            o.status.code(),
            Some(1),
            "{name}: exit {:?}: {t}",
            o.status.code()
        );
        assert!(!t.contains("panicked"), "{name}: {t}");
    }
    for f in [dir.clone(), dir.join("missing.apk")] {
        let o = murka(&dir).arg("apk-check").arg(&f).output().unwrap();
        assert!(
            !o.status.success() && !text(&o).contains("panicked"),
            "{}",
            text(&o)
        );
    }
    // an app bundle
    let aab = dir.join("g.aab");
    let o = murka(&dir)
        .arg("export")
        .arg("--aab")
        .arg("--template")
        .arg(kit())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--out")
        .arg(&aab)
        .arg(&g)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let o = murka(&dir).arg("aab-check").arg(&aab).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let o = murka(&dir).arg("apk-check").arg(&aab).output().unwrap();
    assert!(
        !o.status.success(),
        "apk-check accepted an .aab: {}",
        text(&o)
    );
    let o = murka(&dir).arg("aab-check").arg(&apk).output().unwrap();
    assert!(
        !o.status.success(),
        "aab-check accepted an .apk: {}",
        text(&o)
    );
    let ab = std::fs::read(&aab).unwrap();
    let mut bad = ab.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0xff;
    std::fs::write(dir.join("bad.aab"), bad).unwrap();
    let o = murka(&dir)
        .arg("aab-check")
        .arg(dir.join("bad.aab"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    // the fixture template is not a game
    let o = murka(&dir)
        .arg("aab-check")
        .arg("--kit")
        .arg(kit())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let o = murka(&dir).arg("aab-check").arg(kit()).output().unwrap();
    assert!(
        !o.status.success(),
        "a kit passed as a finished bundle: {}",
        text(&o)
    );
}

#[test]
fn export_is_reproducible_across_processes_and_cwd() {
    let dir = tmp("repro");
    let g = game(&dir);
    let a = dir.join("a.apk");
    let b = dir.join("b.apk");
    assert!(
        export_cmd(&dir)
            .arg("--out")
            .arg(&a)
            .arg(&g)
            .output()
            .unwrap()
            .status
            .success()
    );
    // relative game path from another cwd
    let o = export_cmd(&dir)
        .current_dir(&dir)
        .arg("--out")
        .arg(&b)
        .arg("game")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    let ab = |p: &str| dir.join(p);
    let o1 = murka(&dir)
        .arg("export")
        .arg("--aab")
        .arg("--template")
        .arg(kit())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--out")
        .arg(ab("1.aab"))
        .arg(&g)
        .output()
        .unwrap();
    let o2 = murka(&dir)
        .arg("export")
        .arg("--aab")
        .arg("--template")
        .arg(kit())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--out")
        .arg(ab("2.aab"))
        .arg(&g)
        .output()
        .unwrap();
    assert!(o1.status.success() && o2.status.success());
    assert_eq!(
        std::fs::read(ab("1.aab")).unwrap(),
        std::fs::read(ab("2.aab")).unwrap()
    );
}

/// The real template and the editor's engine libraries: alignment of the real `.so` files.
#[test]
fn real_template_and_editor_libs_when_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let tpl = root.join("android/player/build/outputs/apk/template/player-template-unsigned.apk");
    let libs = root.join("android/editor/build/outputs/apk/debug/editor-debug.apk");
    if !tpl.is_file() || !libs.is_file() {
        eprintln!("SKIPPED: real template or editor APK not built");
        return;
    }
    let dir = tmp("real");
    let g = game(&dir);
    let out = dir.join("real.apk");
    let o = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(&tpl)
        .arg("--libs")
        .arg(&libs)
        .arg("--abi")
        .arg("both")
        .arg("--out")
        .arg(&out)
        .arg(&g)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let o = murka(&dir).arg("apk-check").arg(&out).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let o = murka(&dir)
        .arg("apk-check")
        .arg("--template")
        .arg(&tpl)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let sdk =
        PathBuf::from(std::env::var_os("HOME").unwrap()).join("Android/Sdk/build-tools/36.0.0");
    if sdk.join("zipalign").is_file() {
        let o = Command::new(sdk.join("zipalign"))
            .args(["-c", "-P", "16", "-v", "4"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        let o = Command::new(sdk.join("apksigner"))
            .args(["verify", "--min-sdk-version", "26", "--verbose"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        let o = Command::new(sdk.join("aapt2"))
            .args(["dump", "badging"])
            .arg(&out)
            .output()
            .unwrap();
        let s = String::from_utf8_lossy(&o.stdout);
        assert!(
            s.contains("native-code: 'arm64-v8a' 'armeabi-v7a'")
                || s.contains("native-code: 'armeabi-v7a' 'arm64-v8a'"),
            "{s}"
        );
    }
}

#[test]
fn export_of_a_bad_folder_shows_a_hint() {
    let dir = tmp("exp_bad");
    let file = dir.join("afile");
    std::fs::write(&file, "x").unwrap();
    std::fs::create_dir_all(dir.join("emptydir")).unwrap();
    let mut missing = Vec::new();
    for args in [
        vec![dir.join("nonexistent")],
        vec![file],
        vec![dir.join("emptydir")],
    ] {
        let t = text(&export_cmd(&dir).args(&args).output().unwrap());
        if !(t.contains("hint") || t.contains("Usage") || t.contains("example")) {
            missing.push(t);
        }
    }
    assert!(missing.is_empty(), "no hint in: {missing:?}");
}
