//! Which project files ship in the APK (`docs/export.md` §6), the `assets/game.index` that
//! lists them (ARCHITECTURE §13.5), and how each one is compressed.
//!
//! Left out: hidden files and folders (`.murka/` too), the top-level `export/` folder, signing
//! keys at any depth and the manifest's `exportExclude` patterns. The Gradle `PackGame` task of
//! `android/player` keeps a Kotlin copy of the first three rules for debug builds of the player.

use murka_i18n::t;
use std::path::{Path, PathBuf};

use crate::{ErrorKind, ExportError};

/// The first line of `assets/game.index`, optionally followed by ` lang=<code>` (the language
/// of the engine's messages in the exported game, [`index_header`]).
pub const INDEX_HEADER: &str = "murka-index 1";
/// Where the game goes in the APK.
pub const GAME_PREFIX: &str = "assets/game/";
pub const INDEX_ENTRY: &str = "assets/game.index";

/// Key files never ship (compared without case).
const KEY_EXTENSIONS: [&str; 6] = ["jks", "keystore", "p12", "pfx", "pem", "key"];
/// Stored, not deflated: they do not shrink, and audio is streamed with seeks (aapt's
/// no-compress list).
const STORED_EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "webp", "gif", "ogg", "mp3", "wav", "mp4", "m4a",
];

/// How deep folders may nest (a guard against link loops).
const MAX_DEPTH: usize = 64;

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Is `name` a signing key file (`*.jks`, `*.p12`, ...)?
pub fn is_signing_key(name: &str) -> bool {
    extension(name).is_some_and(|e| KEY_EXTENSIONS.contains(&e.as_str()))
}

/// Should the file be deflated (otherwise it is stored and aligned)?
pub fn should_deflate(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    !extension(name).is_some_and(|e| STORED_EXTENSIONS.contains(&e.as_str()))
}

/// Does an `exportExclude` pattern match a project path (`/`-separated, relative)?
///
/// `*` matches within one path part, `**` across parts, `?` one character. A pattern with a
/// `/` is matched from the project root (`notes/*`); one without matches a file or folder
/// name at any depth (`*.psd`). A matched folder excludes everything inside it.
pub fn excluded(patterns: &[String], path: &str) -> bool {
    patterns.iter().any(|pattern| {
        let pattern = pattern.trim().trim_start_matches('/');
        let pattern = pattern.trim_end_matches('/');
        if pattern.is_empty() {
            return false;
        }
        let parts: Vec<&str> = path.split('/').collect();
        if pattern.contains('/') {
            // The path itself or one of its folders.
            (1..=parts.len()).any(|n| glob(pattern, &parts[..n].join("/")))
        } else {
            parts.iter().any(|part| glob(pattern, part))
        }
    })
}

/// Glob matching on characters: `**` matches anything, `*` anything but `/`, `?` one
/// character but `/`.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_at(&p, &t)
}

fn glob_at(p: &[char], t: &[char]) -> bool {
    match p.first() {
        None => t.is_empty(),
        Some('*') if p.get(1) == Some(&'*') => {
            // `**/` also matches no folder at all (`a/**/b` matches `a/b`).
            let rest = &p[2..];
            if rest.first() == Some(&'/') && glob_at(&rest[1..], t) {
                return true;
            }
            (0..=t.len()).any(|i| glob_at(rest, &t[i..]))
        }
        Some('*') => {
            let rest = &p[1..];
            for i in 0..=t.len() {
                if glob_at(rest, &t[i..]) {
                    return true;
                }
                if t.get(i) == Some(&'/') {
                    break;
                }
            }
            false
        }
        Some('?') => t.first().is_some_and(|&c| c != '/') && glob_at(&p[1..], &t[1..]),
        Some(&c) => t.first() == Some(&c) && glob_at(&p[1..], &t[1..]),
    }
}

/// One file to pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameFile {
    /// Relative to the project, `/`-separated.
    pub path: String,
    pub size: u64,
}

/// Lists the files of the project that ship, sorted by path. Paths that are not valid
/// UTF-8 or hold control characters (line breaks would split `assets/game.index`) are an
/// error, so are links whose real target is outside the project and folder link loops.
pub fn list_game_files(project: &Path, exclude: &[String]) -> Result<Vec<GameFile>, ExportError> {
    let root = std::fs::canonicalize(project)
        .map_err(|e| ExportError::io(&project.display().to_string(), &e))?;
    let mut walker = Walker {
        root: &root,
        exclude,
        folders: vec![root.clone()],
        files: Vec::new(),
    };
    walker.walk(project, "")?;
    let mut files = walker.files;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if !files
        .iter()
        .any(|f| f.path == murka_core::manifest::MANIFEST_FILE)
    {
        return Err(ExportError::new(
            ErrorKind::BadProject,
            t!(ExportPackNoManifest, folder = project.display().to_string()),
        )
        .hint(t!(ExportManifestReadHint)));
    }
    Ok(files)
}

/// A file or folder name the game index can hold: no control characters (`\n` and `\r`
/// would split `assets/game.index` into two names).
fn check_name(rel: &str) -> Result<(), ExportError> {
    if rel.chars().any(char::is_control) {
        return Err(ExportError::new(
            ErrorKind::BadProject,
            t!(ExportPackBadChar, name = format!("{rel:?}")),
        )
        .hint(t!(ExportPackRenameHint)));
    }
    Ok(())
}

fn link_loop(rel: &str) -> ExportError {
    ExportError::new(ErrorKind::BadProject, t!(ExportPackLinkLoop, link = rel))
        .hint(t!(ExportPackLinkLoopHint))
}

/// Did the OS give up following links (`ELOOP`)?
fn is_link_loop(e: &std::io::Error) -> bool {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const ELOOP: i32 = 40;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const ELOOP: i32 = 62;
    e.raw_os_error() == Some(ELOOP)
}

struct Walker<'a> {
    /// The project folder with all links resolved.
    root: &'a Path,
    exclude: &'a [String],
    /// The real paths of the folders being walked, outermost first (link loop guard).
    folders: Vec<PathBuf>,
    files: Vec<GameFile>,
}

impl Walker<'_> {
    /// Maps an error of following `path`: an OS link loop gets the link hint.
    fn follow_error(path: &Path, rel: &str, e: &std::io::Error) -> ExportError {
        if is_link_loop(e) {
            link_loop(rel)
        } else {
            ExportError::io(&path.display().to_string(), e)
        }
    }

    fn walk(&mut self, dir: &Path, prefix: &str) -> Result<(), ExportError> {
        if self.folders.len() > MAX_DEPTH + 1 {
            return Err(ExportError::new(
                ErrorKind::BadProject,
                t!(ExportPackTooDeep, folder = dir.display().to_string()),
            )
            .hint(t!(ExportPackLinkLoopHint)));
        }
        let read =
            std::fs::read_dir(dir).map_err(|e| ExportError::io(&dir.display().to_string(), &e))?;
        for entry in read {
            let entry = entry.map_err(|e| ExportError::io(&dir.display().to_string(), &e))?;
            let path = entry.path();
            let Ok(name) = entry.file_name().into_string() else {
                return Err(ExportError::new(
                    ErrorKind::BadProject,
                    t!(ExportPackNotText, name = path.display().to_string()),
                )
                .hint(t!(ExportPackRenameHintShort)));
            };
            if name.starts_with('.') {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let is_link = entry
                .file_type()
                .map_err(|e| ExportError::io(&path.display().to_string(), &e))?
                .is_symlink();
            // Follows links, so a linked folder of pictures is packed like a real one.
            let meta = std::fs::metadata(&path).map_err(|e| Self::follow_error(&path, &rel, &e))?;
            let is_dir = meta.is_dir();
            let skipped = if is_dir {
                (prefix.is_empty() && name == "export") || excluded(self.exclude, &rel)
            } else {
                !meta.is_file() || is_signing_key(&name) || excluded(self.exclude, &rel)
            };
            if skipped {
                continue;
            }
            check_name(&rel)?;
            let real = if is_link || is_dir {
                Some(
                    std::fs::canonicalize(&path)
                        .map_err(|e| Self::follow_error(&path, &rel, &e))?,
                )
            } else {
                None
            };
            if is_link && let Some(real) = &real {
                if !real.starts_with(self.root) {
                    return Err(ExportError::new(
                        ErrorKind::BadProject,
                        t!(
                            ExportPackLinkOutside,
                            link = &rel,
                            target = real.display().to_string()
                        ),
                    )
                    .hint(t!(
                        ExportPackLinkOutsideHint,
                        what = if is_dir {
                            t!(ExportPackKindFolder)
                        } else {
                            t!(ExportPackKindFile)
                        },
                        link = &rel
                    )));
                }
                // A link named like a picture must not ship a key that sits in the project.
                if real
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_signing_key)
                {
                    continue;
                }
            }
            if is_dir {
                let real = real.unwrap_or_default();
                if self.folders.contains(&real) {
                    return Err(link_loop(&rel));
                }
                self.folders.push(real);
                let result = self.walk(&path, &rel);
                self.folders.pop();
                result?;
            } else {
                self.files.push(GameFile {
                    path: rel,
                    size: meta.len(),
                });
            }
        }
        Ok(())
    }
}

/// The first line of `assets/game.index`: [`INDEX_HEADER`], plus ` lang=ru` or ` lang=uk`
/// when the game shows the engine's messages in that language (English needs nothing).
pub fn index_header(lang: murka_i18n::Lang) -> String {
    match lang {
        murka_i18n::Lang::En => INDEX_HEADER.to_owned(),
        other => format!("{INDEX_HEADER} lang={}", other.code()),
    }
}

/// Is `line` the first line of a `game.index` this engine reads ([`index_header`]; options
/// after the version are `key=value` words)?
pub fn is_index_header(line: &str) -> bool {
    line.strip_prefix(INDEX_HEADER).is_some_and(|rest| {
        rest.is_empty()
            || (rest.starts_with(' ') && rest.split_whitespace().all(|w| w.contains('=')))
    })
}

/// The text of `assets/game.index`, with the process language ([`murka_i18n::lang`]): an
/// exported game shows errors in the editor's language at export time (docs/m15.1.md
/// §10.2, answer 99c).
pub fn index_text(files: &[GameFile]) -> String {
    index_text_in(files, murka_i18n::lang())
}

/// [`index_text`] with the game's message language given.
pub fn index_text_in(files: &[GameFile], lang: murka_i18n::Lang) -> String {
    let mut text = index_header(lang);
    text.push('\n');
    for f in files {
        text.push_str(&f.path);
        text.push('\n');
    }
    text
}
