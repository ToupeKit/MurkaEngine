//! Editor functions of `libmurka.so` (`docs/ARCHITECTURE.md` §13.2): stateless calls the
//! editor makes from a background thread. Platform-independent, so they are tested on the
//! desktop; `android::jni` only converts the arguments.

use std::path::Path;

use murka_core::{CheckReport, DirVfs, OverlayVfs, ResPath, check_project};

/// `murka check` for the editor: checks the project in `dir` (a real folder: the project
/// itself, or the run mirror of a folder project), with `overlays` (path, text) standing in
/// for the files on disk (the editor's unsaved texts). Returns [`CheckReport::to_json`].
pub fn check_project_json(dir: &Path, overlays: &[(String, String)]) -> String {
    let base = match DirVfs::new(dir) {
        Ok(vfs) => vfs,
        Err(e) => {
            return CheckReport::failed(format!("cannot open the project folder: {e}")).to_json();
        }
    };
    let mut vfs = OverlayVfs::new(Box::new(base));
    for (path, text) in overlays {
        // A path that is not a project path cannot be a script of this project.
        if let Ok(path) = ResPath::new(path) {
            vfs.insert(path, text.as_bytes());
        }
    }
    check_project(Box::new(vfs)).to_json()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_folder_with_unsaved_texts() {
        let dir = std::env::temp_dir().join(format!("murka-editor-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("project.mproj"),
            "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
             scenes = {Main: {script: res(\"main.murka\")}}\n",
        )
        .unwrap();
        std::fs::write(dir.join("main.murka"), "print(1)\n").unwrap();
        let clean = check_project_json(&dir, &[]);
        assert!(clean.starts_with("{\"errors\":0,"), "{clean}");
        let broken = check_project_json(&dir, &[("main.murka".into(), "x = = 1\n".into())]);
        assert!(broken.starts_with("{\"errors\":1,"), "{broken}");
        assert!(broken.contains("\"line\":1"), "{broken}");
        // Bad overlay paths are ignored, not an error.
        let ignored = check_project_json(&dir, &[("../x.murka".into(), "x = =".into())]);
        assert!(ignored.starts_with("{\"errors\":0,"), "{ignored}");
        std::fs::remove_dir_all(&dir).unwrap();
        let missing = check_project_json(&dir, &[]);
        assert!(
            missing.contains("cannot open the project folder"),
            "{missing}"
        );
    }

    fn temp_project(tag: &str, main: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("murka-editor-t-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("project.mproj"),
            "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
             scenes = {Main: {script: res(\"main.murka\")}}\n",
        )
        .unwrap();
        std::fs::write(dir.join("main.murka"), main).unwrap();
        dir
    }

    #[test]
    fn overlay_overrides_a_good_file_with_a_bad_text_and_back() {
        let dir = temp_project("ov", "print(1)\n");
        let bad = check_project_json(&dir, &[("main.murka".into(), "x = = 1\n".into())]);
        assert!(bad.starts_with("{\"errors\":1,"), "{bad}");
        // Disk is broken, the unsaved text is fixed: no error.
        std::fs::write(dir.join("main.murka"), "x = = 1\n").unwrap();
        let fixed = check_project_json(&dir, &[("main.murka".into(), "print(2)\n".into())]);
        assert!(fixed.starts_with("{\"errors\":0,"), "{fixed}");
        // Path spellings that normalize to the same file also override.
        let dotted =
            check_project_json(&dir, &[("./sub/../main.murka".into(), "print(2)\n".into())]);
        assert!(dotted.starts_with("{\"errors\":0,"), "{dotted}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_unsaved_script_is_checked_only_when_imported() {
        let dir = temp_project("new", "import \"extra\"\nprint(1)\n");
        // The imported file exists only as an unsaved text, and it is broken.
        let r = check_project_json(&dir, &[("extra.murka".into(), "func f(\n".into())]);
        assert!(!r.starts_with("{\"errors\":0,"), "{r}");
        assert!(r.contains("\"file\":\"extra.murka\""), "{r}");
        // And fine when its text is fine.
        let ok = check_project_json(&dir, &[("extra.murka".into(), "func f()\nend\n".into())]);
        assert!(ok.starts_with("{\"errors\":0,"), "{ok}");
        // Without any text the import is an error that names the file.
        let missing = check_project_json(&dir, &[]);
        assert!(!missing.starts_with("{\"errors\":0,"), "{missing}");
        assert!(missing.contains("extra"), "{missing}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn deleted_file_on_disk_is_reported() {
        let dir = temp_project("del", "import \"gone\"\n");
        let r = check_project_json(&dir, &[]);
        assert!(!r.starts_with("{\"errors\":0,"), "{r}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hostile_overlay_paths_never_write_or_read_outside() {
        let dir = temp_project("evil", "print(1)\n");
        let outside = dir
            .parent()
            .unwrap()
            .join(format!("murka-outside-{}.murka", std::process::id()));
        let _ = std::fs::remove_file(&outside);
        let bad = [
            "../x.murka",
            "/etc/passwd",
            "a\\b.murka",
            "a/../../x",
            "..",
            "x\0y",
            "x\ny",
        ];
        let overlays: Vec<(String, String)> = bad
            .iter()
            .map(|p| ((*p).to_owned(), "x = =".to_owned()))
            .collect();
        let r = check_project_json(&dir, &overlays);
        assert!(r.starts_with("{\"errors\":0,"), "{r}");
        assert!(!outside.exists());
        // An empty path is the project root; it must not replace anything or crash.
        let r = check_project_json(
            &dir,
            &[(String::new(), "x".into()), (".".into(), "x".into())],
        );
        assert!(r.starts_with("{\"errors\":0,"), "{r}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unicode_and_crlf_texts() {
        let dir = temp_project("uni", "print(1)\n");
        let text = "\u{feff}print(\"кот 🐱\")\r\nx = = 1\r\n";
        let r = check_project_json(&dir, &[("main.murka".into(), text.into())]);
        assert!(r.starts_with("{\"errors\":1,"), "{r}");
        assert!(r.contains("\"line\":2"), "{r}");
        // Valid JSON-ish output: no raw control characters.
        assert!(!r.chars().any(|c| (c as u32) < 0x20), "{r:?}");
        let empty = check_project_json(&dir, &[("main.murka".into(), String::new())]);
        assert!(empty.starts_with("{\"errors\":0,"), "{empty}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn json_stays_one_line_for_messages_with_quotes() {
        let dir = temp_project("q", "print(1)\n");
        let r = check_project_json(
            &dir,
            &[("main.murka".into(), "x = \"unterminated\ny = 1\n".into())],
        );
        assert!(!r.contains('\n'), "{r:?}");
        assert!(r.starts_with("{\"errors\":") && r.ends_with("]}"), "{r}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
