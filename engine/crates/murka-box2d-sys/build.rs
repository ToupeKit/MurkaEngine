//! Compiles the vendored Box2D v3 C sources (`docs/ARCHITECTURE.md` §8.1) into a static
//! library, plus `csrc/layout.c`, which reports the C sizes of the bound structs so the
//! tests can compare them with the Rust bindings on every target they run on.
//!
//! Flags: C17, `-ffp-contract=off` (Box2D's cross-platform determinism needs exactly the
//! float operations it writes; fused multiply-adds would change results between CPUs),
//! always `-O2` (debug games stay fast), `BOX2D_DOUBLE_PRECISION` off (it changes the
//! public position type and so the bindings). SIMD is chosen by Box2D's `core.h`: SSE2 on
//! x86_64, NEON on aarch64, scalar on 32-bit ARM. Asserts stay on in debug builds and are
//! compiled out (`NDEBUG`) in release builds.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn c_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "c"))
            .collect(),
        Err(e) => panic!("cannot read {}: {e}", dir.display()),
    };
    // A stable order keeps the archive (and so the build) reproducible.
    files.sort();
    files
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let vendor = root.join("vendor").join("box2d");
    let include = vendor.join("include");
    let src = vendor.join("src");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed=vendor/box2d");

    let release = env::var("PROFILE").is_ok_and(|p| p == "release");
    let mut build = cc::Build::new();
    build
        .include(&include)
        .include(&src)
        .std("c17")
        .flag_if_supported("-ffp-contract=off")
        .opt_level(2)
        .warnings(false);
    if release {
        build.define("NDEBUG", None);
    }
    for file in c_files(&src) {
        build.file(file);
    }
    build.file(root.join("csrc").join("layout.c"));
    build.compile("box2d");
    println!("cargo:include={}", include.display());
}
