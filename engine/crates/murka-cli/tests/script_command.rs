//! End-to-end tests of `murka script` through the real binary.

use std::path::{Path, PathBuf};
use std::process::Command;

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

fn engine_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_script(name: &str, text: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, text).expect("write temp script");
    path
}

#[test]
fn runs_the_hello_example() {
    let out = murka()
        .current_dir(engine_dir())
        .args(["script", "examples/hello.murka"])
        .output()
        .expect("run murka");
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("Hello from MurkaPL!\nHello, Murka!\nHi, world!\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("fib: 0, 1, 1, 2, 3, 5, 8, 13, 21, 34\n"),
        "{stdout}"
    );
    assert!(out.stderr.is_empty());
}

#[test]
fn reports_compile_errors_with_location() {
    let path = temp_script("compile_error.murka", "speed = 1\nprint(spead)\n");
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(":2:7: error: undefined name 'spead' (did you mean 'speed'?)"),
        "{stderr}"
    );
    assert!(
        stderr.contains("    2 | print(spead)\n      |       ^^^^^\n"),
        "{stderr}"
    );
    assert!(out.stdout.is_empty());
}

#[test]
fn reports_runtime_errors_with_trace() {
    let path = temp_script(
        "runtime_error.murka",
        "print(\"before\")\nfunc f(x)\n    return x // 0\nend\nf(1)\n",
    );
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "before\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(":3:12: runtime error: integer division by zero"),
        "{stderr}"
    );
    assert!(stderr.contains(":3 in f\n"), "{stderr}");
    assert!(stderr.contains(":5 in <module>\n"), "{stderr}");
}

#[test]
fn reports_missing_files() {
    let out = murka()
        .args(["script", "does/not/exist.murka"])
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.starts_with("does/not/exist.murka: error: "),
        "{stderr}"
    );
}

#[test]
fn prints_warnings_and_still_runs() {
    let path = temp_script(
        "warning.murka",
        "class Player\n    health = 10\n    func hurt()\n        self.helth = 1\n    end\nend\n\
         print(\"ran\")\n",
    );
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(":4:14: warning: Player has no field 'helth' (did you mean 'health'?)"),
        "{stderr}"
    );
}

#[test]
fn uncaught_custom_errors_name_their_class() {
    let path = temp_script(
        "custom_error.murka",
        "class LevelError extends Error end\nfunc load()\n    throw LevelError(\"broken\")\nend\n\
         try\n    load()\ncatch e\n    throw e\nend\n",
    );
    let out = murka()
        .args(["script", "--no-timeout"])
        .arg(&path)
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    // A rethrown error keeps the location where it was first raised.
    assert!(
        stderr.contains(":3:5: runtime error: LevelError: broken"),
        "{stderr}"
    );
    assert!(stderr.contains(":3 in load\n"), "{stderr}");
    assert!(stderr.contains(":6 in <module>\n"), "{stderr}");
}

#[test]
fn runs_the_multi_file_example() {
    let out = murka()
        .current_dir(engine_dir())
        .args(["script", "examples/modules/main.murka"])
        .output()
        .expect("run murka");
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("Player Murka (power 30)\n"), "{stdout}");
    assert!(
        stdout.contains("  Boss Big Dog (hp 90, rage 2) - last hit by Murka\n"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("enemies spawned: 2 | max hp: 200\n"),
        "{stdout}"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn imports_use_the_project_root_and_show_the_import_chain() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cycle_project");
    std::fs::create_dir_all(dir.join("lib")).expect("create project");
    std::fs::write(dir.join("lib/main.murka"), "import \"a\"\n").expect("write");
    std::fs::write(
        dir.join("a.murka"),
        "print(\"a\")\nimport \"lib/b\"\nlater = 1\n",
    )
    .expect("write");
    std::fs::write(dir.join("lib/b.mpl"), "import \"../a\"\n\nx = a.later\n").expect("write");
    let out = murka()
        .arg("script")
        .arg("--root")
        .arg(&dir)
        .arg(dir.join("lib/main.murka"))
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "runtime error: 'later' is not defined yet: module 'a.murka' is still loading \
             (import cycle: a.murka -> lib/b.mpl -> a.murka)"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("b.mpl:3 in <module>\n"), "{stderr}");
    assert!(stderr.contains("a.murka:2 in <module>\n"), "{stderr}");
    assert!(stderr.contains("main.murka:1 in <module>\n"), "{stderr}");
    // Without --root, the root is the entry file's folder: `a` is not found there.
    let out = murka()
        .arg("script")
        .arg(dir.join("lib/main.murka"))
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("error: cannot find module \"a\" (looked for 'a.murka', 'a.mpl')"),
        "{stderr}"
    );
}

#[test]
fn wait_really_sleeps() {
    // Three waits of 0.2 s and one of 0.1 s: the script takes at least 0.7 s.
    let path = temp_script(
        "wait_loop.murka",
        "var n = 0\nwhile n < 3 do\n    wait(0.2)\n    n += 1\n    print(\"tick\", n)\nend\n\
         func later()\n    wait(0.1)\n    return \"later\"\nend\nprint(later())\n",
    );
    let start = std::time::Instant::now();
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    let elapsed = start.elapsed();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "tick 1\ntick 2\ntick 3\nlater\n"
    );
    assert!(
        elapsed >= std::time::Duration::from_millis(700),
        "{elapsed:?}"
    );

    // `--no-timeout` and `--root` still work with waits.
    let out = murka()
        .args(["script", "--no-timeout", "--root"])
        .arg(Path::new(env!("CARGO_TARGET_TMPDIR")))
        .arg(&path)
        .output()
        .expect("run murka");
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn wait_errors_name_their_line() {
    let path = temp_script(
        "wait_error.murka",
        "print(\"a\")\nwait(0)\n[3, 1].sort(func(x)\n    wait(1)\n    return x\nend)\n",
    );
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "a\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            ":4:5: runtime error: wait cannot be used in a function that is called by a built-in \
             function (such as a sort key function or toString)"
        ),
        "{stderr}"
    );
}

#[test]
fn output_before_a_wait_appears_before_the_sleep_ends() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let path = temp_script(
        "wait_flush.murka",
        "print(\"before\")\nwait(1.5)\nprint(\"after\")\n",
    );
    let start = std::time::Instant::now();
    let mut child = murka()
        .arg("script")
        .arg(&path)
        .stdout(Stdio::piped())
        .spawn()
        .expect("run murka");
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).expect("read first line");
    let first_at = start.elapsed();
    assert_eq!(line, "before\n");
    // The process is still sleeping: the line was not held back until exit.
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "exited already at {first_at:?}"
    );
    assert!(
        first_at < std::time::Duration::from_millis(1200),
        "{first_at:?}"
    );
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut reader, &mut rest).unwrap();
    let status = child.wait().unwrap();
    assert!(status.success());
    assert_eq!(rest, "after\n");
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(1500),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_busy_loop_after_a_wait_hits_the_timeout() {
    // The timeout counts per resume: the wait itself is fine, the loop after it is not.
    let path = temp_script(
        "wait_then_busy.murka",
        "print(\"start\")\nwait(0.1)\nprint(\"busy\")\nwhile true do end\n",
    );
    let start = std::time::Instant::now();
    let out = murka()
        .arg("script")
        .arg(&path)
        .output()
        .expect("run murka");
    let elapsed = start.elapsed();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "start\nbusy\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("runtime error"), "{stderr}");
    assert!(stderr.to_lowercase().contains("time"), "{stderr}");
    assert!(
        elapsed >= std::time::Duration::from_secs(5)
            && elapsed < std::time::Duration::from_secs(10),
        "{elapsed:?}"
    );
}
