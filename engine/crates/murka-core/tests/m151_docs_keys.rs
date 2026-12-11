//! M15.1 part L2c: every API doc has its texts in the message catalogue
//! (`locales/en/docs.txt`, keys `docs.<doc name>.summary` and `.note1`, `.note2`, ...), and
//! the English text there is the constant of the docs table, so English output is unchanged.

use murka_core::{Game, GameConfig, MemoryVfs};
use murka_i18n::{Lang, Msg, tr_in};
use murka_lang::docs::doc_key;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn english(key: &str) -> Option<String> {
    Msg::from_key(key).map(|m| tr_in(Lang::En, m, &[]))
}

#[test]
fn every_doc_text_has_a_catalogue_key_with_the_same_english() {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", "")
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let vm = game.vm();
    let mut problems = Vec::new();
    let mut check = |name: &str, suffix: &str, text: &str| {
        let key = doc_key(name, suffix);
        match english(&key) {
            Some(en) if en == text => {}
            Some(en) => problems.push(format!("{key}: catalogue says {en:?}, table {text:?}")),
            None => problems.push(format!("{key}: missing in locales/en/docs.txt")),
        }
    };
    for doc in vm.docs().all() {
        check(doc.name, "summary", doc.summary);
        for (i, note) in doc.notes.iter().enumerate() {
            check(doc.name, &format!("note{}", i + 1), note);
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn hint_labels_and_lines_are_in_the_catalogue() {
    assert_eq!(english("docs.label.usage").as_deref(), Some("usage:"));
    assert_eq!(english("docs.label.example").as_deref(), Some("example:"));
    assert_eq!(english("docs.label.note").as_deref(), Some("note:"));
    assert_eq!(
        english("docs.hint.text_size_note").as_deref(),
        Some(murka_core_text_size_note())
    );
}

/// `TEXT_SIZE_NOTE` is crate-private; the docs table shows it as the note of `Text.size`.
fn murka_core_text_size_note() -> &'static str {
    "a text's size is its touch box, measured from the letters; scale makes the letters bigger"
}
