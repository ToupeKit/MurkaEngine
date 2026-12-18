//! M16 tester pass in the language crate: events without `func`, calls without parentheses and
//! `every`, from a beginner's and an adversary's point of view.

use murka_lang::ast::dump;
use murka_lang::{HandlerEvent, ParseOptions, SourceId, parse_with_options};

fn events() -> ParseOptions {
    let event = |name: &str, min, max, by_class| HandlerEvent {
        name: name.to_owned(),
        min_filters: min,
        max_filters: max,
        by_class,
    };
    ParseOptions {
        events: vec![
            event("pressed", 1, 1, false),
            event("hold", 1, 1, false),
            event("released", 1, 1, false),
            event("collision", 1, 2, true),
            event("back", 0, 0, false),
        ],
        ..ParseOptions::default()
    }
}

fn probe(text: &str) -> String {
    match parse_with_options(SourceId(0), text, &events()) {
        Ok(m) => dump(&m),
        Err(d) => d
            .into_iter()
            .map(|d| format!("{}: {}", d.loc.line, d.message))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn is_err(text: &str, line: u32, needle: &str) {
    let r = probe(text);
    assert!(
        r.starts_with(&format!("{line}: ")) && r.contains(needle),
        "{text:?} -> {r}"
    );
}

#[test]
fn handler_forms_without_func() {
    assert_eq!(
        probe("pressed(\"Кнопка\") print(1) end\n"),
        "handler pressed(\"Кнопка\")\n  (call print 1)\n"
    );
    assert_eq!(
        probe("pressed(\"A\", \"B\")\nend\n"),
        "handler pressed(\"A\" \"B\")\n"
    );
    assert_eq!(
        probe("collision.class(\"B\")\n print(1)\nend\n"),
        "handler collision.class(\"B\")\n  (call print 1)\n"
    );
    assert_eq!(
        probe("pressed(\"A\")\n  if x then\n    print(1)\n  end\nend\n"),
        "handler pressed(\"A\")\n  if x\n    (call print 1)\n"
    );
    // A handler body may start an `every`, and a command-form `wait`.
    assert_eq!(
        probe("pressed(\"A\")\n wait 1 s\n print 1\nend\n"),
        "handler pressed(\"A\")\n  (cmd wait 1)\n  (cmd print 1)\n"
    );
}

#[test]
fn handler_in_the_wrong_place_is_explained() {
    for src in [
        "pressed(\"A\")\n pressed(\"B\")\n  print(1)\n end\nend\n",
        "func f()\n pressed(\"A\")\n print(1)\n end\nend\n",
        "if x then\n pressed(\"A\")\n print(1)\n end\nend\n",
        "every 1 s do\n pressed(\"A\")\n print(1)\n end\nend\n",
    ] {
        is_err(
            src,
            2,
            "event handlers are only allowed at the top level of a file or in a class",
        );
    }
}

#[test]
fn a_handler_parameter_needs_func() {
    is_err(
        "class K\n  collision(other)\n    print(1)\n  end\nend\n",
        2,
        "write func collision(other)",
    );
}

#[test]
fn unclosed_handler_and_every_name_the_keyword() {
    is_err(
        "pressed(\"A\")\n",
        1,
        "this 'pressed' has no matching 'end'",
    );
    is_err(
        "every 1 s do\n print 1\n",
        1,
        "this 'every' has no matching 'end'",
    );
}

#[test]
fn every_in_all_allowed_places_parses() {
    for src in [
        "class K\n every 1 s do\n print 1\n end\n every 2 s do\n end\nend\n",
        "class K\n func ready()\n every 1 s do\n end\n end\nend\n",
        "func ready()\n every 1 s do\n end\nend\n",
        "pressed(\"A\")\n every 1 s do\n end\nend\n",
        "every 1 s do\n if true then break end\nend\n",
        "every -1 s do end\n",
        "every 1.5 ms do end\n",
    ] {
        let r = probe(src);
        assert!(
            !r.starts_with(|c: char| c.is_ascii_digit()),
            "{src:?} -> {r}"
        );
    }
}

#[test]
fn two_everys_on_one_line_need_a_separator() {
    is_err(
        "every 1 s do end every 2 s do end\n",
        1,
        "expected a new line or ';'",
    );
}

#[test]
fn class_inside_every_is_rejected() {
    is_err(
        "every 1 s do\n class Q\n end\nend\n",
        2,
        "'class' is only allowed at the top level",
    );
}
