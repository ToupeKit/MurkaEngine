//! Game export for the editor (`docs/export.md` §13.1): the request the editor sends, the
//! JSON answers it reads, and the keystore calls. Platform-independent (tested on the
//! desktop); `android::jni` only converts the arguments.
//!
//! The request is a flat data document (the engine's value syntax, written by the editor's
//! `DataSyntax.kt`):
//!
//! ```text
//! mexport 1
//!
//! project = "/data/.../projects/<id>"
//! template = "/data/.../cache/export/player-template.apk"
//! libs = ["/data/app/.../base.apk"]
//! abis = ["arm64-v8a", "armeabi-v7a"]
//! key = "/data/.../no_backup/keys/<id>.p12"
//! alias = "game"
//! outputDir = "/data/.../cache/export/<project id>"
//! defaultKey = false
//! format = "aab"        # optional: "apk" (the default) or "aab" (an app bundle, E9)
//! ```
//!
//! For `format = "aab"`, `template` is the AAB kit (`player-aab-kit.zip`) and the output is
//! `<name>-<version>[-debug].aab`.
//!
//! Package, name, version, orientation and icon come from the project's `project.mproj`
//! (the editor saves it first). Passwords never pass through the request.

use std::io::Write;
use std::path::{Path, PathBuf};

use murka_core::format::parse_flat;
use murka_core::json::{self, Object};
use murka_core::value::DataValue;
use murka_export::keys::{self, KeyFormat, KeyInfo};
use murka_export::names::{aab_file_name, apk_file_name};
use murka_export::{
    Abi, ApkReport, ApkRequest, ErrorKind, ExportError, KeySource, Progress, Stage, Zeroizing, hex,
};

/// The request's header word.
const HEADER: &str = "mexport";
/// The shortest keystore password (`keytool`'s rule).
pub const MIN_PASSWORD: usize = 6;

/// A parsed export request (everything but the passwords).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub project: PathBuf,
    pub template: PathBuf,
    pub libs: Vec<PathBuf>,
    pub abis: Vec<Abi>,
    pub key: PathBuf,
    pub alias: Option<String>,
    pub output_dir: PathBuf,
    /// Signed with the editor's default key: the file name gets `-debug`.
    pub default_key: bool,
    /// An app bundle (`format = "aab"`): `template` is then the AAB kit.
    pub aab: bool,
}

fn bad_request(message: impl Into<String>) -> ExportError {
    ExportError::new(ErrorKind::BadProject, message)
        .hint("hint: this is a bug in the editor; please report it")
}

impl Request {
    /// Reads the request text.
    pub fn parse(text: &str) -> Result<Request, ExportError> {
        let doc = parse_flat(murka_lang::SourceId(0), text, HEADER, 1).map_err(|d| {
            bad_request(format!(
                "unreadable export request: {}",
                d.first().map_or("", |d| d.message.as_str())
            ))
        })?;
        const KEYS: [&str; 9] = [
            "project",
            "template",
            "libs",
            "abis",
            "key",
            "alias",
            "outputDir",
            "defaultKey",
            "format",
        ];
        if let Some(e) = doc
            .entries
            .iter()
            .find(|e| !KEYS.contains(&e.name.as_str()))
        {
            return Err(bad_request(format!(
                "unknown key '{}' in the export request",
                e.name
            )));
        }
        let text_of = |key: &str| -> Result<Option<String>, ExportError> {
            match doc.get(key).map(|e| &e.value) {
                None | Some(DataValue::Nil) => Ok(None),
                Some(DataValue::Str(s)) => Ok(Some(s.clone())),
                Some(v) => Err(bad_request(format!(
                    "'{key}' of the export request must be a text, got {}",
                    v.type_name()
                ))),
            }
        };
        let needed = |key: &str| -> Result<String, ExportError> {
            text_of(key)?
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad_request(format!("the export request has no '{key}'")))
        };
        let texts = |key: &str| -> Result<Vec<String>, ExportError> {
            match doc.get(key).map(|e| &e.value) {
                None => Ok(Vec::new()),
                Some(DataValue::List(items)) => items
                    .iter()
                    .map(|v| {
                        v.as_str().map(str::to_owned).ok_or_else(|| {
                            bad_request(format!("'{key}' of the export request must hold texts"))
                        })
                    })
                    .collect(),
                Some(v) => Err(bad_request(format!(
                    "'{key}' of the export request must be a list, got {}",
                    v.type_name()
                ))),
            }
        };
        let mut abis = Vec::new();
        for name in texts("abis")? {
            let abi = Abi::from_name(&name).ok_or_else(|| {
                bad_request(format!(
                    "unknown ABI \"{name}\" (use arm64-v8a or armeabi-v7a)"
                ))
            })?;
            if !abis.contains(&abi) {
                abis.push(abi);
            }
        }
        if abis.is_empty() {
            return Err(bad_request("the export request has no ABI"));
        }
        let default_key = match doc.get("defaultKey").map(|e| &e.value) {
            None => false,
            Some(DataValue::Bool(b)) => *b,
            Some(v) => {
                return Err(bad_request(format!(
                    "'defaultKey' of the export request must be true or false, got {}",
                    v.type_name()
                )));
            }
        };
        let aab = match text_of("format")?.as_deref() {
            None | Some("apk") => false,
            Some("aab") => true,
            Some(other) => {
                return Err(bad_request(format!(
                    "unknown export format \"{other}\" (use \"apk\" or \"aab\")"
                )));
            }
        };
        Ok(Request {
            project: needed("project")?.into(),
            template: needed("template")?.into(),
            libs: texts("libs")?.into_iter().map(PathBuf::from).collect(),
            abis,
            key: needed("key")?.into(),
            alias: text_of("alias")?.filter(|a| !a.is_empty()),
            output_dir: needed("outputDir")?.into(),
            default_key,
            aab,
        })
    }
}

/// `{ok:false, kind, message, hints}` (+ `aliases` for [`ErrorKind::AliasNotFound`], `abi`
/// for [`ErrorKind::MissingAbi`]).
pub fn error_json(e: &ExportError) -> String {
    let mut o = Object::new()
        .bool("ok", false)
        .str("kind", e.kind.name())
        .str("message", &e.message)
        .raw("hints", json::string_array(&e.hints));
    match &e.kind {
        ErrorKind::AliasNotFound { aliases } => o = o.raw("aliases", json::string_array(aliases)),
        ErrorKind::MissingAbi(abi) => o = o.str("abi", abi.name()),
        _ => {}
    }
    o.build()
}

/// The report as JSON. `warnings` holds the CLI's texts and `warningKinds` their stable names
/// in the same order (the editor shows its own wording for the kinds it knows).
fn report_json(r: &ApkReport, aab: bool) -> String {
    let abis: Vec<&str> = r.abis.iter().map(|a| a.name()).collect();
    let warnings: Vec<&str> = r.warnings.iter().map(|w| w.message.as_str()).collect();
    let warning_kinds: Vec<&str> = r.warnings.iter().map(|w| w.kind.name()).collect();
    Object::new()
        .bool("ok", true)
        .str("output", &r.output.to_string_lossy())
        .str("format", if aab { "aab" } else { "apk" })
        .int("size", i64::try_from(r.size).unwrap_or(i64::MAX))
        .str("package", &r.package)
        .str("name", &r.name)
        .str("versionName", &r.version_name)
        .int("versionCode", r.version_code)
        .raw("abis", json::string_array(&abis))
        .str("certSha256", &hex(&r.cert_sha256))
        .raw("warnings", json::string_array(&warnings))
        .raw("warningKinds", json::string_array(&warning_kinds))
        .build()
}

/// The file name of the export: `<name>-<version>[-debug].apk` (or `.aab`) from
/// `project.mproj`.
fn output_path(req: &Request) -> Result<PathBuf, ExportError> {
    let manifest = murka_export::apk::read_manifest(&req.project)?;
    let name = if req.aab {
        aab_file_name(&manifest.name, &manifest.version, req.default_key)
    } else {
        apk_file_name(&manifest.name, &manifest.version, req.default_key)
    };
    Ok(req.output_dir.join(name))
}

/// `exportRun`: builds the APK or app bundle; the report or the error as JSON. Blocks; [`Progress`] is
/// shared with the thread that polls it.
pub fn run_export_json(
    progress: &Progress,
    request: &str,
    store_password: Zeroizing<String>,
    key_password: Option<Zeroizing<String>>,
) -> String {
    let mut aab = false;
    let result = Request::parse(request).and_then(|req| {
        aab = req.aab;
        let output = output_path(&req)?;
        std::fs::create_dir_all(&req.output_dir).map_err(|e| {
            ExportError::new(ErrorKind::Io, format!("{}: {e}", req.output_dir.display()))
        })?;
        let apk = ApkRequest {
            project: req.project,
            template: req.template,
            libs: req.libs,
            abis: req.abis,
            package_override: None,
            key: KeySource::File {
                path: req.key,
                alias: req.alias,
                store_password,
                key_password,
            },
            output,
        };
        if req.aab {
            murka_export::build_aab(&apk, progress)
        } else {
            murka_export::build_apk(&apk, progress)
        }
    });
    match result {
        Ok(report) => report_json(&report, aab),
        Err(e) => error_json(&e),
    }
}

/// `exportProgress`: `stage * 10000 + permille` (stages of [`Stage`]).
pub fn progress_code(progress: &Progress) -> i32 {
    let stage = match progress.stage() {
        Stage::Starting => 0,
        Stage::Packing => 1,
        Stage::Engine => 2,
        Stage::Signing => 3,
        Stage::Done => 4,
    };
    stage * 10_000 + i32::try_from(progress.permille().min(1000)).unwrap_or(0)
}

fn key_json(k: &KeyInfo) -> String {
    Object::new()
        .str("alias", &k.alias)
        .str("algorithm", &k.algorithm)
        .int("bits", i64::from(k.bits))
        .str("subject", &k.subject)
        .str("notAfter", &k.not_after)
        .str("certSha256", &hex(&k.cert_sha256))
        .build()
}

fn keys_json(format: KeyFormat, keys: &[KeyInfo]) -> String {
    let items: Vec<String> = keys.iter().map(key_json).collect();
    Object::new()
        .bool("ok", true)
        .str(
            "format",
            match format {
                KeyFormat::Pkcs12 => "pkcs12",
                KeyFormat::Jks => "jks",
            },
        )
        .raw("keys", json::array(&items))
        .build()
}

fn read_key_file(path: &Path) -> Result<Vec<u8>, ExportError> {
    std::fs::read(path).map_err(|e| {
        ExportError::new(ErrorKind::Io, format!("the key file cannot be read: {e}"))
            .hint("hint: import the key file again")
    })
}

/// `keystoreInspect`: the keys of a key file as `{ok:true, format, keys:[...]}`.
pub fn keystore_inspect_json(path: &Path, password: &str) -> String {
    let result = read_key_file(path).and_then(|bytes| {
        let format = keys::detect(&bytes)?;
        Ok((format, keys::inspect(&bytes, password)?))
    });
    match result {
        Ok((format, keys)) => keys_json(format, &keys),
        Err(e) => error_json(&e),
    }
}

/// Checks a password for a new key (`keytool`'s rule: at least 6 characters).
pub fn check_new_password(password: &str) -> Result<(), ExportError> {
    if password.chars().count() < MIN_PASSWORD {
        Err(ExportError::new(
            ErrorKind::WrongPassword,
            format!(
                "the password is too short: a key password needs at least {MIN_PASSWORD} characters"
            ),
        )
        .hint("hint: use a longer password and keep it safe; without it the key cannot be used"))
    } else {
        Ok(())
    }
}

/// `keystoreCreate`: makes an RSA 2048 key with a self-signed certificate `CN=<name>` and
/// writes it as PKCS#12 to `path` (never over an existing file). Answers like
/// [`keystore_inspect_json`].
pub fn keystore_create_json(
    path: &Path,
    password: &str,
    alias: &str,
    name: &str,
    days: i32,
) -> String {
    let result = (|| {
        // The editor passes a Java int: no negative or year-10000 validity.
        keys::check_validity_days(i64::from(days))?;
        let days = u32::try_from(days).unwrap_or_default();
        check_new_password(password)?;
        if path.exists() {
            return Err(ExportError::new(
                ErrorKind::Io,
                format!(
                    "{} exists already; a key file is never replaced",
                    path.display()
                ),
            )
            .hint("hint: this is a bug in the editor; please report it"));
        }
        let bytes = keys::create_pkcs12(name, alias, password, days)?;
        // Staged next to the key as `<file name>.part`: never another file's staging name
        // (`k.p12` and `k.jks` differ) and never over an existing file.
        let mut part_name = path.file_name().unwrap_or_default().to_os_string();
        part_name.push(".part");
        let part = path.with_file_name(part_name);
        let mut created = false;
        let mut write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&part)?;
            created = true;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&part, path)
        };
        let written = write();
        written.map_err(|e| {
            let error = ExportError::new(ErrorKind::Io, format!("cannot save the new key: {e}"));
            if created {
                let _ = std::fs::remove_file(&part);
            }
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                error.hint(format!(
                    "hint: {} is in the way (left from an earlier try?); remove it and try again",
                    part.display()
                ))
            } else {
                error.hint("hint: free some space on the phone and try again")
            }
        })?;
        keys::inspect(&bytes, password)
    })();
    match result {
        Ok(keys) => keys_json(KeyFormat::Pkcs12, &keys),
        Err(e) => error_json(&e),
    }
}

/// A password from UTF-16 units (a Java `char[]`), without leaving copies behind: the string
/// is allocated once at its final size and wiped when dropped.
pub fn password_from_utf16(units: &[u16]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(units.len() * 3));
    for c in char::decode_utf16(units.iter().copied()) {
        out.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_text() -> String {
        "mexport 1\n\nproject = \"/p\"\ntemplate = \"/t.apk\"\nlibs = [\"/a.apk\", \"/b\"]\n\
         abis = [\"arm64-v8a\", \"armeabi-v7a\", \"arm64-v8a\"]\nkey = \"/k.p12\"\nalias = \"game\"\n\
         outputDir = \"/out\"\ndefaultKey = true\n"
            .to_owned()
    }

    #[test]
    fn parses_a_request() {
        let r = Request::parse(&request_text()).unwrap();
        assert_eq!(r.project, PathBuf::from("/p"));
        assert_eq!(r.libs, [PathBuf::from("/a.apk"), PathBuf::from("/b")]);
        assert_eq!(r.abis, [Abi::Arm64V8a, Abi::ArmeabiV7a]);
        assert_eq!(r.alias.as_deref(), Some("game"));
        assert!(r.default_key);
        assert!(!r.aab);
        let r = Request::parse(&format!("{}format = \"aab\"\n", request_text())).unwrap();
        assert!(r.aab);
        let r = Request::parse(&format!("{}format = \"apk\"\n", request_text())).unwrap();
        assert!(!r.aab);
    }

    #[test]
    fn refuses_bad_requests() {
        let cases = [
            ("", "unreadable"),
            ("mexport 1\nproject = \"/p\"\n", "no ABI"),
            (&request_text().replace("arm64-v8a", "x86"), "unknown ABI"),
            (
                &format!("{}color = 1\n", request_text()),
                "unknown key 'color'",
            ),
            (
                &request_text().replace("key = \"/k.p12\"\n", ""),
                "no 'key'",
            ),
            (
                &request_text().replace("defaultKey = true", "defaultKey = 1"),
                "true or false",
            ),
            (
                &format!("{}format = \"zip\"\n", request_text()),
                "unknown export format",
            ),
        ];
        for (text, expected) in cases {
            let e = Request::parse(text).unwrap_err();
            assert!(e.message.contains(expected), "{text:?}: {}", e.message);
        }
    }

    #[test]
    fn errors_are_json() {
        let e = ExportError::new(
            ErrorKind::AliasNotFound {
                aliases: vec!["a".into(), "b".into()],
            },
            "no \"x\"",
        )
        .hint("hint: keys in this file: a, b");
        assert_eq!(
            error_json(&e),
            r#"{"ok":false,"kind":"aliasNotFound","message":"no \"x\"","hints":["hint: keys in this file: a, b"],"aliases":["a","b"]}"#
        );
        let e = ExportError::new(ErrorKind::MissingAbi(Abi::ArmeabiV7a), "m");
        assert!(error_json(&e).ends_with(r#""abi":"armeabi-v7a"}"#));
    }

    #[test]
    fn progress_codes() {
        let p = Progress::new();
        assert_eq!(progress_code(&p), 0);
    }

    #[test]
    fn passwords_from_java_chars() {
        let units: Vec<u16> = "пароль🐱".encode_utf16().collect();
        assert_eq!(password_from_utf16(&units).as_str(), "пароль🐱");
        assert_eq!(password_from_utf16(&[0xD800]).as_str(), "\u{FFFD}");
        assert!(check_new_password("12345").is_err());
        assert!(check_new_password("123456").is_ok());
    }

    #[test]
    fn creates_and_inspects_a_key() {
        let dir = std::env::temp_dir().join(format!("murka_android_keys_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("k.p12");
        let answer = keystore_create_json(&path, "secret1", "game", "Cat Studio", 30);
        assert!(answer.starts_with(r#"{"ok":true,"format":"pkcs12","keys":[{"alias":"game","algorithm":"RSA","bits":2048"#), "{answer}");
        assert!(answer.contains("CN=Cat Studio"), "{answer}");
        // Never over an existing key file.
        let again = keystore_create_json(&path, "secret1", "game", "Cat Studio", 30);
        assert!(again.contains("never replaced"), "{again}");
        let inspected = keystore_inspect_json(&path, "secret1");
        assert_eq!(inspected, answer);
        let wrong = keystore_inspect_json(&path, "secret2");
        assert!(wrong.contains(r#""kind":"wrongPassword""#), "{wrong}");
        let short = keystore_create_json(&dir.join("s.p12"), "12345", "game", "x", 30);
        assert!(short.contains("too short"), "{short}");
        assert!(!dir.join("s.p12").exists());
        let missing = keystore_inspect_json(&dir.join("none.p12"), "secret1");
        assert!(missing.contains(r#""kind":"io""#), "{missing}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn exports_with_a_request() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = std::env::temp_dir().join(format!("murka_android_export_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("libs/arm64-v8a")).unwrap();
        let mut lib = b"\x7fELF".to_vec();
        lib.extend((0..5000).map(|i| (i % 251) as u8));
        std::fs::write(dir.join("libs/arm64-v8a/libmurka.so"), lib).unwrap();
        let key = dir.join("keys/k.p12");
        assert!(keystore_create_json(&key, "secret1", "game", "Test", 30).contains("\"ok\":true"));
        let quote = |p: &Path| murka_core::format::syntax::quote(&p.to_string_lossy());
        let request = format!(
            "mexport 1\n\nproject = {}\ntemplate = {}\nlibs = [{}]\nabis = [\"arm64-v8a\"]\n\
             key = {}\noutputDir = {}\ndefaultKey = true\n",
            quote(&root.join("../../tests/projects/two-buttons")),
            quote(&root.join("../murka-export/tests/fixtures/template.zip")),
            quote(&dir.join("libs")),
            quote(&key),
            quote(&dir.join("out")),
        );
        let p = Progress::new();
        let answer = run_export_json(&p, &request, Zeroizing::new("secret1".into()), None);
        assert!(answer.starts_with("{\"ok\":true,\"output\":"), "{answer}");
        assert!(answer.contains("-debug.apk"), "{answer}");
        assert!(answer.contains("\"abis\":[\"arm64-v8a\"]"), "{answer}");
        // com.example and no icon: the CLI's texts, then their kinds in the same order.
        assert!(
            answer.contains(
                "\"warnings\":[\"package name \\\"com.example.twobuttons\\\" is fine for testing"
            ),
            "{answer}"
        );
        assert!(
            answer.ends_with("\"warningKinds\":[\"examplePackage\",\"noIcon\"]}"),
            "{answer}"
        );
        assert_eq!(progress_code(&p) / 10_000, 4);
        let wrong = run_export_json(&p, &request, Zeroizing::new("nope123".into()), None);
        assert!(wrong.contains("\"kind\":\"wrongPassword\""), "{wrong}");
        let cancelled = Progress::new();
        cancelled.cancel();
        let answer = run_export_json(&cancelled, &request, Zeroizing::new("secret1".into()), None);
        assert!(answer.contains("\"kind\":\"cancelled\""), "{answer}");

        // The same project as an app bundle from the fixture kit.
        let aab_request = request.replace("template.zip", "aab-kit.zip").replace(
            "defaultKey = true\n",
            "defaultKey = true\nformat = \"aab\"\n",
        );
        let answer = run_export_json(&p, &aab_request, Zeroizing::new("secret1".into()), None);
        assert!(answer.contains("\"format\":\"aab\""), "{answer}");
        assert!(answer.contains("-debug.aab\""), "{answer}");
        let output = dir.join("out/Two_Buttons-1.0.0-debug.aab");
        let check = murka_export::aab::check_aab(&output, false).unwrap();
        assert!(check.problems.is_empty(), "{:?}", check.problems);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
