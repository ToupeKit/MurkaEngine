//! M16 part 3S (docs/m16.md §3S.1): APK and AAB export of the fixture with Cyrillic and
//! Ukrainian scene and file names. Entry names keep their letters, carry the ZIP UTF-8 flag
//! (bit 11) in the local and the central header, and `game.index` lists them; the signatures
//! verify (our checks always, `apksigner` / `jarsigner` when installed).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use murka_export::aab::check_aab;
use murka_export::check::check_apk;
use murka_export::zip::{FLAG_UTF8, ZipArchive};
use murka_export::{Abi, ApkRequest, KeySource, Progress, Zeroizing, build_aab, build_apk};

/// The game files of the fixture, in `game.index` order (sorted by bytes).
const GAME_FILES: [&str; 9] = [
    "project.mproj",
    "звуки/прыжок.wav",
    "картинки/миска.png",
    "коллизии/чашка.mcol",
    "помощник.murka",
    "сцени/рівень2.mpl",
    "сцени/рівень2.mscn",
    "сцени/спільне.mpl",
    "уровень1.murka",
];

fn request(dir: &Path, template: PathBuf, output: &str) -> ApkRequest {
    ApkRequest {
        project: common::project("cyrillic"),
        template,
        libs: vec![common::fake_libs(dir)],
        abis: vec![Abi::Arm64V8a],
        package_override: None,
        key: KeySource::File {
            path: common::key_file(dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output: dir.join(output),
    }
}

/// Every game entry is in the archive under `prefix`, with bit 11 set in both headers, and
/// `game.index` lists the files with their Cyrillic names.
fn names_are_kept(archive: &Path, prefix: &str) {
    let bytes = std::fs::read(archive).unwrap();
    let mut zip = ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
    for file in GAME_FILES {
        let name = format!("{prefix}game/{file}");
        let entry = zip
            .find(&name)
            .unwrap_or_else(|| panic!("{name} is missing"))
            .clone();
        let local = entry.local_offset as usize;
        let local_flags = u16::from_le_bytes([bytes[local + 6], bytes[local + 7]]);
        let name_len = u16::from_le_bytes([bytes[local + 26], bytes[local + 27]]) as usize;
        assert_eq!(
            &bytes[local + 30..local + 30 + name_len],
            name.as_bytes(),
            "local header name of {name}"
        );
        if file.is_ascii() {
            assert_eq!(entry.flags & FLAG_UTF8, 0, "{name}");
        } else {
            assert_ne!(entry.flags & FLAG_UTF8, 0, "central flag of {name}");
            assert_ne!(local_flags & FLAG_UTF8, 0, "local flag of {name}");
        }
    }
    let index = zip.find(&format!("{prefix}game.index")).unwrap().clone();
    let text = String::from_utf8(zip.read(&index, 1 << 20).unwrap()).unwrap();
    let mut expected = String::from("murka-index 1\n");
    for file in GAME_FILES {
        expected.push_str(file);
        expected.push('\n');
    }
    assert_eq!(text, expected);
}

#[test]
fn apk_keeps_cyrillic_names() {
    let dir = common::tmp("m16_cyrillic_apk");
    let req = request(&dir, common::fixture("template.zip"), "game.apk");
    let report = build_apk(&req, &Progress::new()).unwrap();
    let check = check_apk(&report.output, false).unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(check.manifest.label.as_deref(), Some("Кириллица"));
    assert_eq!(check.game_files, GAME_FILES.len());
    names_are_kept(&report.output, "assets/");

    if let Some(apksigner) = common::build_tool("apksigner") {
        let out = Command::new(apksigner)
            .args(["verify", "--min-sdk-version", "26"])
            .arg(&report.output)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "apksigner: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    } else {
        common::skip("apksigner (build-tools 36.0.0)");
    }
}

#[test]
fn aab_keeps_cyrillic_names_and_its_jar_signature_verifies() {
    let dir = common::tmp("m16_cyrillic_aab");
    let req = request(&dir, common::fixture("aab-kit.zip"), "game.aab");
    let report = build_aab(&req, &Progress::new()).unwrap();
    let check = check_aab(&report.output, false).unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(check.game_files, GAME_FILES.len());
    names_are_kept(&report.output, "base/assets/");

    // `META-INF/MANIFEST.MF` names the entries in UTF-8, wrapped on character boundaries.
    let mut zip = ZipArchive::new(std::fs::File::open(&report.output).unwrap()).unwrap();
    let manifest = zip.find("META-INF/MANIFEST.MF").unwrap().clone();
    let text = String::from_utf8(zip.read(&manifest, 1 << 22).unwrap()).unwrap();
    let joined = text.replace("\r\n ", "");
    for file in GAME_FILES {
        assert!(
            joined.contains(&format!("Name: base/assets/game/{file}\r\n")),
            "{file} in {joined}"
        );
    }

    if let Some(jarsigner) = common::program("jarsigner", &["-help"]) {
        let out = Command::new(jarsigner)
            .args(["-verify", "-verbose"])
            .arg(&report.output)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{text}");
        assert!(text.contains("jar verified."), "{text}");
    } else {
        common::skip("jarsigner");
    }
}
