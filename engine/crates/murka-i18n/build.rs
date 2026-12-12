//! Generates the message catalogue from `locales/{en,ru,uk}/*.txt` (docs/m15.1.md §10.2): the
//! `Msg` enum (one variant per English key) and the texts of every language as static tables
//! of pre-parsed segments, so nothing is parsed at run time.
//!
//! File format: one `key = text` per line; blank lines and lines starting with `#` are
//! skipped. In a text: `{name}` is a placeholder, `{name|form|form...}` a plural chosen by the
//! integer `name` (English: one, other; Russian and Ukrainian: one, few, many), `{{` and `}}`
//! are literal braces, `\n`, `\t` and `\\` are escapes.
//!
//! Errors (the build fails with `file:line: ...`): a malformed line or text, a key that does
//! not start with its file's name (`lang.` in `lang.txt`), a key twice, a Russian or Ukrainian
//! key that English does not have or that sits in another file, other placeholder names than
//! the English text, a wrong number of plural forms. A missing Russian or Ukrainian text falls
//! back to English, unless the `strict` feature is on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// The languages: folder name, generated table name, number of plural forms.
const LANGS: [(&str, &str, usize); 3] = [("en", "EN", 2), ("ru", "RU", 3), ("uk", "UK", 3)];

enum Seg {
    Text(String),
    Arg(String),
    Plural(String, Vec<String>),
}

struct Entry {
    key: String,
    /// The file name without `.txt` (`lang`).
    area: String,
    /// `locales/<lang>/<file>:<line>` for error messages.
    origin: String,
    raw: String,
    segs: Vec<Seg>,
}

impl Entry {
    fn placeholders(&self) -> BTreeSet<&str> {
        self.segs
            .iter()
            .filter_map(|s| match s {
                Seg::Text(_) => None,
                Seg::Arg(n) | Seg::Plural(n, _) => Some(n.as_str()),
            })
            .collect()
    }
}

fn main() {
    let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        fail(&["CARGO_MANIFEST_DIR is not set".to_owned()]);
    };
    let Some(out_dir) = std::env::var_os("OUT_DIR") else {
        fail(&["OUT_DIR is not set".to_owned()]);
    };
    let locales = PathBuf::from(manifest_dir).join("locales");
    println!("cargo:rerun-if-changed=locales");
    let strict = std::env::var_os("CARGO_FEATURE_STRICT").is_some();
    match generate(&locales, strict) {
        Ok(code) => {
            let out = PathBuf::from(out_dir).join("catalogue.rs");
            if let Err(e) = fs::write(&out, code) {
                fail(&[format!("cannot write {}: {e}", out.display())]);
            }
        }
        Err(errors) => fail(&errors),
    }
}

fn fail(errors: &[String]) -> ! {
    for e in errors {
        eprintln!("error: {e}");
    }
    std::process::exit(1);
}

/// Reads every language and returns the generated Rust code, or every error found.
fn generate(locales: &Path, strict: bool) -> Result<String, Vec<String>> {
    let mut errors = Vec::new();
    let mut tables: Vec<Vec<Entry>> = Vec::new();
    for (code, _, forms) in LANGS {
        tables.push(read_lang(&locales.join(code), code, forms, &mut errors));
    }
    let [en, ru, uk] = <[Vec<Entry>; 3]>::try_from(tables)
        .map_err(|_| vec!["internal: expected three languages".to_owned()])?;

    // English decides the keys, their order and their variant names.
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut variants: BTreeMap<String, &str> = BTreeMap::new();
    for (i, e) in en.iter().enumerate() {
        if index.insert(&e.key, i).is_some() {
            errors.push(format!("{}: '{}' is defined twice", e.origin, e.key));
        }
        let variant = variant_name(&e.key);
        match variants.insert(variant.clone(), &e.key) {
            Some(other) if other != e.key => errors.push(format!(
                "{}: '{}' and '{other}' both make the name Msg::{variant}; rename one",
                e.origin, e.key
            )),
            _ => {}
        }
    }

    let mut translated: Vec<Vec<Option<&Entry>>> = Vec::new();
    for (entries, (code, _, _)) in [(&ru, LANGS[1]), (&uk, LANGS[2])] {
        let mut row: Vec<Option<&Entry>> = vec![None; en.len()];
        for e in entries {
            let Some(&i) = index.get(e.key.as_str()) else {
                errors.push(format!(
                    "{}: '{}' is not in locales/en (add the English text or remove it)",
                    e.origin, e.key
                ));
                continue;
            };
            let source = &en[i];
            if row[i].is_some() {
                errors.push(format!("{}: '{}' is defined twice", e.origin, e.key));
            }
            if e.area != source.area {
                errors.push(format!(
                    "{}: '{}' belongs in locales/{code}/{}.txt, like the English text",
                    e.origin, e.key, source.area
                ));
            }
            if e.placeholders() != source.placeholders() {
                errors.push(format!(
                    "{}: '{}' uses the placeholders {:?}, the English text {:?}",
                    e.origin,
                    e.key,
                    e.placeholders(),
                    source.placeholders()
                ));
            }
            row[i] = Some(e);
        }
        if strict {
            for (i, t) in row.iter().enumerate() {
                if t.is_none() {
                    errors.push(format!(
                        "{}: '{}' has no text in locales/{code}/{}.txt (strict)",
                        en[i].origin, en[i].key, en[i].area
                    ));
                }
            }
        }
        translated.push(row);
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut out = String::new();
    out.push_str("// Generated by build.rs from locales/*/*.txt; do not edit.\n\n");
    out.push_str(
        "/// A message of the engine catalogue: one variant per key of `locales/en/*.txt`.\n",
    );
    out.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]\n");
    out.push_str("pub enum Msg {\n");
    for e in &en {
        let doc = format!("`{}`: {}", e.key, e.raw);
        let _ = writeln!(out, "    #[doc = {doc:?}]");
        let _ = writeln!(out, "    {},", variant_name(&e.key));
    }
    out.push_str("}\n\n");
    out.push_str("impl Msg {\n    /// Every message, in catalogue order.\n");
    out.push_str("    pub const ALL: &'static [Msg] = &[\n");
    for e in &en {
        let _ = writeln!(out, "        Msg::{},", variant_name(&e.key));
    }
    out.push_str("    ];\n}\n\n");
    let n = en.len();
    let _ = writeln!(out, "const COUNT: usize = {n};\n");
    let _ = writeln!(out, "static KEYS: [&str; COUNT] = [");
    for e in &en {
        let _ = writeln!(out, "    {:?},", e.key);
    }
    out.push_str("];\n\n");

    let _ = writeln!(out, "static EN: [&[Seg]; COUNT] = [");
    for e in &en {
        let _ = writeln!(out, "    {},", segs_code(&e.segs));
    }
    out.push_str("];\n\n");
    let _ = writeln!(out, "#[cfg(test)]\nstatic EN_RAW: [&str; COUNT] = [");
    for e in &en {
        let _ = writeln!(out, "    {:?},", e.raw);
    }
    out.push_str("];\n\n");
    for (row, (_, table, _)) in translated.iter().zip([LANGS[1], LANGS[2]]) {
        let _ = writeln!(out, "static {table}: [Option<&[Seg]>; COUNT] = [");
        for t in row {
            match t {
                Some(e) => {
                    let _ = writeln!(out, "    Some({}),", segs_code(&e.segs));
                }
                None => out.push_str("    None,\n"),
            }
        }
        out.push_str("];\n\n");
        let _ = writeln!(
            out,
            "#[cfg(test)]\nstatic {table}_RAW: [Option<&str>; COUNT] = ["
        );
        for t in row {
            match t {
                Some(e) => {
                    let _ = writeln!(out, "    Some({:?}),", e.raw);
                }
                None => out.push_str("    None,\n"),
            }
        }
        out.push_str("];\n\n");
    }
    Ok(out)
}

/// Reads `locales/<code>/*.txt` in file name order.
fn read_lang(dir: &Path, code: &str, forms: usize, errors: &mut Vec<String>) -> Vec<Entry> {
    let mut files: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "txt"))
            .collect(),
        Err(e) => {
            errors.push(format!("cannot read {}: {e}", dir.display()));
            return Vec::new();
        }
    };
    files.sort();
    let mut entries = Vec::new();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let Some(area) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            errors.push(format!("{}: the file name is not UTF-8", path.display()));
            continue;
        };
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("cannot read {}: {e}", path.display()));
                continue;
            }
        };
        for (n, line) in text.lines().enumerate() {
            let origin = format!("locales/{code}/{area}.txt:{}", n + 1);
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, raw)) = line.split_once('=') else {
                errors.push(format!("{origin}: expected `key = text`"));
                continue;
            };
            let (key, raw) = (key.trim(), raw.trim());
            if let Err(e) = check_key(key, &area) {
                errors.push(format!("{origin}: {e}"));
                continue;
            }
            if raw.is_empty() {
                errors.push(format!("{origin}: '{key}' has an empty text"));
                continue;
            }
            match parse_text(raw, forms) {
                Ok(segs) => entries.push(Entry {
                    key: key.to_owned(),
                    area: area.clone(),
                    origin,
                    raw: raw.to_owned(),
                    segs,
                }),
                Err(e) => errors.push(format!("{origin}: '{key}': {e}")),
            }
        }
    }
    entries
}

fn check_key(key: &str, area: &str) -> Result<(), String> {
    let parts: Vec<&str> = key.split('.').collect();
    let well_formed = parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    if !well_formed {
        return Err(format!(
            "bad key '{key}' (use letters, digits and _ between dots, like {area}.object.no_such_name)"
        ));
    }
    if parts[0] != area {
        return Err(format!(
            "the key '{key}' must start with '{area}.' in {area}.txt"
        ));
    }
    Ok(())
}

/// `lang.parse.expected_end` → `LangParseExpectedEnd`.
fn variant_name(key: &str) -> String {
    let mut out = String::new();
    for part in key.split(['.', '_']).filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Splits a text into literal pieces, placeholders and plurals.
fn parse_text(raw: &str, forms: usize) -> Result<Vec<Seg>, String> {
    let mut segs = Vec::new();
    let mut text = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => text.push('\n'),
                Some('t') => text.push('\t'),
                Some('\\') => text.push('\\'),
                other => {
                    return Err(format!(
                        "unknown escape '\\{}' (use \\n, \\t or \\\\)",
                        other.map(String::from).unwrap_or_default()
                    ));
                }
            },
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                text.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                text.push('}');
            }
            '}' => return Err("a '}' without '{' (write }} for a brace)".to_owned()),
            '{' => {
                let mut inner = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some('{') | None => {
                            return Err("a '{' without '}' (write {{ for a brace)".to_owned());
                        }
                        Some(c) => inner.push(c),
                    }
                }
                if !text.is_empty() {
                    segs.push(Seg::Text(std::mem::take(&mut text)));
                }
                let mut parts = inner.split('|');
                let name = parts.next().unwrap_or("").trim().to_owned();
                if !is_name(&name) {
                    return Err(format!("bad placeholder name '{{{inner}}}'"));
                }
                let plural: Vec<String> = parts.map(str::to_owned).collect();
                if plural.is_empty() {
                    segs.push(Seg::Arg(name));
                } else {
                    if plural.len() != forms {
                        return Err(format!(
                            "the plural {{{inner}}} has {} forms; this language needs {forms}",
                            plural.len()
                        ));
                    }
                    if plural.iter().any(String::is_empty) {
                        return Err(format!("the plural {{{inner}}} has an empty form"));
                    }
                    segs.push(Seg::Plural(name, plural));
                }
            }
            c => text.push(c),
        }
    }
    if !text.is_empty() {
        segs.push(Seg::Text(text));
    }
    Ok(segs)
}

fn segs_code(segs: &[Seg]) -> String {
    let mut out = String::from("&[");
    for (i, s) in segs.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match s {
            Seg::Text(t) => {
                let _ = write!(out, "Seg::Text({t:?})");
            }
            Seg::Arg(n) => {
                let _ = write!(out, "Seg::Arg({n:?})");
            }
            Seg::Plural(n, forms) => {
                let _ = write!(out, "Seg::Plural({n:?}, &{forms:?})");
            }
        }
    }
    out.push(']');
    out
}
