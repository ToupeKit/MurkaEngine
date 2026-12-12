//! Which project files ship (docs/export.md §6, §19.3).

mod common;

use murka_export::pack::{
    excluded, glob, index_text, is_signing_key, list_game_files, should_deflate,
};

fn paths(dir: &std::path::Path, exclude: &[&str]) -> Vec<String> {
    let exclude: Vec<String> = exclude.iter().map(|s| s.to_string()).collect();
    list_game_files(dir, &exclude)
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect()
}

#[test]
fn packs_the_project_without_hidden_export_keys_and_excluded() {
    let dir = common::tmp("pack");
    for file in [
        "project.mproj",
        "main.murka",
        "sprites/cat.png",
        "sprites/ui/btn.png",
        "_private/a.txt",
        "котик.png",
        ".gitignore",
        ".murka/cache.bin",
        "sprites/.hidden/x.png",
        "export/old.apk",
        "sub/export/kept.txt",
        "release.jks",
        "keys/upload.P12",
        "keys/k.pfx",
        "keys/x.pem",
        "keys/y.key",
        "keys/z.keystore",
        "notes/todo.txt",
        "notes/deep/more.txt",
        "art/cat.psd",
        "art/deep/dog.psd",
        "docs/manual.md",
    ] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, file).unwrap();
    }
    assert_eq!(
        paths(&dir, &["notes/*", "*.psd", "/docs/**"]),
        [
            "_private/a.txt",
            "main.murka",
            "project.mproj",
            "sprites/cat.png",
            "sprites/ui/btn.png",
            "sub/export/kept.txt",
            "котик.png",
        ]
    );
    // Without exclusions, notes/ and the rest come back; keys never do.
    let all = paths(&dir, &[]);
    assert!(all.contains(&"notes/deep/more.txt".to_owned()));
    assert!(all.contains(&"art/deep/dog.psd".to_owned()));
    assert!(!all.iter().any(|p| is_signing_key(p)), "{all:?}");
    // game.index: the header, then the sorted paths.
    let files = list_game_files(&dir, &["notes/**".into(), "art".into(), "docs".into()]).unwrap();
    assert_eq!(
        index_text(&files),
        "murka-index 1\n_private/a.txt\nmain.murka\nproject.mproj\nsprites/cat.png\n\
         sprites/ui/btn.png\nsub/export/kept.txt\nкотик.png\n"
    );
}

#[test]
fn a_folder_without_manifest_is_refused() {
    let dir = common::tmp("pack_no_manifest");
    std::fs::write(dir.join("main.murka"), "print(1)").unwrap();
    let e = list_game_files(&dir, &[]).unwrap_err();
    assert!(e.message.contains("no project.mproj"), "{e}");
    assert!(e.to_string().contains("hint:"), "{e}");
}

#[test]
fn globs() {
    assert!(glob("*.png", "cat.png"));
    assert!(!glob("*.png", "a/cat.png"));
    assert!(glob("a/**", "a/b/c"));
    assert!(glob("a/**/c", "a/c"));
    assert!(glob("a/**/c", "a/b/x/c"));
    assert!(glob("?at.png", "cat.png"));
    assert!(!glob("?at.png", "/at.png"));
    assert!(glob("notes/*", "notes/a"));
    assert!(!glob("notes/*", "notes/a/b"));
    // A matched folder excludes what is inside it.
    let p = vec!["notes/*".to_owned()];
    assert!(excluded(&p, "notes/a/b.txt"));
    assert!(!excluded(&p, "notes"));
    assert!(excluded(&["*.PSD".to_owned()], "x/y.PSD"));
    assert!(!excluded(&["".to_owned()], "x"));
}

#[test]
fn compression_choice_and_keys() {
    for stored in [
        "a.png", "b/c.JPG", "s.ogg", "m.mp3", "w.wav", "x.webp", "v.mp4", "q.m4a", "g.gif",
        "j.jpeg",
    ] {
        assert!(!should_deflate(stored), "{stored}");
    }
    for deflated in [
        "main.murka",
        "a.mpl",
        "s.mscn",
        "c.mcol",
        "font.ttf",
        "project.mproj",
        "README",
    ] {
        assert!(should_deflate(deflated), "{deflated}");
    }
    for key in ["a.jks", "b.KEYSTORE", "c.p12", "d.pfx", "e.pem", "f.key"] {
        assert!(is_signing_key(key), "{key}");
    }
    assert!(!is_signing_key("keys.txt"));
    assert!(!is_signing_key(".jks"));
}
