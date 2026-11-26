//! MurkaPL sources from the project's [`Vfs`].

use std::rc::Rc;

use murka_lang::SourceLoader;

use crate::vfs::{ResPath, Vfs};

/// Limits of the project listing (a project is a folder the user made; keep a mistake cheap).
const MAX_LISTED_FILES: usize = 10_000;
const MAX_LIST_DEPTH: usize = 32;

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
    let mut out = Vec::new();
    walk(vfs, &ResPath::root(), 0, extensions, &mut out);
    out.sort();
    out
}

fn walk(vfs: &dyn Vfs, dir: &ResPath, depth: usize, extensions: &[&str], out: &mut Vec<ResPath>) {
    let Ok(entries) = vfs.list(dir) else {
        return;
    };
    for entry in entries {
        if out.len() >= MAX_LISTED_FILES {
            return;
        }
        if entry.path.file_name().starts_with('.') {
            continue;
        }
        if entry.is_dir {
            if depth < MAX_LIST_DEPTH {
                walk(vfs, &entry.path, depth + 1, extensions, out);
            }
        } else if entry
            .path
            .extension()
            .is_some_and(|e| extensions.contains(&e))
        {
            out.push(entry.path);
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
