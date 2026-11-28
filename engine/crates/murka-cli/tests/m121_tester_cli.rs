//! M12.1 tester: `murka export` / `murka keygen` edge cases that need no real Gradle. A fake
//! `android/` folder (a `gradlew` script that records its arguments and environment) and a
//! fake SDK (`apksigner`, `zipalign` scripts) stand in for the real toolchain; tests that need
//! a real JDK 17+ and cargo-ndk skip themselves when those are missing.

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

/// Exports with `MURKA_ANDROID_DIR` pointing nowhere: every check before the Android build
/// ran if the error is about the missing build project.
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

// ---- toolchain messages -----------------------------------------------------------------------

#[test]
fn missing_sdk_lists_every_missing_part_with_a_command() {
    let dir = tmp("nosdk");
    let game = dir.join("g");
    project(&game, "com.yourname.t");
    let android = dir.join("android");
    std::fs::create_dir_all(android.join("player")).unwrap();
    std::fs::write(android.join("gradlew"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::write(android.join("player/build.gradle.kts"), "").unwrap();
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let out = murka()
        .arg("export")
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &android)
        .env("HOME", &home)
        .env_remove("ANDROID_HOME")
        .env_remove("ANDROID_SDK_ROOT")
        .output()
        .unwrap();
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("no Android SDK found") && t.contains("sdkmanager"),
        "{t}"
    );
    assert!(!t.contains("Gradle build failed"), "{t}");
    assert!(!game.join("export").exists());
}

#[test]
fn a_sdk_dir_without_the_needed_packages_names_each_package() {
    let dir = tmp("halfsdk");
    let game = dir.join("g");
    project(&game, "com.yourname.t");
    let android = dir.join("android");
    std::fs::create_dir_all(android.join("player")).unwrap();
    std::fs::write(android.join("gradlew"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::write(android.join("player/build.gradle.kts"), "").unwrap();
    let sdk = dir.join("sdk");
    std::fs::create_dir_all(&sdk).unwrap();
    let out = murka()
        .arg("export")
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &android)
        .env("ANDROID_HOME", &sdk)
        .output()
        .unwrap();
    let t = text(&out);
    for want in ["platforms;android-", "build-tools;", "ndk;"] {
        assert!(t.contains(want), "{want}: {t}");
    }
}

#[test]
fn android_dir_that_is_not_a_gradle_project_is_explained() {
    let dir = tmp("badandroid");
    let game = dir.join("g");
    project(&game, "com.yourname.t");
    std::fs::create_dir_all(dir.join("android")).unwrap();
    let out = murka()
        .arg("export")
        .arg(&game)
        .env("MURKA_ANDROID_DIR", dir.join("android"))
        .output()
        .unwrap();
    assert!(text(&out).contains("MURKA_ANDROID_DIR"), "{}", text(&out));
}

// ---- fake toolchain: arguments, secrets, file names -----------------------------------------

struct Fake {
    root: PathBuf,
    android: PathBuf,
    sdk: PathBuf,
    log: PathBuf,
}

fn toolchain_available() -> bool {
    let java = Command::new("java").arg("-version").output().is_ok();
    let ndk = Command::new("cargo")
        .args(["ndk", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    let rustup = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .map(|o| {
            let t = String::from_utf8_lossy(&o.stdout).into_owned();
            t.contains("aarch64-linux-android") && t.contains("armv7-linux-androideabi")
        })
        .unwrap_or(true);
    java && ndk && rustup
}

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn fake(name: &str, gradle_succeeds: bool) -> Fake {
    let root = tmp(name);
    let android = root.join("android");
    let sdk = root.join("sdk");
    let log = root.join("calls.log");
    std::fs::create_dir_all(android.join("player")).unwrap();
    std::fs::write(android.join("player/build.gradle.kts"), "").unwrap();
    let apk = if gradle_succeeds {
        "mkdir -p player/build/outputs/apk/debug player/build/outputs/apk/release\n\
         printf 'PK-fake' > player/build/outputs/apk/debug/player-debug.apk\n\
         printf 'PK-fake' > player/build/outputs/apk/release/player-release-unsigned.apk\nexit 0\n"
    } else {
        "echo 'FAILURE: Build failed'\nexit 1\n"
    };
    script(
        &android.join("gradlew"),
        &format!(
            "{{ echo \"GRADLE-ARGS: $*\"; for a in \"$@\"; do echo \"ARG<$a>\"; done; env; }} >> '{}'\n{apk}",
            log.display()
        ),
    );
    std::fs::create_dir_all(sdk.join("platforms/android-36")).unwrap();
    std::fs::write(sdk.join("platforms/android-36/android.jar"), "").unwrap();
    std::fs::create_dir_all(sdk.join("ndk/27.2.12479018")).unwrap();
    std::fs::write(sdk.join("ndk/27.2.12479018/source.properties"), "").unwrap();
    let bt = sdk.join("build-tools/36.0.0");
    script(
        &bt.join("zipalign"),
        &format!(
            "echo \"ZIPALIGN: $*\" >> '{0}'\ncp \"$5\" \"$6\"\n",
            log.display()
        ),
    );
    script(
        &bt.join("apksigner"),
        &format!(
            "echo \"APKSIGNER: $*\" >> '{0}'\nenv | grep '^MURKA_' | sed 's/^/APKSIGNER-ENV: /' >> '{0}'\n\
             if [ \"$1\" = verify ]; then exit 0; fi\n\
             while [ $# -gt 0 ]; do if [ \"$1\" = --out ]; then out=\"$2\"; fi; shift; done\n\
             printf 'PK-signed' > \"$out\"\n",
            log.display()
        ),
    );
    Fake {
        root,
        android,
        sdk,
        log,
    }
}

impl Fake {
    fn export(&self, game: &Path, extra: &[&str]) -> Output {
        murka()
            .arg("export")
            .args(extra)
            .arg(game)
            .env("MURKA_ANDROID_DIR", &self.android)
            .env("ANDROID_HOME", &self.sdk)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

#[test]
fn gradle_receives_escaped_properties_and_the_apk_name_is_sanitised() {
    if !toolchain_available() {
        eprintln!("skipped: no JDK / cargo-ndk here");
        return;
    }
    let long = "Д".repeat(300);
    for (name, version, expect_prefix) in [
        ("Котик и рыбки", "1.0.0", "Котик_и_рыбки-1.0.0-debug.apk"),
        ("../../evil", "1.0", "evil-1.0-debug.apk"),
        ("a/b\\\\c", "1.0", "a_b_c-1.0-debug.apk"),
        ("...", "1.0", "game-1.0-debug.apk"),
        ("Cat 🐱 Game", "1.0", "Cat_🐱_Game-1.0-debug.apk"),
        (
            "Q\\\"uote $HOME `x` ;rm",
            "v/1",
            "Q_uote_HOME_x_rm-v_1-debug.apk",
        ),
        ("CON", "1", "CON-1-debug.apk"),
    ] {
        let f = fake("gradle_ok", true);
        let game = f.root.join("game");
        project_with(
            &game,
            &format!("version = \"{version}\"\n"),
            name,
            "com.yourname.t",
            "print(1)\n",
        );
        let out = f.export(&game, &[]);
        let t = text(&out);
        assert!(out.status.success(), "{name:?}: {t}");
        let produced: Vec<String> = std::fs::read_dir(game.join("export"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(produced, [expect_prefix.to_owned()], "{name:?}: {t}");
        // Nothing was written outside the game folder's export/.
        assert!(!f.root.join("evil-1.0-debug.apk").exists());
        let calls = f.calls();
        assert!(calls.contains("ARG<:player:assembleDebug>"), "{calls}");
        assert!(
            calls.contains("-Pmurka.applicationId=com.yourname.t"),
            "{calls}"
        );
        // Every -P value is plain ASCII (non-ASCII is \\u-escaped).
        for l in calls.lines().filter(|l| l.starts_with("ARG<-Pmurka.")) {
            assert!(l.is_ascii(), "{l}");
        }
    }
    // Very long name: the file name stays well under the 255-byte limit.
    let f = fake("gradle_long", true);
    let game = f.root.join("game");
    project_with(&game, "", &long, "com.yourname.t", "print(1)\n");
    let out = f.export(&game, &[]);
    assert!(out.status.success(), "{}", text(&out));
    for e in std::fs::read_dir(game.join("export")).unwrap() {
        let n = e.unwrap().file_name();
        assert!(n.len() <= 255, "{} bytes", n.len());
    }
}

#[test]
fn gradle_failure_shows_its_output_and_leaves_no_apk() {
    if !toolchain_available() {
        return;
    }
    let f = fake("gradle_fail", false);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let out = f.export(&game, &[]);
    let t = text(&out);
    assert!(
        !out.status.success()
            && t.contains("FAILURE: Build failed")
            && t.contains("Gradle build failed"),
        "{t}"
    );
    assert!(
        !game.join("export").exists()
            || std::fs::read_dir(game.join("export"))
                .unwrap()
                .next()
                .is_none()
    );
}

#[test]
fn passwords_never_reach_arguments_gradle_or_the_output() {
    if !toolchain_available() {
        return;
    }
    let f = fake("secrets", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let key = f.root.join("k.jks");
    std::fs::write(&key, "fake").unwrap();
    let store = "Sup3r-Secret-Store";
    let keypw = "Sup3r-Secret-Key";
    let out = murka()
        .arg("export")
        .arg("--keystore")
        .arg(&key)
        .args(["--alias", "mykey"])
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &f.android)
        .env("ANDROID_HOME", &f.sdk)
        .env("MURKA_KEYSTORE_PASSWORD", store)
        .env("MURKA_KEY_PASSWORD", keypw)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        !t.contains(store) && !t.contains(keypw),
        "password in output: {t}"
    );
    let calls = f.calls();
    // Gradle: no password anywhere (arguments or environment).
    let gradle: String = calls
        .lines()
        .filter(|l| !l.starts_with("APKSIGNER") && !l.starts_with("ZIPALIGN"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !gradle.contains(store) && !gradle.contains(keypw),
        "Gradle saw a password:\n{gradle}"
    );
    assert!(
        !gradle.contains("MURKA_KEYSTORE_PASSWORD") && !gradle.contains("MURKA_KEY_PASSWORD"),
        "{gradle}"
    );
    // apksigner: the arguments name the variables, never the values.
    let args_line = calls
        .lines()
        .find(|l| l.starts_with("APKSIGNER: sign"))
        .expect("apksigner ran");
    assert!(
        !args_line.contains(store) && !args_line.contains(keypw),
        "{args_line}"
    );
    assert!(
        args_line.contains("env:MURKA_KEYSTORE_PASSWORD")
            && args_line.contains("--ks-key-alias mykey"),
        "{args_line}"
    );
    assert!(calls.contains("ZIPALIGN: -P 16 -f 4"), "{calls}");
    assert!(
        calls.lines().any(|l| l.starts_with("APKSIGNER: verify")),
        "{calls}"
    );
    // The signed APK is the one in export/ and no temporary file is left.
    let names: Vec<String> = std::fs::read_dir(game.join("export"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["T-1.0.0.apk"], "{names:?}");
}

#[test]
fn only_the_store_password_is_reused_for_the_key_when_scripted() {
    if !toolchain_available() {
        return;
    }
    let f = fake("keypw_default", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let key = f.root.join("k.jks");
    std::fs::write(&key, "fake").unwrap();
    let out = murka()
        .arg("export")
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &f.android)
        .env("ANDROID_HOME", &f.sdk)
        .env("MURKA_KEYSTORE_PASSWORD", "abcdef123")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let calls = f.calls();
    assert!(
        calls.contains("APKSIGNER-ENV: MURKA_KEY_PASSWORD=abcdef123"),
        "{calls}"
    );
    assert!(!calls.contains("--ks-key-alias"), "no alias given: {calls}");
}

#[test]
fn release_without_a_password_and_without_a_terminal_names_the_variable() {
    if !toolchain_available() {
        return;
    }
    let f = fake("nopw", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let key = f.root.join("k.jks");
    std::fs::write(&key, "fake").unwrap();
    let out = murka()
        .arg("export")
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &f.android)
        .env("ANDROID_HOME", &f.sdk)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        !out.status.success() && t.contains("MURKA_KEYSTORE_PASSWORD"),
        "{t}"
    );
    // Asked before the long build.
    assert!(f.calls().is_empty(), "Gradle ran before the password check");
}

#[test]

fn an_empty_keystore_password_is_refused_before_the_build() {
    if !toolchain_available() {
        return;
    }
    let f = fake("emptypw", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let key = f.root.join("k.jks");
    std::fs::write(&key, "fake").unwrap();
    let out = murka()
        .arg("export")
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &f.android)
        .env("ANDROID_HOME", &f.sdk)
        .env("MURKA_KEYSTORE_PASSWORD", "")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        !out.status.success() && f.calls().is_empty(),
        "an empty password went on to the build: {t}"
    );
}

#[test]
fn keystore_inside_the_game_folder_warns() {
    if !toolchain_available() {
        return;
    }
    let f = fake("ks_inside", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    let key = game.join("k.jks");
    std::fs::write(&key, "fake").unwrap();
    let out = murka()
        .arg("export")
        .arg("--keystore")
        .arg(&key)
        .arg(&game)
        .env("MURKA_ANDROID_DIR", &f.android)
        .env("ANDROID_HOME", &f.sdk)
        .env("MURKA_KEYSTORE_PASSWORD", "abcdef123")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        out.status.success() && t.contains("inside the game folder"),
        "{t}"
    );
}

#[test]
fn exporting_twice_replaces_the_apk_and_the_export_dir_is_not_exported_into_itself() {
    if !toolchain_available() {
        return;
    }
    let f = fake("twice", true);
    let game = f.root.join("game");
    project(&game, "com.yourname.t");
    assert!(f.export(&game, &[]).status.success());
    let second = f.export(&game, &[]);
    assert!(second.status.success(), "{}", text(&second));
    // `murka check` must not trip over the first run's output folder either.
    assert!(!text(&second).contains("error:"), "{}", text(&second));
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

/// Needs the JDK's keytool.
#[test]
fn keygen_password_is_not_in_the_output_and_an_odd_name_works() {
    if Command::new("keytool").arg("-help").output().is_err() {
        return;
    }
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
