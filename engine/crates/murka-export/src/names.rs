//! Package names, key names and file names of exports (moved from `murka-cli`, texts
//! unchanged): every error shows how to write it.

use murka_i18n::t;

use crate::{Warning, WarningKind};

/// The package names of MurkaEngine itself: a game must not take them.
pub const RESERVED_PACKAGES: [&str; 2] = ["com.kbs.murkaengine", "com.kbs.murkaengine.player"];
/// Reserved words of Java (and its literals): they are not valid package-name parts.
const JAVA_KEYWORDS: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "_",
];
pub const PACKAGE_EXAMPLE: &str = "com.yourname.catgame";
pub const DEFAULT_ALIAS: &str = "game";

/// Checks a key name (alias) for a new key.
pub fn check_alias(alias: &str) -> Result<(), String> {
    let ok = !alias.is_empty()
        && alias
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        Ok(())
    } else {
        Err(t!(ExportAliasBad, alias = format!("{alias:?}")))
    }
}

// ---- package names and file names -----------------------------------------------------------

/// Checks an Android application id (`applicationId`): two or more parts separated by dots,
/// each starting with a Latin letter and made of Latin letters, digits and `_`. Returns
/// the warnings, or the error with an example.
pub fn check_package(id: &str) -> Result<Vec<Warning>, String> {
    // A very long name is not echoed whole in the messages.
    let shortened: String = if id.chars().count() > 60 {
        id.chars().take(60).chain(std::iter::once('…')).collect()
    } else {
        id.to_owned()
    };
    let shown = shortened.as_str();
    let shown = format!("{shown:?}");
    let fail = |problem: String| {
        Err(t!(
            ExportPackageFail,
            problem = problem,
            example = PACKAGE_EXAMPLE
        ))
    };
    if id.trim().is_empty() {
        return fail(t!(ExportPackageEmpty));
    }
    if id.chars().any(char::is_whitespace) {
        return fail(t!(ExportPackageSpace, shown = &shown));
    }
    if RESERVED_PACKAGES.contains(&id) || id.starts_with("com.kbs.murkaengine.") {
        return fail(t!(ExportPackageReserved, shown = &shown));
    }
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() < 2 {
        return fail(t!(ExportPackageOnePart, shown = &shown));
    }
    for part in &parts {
        let Some(first) = part.chars().next() else {
            return fail(t!(ExportPackageEmptyPart, shown = &shown));
        };
        if let Some(bad) = part
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || *c == '_'))
        {
            return fail(t!(
                ExportPackageBadChar,
                shown = &shown,
                bad = bad.to_string()
            ));
        }
        if !first.is_ascii_alphabetic() {
            return fail(t!(ExportPackageBadStart, shown = &shown, part = *part));
        }
    }
    if id.len() > 150 {
        return fail(t!(ExportPackageTooLong, shown = &shown, length = id.len()));
    }
    let mut warnings = Vec::new();
    if parts[0] == "com" && parts[1] == "example" {
        warnings.push(Warning::new(
            WarningKind::ExamplePackage,
            t!(
                ExportPackageWarnExample,
                shown = &shown,
                example = PACKAGE_EXAMPLE
            ),
        ));
    }
    if let Some(word) = parts
        .iter()
        .find(|p| JAVA_KEYWORDS.contains(&p.to_ascii_lowercase().as_str()))
    {
        warnings.push(Warning::new(
            WarningKind::JavaKeywordPackage,
            t!(
                ExportPackageWarnJavaKeyword,
                shown = &shown,
                word = *word,
                example = PACKAGE_EXAMPLE
            ),
        ));
    }
    if id.chars().any(|c| c.is_ascii_uppercase()) {
        warnings.push(Warning::new(
            WarningKind::UppercasePackage,
            t!(ExportPackageWarnUppercase, shown = &shown),
        ));
    }
    Ok(warnings)
}

/// `<name>-<version>.apk` (debug: `<name>-<version>-debug.apk`). Characters that file
/// systems or shells dislike become `_`; letters of any script stay (`Котик_и_рыбки`).
pub fn apk_file_name(name: &str, version: &str, debug: bool) -> String {
    export_file_name(name, version, debug, "apk")
}

/// `<name>-<version>.aab` (debug: `<name>-<version>-debug.aab`), like [`apk_file_name`].
pub fn aab_file_name(name: &str, version: &str, debug: bool) -> String {
    export_file_name(name, version, debug, "aab")
}

fn export_file_name(name: &str, version: &str, debug: bool, extension: &str) -> String {
    let suffix = if debug { "-debug" } else { "" };
    format!(
        "{}-{}{suffix}.{extension}",
        file_part(name, "game"),
        file_part(version, "0")
    )
}

/// `text` as a safe part of a file name (`fallback` when nothing is left).
pub fn file_part(text: &str, fallback: &str) -> String {
    const MAX_CHARS: usize = 80;
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_control() || c.is_whitespace() || "/\\:*?\"<>|'`$&;!#%{}[]~".contains(c) {
            '_'
        } else {
            c
        };
        if !(c == '_' && out.ends_with('_')) {
            out.push(c);
        }
    }
    let trimmed: String = out
        .trim_matches(['_', '.', '-'])
        .chars()
        .take(MAX_CHARS)
        .collect();
    let trimmed = trimmed.trim_end_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The distinguished name of the certificate: `CN=<name>`, with RFC 2253 escapes.
pub fn dname(name: &str) -> String {
    let mut out = String::from("CN=");
    for c in name.trim().chars().filter(|c| !c.is_control()) {
        if ",+\"\\<>;=#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    if out == "CN=" {
        out.push_str("Unknown");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        for good in [
            "com.yourname.catgame",
            "org.games.cat_2",
            "a.b",
            "Com.Big.Game",
        ] {
            assert!(check_package(good).is_ok(), "{good}");
        }
        assert!(check_package("com.yourname.catgame").unwrap().is_empty());
        let warn = check_package("com.example.catgame").unwrap();
        assert!(
            warn.len() == 1
                && warn[0].kind == WarningKind::ExamplePackage
                && warn[0].message.contains("Google Play"),
            "{warn:?}"
        );
        let upper = check_package("Com.Big.Game").unwrap();
        assert_eq!(upper[0].kind, WarningKind::UppercasePackage);
        assert!(upper[0].message.contains("lowercase"));
        let keyword = check_package("com.int.game").unwrap();
        assert_eq!(
            keyword[0].kind,
            WarningKind::JavaKeywordPackage,
            "{keyword:?}"
        );
        for (bad, why) in [
            ("", "no package name"),
            ("   ", "no package name"),
            ("catgame", "at least two parts"),
            ("com..cat", "empty part"),
            (".com.cat", "empty part"),
            ("com.cat.", "empty part"),
            ("com.1cat", "must start with a Latin letter"),
            ("com._cat", "must start with a Latin letter"),
            ("com.котик", "'к' is not allowed"),
            ("com.cat-game", "'-' is not allowed"),
            ("com.my game", "space"),
            ("com.kbs.murkaengine", "MurkaEngine itself"),
            ("com.kbs.murkaengine.player", "MurkaEngine itself"),
            ("com.kbs.murkaengine.editor2", "MurkaEngine itself"),
        ] {
            let e = check_package(bad).expect_err(bad);
            assert!(e.contains(why), "{bad}: {e}");
            // Every error shows how to write it.
            assert!(
                e.contains("example: package = \"com.yourname.catgame\""),
                "{e}"
            );
        }
        let long = format!("com.{}", "a".repeat(200));
        assert!(check_package(&long).unwrap_err().contains("too long"));
    }

    #[test]
    fn apk_file_names() {
        assert_eq!(
            apk_file_name("Котик и рыбки", "1.0.0", true),
            "Котик_и_рыбки-1.0.0-debug.apk"
        );
        assert_eq!(apk_file_name("Cat", "2.1", false), "Cat-2.1.apk");
        assert_eq!(apk_file_name("a/b\\c:d*e?", "1", false), "a_b_c_d_e-1.apk");
        assert_eq!(apk_file_name("../../etc", "1", false), "etc-1.apk");
        assert_eq!(apk_file_name("  ", "", false), "game-0.apk");
        assert_eq!(
            apk_file_name("\"$HOME\"; rm -rf", "1 beta", false),
            "HOME_rm_-rf-1_beta.apk"
        );
        let long = apk_file_name(&"я".repeat(300), "1", false);
        assert!(long.chars().count() < 100 && long.len() < 255, "{long}");
        assert!(!apk_file_name(".hidden", "1", false).starts_with('.'));
        assert_eq!(
            aab_file_name("Котик и рыбки", "1.0", false),
            "Котик_и_рыбки-1.0.aab"
        );
        assert_eq!(aab_file_name("Cat", "2", true), "Cat-2-debug.aab");
    }

    #[test]
    fn certificate_names_are_escaped() {
        assert_eq!(dname("Мурка Studio"), "CN=Мурка Studio");
        assert_eq!(dname("A, B=C"), "CN=A\\, B\\=C");
        assert_eq!(dname("  "), "CN=Unknown");
    }

    #[test]
    fn key_names() {
        assert!(check_alias("game").is_ok());
        assert!(check_alias("my_key-1.0").is_ok());
        assert!(check_alias("a b").unwrap_err().contains("--alias game"));
        assert!(check_alias("").is_err());
        assert!(check_alias("ключ").is_err());
    }
}
