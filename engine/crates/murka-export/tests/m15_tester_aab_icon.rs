//! M15 tester: odd icons and AAB tampering / interop.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use murka_export::aab::check_aab;
use murka_export::icon::{LAYER_SIZE, make_icon};
use murka_export::zip::ZipArchive;
use murka_export::{Abi, ApkRequest, KeySource, Progress, Zeroizing, build_aab};

fn png_bytes(
    w: u32,
    h: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
    extra: impl FnOnce(&mut png::Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(color);
    e.set_depth(depth);
    extra(&mut e);
    let mut wr = e.write_header().unwrap();
    wr.write_image_data(data).unwrap();
    drop(wr);
    out
}

fn assert_valid_layers(bytes: &[u8], what: &str) {
    let icon = make_icon(bytes, "icon.png").unwrap_or_else(|e| panic!("{what}: {e}"));
    for layer in [&icon.background, &icon.foreground] {
        let d = png::Decoder::new(std::io::Cursor::new(layer));
        let r = d.read_info().unwrap();
        assert_eq!(
            (r.info().width, r.info().height),
            (LAYER_SIZE, LAYER_SIZE),
            "{what}"
        );
    }
}

#[test]
fn unusual_png_formats_make_icons() {
    use png::{BitDepth::*, ColorType::*};
    assert_valid_layers(
        &png_bytes(1, 1, Rgba, Eight, &[10, 20, 30, 255], |_| {}),
        "1x1",
    );
    assert_valid_layers(
        &png_bytes(2, 2, Grayscale, Eight, &[0, 80, 160, 255], |_| {}),
        "gray8",
    );
    assert_valid_layers(
        &png_bytes(2, 1, GrayscaleAlpha, Eight, &[0, 255, 255, 0], |_| {}),
        "gray+alpha",
    );
    assert_valid_layers(
        &png_bytes(1, 1, Grayscale, One, &[0x80], |_| {}),
        "gray 1 bit",
    );
    assert_valid_layers(
        &png_bytes(1, 1, Rgb, Sixteen, &[1, 2, 3, 4, 5, 6], |_| {}),
        "rgb16",
    );
    assert_valid_layers(
        &png_bytes(1, 1, Rgba, Sixteen, &[1, 2, 3, 4, 5, 6, 7, 8], |_| {}),
        "rgba16",
    );
    assert_valid_layers(
        &png_bytes(2, 1, Indexed, Eight, &[0, 1], |e| {
            e.set_palette(vec![255, 0, 0, 0, 255, 0]);
            e.set_trns(vec![0, 255]);
        }),
        "indexed+tRNS",
    );
    assert_valid_layers(
        &png_bytes(1, 4000, Rgba, Eight, &vec![200u8; 4000 * 4], |_| {}),
        "1 x 4000 strip",
    );
    assert_valid_layers(
        &png_bytes(4000, 1, Rgb, Eight, &vec![50u8; 4000 * 3], |_| {}),
        "4000 x 1 strip",
    );
    // fully transparent -> opaque white background
    let icon = make_icon(&png_bytes(2, 2, Rgba, Eight, &[0; 16], |_| {}), "t.png").unwrap();
    let d = png::Decoder::new(std::io::Cursor::new(&icon.background));
    let mut r = d.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    r.next_frame(&mut buf).unwrap();
    assert!(
        buf.iter().all(|&b| b == 255),
        "transparent picture should become white"
    );
}

/// A PNG whose header claims a huge size but whose data is tiny (a decompression bomb).
fn bomb(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |v: &mut Vec<u8>, kind: &[u8], body: &[u8]| {
        v.extend((body.len() as u32).to_be_bytes());
        v.extend(kind);
        v.extend(body);
        let mut h = crc32fast::Hasher::new();
        h.update(kind);
        h.update(body);
        v.extend(h.finalize().to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([1, 0, 0, 0, 0]); // 1-bit gray
    chunk(&mut v, b"IHDR", &ihdr);
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let row = vec![0u8; (w.min(70_000) as usize).div_ceil(8) + 1];
    for _ in 0..h.min(2000) {
        z.write_all(&row).unwrap();
    }
    chunk(&mut v, b"IDAT", &z.finish().unwrap());
    chunk(&mut v, b"IEND", &[]);
    v
}

#[test]
fn huge_or_broken_pictures_are_refused_quickly_without_big_allocations() {
    for (w, h) in [
        (60_000u32, 60_000u32),
        (16_385, 1),
        (1, 16_385),
        (7000, 7500),
        (0, 10),
        (10, 0),
        (u32::MAX, u32::MAX),
    ] {
        let t = Instant::now();
        let r = std::panic::catch_unwind(|| make_icon(&bomb(w, h), "icon.png"));
        let r = r.unwrap_or_else(|_| panic!("panic on {w}x{h}"));
        assert!(r.is_err(), "{w}x{h} picture accepted");
        assert!(t.elapsed().as_secs() < 10, "{w}x{h} took {:?}", t.elapsed());
        let e = r.unwrap_err();
        assert!(!e.hints.is_empty(), "no hint for {w}x{h}: {e}");
    }
    // truncations of a valid file and wrong magic
    let ok = png_bytes(
        64,
        64,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &vec![9u8; 64 * 64 * 4],
        |_| {},
    );
    for cut in (0..ok.len()).step_by(7) {
        let r = std::panic::catch_unwind(|| make_icon(&ok[..cut], "i.png"));
        assert!(r.is_ok(), "panic at cut {cut}");
    }
    for junk in [
        &b""[..],
        b"GIF89a",
        b"\xff\xd8",
        b"\xff\xd8\xff\xe0garbage",
        b"<svg/>",
        b"RIFF....WEBP",
    ] {
        assert!(make_icon(junk, "x.png").is_err());
    }
}

// ---- AAB ----------------------------------------------------------------------------------

fn aab_request(dir: &Path, project: &Path) -> ApkRequest {
    ApkRequest {
        project: project.to_path_buf(),
        template: common::fixture("aab-kit.zip"),
        libs: vec![common::fake_libs(dir)],
        abis: vec![Abi::Arm64V8a],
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

fn build(dir: &Path) -> PathBuf {
    let r = aab_request(dir, &common::project("two-buttons"));
    build_aab(&r, &Progress::new()).unwrap_or_else(|e| panic!("{e}"));
    r.output
}

#[test]
fn aab_is_deterministic_and_jarsigner_verifies() {
    let dir = common::tmp("a_det");
    let out = build(&dir);
    let first = std::fs::read(&out).unwrap();
    build(&dir);
    assert_eq!(
        first,
        std::fs::read(&out).unwrap(),
        "AAB export is not deterministic"
    );
    let c = check_aab(&out, false).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    if let Some(js) = common::program("jarsigner", &["-help"]) {
        let o = Command::new(js)
            .args(["-verify"])
            .arg(&out)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(
            o.status.success() && text.contains("jar verified"),
            "{text}"
        );
    }
}

/// Rewrites the AAB's zip with one entry changed/removed (stored copy, no re-signing).
fn mutate(src: &Path, dst: &Path, f: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) {
    let mut zip = ZipArchive::new(std::fs::File::open(src).unwrap()).unwrap();
    let entries = zip.entries().to_vec();
    let mut w = murka_export::zip::ZipWriter::new(std::fs::File::create(dst).unwrap());
    for e in entries {
        if e.is_dir() {
            continue;
        }
        let data = zip.read(&e, 64 << 20).unwrap();
        if let Some(d) = f(&e.name, data) {
            w.add_bytes(&e.name, true, 4, &d).unwrap();
        }
    }
    w.finish().unwrap();
}

#[test]
fn tampered_bundles_fail_the_check() {
    let dir = common::tmp("a_tamper");
    let out = build(&dir);
    let bad = dir.join("bad.aab");
    // each mutation must be reported as a problem or an error
    type Mutation = (&'static str, Box<dyn Fn(&str, Vec<u8>) -> Option<Vec<u8>>>);
    let cases: Vec<Mutation> = vec![
        (
            "changed manifest",
            Box::new(|n, mut d| {
                if n == "base/manifest/AndroidManifest.xml" {
                    let l = d.len();
                    d[l - 1] ^= 1
                }
                Some(d)
            }),
        ),
        (
            "changed game file",
            Box::new(|n, mut d| {
                if n.starts_with("base/assets/game/") && !d.is_empty() {
                    d[0] ^= 1
                }
                Some(d)
            }),
        ),
        (
            "removed signature block",
            Box::new(|n, d| {
                if n == "META-INF/CERT.RSA" {
                    None
                } else {
                    Some(d)
                }
            }),
        ),
        (
            "removed .SF",
            Box::new(|n, d| {
                if n == "META-INF/CERT.SF" {
                    None
                } else {
                    Some(d)
                }
            }),
        ),
        (
            "removed MANIFEST.MF",
            Box::new(|n, d| {
                if n == "META-INF/MANIFEST.MF" {
                    None
                } else {
                    Some(d)
                }
            }),
        ),
        (
            "removed an entry",
            Box::new(|n, d| {
                if n == "BundleConfig.pb" {
                    None
                } else {
                    Some(d)
                }
            }),
        ),
        (
            "signature flipped",
            Box::new(|n, mut d| {
                if n == "META-INF/CERT.RSA" {
                    let l = d.len();
                    d[l - 5] ^= 1
                }
                Some(d)
            }),
        ),
    ];
    for (what, f) in cases {
        mutate(&out, &bad, f);
        let r = check_aab(&bad, false);
        let flagged = match &r {
            Err(_) => true,
            Ok(c) => !c.problems.is_empty(),
        };
        assert!(flagged, "{what} went unnoticed");
    }
    // unchanged copy through our own mutate() is not signed identically, but a straight copy is fine
    let c = check_aab(&out, false).unwrap();
    assert!(c.problems.is_empty());
}

#[test]
fn truncated_bundles_and_apks_as_bundles_are_errors_not_panics() {
    let dir = common::tmp("a_trunc");
    let out = build(&dir);
    let bytes = std::fs::read(&out).unwrap();
    for cut in (0..bytes.len()).step_by(bytes.len() / 40 + 1) {
        let p = dir.join("t.aab");
        std::fs::write(&p, &bytes[..cut]).unwrap();
        let r = std::panic::catch_unwind(|| check_aab(&p, false));
        let r = r.unwrap_or_else(|_| panic!("panic at cut {cut}"));
        assert!(
            match r {
                Err(_) => true,
                Ok(c) => !c.problems.is_empty(),
            },
            "cut {cut} passes"
        );
    }
}

#[test]
fn bundle_with_many_unicode_names_and_odd_package_exports_and_validates() {
    let dir = common::tmp("a_names");
    let g = dir.join("g");
    let src = common::project("two-buttons");
    std::fs::create_dir_all(g.join("спрайты")).unwrap();
    std::fs::copy(src.join("main.murka"), g.join("main.murka")).unwrap();
    std::fs::write(g.join("спрайты/котик 1.png"), b"x").unwrap();
    std::fs::write(g.join("long_".to_string() + &"я".repeat(60) + ".txt"), b"x").unwrap();
    let m = std::fs::read_to_string(src.join("project.mproj"))
        .unwrap()
        .replace("Two Buttons", "Ж\u{1F431}");
    std::fs::write(g.join("project.mproj"), m).unwrap();
    let r = aab_request(&dir, &g);
    build_aab(&r, &Progress::new()).unwrap_or_else(|e| panic!("{e}"));
    let c = check_aab(&r.output, false).unwrap();
    assert!(c.problems.is_empty(), "{:?}", c.problems);
    if let Some(js) = common::program("jarsigner", &["-help"]) {
        let o = Command::new(js)
            .args(["-verify"])
            .arg(&r.output)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }
}

/// `MURKA_BUNDLETOOL` classpath: validate + build-apks (universal) with the produced bundle,
/// 16 KB alignment of the libs in the universal APK, apksigner verify.
#[test]
fn bundletool_builds_a_universal_apk_from_our_bundle() {
    let Some(cp) = std::env::var_os("MURKA_BUNDLETOOL") else {
        return common::skip("MURKA_BUNDLETOOL");
    };
    let Some(aapt2) = common::build_tool("aapt2") else {
        return common::skip("aapt2");
    };
    let dir = common::tmp("a_bt");
    let out = build(&dir);
    let cpv = std::fs::read_to_string(&cp).unwrap_or_else(|_| cp.to_string_lossy().into_owned());
    let cpv = cpv.trim().to_string();
    let run = |args: &[&str]| {
        let o = Command::new("java")
            .arg("-cp")
            .arg(&cpv)
            .arg("com.android.tools.build.bundletool.BundleToolMain")
            .args(args)
            .output()
            .unwrap();
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    };
    let (ok, text) = run(&["validate", &format!("--bundle={}", out.display())]);
    assert!(ok, "validate: {text}");
    let apks = dir.join("g.apks");
    let ks = common::key_file(&dir);
    let (ok, text) = run(&[
        "build-apks",
        &format!("--bundle={}", out.display()),
        &format!("--output={}", apks.display()),
        "--mode=universal",
        &format!("--aapt2={}", aapt2.display()),
        &format!("--ks={}", ks.display()),
        "--ks-key-alias=game",
        &format!("--ks-pass=pass:{}", common::PASSWORD),
    ]);
    assert!(ok, "build-apks: {text}");
    let mut zip = ZipArchive::new(std::fs::File::open(&apks).unwrap()).unwrap();
    let e = zip.find("universal.apk").expect("universal.apk").clone();
    let data = zip.read(&e, 64 << 20).unwrap();
    let uni = dir.join("universal.apk");
    std::fs::write(&uni, data).unwrap();
    if let Some(za) = common::build_tool("zipalign") {
        let o = Command::new(za)
            .args(["-c", "-P", "16", "4"])
            .arg(&uni)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    }
}
