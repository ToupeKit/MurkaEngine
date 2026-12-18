//! M16 tester pass over the message catalogue: the scene editor must not call objects that
//! share one name a "group" (`docs/m16.md` 6.8), in any of the three languages.

use std::path::PathBuf;

fn line(lang: &str, file: &str, key: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(lang)
        .join(file);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    text.lines()
        .find(|l| l.starts_with(&format!("{key} =")))
        .unwrap_or_else(|| panic!("no key {key} in {}", p.display()))
        .to_owned()
}

#[test]
fn scene_editor_texts_say_objects_with_one_name_not_group() {
    for key in [
        "scene.edit.group_banner",
        "scene.edit.group_hint_values",
        "scene.edit.group_hint_tip",
        "scene.edit.pasted_group_skipped",
        "scene.order.group_lines",
        "scene.rename.note_group_kept",
        "scene.rename.note_group_made",
    ] {
        for (lang, stem) in [("en", "group"), ("ru", "групп"), ("uk", "груп")] {
            let full = line(lang, "scene.txt", key).to_lowercase();
            let l = full.split_once(" = ").map(|x| x.1.to_owned()).unwrap();
            assert!(!l.contains(stem), "{lang}: {l}");
        }
    }
}
