//! `build_apk` end to end (docs/export.md §19.7, §19.8): the two-buttons fixture project with
//! the fixture template; our checks always, `apksigner` and `zipalign` of the Android SDK when
//! installed, and a real template when `MURKA_TEMPLATE_APK` points to one.

mod common;

use std::path::PathBuf;
use std::process::Command;

use murka_export::check::check_apk;
use murka_export::zip::ZipArchive;
use murka_export::{
    Abi, ApkRequest, ErrorKind, KeySource, Progress, Stage, WarningKind, Zeroizing, build_apk,
};

fn request(dir: &std::path::Path, project: PathBuf, abis: Vec<Abi>) -> ApkRequest {
    ApkRequest {
        project,
        template: common::fixture("template.zip"),
        libs: vec![common::fake_libs(dir)],
        abis,
        package_override: None,
        key: KeySource::File {
            path: common::key_file(dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output: dir.join("out.apk"),
    }
}

/// A copy of two-buttons with an icon, a hidden folder and a key file.
fn game(dir: &std::path::Path) -> PathBuf {
    let game = dir.join("game");
    let src = common::project("two-buttons");
    std::fs::create_dir_all(game.join("sprites")).unwrap();
    std::fs::create_dir_all(game.join(".murka")).unwrap();
    for f in ["main.murka", "sprites/player.jpg"] {
        std::fs::copy(src.join(f), game.join(f)).unwrap();
    }
    let manifest = std::fs::read_to_string(src.join("project.mproj"))
        .unwrap()
        .replace(
            "name = \"Two Buttons\"",
            "name = \"Две кнопки\"\nicon = res(\"sprites/player.jpg\")",
        );
    std::fs::write(game.join("project.mproj"), manifest).unwrap();
    std::fs::write(game.join(".murka/state"), "x").unwrap();
    std::fs::write(game.join("oops.jks"), "not a key").unwrap();
    game
}

#[test]
fn exports_a_signed_aligned_apk() {
    let dir = common::tmp("e2e");
    let req = request(&dir, game(&dir), vec![Abi::Arm64V8a, Abi::ArmeabiV7a]);
    let progress = Progress::new();
    let report = build_apk(&req, &progress).unwrap();
    assert_eq!(progress.stage(), Stage::Done);
    assert_eq!(report.package, "com.example.twobuttons");
    assert_eq!(
        (report.version_name.as_str(), report.version_code),
        ("1.0.0", 1)
    );
    assert_eq!(report.abis, [Abi::Arm64V8a, Abi::ArmeabiV7a]);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::ExamplePackage && w.message.contains("Google Play")),
        "{:?}",
        report.warnings
    );
    assert!(!dir.join("out.apk.part").exists());
    assert_eq!(
        std::fs::metadata(&report.output).unwrap().len(),
        report.size
    );

    let check = check_apk(&report.output, false).unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(
        check.manifest.package.as_deref(),
        Some("com.example.twobuttons")
    );
    assert_eq!(check.manifest.label.as_deref(), Some("Две кнопки"));
    assert_eq!(check.manifest.orientations, [7]);
    assert_eq!(check.abis, ["arm64-v8a", "armeabi-v7a"]);
    assert_eq!(check.game_files, 3);
    assert_eq!(
        check.signature.as_ref().unwrap().cert_sha256,
        report.cert_sha256
    );

    let mut zip = ZipArchive::new(std::fs::File::open(&report.output).unwrap()).unwrap();
    let names: Vec<String> = zip.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names[0], "AndroidManifest.xml");
    assert!(
        !names
            .iter()
            .any(|n| n.contains("oops.jks") || n.contains(".murka/")),
        "{names:?}"
    );
    let index = zip.find("assets/game.index").unwrap().clone();
    assert_eq!(
        String::from_utf8(zip.read(&index, 1 << 20).unwrap()).unwrap(),
        "murka-index 1\nmain.murka\nproject.mproj\nsprites/player.jpg\n"
    );
    // The icon replaced the template's layers.
    let bg = zip
        .find(murka_export::icon::BACKGROUND_ENTRY)
        .unwrap()
        .clone();
    let png = zip.read(&bg, 1 << 22).unwrap();
    assert_eq!(&png[16..24], &[0, 0, 1, 0xb0, 0, 0, 1, 0xb0], "432 x 432");
    // Same input, same output (the signature is deterministic too).
    let first = std::fs::read(&report.output).unwrap();
    build_apk(&req, &Progress::new()).unwrap();
    assert_eq!(std::fs::read(&report.output).unwrap(), first);

    sdk_tools_accept(&report.output);
}

/// `apksigner verify` and `zipalign -c` from the SDK's build tools, when installed.
fn sdk_tools_accept(apk: &std::path::Path) {
    match common::build_tool("apksigner") {
        Some(apksigner) => {
            let out = Command::new(apksigner)
                .args(["verify", "--verbose", "--min-sdk-version", "26"])
                .arg(apk)
                .output()
                .unwrap();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(out.status.success(), "apksigner: {text}");
            assert!(
                text.contains("Verified using v2 scheme (APK Signature Scheme v2): true"),
                "{text}"
            );
            assert!(
                text.contains("Verified using v3 scheme (APK Signature Scheme v3): true"),
                "{text}"
            );
        }
        None => common::skip("apksigner (build-tools 36.0.0)"),
    }
    match common::build_tool("zipalign") {
        Some(zipalign) => {
            let out = Command::new(zipalign)
                .args(["-c", "-P", "16", "-v", "4"])
                .arg(apk)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "zipalign: {}",
                String::from_utf8_lossy(&out.stdout)
            );
        }
        None => common::skip("zipalign (build-tools 36.0.0)"),
    }
}

#[test]
fn missing_abis_bad_packages_and_cancel() {
    let dir = common::tmp("e2e_errors");
    let mut req = request(&dir, common::project("two-buttons"), vec![Abi::ArmeabiV7a]);
    req.libs = vec![];
    let e = build_apk(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::MissingAbi(Abi::ArmeabiV7a));
    assert_eq!(e.message, "this MurkaEngine has no engine for armeabi-v7a");
    assert!(e.hints[0].contains("choose arm64-v8a"), "{e}");

    let mut req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
    req.package_override = Some("my game".into());
    let e = build_apk(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadPackage);
    assert!(e.message.contains("has a space in it"), "{e}");
    assert!(
        e.to_string()
            .contains("example: package = \"com.yourname.catgame\""),
        "{e}"
    );

    let req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
    let progress = Progress::new();
    progress.cancel();
    let e = build_apk(&req, &progress).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert!(!dir.join("out.apk.part").exists() && !dir.join("out.apk").exists());

    let mut req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
    req.template = common::fixture("AndroidManifest.bin");
    let e = build_apk(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BrokenTemplate, "{e}");

    let mut req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
    req.key = KeySource::File {
        path: common::key_file(&dir),
        alias: None,
        store_password: Zeroizing::new("wrong".into()),
        key_password: None,
    };
    assert_eq!(
        build_apk(&req, &Progress::new()).unwrap_err().kind,
        ErrorKind::WrongPassword
    );
}

#[test]
fn libraries_from_an_apk() {
    let dir = common::tmp("e2e_lib_apk");
    // First export: an APK with libraries, used as the library source of a second one (like
    // the editor's own APK).
    let first = request(
        &dir,
        common::project("two-buttons"),
        vec![Abi::Arm64V8a, Abi::ArmeabiV7a],
    );
    build_apk(&first, &Progress::new()).unwrap();
    let editor = dir.join("editor.apk");
    std::fs::rename(&first.output, &editor).unwrap();
    let mut second = request(&dir, common::project("two-buttons"), vec![Abi::ArmeabiV7a]);
    second.libs = vec![editor.clone()];
    let report = build_apk(&second, &Progress::new()).unwrap();
    assert_eq!(report.lib_sources, [(Abi::ArmeabiV7a, editor)]);
    let check = check_apk(&report.output, false).unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert_eq!(check.abis, ["armeabi-v7a"]);
}

#[test]
fn template_checks() {
    let fixture = check_apk(&common::fixture("template.zip"), true).unwrap();
    assert!(fixture.problems.is_empty(), "{:?}", fixture.problems);
    // An exported APK is not a template.
    let dir = common::tmp("e2e_template_check");
    let req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
    let report = build_apk(&req, &Progress::new()).unwrap();
    let c = check_apk(&report.output, true).unwrap();
    assert!(
        c.problems.iter().any(|p| p.contains("native libraries")),
        "{:?}",
        c.problems
    );
    assert!(
        c.problems.iter().any(|p| p.contains("packed game")),
        "{:?}",
        c.problems
    );
    assert!(
        c.problems.iter().any(|p| p.contains("signed")),
        "{:?}",
        c.problems
    );

    // A real template from Gradle (E5), opt-in.
    match std::env::var_os("MURKA_TEMPLATE_APK") {
        Some(path) => {
            let c = check_apk(std::path::Path::new(&path), true).unwrap();
            assert!(c.problems.is_empty(), "{:?}", c.problems);
            let mut req = request(&dir, common::project("two-buttons"), vec![Abi::Arm64V8a]);
            req.template = PathBuf::from(path);
            let report = build_apk(&req, &Progress::new()).unwrap();
            assert!(
                check_apk(&report.output, false)
                    .unwrap()
                    .problems
                    .is_empty()
            );
            sdk_tools_accept(&report.output);
        }
        None => eprintln!("SKIPPED: the real template check (set MURKA_TEMPLATE_APK)"),
    }
}
