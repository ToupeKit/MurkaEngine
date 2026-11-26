//! Save data (`docs/engine-api.md` §14, `docs/ARCHITECTURE.md` §12): a key → value store
//! kept in memory, loaded lazily from `<save_dir>/save.msav` and written at the end of a
//! frame after a change (temporary file, `fsync`, rename, so a crash never leaves half a
//! file). Without a save directory the values live only while the game runs.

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

    fn read_file(&self) -> (Vec<(String, DataValue)>, Option<String>) {
        let Some(dir) = &self.dir else {
            return (Vec::new(), None);
        };
        let path = dir.join(SAVE_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
            Err(e) => return (Vec::new(), Some(format!("{}: {e}", path.display()))),
        };
        match parse_flat(SourceId(0), &text, HEADER, VERSION) {
            Ok(doc) => (
                doc.entries.into_iter().map(|e| (e.name, e.value)).collect(),
                None,
            ),
            Err(d) => {
                let first = d
                    .first()
                    .map(|d| format!("{}:{}: {}", d.loc.line, d.loc.col, d.message))
                    .unwrap_or_default();
                (
                    Vec::new(),
                    Some(format!(
                        "{}: the save file is damaged ({first}); starting without saves",
                        path.display()
                    )),
                )
            }
        }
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
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(dir)?;
            let tmp = dir.join(format!("{SAVE_FILE}.tmp"));
            let mut file = fs::File::create(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&tmp, dir.join(SAVE_FILE))
        };
        write().map_err(|e| format!("cannot write the save file in {}: {e}", dir.display()))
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
}
