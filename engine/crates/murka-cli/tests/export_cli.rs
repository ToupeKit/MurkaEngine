//! M12.1: `murka export` and `murka keygen` through the binary. The checks before the build
//! need no Android SDK; the real builds are `#[ignore]`d (they need the SDK, NDK, cargo-ndk
//! and minutes): `cargo test -p murka-cli --test export_cli -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("export_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A copy of `engine/examples/<name>` (without an `export/` folder), so exports do not
/// write into the repository.
fn copy_example(name: &str, to: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    let dest = to.join(name);
    copy_dir(&from, &dest);
    dest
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

fn project(dir: &Path, package: &str, main: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("project.mproj"),
        format!(
            "mproj 1\nname = \"T\"\npackage = \"{package}\"\nmainScene = \"Main\"\n\
             scenes = {{Main: {{script: res(\"main.murka\")}}}}\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), main).unwrap();
}

#[test]
fn a_bad_package_name_stops_the_export_with_an_example() {
    let dir = tmp("bad_package");
    let game = dir.join("game");
    project(&game, "catgame", "print(1)\n");
    let out = murka().arg("export").arg(&game).output().unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("needs at least two parts"), "{t}");
    assert!(
        t.contains("example: package = \"com.yourname.catgame\""),
        "{t}"
    );
    // --package wins over project.mproj, and is checked the same way.
    let out = murka()
        .args(["export", "--package", "com.котик.game"])
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        !out.status.success() && t.contains("'к' is not allowed"),
        "{t}"
    );
    assert!(!game.join("export").exists());
}

#[test]
fn script_errors_stop_the_export_before_gradle() {
    let dir = tmp("errors");
    let game = dir.join("game");
    project(&game, "com.yourname.t", "print(\n");
    let out = murka().arg("export").arg(&game).output().unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("main.murka:"), "the check's diagnostics: {t}");
    assert!(t.contains("the project has errors"), "{t}");
    assert!(!t.contains("Gradle"), "{t}");
}

#[test]
fn a_missing_keystore_is_reported_before_the_build() {
    let dir = tmp("no_keystore");
    let game = dir.join("game");
    project(&game, "com.yourname.t", "print(1)\n");
    let out = murka()
        .args(["export", "--keystore"])
        .arg(dir.join("nope.jks"))
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(!out.status.success() && t.contains("murka keygen"), "{t}");
}

#[test]
fn usage_errors() {
    for args in [
        &["export"][..],
        &["export", "g", "--alias", "x"],
        &["keygen"],
        &["export", "g", "--sign"],
    ] {
        let out = murka().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", text(&out));
    }
    let help = text(&murka().arg("--help").output().unwrap());
    assert!(
        help.contains("murka export") && help.contains("murka keygen"),
        "{help}"
    );
}

#[test]
fn keygen_never_overwrites_and_needs_a_terminal_or_the_variable() {
    let dir = tmp("keygen_checks");
    let file = dir.join("k.jks");
    std::fs::write(&file, "something").unwrap();
    let out = murka().arg("keygen").arg(&file).output().unwrap();
    assert!(text(&out).contains("never overwritten"), "{}", text(&out));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "something");
    // No terminal (tests have none) and no MURKA_KEYSTORE_PASSWORD: it says what to set.
    let out = murka()
        .arg("keygen")
        .arg(dir.join("new.jks"))
        .env_remove("MURKA_KEYSTORE_PASSWORD")
        .output()
        .unwrap();
    assert!(
        text(&out).contains("MURKA_KEYSTORE_PASSWORD"),
        "{}",
        text(&out)
    );
    assert!(!dir.join("new.jks").exists());
}

/// Needs the JDK's keytool.
#[test]
#[ignore]
fn keygen_makes_a_private_keystore() {
    let dir = tmp("keygen");
    let file = dir.join("my-games.jks");
    let out = murka()
        .args(["keygen", "--name", "Мурка Studio"])
        .arg(&file)
        .env("MURKA_KEYSTORE_PASSWORD", "secret-pass")
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("KEEP IT SAFE") && !t.contains("secret-pass"),
        "{t}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

/// The real build (Android SDK, NDK, cargo-ndk; several minutes): a debug APK of the cat
/// example with another package name, and a release APK signed with a new keystore.
#[test]
#[ignore]
fn exports_debug_and_signed_release_apks() {
    let dir = tmp("real");
    let game = copy_example("catgame", &dir);
    // A key put into the game folder by mistake must not ship.
    std::fs::write(game.join("oops.jks"), "not a real key").unwrap();
    let out = murka()
        .args(["export", "--package", "com.example.murkaexporttest"])
        .arg(&game)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("Google Play"), "the com.example warning: {t}");
    let debug = game.join("export/Котик_и_рыбки-1.0.0-debug.apk");
    let bytes = std::fs::read(&debug).unwrap();
    assert!(bytes.starts_with(b"PK"), "a zip");
    assert!(
        !bytes.windows(8).any(|w| w == b"oops.jks"),
        "the key was packed"
    );

    let key = dir.join("key.jks");
    let out = murka()
        .arg("keygen")
        .arg(&key)
        .env("MURKA_KEYSTORE_PASSWORD", "secret-pass")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let out = murka()
        .args(["export", "--keystore"])
        .arg(&key)
        .arg(&game)
        .env("MURKA_KEYSTORE_PASSWORD", "secret-pass")
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains("secret-pass"), "{t}");
    let release = game.join("export/Котик_и_рыбки-1.0.0.apk");
    assert!(std::fs::read(&release).unwrap().starts_with(b"PK"));
    // Nothing of the password in the Gradle project or the game.
    let android = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android");
    let out = Command::new("grep")
        .args(["-rl", "--binary-files=text", "secret-pass"])
        .arg(&android)
        .arg(&game)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "the password is on disk: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
