//! M15.1 part T: the desktop `murka` language options (docs/m15.1.md §10.2, answer 100a) through
//! the real binary: `--lang` anywhere, `MURKA_LANG`, bad values, and the language an exported
//! game remembers in `assets/game.index` (answer 99c).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use murka_export::zip::ZipArchive;

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m151t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    dir
}

/// `murka` with a private HOME and no language settings of the outer shell.
fn murka(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_murka"));
    c.env("HOME", dir.join("home"))
        .env_remove("XDG_DATA_HOME")
        .env_remove("MURKA_LANG")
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

/// A project whose script has the error `undefined name 'spead'`.
fn broken(dir: &Path) -> PathBuf {
    let g = dir.join("broken");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::write(
        g.join("project.mproj"),
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
         scenes = {Main: {script: res(\"main.murka\")}}\n",
    )
    .unwrap();
    std::fs::write(g.join("main.murka"), "speed = 1\nprint(spead)\n").unwrap();
    g
}

const EN: &str = "undefined name 'spead'";
const RU: &str = "имя 'spead' не определено";
const UK: &str = "ім'я 'spead' не визначено";

fn check(dir: &Path, args: &[&str], env: Option<&str>) -> Output {
    let mut c = murka(dir);
    if let Some(v) = env {
        c.env("MURKA_LANG", v);
    }
    c.args(args).output().unwrap()
}

#[test]
fn check_speaks_english_by_default_and_the_language_option_changes_it() {
    let dir = tmp("check");
    let g = broken(&dir);
    let gs = g.to_str().unwrap();
    for (args, env, wanted, unwanted) in [
        (vec!["check", gs], None, EN, RU),
        (vec!["check", gs, "--lang", "ru"], None, RU, EN),
        (vec!["check", gs, "--lang=uk"], None, UK, EN),
        (vec!["--lang", "ru", "check", gs], None, RU, EN),
        (vec!["check", gs], Some("ru"), RU, EN),
        (vec!["check", gs], Some("uk_UA.UTF-8"), UK, EN),
        // The option beats the environment; en is a choice too.
        (vec!["check", gs, "--lang", "en"], Some("ru"), EN, RU),
        (vec!["check", gs, "--lang=RU"], None, RU, EN),
        (vec!["check", gs], Some(""), EN, RU),
    ] {
        let out = check(&dir, &args, env);
        let t = text(&out);
        assert_eq!(out.status.code(), Some(1), "{args:?} {env:?}: {t}");
        assert!(t.contains(wanted), "{args:?} {env:?}: {t}");
        assert!(!t.contains(unwanted), "{args:?} {env:?}: {t}");
        // The severity label and the file:line:col prefix stay as the console expects them.
        assert!(t.contains("main.murka:2:7: error: "), "{args:?}: {t}");
        assert!(!t.contains("panicked"), "{args:?}: {t}");
    }
}

#[test]
fn the_check_summary_and_the_usage_are_translated_too() {
    let dir = tmp("summary");
    let g = broken(&dir);
    let en = check(&dir, &["check", g.to_str().unwrap()], None);
    let ru = check(&dir, &["check", g.to_str().unwrap(), "--lang", "ru"], None);
    let (en, ru) = (
        String::from_utf8_lossy(&en.stdout),
        String::from_utf8_lossy(&ru.stdout),
    );
    assert_ne!(en, ru, "the summary line is English in Russian: {ru}");
    assert!(
        ru.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)),
        "{ru}"
    );
    // The usage text answers --help in the language too.
    let help = check(&dir, &["--lang", "ru", "nothing-like-a-command"], None);
    assert!(!help.status.success());
    assert!(!text(&help).contains("panicked"));
}

#[test]
fn a_bad_language_is_refused_with_exit_code_2_and_the_usage() {
    let dir = tmp("bad");
    let g = broken(&dir);
    let gs = g.to_str().unwrap();
    for (args, env) in [
        (vec!["check", gs, "--lang", "de"], None),
        (vec!["check", gs, "--lang"], None),
        (vec!["check", gs, "--lang="], None),
        (vec!["check", gs], Some("fr")),
        (vec!["check", gs, "--lang", "ruu"], None),
        (vec!["check", gs], Some("C")),
    ] {
        let out = check(&dir, &args, env);
        let t = text(&out);
        assert_eq!(out.status.code(), Some(2), "{args:?} {env:?}: {t}");
        assert!(t.contains("murka:"), "{args:?} {env:?}: {t}");
        assert!(
            t.contains("--lang"),
            "the usage is not shown: {args:?} {env:?}: {t}"
        );
        assert!(!t.contains("panicked"), "{args:?} {env:?}: {t}");
    }
}

#[test]
fn the_language_option_works_for_script_and_stays_out_of_the_games_arguments() {
    let dir = tmp("script");
    let file = dir.join("bad.murka");
    std::fs::write(&file, "print(spead)\n").unwrap();
    let out = murka(&dir)
        .args(["script", "--lang", "uk"])
        .arg(&file)
        .output()
        .unwrap();
    let t = text(&out);
    assert_eq!(out.status.code(), Some(1), "{t}");
    assert!(t.contains(UK), "{t}");
}

#[test]
fn an_exported_game_remembers_the_language_it_was_exported_in() {
    let dir = tmp("export");
    let g = dir.join("game");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/two-buttons");
    std::fs::create_dir_all(g.join("sprites")).unwrap();
    for f in ["main.murka", "project.mproj", "sprites/player.jpg"] {
        std::fs::copy(src.join(f), g.join(f)).unwrap();
    }
    let template =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../murka-export/tests/fixtures/template.zip");
    let libs = dir.join("libs");
    for abi in ["arm64-v8a", "armeabi-v7a"] {
        std::fs::create_dir_all(libs.join(abi)).unwrap();
        std::fs::write(
            libs.join(abi).join("libmurka.so"),
            [b"\x7fELF".as_slice(), &[1; 5000]].concat(),
        )
        .unwrap();
    }
    for (name, args, env, header) in [
        ("en", vec![], None, "murka-index 1"),
        ("ru", vec!["--lang", "ru"], None, "murka-index 1 lang=ru"),
        ("uk", vec![], Some("uk"), "murka-index 1 lang=uk"),
        ("en2", vec!["--lang", "en"], Some("ru"), "murka-index 1"),
    ] {
        let apk = dir.join(format!("{name}.apk"));
        let mut c = murka(&dir);
        if let Some(v) = env {
            c.env("MURKA_LANG", v);
        }
        let out = c
            .args(&args)
            .arg("export")
            .arg("--template")
            .arg(&template)
            .arg("--libs")
            .arg(&libs)
            .arg("--out")
            .arg(&apk)
            .arg(&g)
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: {}", text(&out));
        let mut zip = ZipArchive::new(std::fs::File::open(&apk).unwrap()).unwrap();
        let index = zip.find("assets/game.index").unwrap().clone();
        let body = String::from_utf8(zip.read(&index, 1 << 20).unwrap()).unwrap();
        assert_eq!(body.lines().next(), Some(header), "{name}: {body}");
        // The files after the header are unchanged.
        assert!(body.contains("\nmain.murka\n"), "{name}: {body}");
    }
}
