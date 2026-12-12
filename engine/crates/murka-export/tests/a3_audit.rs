//! Regression tests of the pre-release audit (part A3): exports of projects from someone else
//! must not write through links, read files outside the project, or read unbounded files.

mod common;

use std::path::{Path, PathBuf};

use murka_export::{
    Abi, ApkRequest, ErrorKind, KeySource, Progress, Zeroizing, build_aab, build_apk,
};

fn request(dir: &Path, project: PathBuf, output: PathBuf) -> ApkRequest {
    ApkRequest {
        project,
        template: common::fixture("template.zip"),
        libs: vec![common::fake_libs(dir)],
        abis: vec![Abi::Arm64V8a],
        package_override: None,
        key: KeySource::File {
            path: common::key_file(dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output,
    }
}

/// A copy of two-buttons; `icon` is written into project.mproj when given.
fn game(dir: &Path, icon: Option<&str>) -> PathBuf {
    let game = dir.join("game");
    let src = common::project("two-buttons");
    std::fs::create_dir_all(game.join("sprites")).unwrap();
    for f in ["main.murka", "sprites/player.jpg"] {
        std::fs::copy(src.join(f), game.join(f)).unwrap();
    }
    let mut manifest = std::fs::read_to_string(src.join("project.mproj")).unwrap();
    if let Some(icon) = icon {
        manifest = manifest.replace(
            "name = \"Two Buttons\"",
            &format!("name = \"Two Buttons\"\nicon = res(\"{icon}\")"),
        );
    }
    std::fs::write(game.join("project.mproj"), manifest).unwrap();
    game
}

#[cfg(unix)]
#[test]
fn a_part_file_link_in_the_project_does_not_overwrite_its_target() {
    for aab in [false, true] {
        let dir = common::tmp(&format!("a3_part_link_{aab}"));
        let project = game(&dir, None);
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, "keep me").unwrap();
        // A project from someone else ships export/<name>.part as a link to a file of ours.
        let export = project.join("export");
        std::fs::create_dir_all(&export).unwrap();
        let output = export.join(if aab { "game.aab" } else { "game.apk" });
        let mut part = output.clone().into_os_string();
        part.push(".part");
        std::os::unix::fs::symlink(&victim, &part).unwrap();

        let mut req = request(&dir, project, output.clone());
        if aab {
            req.template = common::fixture("aab-kit.zip");
        }
        let build = if aab { build_aab } else { build_apk };
        build(&req, &Progress::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
        assert!(output.is_file());
        assert!(!Path::new(&part).exists());
    }
}

#[cfg(unix)]
#[test]
fn an_icon_link_outside_the_project_is_refused() {
    let dir = common::tmp("a3_icon_outside");
    let project = game(&dir, Some("icon.jpg"));
    let outside = dir.join("private.jpg");
    std::fs::copy(project.join("sprites/player.jpg"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, project.join("icon.jpg")).unwrap();
    let req = request(&dir, project.clone(), dir.join("out.apk"));
    let e = build_apk(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadProject, "{e}");
    assert!(e.message.contains("icon.jpg"), "{e}");

    // A link inside the project still works.
    std::fs::remove_file(project.join("icon.jpg")).unwrap();
    std::os::unix::fs::symlink("sprites/player.jpg", project.join("icon.jpg")).unwrap();
    build_apk(&req, &Progress::new()).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_device_as_key_file_is_bounded() {
    let dir = common::tmp("a3_key_dev_zero");
    let mut req = request(&dir, game(&dir, None), dir.join("out.apk"));
    req.key = KeySource::File {
        path: PathBuf::from("/dev/zero"),
        alias: None,
        store_password: Zeroizing::new(common::PASSWORD.into()),
        key_password: None,
    };
    let e = build_apk(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Io, "{e}");
    assert!(e.message.contains("/dev/zero"), "{e}");
}
