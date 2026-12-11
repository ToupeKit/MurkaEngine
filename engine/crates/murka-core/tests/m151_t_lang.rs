//! M15.1 part T: no English is left in ru/uk output. Runs a long list of broken scripts,
//! scenes and project files in all three languages and checks every `error:` / `note:` line
//! (the labels `error:` and `warning:` and code stay English, docs/m15.1.md §10.2).
//!
//! The language is process-wide, so this file holds one test.

use murka_core::vfs::MemoryVfs;
use murka_core::{Game, GameConfig, GameError};
use murka_i18n::{Lang, set_lang};

const DT: f64 = 1.0 / 60.0;
const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";
const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

/// What a game made of `files` says: the first error, or `OK`.
fn outcome(files: &[(&str, &str)]) -> String {
    let mut vfs = MemoryVfs::new();
    for (path, text) in files {
        vfs = vfs.with_file(path, *text).unwrap();
    }
    let mut game = match Game::open(Box::new(vfs), GameConfig::default()) {
        Ok(g) => g,
        Err(e) => return e.render(),
    };
    let text = |e: GameError| e.render();
    if let Err(e) = game.start() {
        return text(e);
    }
    for _ in 0..3 {
        if let Err(e) = game.frame(DT) {
            return text(e);
        }
    }
    "OK".to_owned()
}

fn script(main: &str) -> String {
    outcome(&[
        ("project.mproj", MANIFEST),
        ("main.mscn", EMPTY_SCENE),
        ("main.murka", main),
    ])
}

fn scene(mscn: &str) -> String {
    outcome(&[
        ("project.mproj", MANIFEST),
        ("main.mscn", mscn),
        ("main.murka", ""),
    ])
}

fn project(extra: &str) -> String {
    outcome(&[
        (
            "project.mproj",
            &format!(
                "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
                 scenes = {{Main: {{script: res(\"main.murka\")}}}}\n{extra}"
            ),
        ),
        ("main.murka", ""),
    ])
}

fn cases() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    for src in include_str!("m151_t/errors.txt").split("\n----\n") {
        all.push((format!("script: {src}"), script(src)));
    }
    for (name, mscn) in [
        (
            "unknown type",
            "mscn 1\n\nnode Main: Node\n    node A: Blob\n    end\nend\n",
        ),
        (
            "duplicate",
            "mscn 1\n\nnode Main: Node\n    node A: GameObject\n    end\n    node A: GameObject\n    end\nend\n",
        ),
        (
            "bad property",
            "mscn 1\n\nnode Main: Node\n    node A: GameObject\n        foo = 1\n    end\nend\n",
        ),
        (
            "bad value",
            "mscn 1\n\nnode Main: Node\n    node A: GameObject\n        x = \"a\"\n    end\nend\n",
        ),
        (
            "syntax",
            "mscn 1\n\nnode Main: Node\n    node A GameObject\n    end\nend\n",
        ),
        ("no header", "node Main: Node\nend\n"),
        (
            "missing end",
            "mscn 1\n\nnode Main: Node\n    node A: GameObject\n",
        ),
        (
            "scroll direction",
            "mscn 1\n\nnode Main: Node\n    node S: Scroll\n        direction = \"up\"\n    end\nend\n",
        ),
        (
            "scroll objects",
            "mscn 1\n\nnode Main: Node\n    node S: Scroll\n        objects = 5\n    end\nend\n",
        ),
        (
            "joystick radius",
            "mscn 1\n\nnode Main: Node\n    node J: Joystick\n        radius = -5.0\n    end\nend\n",
        ),
        (
            "joystick type",
            "mscn 1\n\nnode Main: Node\n    node J: Joystick\n        type = \"flying\"\n    end\nend\n",
        ),
        (
            "camera name",
            "mscn 1\n\nnode Main: Node\n    node Camera: GameObject\n    end\nend\n",
        ),
        (
            "missing script",
            "mscn 1\n\nnode Main: Node\n    node A: GameObject\n        script = res(\"nothing.murka\")\n    end\nend\n",
        ),
        (
            "instance missing",
            "mscn 1\n\nnode Main: Node\n    node A: instance res(\"nothing.mscn\")\n    end\nend\n",
        ),
    ] {
        all.push((format!("scene {name}"), scene(mscn)));
    }
    for (name, extra) in [
        ("bad orientation", "display = {orientation: \"diagonal\"}\n"),
        ("bad size", "display = {width: 0, height: 100}\n"),
        ("bad color", "rendering = {clearColor: \"red\"}\n"),
        ("bad filter", "rendering = {defaultFilter: \"x\"}\n"),
        ("bad gravity", "game = {gravity: \"x\"}\n"),
        ("unknown section", "nothing = 5\n"),
        ("bad fps", "game = {fpsLimit: -5}\n"),
    ] {
        all.push((format!("project {name}"), project(extra)));
    }
    all
}

fn is_code_line(line: &str) -> bool {
    let t = line.trim_start();
    // Source echo, the caret line and the backtrace are code or a location.
    t.starts_with("at ")
        || t.chars().next().is_some_and(|c| c.is_ascii_digit())
        || t.starts_with('|')
}

fn has_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

/// The sentences of one rendered error that must be in the language.
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if is_code_line(line) || line.trim().is_empty() {
            continue;
        }
        let t = line.trim_start();
        for label in ["error:", "warning:", "runtime error:"] {
            if let Some(i) = t.find(label) {
                // `file:line:col: error: message`
                let (before, _) = t.split_at(i);
                if before.is_empty() || before.ends_with(' ') || before.ends_with(':') {
                    out.push(t[i + label.len()..].trim().to_owned());
                    break;
                }
            }
        }
        for label in ["примечание:", "примітка:"] {
            if let Some(rest) = t.strip_prefix(label) {
                out.push(rest.trim().to_owned());
            }
        }
    }
    out
}

fn collect_leaks() -> (usize, Vec<String>) {
    set_lang(Lang::En);
    let en = cases();
    set_lang(Lang::Ru);
    let ru = cases();
    set_lang(Lang::Uk);
    let uk = cases();
    set_lang(Lang::En);

    let mut leaks: Vec<String> = Vec::new();
    let mut errors = 0;
    for (i, (name, english)) in en.iter().enumerate() {
        if *english == "OK" {
            continue;
        }
        errors += 1;
        for (lang, translated) in [("ru", &ru[i].1), ("uk", &uk[i].1)] {
            if translated == english {
                leaks.push(format!("{lang}: identical to English for {name}"));
                continue;
            }
            for s in sentences(translated) {
                if !has_cyrillic(&s) {
                    leaks.push(format!("{lang}: {name}: no Cyrillic in {s:?}"));
                }
                if s.contains('{') && s.contains('}') && !name.contains("function") {
                    let braced = s.split('{').skip(1).any(|p| {
                        p.split('}').next().is_some_and(|w| {
                            !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                        })
                    });
                    if braced {
                        leaks.push(format!("{lang}: {name}: unfilled placeholder in {s:?}"));
                    }
                }
                if lang == "uk" && s.chars().any(|c| "ыэёъ".contains(c)) {
                    leaks.push(format!("uk: {name}: Russian letter in {s:?}"));
                }
                if lang == "ru" && s.chars().any(|c| "іїєґ".contains(c)) {
                    leaks.push(format!("ru: {name}: Ukrainian letter in {s:?}"));
                }
            }
        }
    }
    (errors, leaks)
}

// One test only: the language is process-wide.
#[test]
fn scene_errors_are_translated() {
    let (errors, leaks) = collect_leaks();
    assert!(errors > 150, "only {errors} cases failed in English");
    assert!(leaks.is_empty(), "{} leaks:\n{leaks:#?}", leaks.len());
}
