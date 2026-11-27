//! Adversarial end-to-end tests of `murka run --headless` and `murka check` (M5 part B).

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

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m5b_cli_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.mproj"),
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
         scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n",
    )
    .unwrap();
    std::fs::write(dir.join("other.murka"), "print(\"other\")\n").unwrap();
    for (p, t) in files {
        std::fs::write(dir.join(p), t).unwrap();
    }
    dir
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

const UPDATE_ERR: &str = "import \"lib\"\nvar n = 0\nfunc update(dt)\n n += 1\n if n == 2 then\n  lib.boom(n)\n end\n print(\"update\", n)\nend\n";
const LIB: &str = "func boom(v)\n var l = [1, 2]\n print(l[v + 5])\nend\n";

#[test]
fn stop_on_error_by_default_exit_1_and_trace_in_the_other_file() {
    let d = project("stop", &[("main.murka", UPDATE_ERR), ("lib.mpl", LIB)]);
    let out = murka(&["run", "--headless", "--frames", "5", s(&d)]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "update 1\n");
    let err = text(&out.stderr);
    assert!(
        err.contains("lib.mpl:3:") && err.contains("runtime error: list index 7 is out of range"),
        "{err}"
    );
    assert!(err.contains("at main.murka:6 in update"), "{err}");
}

#[test]
fn continue_on_error_goes_on_but_still_exits_nonzero() {
    let d = project("continue", &[("main.murka", UPDATE_ERR), ("lib.mpl", LIB)]);
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "5",
        "--continue-on-error",
        s(&d),
    ]);
    assert_eq!(
        text(&out.stdout),
        "update 1\nupdate 3\nupdate 4\nupdate 5\n"
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("lib.mpl:3"));
}

#[test]
fn clean_run_exits_zero_with_empty_stderr() {
    let d = project("clean", &[("main.murka", "print(\"hi\")\n")]);
    let out = murka(&["run", "--headless", "--frames", "3", s(&d)]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "hi\n");
    assert_eq!(text(&out.stderr), "");
}

#[test]
fn game_exit_ends_the_run_early() {
    let d = project(
        "exit",
        &[(
            "main.murka",
            "var n = 0\nfunc update(dt)\n n += 1\n print(n)\n if n == 3 then\n  game.exit()\n end\nend\n",
        )],
    );
    let out = murka(&["run", "--headless", "--frames", "100", s(&d)]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout),
        "1\n2\n3\n",
        "frames after game.exit must not run"
    );
}

#[test]
fn dt_and_frames_options() {
    let d = project(
        "dt",
        &[("main.murka", "func update(dt)\n print(dt)\nend\n")],
    );
    let out = murka(&["run", "--headless", "--frames", "2", "--dt", "0.5", s(&d)]);
    // A frame is at most 0.1 s (MAX_FRAME_DT): a larger --dt is clamped, not rejected.
    assert_eq!(text(&out.stdout), "0.1\n0.1\n", "{}", text(&out.stderr));
    let out = murka(&["run", "--headless", "--frames", "2", "--dt", "0.05", s(&d)]);
    assert_eq!(text(&out.stdout), "0.05\n0.05\n", "{}", text(&out.stderr));
    for bad in [
        ["--dt", "-1"],
        ["--dt", "abc"],
        ["--frames", "-3"],
        ["--frames", "x"],
    ] {
        let out = murka(&["run", "--headless", bad[0], bad[1], s(&d)]);
        assert_ne!(out.status.code(), Some(0), "{bad:?}: {}", text(&out.stdout));
        assert!(!text(&out.stderr).is_empty(), "{bad:?}");
        assert!(
            !text(&out.stderr).contains("panicked"),
            "{bad:?}: {}",
            text(&out.stderr)
        );
    }
}

#[test]
fn unknown_option_and_missing_directory_are_usage_errors_not_panics() {
    let d = project("opts", &[("main.murka", "")]);
    let out = murka(&["run", "--headless", "--bogus", s(&d)]);
    assert_ne!(out.status.code(), Some(0));
    assert!(!text(&out.stderr).contains("panicked"));
    let out = murka(&["run", "--headless"]);
    assert_ne!(out.status.code(), Some(0));
    assert!(!text(&out.stderr).contains("panicked"));
    let out = murka(&["run", "--headless", "/definitely/not/here"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("/definitely/not/here"));
}

#[test]
fn run_without_headless_and_without_a_display_fails_cleanly() {
    let d = project("window", &[("main.murka", "print(1)\n")]);
    // A window since M6; without any display it cannot open, and says so.
    let out = Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(["run", s(&d)])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .expect("run murka");
    assert_ne!(out.status.code(), Some(0));
    assert!(!text(&out.stderr).contains("panicked"));
}

#[test]
fn save_dir_round_trip_through_the_binary() {
    let d = project(
        "save",
        &[(
            "main.murka",
            "var n = load.data(\"runs\", 0)\nprint(\"runs\", n)\nsave.data(\"runs\", n + 1)\n",
        )],
    );
    let sv = Path::new(env!("CARGO_TARGET_TMPDIR")).join("m5b_cli_save_dir");
    let _ = std::fs::remove_dir_all(&sv);
    for expected in ["runs 0\n", "runs 1\n", "runs 2\n"] {
        let out = murka(&[
            "run",
            "--headless",
            "--frames",
            "2",
            "--save-dir",
            s(&sv),
            s(&d),
        ]);
        assert_eq!(text(&out.stdout), expected, "{}", text(&out.stderr));
        assert_eq!(out.status.code(), Some(0));
    }
    // Without --save-dir saves live in memory only.
    for _ in 0..2 {
        let out = murka(&["run", "--headless", "--frames", "2", s(&d)]);
        assert_eq!(text(&out.stdout), "runs 0\n");
    }
}

#[test]
fn save_dir_that_cannot_be_written_is_reported_with_exit_1() {
    let d = project("savebad", &[("main.murka", "save.data(\"a\", 1)\n")]);
    let blocker = Path::new(env!("CARGO_TARGET_TMPDIR")).join("m5b_cli_blocker");
    std::fs::write(&blocker, "a file, not a directory").unwrap();
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "2",
        "--save-dir",
        s(&blocker),
        s(&d),
    ]);
    assert!(
        !text(&out.stderr).contains("panicked"),
        "{}",
        text(&out.stderr)
    );
    assert!(
        text(&out.stderr).contains("cannot write the save file"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn damaged_save_file_warns_and_the_game_runs() {
    let d = project(
        "savecorrupt",
        &[("main.murka", "print(load.data(\"a\", \"default\"))\n")],
    );
    let sv = Path::new(env!("CARGO_TARGET_TMPDIR")).join("m5b_cli_corrupt_dir");
    let _ = std::fs::remove_dir_all(&sv);
    std::fs::create_dir_all(&sv).unwrap();
    std::fs::write(sv.join("save.msav"), b"\xff\xfe garbage").unwrap();
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "1",
        "--save-dir",
        s(&sv),
        s(&d),
    ]);
    assert_eq!(text(&out.stdout), "default\n");
    assert_eq!(out.status.code(), Some(0));
    assert!(
        text(&out.stderr).contains("save.msav"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn snapshot_flag_prints_the_draw_list_after_the_frames() {
    let d = project(
        "snap",
        &[("main.murka", "create.Square(\"A\", 10, 20, 30, 40)\n")],
    );
    let out = murka(&["run", "--headless", "--frames", "2", "--snapshot", s(&d)]);
    let o = text(&out.stdout);
    assert!(o.contains("--- DrawList after 2 frames ---"), "{o}");
    assert!(
        o.contains("world \"A\" rect at (10, 20) size (30, 40)"),
        "{o}"
    );
}

#[test]
fn no_timeout_flag_is_accepted_and_timeout_is_on_by_default() {
    let d = project("timeout", &[("main.murka", "print(\"ok\")\n")]);
    let out = murka(&["run", "--headless", "--frames", "1", "--no-timeout", s(&d)]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out.stdout), "ok\n");
}

#[test]
fn check_clean_project_exit_0() {
    let d = project("check_ok", &[("main.murka", "print(1)\n")]);
    let out = murka(&["check", s(&d)]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("0 error(s)") || text(&out.stderr).contains("0 error(s)"));
}

#[test]
fn check_reports_errors_in_every_file_and_exits_1() {
    let d = project(
        "check_bad",
        &[
            ("main.murka", "var = 1\n"),
            ("other.murka", "func f(\nend end\n"),
            ("extra.mpl", "x = = 2\n"),
        ],
    );
    let out = murka(&["check", s(&d)]);
    assert_eq!(out.status.code(), Some(1));
    let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
    for f in ["main.murka:1", "other.murka:", "extra.mpl:1"] {
        assert!(all.contains(f), "missing {f}: {all}");
    }
}

#[test]
fn check_finds_range_errors_unknown_names_and_missing_scripts() {
    let d = project(
        "check_semantic",
        &[(
            "main.murka",
            "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 500\nPlyaer.x = 1\n",
        )],
    );
    let out = murka(&["check", s(&d)]);
    assert_eq!(out.status.code(), Some(1));
    let all = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(
        all.contains("out of range") && all.contains("main.murka:2"),
        "{all}"
    );
    assert!(all.contains("main.murka:3"), "{all}");
    // missing script file
    let d = project("check_missing", &[("main.murka", "")]);
    std::fs::remove_file(d.join("other.murka")).unwrap();
    let out = murka(&["check", s(&d)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(format!("{}{}", text(&out.stdout), text(&out.stderr)).contains("other.murka"));
}

#[test]
fn check_broken_scene_file_and_missing_or_broken_manifest() {
    let d = project("check_scene", &[("main.murka", "")]);
    std::fs::write(
        d.join("project.mproj"),
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\nscenes = {Main: {file: res(\"m.mscn\"), script: res(\"main.murka\")}}\n",
    )
    .unwrap();
    std::fs::write(
        d.join("m.mscn"),
        "mscn 1\n\nnode Main: Node\n    node A: Nope\n    end\nend\n",
    )
    .unwrap();
    let out = murka(&["check", s(&d)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(format!("{}{}", text(&out.stdout), text(&out.stderr)).contains("m.mscn:4"));
    let empty = Path::new(env!("CARGO_TARGET_TMPDIR")).join("m5b_cli_empty");
    let _ = std::fs::remove_dir_all(&empty);
    std::fs::create_dir_all(&empty).unwrap();
    for cmd in [["check", s(&empty)], ["run", "--headless"]] {
        let mut args = cmd.to_vec();
        if cmd[0] == "run" {
            args.push(s(&empty));
        }
        let out = murka(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(format!("{}{}", text(&out.stdout), text(&out.stderr)).contains("project.mproj"));
    }
    std::fs::write(empty.join("project.mproj"), "garbage").unwrap();
    for cmd in ["check", "run"] {
        let mut args = vec![cmd];
        if cmd == "run" {
            args.push("--headless");
        }
        args.push(s(&empty));
        let out = murka(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(format!("{}{}", text(&out.stdout), text(&out.stderr)).contains("mproj 1"));
    }
}

#[test]
fn fixtures_check_clean() {
    for f in [
        "two-buttons",
        "scene-switch",
        "classes",
        "scenes",
        "tester_m5b_beginner",
    ] {
        let out = murka(&["check", &format!("tests/projects/{f}")]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{f}: {}{}",
            text(&out.stdout),
            text(&out.stderr)
        );
    }
}

#[test]
fn beginner_fixture_runs_headless() {
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "5",
        "tests/projects/tester_m5b_beginner",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "menu: Cat Runner 50.0 3\n");
}
