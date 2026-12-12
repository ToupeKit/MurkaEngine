//! App bundle export (docs/export.md §16, E9): the protobuf manifest patch on aapt2's
//! fixtures, the JAR signature, and `build_aab` end to end on the fixture kit. Tool-gated:
//! `jarsigner -verify` (JDK) when installed; `bundletool validate` / `build-apks` when
//! `MURKA_BUNDLETOOL` names a bundletool jar or a classpath holding one (never downloaded);
//! the real kit when `MURKA_AAB_KIT` points to `player-aab-kit.zip`.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use murka_export::aab::{self, check_aab, jar_sign, proto_xml};
use murka_export::axml::{self, ManifestPatch};
use murka_export::keys;
use murka_export::zip::{ZipArchive, ZipWriter};
use murka_export::{
    Abi, ApkRequest, ErrorKind, KeySource, Progress, Stage, WarningKind, Zeroizing, build_aab,
};

fn patch() -> ManifestPatch {
    ManifestPatch {
        package: "com.cat.runner".into(),
        version_code: 42,
        version_name: "2.0".into(),
        label: "Котик @home".into(),
        orientation: axml::SENSOR_LANDSCAPE,
    }
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(common::fixture(name)).unwrap()
}

#[test]
fn proto_manifest_round_trips_and_patches() {
    let bytes = read("AndroidManifest.pb");
    let m = proto_xml::Message::parse(&bytes).unwrap();
    assert_eq!(
        m.to_bytes(),
        bytes,
        "an unchanged message is written back identically"
    );
    let info = proto_xml::read_info(&bytes).unwrap();
    assert_eq!(info.package.as_deref(), Some("com.kbs.murkaengine.player"));
    assert_eq!(info.version_code, Some(1));
    assert_eq!(info.version_name.as_deref(), Some("0.1.0"));
    assert_eq!(info.label.as_deref(), Some("MurkaGame"));
    assert_eq!(info.min_sdk, Some(26));
    assert_eq!(info.orientations, [7]);
    assert!(!info.debuggable);
    // The binary and the protobuf manifest say the same.
    let binary = axml::read_info(&axml::Axml::parse(&read("AndroidManifest.bin")).unwrap());
    assert_eq!(binary, info);

    let patched = proto_xml::patch_manifest(&bytes, &patch()).unwrap();
    let after = proto_xml::read_info(&patched).unwrap();
    assert_eq!(after.package.as_deref(), Some("com.cat.runner"));
    assert_eq!(after.version_code, Some(42));
    assert_eq!(after.version_name.as_deref(), Some("2.0"));
    assert_eq!(after.label.as_deref(), Some("Котик @home"));
    assert_eq!(after.orientations, [6]);
    assert_eq!(after.min_sdk, Some(26));
}

#[test]
fn proto_manifest_guards() {
    let e = proto_xml::patch_manifest(&read("AndroidManifest-provider.pb"), &patch()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BrokenTemplate);
    assert!(
        e.message.contains("com.kbs.murkaengine.player.files"),
        "{e}"
    );
    let e =
        proto_xml::patch_manifest(&read("AndroidManifest-debuggable.pb"), &patch()).unwrap_err();
    assert!(e.message.contains("debuggable"), "{e}");
    let e = proto_xml::patch_manifest(&read("AndroidManifest.bin"), &patch()).unwrap_err();
    assert_eq!(
        e.kind,
        ErrorKind::BrokenTemplate,
        "a binary manifest is no protobuf one"
    );
}

/// A signer from the test key.
fn signer() -> Box<dyn keys::Signer> {
    keys::open_signer(common::test_key(), None, common::PASSWORD, None).unwrap()
}

#[test]
fn jar_signature_verifies_and_detects_changes() {
    let entries: Vec<(String, Vec<u8>)> = vec![
        ("BundleConfig.pb".into(), b"config".to_vec()),
        (
            format!("base/assets/game/{}.png", "очень-длинное-имя-".repeat(5)),
            vec![7; 3000],
        ),
    ];
    let digests: Vec<(String, [u8; 32])> = entries
        .iter()
        .map(|(n, d)| (n.clone(), keys::sha256(d)))
        .collect();
    let sig = jar_sign::sign(&digests, signer().as_ref()).unwrap();
    let files: BTreeMap<String, Vec<u8>> = [
        (jar_sign::MANIFEST_NAME.to_owned(), sig.manifest.clone()),
        (jar_sign::SF_NAME.to_owned(), sig.sf.clone()),
        (jar_sign::BLOCK_NAME.to_owned(), sig.block.clone()),
    ]
    .into();
    let map: BTreeMap<String, [u8; 32]> = digests.iter().cloned().collect();
    let v = jar_sign::verify(&map, &files).unwrap();
    assert_eq!(v.entries, 2);
    assert_eq!(v.cert_sha256, keys::sha256(signer().certificate_der()));

    // A changed entry, an added entry, a missing entry.
    let mut changed = map.clone();
    changed.insert("BundleConfig.pb".into(), keys::sha256(b"other"));
    assert!(
        jar_sign::verify(&changed, &files)
            .unwrap_err()
            .contains("changed after signing")
    );
    let mut added = map.clone();
    added.insert("extra.txt".into(), [0; 32]);
    assert!(
        jar_sign::verify(&added, &files)
            .unwrap_err()
            .contains("not signed")
    );
    let mut missing = map.clone();
    missing.remove("BundleConfig.pb");
    assert!(
        jar_sign::verify(&missing, &files)
            .unwrap_err()
            .contains("missing")
    );
    // A changed manifest, .SF or signature.
    for (name, at) in [
        (jar_sign::MANIFEST_NAME, 60usize),
        (jar_sign::SF_NAME, 30),
        (jar_sign::BLOCK_NAME, 1200),
    ] {
        let mut bad = files.clone();
        let bytes = bad.get_mut(name).unwrap();
        let at = at.min(bytes.len() - 1);
        bytes[at] ^= 1;
        assert!(jar_sign::verify(&map, &bad).is_err(), "{name} tampered");
    }
}

fn request(dir: &Path, project: PathBuf, abis: Vec<Abi>, kit: PathBuf) -> ApkRequest {
    ApkRequest {
        project,
        template: kit,
        libs: vec![common::fake_libs(dir)],
        abis,
        package_override: None,
        key: KeySource::File {
            path: common::key_file(dir),
            alias: None,
            store_password: Zeroizing::new(common::PASSWORD.into()),
            key_password: None,
        },
        output: dir.join("game.aab"),
    }
}

/// A copy of two-buttons with an icon, a Cyrillic file name and a hidden folder.
fn game(dir: &Path) -> PathBuf {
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
    std::fs::write(game.join("sprites/котик.txt"), "мяу").unwrap();
    std::fs::write(game.join(".murka/state"), "x").unwrap();
    game
}

fn entry_names(path: &Path) -> Vec<String> {
    let zip = ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    zip.entries().iter().map(|e| e.name.clone()).collect()
}

#[test]
fn exports_a_signed_bundle() {
    let dir = common::tmp("aab_e2e");
    let req = request(
        &dir,
        game(&dir),
        vec![Abi::ArmeabiV7a, Abi::Arm64V8a],
        common::fixture("aab-kit.zip"),
    );
    let progress = Progress::new();
    let report = build_aab(&req, &progress).unwrap();
    assert_eq!(progress.stage(), Stage::Done);
    assert_eq!(report.abis, [Abi::Arm64V8a, Abi::ArmeabiV7a]);
    assert_eq!(report.name, "Две кнопки");
    assert!(
        !report
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::No64Bit)
    );
    assert!(!dir.join("game.aab.part").exists());
    assert_eq!(
        std::fs::metadata(&report.output).unwrap().len(),
        report.size
    );

    let names = entry_names(&report.output);
    assert_eq!(
        &names[..3],
        [
            jar_sign::MANIFEST_NAME,
            jar_sign::SF_NAME,
            jar_sign::BLOCK_NAME
        ]
    );
    for needed in [
        aab::MANIFEST_ENTRY,
        aab::RESOURCES_ENTRY,
        aab::DEX_ENTRY,
        aab::BUNDLE_CONFIG_ENTRY,
        aab::ASSETS_CONFIG_ENTRY,
        aab::NATIVE_CONFIG_ENTRY,
        "base/lib/arm64-v8a/libmurka.so",
        "base/lib/armeabi-v7a/libmurka.so",
        "base/assets/engine/NOTICES.txt",
        "base/assets/game.index",
        "base/assets/game/main.murka",
        "base/assets/game/sprites/котик.txt",
        aab::BACKGROUND_ENTRY,
    ] {
        assert!(names.iter().any(|n| n == needed), "{needed} in {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains(".murka/")));

    let c = check_aab(&report.output, false).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    assert_eq!(
        c.manifest.package.as_deref(),
        Some("com.example.twobuttons")
    );
    assert_eq!(c.manifest.label.as_deref(), Some("Две кнопки"));
    assert_eq!(c.abis, ["arm64-v8a", "armeabi-v7a"]);
    assert_eq!(c.game_files, 4);
    let sig = c.signature.unwrap();
    assert_eq!(sig.cert_sha256, report.cert_sha256);

    // Same input, same bytes (the signature is deterministic: PKCS#1 v1.5, no time).
    let first = std::fs::read(&report.output).unwrap();
    build_aab(&req, &Progress::new()).unwrap();
    assert_eq!(std::fs::read(&report.output).unwrap(), first);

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
    bundletool_checks(&dir, &report.output);
}

#[test]
fn a_changed_bundle_fails_the_check() {
    let dir = common::tmp("aab_tamper");
    let req = request(
        &dir,
        game(&dir),
        vec![Abi::Arm64V8a],
        common::fixture("aab-kit.zip"),
    );
    let report = build_aab(&req, &Progress::new()).unwrap();
    // Rewrite the bundle with one game file changed (valid ZIP, old signature).
    let tampered = dir.join("tampered.aab");
    {
        let mut src = ZipArchive::new(std::fs::File::open(&report.output).unwrap()).unwrap();
        let out = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tampered)
            .unwrap();
        let mut zip = ZipWriter::new(out);
        for e in src.entries().to_vec() {
            let mut data = src.read(&e, 1 << 30).unwrap();
            if e.name == "base/assets/game/main.murka" {
                data.extend_from_slice(b"\n# changed\n");
            }
            zip.add_bytes(&e.name, true, 1, &data).unwrap();
        }
        zip.finish().unwrap().write_unsigned().unwrap();
    }
    let c = check_aab(&tampered, false).unwrap();
    assert!(
        c.problems
            .iter()
            .any(|p| p.contains("main.murka changed after signing")),
        "{:?}",
        c.problems
    );
}

#[test]
fn warns_without_64_bit_and_refuses_hash_folders() {
    let dir = common::tmp("aab_warn");
    let req = request(
        &dir,
        game(&dir),
        vec![Abi::ArmeabiV7a],
        common::fixture("aab-kit.zip"),
    );
    let report = build_aab(&req, &Progress::new()).unwrap();
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.kind == WarningKind::No64Bit)
    );

    std::fs::create_dir_all(req.project.join("tex#astc")).unwrap();
    std::fs::write(req.project.join("tex#astc/a.txt"), "x").unwrap();
    let e = build_aab(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BadProject);
    assert!(e.message.contains("tex#astc"), "{e}");
}

#[test]
fn refuses_an_apk_template_as_kit_and_cancels() {
    let dir = common::tmp("aab_kit");
    let mut req = request(
        &dir,
        game(&dir),
        vec![Abi::Arm64V8a],
        common::fixture("template.zip"),
    );
    let e = build_aab(&req, &Progress::new()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BrokenTemplate);
    assert!(e.to_string().contains("aabKit"), "{e}");

    req.template = common::fixture("aab-kit.zip");
    let progress = Progress::new();
    progress.cancel();
    assert_eq!(
        build_aab(&req, &progress).unwrap_err().kind,
        ErrorKind::Cancelled
    );
    assert!(!dir.join("game.aab").exists() && !dir.join("game.aab.part").exists());

    let c = check_aab(&common::fixture("aab-kit.zip"), true).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    let c = check_aab(&common::fixture("template.zip"), true).unwrap();
    assert!(!c.problems.is_empty());
}

/// `bundletool validate` and `build-apks --mode=universal` (signed with the test key), then
/// `apksigner verify` of the universal APK, when `MURKA_BUNDLETOOL` is set.
fn bundletool_checks(dir: &Path, bundle: &Path) {
    let Some(tool) = std::env::var_os("MURKA_BUNDLETOOL") else {
        common::skip("bundletool (set MURKA_BUNDLETOOL to its jar or classpath)");
        return;
    };
    let tool = tool.to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let mut c = Command::new("java");
        if tool.ends_with(".jar") && !tool.contains(':') {
            c.arg("-jar").arg(&tool);
        } else {
            c.arg("-cp")
                .arg(&tool)
                .arg("com.android.tools.build.bundletool.BundleToolMain");
        }
        let out = c.args(args).output().unwrap();
        assert!(
            out.status.success(),
            "bundletool {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let bundle = bundle.to_string_lossy().into_owned();
    run(&["validate", &format!("--bundle={bundle}")]);
    let apks = dir.join("game.apks");
    let _ = std::fs::remove_file(&apks);
    let key = dir.join("key.p12");
    let mut args = vec![
        "build-apks".to_owned(),
        "--mode=universal".to_owned(),
        format!("--bundle={bundle}"),
        format!("--output={}", apks.display()),
        format!("--ks={}", key.display()),
        format!("--ks-pass=pass:{}", common::PASSWORD),
        "--ks-key-alias=game".to_owned(),
    ];
    // The Maven build of bundletool (the one Gradle caches) has no aapt2 inside.
    if let Some(aapt2) = common::build_tool("aapt2") {
        args.push(format!("--aapt2={}", aapt2.display()));
    }
    run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let mut set = ZipArchive::new(std::fs::File::open(&apks).unwrap()).unwrap();
    let universal = set.find("universal.apk").cloned().expect("universal.apk");
    let apk = dir.join("universal.apk");
    std::fs::write(&apk, set.read(&universal, 1 << 30).unwrap()).unwrap();
    let names = entry_names(&apk);
    for needed in [
        "lib/arm64-v8a/libmurka.so",
        "assets/game.index",
        "assets/game/main.murka",
    ] {
        assert!(names.iter().any(|n| n == needed), "{needed} in {names:?}");
    }
    if let Some(apksigner) = common::build_tool("apksigner") {
        let out = Command::new(apksigner)
            .args(["verify", "--min-sdk-version", "26"])
            .arg(&apk)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// The real kit (`MURKA_AAB_KIT=android/player/build/outputs/aab-kit/player-aab-kit.zip`).
#[test]
fn real_kit_when_given() {
    let Some(kit) = std::env::var_os("MURKA_AAB_KIT").map(PathBuf::from) else {
        common::skip("MURKA_AAB_KIT");
        return;
    };
    let c = check_aab(&kit, true).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    let dir = common::tmp("aab_real_kit");
    let req = request(&dir, game(&dir), vec![Abi::Arm64V8a, Abi::ArmeabiV7a], kit);
    let report = build_aab(&req, &Progress::new()).unwrap();
    let c = check_aab(&report.output, false).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    bundletool_checks(&dir, &report.output);
}
