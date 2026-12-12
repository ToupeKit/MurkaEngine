//! Pre-release audit (part A2) regressions: hostile scene files, project folders and big
//! inputs must give errors in reasonable time instead of hanging or exhausting memory.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use murka_core::format::parse_scene;
use murka_core::scene::{InstantiateOptions, MAX_SCENE_NODES, SceneLibrary, instantiate};
use murka_core::script::list_project_files;
use murka_core::{ClassRegistry, DirVfs, MemoryVfs, ResPath, SceneTree, Vfs};
use murka_lang::SourceId;

fn p(s: &str) -> ResPath {
    ResPath::new(s).unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("a2_audit")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn instantiate_in(vfs: &dyn Vfs, path: &str) -> (Result<usize, String>, SceneTree) {
    let registry = ClassRegistry::builtin();
    let mut library = SceneLibrary::new();
    let mut tree = SceneTree::new();
    let made = instantiate(
        &mut tree,
        &registry,
        &mut library,
        vfs,
        &p(path),
        InstantiateOptions::default(),
    );
    let result = match made {
        Ok(_) => Ok(tree.len()),
        Err(e) => Err(e.render(library.sources())),
    };
    (result, tree)
}

/// A scene that holds `count` instances of `inner` (or `count` plain nodes without one).
fn scene_with(count: usize, inner: Option<&str>) -> String {
    let mut text = String::from("mscn 1\n\nnode Root: Node\n");
    for i in 0..count {
        match inner {
            Some(path) => text.push_str(&format!("    instance I{i}: res(\"{path}\")\n    end\n")),
            None => text.push_str(&format!("    node N{i}: Node\n    end\n")),
        }
    }
    text.push_str("end\n");
    text
}

#[test]
fn instance_bombs_stop_at_the_node_limit() {
    // 30^6 = 729 million nodes if every instance were expanded.
    let mut vfs = MemoryVfs::new()
        .with_file("l0.mscn", scene_with(30, None))
        .unwrap();
    for level in 1..=6 {
        let inner = format!("l{}.mscn", level - 1);
        vfs = vfs
            .with_file(&format!("l{level}.mscn"), scene_with(30, Some(&inner)))
            .unwrap();
    }
    let start = Instant::now();
    let (result, tree) = instantiate_in(&vfs, "l6.mscn");
    let message = result.unwrap_err();
    assert!(message.contains(&MAX_SCENE_NODES.to_string()), "{message}");
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    // Nothing is left behind in the tree.
    assert!(tree.is_empty());
    // A small nested scene still works.
    let (ok, _) = instantiate_in(&vfs, "l1.mscn");
    assert_eq!(ok.unwrap(), 1 + 30 * 31);
}

#[test]
fn long_instance_chains_stop_before_the_stack_runs_out() {
    // Every file alone is shallow; the chain of 2000 instances is not.
    let mut vfs = MemoryVfs::new()
        .with_file("s0.mscn", scene_with(0, None))
        .unwrap();
    for i in 1..2000 {
        let inner = format!("s{}.mscn", i - 1);
        vfs = vfs
            .with_file(&format!("s{i}.mscn"), scene_with(1, Some(&inner)))
            .unwrap();
    }
    let (result, _) = instantiate_in(&vfs, "s1999.mscn");
    let message = result.unwrap_err();
    assert!(message.contains("nested too deeply"), "{message}");
    let (ok, _) = instantiate_in(&vfs, "s20.mscn");
    assert_eq!(ok.unwrap(), 21);
}

#[test]
fn many_siblings_and_properties_parse_in_linear_time() {
    let count = 60_000;
    let mut text = scene_with(count, None);
    // A duplicate at the end is still found.
    text = text.replace("end\n    node N1: Node\n", "end\n    node N0: Node\n");
    let start = Instant::now();
    let errors = parse_scene(SourceId(0), &text).unwrap_err();
    assert!(
        errors.iter().any(|d| d.message.contains("N0")),
        "{:?}",
        errors[0]
    );
    let mut props = String::from("mscn 1\n\nnode Root: GameObject\n");
    for i in 0..count {
        props.push_str(&format!("    p{i} = 1\n"));
    }
    props.push_str("    p7 = 2\nend\n");
    let errors = parse_scene(SourceId(0), &props).unwrap_err();
    assert_eq!(errors.len(), 1, "{:?}", errors[0]);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );

    // Instantiation checks the names of many children with a set too.
    let vfs = MemoryVfs::new()
        .with_file("big.mscn", scene_with(count, None))
        .unwrap();
    let start = Instant::now();
    let (ok, _) = instantiate_in(&vfs, "big.mscn");
    assert_eq!(ok.unwrap(), count + 1);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn many_save_keys_parse_in_linear_time() {
    let mut text = String::from("msave 1\n\n");
    for i in 0..100_000 {
        text.push_str(&format!("k{i} = {i}\n"));
    }
    let start = Instant::now();
    let doc = murka_core::format::parse_flat(SourceId(0), &text, "msave", 1).unwrap();
    assert_eq!(doc.entries.len(), 100_000);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn dir_vfs_refuses_files_over_the_size_cap() {
    let dir = temp_dir("size_cap");
    fs::write(dir.join("small.txt"), "hi").unwrap();
    // Sparse: no real disk space is used.
    let big = fs::File::create(dir.join("huge.wav")).unwrap();
    big.set_len(murka_core::vfs::MAX_FILE_SIZE + 1).unwrap();
    drop(big);
    let vfs = DirVfs::new(&dir).unwrap();
    assert_eq!(vfs.read(&p("small.txt")).unwrap(), b"hi");
    let e = vfs.read(&p("huge.wav")).unwrap_err();
    assert!(e.to_string().contains("too large"), "{e}");
    // A folder is not a file.
    fs::create_dir_all(dir.join("sub")).unwrap();
    assert!(vfs.read(&p("sub")).is_err());
}

#[cfg(unix)]
#[test]
fn dir_vfs_does_not_block_on_a_fifo() {
    let dir = temp_dir("fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(dir.join("pipe.murka"))
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("mkfifo is not available; skipped");
        return;
    }
    let vfs = DirVfs::new(&dir).unwrap();
    let e = vfs.read(&p("pipe.murka")).unwrap_err();
    // Don't leave a FIFO behind: other tools that walk the target dir would block on it.
    let _ = fs::remove_dir_all(&dir);
    assert!(e.to_string().contains("not a regular file"), "{e}");
}

#[cfg(unix)]
#[test]
fn project_listing_survives_symlink_loops() {
    let dir = temp_dir("loops");
    fs::write(dir.join("main.murka"), "").unwrap();
    std::os::unix::fs::symlink(".", dir.join("a")).unwrap();
    std::os::unix::fs::symlink(".", dir.join("b")).unwrap();
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/enemy.murka"), "").unwrap();
    std::os::unix::fs::symlink("sub", dir.join("alias")).unwrap();
    std::os::unix::fs::symlink("..", dir.join("sub/up")).unwrap();
    let vfs = DirVfs::new(&dir).unwrap();
    // Without the real-folder check this is 2^32 folders; every real folder is listed once,
    // through its first path.
    let start = Instant::now();
    let files = list_project_files(&vfs, &["murka"]);
    let elapsed = start.elapsed();
    // Don't leave symlink loops behind for other tools that walk the target dir.
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(files, ["alias/enemy.murka", "main.murka"]);
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
}

#[test]
fn reloading_a_scene_does_not_grow_the_sources() {
    let vfs = MemoryVfs::new()
        .with_file("a.mscn", scene_with(1, None))
        .unwrap()
        .with_file("broken.mscn", "mscn 1\nnode X: Node\n")
        .unwrap();
    let mut library = SceneLibrary::new();
    let first = library.load(&vfs, &p("a.mscn")).unwrap().source;
    for _ in 0..100 {
        // `scene.unload` + `scene.preload`, and a broken file tried every frame.
        library.forget(&p("a.mscn"));
        assert_eq!(library.load(&vfs, &p("a.mscn")).unwrap().source, first);
        assert!(library.load(&vfs, &p("broken.mscn")).is_err());
    }
    assert!(library.sources().get(SourceId(2)).is_none());
    assert!(library.sources().get(SourceId(1)).is_some());
}
