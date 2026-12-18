//! M16 part 3S (docs/m16.md §3S): scene and file names in Cyrillic and Ukrainian letters. The
//! fixture `tests/projects/cyrillic` has the scenes `Уровень1` and `Рівень2`, a script import
//! `import "помощник"`, a module in `сцени/спільне.mpl`, a picture, a sound and a collision
//! file in Cyrillic folders.

use std::path::PathBuf;

use murka_core::{DirVfs, Game, GameConfig, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/cyrillic")
}

fn frames(game: &mut Game, n: usize) {
    for _ in 0..n {
        if game.exit_requested() {
            return;
        }
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
}

#[test]
fn cyrillic_scenes_scripts_and_assets_run() {
    let vfs = DirVfs::new(fixture()).unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    frames(&mut game, 2);
    assert_eq!(out.take(), "привет, мир\nспільне\nуровень 1 готов\n");
    assert_eq!(game.world().current_scene().unwrap().name, "Уровень1");
    assert!(game.object("Миска").is_some());
    // wait(0.2), then scene.switch("Рівень2") with its .mscn and .mpl in `сцени/`.
    frames(&mut game, 15);
    assert_eq!(game.world().current_scene().unwrap().name, "Рівень2");
    assert_eq!(out.take(), "рівень 2, їжак x = 100.0\n");
    assert!(game.object("Їжак").is_some());
    frames(&mut game, 15);
    assert!(game.exit_requested(), "game.exit() of Рівень2");
    assert_eq!(game.error_count(), 0);
}

#[test]
fn murka_check_accepts_the_cyrillic_project() {
    let report = check_project(Box::new(DirVfs::new(fixture()).unwrap()));
    assert_eq!((report.errors, report.warnings), (0, 0), "{}", report.text);
    assert_eq!((report.scripts, report.scenes), (4, 1));
}

/// A scene name that is not in `scenes` gets a "did you mean" among the Cyrillic names.
#[test]
fn switching_to_a_missing_cyrillic_scene_is_explained() {
    let manifest = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Уровень1\"\n\
        scenes = {\"Уровень1\": {script: res(\"уровень1.murka\")}, \"Уровень2\": {}}\n";
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", manifest)
        .unwrap()
        .with_file("уровень1.murka", "scene.switch(\"Уровень3\")\n")
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let err = match game.start() {
        Err(e) => e.render(),
        Ok(()) => match game.frame(DT) {
            Err(e) => e.render(),
            Ok(_) => panic!("no error"),
        },
    };
    assert!(
        err.contains("there is no scene named 'Уровень3' (did you mean 'Уровень"),
        "{err}"
    );
    assert!(err.contains("usage: scene.switch(name)"), "{err}");
}

/// Names with a separate accent mark (`и` + U+0306, as zips made on macOS store them) get a
/// warning once per folder; one-letter `й` and `ё` get none.
#[test]
fn murka_check_warns_about_decomposed_file_names() {
    let manifest = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
        scenes = {Main: {script: res(\"main.murka\")}}\n";
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", manifest)
        .unwrap()
        .with_file("main.murka", "print(1)\n")
        .unwrap()
        .with_file("йод.txt", "")
        .unwrap()
        .with_file("ёжики/один.txt", "")
        .unwrap()
        .with_file("и\u{306}од.txt", "")
        .unwrap()
        .with_file("е\u{308}жики/один.txt", "")
        .unwrap()
        .with_file("е\u{308}жики/два.txt", "")
        .unwrap();
    let report = check_project(Box::new(vfs));
    assert_eq!((report.errors, report.warnings), (0, 2), "{}", report.text);
    let messages: Vec<&str> = report
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        messages.contains(
            &"the name 'и\u{306}од.txt' has a separate accent mark (U+0306): a path typed in a \
              script will not find it"
        ),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("'е\u{308}жики'") && m.contains("U+0308")),
        "{messages:?}"
    );
    for d in &report.diagnostics {
        assert!(!d.error && d.file.is_empty());
        assert_eq!(
            d.hints,
            ["note: rename it in the editor and type the letter again as one letter (й, ё, ї)"]
        );
    }
    assert!(report.text.contains("warning: the name 'е\u{308}жики'"));
    assert!(report.to_json().contains("\"severity\":\"warning\""));
}

/// `project.mproj` written back keeps Cyrillic scene names in quotes (`is_ascii_plain_name`),
/// so a 1.0 player reads it, and reads back the same.
#[test]
fn the_manifest_writer_quotes_cyrillic_scene_names() {
    use murka_core::manifest::{Orientation, SceneEntry, ScriptExtension};
    use murka_core::{Manifest, ResPath};
    let mut m = Manifest::new_project(
        "Кириллица",
        "com.example.cyrillic",
        ScriptExtension::Murka,
        Orientation::Portrait,
    );
    m.main_scene = "Уровень1".to_owned();
    m.scenes = vec![
        SceneEntry {
            name: "Уровень1".to_owned(),
            file: None,
            script: Some(ResPath::new("уровень1.murka").unwrap()),
        },
        SceneEntry {
            name: "Рівень2".to_owned(),
            file: Some(ResPath::new("сцени/рівень2.mscn").unwrap()),
            script: None,
        },
        SceneEntry {
            name: "Level3".to_owned(),
            file: None,
            script: None,
        },
    ];
    let text = m.to_text();
    assert!(text.contains("mainScene = \"Уровень1\"\n"), "{text}");
    assert!(
        text.contains(
            "scenes = {\n    \"Уровень1\": {script: res(\"уровень1.murka\")},\n    \
             \"Рівень2\": {file: res(\"сцени/рівень2.mscn\")},\n    Level3: {},\n}\n"
        ),
        "{text}"
    );
    let (back, warnings) = Manifest::parse(murka_lang::SourceId(0), &text).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(back.scenes, m.scenes);
    assert_eq!(back.main_scene, "Уровень1");
}
