//! Rename across scripts (`docs/scene-editor.md` §4.7) and `sceneUses`: the exact uses of
//! an object name are the bare names the compiler resolves to the object, the texts in
//! quotes of object-name arguments and the handler filters. Everything else that mentions
//! the name is listed as not changed.

use std::collections::{BTreeMap, HashSet};

use murka_i18n::t;
use murka_lang::ast::{Expr, ExprKind, FStringPart, StmtKind};
use murka_lang::{NameMeaning, NameUse, Span};

use super::Project;
use super::edit::{EditError, EditResult, Scope, script};
use super::json::Place;
use super::lit::quoted;
use super::names::{free_name, name_base, name_problem};
use super::read::{Object, SceneCode, Script, Sources, callee_path, module_names, parse_script};
use super::text::{Edit, apply};
use super::walk::walk_block;
use crate::vfs::{OverlayVfs, ResPath, Vfs};

/// Calls whose first argument names an object (`find.object("Cat")`); `isTouching` is a
/// method of any object (`Player.isTouching("Cat")`). Cross-checked against the API docs by
/// a test.
pub(crate) const NAME_ARG_CALLS: &[&str] = &[
    "find.object",
    "destroy.object",
    "camera.follow",
    ".isTouching",
];

/// True if `e` is a call whose first argument is an object name.
fn is_name_arg_call(e: &Expr) -> Option<&Expr> {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let first = args.first()?;
    let path = match &callee.kind {
        ExprKind::Field { name, .. } if name.name == "isTouching" => ".isTouching".to_owned(),
        // `isTouching("A")` in a class method (`self.` left out).
        ExprKind::Name(n) if n == "isTouching" => ".isTouching".to_owned(),
        _ => callee_path(callee)?.join("."),
    };
    NAME_ARG_CALLS.contains(&path.as_str()).then_some(first)
}

/// The member arguments of a group call (`create.Group("Menu", "Play", Title)` from the
/// second argument, `group.Menu.add("Coin")` every argument; `docs/m16.md` §6.7): texts
/// there name objects, so a renamed object stays in its groups.
fn group_member_args(e: &Expr) -> &[Expr] {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return &[];
    };
    match callee_path(callee).as_deref() {
        Some(["create", "Group" | "group"]) => args.get(1..).unwrap_or(&[]),
        Some(["group", _, "add" | "remove"]) => args,
        _ => &[],
    }
}

/// The project's files with `sources` laid over them.
fn overlay(project: &Project, sources: &Sources) -> Box<dyn Vfs> {
    let mut o = OverlayVfs::new(Box::new(project.vfs.clone()));
    for (path, text) in sources {
        if let Ok(p) = ResPath::new(path) {
            o.insert(p, text.as_bytes().to_vec());
        }
    }
    Box::new(o)
}

impl<'a> IntoIterator for &'a Sources {
    type Item = (&'a String, &'a String);
    type IntoIter = std::collections::btree_map::Iter<'a, String, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.files.iter()
    }
}

/// What the compiler makes of the watched names, per file in source order.
type Meanings = BTreeMap<String, Vec<NameUse>>;

fn meanings(project: &Project, sources: &Sources, names: &[&str]) -> Result<Meanings, EditError> {
    let watch: HashSet<String> = names.iter().map(|n| (*n).to_owned()).collect();
    let found = crate::script::project_name_uses(overlay(project, sources), &watch)
        .map_err(EditError::new)?;
    let mut out: Meanings = BTreeMap::new();
    for (file, u) in found.uses {
        out.entry(file).or_default().push(u);
    }
    for uses in out.values_mut() {
        uses.sort_by_key(|u| (u.span.line, u.span.col));
        uses.dedup_by(|a, b| a.span == b.span);
    }
    Ok(out)
}

/// Every script parsed; a file that does not parse refuses the rename (§4.7).
fn parse_all(sources: &Sources) -> Result<BTreeMap<String, Script>, EditError> {
    let mut out = BTreeMap::new();
    for (path, text) in sources {
        match parse_script(path, text) {
            Ok(s) => {
                out.insert(path.clone(), s);
            }
            Err(e) => {
                return Err(EditError::new(t!(
                    SceneRenameSyntaxError,
                    file = &e.file,
                    line = e.line
                ))
                .hint(e.message));
            }
        }
    }
    Ok(out)
}

/// The places that use `name`: exact uses to change (span of a bare name, or of a text in
/// quotes that becomes the quoted new name) and mentions that are only listed.
#[derive(Default)]
struct Found {
    /// (file, span, is a text in quotes)
    exact: Vec<(String, Span, bool)>,
    listed: Vec<(String, Span, String)>,
}

fn find_uses(
    scripts: &BTreeMap<String, Script>,
    meanings: &Meanings,
    name: &str,
    filters_too: bool,
    skip: &dyn Fn(&str, Span) -> bool,
) -> Found {
    let mut found = Found::default();
    // Bare names that mean the object.
    for (file, uses) in meanings {
        for u in uses {
            if u.name == name && u.meaning == NameMeaning::Object && !skip(file, u.span) {
                found.exact.push((file.clone(), u.span, false));
            }
        }
    }
    for (file, script) in scripts {
        let mut exact_texts: Vec<Span> = Vec::new();
        let mut all_texts: Vec<(Span, String)> = Vec::new();
        let mut creates: Vec<Span> = Vec::new();
        let mut visit = |e: &Expr, _inside: Option<&str>, _root: bool| {
            if let Some(first) = is_name_arg_call(e) {
                if matches!(&first.kind, ExprKind::Str(s) if s == name) {
                    exact_texts.push(first.span);
                }
            }
            for arg in group_member_args(e) {
                if matches!(&arg.kind, ExprKind::Str(s) if s == name) {
                    exact_texts.push(arg.span);
                }
            }
            if let ExprKind::Call { callee, args, .. } = &e.kind {
                let is_create = callee_path(callee).is_some_and(|p| p.first() == Some(&"create"));
                if is_create {
                    if let Some(a) = args.first() {
                        creates.push(a.span);
                    }
                }
            }
            match &e.kind {
                ExprKind::Str(s) if s == name => all_texts.push((e.span, t!(SceneRenameWhyText))),
                ExprKind::FString(parts)
                    if parts
                        .iter()
                        .any(|p| matches!(p, FStringPart::Text(t) if t.contains(name))) =>
                {
                    all_texts.push((e.span, t!(SceneRenameWhyFstring)))
                }
                _ => {}
            }
        };
        walk_block(&script.module.body, None, &mut visit);
        // Handler filters (not `.class(...)`, which name classes).
        let mut filters: Vec<Span> = Vec::new();
        let mut handler = |h: &murka_lang::ast::HandlerDecl| {
            if filters_too && !h.by_class {
                for (t, span) in &h.filters {
                    if t == name {
                        filters.push(*span);
                    }
                }
            }
        };
        for stmt in &script.module.body {
            match &stmt.kind {
                StmtKind::Handler(h) => handler(h),
                StmtKind::Class(c) => {
                    for m in &c.members {
                        if let murka_lang::ast::ClassMember::Handler(h) = m {
                            handler(h);
                        }
                    }
                }
                _ => {}
            }
        }
        for span in exact_texts.iter().chain(&filters) {
            if !skip(file, *span) {
                found.exact.push((file.clone(), *span, true));
            }
        }
        for (span, why) in all_texts {
            let used = exact_texts.contains(&span) || creates.contains(&span);
            if !used && !skip(file, span) {
                found.listed.push((file.clone(), span, why));
            }
        }
    }
    found
        .exact
        .sort_by(|a, b| (&a.0, a.1.line, a.1.col).cmp(&(&b.0, b.1.line, b.1.col)));
    found.exact.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    found
}

fn place(scripts: &BTreeMap<String, Script>, file: &str, span: Span, why: Option<&str>) -> Place {
    let text = scripts
        .get(file)
        .map(|s| s.text.line_text(span.line).trim().to_owned())
        .unwrap_or_default();
    Place {
        file: file.to_owned(),
        line: span.line,
        text,
        why: why.map(str::to_owned),
    }
}

/// The scene script's spans that belong to the blocks of the objects named `name`.
fn in_blocks(code: &SceneCode, name: &str) -> Vec<(u32, u32)> {
    code.objects
        .iter()
        .filter(|o| o.name == name)
        .map(|o| (o.span.line, o.last_line))
        .collect()
}

/// `sceneUses`: the places that use `name` outside its blocks (§4.4).
pub(crate) fn scene_uses(
    project: &Project,
    scene: &str,
    name: &str,
) -> Result<Vec<Place>, EditError> {
    uses_outside_blocks(project, scene, name, true)
}

/// The uses that mean "the oldest object of the name" (no handler filters, which react to
/// each object): a group member cannot move across another when there are any (§4.6).
pub(crate) fn oldest_uses(
    project: &Project,
    scene: &str,
    name: &str,
) -> Result<Vec<Place>, EditError> {
    uses_outside_blocks(project, scene, name, false)
}

fn uses_outside_blocks(
    project: &Project,
    scene: &str,
    name: &str,
    filters_too: bool,
) -> Result<Vec<Place>, EditError> {
    let code = super::edit::editable(project, scene)?;
    let (_, scene_path) = script(&code)?;
    let scene_path = scene_path.to_owned();
    let scripts = parse_all(&project.sources)?;
    let found_meanings = meanings(project, &project.sources, &[name])?;
    let blocks = in_blocks(&code, name);
    let creates: Vec<Span> = code
        .named_creates
        .iter()
        .filter(|(n, _, _)| n == name)
        .map(|(_, _, s)| *s)
        .collect();
    let skip = |file: &str, span: Span| {
        file == scene_path
            && (blocks
                .iter()
                .any(|(a, b)| span.line >= *a && span.line <= *b)
                || creates.contains(&span))
    };
    let found = find_uses(&scripts, &found_meanings, name, filters_too, &skip);
    Ok(found
        .exact
        .iter()
        .map(|(f, s, _)| place(&scripts, f, *s, None))
        .collect())
}

/// The spans of the texts `old` inside the literal `objects` lists of the scene's scrolls
/// (`Shop.objects = "Skin", "Back"` or a list literal): a scroll names its members, so a
/// renamed member must be renamed there too or it silently leaves the scroll.
fn scroll_list_spans(code: &SceneCode, scene_script: &Script, old: &str) -> Vec<Span> {
    let mut out = Vec::new();
    for scroll in code.objects.iter().filter(|o| o.base == "Scroll") {
        for a in &scroll.attached {
            let Some(applied) = &a.applied else { continue };
            if applied.prop != "objects" {
                continue;
            }
            let Some(StmtKind::Assign { values, .. }) =
                scene_script.module.body.get(a.stmt).map(|s| &s.kind)
            else {
                continue;
            };
            let mut push = |e: &Expr| {
                if matches!(&e.kind, ExprKind::Str(s) if s == old) {
                    out.push(e.span);
                }
            };
            for v in values {
                match &v.kind {
                    ExprKind::List(items) => items.iter().for_each(&mut push),
                    _ => push(v),
                }
            }
        }
    }
    out
}

pub(crate) fn rename(
    project: &Project,
    code: &SceneCode,
    o: &Object,
    new_name: &str,
    scope: Scope,
    check: bool,
) -> Result<EditResult, EditError> {
    let (scene_script, scene_path) = script(code)?;
    let scene_path = scene_path.to_owned();
    let old = o.name.as_str();
    if new_name == old {
        return Ok(EditResult {
            check: check.then(|| (Vec::new(), Vec::new())),
            ..EditResult::default()
        });
    }
    let modules = module_names(&scene_script.module);
    let taken: Vec<String> = code
        .named_creates
        .iter()
        .map(|(n, _, _)| n.clone())
        .collect();
    if let Some(why) = name_problem(new_name, &modules) {
        let base = name_base(new_name).unwrap_or_else(|| o.kind.as_str().to_owned());
        let is_taken = |n: &str| taken.iter().any(|t| t == n);
        return Err(EditError::new(why).hint(t!(
            SceneEditTryName,
            name = free_name(&base, false, &is_taken, &modules)
        )));
    }
    let scripts = parse_all(&project.sources)?;
    let group = o.group > 1;
    let with_uses = scope == Scope::Group || !group;

    // The scene script's own spans: create names and leading names of attached lines.
    let members: Vec<&Object> = match scope {
        Scope::Group => code.objects.iter().filter(|x| x.name == old).collect(),
        Scope::Object => vec![o],
    };
    let mut scene_spans: Vec<(Span, bool)> = Vec::new();
    match scope {
        Scope::Group => {
            for (n, _, s) in &code.named_creates {
                if n == old {
                    scene_spans.push((*s, true));
                }
            }
        }
        Scope::Object => scene_spans.push((o.args[0].span, true)),
    }
    for m in &members {
        for a in &m.attached {
            scene_spans.push((a.name_span, false));
        }
    }
    let before = meanings(project, &project.sources, &[old, new_name])?;
    let mut exact: Vec<(String, Span, bool)> = scene_spans
        .iter()
        .map(|(s, q)| (scene_path.clone(), *s, *q))
        .collect();
    let mut listed = Vec::new();
    if with_uses {
        let blocks = in_blocks(code, old);
        let scene_spans_only: Vec<Span> = scene_spans.iter().map(|(s, _)| *s).collect();
        let creates: Vec<Span> = code
            .named_creates
            .iter()
            .filter(|(n, _, _)| n == old)
            .map(|(_, _, s)| *s)
            .collect();
        // The names in the scrolls' `objects` lists: members follow a rename.
        let list_spans = scroll_list_spans(code, scene_script, old);
        let skip = |file: &str, span: Span| {
            file == scene_path
                && (scene_spans_only.contains(&span)
                    || creates.contains(&span)
                    || list_spans.contains(&span))
        };
        let found = find_uses(&scripts, &before, old, true, &skip);
        exact.extend(found.exact);
        exact.extend(list_spans.iter().map(|s| (scene_path.clone(), *s, true)));
        listed = found.listed;
        let _ = blocks;
    } else {
        // A group member renamed alone: the uses keep meaning the group.
    }
    exact.sort_by(|a, b| (&a.0, a.1.line, a.1.col).cmp(&(&b.0, b.1.line, b.1.col)));
    exact.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

    if check {
        let changed = exact
            .iter()
            .map(|(f, s, _)| place(&scripts, f, *s, None))
            .collect();
        let unchanged = listed
            .iter()
            .map(|(f, s, why)| place(&scripts, f, *s, Some(why.as_str())))
            .collect();
        let mut note = None;
        if group && scope == Scope::Object {
            note = Some(t!(SceneRenameNoteGroupKept, count = o.group - 1, old = old));
        }
        if taken.iter().any(|t| t == new_name) {
            let n = t!(SceneRenameNoteGroupMade, new = new_name);
            note = Some(match note {
                Some(x) => format!("{x}. {n}"),
                None => n,
            });
        }
        return Ok(EditResult {
            check: Some((changed, unchanged)),
            note,
            focus: Some(o.index),
            ..EditResult::default()
        });
    }

    // Apply per file.
    let mut new_sources = project.sources.clone();
    let mut files = BTreeMap::new();
    let mut by_file: BTreeMap<&str, Vec<(Span, bool)>> = BTreeMap::new();
    for (f, s, q) in &exact {
        by_file.entry(f.as_str()).or_default().push((*s, *q));
    }
    for (file, spans) in &by_file {
        let Some(s) = scripts.get(*file) else {
            return Err(EditError::unsafe_edit(format!("no script {file}")));
        };
        let edits: Vec<Edit> = spans
            .iter()
            .map(|(span, q)| {
                let text = if *q {
                    quoted(new_name)
                } else {
                    new_name.to_owned()
                };
                Edit::replace(s.text.range(*span), text)
            })
            .collect();
        let body = apply(&s.text.body, &edits)
            .ok_or_else(|| EditError::unsafe_edit("overlapping rename edits"))?;
        let full = if s.text.bom {
            format!("\u{feff}{body}")
        } else {
            body
        };
        new_sources.files.insert((*file).to_owned(), full.clone());
        files.insert((*file).to_owned(), full);
    }

    // Verify: every file parses, the scene reads back with the renamed objects, and every
    // watched bare name keeps its meaning (renamed ones now mean the object `new_name`).
    let again = super::edit::reread(project, &new_sources, &code.scene)?;
    if again.objects.len() != code.objects.len() {
        return Err(EditError::unsafe_edit("object count changed"));
    }
    let renamed: Vec<usize> = members.iter().map(|m| m.index).collect();
    for (a, b) in code.objects.iter().zip(&again.objects) {
        let want = if renamed.contains(&a.index) {
            new_name
        } else {
            a.name.as_str()
        };
        if b.name != want || b.kind != a.kind {
            return Err(EditError::unsafe_edit(format!(
                "object {} reads back as {}",
                a.name, b.name
            )));
        }
    }
    parse_all(&new_sources).map_err(|e| EditError::unsafe_edit(e.message))?;
    let after = meanings(project, &new_sources, &[old, new_name])?;
    let changed_bare: HashSet<(String, u32, u32)> = exact
        .iter()
        .filter(|(_, _, q)| !q)
        .map(|(f, s, _)| (f.clone(), s.line, s.col))
        .collect();
    let all_files: HashSet<&String> = before.keys().chain(after.keys()).collect();
    for file in all_files {
        let empty = Vec::new();
        let b = before.get(file).unwrap_or(&empty);
        let a = after.get(file).unwrap_or(&empty);
        for (i, ub) in b.iter().enumerate() {
            let renamed = changed_bare.contains(&(file.clone(), ub.span.line, ub.span.col));
            let (want_name, want_meaning) = if renamed {
                (new_name, NameMeaning::Object)
            } else {
                (ub.name.as_str(), ub.meaning)
            };
            match a.get(i) {
                Some(ua) if ua.name == want_name && ua.meaning == want_meaning => {}
                Some(ua) => {
                    return Err(EditError::new(t!(
                        SceneRenameNameIs,
                        file = file,
                        line = ua.span.line,
                        name = &ua.name,
                        meaning = ua.meaning.describe()
                    ))
                    .at(ua.span.line));
                }
                None => return Err(EditError::unsafe_edit("a use is gone")),
            }
        }
        if let Some(extra) = a.get(b.len()) {
            return Err(EditError::new(t!(
                SceneRenameWouldMeanObject,
                file = file,
                line = extra.span.line,
                name = &extra.name
            ))
            .at(extra.span.line));
        }
    }
    Ok(EditResult {
        files,
        focus: Some(o.index),
        note: None,
        check: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_argument_calls_are_documented() {
        let docs = crate::script::docs::DOCS;
        for call in NAME_ARG_CALLS {
            let found = match call.strip_prefix('.') {
                Some(method) => docs.iter().any(|d| d.name.ends_with(&format!(".{method}"))),
                None => docs.iter().any(|d| d.name == *call),
            };
            assert!(found, "{call} is not in the engine docs");
        }
    }
}
