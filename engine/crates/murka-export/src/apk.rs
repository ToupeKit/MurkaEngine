//! [`build_apk`]: the export pipeline of `docs/export.md` §2.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};

use murka_core::Manifest;
use murka_core::manifest::{MANIFEST_FILE, Orientation};

use crate::axml::{self, ManifestPatch};
use crate::icon::{self, BACKGROUND_ENTRY, FOREGROUND_ENTRY};
use crate::keys::{self, Signer};
use crate::names::check_package;
use crate::pack::{self, GAME_PREFIX, INDEX_ENTRY};
use crate::sign::v2::sign_written;
use crate::zip::{
    DEFAULT_ALIGNMENT, LIB_ALIGNMENT, MAX_ENTRIES, STORED, ZipArchive, ZipEntry, ZipError,
    ZipWriter,
};
use crate::{
    Abi, ApkReport, ApkRequest, ErrorKind, ExportError, KeySource, Progress, Stage, Warning,
    WarningKind,
};

pub const MANIFEST_ENTRY: &str = "AndroidManifest.xml";
pub const RESOURCES_ENTRY: &str = "resources.arsc";
/// The minimum Android version of the player (AAudio needs API 26).
pub const MIN_SDK: u32 = 26;
const MANIFEST_LIMIT: u64 = 4 << 20;
const LIB_NAME: &str = "libmurka.so";

fn template_error(path: &Path, e: impl std::fmt::Display) -> ExportError {
    ExportError::new(
        ErrorKind::BrokenTemplate,
        format!("the player template {} is not usable: {e}", path.display()),
    )
    .hint("hint: use the player-template.apk of the same MurkaEngine version (build it with ./gradlew :player:assembleTemplate)")
}

pub(crate) fn zip_write_error(e: ZipError, files: usize) -> ExportError {
    match e {
        ZipError::TooManyEntries => ExportError::new(
            ErrorKind::TooBig,
            format!("the game has {files} files; an APK can hold at most {MAX_ENTRIES}"),
        )
        .hint("hint: remove unused files or list them in exportExclude in project.mproj"),
        ZipError::TooBig => {
            ExportError::new(ErrorKind::TooBig, "the APK would be larger than 2 GB")
                .hint("hint: remove unused files or list them in exportExclude in project.mproj")
        }
        ZipError::Io(e) => ExportError::io("writing the APK", &e),
        other => ExportError::new(ErrorKind::Io, format!("writing the APK: {other}")),
    }
}

/// Reads and checks `project.mproj`.
pub fn read_manifest(project: &Path) -> Result<Manifest, ExportError> {
    let path = project.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        ExportError::new(ErrorKind::BadProject, format!("{}: {e}", path.display()))
            .hint("hint: export the folder that holds project.mproj")
    })?;
    let mut sources = murka_lang::SourceMap::new();
    let id = sources.add(MANIFEST_FILE, text.clone());
    let manifest = Manifest::parse(id, &text).map(|(m, _)| m).map_err(|d| {
        ExportError::from_text(
            ErrorKind::BadProject,
            murka_lang::render_diagnostics(&d, &sources).trim_end(),
        )
    })?;
    if manifest.name.trim().is_empty() {
        return Err(
            ExportError::new(ErrorKind::BadProject, "project.mproj has no game name")
                .hint("example: name = \"My Game\""),
        );
    }
    if manifest.version.trim().is_empty() {
        return Err(
            ExportError::new(ErrorKind::BadProject, "project.mproj has no version")
                .hint("example: version = \"1.0.0\""),
        );
    }
    Ok(manifest)
}

/// Where an ABI's engine library is.
pub(crate) enum LibSource {
    File(PathBuf),
    Zip { archive: PathBuf, entry: ZipEntry },
}

impl LibSource {
    /// The uncompressed size.
    pub(crate) fn size(&self) -> u64 {
        match self {
            LibSource::File(p) => std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            LibSource::Zip { entry, .. } => entry.size as u64,
        }
    }

    /// The file it comes from (the CLI prints it).
    pub(crate) fn origin(&self) -> &Path {
        match self {
            LibSource::File(p) => p,
            LibSource::Zip { archive, .. } => archive,
        }
    }

    /// Runs `f` on a reader of the library's uncompressed bytes.
    pub(crate) fn with_reader<T>(
        &self,
        f: impl FnOnce(&mut dyn Read) -> Result<T, ExportError>,
    ) -> Result<T, ExportError> {
        match self {
            LibSource::File(path) => {
                let file = File::open(path)
                    .map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
                f(&mut BufReader::new(file))
            }
            LibSource::Zip { archive, entry } => {
                let file = File::open(archive)
                    .map_err(|e| ExportError::io(&archive.display().to_string(), &e))?;
                let lib_err = |e: ZipError| {
                    ExportError::new(ErrorKind::Io, format!("{}: {e}", archive.display()))
                };
                let mut zip_in = ZipArchive::new(BufReader::new(file)).map_err(lib_err)?;
                if entry.method == STORED {
                    let mut raw = zip_in.raw_reader(entry).map_err(lib_err)?;
                    f(&mut raw)
                } else {
                    let data = zip_in.read(entry, u32::MAX as u64).map_err(lib_err)?;
                    f(&mut &data[..])
                }
            }
        }
    }
}

pub(crate) fn find_lib(libs: &[PathBuf], abi: Abi) -> Result<Option<LibSource>, ExportError> {
    for source in libs {
        if source.is_dir() {
            for candidate in [
                source.join(abi.name()).join(LIB_NAME),
                source.join("lib").join(abi.name()).join(LIB_NAME),
            ] {
                if candidate.is_file() {
                    return Ok(Some(LibSource::File(candidate)));
                }
            }
        } else if source.is_file() {
            let file = File::open(source)
                .map_err(|e| ExportError::io(&source.display().to_string(), &e))?;
            let archive = ZipArchive::new(BufReader::new(file)).map_err(|e| {
                ExportError::new(
                    ErrorKind::Io,
                    format!("the engine library source {}: {e}", source.display()),
                )
                .hint("hint: give an APK or zip with lib/<abi>/libmurka.so, or a folder with <abi>/libmurka.so")
            })?;
            let name = format!("lib/{}/{LIB_NAME}", abi.name());
            if let Some(entry) = archive.find(&name) {
                return Ok(Some(LibSource::Zip {
                    archive: source.clone(),
                    entry: entry.clone(),
                }));
            }
        }
    }
    Ok(None)
}

pub(crate) fn missing_abi(abi: Abi, libs: &[PathBuf]) -> ExportError {
    let looked: Vec<String> = libs.iter().map(|p| p.display().to_string()).collect();
    ExportError::new(
        ErrorKind::MissingAbi(abi),
        format!("this MurkaEngine has no engine for {abi}"),
    )
    .hint(format!(
        "hint: choose {}, or install the universal MurkaEngine APK",
        Abi::ALL.into_iter().find(|a| *a != abi).unwrap_or(abi)
    ))
    .hint(format!(
        "note: looked in {}",
        if looked.is_empty() {
            "nothing".to_owned()
        } else {
            looked.join(", ")
        }
    ))
}

pub(crate) fn open_signer(key: &KeySource) -> Result<Box<dyn Signer>, ExportError> {
    match key {
        KeySource::File {
            path,
            alias,
            store_password,
            key_password,
        } => {
            let bytes = std::fs::read(path).map_err(|e| {
                ExportError::new(
                    ErrorKind::Io,
                    format!("the key file {}: {e}", path.display()),
                )
                .hint("hint: choose the keystore again, or make one: murka keygen my-games.p12")
            })?;
            keys::open_signer(
                &bytes,
                alias.as_deref(),
                store_password,
                key_password.as_ref().map(|p| p.as_str()),
            )
        }
    }
}

/// Is a template entry replaced or dropped by export?
fn replaced(name: &str, icon: bool) -> bool {
    name == MANIFEST_ENTRY
        || name == INDEX_ENTRY
        || name.starts_with(GAME_PREFIX)
        || name.starts_with("lib/")
        || (icon && (name == BACKGROUND_ENTRY || name == FOREGROUND_ENTRY))
        || is_v1_signature_file(name)
}

/// JAR (v1) signature files of a signed template: invalid after any change.
fn is_v1_signature_file(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("META-INF/") else {
        return false;
    };
    if rest.contains('/') {
        return false;
    }
    let upper = rest.to_ascii_uppercase();
    upper == "MANIFEST.MF"
        || [".SF", ".RSA", ".DSA", ".EC"]
            .iter()
            .any(|ext| upper.ends_with(ext))
}

/// Builds a signed APK of `req.project` (`docs/export.md` §2). The script checks are the
/// caller's job. On failure or cancellation the half-written `<output>.part` is deleted.
pub fn build_apk(req: &ApkRequest, progress: &Progress) -> Result<ApkReport, ExportError> {
    let part = part_path(&req.output);
    let result = build(req, progress, &part);
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

pub(crate) fn part_path(output: &Path) -> PathBuf {
    let mut name = output.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// What both export formats check and open before writing anything.
pub(crate) struct Prepared {
    pub manifest: Manifest,
    pub package: String,
    pub warnings: Vec<Warning>,
    pub version_code: u32,
    /// Sorted, without duplicates, at least one.
    pub abis: Vec<Abi>,
    pub signer: Box<dyn Signer>,
}

impl Prepared {
    /// The values written into the template's manifest.
    pub(crate) fn patch(&self) -> ManifestPatch {
        ManifestPatch {
            package: self.package.clone(),
            version_code: self.version_code,
            version_name: self.manifest.version.clone(),
            label: self.manifest.name.clone(),
            orientation: match self.manifest.display.orientation {
                Orientation::Landscape => axml::SENSOR_LANDSCAPE,
                Orientation::Portrait => axml::SENSOR_PORTRAIT,
            },
        }
    }
}

/// Checks the request and the project and opens the key (a wrong password should not wait
/// for the packing).
pub(crate) fn prepare(req: &ApkRequest) -> Result<Prepared, ExportError> {
    let mut abis = req.abis.clone();
    abis.sort();
    abis.dedup();
    if abis.is_empty() {
        return Err(ExportError::new(ErrorKind::BadProject, "no ABI chosen")
            .hint("hint: choose arm64-v8a, armeabi-v7a or both"));
    }
    let manifest = read_manifest(&req.project)?;
    let package = req
        .package_override
        .clone()
        .unwrap_or_else(|| manifest.package.clone());
    let warnings =
        check_package(&package).map_err(|e| ExportError::from_text(ErrorKind::BadPackage, &e))?;
    let version_code = u32::try_from(manifest.version_code)
        .ok()
        .filter(|&c| c >= 1)
        .ok_or_else(|| {
            ExportError::new(
                ErrorKind::BadProject,
                format!("versionCode {} is out of range", manifest.version_code),
            )
            .hint("example: versionCode = 1 (a whole number from 1 to 2100000000)")
        })?;
    let signer = open_signer(&req.key)?;
    Ok(Prepared {
        manifest,
        package,
        warnings,
        version_code,
        abis,
        signer,
    })
}

/// The game icon's bytes (`icon = res(...)` of project.mproj), if it has one.
pub(crate) fn read_icon(
    project: &Path,
    manifest: &Manifest,
) -> Result<Option<Vec<u8>>, ExportError> {
    let Some(path) = &manifest.icon else {
        return Ok(None);
    };
    let file = project.join(path.as_str());
    std::fs::read(&file).map(Some).map_err(|e| {
        ExportError::new(ErrorKind::BadProject, format!("the game icon {path}: {e}")).hint(
            "hint: put the picture into the project, or remove the icon line from project.mproj",
        )
    })
}

/// Each chosen ABI with its engine library.
pub(crate) type Libs = Vec<(Abi, LibSource)>;

/// The game files (refused beyond the entry limit) and each ABI's engine library.
pub(crate) fn game_and_libs(
    req: &ApkRequest,
    prepared: &Prepared,
) -> Result<(Vec<pack::GameFile>, Libs), ExportError> {
    let files = pack::list_game_files(&req.project, &prepared.manifest.export_exclude)?;
    if files.len() > MAX_ENTRIES {
        return Err(zip_write_error(ZipError::TooManyEntries, files.len()));
    }
    let mut libs = Vec::new();
    for &abi in &prepared.abis {
        let lib = find_lib(&req.libs, abi)?.ok_or_else(|| missing_abi(abi, &req.libs))?;
        libs.push((abi, lib));
    }
    Ok((files, libs))
}

pub(crate) fn no_icon_warning() -> Warning {
    Warning::new(
        WarningKind::NoIcon,
        "the game has no icon, so it shows MurkaEngine's placeholder: set one with icon = res(\"icon.png\") in project.mproj",
    )
}

fn build(req: &ApkRequest, progress: &Progress, part: &Path) -> Result<ApkReport, ExportError> {
    let prepared = prepare(req)?;
    let mut warnings = prepared.warnings.clone();
    let abis = prepared.abis.clone();
    let manifest = &prepared.manifest;
    let package = prepared.package.clone();
    let signer = &prepared.signer;

    // Template.
    let template_file = File::open(&req.template).map_err(|e| template_error(&req.template, e))?;
    let mut template = ZipArchive::new(BufReader::new(template_file))
        .map_err(|e| template_error(&req.template, e))?;
    let manifest_entry = template
        .find(MANIFEST_ENTRY)
        .cloned()
        .ok_or_else(|| template_error(&req.template, "it has no AndroidManifest.xml"))?;
    let binary_manifest = template
        .read(&manifest_entry, MANIFEST_LIMIT)
        .map_err(|e| template_error(&req.template, e))?;
    let patched = axml::patch_manifest(&binary_manifest, &prepared.patch())?;

    // Icon.
    let icon = match (read_icon(&req.project, manifest)?, &manifest.icon) {
        (Some(bytes), Some(path)) => {
            for entry in [BACKGROUND_ENTRY, FOREGROUND_ENTRY] {
                if template.find(entry).is_none() {
                    return Err(template_error(
                        &req.template,
                        format!("it has no icon layer {entry}"),
                    ));
                }
            }
            Some(icon::make_icon(&bytes, path.as_str())?)
        }
        _ => None,
    };

    // Game files and engine libraries.
    let (files, libs) = game_and_libs(req, &prepared)?;

    let template_entries: Vec<ZipEntry> = template
        .entries()
        .iter()
        .filter(|e| !e.is_dir() && !replaced(&e.name, icon.is_some()))
        .cloned()
        .collect();
    let lib_bytes: u64 = libs.iter().map(|(_, l)| l.size()).sum();
    let total = template_entries
        .iter()
        .map(|e| e.compressed_size as u64)
        .sum::<u64>()
        + files.iter().map(|f| f.size).sum::<u64>()
        + lib_bytes;
    let mut done = 0u64;
    progress.set(Stage::Packing, 0, total);

    let out = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(part)
        .map_err(|e| ExportError::io(&part.display().to_string(), &e))?;
    let mut zip = ZipWriter::new(BufWriter::new(out));
    let werr = |e: ZipError| zip_write_error(e, files.len());

    // 1. Template entries, the patched manifest first.
    zip.add_bytes(MANIFEST_ENTRY, true, DEFAULT_ALIGNMENT, &patched)
        .map_err(werr)?;
    for entry in &template_entries {
        progress.check()?;
        let must_store = entry.name == RESOURCES_ENTRY;
        if must_store && entry.method != STORED {
            // Android needs resources.arsc stored and aligned (targetSdk 30+).
            let data = template
                .read(entry, u32::MAX as u64)
                .map_err(|e| template_error(&req.template, e))?;
            zip.add_bytes(&entry.name, false, DEFAULT_ALIGNMENT, &data)
                .map_err(werr)?;
        } else {
            let mut raw = template
                .raw_reader(entry)
                .map_err(|e| template_error(&req.template, e))?;
            zip.add_raw(
                &entry.name,
                entry.method,
                entry.flags,
                entry.crc32,
                entry.compressed_size,
                entry.size,
                DEFAULT_ALIGNMENT,
                &mut raw,
            )
            .map_err(werr)?;
        }
        done += entry.compressed_size as u64;
        progress.set(Stage::Packing, done, total);
    }

    // 2. Icon layers.
    if let Some(icon) = &icon {
        zip.add_bytes(BACKGROUND_ENTRY, false, DEFAULT_ALIGNMENT, &icon.background)
            .map_err(werr)?;
        zip.add_bytes(FOREGROUND_ENTRY, false, DEFAULT_ALIGNMENT, &icon.foreground)
            .map_err(werr)?;
    }

    // 3. Engine libraries, stored and 16 KB aligned.
    let mut lib_sources = Vec::new();
    for (abi, lib) in &libs {
        progress.check()?;
        progress.set(Stage::Engine, done, total);
        let name = format!("lib/{}/{LIB_NAME}", abi.name());
        match lib {
            LibSource::File(path) => {
                let file = File::open(path)
                    .map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
                zip.add_file(&name, false, LIB_ALIGNMENT, &mut BufReader::new(file))
                    .map_err(werr)?;
                lib_sources.push((*abi, path.clone()));
            }
            LibSource::Zip { archive, entry } => {
                let file = File::open(archive)
                    .map_err(|e| ExportError::io(&archive.display().to_string(), &e))?;
                let mut zip_in = ZipArchive::new(BufReader::new(file)).map_err(|e| {
                    ExportError::new(ErrorKind::Io, format!("{}: {e}", archive.display()))
                })?;
                let lib_err = |e: ZipError| {
                    ExportError::new(ErrorKind::Io, format!("{}: {e}", archive.display()))
                };
                if entry.method == STORED {
                    let mut raw = zip_in.raw_reader(entry).map_err(lib_err)?;
                    zip.add_raw(
                        &name,
                        STORED,
                        entry.flags,
                        entry.crc32,
                        entry.compressed_size,
                        entry.size,
                        LIB_ALIGNMENT,
                        &mut raw,
                    )
                    .map_err(werr)?;
                } else {
                    // An editor installed with legacy packaging: inflate and store.
                    let data = zip_in.read(entry, u32::MAX as u64).map_err(lib_err)?;
                    zip.add_bytes(&name, false, LIB_ALIGNMENT, &data)
                        .map_err(werr)?;
                }
                lib_sources.push((*abi, archive.clone()));
            }
        }
        done += lib.size();
    }

    // 4. The game: index, then files.
    progress.set(Stage::Packing, done, total);
    zip.add_bytes(
        INDEX_ENTRY,
        true,
        DEFAULT_ALIGNMENT,
        pack::index_text(&files).as_bytes(),
    )
    .map_err(werr)?;
    for f in &files {
        progress.check()?;
        let path = req.project.join(&f.path);
        let file =
            File::open(&path).map_err(|e| ExportError::io(&path.display().to_string(), &e))?;
        zip.add_file(
            &format!("{GAME_PREFIX}{}", f.path),
            pack::should_deflate(&f.path),
            DEFAULT_ALIGNMENT,
            &mut BufReader::new(file),
        )
        .map_err(werr)?;
        done += f.size;
        progress.set(Stage::Packing, done, total);
    }

    // 5. Sign.
    progress.check()?;
    let written = zip.finish().map_err(werr)?;
    let written = crate::zip::Written {
        out: written
            .out
            .into_inner()
            .map_err(|e| ExportError::io("writing the APK", e.error()))?,
        cd_offset: written.cd_offset,
        central_directory: written.central_directory,
        eocd: written.eocd,
    };
    let (file, size) = sign_written(written, signer.as_ref(), MIN_SDK, progress)?;
    drop(file);
    progress.check()?;
    std::fs::rename(part, &req.output)
        .map_err(|e| ExportError::io(&req.output.display().to_string(), &e))?;
    progress.set(Stage::Done, 1, 1);

    if manifest.icon.is_none() {
        warnings.push(no_icon_warning());
    }
    Ok(ApkReport {
        output: req.output.clone(),
        size,
        package,
        name: manifest.name.clone(),
        version_name: manifest.version.clone(),
        version_code: manifest.version_code,
        abis,
        cert_sha256: keys::sha256(signer.certificate_der()),
        warnings,
        lib_sources,
    })
}
