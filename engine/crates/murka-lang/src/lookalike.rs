//! Letters of other scripts that look exactly like Latin ones (`docs/m16.md` §3.4).
//!
//! Russian and Ukrainian users switch keyboard layouts, so `Кот.х` with a Cyrillic `х` or
//! `еnd` with a Cyrillic `е` are likely mistakes that look correct on the screen. Names are
//! never changed or rejected because of these letters (`позицияX` is a fine name); the table
//! only explains a keyword that is not recognized or a name that is not found.

use std::borrow::Cow;

use murka_i18n::t;

/// The script of a letter, as named in the messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    Cyrillic,
    Greek,
}

impl Script {
    /// The script's name in the process language ("Cyrillic", "кириллическая").
    pub fn text(self) -> String {
        match self {
            Script::Latin => t!(LangScriptLatin),
            Script::Cyrillic => t!(LangScriptCyrillic),
            Script::Greek => t!(LangScriptGreek),
        }
    }
}

/// Look-alike letter, its Latin twin, its script. Only letters that look the same in common
/// fonts: `и` (like a mirrored `N`) or `п` are not here, because nobody mistakes them.
const TABLE: &[(char, char, Script)] = &[
    // Cyrillic lowercase
    ('\u{0430}', 'a', Script::Cyrillic), // а
    ('\u{0435}', 'e', Script::Cyrillic), // е
    ('\u{043E}', 'o', Script::Cyrillic), // о
    ('\u{0440}', 'p', Script::Cyrillic), // р
    ('\u{0441}', 'c', Script::Cyrillic), // с
    ('\u{0443}', 'y', Script::Cyrillic), // у
    ('\u{0445}', 'x', Script::Cyrillic), // х
    ('\u{0456}', 'i', Script::Cyrillic), // і
    ('\u{0458}', 'j', Script::Cyrillic), // ј
    ('\u{0455}', 's', Script::Cyrillic), // ѕ
    ('\u{0501}', 'd', Script::Cyrillic), // ԁ
    ('\u{04BB}', 'h', Script::Cyrillic), // һ
    ('\u{04CF}', 'l', Script::Cyrillic), // ӏ
    // Cyrillic uppercase
    ('\u{0410}', 'A', Script::Cyrillic), // А
    ('\u{0412}', 'B', Script::Cyrillic), // В
    ('\u{0415}', 'E', Script::Cyrillic), // Е
    ('\u{041A}', 'K', Script::Cyrillic), // К
    ('\u{041C}', 'M', Script::Cyrillic), // М
    ('\u{041D}', 'H', Script::Cyrillic), // Н
    ('\u{041E}', 'O', Script::Cyrillic), // О
    ('\u{0420}', 'P', Script::Cyrillic), // Р
    ('\u{0421}', 'C', Script::Cyrillic), // С
    ('\u{0422}', 'T', Script::Cyrillic), // Т
    ('\u{0425}', 'X', Script::Cyrillic), // Х
    ('\u{0406}', 'I', Script::Cyrillic), // І
    ('\u{0408}', 'J', Script::Cyrillic), // Ј
    ('\u{0405}', 'S', Script::Cyrillic), // Ѕ
    // Greek uppercase
    ('\u{0391}', 'A', Script::Greek), // Α
    ('\u{0392}', 'B', Script::Greek), // Β
    ('\u{0395}', 'E', Script::Greek), // Ε
    ('\u{0396}', 'Z', Script::Greek), // Ζ
    ('\u{0397}', 'H', Script::Greek), // Η
    ('\u{0399}', 'I', Script::Greek), // Ι
    ('\u{039A}', 'K', Script::Greek), // Κ
    ('\u{039C}', 'M', Script::Greek), // Μ
    ('\u{039D}', 'N', Script::Greek), // Ν
    ('\u{039F}', 'O', Script::Greek), // Ο
    ('\u{03A1}', 'P', Script::Greek), // Ρ
    ('\u{03A4}', 'T', Script::Greek), // Τ
    ('\u{03A5}', 'Y', Script::Greek), // Υ
    ('\u{03A7}', 'X', Script::Greek), // Χ
    // Greek lowercase
    ('\u{03BF}', 'o', Script::Greek), // ο
];

/// The Latin twin of a look-alike letter and the letter's script.
pub fn latin_twin(c: char) -> Option<(char, Script)> {
    TABLE
        .iter()
        .find(|(letter, _, _)| *letter == c)
        .map(|&(_, latin, script)| (latin, script))
}

/// The script a letter is named by in the messages: Latin for ASCII letters, the table's
/// script for look-alikes, `None` for anything else.
fn script_of(c: char) -> Option<Script> {
    if c.is_ascii_alphabetic() {
        Some(Script::Latin)
    } else {
        latin_twin(c).map(|(_, s)| s)
    }
}

/// `name` with every look-alike letter replaced by its Latin twin: two names with the same
/// skeleton look the same on the screen. Borrowed when there is nothing to replace.
pub fn skeleton(name: &str) -> Cow<'_, str> {
    if name.is_ascii() || !name.chars().any(|c| latin_twin(c).is_some()) {
        return Cow::Borrowed(name);
    }
    Cow::Owned(
        name.chars()
            .map(|c| latin_twin(c).map_or(c, |(latin, _)| latin))
            .collect(),
    )
}

/// When `name` and `other` differ but look the same: the first letter of `name` that is not
/// the letter of `other` at the same place, and that letter's script (`Кот` vs `Kот` gives
/// `К`, Cyrillic; `Kот` vs `Кот` gives `K`, Latin).
pub fn difference(name: &str, other: &str) -> Option<(char, Script)> {
    if name == other || skeleton(name) != skeleton(other) {
        return None;
    }
    name.chars()
        .zip(other.chars())
        .find(|(a, b)| a != b)
        .and_then(|(a, _)| script_of(a).map(|s| (a, s)))
}

/// The first candidate that looks the same as `name` but is spelled differently, with the
/// letter that differs (see [`difference`]).
pub fn find<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<(&'a str, char, Script)> {
    let key = skeleton(name);
    candidates.into_iter().find_map(|candidate| {
        if candidate == name || skeleton(candidate) != key {
            return None;
        }
        difference(name, candidate).map(|(c, s)| (candidate, c, s))
    })
}

/// The hint line under a "not found" message when `name` looks like one of `candidates`
/// (`note: 'Кот' and 'Kот' look the same, but ...`).
pub fn note<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    find(name, candidates).map(|(suggestion, ch, script)| {
        crate::docs::note_line(&t!(
            LangLookalikeNote,
            name = name,
            suggestion = suggestion,
            ch = ch.to_string(),
            script = script.text()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeletons_replace_only_look_alikes() {
        assert_eq!(skeleton("speed"), "speed");
        assert!(matches!(skeleton("speed"), Cow::Borrowed(_)));
        // Cyrillic е, Greek Ο.
        assert_eq!(skeleton("\u{0435}nd"), "end");
        assert_eq!(skeleton("\u{039F}K"), "OK");
        // Letters without a Latin twin stay.
        assert_eq!(skeleton("Кот"), "Koт");
        assert_eq!(skeleton("їжак"), "їжaк");
        assert!(matches!(skeleton("ёж"), Cow::Borrowed(_)));
    }

    #[test]
    fn the_table_maps_to_latin_letters_and_has_no_duplicates() {
        for (i, (letter, latin, _)) in TABLE.iter().enumerate() {
            assert!(latin.is_ascii_alphabetic(), "{letter}");
            assert!(!letter.is_ascii(), "{letter}");
            assert!(letter.is_alphabetic(), "{letter}");
            assert!(
                TABLE[i + 1..].iter().all(|(l, _, _)| l != letter),
                "{letter}"
            );
        }
        assert_eq!(TABLE.len(), 42);
    }

    #[test]
    fn differences_name_the_letter_of_the_first_name() {
        assert_eq!(
            difference("с\u{006F}unt", "count"),
            Some(('с', Script::Cyrillic))
        );
        assert_eq!(difference("count", "сount"), Some(('c', Script::Latin)));
        assert_eq!(
            difference("\u{0397}p", "Hp"),
            Some(('\u{0397}', Script::Greek))
        );
        assert_eq!(difference("count", "count"), None);
        assert_eq!(difference("count", "mount"), None);
    }

    #[test]
    fn find_picks_a_look_alike_candidate() {
        let candidates = ["score", "Kот", "Кот"];
        assert_eq!(
            find("Кот", candidates),
            Some(("Kот", 'К', Script::Cyrillic))
        );
        assert_eq!(find("x", ["х"]), Some(("х", 'x', Script::Latin)));
        assert_eq!(find("score", candidates), None);
    }

    #[test]
    fn notes_name_both_spellings() {
        let note = note("х", ["x", "y"]).unwrap_or_default();
        assert_eq!(
            note,
            "note: 'х' and 'x' look the same, but the letter 'х' in 'х' is Cyrillic"
        );
    }
}
