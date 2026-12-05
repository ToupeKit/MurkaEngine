//! Game export (`docs/export.md`): builds a signed APK of a MurkaEngine project from the player
//! template and the engine library, without Gradle or any Android SDK tool.
//!
//! - [`build_apk`] packs the project ([`pack`]), patches the template's binary manifest
//!   ([`axml`]), makes the launcher icon ([`icon`]), writes an aligned ZIP ([`zip`]) and signs
//!   it with APK Signature Scheme v2 + v3 ([`sign`]).
//! - [`keys`] reads PKCS#12 and JKS keystores, writes PKCS#12 and makes new keys.
//! - [`sign::verify`] checks a signed APK (tests and `murka apk-check`).
//!
//! Platform-independent: no JNI, no GL, no processes. The callers run the script checks
//! (`murka check`, `checkProject`) before exporting.

pub mod aab;
pub mod apk;
pub mod axml;
pub mod check;
pub mod der;
pub mod icon;
pub mod keys;
pub mod names;
pub mod pack;
pub mod sign;
pub mod zip;

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

pub use aab::build_aab;
pub use apk::build_apk;
pub use keys::{KeyInfo, SignatureAlgorithm, Signer};
pub use zeroize::Zeroizing;

/// An Android ABI the engine library is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Abi {
    Arm64V8a,
    ArmeabiV7a,
}

impl Abi {
    pub const ALL: [Abi; 2] = [Abi::Arm64V8a, Abi::ArmeabiV7a];

    /// The ABI's folder name under `lib/` in an APK.
    pub fn name(self) -> &'static str {
        match self {
            Abi::Arm64V8a => "arm64-v8a",
            Abi::ArmeabiV7a => "armeabi-v7a",
        }
    }

    pub fn from_name(name: &str) -> Option<Abi> {
        Abi::ALL.into_iter().find(|a| a.name() == name)
    }
}

impl fmt::Display for Abi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What [`build_apk`] makes and with what.
#[derive(Debug)]
pub struct ApkRequest {
    /// The project folder (for folder projects on Android: the run mirror).
    pub project: PathBuf,
    /// `player-template.apk`.
    pub template: PathBuf,
    /// APKs/zips holding `lib/<abi>/libmurka.so`, or folders holding `<abi>/libmurka.so`
    /// (cargo-ndk's output) or `lib/<abi>/libmurka.so`; searched in this order.
    pub libs: Vec<PathBuf>,
    /// At least one.
    pub abis: Vec<Abi>,
    /// Instead of `package` of `project.mproj` (`murka export --package`).
    pub package_override: Option<String>,
    pub key: KeySource,
    pub output: PathBuf,
}

/// Where the signing key comes from.
pub enum KeySource {
    /// A keystore file (PKCS#12 or JKS). Without an alias the file must hold one key; without
    /// a key password the store password opens the key.
    File {
        path: PathBuf,
        alias: Option<String>,
        store_password: Zeroizing<String>,
        key_password: Option<Zeroizing<String>>,
    },
}

impl fmt::Debug for KeySource {
    // Never prints the passwords.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeySource::File { path, alias, .. } => f
                .debug_struct("File")
                .field("path", path)
                .field("alias", alias)
                .finish_non_exhaustive(),
        }
    }
}

/// The result of a successful export.
#[derive(Clone, Debug, PartialEq)]
pub struct ApkReport {
    pub output: PathBuf,
    pub size: u64,
    pub package: String,
    pub name: String,
    pub version_name: String,
    pub version_code: i64,
    pub abis: Vec<Abi>,
    pub cert_sha256: [u8; 32],
    pub warnings: Vec<Warning>,
    /// Where each ABI's engine library came from (a mismatch of template and library builds
    /// shows up as "RegisterNatives failed" in the player, so the CLI prints them).
    pub lib_sources: Vec<(Abi, PathBuf)>,
}

/// What an export [`Warning`] is about: a stable name for callers that show their own text
/// (the editor words them for its screens; the CLI prints [`Warning::message`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarningKind {
    /// The package starts with `com.example` (Google Play refuses it).
    ExamplePackage,
    /// A part of the package is a reserved word of Java.
    JavaKeywordPackage,
    /// The package has capital letters.
    UppercasePackage,
    /// The project has no icon: the APK shows the placeholder.
    NoIcon,
    /// An app bundle without arm64-v8a (Google Play requires 64-bit code).
    No64Bit,
}

impl WarningKind {
    /// A stable camelCase name (the editor's JSON answers).
    pub fn name(self) -> &'static str {
        match self {
            WarningKind::ExamplePackage => "examplePackage",
            WarningKind::JavaKeywordPackage => "javaKeywordPackage",
            WarningKind::UppercasePackage => "uppercasePackage",
            WarningKind::NoIcon => "noIcon",
            WarningKind::No64Bit => "no64Bit",
        }
    }
}

/// A warning of an export that still worked: its kind and the CLI's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: WarningKind,
    pub message: String,
}

impl Warning {
    pub fn new(kind: WarningKind, message: impl Into<String>) -> Self {
        Warning {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// The kind of an [`ExportError`], for callers that react to some of them (the editor asks for
/// the key password on [`ErrorKind::KeyPasswordNeeded`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    BadProject,
    BadPackage,
    WrongPassword,
    KeyPasswordNeeded,
    AliasNotFound { aliases: Vec<String> },
    UnsupportedKey,
    BrokenTemplate,
    MissingAbi(Abi),
    TooBig,
    Io,
    Cancelled,
}

impl ErrorKind {
    /// A stable camelCase name (the editor's JSON answers).
    pub fn name(&self) -> &'static str {
        match self {
            ErrorKind::BadProject => "badProject",
            ErrorKind::BadPackage => "badPackage",
            ErrorKind::WrongPassword => "wrongPassword",
            ErrorKind::KeyPasswordNeeded => "keyPasswordNeeded",
            ErrorKind::AliasNotFound { .. } => "aliasNotFound",
            ErrorKind::UnsupportedKey => "unsupportedKey",
            ErrorKind::BrokenTemplate => "brokenTemplate",
            ErrorKind::MissingAbi(_) => "missingAbi",
            ErrorKind::TooBig => "tooBig",
            ErrorKind::Io => "io",
            ErrorKind::Cancelled => "cancelled",
        }
    }
}

/// An export error: what went wrong, then what to do (the project's error-hints rule: every
/// error shows the fix or the correct usage). Displayed as the message followed by one
/// indented line per hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportError {
    pub kind: ErrorKind,
    pub message: String,
    pub hints: Vec<String>,
}

impl ExportError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        ExportError {
            kind,
            message: message.into(),
            hints: Vec::new(),
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    /// From a multi-line text whose first line is the message and whose other lines are the
    /// hints (the texts of [`names::check_package`]).
    pub fn from_text(kind: ErrorKind, text: &str) -> Self {
        let mut lines = text.lines();
        let message = lines.next().unwrap_or_default().to_owned();
        ExportError {
            kind,
            message,
            hints: lines.map(|l| l.trim().to_owned()).collect(),
        }
    }

    pub(crate) fn io(what: &str, e: &std::io::Error) -> Self {
        ExportError::new(ErrorKind::Io, format!("{what}: {e}"))
            .hint("hint: check that the file exists, is readable and that the disk is not full")
    }

    pub(crate) fn cancelled() -> Self {
        ExportError::new(ErrorKind::Cancelled, "the export was cancelled")
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        for hint in &self.hints {
            write!(f, "\n  {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ExportError {}

/// What the export is doing now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    Starting = 0,
    /// Template, icon and game files.
    Packing = 1,
    /// The engine libraries.
    Engine = 2,
    Signing = 3,
    Done = 4,
}

/// Progress and cancellation of one export, shared with another thread (the editor polls it).
#[derive(Debug, Default)]
pub struct Progress {
    permille: AtomicU32,
    stage: AtomicU8,
    cancel: AtomicBool,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the export to stop; it deletes its half-written file and returns
    /// [`ErrorKind::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn stage(&self) -> Stage {
        match self.stage.load(Ordering::Relaxed) {
            1 => Stage::Packing,
            2 => Stage::Engine,
            3 => Stage::Signing,
            4 => Stage::Done,
            _ => Stage::Starting,
        }
    }

    /// 0..=1000 within the current stage.
    pub fn permille(&self) -> u32 {
        self.permille.load(Ordering::Relaxed)
    }

    pub(crate) fn set(&self, stage: Stage, done: u64, total: u64) {
        self.stage.store(stage as u8, Ordering::Relaxed);
        let permille = done
            .min(total)
            .saturating_mul(1000)
            .checked_div(total)
            .unwrap_or(0) as u32;
        self.permille.store(permille, Ordering::Relaxed);
    }

    pub(crate) fn check(&self) -> Result<(), ExportError> {
        if self.is_cancelled() {
            Err(ExportError::cancelled())
        } else {
            Ok(())
        }
    }
}

/// Lowercase hex, for fingerprints.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `AB:CD:...` uppercase, the way `keytool` and `apksigner` print fingerprints.
pub fn fingerprint(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_show_their_hints() {
        let e = ExportError::new(ErrorKind::Io, "it broke").hint("hint: fix it");
        assert_eq!(e.to_string(), "it broke\n  hint: fix it");
        let e = ExportError::from_text(ErrorKind::BadPackage, "bad\n  example: x\n  note: y");
        assert_eq!(e.hints, ["example: x", "note: y"]);
        assert_eq!(e.to_string(), "bad\n  example: x\n  note: y");
    }

    #[test]
    fn progress_counts_permille_and_cancels() {
        let p = Progress::new();
        assert_eq!(p.stage(), Stage::Starting);
        p.set(Stage::Signing, 1, 4);
        assert_eq!((p.stage(), p.permille()), (Stage::Signing, 250));
        p.set(Stage::Packing, 9, 0);
        assert_eq!(p.permille(), 0);
        assert!(p.check().is_ok());
        p.cancel();
        assert_eq!(p.check().unwrap_err().kind, ErrorKind::Cancelled);
    }

    #[test]
    fn abi_names() {
        assert_eq!(Abi::from_name("arm64-v8a"), Some(Abi::Arm64V8a));
        assert_eq!(Abi::from_name("armeabi-v7a"), Some(Abi::ArmeabiV7a));
        assert_eq!(Abi::from_name("x86"), None);
        assert_eq!(fingerprint(&[0xab, 1]), "AB:01");
        assert_eq!(hex(&[0xab, 1]), "ab01");
    }
}
