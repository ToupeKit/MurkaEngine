//! Draw order (`docs/scene-editor.md` §4.6): moving an object's block among the other
//! blocks of the scene script, refused whenever the move could change what the code does.

use murka_lang::ast::{Expr, ExprKind, Stmt, StmtKind};

use super::Project;
use super::edit::{
    EditError, EditResult, apply_and_read, lines_range, others_unchanged, same_signature, script,
    signature,
};
use super::read::{Object, SceneCode, Top};
use super::text::{Edit, Text};
use super::walk::{bare_names, walk_stmt};

/// The texts in quotes of object-name arguments in `stmt`, outside function bodies.
fn name_texts(stmt: &Stmt) -> Vec<String> {
    let mut out = Vec::new();
    let mut visit = |e: &Expr, inside: Option<&str>, _root: bool| {
        if inside.is_some() {
            return;
        }
        if let ExprKind::Call { callee, args, .. } = &e.kind {
            let named = match &callee.kind {
                ExprKind::Field { name, .. } if name.name == "isTouching" => true,
                ExprKind::Name(n) if n == "isTouching" => true,
                _ => super::read::callee_path(callee).is_some_and(|p| {
                    matches!(
                        p.as_slice(),
                        ["find", "object"] | ["destroy", "object"] | ["camera", "follow"]
                    )
                }),
            };
            if named {
                if let Some(ExprKind::Str(s)) = args.first().map(|a| &a.kind) {
                    out.push(s.clone());
                }
            }
        }
    };
    walk_stmt(stmt, None, &mut visit);
    out
}

/// Every name `stmt` uses (bare names and object-name texts), outside function bodies.
fn uses(stmt: &Stmt) -> Vec<String> {
    let mut out = bare_names(stmt, true);
    out.extend(name_texts(stmt));
    out
}

/// The names a declaration binds.
fn binds(stmt: &Stmt) -> Vec<String> {
    match &stmt.kind {
        StmtKind::Func { name, .. } => vec![name.name.clone()],
        StmtKind::Class(c) => vec![c.name.name.clone()],
        _ => {
            let m = murka_lang::ast::Module {
                source: murka_lang::SourceId(0),
                body: vec![stmt.clone()],
            };
            super::read::module_names(&m)
        }
    }
}

/// True past the last line, and for the empty "line" after a final line break.
fn end_of_text(text: &Text, line: u32) -> bool {
    line > text.line_count()
        || (line == text.line_count() && !text.has_break(line) && text.line_text(line).is_empty())
}

/// A blank line of the text (not the empty end after the final line break).
fn blank_line(text: &Text, line: u32) -> bool {
    line >= 1 && !end_of_text(text, line) && text.is_blank(line)
}

fn refuse(a: &Object, line: u32, text: &str, why: &str) -> EditError {
    EditError::new(format!(
        "Can't move {}: line {line} `{}` {why}",
        a.name,
        text.trim()
    ))
    .at(line)
}

pub(crate) fn order(
    project: &Project,
    code: &SceneCode,
    a: &Object,
    to: usize,
) -> Result<EditResult, EditError> {
    let (scr, path) = script(code)?;
    let text = &scr.text;
    let body = &scr.module.body;
    let n = code.objects.len();
    if to >= n {
        return Err(EditError::new(format!(
            "there is no place {to} (the scene shows {n} objects)"
        )));
    }
    if to == a.index {
        return Ok(EditResult {
            files: [(path.to_owned(), text.full())].into_iter().collect(),
            focus: Some(a.index),
            ..EditResult::default()
        });
    }
    if a.fixed_locked {
        return Err(
            EditError::new(format!("Can't move {}: fixed is set in code", a.name))
                .at(a.span.line)
                .hint("move it in the code"),
        );
    }
    let down = to > a.index;
    // The crossed objects and lines.
    let crossed_objects: Vec<&Object> = if down {
        code.objects[a.index + 1..=to].iter().collect()
    } else {
        code.objects[to..a.index].iter().collect()
    };
    let (from_line, to_line) = if down {
        (
            a.last_line + 1,
            crossed_objects.last().map_or(a.last_line, |o| o.last_line),
        )
    } else {
        (
            crossed_objects
                .first()
                .map_or(a.first_line, |o| o.first_line),
            a.first_line.saturating_sub(1),
        )
    };
    // The names A's block uses and the names of the crossed objects.
    let a_stmts: Vec<&Stmt> = std::iter::once(&body[a.stmt])
        .chain(a.attached.iter().map(|x| &body[x.stmt]))
        .collect();
    let a_uses: Vec<String> = a_stmts.iter().flat_map(|s| uses(s)).collect();
    for (k, stmt) in body.iter().enumerate() {
        if stmt.span.end_line < from_line || stmt.span.line > to_line {
            continue;
        }
        let line = stmt.span.line;
        let line_text = text.line_text(line);
        // Rule 1: what may be crossed.
        let kind = &code.top[k];
        match kind {
            super::read::Top::Object(_)
            | Top::Attached(_)
            | Top::Camera
            | Top::Decl
            | Top::Plain(_) => {}
            Top::Other => {
                return Err(refuse(
                    a,
                    line,
                    line_text,
                    "is code the editor can't move objects across; move it in the code",
                ));
            }
        }
        // Rule 2: a crossed statement uses A's name, or binds a name A's block uses.
        if !matches!(kind, Top::Decl) && uses(stmt).contains(&a.name) {
            return Err(refuse(a, line, line_text, &format!("uses {}", a.name)));
        }
        let bound = match kind {
            Top::Plain(names) => names.clone(),
            Top::Decl => binds(stmt),
            _ => Vec::new(),
        };
        if let Some(b) = bound.iter().find(|b| a_uses.contains(b)) {
            return Err(refuse(
                a,
                line,
                line_text,
                &format!("sets '{b}', which {}'s lines use", a.name),
            ));
        }
    }
    // Rule 3: A's block uses a crossed object's name.
    for o in &crossed_objects {
        if o.name != a.name && a_uses.contains(&o.name) {
            return Err(refuse(
                a,
                o.span.line,
                text.line_text(o.span.line),
                &format!("creates {}, which {}'s lines use", o.name, a.name),
            ));
        }
        // Rule 5: an object whose section is unknown.
        if o.fixed_locked {
            return Err(refuse(
                a,
                o.span.line,
                text.line_text(o.span.line),
                "has fixed set in code",
            ));
        }
    }
    // Rule 4: a crossed member of A's group.
    if let Some(same) = crossed_objects.iter().find(|o| o.name == a.name) {
        let has_lines = |o: &Object| o.attached.iter().any(|x| x.applied.is_some());
        if has_lines(a) || has_lines(same) {
            return Err(EditError::new(format!(
                "Can't move {}: the first {} has lines that would then change another {}",
                a.name, a.name, a.name
            ))
            .at(same.span.line));
        }
        let used = super::rename::oldest_uses(project, &code.scene, &a.name)?;
        if let Some(u) = used.first() {
            return Err(EditError::new(format!(
                "Can't move {}: {} line {} `{}` means the oldest {}, which the move would change",
                a.name, u.file, u.line, u.text, a.name
            ))
            .at(u.line));
        }
    }

    // The move: cut A's lines, put them after the block now below it (or before the block
    // now above it when A becomes the lowest). A blank line that separated A from its
    // neighbours goes with it, so the file never starts with a blank line or gets two
    // blank lines in a row, and A gets a blank separator at its new place where the blocks
    // there are separated by one.
    let eol = text.eol();
    let after = a.last_line + 1;
    let blank_before = a.first_line > 1 && blank_line(text, a.first_line - 1);
    let blank_after = blank_line(text, after);
    let (cut_first, cut_last, separated) = if blank_after && (a.first_line == 1 || blank_before) {
        (a.first_line, after, true)
    } else if blank_before && end_of_text(text, after) {
        (a.first_line - 1, a.last_line, true)
    } else {
        (a.first_line, a.last_line, false)
    };
    let mut moved =
        text.body[text.line_start(a.first_line)..text.line_end_with_break(a.last_line)].to_owned();
    if !text.has_break(a.last_line) {
        moved.push_str(eol);
    }
    let cut = Edit::delete(lines_range(text, cut_first, cut_last));
    let put = if down {
        let last = to_line;
        let next = last + 1;
        let gap = if separated && (blank_line(text, next) || end_of_text(text, next)) {
            eol
        } else {
            ""
        };
        if text.has_break(last) {
            Edit::insert(text.line_end_with_break(last), format!("{gap}{moved}"))
        } else {
            let trimmed = moved.strip_suffix(eol).unwrap_or(&moved).to_owned();
            Edit::insert(
                text.line_end_with_break(last),
                format!("{eol}{gap}{trimmed}"),
            )
        }
    } else {
        let gap = if separated && (from_line == 1 || blank_line(text, from_line - 1)) {
            eol
        } else {
            ""
        };
        Edit::insert(text.line_start(from_line), format!("{moved}{gap}"))
    };
    let (full, again) = apply_and_read(project, code, &[cut, put])?;
    // Verify: the same objects in the new order, values unchanged.
    let mut expected: Vec<&Object> = code.objects.iter().filter(|o| o.index != a.index).collect();
    expected.insert(to, a);
    let after: Vec<&Object> = again.objects.iter().collect();
    others_unchanged(&expected, &after)?;
    if !same_signature(&signature(a), &signature(after[to])) {
        return Err(EditError::unsafe_edit(
            "the moved object reads back differently",
        ));
    }
    if again.camera.x != code.camera.x
        || again.camera.y != code.camera.y
        || again.camera.zoom != code.camera.zoom
    {
        return Err(EditError::unsafe_edit("the camera changed"));
    }
    Ok(EditResult {
        files: [(path.to_owned(), full)].into_iter().collect(),
        focus: Some(to),
        ..EditResult::default()
    })
}
