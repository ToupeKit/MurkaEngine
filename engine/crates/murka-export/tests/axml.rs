//! Binary manifest reading and patching on aapt2-made fixtures (docs/export.md §7, §19.2).

mod common;

use murka_export::ErrorKind;
use murka_export::axml::{
    Axml, ManifestPatch, SENSOR_LANDSCAPE, SENSOR_PORTRAIT, patch_manifest, read_info,
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(common::fixture(name)).unwrap()
}

fn patch(label: &str) -> ManifestPatch {
    ManifestPatch {
        package: "com.yourname.catgame".into(),
        version_code: 42,
        version_name: "1.2.3".into(),
        label: label.into(),
        orientation: SENSOR_LANDSCAPE,
    }
}

#[test]
fn reads_the_template_values() {
    let x = Axml::parse(&fixture("AndroidManifest.bin")).unwrap();
    let info = read_info(&x);
    assert_eq!(info.package.as_deref(), Some("com.kbs.murkaengine.player"));
    assert_eq!(info.version_code, Some(1));
    assert_eq!(info.version_name.as_deref(), Some("0.1.0"));
    assert_eq!(info.label.as_deref(), Some("MurkaGame"));
    assert_eq!(info.min_sdk, Some(26));
    assert_eq!(info.orientations, [SENSOR_PORTRAIT as i64]);
    assert!(!info.debuggable && !info.test_only);
}

#[test]
fn unchanged_write_is_identical() {
    for name in [
        "AndroidManifest.bin",
        "AndroidManifest-provider.bin",
        "AndroidManifest-debuggable.bin",
    ] {
        let bytes = fixture(name);
        assert_eq!(Axml::parse(&bytes).unwrap().to_bytes(), bytes, "{name}");
    }
}

#[test]
fn patches_read_back_with_a_cyrillic_label() {
    let original = fixture("AndroidManifest.bin");
    let patched = patch_manifest(&original, &patch("Котик и рыбки 🐟")).unwrap();
    let x = Axml::parse(&patched).unwrap();
    let info = read_info(&x);
    assert_eq!(info.package.as_deref(), Some("com.yourname.catgame"));
    assert_eq!(info.version_code, Some(42));
    assert_eq!(info.version_name.as_deref(), Some("1.2.3"));
    assert_eq!(info.label.as_deref(), Some("Котик и рыбки 🐟"));
    assert_eq!(info.orientations, [SENSOR_LANDSCAPE as i64]);
    assert_eq!(info.min_sdk, Some(26));
    // The resource-mapped strings did not move: every element and attribute is the same.
    let before = Axml::parse(&original).unwrap();
    assert_eq!(before.elements().len(), x.elements().len());
    for (a, b) in before.elements().iter().zip(x.elements()) {
        assert_eq!(a.name, b.name);
        let ids = |x: &Axml, e: &murka_export::axml::Element| -> Vec<Option<u32>> {
            e.attributes.iter().map(|at| x.resource_id(at)).collect()
        };
        assert_eq!(ids(&before, a), ids(&x, b));
    }
    // Patching the patched file again works too.
    let again = patch_manifest(&patched, &patch("Second")).unwrap();
    assert_eq!(
        read_info(&Axml::parse(&again).unwrap()).label.as_deref(),
        Some("Second")
    );
    // Deterministic.
    assert_eq!(
        patched,
        patch_manifest(&original, &patch("Котик и рыбки 🐟")).unwrap()
    );
}

#[test]
fn both_string_pool_encodings() {
    let bytes = fixture("AndroidManifest.bin");
    let mut x = Axml::parse(&bytes).unwrap();
    let utf8 = !x.is_utf8();
    x.set_utf8(utf8);
    let other = x.to_bytes();
    let y = Axml::parse(&other).unwrap();
    assert_eq!(y.is_utf8(), utf8);
    assert_eq!(read_info(&y), read_info(&Axml::parse(&bytes).unwrap()));
    // And unchanged in that encoding, and patchable.
    assert_eq!(y.to_bytes(), other);
    let patched = patch_manifest(&other, &patch("Котик")).unwrap();
    let z = Axml::parse(&patched).unwrap();
    assert_eq!(z.is_utf8(), utf8);
    assert_eq!(read_info(&z).label.as_deref(), Some("Котик"));
    assert_eq!(
        read_info(&z).package.as_deref(),
        Some("com.yourname.catgame")
    );
}

#[test]
fn package_derived_values_and_debuggable_templates_are_refused() {
    let e = patch_manifest(&fixture("AndroidManifest-provider.bin"), &patch("X")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BrokenTemplate);
    assert!(
        e.message.contains("com.kbs.murkaengine.player.files"),
        "{e}"
    );
    assert!(e.to_string().contains("hint:"), "{e}");
    let e = patch_manifest(&fixture("AndroidManifest-debuggable.bin"), &patch("X")).unwrap_err();
    assert!(e.message.contains("debuggable"), "{e}");
    assert!(Axml::parse(b"PK\x03\x04 not xml").is_err());
    assert!(Axml::parse(&fixture("AndroidManifest.bin")[..100]).is_err());
}
