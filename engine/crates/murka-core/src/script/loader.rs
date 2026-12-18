//! MurkaPL sources from the project's [`Vfs`].

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use murka_lang::SourceLoader;

use crate::vfs::{ResPath, Vfs};

/// Limits of the project listing (a project is a folder the user made; keep a mistake cheap).
const MAX_LISTED_FILES: usize = 10_000;
const MAX_LIST_DEPTH: usize = 32;
/// Most directory entries looked at, matching or not: a second guard (for a VFS without
/// [`Vfs::real_dir`]) against folders that repeat without end.
const MAX_VISITED_ENTRIES: usize = 100_000;

/// Reads module sources (project-relative paths) through the project's VFS. Diagnostics
/// name files by their project-relative path.
pub struct VfsLoader {
    vfs: Rc<dyn Vfs>,
}

impl VfsLoader {
    pub fn new(vfs: Rc<dyn Vfs>) -> Self {
        VfsLoader { vfs }
    }
}

/// Every file under `dir` whose extension is one of `extensions`, sorted. Hidden entries
/// (`.murka/`, editor data) are skipped.
pub(crate) fn list_files(vfs: &dyn Vfs, extensions: &[&str]) -> Vec<ResPath> {
    walk_files(vfs, Some(extensions))
}

/// Every visible file of the project, sorted (the same limits as [`list_files`]).
pub(crate) fn list_all_files(vfs: &dyn Vfs) -> Vec<ResPath> {
    walk_files(vfs, None)
}

fn walk_files(vfs: &dyn Vfs, extensions: Option<&[&str]>) -> Vec<ResPath> {
    let mut walk = Walk {
        vfs,
        extensions,
        out: Vec::new(),
        budget: MAX_VISITED_ENTRIES,
        seen: HashSet::new(),
    };
    walk.dir(&ResPath::root(), 0);
    let mut out = walk.out;
    out.sort();
    out
}

struct Walk<'a> {
    vfs: &'a dyn Vfs,
    /// `None`: every file.
    extensions: Option<&'a [&'a str]>,
    out: Vec<ResPath>,
    /// Entries that may still be looked at.
    budget: usize,
    /// Real directories listed so far ([`Vfs::real_dir`]): one reached again through a
    /// symlink is skipped, so loops end at once.
    seen: HashSet<PathBuf>,
}

impl Walk<'_> {
    fn dir(&mut self, dir: &ResPath, depth: usize) {
        if self.budget == 0 {
            return;
        }
        if let Some(real) = self.vfs.real_dir(dir) {
            if !self.seen.insert(real) {
                return;
            }
        }
        let Ok(entries) = self.vfs.list(dir) else {
            return;
        };
        for entry in entries {
            if self.out.len() >= MAX_LISTED_FILES || self.budget == 0 {
                return;
            }
            self.budget -= 1;
            if entry.path.file_name().starts_with('.') {
                continue;
            }
            if entry.is_dir {
                if depth < MAX_LIST_DEPTH {
                    self.dir(&entry.path, depth + 1);
                }
            } else if self
                .extensions
                .is_none_or(|wanted| entry.path.extension().is_some_and(|e| wanted.contains(&e)))
            {
                self.out.push(entry.path);
            }
        }
    }
}

impl SourceLoader for VfsLoader {
    fn load(&mut self, path: &str) -> Result<String, String> {
        let path = ResPath::new(path).map_err(|e| e.to_string())?;
        self.vfs.read_to_string(&path).map_err(|e| e.to_string())
    }

    fn exists(&mut self, path: &str) -> bool {
        ResPath::new(path).is_ok_and(|p| self.vfs.exists(&p))
    }

    fn display_name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn list(&mut self) -> Vec<String> {
        list_files(self.vfs.as_ref(), &["murka", "mpl"])
            .into_iter()
            .map(|p| p.as_str().to_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::MemoryVfs;

    #[test]
    fn lists_and_loads_scripts() {
        let vfs = MemoryVfs::new()
            .with_file("main.murka", "print(1)")
            .unwrap()
            .with_file("scripts/enemy.mpl", "")
            .unwrap()
            .with_file("scenes/a.mscn", "")
            .unwrap()
            .with_file(".murka/cache.murka", "")
            .unwrap();
        let mut loader = VfsLoader::new(Rc::new(vfs));
        assert_eq!(loader.list(), vec!["main.murka", "scripts/enemy.mpl"]);
        assert_eq!(loader.load("main.murka").unwrap(), "print(1)");
        assert!(loader.load("nope.murka").is_err());
        assert!(loader.load("../x.murka").is_err());
        assert!(loader.exists("scripts/enemy.mpl"));
        assert_eq!(loader.display_name("a/b.murka"), "a/b.murka");
    }
}
