//! Flat `key = value` documents with a header line: the project manifest (`mproj 1`) and,
//! later, save files (`msave 1`), `docs/mscn.md` §8.

use murka_i18n::t;
use std::collections::HashSet;

use murka_lang::token::TokenKind;
use murka_lang::{Diagnostic, SourceId};

use super::mscn::{PropertyDesc, header};
use super::syntax::{Cursor, Pos, write_assignment};
use crate::value::DataValue;

/// A parsed flat document.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatDoc {
    pub version: u32,
    /// Keys are plain names and unique.
    pub entries: Vec<PropertyDesc>,
}

impl FlatDoc {
    pub fn get(&self, key: &str) -> Option<&PropertyDesc> {
        self.entries.iter().find(|e| e.name == key)
    }
}

/// Parses `<header> <version>` followed by `key = value` lines.
pub fn parse_flat(
    source: SourceId,
    text: &str,
    header_word: &str,
    max_version: u32,
) -> Result<FlatDoc, Vec<Diagnostic>> {
    let mut c = Cursor::new(source, text)?;
    let version = header(&mut c, header_word, max_version).map_err(|d| vec![d])?;
    let mut entries: Vec<PropertyDesc> = Vec::new();
    // A set, so a file with very many keys (a save) is not O(n²) to read.
    let mut names: HashSet<String> = HashSet::new();
    let mut errors = Vec::new();
    while !c.at(&TokenKind::Eof) {
        let entry = (|| {
            let (name, span, _) = c.expect_name(&t!(SceneExpectSettingName))?;
            c.expect(&TokenKind::Assign)?;
            let (value, _) = c.value(None)?;
            c.expect_line_end()?;
            Ok::<_, Diagnostic>(PropertyDesc {
                name,
                value,
                pos: Pos(span),
            })
        })();
        match entry {
            Ok(e) => {
                if !names.insert(e.name.clone()) {
                    errors.push(c.error(e.pos.0, t!(SceneFlatDuplicateSetting, name = &e.name)));
                }
                entries.push(e);
            }
            Err(d) => {
                errors.push(d);
                return Err(errors);
            }
        }
    }
    if errors.is_empty() {
        Ok(FlatDoc { version, entries })
    } else {
        Err(errors)
    }
}

/// Writes a flat document: header, blank line, one `key = value` line per entry.
pub fn write_flat(header_word: &str, version: u32, entries: &[(String, DataValue)]) -> String {
    let mut out = format!("{header_word} {version}\n\n");
    for (key, value) in entries {
        write_assignment(key, value, 0, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_write() {
        let text = "# comment\nmsave 1\n\nscore = 10\nname = \"Murka\"\nlist = [1,\n  2]\n";
        let doc = parse_flat(SourceId(0), text, "msave", 1).unwrap();
        assert_eq!(doc.version, 1);
        assert_eq!(doc.get("score").unwrap().value, DataValue::Int(10));
        assert_eq!(doc.get("list").unwrap().pos.line(), 6);
        let entries: Vec<(String, DataValue)> = doc
            .entries
            .iter()
            .map(|e| (e.name.clone(), e.value.clone()))
            .collect();
        let written = write_flat("msave", 1, &entries);
        assert_eq!(
            written,
            "msave 1\n\nscore = 10\nname = \"Murka\"\nlist = [1, 2]\n"
        );
        assert_eq!(parse_flat(SourceId(0), &written, "msave", 1).unwrap(), doc);
    }

    #[test]
    fn errors() {
        let err = |t: &str| parse_flat(SourceId(0), t, "mproj", 1).unwrap_err()[0].clone();
        let d = err("mscn 1\n");
        assert!(
            d.message.contains("expected the header 'mproj 1'"),
            "{}",
            d.message
        );
        let d = err("mproj 2\n");
        assert!(d.message.contains("newer engine"));
        assert_eq!((d.loc.line, d.loc.col), (1, 7));
        let d = err("mproj 1\na = 1\na = 2\n");
        assert!(d.message.contains("duplicate setting 'a'"));
        assert_eq!(d.loc.line, 3);
        let d = err("mproj 1\na = $x\n");
        assert!(d.message.contains("only allowed in .mscn"));
        let d = err("mproj 1\na = 1 2\n");
        assert_eq!(d.message, "expected end of line, found integer");
        assert_eq!((d.loc.line, d.loc.col), (2, 7));
    }
}
