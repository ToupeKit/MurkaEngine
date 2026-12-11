//! M15.1 part F: `display.orientation = "auto"` exports as `android:screenOrientation =
//! fullUser` (13) in the binary manifest (APK) and the protobuf manifest (AAB)
//! (docs/m15.1.md §7, answer 91a; docs/export.md §7).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use murka_export::aab::{check_aab, proto_xml};
use murka_export::axml::{
    self, Axml, FULL_USER, ManifestPatch, SENSOR_LANDSCAPE, SENSOR_PORTRAIT, orientation_name,
};
use murka_export::check::check_apk;
use murka_export::{
    Abi, ApkRequest, ErrorKind, KeySource, Progress, Zeroizing, build_aab, build_apk,
};

fn patch(orientation: u32) -> ManifestPatch {
    ManifestPatch {
        package: "com.cat.turns".into(),
        version_code: 3,
        version_name: "1.0".into(),
        label: "Поворот".into(),
        orientation,
    }
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(common::fixture(name)).unwrap()
}

#[test]
fn orientation_names() {
    assert_eq!(FULL_USER, 13, "ActivityInfo.SCREEN_ORIENTATION_FULL_USER");
    assert_eq!(orientation_name(SENSOR_LANDSCAPE), Some("sensorLandscape"));
    assert_eq!(orientation_name(SENSOR_PORTRAIT), Some("sensorPortrait"));
    assert_eq!(orientation_name(FULL_USER), Some("fullUser"));
    assert_eq!(orientation_name(4), None);
}

#[test]
fn binary_manifest_gets_full_user() {
    let original = read("AndroidManifest.bin");
    let patched = axml::patch_manifest(&original, &patch(FULL_USER)).unwrap();
    let info = axml::read_info(&Axml::parse(&patched).unwrap());
    assert_eq!(info.orientations, [i64::from(FULL_USER)]);
    assert_eq!(info.package.as_deref(), Some("com.cat.turns"));
    // A patched manifest can be patched again (back to a fixed orientation).
    let again = axml::patch_manifest(&patched, &patch(SENSOR_PORTRAIT)).unwrap();
    let info = axml::read_info(&Axml::parse(&again).unwrap());
    assert_eq!(info.orientations, [i64::from(SENSOR_PORTRAIT)]);
}

#[test]
fn proto_manifest_gets_full_user() {
    let bytes = read("AndroidManifest.pb");
    let patched = proto_xml::patch_manifest(&bytes, &patch(FULL_USER)).unwrap();
    let info = proto_xml::read_info(&patched).unwrap();
    assert_eq!(info.orientations, [i64::from(FULL_USER)]);
    let strings = proto_xml::string_values(&patched).unwrap();
    assert!(strings.contains(&"fullUser".to_owned()), "{strings:?}");
    assert!(
        !strings.contains(&"sensorPortrait".to_owned()),
        "{strings:?}"
    );
    // The binary and the protobuf manifest still say the same after the same patch.
    let binary = axml::patch_manifest(&read("AndroidManifest.bin"), &patch(FULL_USER)).unwrap();
    assert_eq!(axml::read_info(&Axml::parse(&binary).unwrap()), info);
    // A value export never writes is refused instead of written without a name.
    let e = proto_xml::patch_manifest(&bytes, &patch(4)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadProject);
}

/// A project with `display.orientation` set to `orientation`.
fn game(dir: &Path, orientation: &str) -> PathBuf {
    let game = dir.join(format!("game_{orientation}"));
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(
        game.join("project.mproj"),
        format!(
            "mproj 1\n\nname = \"Turns\"\npackage = \"org.tester.turns\"\nversion = \"1.0.0\"\n\
             versionCode = 1\nengineVersion = \"0.1.0\"\nmainScene = \"Main\"\n\
             scenes = {{Main: {{script: res(\"main.murka\")}}}}\nscriptExtension = \".murka\"\n\
             display = {{width: 720, height: 1280, stretch: \"expand\", orientation: \"{orientation}\"}}\n"
        ),
    )
    .unwrap();
    std::fs::write(game.join("main.murka"), "print(screen.orientation)\n").unwrap();
    game
}

fn request(dir: &Path, project: PathBuf, template: PathBuf, output: &str) -> ApkRequest {
    ApkRequest {
        project,
        template,
        libs: vec![common::fake_libs(dir)],
        abis: vec![Abi::Arm64V8a, Abi::ArmeabiV7a],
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

const CASES: [(&str, u32); 3] = [
    ("portrait", SENSOR_PORTRAIT),
    ("landscape", SENSOR_LANDSCAPE),
    ("auto", FULL_USER),
];

#[test]
fn exported_apk_has_the_project_orientation() {
    let dir = common::tmp("m151f_apk");
    for (name, wanted) in CASES {
        let req = request(
            &dir,
            game(&dir, name),
            common::fixture("template.zip"),
            &format!("{name}.apk"),
        );
        let report = build_apk(&req, &Progress::new()).unwrap();
        let check = check_apk(&report.output, false).unwrap();
        assert!(check.problems.is_empty(), "{name}: {:?}", check.problems);
        assert_eq!(check.manifest.orientations, [i64::from(wanted)], "{name}");
        aapt2_shows(&report.output, wanted);
    }
}

#[test]
fn exported_bundle_has_the_project_orientation() {
    let dir = common::tmp("m151f_aab");
    for (name, wanted) in CASES {
        let req = request(
            &dir,
            game(&dir, name),
            common::fixture("aab-kit.zip"),
            &format!("{name}.aab"),
        );
        let report = build_aab(&req, &Progress::new()).unwrap();
        let check = check_aab(&report.output, false).unwrap();
        assert!(check.problems.is_empty(), "{name}: {:?}", check.problems);
        assert_eq!(check.manifest.orientations, [i64::from(wanted)], "{name}");
    }
}

/// When the SDK's aapt2 is installed: Android's own reader sees the patched value.
fn aapt2_shows(apk: &Path, wanted: u32) {
    let Some(aapt2) = common::build_tool("aapt2") else {
        common::skip("aapt2");
        return;
    };
    let out = Command::new(aapt2)
        .args(["dump", "xmltree", "--file", "AndroidManifest.xml"])
        .arg(apk)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    let line = text
        .lines()
        .find(|l| l.contains("screenOrientation"))
        .unwrap_or_else(|| panic!("no screenOrientation in {text}"));
    assert!(line.contains(&format!("={wanted}")), "{line}");
}
