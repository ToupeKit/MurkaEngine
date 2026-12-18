//! Save data (`docs/engine-api.md` §14, `docs/ARCHITECTURE.md` §12): a key → value store
//! kept in memory, loaded lazily from `<save_dir>/save.msav` and written at the end of a
//! frame after a change (temporary file, `fsync`, rename, so a crash never leaves half a
//! file). Without a save directory the values live only while the game runs. A damaged
//! file is not lost: before the first new write it is renamed to `save.msav.broken-<n>`.

use murka_i18n::t;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use murka_lang::SourceId;

use crate::format::parse_flat;
use crate::format::syntax::{name_or_quoted, write_value};
use crate::value::DataValue;

/// The save file inside the save directory.
pub(crate) const SAVE_FILE: &str = "save.msav";
const HEADER: &str = "msave";
const VERSION: u32 = 1;

#[derive(Default)]
pub(crate) struct SaveStore {
    dir: Option<PathBuf>,
    /// `None` until the file was read.
    values: Option<Vec<(String, DataValue)>>,
    dirty: bool,
    /// A problem reading the file (logged once; the game starts with no saves).
    pub(crate) load_error: Option<String>,
    /// The file was damaged: where it goes before the first new write replaces it.
    backup: Option<PathBuf>,
}

impl SaveStore {
    pub(crate) fn new(dir: Option<PathBuf>) -> Self {
        SaveStore {
            dir,
            ..SaveStore::default()
        }
    }

    fn values(&mut self) -> &mut Vec<(String, DataValue)> {
        if self.values.is_none() {
            let (values, error) = self.read_file();
            self.load_error = error;
            self.values = Some(values);
        }
        self.values.get_or_insert_with(Vec::new)
    }

    fn read_file(&mut self) -> (Vec<(String, DataValue)>, Option<String>) {
        let Some(dir) = &self.dir else {
            return (Vec::new(), None);
        };
        let path = dir.join(SAVE_FILE);
        let problem = match fs::read_to_string(&path) {
            Ok(text) => match parse_flat(SourceId(0), &text, HEADER, VERSION) {
                Ok(doc) => {
                    return (
                        doc.entries.into_iter().map(|e| (e.name, e.value)).collect(),
                        None,
                    );
                }
                Err(d) => d
                    .first()
                    .map(|d| format!("{}:{}: {}", d.loc.line, d.loc.col, d.message))
                    .unwrap_or_default(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
            // Not UTF-8 text: damaged like a syntax error.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => e.to_string(),
            Err(e) => return (Vec::new(), Some(format!("{}: {e}", path.display()))),
        };
        let backup = free_backup_path(dir);
        let message = t!(
            CoreSaveDamaged,
            path = path.display().to_string(),
            problem = problem,
            backup = backup.display().to_string()
        );
        self.backup = Some(backup);
        (Vec::new(), Some(message))
    }

    pub(crate) fn get(&mut self, key: &str) -> Option<DataValue> {
        self.values()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    pub(crate) fn set(&mut self, key: &str, value: DataValue) {
        let values = self.values();
        match values.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => values.push((key.to_owned(), value)),
        }
        self.dirty = true;
    }

    pub(crate) fn delete(&mut self, key: &str) {
        let values = self.values();
        let before = values.len();
        values.retain(|(k, _)| k != key);
        if values.len() != before {
            self.dirty = true;
        }
    }

    /// Writes the file if something changed and there is a save directory.
    pub(crate) fn flush(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        self.dirty = false;
        let (Some(dir), Some(values)) = (&self.dir, &self.values) else {
            return Ok(());
        };
        // Keys are any text (`save.data("best.score", 1)`): quoted unless they are plain
        // names, so a dot never reads back as something else.
        let mut text = format!("{HEADER} {VERSION}\n\n");
        for (key, value) in values {
            let prefix = format!("{} = ", name_or_quoted(key));
            text.push_str(&prefix);
            write_value(value, 0, prefix.chars().count(), &mut text);
            text.push('\n');
        }
        // The damaged file is renamed, never overwritten; if that fails nothing is written.
        if let Some(backup) = &self.backup {
            let path = dir.join(SAVE_FILE);
            if path.is_file() {
                fs::rename(&path, backup).map_err(|e| {
                    t!(
                        CoreSaveCannotKeepDamaged,
                        path = path.display().to_string(),
                        backup = backup.display().to_string(),
                        error = e.to_string()
                    )
                })?;
            }
            self.backup = None;
        }
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(dir)?;
            let tmp = dir.join(format!("{SAVE_FILE}.tmp"));
            let mut file = fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&tmp, dir.join(SAVE_FILE))
        };
        write().map_err(|e| {
            t!(
                CoreSaveCannotWrite,
                dir = dir.display().to_string(),
                error = e.to_string()
            )
        })
    }
}

/// `save.msav.broken-<n>` with the first `n` (from 1) that is not taken yet.
fn free_backup_path(dir: &std::path::Path) -> PathBuf {
    let mut n: u32 = 1;
    loop {
        let path = dir.join(format!("{SAVE_FILE}.broken-{n}"));
        if n == u32::MAX || fs::symlink_metadata(&path).is_err() {
            return path;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_only() {
        let mut s = SaveStore::new(None);
        assert_eq!(s.get("a"), None);
        s.set("a", DataValue::Int(1));
        s.set("a", DataValue::Int(2));
        assert_eq!(s.get("a"), Some(DataValue::Int(2)));
        s.delete("a");
        assert_eq!(s.get("a"), None);
        assert!(s.flush().is_ok());
    }

    #[test]
    fn file_round_trip() {
        let dir = std::env::temp_dir().join(format!("murka-save-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut s = SaveStore::new(Some(dir.clone()));
        s.set("score", DataValue::Int(10));
        s.set("best.time", DataValue::Float(1.5));
        s.set(
            "names",
            DataValue::List(vec![DataValue::Str("a".into()), DataValue::Nil]),
        );
        s.flush().unwrap();
        let mut again = SaveStore::new(Some(dir.clone()));
        assert_eq!(again.get("score"), Some(DataValue::Int(10)));
        assert_eq!(again.get("best.time"), Some(DataValue::Float(1.5)));
        assert_eq!(
            again.get("names"),
            Some(DataValue::List(vec![
                DataValue::Str("a".into()),
                DataValue::Nil
            ]))
        );
        fs::write(dir.join(SAVE_FILE), "garbage").unwrap();
        let mut broken = SaveStore::new(Some(dir.clone()));
        assert_eq!(broken.get("score"), None);
        assert!(broken.load_error.as_deref().unwrap().contains("damaged"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cyrillic_keys_are_written_quoted_and_read_back() {
        // docs/m16.md §3.5: writers keep ASCII bare names so 1.0 players and the editor's
        // data reader can read the file; the reader also takes bare Cyrillic keys.
        let dir = std::env::temp_dir().join(format!("murka-save-cyr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut s = SaveStore::new(Some(dir.clone()));
        s.set("рекорд", DataValue::Int(7));
        s.set(
            "їжак",
            DataValue::Map(vec![("ґанок".into(), DataValue::Int(1))]),
        );
        s.set("score", DataValue::Int(3));
        s.flush().unwrap();
        let text = fs::read_to_string(dir.join(SAVE_FILE)).unwrap();
        assert!(text.contains("\n\"рекорд\" = 7\n"), "{text}");
        assert!(text.contains("\"їжак\" = {\"ґанок\": 1}"), "{text}");
        assert!(text.contains("\nscore = 3\n"), "{text}");
        let mut again = SaveStore::new(Some(dir.clone()));
        assert_eq!(again.get("рекорд"), Some(DataValue::Int(7)));
        assert_eq!(
            again.get("їжак"),
            Some(DataValue::Map(vec![("ґанок".into(), DataValue::Int(1))]))
        );
        // A hand-written file with bare keys reads the same.
        fs::write(
            dir.join(SAVE_FILE),
            text.replace("\"рекорд\"", "рекорд")
                .replace("\"ґанок\"", "ґанок"),
        )
        .unwrap();
        let mut bare = SaveStore::new(Some(dir.clone()));
        assert_eq!(bare.get("рекорд"), Some(DataValue::Int(7)));
        assert_eq!(
            bare.get("їжак"),
            Some(DataValue::Map(vec![("ґанок".into(), DataValue::Int(1))]))
        );
        assert!(bare.load_error.is_none(), "{:?}", bare.load_error);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odd_keys_and_extreme_values_read_back() {
        // A value the game could save must never make the next start see a damaged file
        // (that would move every save aside).
        let dir = std::env::temp_dir().join(format!("murka-save-odd-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut s = SaveStore::new(Some(dir.clone()));
        let values = [
            ("", DataValue::Int(i64::MIN)),
            ("end", DataValue::Int(i64::MAX)),
            ("a\nb\t\"c\"\\\0\u{7}\u{2028}", DataValue::Float(-0.0)),
            ("ключ.1", DataValue::Float(f64::MAX)),
            ("tiny", DataValue::Float(f64::MIN_POSITIVE / 2.0)),
            (
                "map",
                DataValue::Map(vec![
                    ("".into(), DataValue::Str("\u{0}\r".into())),
                    ("nil".into(), DataValue::Nil),
                ]),
            ),
        ];
        for (k, v) in &values {
            s.set(k, v.clone());
        }
        s.flush().unwrap();
        let mut again = SaveStore::new(Some(dir.clone()));
        for (k, v) in &values {
            assert_eq!(again.get(k).as_ref(), Some(v), "{k:?}");
        }
        assert!(again.load_error.is_none(), "{:?}", again.load_error);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn damaged_file_is_kept_before_the_first_write() {
        let dir = std::env::temp_dir().join(format!("murka-save-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(SAVE_FILE), "msave 1\nbest = 99\nbad = [1,\n").unwrap();
        fs::write(dir.join(format!("{SAVE_FILE}.broken-1")), "older").unwrap();
        let mut s = SaveStore::new(Some(dir.clone()));
        assert_eq!(s.get("best"), None);
        let warning = s.load_error.clone().unwrap();
        assert!(warning.contains("save.msav.broken-2"), "{warning}");
        // Reading alone keeps the file as it is.
        assert!(!dir.join(format!("{SAVE_FILE}.broken-2")).exists());
        s.set("new", DataValue::Int(1));
        s.flush().unwrap();
        let kept = fs::read_to_string(dir.join(format!("{SAVE_FILE}.broken-2"))).unwrap();
        assert!(kept.contains("best = 99"));
        assert_eq!(
            fs::read_to_string(dir.join(format!("{SAVE_FILE}.broken-1"))).unwrap(),
            "older"
        );
        // The second write only replaces the new file.
        s.set("new", DataValue::Int(2));
        s.flush().unwrap();
        assert!(!dir.join(format!("{SAVE_FILE}.broken-3")).exists());
        let mut again = SaveStore::new(Some(dir.clone()));
        assert_eq!(again.get("new"), Some(DataValue::Int(2)));
        assert!(again.load_error.is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
