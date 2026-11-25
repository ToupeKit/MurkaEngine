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
