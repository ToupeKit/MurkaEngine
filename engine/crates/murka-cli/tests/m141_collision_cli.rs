//! `murka collision` through the real binary (`docs/collision-editor.md` §8).

use std::path::Path;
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
fn reads_a_collision_file_as_json() {
    let out = murka(&[
        "collision",
        "tests/projects/collision",
        "collisions/cup.mcol",
    ]);
    let json = text(&out.stdout);
    assert!(out.status.success(), "{json}{}", text(&out.stderr));
    assert!(json.starts_with("{\"status\":\"ok\""), "{json}");
    assert!(json.contains("\"pieceCount\":3"), "{json}");
    assert!(json.contains("\"problems\":[]"), "{json}");
}

#[test]
fn a_broken_file_exits_with_1() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("m141_broken");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("bad.mcol"),
        "mcol 1\nsize = [10, 10]\nshapes = [{polygon: [[0, 0], [10, 10], [10, 0], [0, 10]]}]\n",
    )
    .unwrap();
    let dir = dir.to_str().unwrap();
    let out = murka(&["collision", dir, "bad.mcol"]);
    let json = text(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{json}");
    assert!(json.contains("crosses itself near (5, 5)"), "{json}");
    let out = murka(&["collision", dir, "missing.mcol"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("cannot read 'missing.mcol'"));
}

#[test]
fn traces_a_picture_into_mcol_text() {
    let out = murka(&[
        "collision",
        "tests/projects/collision",
        "--trace",
        "pictures/bowl.png",
    ]);
    let mcol = text(&out.stdout);
    assert!(out.status.success(), "{mcol}{}", text(&out.stderr));
    assert!(mcol.contains("mcol 1\n"), "{mcol}");
    assert!(
        mcol.contains("picture = res(\"pictures/bowl.png\")\nsize = [64, 48]\n"),
        "{mcol}"
    );
    // The U of the bowl: 8 corners, the inner floor at -16.
    assert_eq!(mcol.matches("\n        [").count(), 8, "{mcol}");
    assert!(mcol.contains("[24, -16]"), "{mcol}");
    let out = murka(&[
        "collision",
        "tests/projects/collision",
        "--trace",
        "nope.png",
    ]);
    assert_eq!(out.status.code(), Some(1));
}
