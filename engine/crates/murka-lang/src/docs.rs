//! API documentation of every built-in (`docs/murkapl.md` §22.1): one [`Doc`] per native
//! function, module, method, property and handler event, with how to write it, what it does
//! and an example. The tables live next to the code that registers the natives (the core
//! library here, the engine bindings in `murka-core`), and a test of each crate checks that
//! every registered native has an entry ([`crate::Vm::undocumented`]).
//!
//! Errors use the docs **only when they are built** (wrong argument count or type, calling a
//! module, an unknown member, an undefined name): nothing here runs on the VM's hot path.
//! The editor (M13) can reuse the same index for autocomplete and tooltips.

use std::collections::HashMap;

use murka_i18n::{Lang, Msg, t, tr};

/// Most hint lines shown under one error (usage, variants, example and notes together).
pub const MAX_HINT_LINES: usize = 6;

/// Most members listed under `usage:` for a misspelled member with no close match (all
/// members of a class that has this few: `Text`'s text, font, scale and color). With the
/// `usage:` and `example:` lines this fills [`MAX_HINT_LINES`].
pub const MAX_LISTED_MEMBERS: usize = 4;

/// What a documented name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    /// A function in the prelude or in a module (`print`, `math.round`, `create.Text`).
    Function,
    /// A method of a value or an object (`list.push`, `GameObject.move`).
    Method,
    /// A property (`GameObject.alpha`, `camera.zoom`).
    Property,
    /// A module (`math`, `create`): its usage lists its main members.
    Module,
    /// An event handler form (`func pressed("Name")`).
    Handler,
    /// A constant or a value in the prelude (`math.pi`, `dynamic`).
    Constant,
    /// How to write a kind of argument, by parameter name (`param.color`): its summary is
    /// shown as a note when an argument of that name is wrong or split into several values.
    Param,
    /// A common mistake (a habit from another language): `mistake.<scope>.<word>`, where the
    /// scope is `name` (an undefined bare name), a built-in type (`list`, `string`, `map`), a
    /// module (`math`) or an engine class (`GameObject`). The usage is the right way to write
    /// it and the summary says what to do; errors about `word` in that scope show them
    /// instead of a "did you mean" guess (`x.length` → "use len(x)").
    Mistake,
}

/// The documentation of one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Doc {
    /// The qualified name: `print`, `math.round`, `list.push`, `string.upper`, `create.Text`,
    /// `GameObject.alpha`, `Texture.scale`, `handler.pressed`.
    pub name: &'static str,
    pub kind: DocKind,
    /// How to write it: `random.int(min, max)`, `obj.alpha = percent`. The parameter names
    /// of a function are read from here (`argument 5 (color)`).
    pub usage: &'static str,
    /// A few words: "whole number from min to max".
    pub summary: &'static str,
    /// One line of real code.
    pub example: &'static str,
    /// Other names shown under "usage:" with this one: a module lists its main members.
    pub variants: &'static [&'static str],
    /// Shown as `note: ...` lines.
    pub notes: &'static [&'static str],
    /// Words a beginner may write instead (`opacity` for `alpha`), for "did you mean".
    pub aliases: &'static [&'static str],
    /// Other ways to write the same call with another number of arguments
    /// (`create.Picture(name, x, y, path, width, height)`), shown as more `usage:` lines.
    /// When set, the call takes exactly the argument counts of these forms and `usage`.
    pub more_usage: &'static [&'static str],
    /// For a [`DocKind::Param`]: beginners often write this kind of argument as several
    /// values (a color as three numbers), so the note is shown when a call of a function
    /// with such a parameter has too many arguments.
    pub split: bool,
}

/// The hint label `usage:` in the process language. Rendered here so that a label and the
/// indent of the continuation lines under it stay together (`Doc::usage_lines`).
pub fn usage_label() -> String {
    t!(DocsLabelUsage)
}

/// The hint label `example:` in the process language.
pub fn example_label() -> String {
    t!(DocsLabelExample)
}

/// The hint label `note:` in the process language.
pub fn note_label() -> String {
    t!(DocsLabelNote)
}

/// `note: text` with the translated label.
pub fn note_line(text: &str) -> String {
    format!("{} {text}", note_label())
}

/// The catalogue key of a text of the doc `name`: `suffix` is `summary`, `note1`, `note2`,
/// ... (`docs.math.round.summary`). Two spellings of one name must not make the same
/// generated `Msg` variant (`create.Text` / `create.text`, `isOnFloor` / `is_on_floor`),
/// so a part that starts with an uppercase letter is written `cap_` + lowercase letter
/// (`Text` becomes `cap_text`) and every `_` of the name becomes `_us_`.
pub fn doc_key(name: &str, suffix: &str) -> String {
    let mut key = String::from("docs");
    for part in name.split('.') {
        key.push('.');
        let mut chars = part.chars();
        match chars.next() {
            Some(c) if c.is_ascii_uppercase() => {
                key.push_str("cap_");
                key.push(c.to_ascii_lowercase());
            }
            Some(c) => push_key_char(&mut key, c),
            None => {}
        }
        chars.for_each(|c| push_key_char(&mut key, c));
    }
    key.push('.');
    key.push_str(suffix);
    key
}

fn push_key_char(key: &mut String, c: char) {
    if c == '_' {
        key.push_str("_us_");
    } else {
        key.push(c);
    }
}

/// The text `suffix` of the doc `name` in the process language; the English constant is
/// shown for English and when the catalogue has no such key (a doc made after the
/// catalogue, a test table).
fn doc_text(name: &str, suffix: &str, english: &'static str) -> String {
    if murka_i18n::lang() == Lang::En {
        return english.to_owned();
    }
    match Msg::from_key(&doc_key(name, suffix)) {
        Some(msg) => tr(msg, &[]),
        None => english.to_owned(),
    }
}

impl Doc {
    const fn new(
        name: &'static str,
        kind: DocKind,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc {
            name,
            kind,
            usage,
            summary,
            example,
            variants: &[],
            notes: &[],
            aliases: &[],
            more_usage: &[],
            split: false,
        }
    }

    pub const fn function(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Function, usage, summary, example)
    }

    pub const fn method(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Method, usage, summary, example)
    }

    pub const fn property(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Property, usage, summary, example)
    }

    pub const fn constant(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Constant, usage, summary, example)
    }

    pub const fn handler(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Handler, usage, summary, example)
    }

    /// How to write the arguments called `param` (the name is `param.<param>`).
    pub const fn param_note(name: &'static str, note: &'static str) -> Doc {
        Doc::new(name, DocKind::Param, "", note, "")
    }

    /// A common mistake (see [`DocKind::Mistake`]): `name` is `mistake.<scope>.<word>`,
    /// `usage` the right way to write it, `summary` what to do instead ("use len(list)").
    pub const fn mistake(
        name: &'static str,
        usage: &'static str,
        summary: &'static str,
        example: &'static str,
    ) -> Doc {
        Doc::new(name, DocKind::Mistake, usage, summary, example)
    }

    /// A module; `variants` are the members its usage shows.
    pub const fn module(
        name: &'static str,
        summary: &'static str,
        example: &'static str,
        variants: &'static [&'static str],
    ) -> Doc {
        Doc {
            variants,
            ..Doc::new(name, DocKind::Module, name, summary, example)
        }
    }

    pub const fn variants(self, variants: &'static [&'static str]) -> Doc {
        Doc { variants, ..self }
    }

    pub const fn notes(self, notes: &'static [&'static str]) -> Doc {
        Doc { notes, ..self }
    }

    pub const fn aliases(self, aliases: &'static [&'static str]) -> Doc {
        Doc { aliases, ..self }
    }

    /// See [`Doc::more_usage`].
    pub const fn more_usage(self, more_usage: &'static [&'static str]) -> Doc {
        Doc { more_usage, ..self }
    }

    /// See [`Doc::split`].
    pub const fn often_split(self) -> Doc {
        Doc {
            split: true,
            ..self
        }
    }

    /// [`Doc::summary`] in the process language.
    pub fn summary_text(&self) -> String {
        doc_text(self.name, "summary", self.summary)
    }

    /// Note `index` (0-based) of [`Doc::notes`] in the process language.
    pub fn note_text(&self, index: usize) -> String {
        let english = self.notes.get(index).copied().unwrap_or_default();
        doc_text(self.name, &format!("note{}", index + 1), english)
    }

    /// [`Doc::notes`] in the process language.
    pub fn notes_text(&self) -> Vec<String> {
        (0..self.notes.len()).map(|i| self.note_text(i)).collect()
    }

    /// The last part of the name (`round` for `math.round`).
    pub fn member(&self) -> &'static str {
        self.name.rsplit('.').next().unwrap_or(self.name)
    }

    /// The `usage:` hint lines: `usage: <usage>`, then each of [`Doc::more_usage`] lined up
    /// under it (indented by the width of the label, which may be translated).
    pub fn usage_lines(&self) -> Vec<String> {
        let label = usage_label();
        let indent = " ".repeat(label.chars().count() + 1);
        let mut lines = vec![format!("{label} {}", self.usage)];
        lines.extend(self.more_usage.iter().map(|u| format!("{indent}{u}")));
        lines
    }

    /// The argument counts the call takes when it has [`Doc::more_usage`] forms (sorted,
    /// without repeats); `None` otherwise.
    pub fn arg_counts(&self) -> Option<Vec<usize>> {
        if self.more_usage.is_empty() {
            return None;
        }
        let mut counts: Vec<usize> = std::iter::once(self.usage)
            .chain(self.more_usage.iter().copied())
            .map(|u| params_of(u).len())
            .collect();
        counts.sort_unstable();
        counts.dedup();
        Some(counts)
    }

    /// The parameter names in the usage (`["name", "x", "y"]` for `create.Square(name, x,
    /// y, ...)`), without default values; empty when the usage has no parentheses. With
    /// [`Doc::more_usage`], the form with the most parameters.
    pub fn params(&self) -> Vec<&'static str> {
        std::iter::once(self.usage)
            .chain(self.more_usage.iter().copied())
            .map(params_of)
            .max_by_key(Vec::len)
            .unwrap_or_default()
    }

    /// The name of parameter `n` (1-based); a trailing `...` parameter covers the rest.
    pub fn param(&self, n: usize) -> Option<&'static str> {
        let params = self.params();
        match params.get(n.checked_sub(1)?) {
            Some(p) if *p != "..." => Some(p),
            _ => params
                .iter()
                .rev()
                .find(|p| **p != "...")
                .filter(|_| params.last() == Some(&"..."))
                .copied(),
        }
    }
}

/// The parameter names of one usage form (see [`Doc::params`]).
fn params_of(usage: &'static str) -> Vec<&'static str> {
    let (Some(open), Some(close)) = (usage.find('('), usage.rfind(')')) else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    usage[open + 1..close]
        .split(',')
        .map(|p| p.split('=').next().unwrap_or("").trim())
        .map(|p| p.trim_start_matches('[').trim_end_matches(']').trim())
        .filter(|p| !p.is_empty())
        .collect()
}

/// "4 or 6 arguments", "1, 2 or 4 arguments" (see [`Doc::arg_counts`]).
pub fn counts_text(counts: &[usize]) -> String {
    match counts.split_last() {
        None => t!(LangCallArgsNone),
        Some((&last, [])) => t!(LangCallArgsExact, count = last),
        Some((&last, rest)) => {
            let words: Vec<String> = rest.iter().map(usize::to_string).collect();
            t!(LangCallArgsOneOf, list = words.join(", "), last = last)
        }
    }
}

/// "create.Picture() takes 4 or 6 arguments but 5 were given".
pub fn wrong_count_message(name: &str, counts: &[usize], argc: usize) -> String {
    let expected = counts_text(counts);
    t!(
        LangCallWrongCount,
        name = name,
        expected = expected,
        given = argc
    )
}

/// Every documented name, by qualified name. Later tables replace earlier entries of the
/// same name.
#[derive(Clone, Debug, Default)]
pub struct DocIndex {
    by_name: HashMap<&'static str, &'static Doc>,
}

impl DocIndex {
    pub fn add(&mut self, docs: &'static [Doc]) {
        for doc in docs {
            self.by_name.insert(doc.name, doc);
        }
    }

    pub fn get(&self, name: &str) -> Option<&'static Doc> {
        self.by_name.get(name).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Every entry, sorted by name (for the editor and for tests).
    pub fn all(&self) -> Vec<&'static Doc> {
        let mut docs: Vec<&'static Doc> = self.by_name.values().copied().collect();
        docs.sort_by_key(|d| d.name);
        docs
    }

    /// The entries directly under `prefix` (`math` → `math.round`, `math.pi`, ...), sorted.
    pub fn members(&self, prefix: &str) -> Vec<&'static Doc> {
        let mut docs: Vec<&'static Doc> = self
            .by_name
            .values()
            .copied()
            .filter(|d| {
                d.name
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .is_some_and(|rest| !rest.contains('.'))
            })
            .collect();
        docs.sort_by_key(|d| d.name);
        docs
    }

    /// The documented mistake `word` in `scope` (see [`DocKind::Mistake`]).
    pub fn mistake(&self, scope: &str, word: &str) -> Option<&'static Doc> {
        self.get(&format!("mistake.{scope}.{word}"))
            .filter(|d| d.kind == DocKind::Mistake)
    }

    /// The hint lines for `name` (see [`usage_hints`]); empty when it has no entry.
    pub fn hints(&self, name: &str) -> Vec<String> {
        self.get(name)
            .map(|d| usage_hints(self, d))
            .unwrap_or_default()
    }
}

/// `usage:` (one line, or the variants as a list with their summaries), `example:` and the
/// notes, at most [`MAX_HINT_LINES`] lines.
pub fn usage_hints(index: &DocIndex, doc: &Doc) -> Vec<String> {
    let mut lines = Vec::new();
    let mut shown: Vec<&Doc> = Vec::new();
    if doc.kind != DocKind::Module {
        shown.push(doc);
    }
    shown.extend(doc.variants.iter().filter_map(|v| index.get(v)));
    if shown.len() == 1 {
        lines.extend(shown[0].usage_lines());
    } else if !shown.is_empty() {
        lines.push(usage_label());
        lines.extend(listed(&shown[..shown.len().min(3)]));
    }
    lines.extend(example_lines(doc.example));
    lines.extend(doc.notes_text().iter().map(|n| note_line(n)));
    lines.truncate(MAX_HINT_LINES);
    lines
}

/// `example: code`, or `example:` and the indented lines of an example that spans several
/// lines (`func draw()` ... `end`).
pub fn example_lines(example: &str) -> Vec<String> {
    if example.is_empty() {
        return Vec::new();
    }
    if !example.contains('\n') {
        return vec![format!("{} {example}", example_label())];
    }
    let mut lines = vec![example_label()];
    lines.extend(example.lines().map(|l| format!("  {l}")));
    lines
}

/// The hint lines of a documented mistake: the right usage, the example and the notes.
pub fn mistake_hints(doc: &Doc) -> Vec<String> {
    let mut lines = doc.usage_lines();
    lines.extend(example_lines(doc.example));
    lines.extend(doc.notes_text().iter().map(|n| note_line(n)));
    lines.truncate(MAX_HINT_LINES);
    lines
}

/// Hints for a wrong call of `doc`: its usage and example, then the notes about the
/// parameters (`param.color`): of `bad_param`, or of every parameter when too many values
/// were given (a color written as three numbers, `RGB(255, 0, 0)` split up).
pub fn call_hints(
    index: &DocIndex,
    doc: &Doc,
    too_many: bool,
    bad_param: Option<&str>,
) -> Vec<String> {
    let mut lines = usage_hints(index, doc);
    let params = doc.params();
    let wanted: Vec<&str> = match bad_param {
        Some(p) => vec![p],
        None if too_many => params,
        None => Vec::new(),
    };
    let mut notes: Vec<String> = Vec::new();
    for p in wanted {
        let doc = index.get(&format!("param.{p}"));
        if let Some(d) = doc.filter(|d| bad_param.is_some() || d.split) {
            let note = note_line(&d.summary_text());
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    // The parameter notes matter more than the doc's own notes: keep them within the cap.
    let room = MAX_HINT_LINES.saturating_sub(notes.len());
    lines.truncate(room.max(1));
    lines.extend(notes);
    lines.truncate(MAX_HINT_LINES);
    lines
}

/// Hints for close matches of a misspelled name: the usage of each (with its summary) and
/// the example of the best one.
pub fn suggestion_hints(docs: &[&Doc]) -> Vec<String> {
    // Spellings of one call (`create.Square` and `create.square`) show their usage once.
    let mut unique: Vec<&Doc> = Vec::with_capacity(docs.len());
    for &doc in docs {
        if !unique.iter().any(|u| u.usage == doc.usage) {
            unique.push(doc);
        }
    }
    match unique.as_slice() {
        [] => Vec::new(),
        [one] => {
            let mut lines = one.usage_lines();
            lines.extend(example_lines(one.example));
            lines.truncate(MAX_HINT_LINES);
            lines
        }
        many => {
            let mut lines = vec![usage_label()];
            lines.extend(listed(&many[..many.len().min(MAX_LISTED_MEMBERS)]));
            lines.extend(example_lines(many[0].example));
            lines.truncate(MAX_HINT_LINES);
            lines
        }
    }
}

/// `  usage   # summary` lines with the comments lined up.
fn listed(docs: &[&Doc]) -> Vec<String> {
    let width = docs.iter().map(|d| d.usage.len()).max().unwrap_or(0);
    docs.iter()
        .map(|d| {
            if d.summary.is_empty() {
                format!("  {}", d.usage)
            } else {
                format!("  {:width$}  # {}", d.usage, d.summary_text())
            }
        })
        .collect()
}

/// Up to three candidates close to `name` (closest first; ties in candidate order), also
/// those whose doc lists `name` as an alias (`opacity` → `alpha`).
pub fn close_matches<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    alias_of: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    let limit = crate::resolver::max_suggestion_distance(name);
    let mut found: Vec<(usize, usize, &'a str)> = Vec::new();
    for (i, candidate) in candidates.into_iter().enumerate() {
        if candidate == name || found.iter().any(|f| f.2 == candidate) {
            continue;
        }
        let d = crate::resolver::edit_distance(name, candidate);
        if alias_of(candidate) || crate::lookalike::difference(name, candidate).is_some() {
            // An alias, or the same name with a letter of another script (`х` for `x`).
            found.push((0, i, candidate));
        } else if d <= limit || crate::resolver::same_ignoring_case(candidate, name) {
            found.push((d, i, candidate));
        }
    }
    found.sort();
    found.into_iter().take(3).map(|(_, _, c)| c).collect()
}

/// The hint lines of a wrong smooth change (`docs/engine-api.md` §8).
pub(crate) fn smooth_hints() -> Vec<String> {
    vec![
        format!(
            "{} object.property.smooth = new value, seconds",
            usage_label()
        ),
        format!(
            "{} Button.alpha.smooth = 0, 0.5        # fade out in half a second",
            example_label()
        ),
        note_line(&t!(DocsHintSmoothNote)),
    ]
}

/// The `usage:` and `example:` lines under errors about `every` (`docs/m16.md` §5.5).
pub(crate) fn every_hints() -> Vec<String> {
    vec![
        format!("{} every time unit do ... end", usage_label()),
        format!("{} every 1 s do timer += 1 end", example_label()),
        format!(
            "{} every 30 ms do create.Square(\"Enemy\", 0, 0, 100, 100) end",
            example_label()
        ),
        note_line(&t!(DocsEveryNote1)),
    ]
}

/// `'a', 'b' or 'c'`.
pub fn quoted_list(names: &[&str]) -> String {
    let quoted: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
    match quoted.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static DOCS: &[Doc] = &[
        Doc::module(
            "random",
            "random numbers",
            "var n = random.int(100, 400)",
            &["random.int", "random.float"],
        ),
        Doc::function(
            "random.int",
            "random.int(min, max)",
            "whole number from min to max",
            "var n = random.int(1, 6)",
        ),
        Doc::function(
            "random.float",
            "random.float()",
            "number from 0 to 1",
            "var f = random.float()",
        ),
        Doc::function(
            "print",
            "print(value, ...)",
            "shows values",
            "print(\"hi\")",
        ),
    ];

    fn index() -> DocIndex {
        let mut i = DocIndex::default();
        i.add(DOCS);
        i
    }

    #[test]
    fn params_come_from_the_usage() {
        let i = index();
        let int = i.get("random.int").unwrap();
        assert_eq!(int.params(), ["min", "max"]);
        assert_eq!(int.param(2), Some("max"));
        assert_eq!(int.param(3), None);
        let print = i.get("print").unwrap();
        assert_eq!(print.param(1), Some("value"));
        assert_eq!(print.param(7), Some("value"));
        assert!(i.get("random").unwrap().params().is_empty());
    }

    #[test]
    fn module_hints_list_the_variants() {
        let i = index();
        assert_eq!(
            i.hints("random"),
            [
                "usage:",
                "  random.int(min, max)  # whole number from min to max",
                "  random.float()        # number from 0 to 1",
                "example: var n = random.int(100, 400)",
            ]
        );
        assert_eq!(
            i.hints("random.int"),
            [
                "usage: random.int(min, max)",
                "example: var n = random.int(1, 6)"
            ]
        );
        let members: Vec<&str> = i.members("random").iter().map(|d| d.name).collect();
        assert_eq!(members, ["random.float", "random.int"]);
    }

    #[test]
    fn close_matches_use_distance_and_aliases() {
        let names = ["jump", "move", "alpha", "isTouching"];
        assert_eq!(close_matches("jmup", names, |_| false), ["jump"]);
        assert_eq!(close_matches("opacity", names, |c| c == "alpha"), ["alpha"]);
        assert!(close_matches("zzzzzz", names, |_| false).is_empty());
        assert_eq!(quoted_list(&["a", "b", "c"]), "'a', 'b' or 'c'");
    }

    #[test]
    fn doc_keys_keep_spellings_apart() {
        assert_eq!(doc_key("math.round", "summary"), "docs.math.round.summary");
        assert_eq!(
            doc_key("create.Text", "note2"),
            "docs.create.cap_text.note2"
        );
        assert_ne!(
            doc_key("create.text", "summary"),
            doc_key("create.Text", "summary")
        );
        assert_eq!(
            doc_key("mistake.name.is_on_floor", "summary"),
            "docs.mistake.name.is_us_on_us_floor.summary"
        );
    }

    #[test]
    fn english_texts_are_the_constants() {
        let doc = Doc::function("random.int", "random.int(min, max)", "a number", "x");
        assert_eq!(doc.summary_text(), "a number");
        let doc = doc.notes(&["one", "two"]);
        assert_eq!(doc.notes_text(), ["one", "two"]);
        // No catalogue key for a test table: the English constant is the fallback.
        assert_eq!(note_line("n"), "note: n");
    }
}
