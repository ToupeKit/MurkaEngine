//! Android App Bundle export (`docs/export.md` §16, phase E9): [`build_aab`] makes a signed
//! `.aab` for Google Play from the prebuilt **AAB kit** (the player template's base module
//! in protobuf format, made by Gradle's `:player:aabKit`), the engine libraries and the game.
//!
//! - The kit's protobuf manifest is patched ([`proto_xml`]); `resources.pb`, `res/`, the dex,
//!   the engine assets and `BundleConfig.pb` are copied raw, the icon layers replaced.
//! - `base/assets.pb` (every asset folder, untargeted) and `base/native.pb` (one folder per
//!   ABI) are written anew, the way the Android Gradle plugin writes them.
//! - The bundle is signed with a JAR (v1) signature ([`jar_sign`]); the signature files come
//!   first in the ZIP, so the entries are digested in a first pass and written in a second
//!   one (a file that changes in between stops the export).
//!
//! [`check_aab`] is `murka aab-check`: required entries, manifest values, ABIs, the game
//! index, and the signature.

pub mod jar_sign;
pub mod proto_xml;

use murka_i18n::t;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read};

use sha2::{Digest, Sha256};
use std::path::Path;

use crate::apk::{self, LibSource, Prepared};
use crate::axml::ManifestInfo;
use crate::icon::{self, IconLayers};
use crate::keys;
use crate::pack::{self, GameFile};
use crate::zip::{STORED, ZipArchive, ZipEntry, ZipError, ZipWriter};
use crate::{
    Abi, ApkReport, ApkRequest, ErrorKind, ExportError, Progress, Stage, Warning, WarningKind,
};
use jar_sign::{JarSignature, Sha256Reader};

/// The module every entry of a single-module bundle lives in.
pub const BASE: &str = "base/";
pub const MANIFEST_ENTRY: &str = "base/manifest/AndroidManifest.xml";
pub const RESOURCES_ENTRY: &str = "base/resources.pb";
pub const DEX_ENTRY: &str = "base/dex/classes.dex";
pub const BUNDLE_CONFIG_ENTRY: &str = "BundleConfig.pb";
pub const ASSETS_CONFIG_ENTRY: &str = "base/assets.pb";
pub const NATIVE_CONFIG_ENTRY: &str = "base/native.pb";
pub const BACKGROUND_ENTRY: &str = "base/res/mipmap-xxxhdpi-v4/ic_launcher_background.png";
pub const FOREGROUND_ENTRY: &str = "base/res/mipmap-xxxhdpi-v4/ic_launcher_foreground.png";
pub const GAME_PREFIX: &str = "base/assets/game/";
pub const INDEX_ENTRY: &str = "base/assets/game.index";
const LIB_NAME: &str = "libmurka.so";
const MANIFEST_LIMIT: u64 = 4 << 20;
/// Kit entries are read whole to digest them (the largest is the 0.4 MB font).
const KIT_ENTRY_LIMIT: u64 = 64 << 20;
/// No alignment padding: bundletool aligns the APKs it makes from the bundle.
const NO_ALIGNMENT: u16 = 1;

/// The ABI alias numbers of bundletool's `targeting.proto` (`Abi.AbiAlias`).
fn abi_alias(abi: Abi) -> u64 {
    match abi {
        Abi::ArmeabiV7a => 2,
        Abi::Arm64V8a => 3,
    }
}

fn kit_error(path: &Path, e: impl std::fmt::Display) -> ExportError {
    ExportError::new(
        ErrorKind::BrokenTemplate,
        t!(
            ExportAabKitUnusable,
            path = path.display().to_string(),
            reason = e.to_string()
        ),
    )
    .hint(t!(ExportAabKitHint))
}

/// Is a kit entry replaced or dropped by export?
fn replaced(name: &str, icon: bool) -> bool {
    name == MANIFEST_ENTRY
        || name == ASSETS_CONFIG_ENTRY
        || name == NATIVE_CONFIG_ENTRY
        || name == INDEX_ENTRY
        || name.starts_with(GAME_PREFIX)
        || name.starts_with("base/lib/")
        || (icon && (name == BACKGROUND_ENTRY || name == FOREGROUND_ENTRY))
        || jar_sign::is_signature_file(name)
}

/// Paths bundletool cannot take: `#` in a folder name means targeting (`textures#tcf_astc`),
/// and line breaks would break the JAR manifest.
fn check_game_path(path: &str) -> Result<(), ExportError> {
    if path.contains(['\r', '\n', '\0']) {
        return Err(ExportError::new(
            ErrorKind::BadProject,
            t!(ExportAabNameLineBreak, name = format!("{path:?}")),
        )
        .hint(t!(ExportAabNameLineBreakHint)));
    }
    if let Some((dirs, _)) = path.rsplit_once('/')
        && let Some(dir) = dirs.split('/').find(|d| d.contains('#'))
    {
        return Err(ExportError::new(
            ErrorKind::BadProject,
            t!(ExportAabFolderHash, dir = dir, path = path),
        )
        .hint(t!(ExportAabFolderHashHint)));
    }
    Ok(())
}

// ---- small protobuf files -------------------------------------------------------------------

fn len_field(out: &mut Vec<u8>, number: u32, bytes: &[u8]) {
    let mut m = proto_xml::Message::default();
    m.set(number, proto_xml::Wire::Bytes(bytes.to_vec()));
    out.extend_from_slice(&m.to_bytes());
}

/// `base/assets.pb`: `Assets { repeated TargetedAssetsDirectory directory = 1 }`, every folder
/// that holds a file, untargeted (an empty `targeting` message, as the Android Gradle plugin
/// writes it).
pub fn assets_config(dirs: &BTreeSet<String>) -> Vec<u8> {
    let mut out = Vec::new();
    for dir in dirs {
        let mut d = Vec::new();
        len_field(&mut d, 1, dir.as_bytes());
        len_field(&mut d, 2, &[]);
        len_field(&mut out, 1, &d);
    }
    out
}

/// `base/native.pb`: `NativeLibraries { repeated TargetedNativeDirectory directory = 1 }` with
/// `lib/<abi>` targeted to its ABI.
pub fn native_config(abis: &[Abi]) -> Vec<u8> {
    let mut out = Vec::new();
    for &abi in abis {
        let mut alias = proto_xml::Message::default();
        alias.set(1, proto_xml::Wire::Varint(abi_alias(abi)));
        let mut targeting = Vec::new();
        len_field(&mut targeting, 1, &alias.to_bytes());
        let mut d = Vec::new();
        len_field(&mut d, 1, format!("lib/{}", abi.name()).as_bytes());
        len_field(&mut d, 2, &targeting);
        len_field(&mut out, 1, &d);
    }
    out
}

/// The folder of a module path (`assets/game/a.png` → `assets/game`).
fn folder(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(d, _)| d)
}

// ---- building -------------------------------------------------------------------------------

/// One entry of the bundle, in writing order.
enum Item {
    /// Copied raw from the kit.
    Kit(ZipEntry),
    /// Made in memory (manifest, icons, configs, index).
    Bytes {
        name: String,
        data: Vec<u8>,
        deflate: bool,
    },
    Lib(Abi, LibSource),
    Game(GameFile),
}

impl Item {
    fn name(&self) -> String {
        match self {
            Item::Kit(e) => e.name.clone(),
            Item::Bytes { name, .. } => name.clone(),
            Item::Lib(abi, _) => format!("base/lib/{}/{LIB_NAME}", abi.name()),
            Item::Game(f) => format!("{GAME_PREFIX}{}", f.path),
        }
    }

    fn size(&self) -> u64 {
        match self {
            Item::Kit(e) => e.size as u64,
            Item::Bytes { data, .. } => data.len() as u64,
            Item::Lib(_, l) => l.size(),
            Item::Game(f) => f.size,
        }
    }
}

fn changed(name: &str) -> ExportError {
    ExportError::new(ErrorKind::BadProject, t!(ExportAabChanged, name = name))
        .hint(t!(ExportAabChangedHint))
}

/// Builds a signed `.aab` of `req.project`, with **`req.template` the AAB kit**
/// (`player-aab-kit.zip`). Everything else is as for [`crate::build_apk`]; on failure or
/// cancellation the half-written `<output>.part` is deleted.
pub fn build_aab(req: &ApkRequest, progress: &Progress) -> Result<ApkReport, ExportError> {
    let part = apk::part_path(&req.output);
    let result = build(req, progress, &part);
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn build(req: &ApkRequest, progress: &Progress, part: &Path) -> Result<ApkReport, ExportError> {
    let prepared: Prepared = apk::prepare(req)?;
    let mut warnings = prepared.warnings.clone();
    let manifest = &prepared.manifest;
    let kit_path = &req.template;

    // Kit.
    let kit_file = File::open(kit_path).map_err(|e| kit_error(kit_path, e))?;
    let mut kit = ZipArchive::new(BufReader::new(kit_file)).map_err(|e| kit_error(kit_path, e))?;
    for needed in [
        MANIFEST_ENTRY,
        RESOURCES_ENTRY,
        DEX_ENTRY,
        BUNDLE_CONFIG_ENTRY,
    ] {
        if kit.find(needed).is_none() {
            return Err(kit_error(kit_path, format!("it has no {needed}")));
        }
    }
    let manifest_entry = kit
        .find(MANIFEST_ENTRY)
        .cloned()
        .ok_or_else(|| kit_error(kit_path, "it has no manifest"))?;
    let proto_manifest = kit
        .read(&manifest_entry, MANIFEST_LIMIT)
        .map_err(|e| kit_error(kit_path, e))?;
    let patched = proto_xml::patch_manifest(&proto_manifest, &prepared.patch())?;

    // Icon.
    let icon: Option<IconLayers> = match (apk::read_icon(&req.project, manifest)?, &manifest.icon) {
        (Some(bytes), Some(path)) => {
            for entry in [BACKGROUND_ENTRY, FOREGROUND_ENTRY] {
                if kit.find(entry).is_none() {
                    return Err(kit_error(kit_path, format!("it has no icon layer {entry}")));
                }
            }
            Some(icon::make_icon(&bytes, path.as_str())?)
        }
        _ => None,
    };

    // Game files and engine libraries.
    let (files, libs) = apk::game_and_libs(req, &prepared)?;
    for f in &files {
        check_game_path(&f.path)?;
    }

    // What goes in, in writing order.
    let kit_entries: Vec<ZipEntry> = kit
        .entries()
        .iter()
        .filter(|e| !e.is_dir() && !replaced(&e.name, icon.is_some()))
        .cloned()
        .collect();
    let mut asset_dirs = BTreeSet::new();
    for e in &kit_entries {
        if let Some(path) = e.name.strip_prefix(BASE)
            && path.starts_with("assets/")
            && let Some(dir) = folder(path)
        {
            asset_dirs.insert(dir.to_owned());
        }
    }
    asset_dirs.insert("assets".to_owned()); // game.index
    for f in &files {
        let path = format!("assets/game/{}", f.path);
        if let Some(dir) = folder(&path) {
            asset_dirs.insert(dir.to_owned());
        }
    }

    let mut items = vec![Item::Bytes {
        name: MANIFEST_ENTRY.into(),
        data: patched,
        deflate: true,
    }];
    items.extend(kit_entries.into_iter().map(Item::Kit));
    if let Some(icon) = icon {
        items.push(Item::Bytes {
            name: BACKGROUND_ENTRY.into(),
            data: icon.background,
            deflate: false,
        });
        items.push(Item::Bytes {
            name: FOREGROUND_ENTRY.into(),
            data: icon.foreground,
            deflate: false,
        });
    }
    items.push(Item::Bytes {
        name: ASSETS_CONFIG_ENTRY.into(),
        data: assets_config(&asset_dirs),
        deflate: true,
    });
    items.push(Item::Bytes {
        name: NATIVE_CONFIG_ENTRY.into(),
        data: native_config(&prepared.abis),
        deflate: true,
    });
    items.extend(libs.into_iter().map(|(abi, lib)| Item::Lib(abi, lib)));
    items.push(Item::Bytes {
        name: INDEX_ENTRY.into(),
        data: pack::index_text(&files).into_bytes(),
        deflate: true,
    });
    items.extend(files.iter().cloned().map(Item::Game));

    // Pass 1: digests. Pass 2 reads everything again, so the total counts it twice.
    let total = items.iter().map(Item::size).sum::<u64>() * 2;
    let mut done = 0u64;
    progress.set(Stage::Packing, 0, total);
    let mut digests: Vec<(String, [u8; 32])> = Vec::with_capacity(items.len());
    for item in &items {
        progress.check()?;
        let digest = match item {
            Item::Kit(e) => {
                let data = kit
                    .read(e, KIT_ENTRY_LIMIT)
                    .map_err(|err| kit_error(kit_path, err))?;
                keys::sha256(&data)
            }
            Item::Bytes { data, .. } => keys::sha256(data),
            Item::Lib(_, lib) => {
                lib.with_reader(|r| stream_digest(r, &t!(ExportWhatReadingEngineLib)))?
            }
            Item::Game(f) => {
                let path = req.project.join(&f.path);
                let file = File::open(&path)
                    .map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
                stream_digest(
                    &mut BufReader::new(file),
                    &t!(ExportWhatReading, what = f.path),
                )?
            }
        };
        digests.push((item.name(), digest));
        done += item.size();
        progress.set(Stage::Packing, done, total);
    }

    // The signature (needs nothing but the digests).
    let JarSignature {
        manifest: jar_manifest,
        sf,
        block,
    } = jar_sign::sign(&digests, prepared.signer.as_ref())?;

    // Pass 2: write.
    let out = apk::create_part(part)?;
    let mut zip = ZipWriter::new(BufWriter::new(out));
    let werr = |e: ZipError| apk::zip_write_error(e, files.len());
    zip.add_bytes(jar_sign::MANIFEST_NAME, true, NO_ALIGNMENT, &jar_manifest)
        .map_err(werr)?;
    zip.add_bytes(jar_sign::SF_NAME, true, NO_ALIGNMENT, &sf)
        .map_err(werr)?;
    zip.add_bytes(jar_sign::BLOCK_NAME, true, NO_ALIGNMENT, &block)
        .map_err(werr)?;
    let mut lib_sources = Vec::new();
    for (item, (name, digest)) in items.iter().zip(&digests) {
        progress.check()?;
        match item {
            Item::Kit(e) => {
                let mut raw = kit.raw_reader(e).map_err(|err| kit_error(kit_path, err))?;
                zip.add_raw(
                    &e.name,
                    e.method,
                    e.flags,
                    e.crc32,
                    e.compressed_size,
                    e.size,
                    NO_ALIGNMENT,
                    &mut raw,
                )
                .map_err(werr)?;
            }
            Item::Bytes {
                name,
                data,
                deflate,
            } => zip
                .add_bytes(name, *deflate, NO_ALIGNMENT, data)
                .map_err(werr)?,
            Item::Lib(abi, lib) => {
                progress.set(Stage::Engine, done, total);
                // Deflated: the bundle is an upload, bundletool stores the libraries again in
                // the APKs it makes (BundleConfig: uncompress_native_libraries).
                let written = lib.with_reader(|r| {
                    let mut hashing = Sha256Reader::new(r);
                    zip.add_file(name, true, NO_ALIGNMENT, &mut hashing)
                        .map_err(werr)?;
                    Ok(hashing.finish())
                })?;
                if written != *digest {
                    return Err(changed(&lib.origin().display().to_string()));
                }
                lib_sources.push((*abi, lib.origin().to_path_buf()));
            }
            Item::Game(f) => {
                let path = req.project.join(&f.path);
                let file = File::open(&path)
                    .map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
                let mut hashing = Sha256Reader::new(BufReader::new(file));
                zip.add_file(
                    name,
                    pack::should_deflate(&f.path),
                    NO_ALIGNMENT,
                    &mut hashing,
                )
                .map_err(werr)?;
                if hashing.finish() != *digest {
                    return Err(changed(&f.path));
                }
            }
        }
        done += item.size();
        progress.set(
            if matches!(item, Item::Lib(..)) {
                Stage::Engine
            } else {
                Stage::Packing
            },
            done,
            total,
        );
    }
    progress.check()?;
    let written = zip.finish().map_err(werr)?;
    let mut out = written
        .write_unsigned()
        .map_err(|e| ExportError::io(&t!(ExportWhatWritingBundle), &e))?;
    out.get_mut()
        .sync_all()
        .map_err(|e| ExportError::io(&t!(ExportWhatWritingBundle), &e))?;
    let size = out
        .get_ref()
        .metadata()
        .map(|m| m.len())
        .map_err(|e| ExportError::io(&t!(ExportWhatWritingBundle), &e))?;
    drop(out);
    progress.check()?;
    std::fs::rename(part, &req.output)
        .map_err(|e| ExportError::io(&req.output.display().to_string(), &e))?;
    progress.set(Stage::Done, 1, 1);

    if manifest.icon.is_none() {
        warnings.push(apk::no_icon_warning());
    }
    if !prepared.abis.contains(&Abi::Arm64V8a) {
        warnings.push(Warning::new(WarningKind::No64Bit, t!(ExportAabWarnNo64bit)));
    }
    Ok(ApkReport {
        output: req.output.clone(),
        size,
        package: prepared.package.clone(),
        name: manifest.name.clone(),
        version_name: manifest.version.clone(),
        version_code: manifest.version_code,
        abis: prepared.abis.clone(),
        cert_sha256: keys::sha256(prepared.signer.certificate_der()),
        warnings,
        lib_sources,
    })
}

/// SHA-256 of a stream.
/// `what`: the whole phrase for the error ("reading the engine library", "reading <path>").
fn stream_digest(r: &mut dyn Read, what: &str) -> Result<[u8; 32], ExportError> {
    let mut hashing = Sha256Reader::new(r);
    std::io::copy(&mut hashing, &mut std::io::sink()).map_err(|e| ExportError::io(what, &e))?;
    Ok(hashing.finish())
}

// ---- checking -------------------------------------------------------------------------------

/// The result of [`check_aab`]. `problems` empty = fine.
#[derive(Clone, Debug, Default)]
pub struct AabCheck {
    pub manifest: ManifestInfo,
    pub abis: Vec<String>,
    pub entries: usize,
    pub game_files: usize,
    pub signature: Option<jar_sign::JarVerified>,
    pub problems: Vec<String>,
}

/// SHA-256 and CRC check of an entry's uncompressed bytes, streamed.
fn entry_digest<R: Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    e: &ZipEntry,
) -> Result<[u8; 32], String> {
    let raw = zip.raw_reader(e).map_err(|err| err.to_string())?;
    // One byte more than the listed size is enough to see a mismatch; a deflate bomb in a
    // bundle from someone else must not make the check inflate gigabytes.
    let limit = u64::from(e.size) + 1;
    let mut reader: Box<dyn Read + '_> = if e.method == STORED {
        Box::new(raw.take(limit))
    } else {
        Box::new(flate2::read::DeflateDecoder::new(raw).take(limit))
    };
    let mut crc = crc32fast::Hasher::new();
    let mut sha = Sha256::new();
    let mut len = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|err| format!("{}: {err}", e.name))?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        sha.update(&buf[..n]);
        len += n as u64;
    }
    if len != e.size as u64 || crc.finalize() != e.crc32 {
        return Err(format!("{} is damaged (size or CRC)", e.name));
    }
    Ok(sha.finalize().into())
}

/// Checks a bundle made by [`build_aab`], or a kit (`kit`: unsigned, no libraries, no game,
/// a patchable manifest).
pub fn check_aab(path: &Path, kit: bool) -> Result<AabCheck, ExportError> {
    let file = File::open(path).map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| {
        ExportError::new(ErrorKind::Io, format!("{}: {e}", path.display()))
            .hint(t!(ExportCheckGiveAabHint))
    })?;
    let entries = zip.entries().to_vec();
    let mut c = AabCheck {
        entries: entries.len(),
        ..AabCheck::default()
    };
    let has = |name: &str| entries.iter().any(|e| e.name == name);
    for needed in [
        MANIFEST_ENTRY,
        RESOURCES_ENTRY,
        DEX_ENTRY,
        BUNDLE_CONFIG_ENTRY,
    ] {
        if !has(needed) {
            c.problems.push(format!("no {needed}"));
        }
    }

    if let Some(e) = zip.find(MANIFEST_ENTRY).cloned() {
        match zip.read(&e, MANIFEST_LIMIT) {
            Ok(bytes) => match proto_xml::read_info(&bytes) {
                Ok(info) => {
                    c.manifest = info;
                    if kit {
                        let dry_run = proto_xml::patch_manifest(
                            &bytes,
                            &crate::axml::ManifestPatch {
                                package: "com.example.check".into(),
                                version_code: 1,
                                version_name: "1".into(),
                                label: "Check".into(),
                                orientation: crate::axml::SENSOR_PORTRAIT,
                            },
                        );
                        if let Err(e) = dry_run {
                            c.problems.push(e.message);
                        }
                    }
                }
                Err(e) => c.problems.push(format!("{MANIFEST_ENTRY}: {e}")),
            },
            Err(e) => c.problems.push(format!("{MANIFEST_ENTRY}: {e}")),
        }
    }
    if c.manifest.debuggable {
        c.problems
            .push("the app is debuggable (android:debuggable)".into());
    }
    if c.manifest.test_only {
        c.problems
            .push("the app is test-only (android:testOnly)".into());
    }

    let mut abis = BTreeSet::new();
    for e in &entries {
        if let Some(rest) = e.name.strip_prefix("base/lib/")
            && let Some((abi, _)) = rest.split_once('/')
        {
            abis.insert(abi.to_owned());
        }
        if e.name.starts_with(GAME_PREFIX) {
            c.game_files += 1;
        }
    }
    c.abis = abis.into_iter().collect();

    if kit {
        for needed in [BACKGROUND_ENTRY, FOREGROUND_ENTRY] {
            if !has(needed) {
                c.problems.push(format!("the kit has no {needed}"));
            }
        }
        if !c.abis.is_empty() {
            c.problems.push(format!(
                "the kit has native libraries ({}); export adds them",
                c.abis.join(", ")
            ));
        }
        if c.game_files > 0 || has(INDEX_ENTRY) {
            c.problems
                .push("the kit has a packed game (base/assets/game/); export adds it".into());
        }
        if entries.iter().any(|e| jar_sign::is_signature_file(&e.name)) {
            c.problems
                .push("the kit is signed (META-INF signature files); it must be unsigned".into());
        }
        return Ok(c);
    }

    // native.pb must list exactly the ABIs present.
    match zip.find(NATIVE_CONFIG_ENTRY).cloned() {
        Some(e) => match zip.read(&e, 1 << 20) {
            Ok(bytes) => {
                let mut listed = native_dirs(&bytes);
                listed.sort();
                let present: Vec<String> = c.abis.iter().map(|a| format!("lib/{a}")).collect();
                if listed != present {
                    c.problems.push(format!(
                        "{NATIVE_CONFIG_ENTRY} lists {listed:?}, the bundle has {present:?}"
                    ));
                }
            }
            Err(e) => c.problems.push(format!("{NATIVE_CONFIG_ENTRY}: {e}")),
        },
        None if !c.abis.is_empty() => c
            .problems
            .push(format!("no {NATIVE_CONFIG_ENTRY} for the native libraries")),
        None => {}
    }
    if c.abis.is_empty() {
        c.problems
            .push("no engine library (base/lib/<abi>/libmurka.so)".into());
    }

    if let Some(e) = zip.find(INDEX_ENTRY).cloned() {
        match zip.read(&e, 64 << 20) {
            Ok(index) => {
                let text = String::from_utf8_lossy(&index);
                let mut lines = text.lines();
                if !lines.next().is_some_and(pack::is_index_header) {
                    c.problems.push(format!(
                        "{INDEX_ENTRY} does not start with '{}'",
                        pack::INDEX_HEADER
                    ));
                }
                for line in lines.filter(|l| !l.is_empty()) {
                    if !has(&format!("{GAME_PREFIX}{line}")) {
                        c.problems.push(format!(
                            "{INDEX_ENTRY} lists {line}, which is not in the bundle"
                        ));
                    }
                }
            }
            Err(e) => c.problems.push(format!("{INDEX_ENTRY}: {e}")),
        }
    } else {
        c.problems.push(format!("no {INDEX_ENTRY} (no game)"));
    }

    // Signature.
    let mut digests = BTreeMap::new();
    let mut files = BTreeMap::new();
    for e in entries.iter().filter(|e| !e.is_dir()) {
        if jar_sign::is_signature_file(&e.name) {
            match zip.read(&e.clone(), 16 << 20) {
                Ok(b) => {
                    files.insert(e.name.clone(), b);
                }
                Err(err) => c.problems.push(format!("{}: {err}", e.name)),
            }
        } else {
            match entry_digest(&mut zip, e) {
                Ok(d) => {
                    digests.insert(e.name.clone(), d);
                }
                Err(err) => c.problems.push(err),
            }
        }
    }
    match jar_sign::verify(&digests, &files) {
        Ok(v) => c.signature = Some(v),
        Err(e) => c.problems.push(format!("signature: {e}")),
    }
    if entries.first().map(|e| e.name.as_str()) != Some(jar_sign::MANIFEST_NAME) {
        c.problems
            .push("META-INF/MANIFEST.MF is not the first entry".into());
    }
    Ok(c)
}

/// The `path`s of `base/native.pb`.
fn native_dirs(bytes: &[u8]) -> Vec<String> {
    let Ok(m) = proto_xml::Message::parse(bytes) else {
        return vec!["(unreadable)".into()];
    };
    m.fields
        .iter()
        .filter(|f| f.number == 1)
        .filter_map(|f| match &f.value {
            proto_xml::Wire::Bytes(b) => proto_xml::Message::parse(b).ok()?.string(1),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("boom"))
        }
    }

    #[test]
    fn reading_errors_say_reading_once() {
        let e = stream_digest(&mut Broken, &t!(ExportWhatReadingEngineLib)).unwrap_err();
        assert!(
            e.message.starts_with("reading the engine library: "),
            "{}",
            e.message
        );
        let e = stream_digest(&mut Broken, &t!(ExportWhatReading, what = "a/b.png")).unwrap_err();
        assert!(e.message.starts_with("reading a/b.png: "), "{}", e.message);
    }

    #[test]
    fn configs_match_the_gradle_encoding() {
        // base/assets.pb of the real kit (AGP 9): assets/engine and assets/engine/fonts.
        let dirs: BTreeSet<String> = ["assets/engine", "assets/engine/fonts"]
            .into_iter()
            .map(String::from)
            .collect();
        let bytes = assets_config(&dirs);
        let mut expected = vec![0x0a, 0x11, 0x0a, 0x0d];
        expected.extend_from_slice(b"assets/engine");
        expected.extend_from_slice(&[0x12, 0x00, 0x0a, 0x17, 0x0a, 0x13]);
        expected.extend_from_slice(b"assets/engine/fonts");
        expected.extend_from_slice(&[0x12, 0x00]);
        assert_eq!(bytes, expected);
        let native = native_config(&[Abi::Arm64V8a, Abi::ArmeabiV7a]);
        assert_eq!(native_dirs(&native), ["lib/arm64-v8a", "lib/armeabi-v7a"]);
        // directory { path: "lib/arm64-v8a" targeting { abi { alias: ARM64_V8A (3) } } }
        assert!(
            native
                .windows(6)
                .any(|w| w == [0x12, 0x04, 0x0a, 0x02, 0x08, 0x03])
        );
    }

    #[test]
    fn game_paths_bundletool_cannot_take() {
        assert!(check_game_path("sprites/cat.png").is_ok());
        assert!(
            check_game_path("cat#1.png").is_ok(),
            "only folder names are parsed"
        );
        let e = check_game_path("textures#tcf_astc/a.png").unwrap_err();
        assert!(e.message.contains("textures#tcf_astc"), "{e}");
        assert!(check_game_path("a\nb.png").is_err());
    }

    #[test]
    fn replaced_entries() {
        assert!(replaced(MANIFEST_ENTRY, false));
        assert!(replaced("base/lib/arm64-v8a/libmurka.so", false));
        assert!(replaced("META-INF/UPLOAD.RSA", false));
        assert!(replaced(BACKGROUND_ENTRY, true));
        assert!(!replaced(BACKGROUND_ENTRY, false));
        assert!(!replaced(
            "base/root/META-INF/version-control-info.textproto",
            false
        ));
        assert!(!replaced(
            "BUNDLE-METADATA/com.android.tools.build.obfuscation/proguard.map",
            false
        ));
    }
}
