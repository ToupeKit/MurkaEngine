//! The error that stopped an editor run, in structured form for the error screen of the game
//! and the editor's console (`docs/ARCHITECTURE.md` §6.4: message, `file:line`, hints,
//! "back to editor"; the editor jumps to the line).
//!
//! The engine reports a stopping error as rendered text (`murka_lang::Diagnostic::render`,
//! `ScriptError::render`, or several diagnostics for compile errors). This module reads the
//! first error of that text back:
//!
//! ```text
//! main.murka:3:9: runtime error: cannot add int and string     header
//!     3 |     x = 1 + "a"                                        snippet
//!       |         ^^^^^^^
//!   usage: ...                                                   hints
//!   at main.murka:3 in f                                         trace
//! ```

use murka_core::json;

/// The first error of a rendered error text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorReport {
    /// Project-relative file, or "" when the error has no position.
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub message: String,
    /// `usage:` / `example:` / `note:` lines of the first error.
    pub hints: Vec<String>,
    /// `(file, line, function)`, innermost first (runtime errors only).
    pub trace: Vec<(String, u32, String)>,
    /// How many errors the text holds (compile errors come several at once).
    pub errors: usize,
    /// The whole text, as the console shows it.
    pub text: String,
}

/// `file:line:col: <kind>: message` → its parts (kind "error" or "runtime error").
fn header(line: &str) -> Option<(String, u32, u32, String)> {
    // The earliest separator wins: the message itself may mention the other kind's.
    let (place, message) = [": runtime error: ", ": error: "]
        .iter()
        .filter_map(|sep| line.find(sep).map(|at| (at, sep.len())))
        .min_by_key(|(at, _)| *at)
        .map(|(at, len)| (&line[..at], &line[at + len..]))?;
    let mut parts = place.rsplitn(3, ':');
    let col = parts.next()?.parse().ok()?;
    let line_no = parts.next()?.parse().ok()?;
    let file = parts.next()?;
    if file.is_empty() || file.starts_with(' ') {
        return None;
    }
    Some((file.to_owned(), line_no, col, message.to_owned()))
}

fn trace_entry(line: &str) -> Option<(String, u32, String)> {
    let rest = line.strip_prefix("  at ")?;
    let (place, function) = rest.split_once(" in ")?;
    let (file, line_no) = place.rsplit_once(':')?;
    Some((file.to_owned(), line_no.parse().ok()?, function.to_owned()))
}

/// A source snippet line (`    3 | code`) or its underline (`      | ^^^`).
fn is_snippet(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("| ")
        || trimmed
            .split_once(" | ")
            .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

impl ErrorReport {
    pub fn parse(text: &str) -> ErrorReport {
        let mut report = ErrorReport {
            text: text.to_owned(),
            ..ErrorReport::default()
        };
        let mut in_first = false;
        for line in text.lines() {
            if let Some((file, line_no, col, message)) = header(line) {
                report.errors += 1;
                if report.errors == 1 {
                    report.file = file;
                    report.line = line_no;
                    report.col = col;
                    report.message = message;
                    in_first = true;
                } else {
                    in_first = false;
                }
                continue;
            }
            if let Some(entry) = trace_entry(line) {
                if in_first {
                    report.trace.push(entry);
                }
                continue;
            }
            if line.starts_with("error: ") || line.starts_with("runtime error: ") {
                // A problem without a position ("error: class 'A' is declared twice").
                report.errors += 1;
                if report.errors == 1 {
                    report.message = line.split_once(": ").map_or("", |(_, m)| m).to_owned();
                    in_first = true;
                } else {
                    in_first = false;
                }
                continue;
            }
            if in_first && line.starts_with("  ") && !is_snippet(line) {
                let hint = line.trim();
                if !hint.is_empty() {
                    report.hints.push(hint.to_owned());
                }
            }
        }
        if report.errors == 0 {
            // Some other failure (a broken manifest): the first line says what.
            report.message = text
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .to_owned();
            report.errors = 1;
        }
        report
    }

    /// `{"file":..,"line":..,"col":..,"message":..,"hints":[..],"trace":[{"file":..,
    /// "line":..,"function":..}],"errors":n,"text":..}`
    pub fn to_json(&self) -> String {
        let trace: Vec<String> = self
            .trace
            .iter()
            .map(|(file, line, function)| {
                json::Object::new()
                    .str("file", file)
                    .int("line", i64::from(*line))
                    .str("function", function)
                    .build()
            })
            .collect();
        json::Object::new()
            .str("file", &self.file)
            .int("line", i64::from(self.line))
            .int("col", i64::from(self.col))
            .str("message", &self.message)
            .raw("hints", json::string_array(&self.hints))
            .raw("trace", json::array(&trace))
            .int("errors", i64::try_from(self.errors).unwrap_or(i64::MAX))
            .str("text", &self.text)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_errors_with_trace_and_hints() {
        let text = "scripts/player.murka:3:9: runtime error: cannot add int and string\n    \
                    3 |     x = 1 + \"a\"\n      |         ^^^^^^^\n  usage: str(value)\n  \
                    example: print(\"hp \" + str(hp))\n  at scripts/player.murka:3 in hit\n  \
                    at main.murka:6 in <module>\n";
        let r = ErrorReport::parse(text);
        assert_eq!(r.file, "scripts/player.murka");
        assert_eq!((r.line, r.col, r.errors), (3, 9, 1));
        assert_eq!(r.message, "cannot add int and string");
        assert_eq!(
            r.hints,
            ["usage: str(value)", "example: print(\"hp \" + str(hp))"]
        );
        assert_eq!(
            r.trace,
            [
                ("scripts/player.murka".to_owned(), 3, "hit".to_owned()),
                ("main.murka".to_owned(), 6, "<module>".to_owned())
            ]
        );
        let json = r.to_json();
        assert!(json.starts_with("{\"file\":\"scripts/player.murka\",\"line\":3,\"col\":9,"));
        assert!(json.contains(
            "\"trace\":[{\"file\":\"scripts/player.murka\",\"line\":3,\"function\":\"hit\"}"
        ));
    }

    #[test]
    fn several_compile_errors_keep_the_first() {
        let text = "main.murka:2:5: error: expected an expression\n    2 | x = = 1\n      \
                    |     ^\nmain.murka:7:1: error: 'end' without a block\n    7 | end\n      \
                    | ^^^\nerror: class 'A' is declared in several files (a.murka, b.murka)\n";
        let r = ErrorReport::parse(text);
        assert_eq!((r.file.as_str(), r.line, r.col), ("main.murka", 2, 5));
        assert_eq!(r.message, "expected an expression");
        assert_eq!(r.errors, 3);
        assert!(r.hints.is_empty() && r.trace.is_empty());
    }

    #[test]
    fn errors_without_a_position() {
        let r = ErrorReport::parse("runtime error: the script ran longer than 5 s\n");
        assert_eq!((r.file.as_str(), r.line), ("", 0));
        assert_eq!(r.message, "the script ran longer than 5 s");
        let r = ErrorReport::parse("project.mproj is broken: no name\n");
        assert_eq!(r.message, "project.mproj is broken: no name");
        assert_eq!(r.errors, 1);
        // Big line numbers: the snippet has only one leading space, still not a hint.
        let r =
            ErrorReport::parse("a.murka:12345:1: error: m\n 12345 | x\n       | ^\n  note: n\n");
        assert_eq!(r.hints, ["note: n"]);
        // Windows-like or odd names do not break the header.
        assert_eq!(header("x: error: y"), None);
        assert_eq!(
            header("C:dir/a.murka:1:2: error: m"),
            Some(("C:dir/a.murka".into(), 1, 2, "m".into()))
        );
    }

    #[test]
    fn json_escapes_text_and_roundtrips_fields() {
        let text = "a \"b\".murka:1:2: error: bad \"quote\" \\ \u{1}\n    1 | x\n      | ^\n  note: кот 🐱\n";
        let r = ErrorReport::parse(text);
        let json = r.to_json();
        assert!(!json.contains('\n'), "{json:?}");
        assert!(!json.chars().any(|c| (c as u32) < 0x20), "{json:?}");
        assert!(
            json.contains(r#""message":"bad \"quote\" \\ \u0001""#),
            "{json}"
        );
        assert_eq!(r.hints, ["note: кот 🐱"]);
    }

    #[test]
    fn empty_and_whitespace_texts() {
        let r = ErrorReport::parse("");
        assert_eq!((r.errors, r.message.as_str()), (1, ""));
        let r = ErrorReport::parse("\n  \n");
        assert_eq!((r.errors, r.line), (1, 0));
        assert!(r.to_json().contains("\"errors\":1"));
    }

    #[test]
    fn crlf_text_is_parsed() {
        let r = ErrorReport::parse(
            "main.murka:3:9: runtime error: boom\r\n    3 | x\r\n  usage: u\r\n  at main.murka:3 in f\r\n",
        );
        assert_eq!((r.file.as_str(), r.line, r.col), ("main.murka", 3, 9));
        assert_eq!(r.message, "boom");
        assert_eq!(r.hints, ["usage: u"]);
        assert_eq!(r.trace.len(), 1);
    }

    #[test]
    fn overflowing_numbers_are_not_a_header() {
        let r = ErrorReport::parse("a.murka:99999999999:1: error: m\n");
        // The line does not fit u32: the text is not read as a header, but never panics.
        assert_eq!(r.line, 0);
        assert_eq!(r.errors, 1);
    }

    /// BUG candidate: a compile error whose message contains ": runtime error: " is not a header
    /// (`header` tries the separators in turn and `find_map` stops at the first one that splits).
    #[test]
    fn message_that_mentions_the_other_kind() {
        let r = ErrorReport::parse("main.murka:4:1: error: unexpected ': runtime error: ' here\n");
        assert_eq!(
            (r.file.as_str(), r.line, r.col),
            ("main.murka", 4, 1),
            "{r:?}"
        );
    }

    #[test]
    fn trace_of_later_errors_is_not_mixed_in() {
        let t = "a.murka:1:1: error: first\n  note: n1\nb.murka:2:2: error: second\n  note: n2\n  at b.murka:2 in f\n";
        let r = ErrorReport::parse(t);
        assert_eq!(r.hints, ["note: n1"]);
        assert!(r.trace.is_empty());
        assert_eq!(r.errors, 2);
    }

    #[test]
    fn real_engine_error_renders_back() {
        // A trace entry with a path that has spaces and a function with " in " in it.
        assert_eq!(
            trace_entry("  at my dir/a.murka:7 in <module>"),
            Some(("my dir/a.murka".into(), 7, "<module>".into()))
        );
        assert_eq!(trace_entry("  at a.murka:x in f"), None);
        assert_eq!(trace_entry("at a.murka:1 in f"), None);
    }
}
