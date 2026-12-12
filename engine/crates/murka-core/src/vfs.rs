//! Read-only virtual file system over a project folder (`docs/ARCHITECTURE.md` §11.1).
//!
//! Everything the engine reads from a project goes through [`Vfs`] with a [`ResPath`], so the
//! same code works on a plain directory ([`DirVfs`]: desktop and editor runs) and inside an
//! APK (`ApkAssetVfs` in `murka-android`, exported games). Writing (saves) does not go
//! through the VFS.

use murka_i18n::t;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A normalized project-relative path: `/` separators, no leading `/`, no `.` or `..`
/// components, never outside the project root. Case-sensitive on every platform. The empty
/// path is the project root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResPath(String);

/// Why a text is not a valid [`ResPath`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResPathError {
    /// Starts with `/`: project paths are always relative to the project root.
    Absolute,
    /// Contains `\`: project paths use `/` on every platform.
    Backslash,
    /// `..` would leave the project folder.
    EscapesRoot,
    /// Contains a NUL or another control character.
    ControlChar,
}

impl fmt::Display for ResPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            ResPathError::Absolute => t!(CoreVfsPathAbsolute),
            ResPathError::Backslash => t!(CoreVfsPathBackslash),
            ResPathError::EscapesRoot => t!(CoreVfsPathEscapesRoot),
            ResPathError::ControlChar => t!(CoreVfsPathControlChar),
        })
    }
}

impl std::error::Error for ResPathError {}

impl ResPath {
    /// The project root (the empty path).
    pub fn root() -> Self {
        ResPath(String::new())
    }

    /// Normalizes `path`: empty and `.` components are dropped and `..` removes the previous
    /// component. `a/./b//c/../d` becomes `a/b/d`.
    pub fn new(path: &str) -> Result<Self, ResPathError> {
        if path.starts_with('/') {
            return Err(ResPathError::Absolute);
        }
        if path.contains('\\') {
            return Err(ResPathError::Backslash);
        }
        if path.chars().any(char::is_control) {
            return Err(ResPathError::ControlChar);
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(ResPathError::EscapesRoot);
                    }
                }
                other => parts.push(other),
            }
        }
        Ok(ResPath(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// `self` + `/` + `relative`, normalized (`..` may go up from `self`, not above the root).
    pub fn join(&self, relative: &str) -> Result<Self, ResPathError> {
        if relative.starts_with(['/', '\\']) {
            return Err(ResPathError::Absolute);
        }
        if self.is_root() {
            ResPath::new(relative)
        } else {
            ResPath::new(&format!("{}/{relative}", self.0))
        }
    }

    /// The containing directory (`None` for the root).
    pub fn parent(&self) -> Option<ResPath> {
        if self.is_root() {
            return None;
        }
        Some(match self.0.rfind('/') {
            Some(i) => ResPath(self.0[..i].to_owned()),
            None => ResPath::root(),
        })
    }

    /// The last component (empty for the root).
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or("")
    }

    /// The extension of the last component without the dot (`png` for `a/b.png`).
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name();
        let dot = name.rfind('.')?;
        (dot > 0).then(|| &name[dot + 1..])
    }
}

impl fmt::Display for ResPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub path: ResPath,
    pub is_dir: bool,
}

/// Read access to the files of one project. Implementations must never return data from
/// outside the project root.
pub trait Vfs {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>>;
    fn exists(&self, path: &ResPath) -> bool;
    /// The entries of a directory, sorted by path.
    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>>;

    /// Where a directory really is, when several project paths can name the same one
    /// (symlinks in a folder on disk). Walks of the whole project use it to list every real
    /// directory once, so symlink loops end. `None`: every path is its own directory.
    fn real_dir(&self, _dir: &ResPath) -> Option<PathBuf> {
        None
    }

    /// Reads a UTF-8 text file. A leading BOM is kept (the lexer drops it).
    fn read_to_string(&self, path: &ResPath) -> io::Result<String> {
        String::from_utf8(self.read(path)?).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                t!(CoreVfsNotUtf8, path = path.as_str()),
            )
        })
    }
}

/// A shared project (the scene editor reads one project in several places).
impl<T: Vfs + ?Sized> Vfs for std::rc::Rc<T> {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>> {
        (**self).read(path)
    }
    fn exists(&self, path: &ResPath) -> bool {
        (**self).exists(path)
    }
    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        (**self).list(dir)
    }
    fn read_to_string(&self, path: &ResPath) -> io::Result<String> {
        (**self).read_to_string(path)
    }
    fn real_dir(&self, dir: &ResPath) -> Option<PathBuf> {
        (**self).real_dir(dir)
    }
}

/// A project folder on disk.
///
/// Every access resolves symlinks and checks that the real path is still inside the
/// (canonical) root, so a symlink in the project cannot expose files outside it.
#[derive(Debug, Clone)]
pub struct DirVfs {
    root: PathBuf,
}

impl DirVfs {
    /// Opens the project folder `root` (it must exist and be a directory).
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = fs::canonicalize(root.as_ref())?;
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                t!(CoreVfsRootNotDir, path = root.display().to_string()),
            ));
        }
        Ok(DirVfs { root })
    }

    /// The canonical root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The real path of `path`, or an error if it does not exist or leaves the root.
    fn resolve(&self, path: &ResPath) -> io::Result<PathBuf> {
        let joined = if path.is_root() {
            self.root.clone()
        } else {
            self.root.join(path.as_str())
        };
        let real = fs::canonicalize(&joined)?;
        if !real.starts_with(&self.root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                t!(CoreVfsOutsideProject, path = path.as_str()),
            ));
        }
        Ok(real)
    }
}

/// The largest file [`DirVfs`] reads. Project files are read whole into memory; a huge
/// (or endless) file from a stranger's project must be an error, not an allocation that
/// takes the process down (on 32-bit Android a few hundred MB are already out of reach).
pub const MAX_FILE_SIZE: u64 = 256 * 1024 * 1024;

impl Vfs for DirVfs {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>> {
        use io::Read as _;
        let real = self.resolve(path)?;
        // A FIFO or device in the project folder would block (already in `open`) or never
        // end: look before opening.
        let meta = fs::metadata(&real)?;
        if !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(CoreVfsNotFile, path = path.as_str()),
            ));
        }
        let too_large = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                t!(
                    CoreVfsTooLarge,
                    path = path.as_str(),
                    mb = meta.len() / (1024 * 1024),
                    max = MAX_FILE_SIZE / (1024 * 1024)
                ),
            )
        };
        if meta.len() > MAX_FILE_SIZE {
            return Err(too_large());
        }
        // The size can change between the check and the read: never read past the cap.
        let file = fs::File::open(&real)?;
        let mut data = Vec::new();
        data.try_reserve_exact(usize::try_from(meta.len()).map_err(|_| too_large())?)
            .map_err(|_| too_large())?;
        file.take(MAX_FILE_SIZE + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_FILE_SIZE {
            return Err(too_large());
        }
        Ok(data)
    }

    fn exists(&self, path: &ResPath) -> bool {
        self.resolve(path).is_ok()
    }

    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        let real = self.resolve(dir)?;
        let mut entries = Vec::new();
        for entry in fs::read_dir(real)? {
            let entry = entry?;
            // Names that cannot be a project path (non-UTF-8, backslashes) are not visible.
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(path) = dir.join(&name) else {
                continue;
            };
            if path.file_name() != name {
                continue;
            }
            // Symlinks that leave the project are hidden, like they are for `read`.
            let Ok(target) = self.resolve(&path) else {
                continue;
            };
            entries.push(DirEntry {
                path,
                is_dir: target.is_dir(),
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }

    fn real_dir(&self, dir: &ResPath) -> Option<PathBuf> {
        self.resolve(dir).ok()
    }
}

/// An in-memory project, for tests and for the editor (files not saved yet).
#[derive(Debug, Clone, Default)]
pub struct MemoryVfs {
    files: BTreeMap<ResPath, Vec<u8>>,
}

impl MemoryVfs {
    pub fn new() -> Self {
        MemoryVfs::default()
    }

    /// Adds or replaces a file.
    pub fn insert(&mut self, path: ResPath, data: impl Into<Vec<u8>>) {
        self.files.insert(path, data.into());
    }

    /// Adds a file from a path text, for tests and fixtures.
    pub fn with_file(mut self, path: &str, data: impl Into<Vec<u8>>) -> Result<Self, ResPathError> {
        self.insert(ResPath::new(path)?, data);
        Ok(self)
    }

    fn is_dir(&self, dir: &ResPath) -> bool {
        dir.is_root()
            || self
                .files
                .keys()
                .any(|p| p.as_str().starts_with(&format!("{dir}/")))
    }
}

impl Vfs for MemoryVfs {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>> {
        self.files.get(path).cloned().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                t!(CoreVfsNotExist, path = path.as_str()),
            )
        })
    }

    fn exists(&self, path: &ResPath) -> bool {
        self.files.contains_key(path) || self.is_dir(path)
    }

    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        if !self.is_dir(dir) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                t!(CoreVfsNotDir, path = dir.as_str()),
            ));
        }
        let prefix = if dir.is_root() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut entries: BTreeMap<ResPath, bool> = BTreeMap::new();
        for path in self.files.keys() {
            let Some(rest) = path.as_str().strip_prefix(&prefix) else {
                continue;
            };
            let (name, is_dir) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            if let Ok(child) = dir.join(name) {
                *entries.entry(child).or_insert(false) |= is_dir;
            }
        }
        Ok(entries
            .into_iter()
            .map(|(path, is_dir)| DirEntry { path, is_dir })
            .collect())
    }
}

/// A project with some files replaced: the editor's unsaved texts over the project folder
/// (`docs/ARCHITECTURE.md` §13.2, `checkProject`). Overlay files win over the base; a file
/// only in the overlay (and its folders) appears in listings too.
pub struct OverlayVfs {
    base: Box<dyn Vfs>,
    files: BTreeMap<ResPath, Vec<u8>>,
}

impl OverlayVfs {
    pub fn new(base: Box<dyn Vfs>) -> Self {
        OverlayVfs {
            base,
            files: BTreeMap::new(),
        }
    }

    /// Adds or replaces a file of the overlay.
    pub fn insert(&mut self, path: ResPath, data: impl Into<Vec<u8>>) {
        self.files.insert(path, data.into());
    }

    fn overlay_has_dir(&self, dir: &ResPath) -> bool {
        let prefix = format!("{dir}/");
        self.files.keys().any(|p| p.as_str().starts_with(&prefix))
    }
}

impl Vfs for OverlayVfs {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>> {
        match self.files.get(path) {
            Some(data) => Ok(data.clone()),
            None => self.base.read(path),
        }
    }

    fn exists(&self, path: &ResPath) -> bool {
        self.files.contains_key(path) || self.overlay_has_dir(path) || self.base.exists(path)
    }

    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        let mut entries: BTreeMap<ResPath, bool> = BTreeMap::new();
        let base = self.base.list(dir);
        let base_ok = base.is_ok();
        for e in base.unwrap_or_default() {
            entries.insert(e.path, e.is_dir);
        }
        let prefix = if dir.is_root() {
            String::new()
        } else {
            format!("{dir}/")
        };
        for path in self.files.keys() {
            let Some(rest) = path.as_str().strip_prefix(&prefix) else {
                continue;
            };
            let (name, is_dir) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            if let Ok(child) = dir.join(name) {
                *entries.entry(child).or_insert(false) |= is_dir;
            }
        }
        if !base_ok && entries.is_empty() && !dir.is_root() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                t!(CoreVfsNotDir, path = dir.as_str()),
            ));
        }
        Ok(entries
            .into_iter()
            .map(|(path, is_dir)| DirEntry { path, is_dir })
            .collect())
    }

    fn real_dir(&self, dir: &ResPath) -> Option<PathBuf> {
        // Folders only in the overlay have no real place (and cannot loop).
        self.base.real_dir(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> ResPath {
        ResPath::new(s).unwrap()
    }

    #[test]
    fn normalization() {
        assert_eq!(p("a/./b//c/../d").as_str(), "a/b/d");
        assert_eq!(p("sprites/cat.png").as_str(), "sprites/cat.png");
        assert_eq!(p("a/..").as_str(), "");
        assert!(p("").is_root());
        assert_eq!(p("a/b/").as_str(), "a/b");
    }

    #[test]
    fn rejected_paths() {
        assert_eq!(ResPath::new("/etc/passwd"), Err(ResPathError::Absolute));
        assert_eq!(ResPath::new(".."), Err(ResPathError::EscapesRoot));
        assert_eq!(ResPath::new("a/../../b"), Err(ResPathError::EscapesRoot));
        assert_eq!(ResPath::new("a\\b"), Err(ResPathError::Backslash));
        assert_eq!(ResPath::new("a\0b"), Err(ResPathError::ControlChar));
    }

    #[test]
    fn parts() {
        let path = p("scenes/level1.mscn");
        assert_eq!(path.file_name(), "level1.mscn");
        assert_eq!(path.extension(), Some("mscn"));
        assert_eq!(path.parent(), Some(p("scenes")));
        assert_eq!(p("a").parent(), Some(ResPath::root()));
        assert_eq!(ResPath::root().parent(), None);
        assert_eq!(p(".hidden").extension(), None);
        assert_eq!(p("scenes").join("../main.mscn"), Ok(p("main.mscn")));
        assert_eq!(p("scenes").join("../../x"), Err(ResPathError::EscapesRoot));
    }

    #[test]
    fn memory_vfs() {
        let vfs = MemoryVfs::new()
            .with_file("main.mscn", "mscn 1")
            .unwrap()
            .with_file("sprites/a.png", [1u8, 2])
            .unwrap()
            .with_file("sprites/ui/b.png", [3u8])
            .unwrap();
        assert_eq!(vfs.read(&p("sprites/a.png")).unwrap(), vec![1, 2]);
        assert_eq!(vfs.read_to_string(&p("main.mscn")).unwrap(), "mscn 1");
        assert!(vfs.exists(&p("sprites")));
        assert!(!vfs.exists(&p("nope")));
        assert!(vfs.read(&p("nope")).is_err());
        let root = vfs.list(&ResPath::root()).unwrap();
        assert_eq!(
            root,
            vec![
                DirEntry {
                    path: p("main.mscn"),
                    is_dir: false
                },
                DirEntry {
                    path: p("sprites"),
                    is_dir: true
                },
            ]
        );
        let sprites = vfs.list(&p("sprites")).unwrap();
        assert_eq!(sprites.len(), 2);
        assert!(sprites[1].is_dir);
        assert!(vfs.list(&p("main.mscn")).is_err());
    }

    #[test]
    fn overlay_replaces_and_adds_files() {
        let base = MemoryVfs::new()
            .with_file("main.murka", "old")
            .unwrap()
            .with_file("sprites/cat.png", "png")
            .unwrap();
        let mut o = OverlayVfs::new(Box::new(base));
        o.insert(p("main.murka"), "new");
        o.insert(p("scripts/enemy.murka"), "class Enemy\nend\n");
        assert_eq!(o.read(&p("main.murka")).unwrap(), b"new");
        assert_eq!(o.read(&p("sprites/cat.png")).unwrap(), b"png");
        assert!(o.exists(&p("scripts")));
        assert!(o.exists(&p("scripts/enemy.murka")));
        assert!(!o.exists(&p("nope.murka")));
        let root: Vec<(String, bool)> = o
            .list(&ResPath::root())
            .unwrap()
            .into_iter()
            .map(|e| (e.path.to_string(), e.is_dir))
            .collect();
        assert_eq!(
            root,
            [
                ("main.murka".to_owned(), false),
                ("scripts".to_owned(), true),
                ("sprites".to_owned(), true)
            ]
        );
        assert_eq!(o.list(&p("scripts")).unwrap().len(), 1);
        assert!(o.list(&p("missing")).is_err());
    }

    #[test]
    fn overlay_edge_cases() {
        let base = MemoryVfs::new().with_file("a/b.txt", "b").unwrap();
        let mut o = OverlayVfs::new(Box::new(base));
        // The root always exists and lists, also when the base is empty.
        let empty = OverlayVfs::new(Box::new(MemoryVfs::new()));
        assert!(empty.list(&ResPath::root()).unwrap().is_empty());
        assert!(empty.read(&p("nope")).is_err());
        assert!(!empty.exists(&p("nope")));
        // Overlay file under an existing base folder merges into its listing.
        o.insert(p("a/c.txt"), "c");
        let names: Vec<String> = o
            .list(&p("a"))
            .unwrap()
            .into_iter()
            .map(|e| e.path.to_string())
            .collect();
        assert_eq!(names, ["a/b.txt", "a/c.txt"]);
        // Deep new folders: every level exists and lists the next one.
        o.insert(p("x/y/z.txt"), "z");
        assert!(o.exists(&p("x")) && o.exists(&p("x/y")));
        let x = o.list(&p("x")).unwrap();
        assert_eq!((x.len(), x[0].is_dir), (1, true));
        // A file is not a directory; reading a directory fails.
        assert!(o.list(&p("x/y/z.txt")).is_err());
        assert!(o.read(&p("x")).is_err());
        // Replacing twice keeps the last text; empty text is a real (empty) file.
        o.insert(p("a/b.txt"), "");
        assert_eq!(o.read(&p("a/b.txt")).unwrap(), b"");
        // A prefix that is only a name prefix is not a folder: "ab" vs "a".
        assert!(!o.exists(&p("a/b")));
        o.insert(p("ab.txt"), "1");
        assert_eq!(o.list(&p("a")).unwrap().len(), 2);
    }

    #[test]
    fn overlay_path_inputs_are_normalized_or_rejected_by_respath() {
        for bad in ["..", "../x", "a/../..", "/abs", "a\\b", "a\0b"] {
            assert!(ResPath::new(bad).is_err(), "{bad}");
        }
        let mut o = OverlayVfs::new(Box::new(MemoryVfs::new()));
        o.insert(p("./a//b/../c.txt"), "x");
        assert!(o.exists(&p("a/c.txt")));
        assert_eq!(o.read(&p("a/c.txt")).unwrap(), b"x");
    }
}
