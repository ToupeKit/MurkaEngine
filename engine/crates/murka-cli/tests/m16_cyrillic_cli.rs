//! M16 part 3S (docs/m16.md §3S): `murka check` and `murka run --headless` on the fixture
//! with Cyrillic and Ukrainian scene and file names, through the real binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .expect("run murka")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn check_and_headless_run_of_the_cyrillic_project() {
    let out = murka(&["check", "tests/projects/cyrillic"]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        text(&out.stdout).contains("4 script(s), 1 scene(s): 0 error(s), 0 warning(s)"),
        "{}",
        text(&out.stdout)
    );

    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "120",
        "tests/projects/cyrillic",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "привет, мир\nспільне\nуровень 1 готов\nрівень 2, їжак x = 100.0\n"
    );
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
}

/// A copy of the fixture with a picture whose name has a separate accent mark (as a zip made
/// on macOS stores `й`): `murka check` warns and still succeeds.
#[test]
fn check_warns_about_a_decomposed_file_name() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("m16_cyrillic_nfd");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.mproj"),
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Уровень1\"\n\
         scenes = {\"Уровень1\": {script: res(\"уровень1.murka\")}}\n",
    )
    .unwrap();
    std::fs::write(dir.join("уровень1.murka"), "print(1)\n").unwrap();
    std::fs::write(dir.join("и\u{306}од.png"), "").unwrap();
    let out = murka(&["check", dir.to_str().unwrap()]);
    let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{all}");
    assert!(
        all.contains(
            "warning: the name 'и\u{306}од.png' has a separate accent mark (U+0306): a path \
             typed in a script will not find it\n  note: rename it in the editor and type the \
             letter again as one letter (й, ё, ї)"
        ),
        "{all}"
    );
    assert!(all.contains("0 error(s), 1 warning(s)"), "{all}");
}
