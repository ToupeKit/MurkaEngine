//! M15: `murka export` on `murka-export` (docs/export.md §12, §19), `murka keygen` in Rust and
//! `murka apk-check`, through the binary. The template is murka-export's aapt2 fixture and the
//! engine libraries are stand-ins, so no Gradle or Android build runs. `HOME` points into a
//! temp folder, so the developer's own keys are never touched; keys are made at test time.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PASSWORD: &str = "cli-test-pass";

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m15_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    dir
}

/// `murka` with a private HOME, no password variables and no Android project.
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

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_name() == "export" {
            continue;
        }
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// A copy of `engine/examples/catgame` (without its `export/` folder).
fn catgame(dir: &Path) -> PathBuf {
    let game = dir.join("catgame");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/catgame"),
        &game,
    );
    game
}

fn export(dir: &Path, game: &Path, extra: &[&str]) -> Output {
    murka(dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(dir))
        .args(extra)
        .arg(game)
        .output()
        .unwrap()
}

fn apk_check(dir: &Path, apk: &Path, extra: &[&str]) -> Output {
    murka(dir)
        .arg("apk-check")
        .args(extra)
        .arg(apk)
        .output()
        .unwrap()
}

/// `SHA-256: AB:CD...` / `signer SHA-256: ...` of an output.
fn sha_in(text: &str) -> String {
    text.lines()
        .find_map(|l| l.split("SHA-256").nth(1))
        .map(|s| s.trim_start_matches(':').trim().to_owned())
        .unwrap_or_default()
}

#[test]
fn exports_the_cat_game_with_the_default_test_key() {
    let dir = tmp("default_key");
    let game = catgame(&dir);
    // A key put into the game folder by mistake must not ship.
    std::fs::write(game.join("oops.jks"), "not a real key").unwrap();
    let out = export(&dir, &game, &[]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("Google Play"), "the com.example warning: {t}");
    assert!(t.contains("making the default test key"), "{t}");
    let key = dir.join("home/.local/share/murka/debug-key.p12");
    assert!(key.is_file(), "{t}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let apk = game.join("export/Котик_и_рыбки-1.0.0-debug.apk");
    // The APK's path is the last line on stdout (after the check's summary).
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.lines().last(),
        Some(apk.display().to_string().as_str())
    );
    let bytes = std::fs::read(&apk).unwrap();
    assert!(
        !bytes.windows(8).any(|w| w == b"oops.jks"),
        "the key was packed"
    );

    let check = apk_check(&dir, &apk, &[]);
    let c = text(&check);
    assert!(check.status.success(), "{c}");
    for want in [
        "com.example.catgame",
        "1.0.0 (code 1)",
        "Котик и рыбки",
        "sensorLandscape",
        "arm64-v8a, armeabi-v7a",
        "v2 + v3 verified",
        "ok: aligned and signed",
    ] {
        assert!(c.contains(want), "{want}: {c}");
    }
    assert_eq!(sha_in(&c), sha_in(&t), "the same signer");

    // Again: the default key is reused, the APK replaced.
    let again = export(&dir, &game, &["--abi", "arm64-v8a"]);
    let t2 = text(&again);
    assert!(
        again.status.success() && !t2.contains("making the default"),
        "{t2}"
    );
    assert_eq!(sha_in(&t2), sha_in(&t));
    let c = text(&apk_check(&dir, &apk, &[]));
    assert!(c.contains("ABIs          arm64-v8a\n"), "{c}");
    // The export folder of the first run is not packed by the second.
    assert!(
        !std::fs::read(&apk)
            .unwrap()
            .windows(7)
            .any(|w| w == b"export/")
    );
}

#[test]
fn keygen_then_export_with_the_key() {
    let dir = tmp("own_key");
    let key = dir.join("my-games.p12");
    let out = murka(&dir)
        .args(["keygen", "--name", "Мурка Studio", "--alias", "upload"])
        .arg(&key)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("KEEP IT SAFE") && !t.contains(PASSWORD), "{t}");
    let key_sha = sha_in(&t);
    assert_eq!(key_sha.len(), 95, "{t}");

    let game = catgame(&dir);
    let out_file = dir.join("custom.apk");
    let out = export(
        &dir,
        &game,
        &[
            "--keystore",
            key.to_str().unwrap(),
            "--package",
            "com.yourname.cats",
            "--out",
            out_file.to_str().unwrap(),
        ],
    );
    // Without a terminal and without the variable: it says what to set.
    let t = text(&out);
    assert!(
        !out.status.success() && t.contains("MURKA_KEYSTORE_PASSWORD"),
        "{t}"
    );
    assert!(!out_file.exists());

    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--keystore")
        .arg(&key)
        .args(["--package", "com.yourname.cats", "--out"])
        .arg(&out_file)
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains(PASSWORD), "{t}");
    assert!(t.contains("write package = \"com.yourname.cats\""), "{t}");
    assert_eq!(sha_in(&t), key_sha);
    let c = text(&apk_check(&dir, &out_file, &[]));
    assert!(c.contains("com.yourname.cats") && c.contains("ok:"), "{c}");
    assert_eq!(sha_in(&c), key_sha);

    // A wrong password.
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", "not-the-password")
        .output()
        .unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("the password does not open this key file") && t.contains("hint:"),
        "{t}"
    );
    // A wrong alias lists the right ones.
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--keystore")
        .arg(&key)
        .args(["--alias", "release"])
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        t.contains("no key named \"release\"") && t.contains("keys in this file: upload"),
        "{t}"
    );
    // The SDK's apksigner accepts the APK, when installed.
    let apksigner = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Android/Sdk/build-tools/36.0.0/apksigner"))
        .filter(|p| p.is_file());
    match apksigner {
        Some(apksigner) => {
            let out = Command::new(apksigner)
                .arg("verify")
                .arg(&out_file)
                .output()
                .unwrap();
            assert!(out.status.success(), "apksigner: {}", text(&out));
        }
        None => eprintln!("SKIPPED: apksigner not found"),
    }
}

#[test]
fn apk_check_of_templates_and_broken_files() {
    let dir = tmp("apk_check");
    let out = apk_check(&dir, &template(), &["--template"]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("a usable player template") && t.contains("com.kbs.murkaengine.player"),
        "{t}"
    );
    // Not signed: a problem for an exported APK.
    let out = apk_check(&dir, &template(), &[]);
    let t = text(&out);
    assert_eq!(out.status.code(), Some(1), "{t}");
    assert!(
        t.contains("problem: signature") && t.contains("hint:"),
        "{t}"
    );
    std::fs::write(dir.join("x.apk"), "not a zip").unwrap();
    let out = apk_check(&dir, &dir.join("x.apk"), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("hint:"), "{}", text(&out));
    let out = murka(&dir).arg("apk-check").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn missing_template_libs_and_abis_say_what_to_do() {
    let dir = tmp("missing");
    let game = catgame(&dir);
    // No template and no Android project to build one.
    let out = murka(&dir).arg("export").arg(&game).output().unwrap();
    let t = text(&out);
    assert!(
        !out.status.success() && t.contains("--template player-template.apk"),
        "{t}"
    );
    // No libraries.
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        t.contains("no engine libraries") && t.contains("cargo ndk"),
        "{t}"
    );
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(dir.join("nope.apk"))
        .arg(&game)
        .output()
        .unwrap();
    assert!(text(&out).contains("assembleTemplate"), "{}", text(&out));
    // Libraries for one ABI only.
    let libs = fake_libs(&dir);
    std::fs::remove_dir_all(libs.join("armeabi-v7a")).unwrap();
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(&libs)
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        t.contains("no engine for armeabi-v7a") && t.contains("choose arm64-v8a"),
        "{t}"
    );
    assert!(
        !game
            .join("export")
            .read_dir()
            .unwrap()
            .any(|e| { e.unwrap().file_name().to_string_lossy().ends_with(".part") })
    );
}

#[test]
fn keystore_inside_the_game_folder_warns() {
    let dir = tmp("inside");
    let game = catgame(&dir);
    let key = game.join("k.p12");
    let out = murka(&dir)
        .arg("keygen")
        .arg(&key)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let out = murka(&dir)
        .arg("export")
        .arg("--template")
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        out.status.success() && t.contains("inside the game folder"),
        "{t}"
    );
    let apk = game.join("export/Котик_и_рыбки-1.0.0.apk");
    let bytes = std::fs::read(apk).unwrap();
    assert!(
        !bytes.windows(5).any(|w| w == b"k.p12"),
        "the key was packed"
    );
}

fn kit() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../murka-export/tests/fixtures/aab-kit.zip")
}

fn aab_check(dir: &Path, file: &Path, extra: &[&str]) -> Output {
    murka(dir)
        .arg("aab-check")
        .args(extra)
        .arg(file)
        .output()
        .unwrap()
}

/// E9: `murka export --aab` with the fixture kit, then `murka aab-check`.
#[test]
fn exports_an_app_bundle_signed_with_an_own_key() {
    let dir = tmp("aab");
    let key = dir.join("upload.p12");
    let out = murka(&dir)
        .args(["keygen", "--alias", "upload"])
        .arg(&key)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let game = catgame(&dir);
    let out = murka(&dir)
        .args(["export", "--aab", "--template"])
        .arg(kit())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", PASSWORD)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("AAB kit:") && t.contains("Google Play Console"),
        "{t}"
    );
    assert!(!t.contains("adb install"), "{t}");
    let aab = game.join("export/Котик_и_рыбки-1.0.0.aab");
    assert!(aab.is_file(), "{t}");

    let check = aab_check(&dir, &aab, &[]);
    let c = text(&check);
    assert!(check.status.success(), "{c}");
    for want in [
        "com.example.catgame",
        "1.0.0 (code 1)",
        "Котик и рыбки",
        "sensorLandscape",
        "arm64-v8a, armeabi-v7a",
        "JAR (v1) verified",
        "ok: a complete, signed app bundle",
    ] {
        assert!(c.contains(want), "{want}: {c}");
    }
    assert_eq!(sha_in(&c), sha_in(&t), "the same signer");

    // A kit is checked as a kit; an APK is no bundle.
    let k = aab_check(&dir, &kit(), &["--kit"]);
    assert!(k.status.success(), "{}", text(&k));
    assert!(text(&k).contains("ok: a usable AAB kit"));
    let not_kit = aab_check(&dir, &template(), &[]);
    assert!(!not_kit.status.success());
    assert!(
        text(&not_kit).contains("export the game again"),
        "{}",
        text(&not_kit)
    );
}

#[test]
fn an_aab_with_the_default_key_and_32_bit_only_gets_notes() {
    let dir = tmp("aab_default");
    let game = catgame(&dir);
    let out = murka(&dir)
        .args(["export", "--aab", "--abi", "armeabi-v7a", "--template"])
        .arg(kit())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        game.join("export/Котик_и_рыбки-1.0.0-debug.aab").is_file(),
        "{t}"
    );
    assert!(
        t.contains("Google Play refuses apps without 64-bit code"),
        "{t}"
    );
    assert!(t.contains("never get as your upload key"), "{t}");
    // An APK template is not a kit.
    let out = murka(&dir)
        .args(["export", "--aab", "--template"])
        .arg(template())
        .arg("--libs")
        .arg(fake_libs(&dir))
        .arg(&game)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(text(&out).contains(":player:aabKit"), "{}", text(&out));
}
