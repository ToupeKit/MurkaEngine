//! Editor functions of `libmurka.so` (`docs/ARCHITECTURE.md` §13.2): stateless calls the
//! editor makes from a background thread, and the scene editor's preview handle (M14,
//! `docs/scene-editor.md` §5.3). Platform-independent, so they are tested on the desktop;
//! `android::jni` only converts the arguments.

use murka_i18n::t;
use std::path::Path;
use std::rc::Rc;

use murka_core::collision::{self, json::TraceHandle};
use murka_core::{
    CheckReport, DefaultFont, DirVfs, OverlayVfs, ResPath, Vfs, check_project, scenecode,
};
use murka_runtime::ScenePreview;

/// The project folder `dir` with `overlays` (path, text) standing in for its files (the
/// editor's unsaved texts). Paths that are not project paths cannot be scripts of this
/// project and are ignored.
fn project_vfs(dir: &Path, overlays: &[(String, String)]) -> Result<OverlayVfs, String> {
    let base =
        DirVfs::new(dir).map_err(|e| t!(CliPlayerCannotOpenFolder, error = e.to_string()))?;
    let mut vfs = OverlayVfs::new(Box::new(base));
    for (path, text) in overlays {
        if let Ok(path) = ResPath::new(path) {
            vfs.insert(path, text.as_bytes());
        }
    }
    Ok(vfs)
}

/// The `{"ok":false,...}` answer of the scene editor's calls.
fn scene_error(message: &str) -> String {
    murka_core::json::Object::new()
        .bool("ok", false)
        .str("message", message)
        .raw("hints", "[]".to_owned())
        .build()
}

/// `murka check` for the editor: checks the project in `dir` (a real folder: the project
/// itself, or the run mirror of a folder project), with `overlays` (path, text) standing in
/// for the files on disk (the editor's unsaved texts). Returns [`CheckReport::to_json`].
pub fn check_project_json(dir: &Path, overlays: &[(String, String)]) -> String {
    match project_vfs(dir, overlays) {
        Ok(vfs) => check_project(Box::new(vfs)).to_json(),
        Err(e) => CheckReport::failed(e).to_json(),
    }
}

/// `sceneEdit`: runs the scene editor's edit operation `op` (data syntax, §4.4) on the scene
/// `scene` (its name, or its script's path) of the project in `dir` with the unsaved
/// `overlays`; returns [`scenecode::edit_json`]'s answer (new texts, or an error).
pub fn scene_edit_json(dir: &Path, overlays: &[(String, String)], scene: &str, op: &str) -> String {
    match project_vfs(dir, overlays) {
        Ok(vfs) => scenecode::edit_json(Rc::new(vfs), scene, op),
        Err(e) => scene_error(&e),
    }
}

/// `sceneUses`: where the project uses the object name `name` outside its blocks
/// ([`scenecode::uses_json`]).
pub fn scene_uses_json(
    dir: &Path,
    overlays: &[(String, String)],
    scene: &str,
    name: &str,
) -> String {
    match project_vfs(dir, overlays) {
        Ok(vfs) => scenecode::uses_json(Rc::new(vfs), scene, name),
        Err(e) => scene_error(&e),
    }
}

/// `previewCreate`: the scene preview of the project in `dir` (the project itself, or the
/// run mirror of a folder project); `font` is the engine's default font.
pub fn open_preview(dir: &Path, font: DefaultFont) -> Result<ScenePreview, String> {
    let base: Rc<dyn Vfs> = Rc::new(
        DirVfs::new(dir).map_err(|e| t!(CliPlayerCannotOpenFolder, error = e.to_string()))?,
    );
    let mut preview = ScenePreview::new(base);
    preview.set_default_font(font);
    Ok(preview)
}

// ---- collision editor (M14.1, docs/collision-editor.md §7) ---------------------------------

/// `collisionRead`: the collision document JSON (§7.1) of the `.mcol` text `text`; its
/// picture is looked up in the project in `dir` (the project itself, or the run mirror).
pub fn collision_read_json(dir: &Path, text: &str) -> String {
    match DirVfs::new(dir) {
        Ok(vfs) => collision::json::doc_json(&vfs, text),
        Err(e) => scene_error(&t!(CliPlayerCannotOpenFolder, error = e.to_string())),
    }
}

/// `collisionTraceOpen`: decodes and traces the picture `picture` of the project in `dir`
/// once; the handle then gives outlines for any detail without decoding again.
pub fn collision_trace_open(dir: &Path, picture: &str) -> Result<TraceHandle, String> {
    let vfs = DirVfs::new(dir).map_err(|e| t!(CliPlayerCannotOpenFolder, error = e.to_string()))?;
    let path = ResPath::new(picture).map_err(|e| format!("'{picture}': {e}"))?;
    TraceHandle::open(&vfs, &path)
}

/// Pairs the `paths` and `texts` arrays of a JNI call (a missing text is empty).
pub fn pair_texts(paths: Vec<String>, texts: Vec<String>) -> Vec<(String, String)> {
    let mut texts = texts.into_iter();
    paths
        .into_iter()
        .map(|p| (p, texts.next().unwrap_or_default()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_calls() {
        let dir =
            std::env::temp_dir().join(format!("murka-editor-collision-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pictures")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/projects/collision/pictures/bowl.png");
        std::fs::copy(fixture, dir.join("pictures/bowl.png")).unwrap();
        let json = collision_read_json(
            &dir,
            "mcol 1\npicture = res(\"pictures/bowl.png\")\nsize = [64, 48]\nshapes = [{circle: [0, 0, 5]}]\n",
        );
        assert!(
            json.contains("\"pictureFound\":true,\"pictureSize\":[64,48]"),
            "{json}"
        );
        let handle = collision_trace_open(&dir, "pictures/bowl.png").unwrap();
        let traced = handle.trace_json(50);
        assert!(traced.contains("\"points\":8"), "{traced}");
        let e = collision_trace_open(&dir, "pictures/nope.png")
            .err()
            .unwrap();
        assert!(e.contains("nope.png"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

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

    #[test]
    fn scene_edit_and_uses_with_unsaved_texts() {
        let dir = temp_project("scene", "print(1)\n");
        let main = "create.Square(\"Cat\", 0, 0, 10, 10)\nCat.alpha = 50\n".to_owned();
        let overlays = [("main.murka".to_owned(), main.clone())];
        let r = scene_edit_json(
            &dir,
            &overlays,
            "Main",
            "{op: \"set\", index: 0, name: \"Cat\", props: {x: 120, y: -40}}",
        );
        assert!(r.starts_with("{\"ok\":true"), "{r}");
        assert!(
            r.contains("create.Square(\\\"Cat\\\", 120, -40, 10, 10)"),
            "{r}"
        );
        // The scene can also be named by its script.
        let r = scene_edit_json(
            &dir,
            &overlays,
            "main.murka",
            "{op: \"delete\", index: 0, name: \"Cat\"}",
        );
        assert!(r.starts_with("{\"ok\":true"), "{r}");
        // A misspelled key is an error, not a silent no-op.
        let r = scene_edit_json(
            &dir,
            &overlays,
            "Main",
            "{op: \"set\", index: 0, name: \"Cat\", values: {x: 1}}",
        );
        assert!(r.starts_with("{\"ok\":false"), "{r}");
        // Without the unsaved text the file on disk has no Cat: the stale guard refuses.
        let r = scene_edit_json(
            &dir,
            &[],
            "Main",
            "{op: \"set\", index: 0, name: \"Cat\", props: {x: 1}}",
        );
        assert!(r.starts_with("{\"ok\":false"), "{r}");
        let uses = scene_uses_json(
            &dir,
            &[(
                "main.murka".to_owned(),
                format!("{main}func update(dt)\n    Cat.x = 5\nend\n"),
            )],
            "Main",
            "Cat",
        );
        assert!(uses.starts_with("{\"ok\":true,\"uses\":[{"), "{uses}");
        assert!(uses.contains("\"line\":4"), "{uses}");
        std::fs::remove_dir_all(&dir).unwrap();
        let gone = scene_edit_json(&dir, &[], "Main", "{op: \"cameraDelete\"}");
        assert!(gone.contains("cannot open the project folder"), "{gone}");
        assert!(gone.starts_with("{\"ok\":false"), "{gone}");
        let gone = scene_uses_json(&dir, &[], "Main", "Cat");
        assert!(gone.starts_with("{\"ok\":false"), "{gone}");
    }

    #[test]
    fn preview_loads_the_scene_with_unsaved_texts() {
        let dir = temp_project("preview", "");
        let mut p = open_preview(&dir, DefaultFont::None).unwrap();
        let json = p.load(
            &pair_texts(
                vec!["main.murka".to_owned()],
                vec!["create.Square(\"Box\", 10, 20, 30, 40)\n".to_owned()],
            ),
            "Main",
        );
        assert!(json.starts_with("{\"status\":\"ok\""), "{json}");
        assert!(json.contains("\"name\":\"Box\""), "{json}");
        assert!(json.contains("\"w\":30,\"h\":40"), "{json}");
        let broken = p.load(
            &[("main.murka".to_owned(), "create.Square(\n".to_owned())],
            "Main",
        );
        assert!(broken.starts_with("{\"status\":\"parseError\""), "{broken}");
        let missing = p.load(&[], "Nope");
        assert!(missing.starts_with("{\"ok\":false"), "{missing}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(open_preview(&dir, DefaultFont::None).is_err());
    }

    #[test]
    fn pairs_paths_and_texts() {
        let p = pair_texts(vec!["a".into(), "b".into()], vec!["1".into()]);
        assert_eq!(
            p,
            vec![("a".into(), "1".into()), ("b".into(), String::new())]
        );
        assert!(pair_texts(Vec::new(), vec!["x".into()]).is_empty());
    }
}
