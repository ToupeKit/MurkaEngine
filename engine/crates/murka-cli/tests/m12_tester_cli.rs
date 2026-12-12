//! M12 tester through the real `murka` binary: saves read back by a new process, damaged
//! save files, odd `--save-dir` values, `murka check` of animation frame paths.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

/// A valid 1x1 RGBA PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m12t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn project(name: &str, script: &str) -> PathBuf {
    let dir = tmp(name);
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    std::fs::write(dir.join("a.png"), PNG).unwrap();
    std::fs::write(dir.join("b.png"), PNG).unwrap();
    dir
}

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(args)
        .output()
        .unwrap()
}

fn run(dir: &Path, saves: &Path, frames: &str) -> (Option<i32>, String, String) {
    let o = murka(&[
        "run",
        "--headless",
        "--frames",
        frames,
        "--save-dir",
        saves.to_str().unwrap(),
        dir.to_str().unwrap(),
    ]);
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

const WRITE: &str = "save.data(\"ключ\", \"значение 日本 😀\")\nsave.data(\"n\", [1, 2.5, {\"a\": [nil, true, \"\"]}])\n\
    save.data(\"big\", 9223372036854775807)\nsave.data(\"nz\", -0.0)\nsave.data(\"q\", \"say \\\"hi\\\"\\n\")\n\
    global g = 5\nsave.all()\n";
const READ: &str = "print(load.data(\"ключ\"))\nprint(load.data(\"n\"))\nprint(load.data(\"big\"))\n\
    print(load.data(\"nz\"))\nprint(load.data(\"q\"))\nprint(load.data(\"g\"))\n";

#[test]
fn saves_are_read_back_by_a_new_process_with_all_value_types() {
    let saves = tmp("saves1");
    let w = project("w1", WRITE);
    let r = project("r1", READ);
    let (code, _, err) = run(&w, &saves, "2");
    assert_eq!(code, Some(0), "{err}");
    let (code, out, err) = run(&r, &saves, "2");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "значение 日本 😀\n[1, 2.5, {\"a\": [nil, true, \"\"]}]\n9223372036854775807\n-0.0\nsay \"hi\"\n\n5\n",
        "{err}"
    );
}

#[test]
fn saves_are_written_when_the_game_exits_in_the_first_frame_or_fails() {
    for (name, script) in [
        ("exit0", "save.data(\"a\", 1)\ngame.exit\n"),
        ("error_after", "save.data(\"a\", 1)\nprint(nope)\n"),
        ("runtime_error", "save.data(\"a\", 1)\nvar x = 1 / 0\n"),
        (
            "error_in_update",
            "save.data(\"a\", 1)\nfunc update(dt)\n  var x = nil.y\nend\n",
        ),
    ] {
        let saves = tmp(&format!("saves_{name}"));
        let w = project(name, script);
        let (_, _, _) = run(&w, &saves, "3");
        let file = std::fs::read_to_string(saves.join("save.msav")).unwrap_or_default();
        // compile errors (`nope`) stop before the script runs: nothing to save is fine.
        if name != "error_after" {
            assert!(file.contains("a = 1"), "{name}: {file:?}");
        }
    }
}

#[test]
fn a_damaged_save_file_is_reported_and_the_game_runs() {
    for bytes in [
        b"garbage".to_vec(),
        b"msave 1\n\nx = [1, 2,".to_vec(),
        vec![0xff, 0x00, 0xfe],
        b"msave 1\n\nx = \"abc".to_vec(),
    ] {
        let saves = tmp("damaged");
        std::fs::write(saves.join("save.msav"), &bytes).unwrap();
        let r = project(
            "rd",
            "print(load.data(\"x\", \"fresh\"))\nsave.data(\"y\", 1)\n",
        );
        let (code, out, err) = run(&r, &saves, "3");
        assert_eq!(code, Some(0), "{bytes:?}: {err}");
        assert_eq!(out, "fresh\n", "{err}");
        assert!(
            err.contains("damaged") && err.contains("save.msav"),
            "{bytes:?}: no clear message, stderr = {err:?}"
        );
        assert!(!err.contains("panicked"), "{err}");
    }
}

#[test]
fn a_save_dir_that_cannot_be_used_does_not_crash() {
    let base = tmp("badsave");
    std::fs::write(base.join("file"), "x").unwrap();
    let r = project("rb", "save.data(\"a\", 1)\nprint(load.data(\"a\"))\n");
    let bad = base.join("file").join("sub");
    let (code, out, err) = run(&r, &bad, "3");
    assert_eq!(out, "1\n", "{err}");
    assert!(!err.contains("panicked"), "{err}");
    assert!(
        err.contains("cannot write"),
        "silent write failure; stderr = {err:?}"
    );
    let _ = code;
}

#[test]
fn a_read_only_save_dir_does_not_crash() {
    use std::os::unix::fs::PermissionsExt;
    let saves = tmp("readonly");
    std::fs::set_permissions(&saves, std::fs::Permissions::from_mode(0o555)).unwrap();
    let r = project("rro", "save.data(\"a\", 1)\nprint(load.data(\"a\"))\n");
    let (_, out, err) = run(&r, &saves.join("inner"), "3");
    std::fs::set_permissions(&saves, std::fs::Permissions::from_mode(0o755)).unwrap();
    // (running as root makes the dir writable; then there is nothing to check)
    assert_eq!(out, "1\n", "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn headless_without_save_dir_keeps_saves_in_memory_only() {
    let r = project("mem", "save.data(\"a\", 1)\nprint(load.data(\"a\"))\n");
    let o = murka(&["run", "--headless", "--frames", "3", r.to_str().unwrap()]);
    assert!(o.status.success());
    assert!(!r.join("save.msav").exists());
    let o = murka(&["run", "--headless", "--frames", "3", r.to_str().unwrap()]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "1\n");
    let r2 = project("mem2", "print(load.data(\"a\", \"none\"))\n");
    let o = murka(&["run", "--headless", "--frames", "3", r2.to_str().unwrap()]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "none\n");
}

#[test]
fn save_dir_option_needs_a_value_and_accepts_nested_new_folders() {
    let r = project("opt", "save.data(\"a\", 1)\n");
    let o = murka(&["run", "--headless", r.to_str().unwrap(), "--save-dir"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--save-dir"));
    let saves = tmp("nested").join("a").join("b c").join("ключ");
    let (code, _, err) = run(&r, &saves, "2");
    assert_eq!(code, Some(0), "{err}");
    assert!(saves.join("save.msav").exists());
}

#[test]
fn two_processes_with_different_games_and_one_save_dir_share_keys_by_design() {
    // (documented behavior: one folder = one save file; the save dir is per package)
    let saves = tmp("shared");
    let a = project("sa", "save.data(\"k\", 1)\n");
    let b = project("sb", "print(load.data(\"k\"))\n");
    run(&a, &saves, "2");
    let (_, out, _) = run(&b, &saves, "2");
    assert_eq!(out, "1\n");
}

#[test]
fn check_literal_frames_in_variables_lists_and_loops_have_no_false_positive() {
    let ok = project(
        "chk_ok",
        "var p = \"a.png\"\nvar frames = [\"a.png\", \"b.png\"]\ncreate.Animation(\"A\", p, \"b.png\")\n\
         create.Animation(\"B\", frames)\nfor i in range(2) do\n  create.Animation(\"C\" + str(i), \"a.png\")\nend\n\
         var q = \"zzz-\" + \"missing.png\"\nfunc f(path)\n  create.Animation(\"D\", path)\nend\n",
    );
    let o = murka(&["check", ok.to_str().unwrap()]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.status.success(), "{text}");
    assert!(text.contains("0 error(s), 0 warning(s)"), "{text}");
}

#[test]
fn check_missing_literal_frame_fails_with_the_line() {
    let bad = project(
        "chk_bad",
        "create.Animation(\"A\", \"a.png\", \"missing.png\")\n",
    );
    let o = murka(&["check", bad.to_str().unwrap()]);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(o.status.code(), Some(1), "{text}");
    assert!(
        text.contains("main.murka:1") && text.contains("missing.png"),
        "{text}"
    );
}

#[test]
fn check_case_mismatch_and_wrong_extension_frames_are_reported() {
    let bad = project(
        "chk_case",
        "create.Animation(\"A\", \"A.png\")\ncreate.Animation(\"B\", \"a.PNG\")\ncreate.Animation(\"C\", \"a.jpg\")\n",
    );
    let o = murka(&["check", bad.to_str().unwrap()]);
    let text =
        String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
    assert!(text.contains("3 error(s)"), "{text}");
}

#[test]
fn run_headless_animation_example_prints_the_frame_names() {
    let r = project(
        "anim_run",
        "create.Animation(\"R\", \"a.png\", \"b.png\")\nvar c = create.Square(\"C\", 0, 0, 5, 5)\n\
         c.animation.play(\"R\", 30)\n",
    );
    let o = murka(&[
        "run",
        "--headless",
        "--snapshot",
        "--frames",
        "2",
        r.to_str().unwrap(),
    ]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{out}");
    assert!(
        out.contains("\"C\" sprite \"b.png\"") || out.contains("a.png"),
        "{out}"
    );
}
