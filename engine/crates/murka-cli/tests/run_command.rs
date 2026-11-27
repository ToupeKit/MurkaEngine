//! End-to-end tests of `murka run --headless` and `murka check` through the real binary.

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

/// A project folder in the test temp directory.
fn temp_project(name: &str, main: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create project");
    std::fs::write(
        dir.join("project.mproj"),
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
         scenes = {Main: {script: res(\"main.murka\")}}\n",
    )
    .expect("write manifest");
    std::fs::write(dir.join("main.murka"), main).expect("write script");
    dir
}

#[test]
fn headless_run_prints_output_and_snapshot() {
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "70",
        "--snapshot",
        "tests/projects/classes",
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        text(&out.stdout),
        "Hero ready with 3 lives at 0.0, 0.0\nenemies: 2\nalpha 0.0, x 59.0\nenemies left: 2\n\
         enemies after destroy.class: 0\n--- DrawList after 70 frames ---\n\
         clear #1d1d26ff design 720x1280 camera (0, 0) zoom 1\n\
         fixed scene rect at (-285, 590) size (30, 20) rot 0 round 0 #00ff00ff\n"
    );
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
}

#[test]
fn headless_run_stops_at_a_script_error() {
    let dir = temp_project(
        "murka-run-error",
        "print(\"before\")\nwait(0.1)\nx = nil + 1\nprint(\"after\")\n",
    );
    let out = murka(&["run", "--headless", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(text(&out.stdout), "before\n");
    let stderr = text(&out.stderr);
    assert!(stderr.contains("main.murka:3:5: runtime error"), "{stderr}");

    // Without --headless the game opens a window (M6); with no display that fails cleanly
    // (no window ever appears in tests). The game starts only once the window's surface
    // exists (so the scene script sees the real screen size), so nothing runs.
    let out = Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(["run", dir.to_str().unwrap()])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert!(
        text(&out.stderr).contains("cannot open a window"),
        "{out:?}"
    );
}

#[test]
fn check_reports_errors_with_positions() {
    let out = murka(&["check", "tests/projects/scenes"]);
    assert!(out.status.success(), "{out:?}");
    assert!(text(&out.stdout).contains("0 error(s)"));

    let dir = temp_project(
        "murka-check-error",
        "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 150\n",
    );
    let out = murka(&["check", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("main.murka:2:11: error: 150 is out of range for 'alpha' (0 to 100)"),
        "{stderr}"
    );
    assert!(text(&out.stdout).contains("1 error(s)"));
}

#[test]
fn missing_scene_script_reads_the_same_in_run_and_check() {
    let dir = temp_project("murka-run-missing-script", "");
    std::fs::remove_file(dir.join("main.murka")).expect("remove script");
    let message = "error: project.mproj: the script 'main.murka' of scene 'Main' does not exist\n";
    let run = murka(&["run", "--headless", dir.to_str().unwrap()]);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    assert_eq!(text(&run.stderr), message);
    let check = murka(&["check", dir.to_str().unwrap()]);
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    assert_eq!(text(&check.stderr), message);
}

#[test]
fn run_help_and_dt_limits() {
    let out = murka(&["run", "--help"]);
    assert!(out.status.success(), "{out:?}");
    let help = text(&out.stdout);
    assert!(
        help.contains("S must be more than 0")
            && help.contains("longer than 0.1 s counts as 0.1 s"),
        "{help}"
    );
    let dir = temp_project("murka-run-dt", "func update(dt)\n    print(dt)\nend\n");
    for dt in ["0", "-0.5", "0.0"] {
        let out = murka(&["run", "--headless", "--dt", dt, dir.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(2), "{dt}: {out:?}");
        assert!(
            text(&out.stderr).contains(&format!("'--dt' must be more than 0 seconds, got '{dt}'")),
            "{dt}: {}",
            text(&out.stderr)
        );
    }
}
