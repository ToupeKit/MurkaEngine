//! Catalogue completeness (docs/m15.1.md §10.2): every message exists in every language with
//! the same placeholders and the right plural forms, Ukrainian and Russian texts are not
//! mixed up, and every message renders in every language.
//!
//! Only `process_language_is_global` touches the process language; every other test renders
//! with [`tr_in`], so the tests can run in parallel.

use super::*;

fn raw(lang: Lang, i: usize) -> Option<&'static str> {
    match lang {
        Lang::En => Some(EN_RAW[i]),
        Lang::Ru => RU_RAW[i],
        Lang::Uk => UK_RAW[i],
    }
}

fn table(lang: Lang, i: usize) -> Option<&'static [Seg]> {
    match lang {
        Lang::En => Some(EN[i]),
        Lang::Ru => RU[i],
        Lang::Uk => UK[i],
    }
}

fn placeholders(segs: &[Seg]) -> Vec<&'static str> {
    let mut names: Vec<&str> = segs
        .iter()
        .filter_map(|s| match *s {
            Seg::Text(_) => None,
            Seg::Arg(n) | Seg::Plural(n, _) => Some(n),
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn plural_names(segs: &[Seg]) -> Vec<&'static str> {
    segs.iter()
        .filter_map(|s| match *s {
            Seg::Plural(n, _) => Some(n),
            _ => None,
        })
        .collect()
}

#[test]
fn every_message_is_translated() {
    let mut missing = Vec::new();
    for (i, msg) in Msg::ALL.iter().enumerate() {
        for lang in [Lang::Ru, Lang::Uk] {
            if table(lang, i).is_none() {
                missing.push(format!("{} has no {} text", msg.key(), lang.code()));
            }
        }
    }
    // Without `strict` a missing text falls back to English (part L2 adds English keys
    // before part L3 translates them); `tools/check.sh --strict` makes it a failure.
    if cfg!(feature = "strict") {
        assert!(
            missing.is_empty(),
            "missing translations:\n{}",
            missing.join("\n")
        );
    } else if !missing.is_empty() {
        eprintln!(
            "missing translations (English is shown):\n{}",
            missing.join("\n")
        );
    }
}

#[test]
fn translations_use_the_english_placeholders() {
    for (i, msg) in Msg::ALL.iter().enumerate() {
        let en = placeholders(EN[i]);
        for lang in [Lang::Ru, Lang::Uk] {
            if let Some(segs) = table(lang, i) {
                assert_eq!(placeholders(segs), en, "{} ({})", msg.key(), lang.code());
            }
        }
    }
}

#[test]
fn plurals_have_the_forms_of_their_language() {
    for (i, msg) in Msg::ALL.iter().enumerate() {
        for lang in Lang::ALL {
            for seg in table(lang, i).unwrap_or_default() {
                if let Seg::Plural(name, forms) = *seg {
                    assert_eq!(
                        forms.len(),
                        lang.plural_forms(),
                        "{} ({}): plural {name}",
                        msg.key(),
                        lang.code()
                    );
                    assert!(forms.iter().all(|f| !f.trim().is_empty()), "{}", msg.key());
                }
            }
        }
    }
}

#[test]
fn no_text_is_empty() {
    for (i, msg) in Msg::ALL.iter().enumerate() {
        for lang in Lang::ALL {
            if let Some(text) = raw(lang, i) {
                assert!(!text.trim().is_empty(), "{} ({})", msg.key(), lang.code());
            }
        }
    }
}

/// Russian letters in Ukrainian text are the usual sign of a russified translation, and the
/// other way round.
#[test]
fn ukrainian_and_russian_letters_are_not_mixed() {
    let only_russian = ['ы', 'э', 'ё', 'ъ', 'Ы', 'Э', 'Ё', 'Ъ'];
    let only_ukrainian = ['і', 'ї', 'є', 'ґ', 'І', 'Ї', 'Є', 'Ґ'];
    for (i, msg) in Msg::ALL.iter().enumerate() {
        if let Some(text) = raw(Lang::Uk, i) {
            assert!(
                !text.contains(only_russian),
                "{} (uk) has a Russian letter: {text}",
                msg.key()
            );
        }
        if let Some(text) = raw(Lang::Ru, i) {
            assert!(
                !text.contains(only_ukrainian),
                "{} (ru) has a Ukrainian letter: {text}",
                msg.key()
            );
        }
    }
}

#[test]
fn every_message_renders_in_every_language() {
    for (i, msg) in Msg::ALL.iter().enumerate() {
        let names = placeholders(EN[i]);
        let plurals = plural_names(EN[i]);
        for n in [0, 1, 2, 5, 11, 21, 22, 112] {
            let args: Vec<(&str, Arg)> = names
                .iter()
                .map(|&name| {
                    let value = if plurals.contains(&name) {
                        Arg::Int(n)
                    } else {
                        Arg::Str("X")
                    };
                    (name, value)
                })
                .collect();
            for lang in Lang::ALL {
                let text = tr_in(lang, *msg, &args);
                assert!(!text.trim().is_empty(), "{} ({})", msg.key(), lang.code());
                for name in &names {
                    assert!(
                        !text.contains(&format!("{{{name}}}")),
                        "{} ({}) left {{{name}}}: {text}",
                        msg.key(),
                        lang.code()
                    );
                }
            }
        }
    }
}

#[test]
fn keys_are_unique_and_found_again() {
    for msg in Msg::ALL {
        assert_eq!(Msg::from_key(msg.key()), Some(*msg));
    }
    assert_eq!(Msg::from_key("lang.no.such.key"), None);
    assert_eq!(Msg::LangNameUndefined.key(), "lang.name.undefined");
}

#[test]
fn english_plural_rules() {
    let forms: Vec<usize> = [0, 1, 2, 5, 11, 21, -1]
        .map(|n| Lang::En.plural_index(n))
        .into();
    assert_eq!(forms, [1, 0, 1, 1, 1, 1, 0]);
}

#[test]
fn russian_and_ukrainian_plural_rules() {
    for lang in [Lang::Ru, Lang::Uk] {
        let one = [1, 21, 31, 101, 121, 1001, -1];
        let few = [2, 3, 4, 22, 24, 102, 1004];
        let many = [0, 5, 9, 10, 11, 12, 13, 14, 15, 20, 25, 100, 111, 112, 114];
        for n in one {
            assert_eq!(lang.plural_index(n), 0, "{n}");
        }
        for n in few {
            assert_eq!(lang.plural_index(n), 1, "{n}");
        }
        for n in many {
            assert_eq!(lang.plural_index(n), 2, "{n}");
        }
    }
    assert_eq!(Lang::Ru.plural_index(i64::MIN), 2);
}

#[test]
fn plurals_and_placeholders_render() {
    let args = |n: i64| [("count", Arg::Int(n))];
    assert_eq!(
        tr_in(Lang::En, Msg::LangCallArgsExact, &args(1)),
        "1 argument"
    );
    assert_eq!(
        tr_in(Lang::En, Msg::LangCallArgsExact, &args(0)),
        "0 arguments"
    );
    assert_eq!(
        tr_in(Lang::Ru, Msg::LangCallArgsExact, &args(1)),
        "1 аргумент"
    );
    assert_eq!(
        tr_in(Lang::Ru, Msg::LangCallArgsExact, &args(3)),
        "3 аргумента"
    );
    assert_eq!(
        tr_in(Lang::Ru, Msg::LangCallArgsExact, &args(11)),
        "11 аргументов"
    );
    assert_eq!(
        tr_in(Lang::Uk, Msg::LangCallArgsExact, &args(22)),
        "22 аргументи"
    );
    assert_eq!(
        tr_in(Lang::Uk, Msg::LangCallArgsExact, &args(25)),
        "25 аргументів"
    );
    // Whole floats and number texts choose forms too; fractions take "few" in ru/uk.
    let num = |x: f64| [("count", Arg::Num(x))];
    assert_eq!(
        tr_in(Lang::Ru, Msg::LangCallArgsExact, &num(2.0)),
        "2 аргумента"
    );
    assert_eq!(
        tr_in(Lang::Ru, Msg::LangCallArgsExact, &num(1.5)),
        "1.5 аргумента"
    );
    assert_eq!(
        tr_in(Lang::En, Msg::LangCallArgsExact, &num(1.5)),
        "1.5 arguments"
    );
    let text = [("count", Arg::Str("21"))];
    assert_eq!(
        tr_in(Lang::Uk, Msg::LangCallArgsExact, &text),
        "21 аргумент"
    );
    // A missing value stays visible instead of vanishing.
    assert_eq!(
        tr_in(Lang::En, Msg::LangCallArgsExact, &[]),
        "{count} arguments"
    );
}

#[test]
fn language_codes() {
    assert_eq!(Lang::from_code("ru"), Some(Lang::Ru));
    assert_eq!(Lang::from_code("UK"), Some(Lang::Uk));
    assert_eq!(Lang::from_code("uk_UA"), Some(Lang::Uk));
    assert_eq!(Lang::from_code(" en-US "), Some(Lang::En));
    assert_eq!(Lang::from_code("de"), None);
    assert_eq!(Lang::from_code(""), None);
    for l in Lang::ALL {
        assert_eq!(Lang::from_code(l.code()), Some(l));
    }
}

#[test]
fn to_arg_takes_values_and_references() {
    let s = String::from("a");
    assert_eq!(ToArg::to_arg(&s), Arg::Str("a"));
    assert_eq!(ToArg::to_arg(&&s), Arg::Str("a"));
    assert_eq!(ToArg::to_arg(&"b"), Arg::Str("b"));
    assert_eq!(ToArg::to_arg(&3_usize), Arg::Int(3));
    assert_eq!(ToArg::to_arg(&u64::MAX), Arg::Int(i64::MAX));
    assert_eq!(ToArg::to_arg(&-2_i32), Arg::Int(-2));
    assert_eq!(ToArg::to_arg(&0.5_f64), Arg::Num(0.5));
}

#[test]
fn process_language_is_global() {
    assert_eq!(lang(), Lang::En);
    set_lang(Lang::Uk);
    assert_eq!(lang(), Lang::Uk);
    assert_eq!(t!(LangNameUndefined, name = "x"), "ім'я 'x' не визначено");
    set_lang(Lang::Ru);
    assert_eq!(
        t!(LangDiagTooManyErrors),
        "слишком много ошибок; проверка остановлена"
    );
    set_lang(Lang::En);
    assert_eq!(t!(LangNameUndefined, name = "x"), "undefined name 'x'");
}
