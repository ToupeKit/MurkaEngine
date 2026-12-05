//! M12.1 tester: `murka export` / `murka keygen` edge cases that need no template. Since M15
//! the export is built in Rust (`murka-export`); the M12.1 tests of the old Gradle/apksigner
//! path were removed with it, and the new path is covered by `m15_export.rs`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_murka"));
    // Never the developer's real SDK or password variables.
    c.env_remove("MURKA_KEYSTORE_PASSWORD")
        .env_remove("MURKA_KEY_PASSWORD")
        .env_remove("MURKA_ANDROID_DIR");
    c
}

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m121t_{name}"));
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

fn project_with(dir: &Path, extra: &str, name: &str, package: &str, main: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("project.mproj"),
        format!(
            "mproj 1\nname = \"{name}\"\npackage = \"{package}\"\n{extra}mainScene = \"Main\"\n\
             scenes = {{Main: {{script: res(\"main.murka\")}}}}\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), main).unwrap();
}

fn project(dir: &Path, package: &str) {
    project_with(dir, "", "T", package, "print(1)\n");
}

/// Exports with `MURKA_ANDROID_DIR` pointing nowhere and no `--template`: every check before
/// the packing ran if the error is about the missing Android build project (which would build
/// the template).
fn reaches_the_build(game: &Path, extra: &[&str]) -> (bool, String) {
    let out = murka()
        .arg("export")
        .args(extra)
        .arg(game)
        .env("MURKA_ANDROID_DIR", game.join("no-android-here"))
        .output()
        .unwrap();
    let t = text(&out);
    (t.contains("Android build project"), t)
}

// ---- package names ----------------------------------------------------------------------------

#[test]
fn package_names_accepted_and_rejected() {
    let dir = tmp("pkg");
    let game = dir.join("g");
    let long = "a".repeat(200);
    let ok = [
        "com.yourname.game",
        "com.a1.b_2",
        "ru.my_game",
        "A.B",
        "com.Game.X",
        "a.b",
    ];
    let bad: Vec<(String, &str)> = vec![
        ("catgame".into(), "needs at least two parts"),
        ("".into(), "no package name"),
        ("   ".into(), "no package name"),
        ("com.котик.game".into(), "not allowed"),
        ("com.1game.x".into(), "must start with a Latin letter"),
        ("com._game.x".into(), "must start with a Latin letter"),
        ("com.a._b".into(), "must start with a Latin letter"),
        ("com..x".into(), "empty part"),
        (".com.x".into(), "empty part"),
        ("com.x.".into(), "empty part"),
        ("com.my-game.x".into(), "not allowed"),
        ("com.my game.x".into(), "space"),
        ("com.kbs.murkaengine".into(), "belongs to MurkaEngine"),
        (
            "com.kbs.murkaengine.player".into(),
            "belongs to MurkaEngine",
        ),
        (
            "com.kbs.murkaengine.mygame".into(),
            "belongs to MurkaEngine",
        ),
        (format!("com.{long}.x"), "too long"),
        ("com.game.😀".into(), "not allowed"),
    ];
    for p in ok {
        project(&game, p);
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(reached, "{p:?} should pass the package check:\n{t}");
    }
    for (p, want) in bad {
        project(&game, &p);
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(!reached && t.contains(want), "{p:?} (want {want:?}):\n{t}");
        assert!(
            t.contains("example: package = \"com.yourname.catgame\""),
            "{p:?}: {t}"
        );
    }
}

#[test]
fn package_example_com_example_warns_and_capitals_warn() {
    let dir = tmp("pkg_warn");
    let game = dir.join("g");
    project(&game, "com.example.mygame");
    let (reached, t) = reaches_the_build(&game, &[]);
    assert!(reached && t.contains("Google Play"), "{t}");
    project(&game, "com.MyStudio.Game");
    let (reached, t) = reaches_the_build(&game, &[]);
    assert!(reached && t.contains("capital letters"), "{t}");
}

#[test]

fn java_keywords_in_a_package_name_are_rejected_or_at_least_warned() {
    // `com.new.game` / `com.game.int` are not valid Java package names, and the generated R
    // class lives in the application's package in many toolchains.
    let dir = tmp("pkg_kw");
    let game = dir.join("g");
    for p in [
        "com.new.game",
        "com.game.int",
        "com.my.class",
        "org.example.package",
    ] {
        project(&game, p);
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(
            reached && t.contains("warning:") && t.contains("reserved word"),
            "{p:?} passes silently: {t}"
        );
    }
}

#[test]
fn package_flag_overrides_the_manifest_in_both_directions() {
    let dir = tmp("pkg_override");
    let game = dir.join("g");
    // Good manifest, bad flag: the flag is the one checked.
    project(&game, "com.yourname.good");
    let (reached, t) = reaches_the_build(&game, &["--package", "bad"]);
    assert!(!reached && t.contains("\"bad\""), "{t}");
    // Bad manifest, good flag: the export goes on.
    project(&game, "bad");
    let (reached, t) = reaches_the_build(&game, &["--package", "com.yourname.fixed"]);
    assert!(reached, "{t}");
    // Empty flag value: not silently ignored.
    project(&game, "com.yourname.good");
    let (reached, t) = reaches_the_build(&game, &["--package", ""]);
    assert!(!reached && t.contains("no package name"), "{t}");
    // The flag twice, and a flag without a value.
    let out = murka()
        .args(["export", "--package", "a.b", "--package", "c.d"])
        .arg(&game)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    let out = murka()
        .args(["export"])
        .arg(&game)
        .arg("--package")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

// ---- project fields ---------------------------------------------------------------------------

#[test]
fn bad_version_fields_stop_the_export() {
    let dir = tmp("fields");
    let game = dir.join("g");
    for (extra, want) in [
        ("version = \"\"\n", "no version"),
        ("version = \"   \"\n", "no version"),
        ("versionCode = 0\n", "between 1 and 2100000000"),
        ("versionCode = -5\n", "between 1 and 2100000000"),
        ("versionCode = 99999999999\n", "between 1 and 2100000000"),
        ("versionCode = 2100000001\n", "between 1 and 2100000000"),
        ("versionCode = 1.5\n", "whole number"),
        ("versionCode = \"7\"\n", "versionCode"),
    ] {
        project_with(&game, extra, "T", "com.yourname.t", "print(1)\n");
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(!reached && t.contains(want), "{extra:?}: {t}");
    }
    // The extremes that are allowed.
    for extra in [
        "versionCode = 1\n",
        "versionCode = 2100000000\n",
        "version = \"1\"\n",
    ] {
        project_with(&game, extra, "T", "com.yourname.t", "print(1)\n");
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(reached, "{extra:?}: {t}");
    }
}

#[test]

fn an_empty_game_name_is_refused_or_falls_back() {
    let dir = tmp("empty_name");
    let game = dir.join("g");
    project_with(&game, "", "", "com.yourname.t", "print(1)\n");
    let (reached, t) = reaches_the_build(&game, &[]);
    // An app with an empty label shows no name under its icon: refused with an example.
    assert!(
        !reached && t.contains("name = \"My Game\""),
        "empty name is not refused: {t}"
    );
}

#[test]
fn missing_manifest_and_missing_dir_have_clear_errors() {
    let dir = tmp("missing");
    let out = murka()
        .arg("export")
        .arg(dir.join("nope"))
        .output()
        .unwrap();
    assert!(
        !out.status.success() && text(&out).contains("nope"),
        "{}",
        text(&out)
    );
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    let out = murka()
        .arg("export")
        .arg(dir.join("empty"))
        .output()
        .unwrap();
    let t = text(&out);
    assert!(!out.status.success() && t.contains("project.mproj"), "{t}");
    assert!(!dir.join("empty/export").exists());
}

#[test]
fn script_errors_stop_before_the_toolchain_is_even_looked_at() {
    let dir = tmp("script_err");
    let game = dir.join("g");
    for main in [
        "print(\n",
        "var x: int = \"a\"\n",
        "func update(dt)\n    Nobody.x = 1\nend\n",
        "import \"nofile\"\n",
    ] {
        project_with(&game, "", "T", "com.yourname.t", main);
        let (reached, t) = reaches_the_build(&game, &[]);
        assert!(!reached, "{main:?}: {t}");
        assert!(t.contains("the project has errors"), "{main:?}: {t}");
        assert!(!t.contains("Gradle") && !t.contains("SDK"), "{main:?}: {t}");
        assert!(!game.join("export").exists());
    }
}

// ---- keygen -----------------------------------------------------------------------------------

#[test]
fn keygen_argument_edge_cases() {
    let dir = tmp("keygen_args");
    for args in [
        vec!["keygen", "k.jks", "--alias", "bad alias"],
        vec!["keygen", "k.jks", "--alias", "ключ"],
        vec!["keygen", "k.jks", "--alias", ""],
        vec!["keygen", "a.jks", "b.jks"],
        vec!["keygen", "k.jks", "--alias", "a", "--alias", "b"],
        vec!["keygen", "k.jks", "--bogus"],
        vec!["keygen", "--name"],
    ] {
        let out = murka().args(&args).current_dir(&dir).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", text(&out));
        assert!(!dir.join("k.jks").exists());
    }
}

#[test]
fn keygen_refuses_existing_files_dirs_and_missing_parent_and_short_password() {
    let dir = tmp("keygen_refuse");
    // An existing directory with the keystore's name.
    std::fs::create_dir_all(dir.join("d.jks")).unwrap();
    let out = murka()
        .arg("keygen")
        .arg(dir.join("d.jks"))
        .env("MURKA_KEYSTORE_PASSWORD", "abcdef123")
        .output()
        .unwrap();
    assert!(
        !out.status.success() && text(&out).contains("never overwritten"),
        "{}",
        text(&out)
    );
    // A dangling symlink: exists() is false, keytool would write through it.
    #[cfg(unix)]
    {
        let target = dir.join("victim.txt");
        std::fs::write(&target, "precious").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("link.jks")).unwrap();
        let out = murka()
            .arg("keygen")
            .arg(dir.join("link.jks"))
            .env("MURKA_KEYSTORE_PASSWORD", "abcdef123")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{}", text(&out));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "precious");
    }
    let out = murka()
        .arg("keygen")
        .arg(dir.join("no/such/k.jks"))
        .env("MURKA_KEYSTORE_PASSWORD", "abcdef123")
        .output()
        .unwrap();
    assert!(
        !out.status.success() && text(&out).contains("does not exist"),
        "{}",
        text(&out)
    );
    for pw in ["", "12345", "     "] {
        let out = murka()
            .arg("keygen")
            .arg(dir.join("short.jks"))
            .env("MURKA_KEYSTORE_PASSWORD", pw)
            .output()
            .unwrap();
        let t = text(&out);
        assert!(
            !out.status.success() && t.contains("at least 6"),
            "{pw:?}: {t}"
        );
        assert!(!dir.join("short.jks").exists());
    }
}

#[test]
fn keygen_password_is_not_in_the_output_and_an_odd_name_works() {
    let dir = tmp("keygen_real");
    let file = dir.join("k.jks");
    let out = murka()
        .args([
            "keygen",
            "--name",
            "Мурка, \"Studio\"+=#; <x>",
            "--alias",
            "my.key-1",
        ])
        .arg(&file)
        .env("MURKA_KEYSTORE_PASSWORD", "Sup3r-Secret")
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success() && !t.contains("Sup3r-Secret"), "{t}");
    // A second run never overwrites.
    let again = murka()
        .arg("keygen")
        .arg(&file)
        .env("MURKA_KEYSTORE_PASSWORD", "Sup3r-Secret")
        .output()
        .unwrap();
    assert!(!again.status.success());
}

// ---- PackGame (Gradle task, checked by reading the build script) ------------------------------

#[test]
fn pack_game_excludes_export_and_key_files() {
    let kts = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android/player/build.gradle.kts"),
    )
    .unwrap();
    for ext in ["jks", "keystore", "p12", "pfx"] {
        assert!(kts.contains(&format!("\"{ext}\"")), "{ext} not excluded");
    }
    // Case-insensitive, any depth for keys; only the top-level export/ folder.
    assert!(
        kts.contains("extension.lowercase()"),
        "key extensions are matched case-insensitively"
    );
    assert!(kts.contains("dir.parentFile == root && dir.name == \"export\""));
}

#[test]

fn pack_game_also_skips_other_common_key_names() {
    let kts = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../android/player/build.gradle.kts"),
    )
    .unwrap();
    assert!(
        kts.contains("\"pem\"") || kts.contains("\"key\""),
        "only jks/keystore/p12/pfx are skipped"
    );
}
