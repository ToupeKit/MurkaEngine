//! Checks of a built APK or of a player template (`murka apk-check`, `docs/export.md` §5.1,
//! §12): manifest values, ABIs, alignment of every entry, signatures.

use murka_i18n::t;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::apk::{MANIFEST_ENTRY, RESOURCES_ENTRY};
use crate::axml::{self, ManifestInfo, ManifestPatch};
use crate::icon::{BACKGROUND_ENTRY, FOREGROUND_ENTRY};
use crate::pack::{GAME_PREFIX, INDEX_ENTRY, INDEX_HEADER};
use crate::sign::verify::{Verified, verify_apk};
use crate::zip::{DEFAULT_ALIGNMENT, LIB_ALIGNMENT, STORED, ZipArchive};
use crate::{ErrorKind, ExportError};

/// The result of a check. `problems` empty = fine.
#[derive(Clone, Debug, Default)]
pub struct ApkCheck {
    pub manifest: ManifestInfo,
    pub abis: Vec<String>,
    pub entries: usize,
    pub game_files: usize,
    pub signature: Option<Verified>,
    pub problems: Vec<String>,
}

pub fn check_apk(path: &Path, template: bool) -> Result<ApkCheck, ExportError> {
    let file = File::open(path).map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| {
        ExportError::new(ErrorKind::Io, format!("{}: {e}", path.display()))
            .hint(t!(ExportCheckGiveApkHint))
    })?;
    let mut c = ApkCheck {
        entries: zip.entries().len(),
        ..ApkCheck::default()
    };
    let entries = zip.entries().to_vec();
    let has = |name: &str| entries.iter().any(|e| e.name == name);

    match zip.find(MANIFEST_ENTRY).cloned() {
        Some(e) => match zip.read(&e, 4 << 20) {
            Ok(bytes) => match axml::Axml::parse(&bytes) {
                Ok(x) => {
                    c.manifest = axml::read_info(&x);
                    if template {
                        // Patching must work, and leave nothing derived from the placeholder.
                        let dry_run = axml::patch_manifest(
                            &bytes,
                            &ManifestPatch {
                                package: "com.example.check".into(),
                                version_code: 1,
                                version_name: "1".into(),
                                label: "Check".into(),
                                orientation: axml::SENSOR_PORTRAIT,
                            },
                        );
                        if let Err(e) = dry_run {
                            c.problems.push(e.message);
                        }
                    }
                }
                Err(e) => c.problems.push(format!("AndroidManifest.xml: {e}")),
            },
            Err(e) => c.problems.push(format!("AndroidManifest.xml: {e}")),
        },
        None => c.problems.push("no AndroidManifest.xml".into()),
    }
    if c.manifest.debuggable {
        c.problems
            .push("the app is debuggable (android:debuggable)".into());
    }
    if c.manifest.test_only {
        c.problems
            .push("the app is test-only (android:testOnly)".into());
    }

    let mut abis: Vec<String> = Vec::new();
    for e in &entries {
        if e.is_dir() {
            continue;
        }
        if let Some(rest) = e.name.strip_prefix("lib/")
            && let Some((abi, _)) = rest.split_once('/')
            && !abis.iter().any(|a| a == abi)
        {
            abis.push(abi.to_owned());
        }
        if e.name.starts_with(GAME_PREFIX) {
            c.game_files += 1;
        }
        let is_lib = e.name.starts_with("lib/") && e.name.ends_with(".so");
        // A template is realigned by export; only exported APKs must be aligned.
        if e.method == STORED {
            if template {
                continue;
            }
            let offset = match zip.data_offset(e) {
                Ok(o) => o,
                Err(err) => {
                    c.problems.push(format!("{}: {err}", e.name));
                    continue;
                }
            };
            let align = if is_lib {
                LIB_ALIGNMENT
            } else {
                DEFAULT_ALIGNMENT
            } as u64;
            if offset % align != 0 {
                c.problems.push(format!(
                    "{} is not aligned to {align} bytes (data at offset {offset})",
                    e.name
                ));
            }
        } else if is_lib {
            c.problems.push(format!(
                "{} is compressed; native libraries must be stored",
                e.name
            ));
        } else if e.name == RESOURCES_ENTRY {
            c.problems
                .push("resources.arsc is compressed; Android 11+ refuses to install that".into());
        }
    }
    abis.sort();
    c.abis = abis;

    if template {
        for needed in [
            "classes.dex",
            RESOURCES_ENTRY,
            BACKGROUND_ENTRY,
            FOREGROUND_ENTRY,
        ] {
            if !has(needed) {
                c.problems.push(format!("the template has no {needed}"));
            }
        }
        if !c.abis.is_empty() {
            c.problems.push(format!(
                "the template has native libraries ({}); export adds them",
                c.abis.join(", ")
            ));
        }
        if c.game_files > 0 || has(INDEX_ENTRY) {
            c.problems
                .push("the template has a packed game (assets/game/); export adds it".into());
        }
        if entries.iter().any(|e| {
            e.name.starts_with("META-INF/")
                && [".SF", ".RSA", ".DSA", ".EC"]
                    .iter()
                    .any(|x| e.name.to_ascii_uppercase().ends_with(x))
        }) {
            c.problems.push(
                "the template is signed (META-INF signature files); it must be unsigned".into(),
            );
        }
        let file =
            File::open(path).map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
        if verify_apk(&mut BufReader::new(file)).is_ok() {
            c.problems
                .push("the template is signed (APK Signing Block); it must be unsigned".into());
        }
    } else {
        let file =
            File::open(path).map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
        match verify_apk(&mut BufReader::new(file)) {
            Ok(v) => {
                if !v.v2 || !v.v3 {
                    c.problems.push(format!(
                        "signed with {} only; MurkaEngine signs with v2 and v3",
                        if v.v2 { "v2" } else { "v3" }
                    ));
                }
                c.signature = Some(v);
            }
            Err(e) => c.problems.push(format!("signature: {e}")),
        }
        if let Some(e) = zip.find(INDEX_ENTRY).cloned() {
            match zip.read(&e, 64 << 20) {
                Ok(index) => {
                    let text = String::from_utf8_lossy(&index);
                    let mut lines = text.lines();
                    if !lines.next().is_some_and(crate::pack::is_index_header) {
                        c.problems.push(format!(
                            "{INDEX_ENTRY} does not start with '{INDEX_HEADER}'"
                        ));
                    }
                    for line in lines.filter(|l| !l.is_empty()) {
                        if !has(&format!("{GAME_PREFIX}{line}")) {
                            c.problems.push(format!(
                                "{INDEX_ENTRY} lists {line}, which is not in the APK"
                            ));
                        }
                    }
                }
                Err(e) => c.problems.push(format!("{INDEX_ENTRY}: {e}")),
            }
        }
    }
    Ok(c)
}
