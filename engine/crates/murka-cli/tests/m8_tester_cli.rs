//! M8 tester: `murka run --input` with a beginner-style fixture and awkward input files.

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

fn input_file(name: &str, content: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content).expect("write file");
    path
}

const GAME: &str = "tests/projects/tester_m8_beginner";

fn run_game(name: &str, input: &str, frames: &str, extra: &[&str]) -> Output {
    let file = input_file(name, input);
    let mut args = vec!["run", "--headless", "--frames", frames, "--input"];
    args.push(file.to_str().unwrap());
    args.extend_from_slice(extra);
    args.push(GAME);
    murka(&args)
}

#[test]
fn coins_are_collected_through_a_class_handler_and_an_import() {
    let out = run_game(
        "m8t-coins.txt",
        "1 tap -250 400\n3 tap -150 400\n",
        "8",
        &[],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "log coin C1 score 1\nlog coin C2 score 2\n"
    );
}

#[test]
fn a_failing_handler_stops_the_run_unless_continue_on_error() {
    let input = "1 tap 250 400\n4 tap 250 400\n";
    let out = run_game("m8t-bad.txt", input, "8", &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = text(&out.stderr);
    assert_eq!(
        stdout.matches("nil has no field 'x'").count(),
        1,
        "{stdout}"
    );
    let out = run_game("m8t-bad2.txt", input, "8", &["--continue-on-error"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = text(&out.stderr);
    assert_eq!(
        stdout.matches("nil has no field 'x'").count(),
        2,
        "{stdout}"
    );
}

#[test]
fn wait_in_pressed_survives_the_finger_lifting() {
    let out = run_game("m8t-wait.txt", "1 tap 250 -400\n", "20", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "wait start\nwait end\n");
}

#[test]
fn hold_runs_each_frame_and_release_comes_with_the_up() {
    let out = run_game("m8t-hold.txt", "2 down 0 -400\n5 up 0 -400\n", "8", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "hold 1\nhold 1\nhold 1\nreleased Hold\n");
}

#[test]
fn ten_fingers_and_cancel_in_a_file() {
    let mut input = String::new();
    for f in 0..10 {
        input += &format!("1 down 0 -400 {f}\n");
    }
    input += "3 cancel\n";
    let out = run_game("m8t-ten.txt", &input, "6", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    // Ten fingers on one object: hold once per step; ten releases are ten `released`.
    assert_eq!(stdout.matches("released Hold").count(), 10, "{stdout}");
    assert_eq!(stdout.matches("hold 10").count(), 2, "{stdout}");
}

#[test]
fn files_with_crlf_tabs_comments_and_unsorted_lines() {
    let out = run_game(
        "m8t-crlf.txt",
        "# comment\r\n\r\n5 up 0 -400\t# lift\r\n2\tdown\t0\t-400\r\n",
        "8",
        &[],
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("released Hold"));
}

#[test]
fn unknown_key_names_are_passed_to_the_game() {
    let out = run_game("m8t-keys.txt", "1 key Foo\n2 key f1\n3 key 5\n", "5", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "key Foo\nkey f1\nkey 5\n");
}

#[test]
fn input_after_the_last_frame_is_ignored() {
    let out = run_game("m8t-late.txt", "100 tap 250 400\n", "5", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
}

#[test]
fn empty_input_file_is_fine() {
    let out = run_game("m8t-empty.txt", "", "3", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn a_huge_frame_number_is_an_error_not_a_panic() {
    // `tap` schedules the up at frame + 1: u64::MAX + 1 overflows (panic in debug builds).
    let out = run_game("m8t-huge.txt", "18446744073709551615 tap 0 0\n", "3", &[]);
    let stderr = text(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
}
