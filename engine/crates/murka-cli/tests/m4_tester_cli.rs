//! `murka script` with imports: `--root`, running from another working directory, both
//! extensions, error output of imported files.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

/// A fresh project folder under the cargo temp dir.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m4_tester_{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let p = root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    root
}

fn text(out: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const FILES: &[(&str, &str)] = &[
    ("lib/util.mpl", "print(\"util\")\nv = 1\n"),
    (
        "scripts/run.murka",
        "import \"lib/util\"\nimport \"../lib/util\" as u2\nprint(util.v, u2.v, util == u2)\n",
    ),
    ("other/elsewhere.murka", "print(\"x\")\n"),
];

#[test]
fn imports_use_the_file_folder_as_root_by_default() {
    let root = project("default_root", FILES);
    let out = murka()
        .current_dir(&root)
        .args(["script", "scripts/run.murka"])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("scripts/run.murka:1:8: error: cannot find module \"lib/util\""),
        "{stderr}"
    );
    assert!(stderr.contains("leaves the project folder"), "{stderr}");
}

#[test]
fn root_flag_works_from_any_working_directory_and_in_any_position() {
    let root = project("root_flag", FILES);
    let elsewhere = project("root_flag_cwd", &[("keep", "")]);
    let file = root.join("scripts/run.murka");
    for args in [
        vec![
            "script".to_owned(),
            "--root".into(),
            root.display().to_string(),
            file.display().to_string(),
        ],
        vec![
            "script".to_owned(),
            file.display().to_string(),
            "--root".into(),
            root.display().to_string(),
        ],
    ] {
        let out = murka()
            .current_dir(&elsewhere)
            .args(&args)
            .output()
            .unwrap();
        let (stdout, stderr) = text(&out);
        assert!(out.status.success(), "{stderr}");
        assert_eq!(stdout, "util\n1 1 true\n");
    }
}

#[test]
fn root_flag_errors() {
    let root = project("root_errors", FILES);
    let file = root.join("scripts/run.murka");
    // A file outside the root.
    let out = murka()
        .args(["script", "--root"])
        .arg(root.join("lib"))
        .arg(&file)
        .output()
        .unwrap();
    let (_, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr.contains("is not inside the project folder"),
        "{stderr}"
    );
    // A missing root.
    let out = murka()
        .args(["script", "--root"])
        .arg(root.join("nope"))
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    // Given twice, or without a value.
    let out = murka()
        .args(["script", "--root"])
        .arg(&root)
        .arg("--root")
        .arg(&root)
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out).1.contains("'--root' is given twice"));
    let out = murka().args(["script", "--root"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn runtime_errors_in_imported_files_name_the_file_and_the_import_chain() {
    let root = project(
        "runtime",
        &[
            ("main.murka", "print(\"before\")\nimport \"sub/bad\"\n"),
            ("sub/bad.mpl", "x = 1\nx = x + nil\n"),
        ],
    );
    let out = murka()
        .arg("script")
        .arg(root.join("main.murka"))
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout, "before\n");
    assert!(stderr.contains("sub/bad.mpl:2:"), "{stderr}");
    assert!(stderr.contains("in <module>"), "{stderr}");
    assert!(stderr.contains("main.murka:2 in <module>"), "{stderr}");
}

#[test]
fn compile_errors_in_imported_files_print_the_import_note_and_run_nothing() {
    let root = project(
        "compile",
        &[
            ("main.mpl", "print(\"never\")\nimport \"a\"\n"),
            ("a.murka", "y = nope\n"),
        ],
    );
    let out = murka()
        .arg("script")
        .arg(root.join("main.mpl"))
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("a.murka:1:5: error: undefined name 'nope'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("main.mpl:2:8: note: 'a.murka' is imported here"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn modules_linked_from_outside_the_project_folder_are_refused() {
    let outside = project(
        "symlink_outside",
        &[("secret.murka", "print(\"outside\")\n")],
    );
    let root = project(
        "symlink",
        &[
            (
                "main.murka",
                "print(\"main\")\nimport \"lib/inside\"\nimport \"escape\"\n",
            ),
            ("real/inside.murka", "print(\"inside\")\n"),
        ],
    );
    // A link inside the project is fine; one that leaves it is not.
    std::os::unix::fs::symlink(root.join("real"), root.join("lib")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.murka"), root.join("escape.murka")).unwrap();
    let out = murka()
        .arg("script")
        .arg(root.join("main.murka"))
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("main.murka:3:8: error: cannot read module 'escape.murka': the file is outside the project folder"),
        "{stderr}"
    );
    assert!(!stderr.contains("lib/inside"), "{stderr}");
    // Without the escaping import, the project runs.
    std::fs::write(
        root.join("main.murka"),
        "print(\"main\")\nimport \"lib/inside\"\n",
    )
    .unwrap();
    let out = murka()
        .arg("script")
        .arg(root.join("main.murka"))
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(stdout, "main\ninside\n");
}

#[test]
fn a_file_in_the_working_directory_runs() {
    let root = project(
        "cwd_file",
        &[
            ("main.murka", "import \"b\"\n"),
            ("b.mpl", "print(\"b\")\n"),
        ],
    );
    let out = murka()
        .current_dir(&root)
        .args(["script", "main.murka"])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(stdout, "b\n");
}
