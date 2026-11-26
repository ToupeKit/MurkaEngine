//! `DirVfs` on real directories: reading, listing, and no escapes through symlinks.

use std::fs;
use std::path::PathBuf;

use murka_core::vfs::DirEntry;
use murka_core::{DirVfs, ResPath, Vfs};

/// A fresh directory under Cargo's per-target temp dir.
fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("dir_vfs")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn p(s: &str) -> ResPath {
    ResPath::new(s).unwrap()
}

#[test]
fn reads_and_lists_project_files() {
    let dir = temp_dir("basic");
    let project = dir.join("game");
    fs::create_dir_all(project.join("sprites")).unwrap();
    fs::write(project.join("project.mproj"), "mproj 1\n").unwrap();
    fs::write(project.join("sprites/cat.png"), [1u8, 2, 3]).unwrap();
    let vfs = DirVfs::new(&project).unwrap();

    assert_eq!(vfs.read(&p("sprites/cat.png")).unwrap(), vec![1, 2, 3]);
    assert_eq!(
        vfs.read_to_string(&p("project.mproj")).unwrap(),
        "mproj 1\n"
    );
    assert!(vfs.exists(&p("sprites")));
    assert!(vfs.exists(&p("sprites/./../sprites/cat.png")));
    assert!(!vfs.exists(&p("missing.png")));
    assert!(vfs.read(&p("missing.png")).is_err());
    // Paths are case-sensitive.
    assert!(!vfs.exists(&p("Sprites/cat.png")));
    assert_eq!(
        vfs.list(&ResPath::root()).unwrap(),
        vec![
            DirEntry {
                path: p("project.mproj"),
                is_dir: false
            },
            DirEntry {
                path: p("sprites"),
                is_dir: true
            },
        ]
    );
    assert_eq!(
        vfs.list(&p("sprites")).unwrap()[0].path,
        p("sprites/cat.png")
    );

    fs::write(project.join("bad.txt"), [0xffu8, 0xfe]).unwrap();
    let err = vfs.read_to_string(&p("bad.txt")).unwrap_err();
    assert!(err.to_string().contains("not valid UTF-8"));
}

#[test]
fn root_must_be_a_directory() {
    let dir = temp_dir("root");
    fs::write(dir.join("file"), "x").unwrap();
    assert!(DirVfs::new(dir.join("file")).is_err());
    assert!(DirVfs::new(dir.join("missing")).is_err());
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_the_project() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir("symlinks");
    let project = dir.join("game");
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(dir.join("secret.txt"), "secret").unwrap();
    fs::create_dir_all(dir.join("outside")).unwrap();
    fs::write(dir.join("outside/x.txt"), "x").unwrap();
    fs::write(project.join("assets/real.txt"), "real").unwrap();

    symlink(dir.join("secret.txt"), project.join("leak.txt")).unwrap();
    symlink(dir.join("outside"), project.join("outside")).unwrap();
    symlink(project.join("assets/real.txt"), project.join("alias.txt")).unwrap();
    let vfs = DirVfs::new(&project).unwrap();

    let err = vfs.read(&p("leak.txt")).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!vfs.exists(&p("leak.txt")));
    assert!(vfs.read(&p("outside/x.txt")).is_err());
    assert!(vfs.list(&p("outside")).is_err());
    // A link that stays inside the project works.
    assert_eq!(vfs.read_to_string(&p("alias.txt")).unwrap(), "real");
    // Escaping links are not listed.
    let names: Vec<String> = vfs
        .list(&ResPath::root())
        .unwrap()
        .into_iter()
        .map(|e| e.path.to_string())
        .collect();
    assert_eq!(names, ["alias.txt", "assets"]);
    // `..` never gets that far: it is rejected when the path is made.
    assert!(ResPath::new("../secret.txt").is_err());
}
