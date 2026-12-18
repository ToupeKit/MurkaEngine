//! `ApkAssetVfs` (`docs/ARCHITECTURE.md` §11.1): the project files of an exported game,
//! read from the APK's `assets/game/` folder.
//!
//! `AAssetDir` of the NDK lists only the files of one folder, never its subfolders, so the
//! VFS cannot discover the project's tree by itself. The tool that packs the game (the Gradle
//! build of the player now, the editor's export later) writes an index next to the folder,
//! `assets/game.index`:
//!
//! ```text
//! murka-index 1
//! main.murka
//! sprites/cat.png
//! ```
//!
//! The first line is the format header, optionally followed by ` lang=ru` or ` lang=uk`: the
//! language of the engine's messages in the exported game, the editor's language at export
//! time (docs/m15.1.md §10.2, answer 99c); words of the form `key=value` the engine does not
//! know are skipped. Every other non-empty line is one file, relative to
//! `game/`, with `/` separators. Folders are implied by the files' paths. `exists` and `list`
//! answer from the index; `read` opens the asset (a file missing from the index is reported
//! as missing even if the APK has it, so the index is the single source of truth).
//!
//! The engine's own files are next to the game, in `assets/engine/` (copied from
//! `engine/assets/` by the Gradle build of `player-core`): the default font
//! [`DEFAULT_FONT_ASSET`] with its license `engine/fonts/OFL.txt`.

use std::collections::BTreeSet;
use std::io;

use murka_core::vfs::DirEntry;
use murka_core::{FontData, ResPath, Vfs};

/// The folder of the game inside `assets/`.
pub const GAME_DIR: &str = "game";
/// The index file inside `assets/`.
pub const INDEX_FILE: &str = "game.index";
const INDEX_HEADER: &str = "murka-index 1";
/// The default font inside `assets/` (`docs/ARCHITECTURE.md` §7.4).
pub const DEFAULT_FONT_ASSET: &str = "engine/fonts/NotoSans-Regular.ttf";

/// The default font from the APK, or why it is missing (texts are then not drawn).
pub fn read_default_font(source: &impl AssetSource) -> Result<FontData, String> {
    source
        .read(DEFAULT_FONT_ASSET)
        .map(FontData::from)
        .map_err(|e| format!("cannot read assets/{DEFAULT_FONT_ASSET}: {e}"))
}

/// Reads one asset by its path inside `assets/` (the `AAssetManager` on Android).
pub trait AssetSource {
    fn read(&self, asset_path: &str) -> io::Result<Vec<u8>>;
}

/// The set of files of a packed project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetIndex {
    files: BTreeSet<ResPath>,
    /// `lang=` of the header; `None` when absent (English) or not a known language.
    lang: Option<murka_i18n::Lang>,
}

impl AssetIndex {
    /// Parses `game.index`. Lines that are not valid project paths are an error: the packer
    /// wrote something the engine could not open.
    pub fn parse(text: &str) -> Result<AssetIndex, String> {
        let mut lines = text.lines();
        let first = lines.next().map(str::trim).unwrap_or("");
        let options = first
            .strip_prefix(INDEX_HEADER)
            .filter(|rest| rest.is_empty() || rest.starts_with(' '));
        let Some(options) = options else {
            return Err(format!(
                "{INDEX_FILE}: expected '{INDEX_HEADER}' on the first line, found {first:?}"
            ));
        };
        let mut lang = None;
        for word in options.split_whitespace() {
            if let Some(code) = word.strip_prefix("lang=") {
                lang = murka_i18n::Lang::from_code(code);
            }
        }
        let mut files = BTreeSet::new();
        for (n, line) in lines.enumerate() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            let path =
                ResPath::new(line).map_err(|e| format!("{INDEX_FILE}:{}: '{line}': {e}", n + 2))?;
            if path.is_root() {
                return Err(format!("{INDEX_FILE}:{}: empty path", n + 2));
            }
            files.insert(path);
        }
        Ok(AssetIndex { files, lang })
    }

    /// The language of the game's messages chosen at export (`lang=` of the header).
    pub fn lang(&self) -> Option<murka_i18n::Lang> {
        self.lang
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn contains_file(&self, path: &ResPath) -> bool {
        self.files.contains(path)
    }

    pub fn is_dir(&self, dir: &ResPath) -> bool {
        if dir.is_root() {
            return true;
        }
        let prefix = format!("{dir}/");
        self.files.iter().any(|p| p.as_str().starts_with(&prefix))
    }

    /// The direct children of `dir`, sorted by path.
    pub fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        if !self.is_dir(dir) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("'{dir}' is not a directory"),
            ));
        }
        let prefix = if dir.is_root() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut entries: Vec<DirEntry> = Vec::new();
        for path in &self.files {
            let Some(rest) = path.as_str().strip_prefix(&prefix) else {
                continue;
            };
            let (name, is_dir) = match rest.split_once('/') {
                Some((name, _)) => (name, true),
                None => (rest, false),
            };
            let Ok(child) = dir.join(name) else { continue };
            match entries.iter_mut().find(|e| e.path == child) {
                Some(e) => e.is_dir |= is_dir,
                None => entries.push(DirEntry {
                    path: child,
                    is_dir,
                }),
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }
}

/// The game packed in the APK's assets.
pub struct ApkAssetVfs<S> {
    source: S,
    index: AssetIndex,
}

impl<S: AssetSource> ApkAssetVfs<S> {
    /// Reads `assets/game.index` through `source`.
    pub fn open(source: S) -> Result<Self, String> {
        let bytes = source.read(INDEX_FILE).map_err(|e| {
            format!("cannot read assets/{INDEX_FILE} (the APK has no packed game?): {e}")
        })?;
        let text = String::from_utf8(bytes)
            .map_err(|_| format!("assets/{INDEX_FILE} is not UTF-8 text"))?;
        let index = AssetIndex::parse(&text)?;
        Ok(ApkAssetVfs { source, index })
    }

    pub fn index(&self) -> &AssetIndex {
        &self.index
    }
}

impl<S: AssetSource> Vfs for ApkAssetVfs<S> {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>> {
        if !self.index.contains_file(path) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("'{path}' does not exist"),
            ));
        }
        self.source.read(&format!("{GAME_DIR}/{path}"))
    }

    fn exists(&self, path: &ResPath) -> bool {
        self.index.contains_file(path) || self.index.is_dir(path)
    }

    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>> {
        self.index.list(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FakeAssets(HashMap<String, Vec<u8>>);

    impl AssetSource for FakeAssets {
        fn read(&self, asset_path: &str) -> io::Result<Vec<u8>> {
            self.0
                .get(asset_path)
                .cloned()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, asset_path.to_owned()))
        }
    }

    fn p(s: &str) -> ResPath {
        ResPath::new(s).unwrap()
    }

    fn vfs() -> ApkAssetVfs<FakeAssets> {
        let mut files = HashMap::new();
        files.insert(
            "game.index".to_owned(),
            b"murka-index 1\nproject.mproj\nmain.murka\r\n\nsprites/cat.png\nsprites/ui/btn.png\nscripts/a.mpl\n".to_vec(),
        );
        files.insert("game/main.murka".to_owned(), b"print(1)\n".to_vec());
        files.insert("game/sprites/cat.png".to_owned(), vec![1, 2, 3]);
        // In the APK but not in the index: invisible.
        files.insert("game/secret.txt".to_owned(), b"x".to_vec());
        ApkAssetVfs::open(FakeAssets(files)).unwrap()
    }

    #[test]
    fn reads_and_lists_from_the_index() {
        let v = vfs();
        assert_eq!(v.index().len(), 5);
        assert_eq!(v.read(&p("main.murka")).unwrap(), b"print(1)\n");
        assert_eq!(v.read(&p("sprites/cat.png")).unwrap(), vec![1, 2, 3]);
        assert_eq!(
            v.read(&p("secret.txt")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        // Indexed but missing from the APK: the asset manager's error.
        assert!(v.read(&p("project.mproj")).is_err());
        assert!(v.exists(&p("sprites")) && v.exists(&p("sprites/ui")));
        assert!(v.exists(&p("")) && !v.exists(&p("sprite")) && !v.exists(&p("nope")));
        let root: Vec<(String, bool)> = v
            .list(&ResPath::root())
            .unwrap()
            .into_iter()
            .map(|e| (e.path.to_string(), e.is_dir))
            .collect();
        assert_eq!(
            root,
            [
                ("main.murka".to_owned(), false),
                ("project.mproj".to_owned(), false),
                ("scripts".to_owned(), true),
                ("sprites".to_owned(), true),
            ]
        );
        let sprites = v.list(&p("sprites")).unwrap();
        assert_eq!(sprites.len(), 2);
        assert!(sprites[1].is_dir && sprites[1].path == p("sprites/ui"));
        assert!(v.list(&p("main.murka")).is_err());
    }

    #[test]
    fn the_default_font_is_read_from_the_engine_folder() {
        let mut files = HashMap::new();
        files.insert(DEFAULT_FONT_ASSET.to_owned(), vec![0, 1, 0, 0]);
        let font = read_default_font(&FakeAssets(files)).unwrap();
        assert_eq!(font.bytes(), &[0, 1, 0, 0]);
        let e = read_default_font(&FakeAssets(HashMap::new())).unwrap_err();
        assert!(e.contains("engine/fonts/NotoSans-Regular.ttf"), "{e}");
    }

    #[test]
    fn bad_indexes_are_errors() {
        assert!(AssetIndex::parse("").is_err());
        assert!(AssetIndex::parse("murka-index 2\na\n").is_err());
        assert!(AssetIndex::parse("murka-index 1\n../escape\n").is_err());
        assert!(AssetIndex::parse("murka-index 1\n/abs\n").is_err());
        assert!(AssetIndex::parse("murka-index 1\n").unwrap().is_empty());
        assert!(AssetIndex::parse("murka-index 10\na\n").is_err());
        let no_index = ApkAssetVfs::open(FakeAssets(HashMap::new()));
        assert!(no_index.err().unwrap().contains("game.index"));
    }

    #[test]
    fn the_header_may_name_the_language() {
        use murka_i18n::Lang;
        let lang = |text: &str| AssetIndex::parse(text).unwrap().lang();
        assert_eq!(lang("murka-index 1\na\n"), None);
        assert_eq!(lang("murka-index 1 lang=ru\na\n"), Some(Lang::Ru));
        assert_eq!(lang("murka-index 1 future=1 lang=uk\na\n"), Some(Lang::Uk));
        // A language this engine does not know: English.
        assert_eq!(lang("murka-index 1 lang=de\na\n"), None);
        assert_eq!(
            AssetIndex::parse("murka-index 1 lang=ru\na\n")
                .unwrap()
                .len(),
            1
        );
    }

    /// M16 part 3S (docs/m16.md §3S): the editor's export of a project with Cyrillic and
    /// Ukrainian scene and file names, then the exported game run headless through the
    /// player's `ApkAssetVfs` over the APK's entries (as `AAssetManager` opens them, by their
    /// UTF-8 names): imports, pictures, sounds, collision files and `scene.switch` find them.
    #[test]
    fn an_exported_cyrillic_game_runs_from_its_apk() {
        use crate::export::{keystore_create_json, run_export_json};
        use murka_export::{Progress, Zeroizing};
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir =
            std::env::temp_dir().join(format!("murka_android_cyrillic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("libs/arm64-v8a")).unwrap();
        std::fs::write(dir.join("libs/arm64-v8a/libmurka.so"), b"\x7fELF0123456789").unwrap();
        let key = dir.join("keys/k.p12");
        assert!(keystore_create_json(&key, "secret1", "game", "Test", 30).contains("\"ok\":true"));
        let quote = |p: &Path| murka_core::format::syntax::quote(&p.to_string_lossy());
        let request = format!(
            "mexport 1\n\nproject = {}\ntemplate = {}\nlibs = [{}]\nabis = [\"arm64-v8a\"]\n\
             key = {}\noutputDir = {}\ndefaultKey = true\n",
            quote(&root.join("../../tests/projects/cyrillic")),
            quote(&root.join("../murka-export/tests/fixtures/template.zip")),
            quote(&dir.join("libs")),
            quote(&key),
            quote(&dir.join("out")),
        );
        let answer = run_export_json(
            &Progress::new(),
            &request,
            Zeroizing::new("secret1".into()),
            None,
        );
        assert!(answer.starts_with("{\"ok\":true,\"output\":"), "{answer}");
        // The APK file is named after the game, letters kept.
        let apk = std::fs::read_dir(dir.join("out"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == "apk"))
            .unwrap();
        assert!(
            apk.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Кириллица-"),
            "{apk:?}"
        );

        let mut zip =
            murka_export::zip::ZipArchive::new(std::fs::File::open(&apk).unwrap()).unwrap();
        let entries: Vec<_> = zip.entries().to_vec();
        let mut assets = HashMap::new();
        for e in entries {
            if let Some(name) = e.name.strip_prefix("assets/") {
                assets.insert(name.to_owned(), zip.read(&e, 1 << 24).unwrap());
            }
        }
        let vfs = ApkAssetVfs::open(FakeAssets(assets)).unwrap();
        assert!(vfs.exists(&murka_core::ResPath::new("картинки/миска.png").unwrap()));
        let mut game =
            murka_core::Game::open(Box::new(vfs), murka_core::GameConfig::default()).unwrap();
        let out = murka_lang::BufferSink::new();
        game.set_output(Box::new(out.clone()));
        game.start().unwrap();
        for _ in 0..60 {
            if game.exit_requested() {
                break;
            }
            if let Err(e) = game.frame(1.0 / 60.0) {
                panic!("{}", e.render());
            }
        }
        assert_eq!(
            out.take(),
            "привет, мир\nспільне\nуровень 1 готов\nрівень 2, їжак x = 100.0\n"
        );
        assert_eq!(game.world().current_scene().unwrap().name, "Рівень2");
        assert!(game.exit_requested());
        assert_eq!(game.error_count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
