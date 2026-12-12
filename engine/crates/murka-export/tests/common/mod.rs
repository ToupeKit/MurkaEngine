//! Helpers shared by the murka-export integration tests.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// The password of the test key (made at test time, never stored).
pub const PASSWORD: &str = "test-pass-123";

/// A fresh directory under the target's temp folder.
pub fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("murka_export_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub fn project(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name)
}

/// One PKCS#12 key per test binary (RSA key generation takes a moment).
pub fn test_key() -> &'static [u8] {
    static KEY: OnceLock<Vec<u8>> = OnceLock::new();
    KEY.get_or_init(|| {
        murka_export::keys::create_pkcs12("Murka Test", "game", PASSWORD, 3650).unwrap()
    })
}

/// Writes the test key into `dir/key.p12`.
pub fn key_file(dir: &Path) -> PathBuf {
    let path = dir.join("key.p12");
    std::fs::write(&path, test_key()).unwrap();
    path
}

/// A folder like cargo-ndk's output with stand-in libraries for both ABIs.
pub fn fake_libs(dir: &Path) -> PathBuf {
    let libs = dir.join("libs");
    for (abi, size) in [("arm64-v8a", 70_000), ("armeabi-v7a", 50_000)] {
        std::fs::create_dir_all(libs.join(abi)).unwrap();
        let mut data = b"\x7fELF".to_vec();
        data.extend((0..size).map(|i| (i % 251) as u8));
        std::fs::write(libs.join(abi).join("libmurka.so"), data).unwrap();
    }
    libs
}

/// A build tool of the Android SDK, if installed.
pub fn build_tool(name: &str) -> Option<PathBuf> {
    let sdk = std::env::var_os("ANDROID_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Android/Sdk")))?;
    let tool = sdk.join("build-tools/36.0.0").join(name);
    tool.is_file().then_some(tool)
}

/// A program on PATH, if it runs.
pub fn program(name: &str, probe: &[&str]) -> Option<PathBuf> {
    Command::new(name)
        .args(probe)
        .output()
        .ok()
        .map(|_| PathBuf::from(name))
}

pub fn skip(what: &str) {
    eprintln!("SKIPPED: {what} not found");
}
