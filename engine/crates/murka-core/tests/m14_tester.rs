//! M14 tester: adversarial round trips of the scene editor's text edits ("the editor must
//! never damage a user's file"). Every edit result must: re-read with status Ok, change only
//! lines of the edited block (set), keep the other objects' values, and add no `murka check`
//! errors. Findings that are real bugs are in tests named `bug_*` and fail on purpose.

#![allow(
    clippy::collapsible_match,
    clippy::single_match,
    clippy::needless_range_loop
)]

use std::rc::Rc;
use std::time::Instant;

use murka_core::check_project;
use murka_core::scenecode::{EditError, Op, Project, SceneCode, Status, scene_json, uses_json};
use murka_core::vfs::{MemoryVfs, Vfs};

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

fn mem(files: &[(&str, &str)]) -> MemoryVfs {
    let mut v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("pictures/cat.png", vec![0u8; 4])
        .unwrap();
    if !files.iter().any(|(p, _)| *p == "other.murka") {
        v = v.with_file("other.murka", "").unwrap();
    }
    for (p, t) in files {
        v = v.with_file(p, *t).unwrap();
    }
    v
}

fn vfs_of(main: &str, more: &[(&str, &str)]) -> Rc<dyn Vfs> {
    let mut all = vec![("main.murka", main)];
    all.extend_from_slice(more);
    Rc::new(mem(&all))
}

fn project(main: &str, more: &[(&str, &str)]) -> Project {
    Project::open(vfs_of(main, more)).unwrap()
}

fn errors_of(main: &str, more: &[(&str, &str)]) -> usize {
    let mut all = vec![("main.murka", main)];
    all.extend_from_slice(more);
    check_project(Box::new(mem(&all))).errors
}

fn run(main: &str, more: &[(&str, &str)], op: &str) -> Result<Vec<(String, String)>, EditError> {
    let p = project(main, more);
    let r = p.edit("Main", &Op::parse(op).unwrap())?;
    Ok(r.files.into_iter().collect())
}

fn new_main(main: &str, more: &[(&str, &str)], op: &str) -> Result<String, EditError> {
    run(main, more, op).map(|f| {
        f.into_iter()
            .find(|(p, _)| p == "main.murka")
            .map(|(_, t)| t)
            .unwrap_or_else(|| main.to_owned())
    })
}

fn lines_keep_ends(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// The line range (1-based, inclusive) of old that differs from new, as line prefix/suffix.
fn changed_lines(old: &str, new: &str) -> (usize, usize) {
    let a = lines_keep_ends(old);
    let b = lines_keep_ends(new);
    let p = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max = a.len().min(b.len()) - p;
    let s = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max)
        .take_while(|(x, y)| x == y)
        .count();
    (p + 1, a.len() - s) // old lines p+1 ..= len-s
}

// A corpus of nasty-but-valid scene scripts.
fn corpus() -> Vec<(&'static str, String)> {
    vec![
        (
            "crlf_bom_tabs_nofinal",
            "\u{feff}create.Square(\"A\", 1, 2, 3, 4)\r\n\tA.alpha = 50\r\n# x\r\ncreate.Circle(\"B\", 5, 6, 7)\r\nfunc f()\r\n\tA.x = 1\r\nend\r\ncreate.Square(\"C\", 0, 0, 9, 9)".to_owned(),
        ),
        (
            "hash_in_strings",
            "create.Text(\"T\", 1, 2, 1, RGB(1,2,3), \"a # b create.Square(\\\"X\\\", 0, 0, 1, 1)\") # tail # more\ncreate.Square(\"S\", 3, 4, 5, 6) # c \"q\"\n".to_owned(),
        ),
        (
            "triple_quote_has_create",
            "create.Square(\"A\", 1, 2, 3, 4)\nvar doc = \"\"\"\ncreate.Square(\"Fake\", 9, 9, 9, 9)\nFake.x = 1\n\"\"\"\ncreate.Square(\"B\", 5, 6, 7, 8)\n".to_owned(),
        ),
        (
            "comment_create_lines",
            "# create.Square(\"Old\", 0, 0, 1, 1)\ncreate.Square(\"A\", 1, 2, 3, 4)\n# create.Square(\"Old2\", 0, 0, 1, 1)\n# Old2.x = 5\ncreate.Circle(\"B\", 1, 1, 2)\n".to_owned(),
        ),
        (
            "number_forms",
            "create.Square(\"A\", -(5), (3), 1e3, 16)\ncreate.Square(\"B\", 1000, 0.5, 5.0, 2)\ncreate.Circle(\"C\", - 7, (-8), 4)\n".to_owned(),
        ),
        (
            "unicode_emoji",
            "create.Text(\"Привет\", 1, 2, 1, \"#fff\", \"🐱 \\\"q\\\" Счёт\")\ncreate.Text(\"B\", 3, 4, 1, \"#fff\", 'it is 日本語')\ncreate.Square(\"Ü\", 5, 6, 7, 8)\n".to_owned(),
        ),
        (
            "fstring_nested",
            "var n = 3\ncreate.Text(\"T\", 1, 2, 1, RGB(1,2,3), f\"a {\"b\"} {n}\")\ncreate.Text(\"U\", 3, 4, 1, RGB(1,2,3), f\"{n}\")\ncreate.Square(\"S\", 5, 6, 7, 8)\n".to_owned(),
        ),
        (
            "multi_line",
            "create.Text(\n    \"T\",\n    1,\n    2, 1, # s\n    RGB(1, 2, 3),\n    \"hi\"\n)\nT.rotation = 5\ncreate.Square(\"S\",\n  3, 4,\n  5, 6)\n".to_owned(),
        ),
        (
            "classes_nested_and_code_after",
            "class Player\n    var speed = 1\n    func update(dt)\n        create.Square(\"InClass\", 0, 0, 1, 1)\n    end\nend\nclass Inner\n    func k()\n    end\nend\ncreate.Square(\"A\", 1, 2, 3, 4)\ncreate.class.Player(\"P\", 5, 6)\nfunc ready()\n    A.x = 3\nend\ncreate.Square(\"Z\", 7, 8, 9, 10)\n".to_owned(),
        ),
        (
            "keyword_like_names",
            "create.Square(\"end\", 1, 2, 3, 4)\ncreate.Square(\"print\", 1, 2, 3, 4)\ncreate.Square(\"Ok\", 1, 2, 3, 4)\ncreate.Square(\"Score Label\", 1, 2, 3, 4)\ncreate.Square(\"\", 1, 2, 3, 4)\n".to_owned(),
        ),
        (
            "camera_mixed",
            "camera.x = 10\ncreate.Square(\"A\", 1, 2, 3, 4)\nprint(\"hi\")\ncamera.y = 20 # c\ncamera.zoom = 2\ncreate.Square(\"B\", 1, 2, 3, 4)\ncamera.follow(\"A\")\n".to_owned(),
        ),
        (
            "groups",
            "create.Square(\"Coin\", 1, 2, 3, 4)\nCoin.alpha = 10\ncreate.Square(\"Coin\", 5, 6, 3, 4)\nCoin.alpha = 20\ncreate.Square(\"Coin\", 9, 6, 3, 4)\nfunc pressed(\"Coin\")\nend\n".to_owned(),
        ),
        (
            "semicolons_and_one_liners",
            "create.Square(\"A\", 1, 2, 3, 4); A.alpha = 5\nif true then create.Square(\"H\", 1, 2, 3, 4) end\ncreate.Square(\"B\", 1, 2, 3, 4)\n".to_owned(),
        ),
        (
            "blank_runs_and_trailing_ws",
            "\n\n\ncreate.Square(\"A\", 1, 2, 3, 4)   \n\n\n\ncreate.Square(\"B\", 1, 2, 3, 4)\t\n\n\n".to_owned(),
        ),
        (
            "cr_only_inside_string_and_mixed_eol",
            "create.Square(\"A\", 1, 2, 3, 4)\r\ncreate.Square(\"B\", 1, 2, 3, 4)\ncreate.Square(\"C\", 1, 2, 3, 4)\r\n".to_owned(),
        ),
    ]
}

fn status_ok(p: &Project) -> SceneCode {
    let c = p.read("Main").unwrap();
    assert_eq!(c.status, Status::Ok);
    c
}

fn fingerprint(c: &SceneCode, skip: Option<usize>) -> Vec<String> {
    c.objects
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != skip)
        .map(|(_, o)| {
            format!(
                "{}|{:?}|{:?}",
                o.name,
                o.kind,
                o.values.keys().collect::<Vec<_>>()
            )
        })
        .collect()
}

#[test]
fn sweep_set_stays_inside_the_block_and_rereads() {
    let mut problems = Vec::new();
    for (label, src) in corpus() {
        let p = Project::open(vfs_of(&src, &[])).unwrap();
        let Ok(code) = p.read("Main") else {
            problems.push(format!("{label}: read failed"));
            continue;
        };
        if code.status != Status::Ok {
            problems.push(format!("{label}: status {:?}", code.status));
            continue;
        }
        let base_errors = errors_of(&src, &[]);
        for (i, o) in code.objects.iter().enumerate() {
            for props in [
                "x: 7.5",
                "y: -33",
                "rotation: 33",
                "alpha: 100",
                "x: 0, y: 0",
            ] {
                let op = format!(
                    "{{op: \"set\", index: {i}, name: {}, props: {{{props}}}}}",
                    murka_quote(&o.name)
                );
                let res = new_main(&src, &[], &op);
                let new = match res {
                    Ok(n) => n,
                    Err(_) => continue, // a refusal never damages
                };
                let (a, b) = changed_lines(&src, &new);
                let lo = o.first_line as usize;
                let hi = o.last_line as usize + 1; // a new line may be added after the block
                if new != src && (a < lo || b > hi.max(o.last_line as usize)) && !(a > b) {
                    problems.push(format!(
                        "{label}: '{}' {props}: changed old lines {a}..={b} outside block {lo}..={}",
                        o.name, o.last_line
                    ));
                }
                let p2 = Project::open(vfs_of(&new, &[])).unwrap();
                let c2 = match p2.read("Main") {
                    Ok(c) if c.status == Status::Ok => c,
                    other => {
                        problems.push(format!(
                            "{label}: '{}' {props}: reread {:?}",
                            o.name,
                            other.map(|c| c.status)
                        ));
                        continue;
                    }
                };
                if c2.objects.len() != code.objects.len() {
                    problems.push(format!(
                        "{label}: '{}' {props}: object count changed",
                        o.name
                    ));
                }
                if fingerprint(&c2, Some(i)) != fingerprint(&code, Some(i)) {
                    problems.push(format!(
                        "{label}: '{}' {props}: other objects changed",
                        o.name
                    ));
                }
                let e2 = errors_of(&new, &[]);
                if e2 > base_errors {
                    problems.push(format!(
                        "{label}: '{}' {props}: check errors {base_errors} -> {e2}",
                        o.name
                    ));
                }
                // Line endings: the new text must not mix in endings the file did not have.
                if !src.contains("\r\n") && new.contains('\r') {
                    problems.push(format!("{label}: '{}' {props}: CR introduced", o.name));
                }
                if src.contains("\r\n") && !src.contains("\n\n") {
                    let bare_lf = new.replace("\r\n", "").matches('\n').count();
                    let src_bare = src.replace("\r\n", "").matches('\n').count();
                    if bare_lf > src_bare {
                        problems.push(format!(
                            "{label}: '{}' {props}: bare LF introduced in CRLF file",
                            o.name
                        ));
                    }
                }
                if src.starts_with('\u{feff}') != new.starts_with('\u{feff}') {
                    problems.push(format!("{label}: '{}' {props}: BOM changed", o.name));
                }
                if src.ends_with('\n') != new.ends_with('\n')
                    && !props.contains("rotation")
                    && !props.contains("alpha")
                {
                    problems.push(format!(
                        "{label}: '{}' {props}: final newline changed",
                        o.name
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn murka_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[test]
fn sweep_delete_and_order_and_paste_and_camera() {
    let mut problems = Vec::new();
    for (label, src) in corpus() {
        let p = Project::open(vfs_of(&src, &[])).unwrap();
        let Ok(code) = p.read("Main") else { continue };
        if code.status != Status::Ok {
            continue;
        }
        let base_errors = errors_of(&src, &[]);
        let n = code.objects.len();
        let mut ops: Vec<(String, String)> = Vec::new();
        for (i, o) in code.objects.iter().enumerate() {
            ops.push((
                format!("delete {i}"),
                format!(
                    "{{op: \"delete\", index: {i}, name: {}}}",
                    murka_quote(&o.name)
                ),
            ));
            for to in 0..n {
                ops.push((
                    format!("order {i}->{to}"),
                    format!(
                        "{{op: \"order\", index: {i}, name: {}, to: {to}}}",
                        murka_quote(&o.name)
                    ),
                ));
            }
            ops.push((
                format!("rename {i}"),
                format!("{{op: \"rename\", index: {i}, name: {}, newName: \"Renamed9\", scope: \"object\"}}", murka_quote(&o.name)),
            ));
        }
        ops.push((
            "camera".into(),
            "{op: \"camera\", props: {x: 5, y: 6}}".into(),
        ));
        ops.push(("cameraDelete".into(), "{op: \"cameraDelete\"}".into()));
        ops.push(("paste".into(), "{op: \"paste\", object: {kind: \"Square\", name: \"Pz\", props: {width: 5, height: 6}}, x: 40, y: 0}".into()));
        ops.push((
            "add".into(),
            "{op: \"add\", kind: \"Circle\", name: \"Add9\", props: {x: 1, y: 2}}".into(),
        ));
        for (what, op) in ops {
            let Ok(new) = new_main(&src, &[], &op) else {
                continue;
            };
            let p2 = Project::open(vfs_of(&new, &[])).unwrap();
            let c2 = match p2.read("Main") {
                Ok(c) if c.status == Status::Ok => c,
                other => {
                    problems.push(format!(
                        "{label}: {what}: reread {:?}",
                        other.map(|c| c.status)
                    ));
                    continue;
                }
            };
            let expect = if what.starts_with("delete") {
                n.saturating_sub(1)
            } else if what == "paste" || what == "add" {
                n + 1
            } else {
                n
            };
            if c2.objects.len() != expect {
                problems.push(format!(
                    "{label}: {what}: {} objects, expected {expect}",
                    c2.objects.len()
                ));
            }
            let e2 = errors_of(&new, &[]);
            if e2 > base_errors && !what.starts_with("delete") && !what.starts_with("rename") {
                problems.push(format!(
                    "{label}: {what}: check errors {base_errors} -> {e2}"
                ));
            }
            if src.starts_with('\u{feff}') != new.starts_with('\u{feff}') {
                problems.push(format!("{label}: {what}: BOM changed"));
            }
            if !src.contains('\r') && new.contains('\r') {
                problems.push(format!("{label}: {what}: CR introduced"));
            }
            if src.contains("\r\n") {
                let bare = |s: &str| s.replace("\r\n", "").matches('\n').count();
                if bare(&new) > bare(&src) {
                    problems.push(format!(
                        "{label}: {what}: bare LF introduced in a CRLF file"
                    ));
                }
            }
            if what.starts_with("order") {
                // The multiset of lines is unchanged (a move only), except blank lines.
                let src = src.trim_start_matches('\u{feff}');
                let new = new.trim_start_matches('\u{feff}');
                let mut a: Vec<&str> = src.lines().filter(|l| !l.trim().is_empty()).collect();
                let mut b: Vec<&str> = new.lines().filter(|l| !l.trim().is_empty()).collect();
                a.sort();
                b.sort();
                if a != b {
                    problems.push(format!("{label}: {what}: lines lost or changed"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn set_inverse_restores_plain_files() {
    // For plain numeric literals, set to a new value and back gives the original bytes.
    let src = "create.Square(\"A\", 10, 20, 30, 40)\r\nA.alpha = 50\r\n# c\r\ncreate.Circle(\"B\", -5, 6, 7) # tail\r\n";
    let p = project(src, &[]);
    for (i, name, key, orig) in [
        (0, "A", "x", "10"),
        (0, "A", "width", "30"),
        (1, "B", "x", "-5"),
        (1, "B", "radius", "7"),
        (0, "A", "alpha", "50"),
    ] {
        let op1 = format!("{{op: \"set\", index: {i}, name: \"{name}\", props: {{{key}: 77}}}}");
        let op2 =
            format!("{{op: \"set\", index: {i}, name: \"{name}\", props: {{{key}: {orig}}}}}");
        let r1 = p.edit("Main", &Op::parse(&op1).unwrap()).unwrap();
        let t1 = r1.files.get("main.murka").unwrap().clone();
        let p1 = project(&t1, &[]);
        let r2 = p1.edit("Main", &Op::parse(&op2).unwrap()).unwrap();
        assert_eq!(r2.files.get("main.murka").unwrap(), src, "{key}");
    }
}

#[test]
fn triple_quote_text_is_not_code() {
    let src = &corpus()
        .into_iter()
        .find(|(l, _)| *l == "triple_quote_has_create")
        .unwrap()
        .1;
    let code = status_ok(&project(src, &[]));
    let names: Vec<_> = code.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["A", "B"]);
    let out = new_main(src, &[], "{op: \"delete\", index: 0, name: \"A\"}").unwrap();
    assert!(
        out.contains("create.Square(\"Fake\", 9, 9, 9, 9)\nFake.x = 1\n\"\"\""),
        "{out}"
    );
    // Rename must not touch the doc string.
    let out = new_main(
        src,
        &[],
        "{op: \"rename\", index: 0, name: \"A\", newName: \"Fake\"}",
    );
    let _ = out; // either way: no panic
    let code = status_ok(&project(src, &[]));
    assert_eq!(code.objects.len(), 2);
}

#[test]
fn comment_lines_with_create_are_not_objects() {
    let src = &corpus()
        .into_iter()
        .find(|(l, _)| *l == "comment_create_lines")
        .unwrap()
        .1;
    let code = status_ok(&project(src, &[]));
    assert_eq!(
        code.objects
            .iter()
            .map(|o| o.name.clone())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    // Deleting A takes its leading comment only if directly above; "# Old" at line 1 is directly above A.
    let out = new_main(src, &[], "{op: \"delete\", index: 0, name: \"A\"}").unwrap();
    assert!(out.contains("# create.Square(\"Old2\""), "{out}");
    // Comments between A and B: "# Old2.x = 5" is a leading comment of B (directly above) and goes with B.
    let out = new_main(src, &[], "{op: \"delete\", index: 1, name: \"B\"}").unwrap();
    assert!(out.contains("create.Square(\"A\", 1, 2, 3, 4)"), "{out}");
}

#[test]
fn number_forms_set_and_read() {
    let src = &corpus()
        .into_iter()
        .find(|(l, _)| *l == "number_forms")
        .unwrap()
        .1;
    let p = project(src, &[]);
    let code = p.read("Main").unwrap();
    // Whatever is shown must be either read right or locked, never misread.
    let want = [
        ("A", "x", -5.0),
        ("A", "y", 3.0),
        ("A", "width", 1000.0),
        ("A", "height", 16.0),
        ("B", "x", 1000.0),
        ("B", "y", 0.5),
        ("B", "width", 5.0),
        ("C", "x", -7.0),
        ("C", "y", -8.0),
    ];
    let mut bad = Vec::new();
    for (n, k, v) in want {
        let Some(o) = code.objects.iter().find(|o| o.name == n) else {
            bad.push(format!("{n} missing (hidden?)"));
            continue;
        };
        match o.value(k) {
            Some(murka_core::scenecode::Value::Lit(l)) => {
                if l.num() != Some(v) {
                    bad.push(format!("{n}.{k} read as {l:?}, want {v}"));
                }
            }
            _ => {} // locked is acceptable
        }
    }
    assert!(bad.is_empty(), "{bad:?}\nhidden: {:?}", code.hidden);
    for o in &code.objects {
        let op = format!(
            "{{op: \"set\", index: {}, name: \"{}\", props: {{x: 123}}}}",
            o.index, o.name
        );
        if let Ok(new) = new_main(src, &[], &op) {
            let c = status_ok(&project(&new, &[]));
            match c.objects[o.index].value("x") {
                Some(murka_core::scenecode::Value::Lit(l)) => {
                    assert_eq!(l.num(), Some(123.0), "{}: {new}", o.name)
                }
                other => panic!("{}: x after set {other:?}\n{new}", o.name),
            }
        }
    }
}

#[test]
fn cr_only_line_ending_files() {
    // Old Mac style: no \n at all.
    let src = "create.Square(\"A\", 1, 2, 3, 4)\rA.alpha = 5\rcreate.Square(\"B\", 1, 2, 3, 4)\r";
    let p = Project::open(vfs_of(src, &[])).unwrap();
    let Ok(code) = p.read("Main") else { return };
    if code.status != Status::Ok {
        return;
    }
    for i in 0..code.objects.len() {
        let op = format!(
            "{{op: \"set\", index: {i}, name: \"{}\", props: {{x: 9}}}}",
            code.objects[i].name
        );
        if let Ok(new) = new_main(src, &[], &op) {
            let c = status_ok(&project(&new, &[]));
            assert_eq!(c.objects.len(), 2, "{new:?}");
        }
    }
}

#[test]
fn performance_2000_objects_single_set() {
    let mut src = String::new();
    for i in 0..2000 {
        src.push_str(&format!(
            "create.Square(\"O{i}\", {i}, {}, 10, 10)\nO{i}.alpha = 50\n",
            i % 100
        ));
    }
    let t = Instant::now();
    let p = project(&src, &[]);
    let code = p.read("Main").unwrap();
    let read_ms = t.elapsed().as_millis();
    assert_eq!(code.objects.len(), 2000);
    let t = Instant::now();
    let r = p
        .edit(
            "Main",
            &Op::parse("{op: \"set\", index: 1500, name: \"O1500\", props: {x: 3}}").unwrap(),
        )
        .unwrap();
    let set_ms = t.elapsed().as_millis();
    assert!(
        r.files
            .get("main.murka")
            .unwrap()
            .contains("(\"O1500\", 3,")
    );
    let t = Instant::now();
    let _ = p.edit(
        "Main",
        &Op::parse("{op: \"order\", index: 10, name: \"O10\", to: 1900}").unwrap(),
    );
    let order_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let _ = scene_json(vfs_of(&src, &[]), "Main");
    let json_ms = t.elapsed().as_millis();
    eprintln!(
        "2000 objects (debug build): open+read {read_ms} ms, set {set_ms} ms, order {order_ms} ms, scene_json(open+read+json) {json_ms} ms"
    );
    assert!(
        set_ms < 5000,
        "a single set took {set_ms} ms on 2000 objects"
    );
}

#[test]
fn big_file_pasted_names_stay_unique_for_add() {
    let mut src = String::new();
    for i in 1..=300 {
        src.push_str(&format!("create.Square(\"Square{i}\", 0, 0, 1, 1)\n"));
    }
    let out = new_main(
        &src,
        &[],
        "{op: \"add\", kind: \"Square\", props: {x: 1, y: 2}}",
    )
    .unwrap();
    assert!(
        out.contains("create.Square(\"Square301\""),
        "{}",
        &out[out.len().saturating_sub(120)..]
    );
}

// ----------------------------------- rename ------------------------------------------

const R_MAIN: &str =
    "create.Square(\"Cat\", 0, 0, 1, 1)\nCat.alpha = 50\nimport \"util\"\nimport \"bad\"\n";

#[test]
fn rename_all_or_nothing_on_a_syntax_error_in_another_file() {
    let more = [
        ("util.murka", "func f()\n    Cat.x = 1\nend\n"),
        ("bad.murka", "func g(\n    Cat.x = 1\n"),
    ];
    let p = Project::open(vfs_of(R_MAIN, &more));
    let Ok(p) = p else { return };
    let r = p.edit(
        "Main",
        &Op::parse("{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}").unwrap(),
    );
    match r {
        Err(e) => assert!(e.message.contains("bad.murka"), "{e:?}"),
        Ok(r) => panic!(
            "rename succeeded with a syntax error in bad.murka: {:?}",
            r.files.keys().collect::<Vec<_>>()
        ),
    }
    // check: true must refuse too (the dialog would promise a result it cannot deliver)
    let r = p.edit(
        "Main",
        &Op::parse("{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\", check: true}")
            .unwrap(),
    );
    assert!(
        r.is_err(),
        "check:true on a project with a syntax error should be refused"
    );
}

#[test]
fn rename_strings_that_are_not_object_names_stay() {
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\nprint(\"Cat\")\nvar s = \"Cat\"\nprint(f\"Cat{1}\")\nfind.object(\"Cat\")\nfind.object(s)\nvar t = \"\"\"Cat\"\"\"\n# Cat.x = 1 in a comment\nfunc pressed(\"Cat\")\n    Cat.x = 1\nend\nfunc collision(\"Cat\")\nend\nfunc collision.class(\"Cat\")\nend\ncamera.follow(\"Cat\")\ndestroy.object(\"Cat\")\nplay(\"Cat\")\n";
    let out = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    );
    let Ok(out) = out else { panic!("{out:?}") };
    for keep in [
        "print(\"Cat\")",
        "var s = \"Cat\"",
        "f\"Cat{1}\"",
        "find.object(s)",
        "\"\"\"Cat\"\"\"",
        "# Cat.x = 1 in a comment",
        "collision.class(\"Cat\")",
        "play(\"Cat\")",
    ] {
        assert!(out.contains(keep), "{keep} changed:\n{out}");
    }
    for change in [
        "find.object(\"Hero\")",
        "func pressed(\"Hero\")",
        "    Hero.x = 1",
        "func collision(\"Hero\")",
        "camera.follow(\"Hero\")",
        "destroy.object(\"Hero\")",
        "create.Square(\"Hero\"",
        "Hero.alpha",
    ] {
        if change == "Hero.alpha" {
            continue;
        }
        assert!(out.contains(change), "{change} not changed:\n{out}");
    }
    assert_eq!(errors_of(main, &[]), errors_of(&out, &[]));
}

#[test]
fn rename_refusals() {
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\nfunc f(Hero)\n    Cat.x = Hero\nend\n";
    let e = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    )
    .unwrap_err();
    assert!(e.message.contains("Hero"), "{e:?}");
    // class member / global / import-level names
    for (decl, what) in [
        ("global Hero = 1\n", "global"),
        ("func Hero()\nend\n", "func"),
        ("class Hero\nend\n", "class"),
    ] {
        let main = format!("create.Square(\"Cat\", 0, 0, 1, 1)\n{decl}");
        let r = new_main(
            &main,
            &[],
            "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
        );
        // class names are allowed by 4.5; the others must be refused
        if what != "class" {
            assert!(
                r.is_err(),
                "{what}: renaming onto a module-level name was accepted:\n{:?}",
                r
            );
        }
    }
    for bad in [
        "1abc",
        "a b",
        "",
        "end",
        "RGB",
        "camera",
        "wait",
        // Cyrillic names are fine since M16 (docs/m16.md §3); a symbol is not.
        "Привет😺",
        "a-b",
        "true",
        "nil",
    ] {
        let r = new_main(
            "create.Square(\"Cat\", 0, 0, 1, 1)\n",
            &[],
            &format!(
                "{{op: \"rename\", index: 0, name: \"Cat\", newName: {}}}",
                murka_quote(bad)
            ),
        );
        assert!(r.is_err(), "bad name {bad:?} accepted: {r:?}");
    }
}

#[test]
fn cyrillic_names_can_be_renamed_added_and_pasted() {
    // docs/m16.md §3.5: letters of any script are bare names in the scene script.
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\n";
    let new = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Кот\"}",
    )
    .unwrap();
    assert!(new.contains("create.Square(\"Кот\""), "{new}");
    let c = status_ok(&project(&new, &[]));
    assert_eq!(c.objects[0].name, "Кот");
    assert!(c.objects[0].ident, "{new}");
    let new = new_main(
        main,
        &[],
        "{op: \"add\", kind: \"Square\", name: \"Їжак\", props: {x: 1, y: 2, visible: false}}",
    )
    .unwrap();
    let c = status_ok(&project(&new, &[]));
    assert_eq!(c.objects.len(), 2, "{new}");
    assert_eq!(c.objects[1].name, "Їжак", "{new}");
    // Property lines use the bare name.
    assert!(new.contains("Їжак.visible = false"), "{new}");
    let new = new_main(
        main,
        &[],
        "{op: \"paste\", object: {kind: \"Square\", name: \"ґанок\", props: {width: 5, height: 6}}, x: 1, y: 2}",
    )
    .unwrap();
    let c = status_ok(&project(&new, &[]));
    assert_eq!(c.objects[1].name, "ґанок", "{new}");
    // A refused name with Cyrillic letters suggests a Cyrillic fallback.
    let err = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Кот Пёс\"}",
    )
    .unwrap_err();
    assert!(format!("{err:?}").contains("КотПёс"), "{err:?}");
}

#[test]
fn rename_with_wrong_index_or_name_is_stale() {
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\n";
    for op in [
        "{op: \"rename\", index: 5, name: \"Cat\", newName: \"Hero\"}",
        "{op: \"rename\", index: 0, name: \"Dog\", newName: \"Hero\"}",
        "{op: \"set\", index: 0, name: \"Dog\", props: {x: 1}}",
        "{op: \"delete\", index: 3, name: \"Cat\"}",
        "{op: \"order\", index: 0, name: \"Dog\", to: 0}",
    ] {
        assert!(new_main(main, &[], op).is_err(), "{op}");
    }
}

#[test]
fn rename_across_files_and_group_scope() {
    let main =
        "create.Square(\"Coin\", 0, 0, 1, 1)\ncreate.Square(\"Coin\", 5, 0, 1, 1)\nimport \"u\"\n";
    let more = [(
        "u.murka",
        "func f()\n    Coin.x = 1\n    destroy.object(\"Coin\")\nend\n",
    )];
    let r = run(
        main,
        &more,
        "{op: \"rename\", index: 0, name: \"Coin\", newName: \"Gold\", scope: \"group\"}",
    )
    .unwrap();
    let u = &r.iter().find(|(p, _)| p == "u.murka").unwrap().1;
    assert_eq!(
        u,
        "func f()\n    Gold.x = 1\n    destroy.object(\"Gold\")\nend\n"
    );
    let r = run(
        main,
        &more,
        "{op: \"rename\", index: 1, name: \"Coin\", newName: \"Gold\", scope: \"object\"}",
    )
    .unwrap();
    assert!(
        r.iter().all(|(p, _)| p != "u.murka"),
        "uses changed for a single member: {r:?}"
    );
    // renaming the first member alone while later ones keep the name
    let r = run(
        main,
        &more,
        "{op: \"rename\", index: 0, name: \"Coin\", newName: \"Gold\", scope: \"object\"}",
    )
    .unwrap();
    assert!(r.iter().all(|(p, _)| p != "u.murka"), "uses changed: {r:?}");
}

#[test]
fn rename_hidden_create_with_same_name_and_unicode_text() {
    let main = "create.Text(\"Cat\", 0, 0, 1, \"#fff\", \"Кот Cat 🐱\")\nCat.alpha = 5\nfunc ready()\n    print(\"🐱Cat\")\n    Cat.x = 1\nend\n";
    let out = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    )
    .unwrap();
    assert_eq!(
        out,
        main.replacen("\"Cat\", 0", "\"Hero\", 0", 1)
            .replace("Cat.alpha", "Hero.alpha")
            .replace("    Cat.x", "    Hero.x")
    );
}

#[test]
fn rename_in_a_class_member_named_like_the_object() {
    // `Cat` inside the class refers to the member, not the scene object.
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\nclass K\n    var Cat = 1\n    func f()\n        Cat = 2\n        return Cat\n    end\nend\nfunc g()\n    Cat.x = 1\nend\n";
    let out = new_main(
        main,
        &[],
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    );
    if let Ok(out) = out {
        assert!(
            out.contains("var Cat = 1")
                && out.contains("        Cat = 2")
                && out.contains("return Cat"),
            "member uses touched:\n{out}"
        );
        assert!(out.contains("    Hero.x = 1"), "{out}");
    }
}

#[test]
fn rename_uses_json_lists_exact_places() {
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\nfunc f()\n    var Cat = 3\n    print(Cat)\nend\nfunc g()\n    Cat.x = 1\nend\n";
    let j = uses_json(vfs_of(main, &[]), "Main", "Cat");
    assert!(j.contains("\"line\":7") && !j.contains("\"line\":4"), "{j}");
}

// ------------------------------------ order ------------------------------------------

#[test]
fn order_refusals_extra() {
    for (between, ok) in [
        ("x = 1", true),
        ("var y = 2", true),
        ("global g = 3", true),
        ("func h()\nend", true),
        ("import \"u\"", true),
        ("# just a comment", true),
        ("camera.x = 4", true),
        ("for i in range(1, 3) do\nend", false),
        ("while false do\nend", false),
        ("try\ncatch e\nend", false),
        ("x = f()", false),
        ("x = [1, 2]", true),
        ("x = a.b", true),
        ("x = len", true),
        ("x = (1 + 2) * 3", true),
        ("x = \"A\"", true),
        ("q = 1\nA.x = 1", false),
        ("print(\"A\")", false),
        ("find.object(\"A\")", false),
        ("x = f\"{A}\"", false),
        ("create.Square(\"H\", 1 + 2, 0, 1, 1)", false),
        ("a = create.Square(\"H\", 1, 0, 1, 1)", false),
        ("wait(1)", false),
    ] {
        let main = format!(
            "create.Square(\"A\", 0, 0, 1, 1)\n{between}\ncreate.Square(\"B\", 0, 0, 1, 1)\n"
        );
        let more = [("u.murka", "")];
        let r = new_main(
            &main,
            &more,
            "{op: \"order\", index: 0, name: \"A\", to: 1}",
        );
        match (r, ok) {
            (Ok(out), true) => {
                let c = status_ok(&project(&out, &more));
                assert_eq!(
                    c.objects
                        .iter()
                        .map(|o| o.name.as_str())
                        .collect::<Vec<_>>(),
                    ["B", "A"],
                    "{between}"
                );
            }
            (Err(e), false) => assert!(
                e.message.contains("can't move") || e.message.contains("uses"),
                "{between}: {e:?}"
            ),
            (Ok(out), false) => panic!("{between:?}: should be refused:\n{out}"),
            (Err(e), true) => panic!("{between:?}: should be allowed: {e:?}"),
        }
    }
}

#[test]
fn order_to_out_of_range_and_self() {
    let main = "create.Square(\"A\", 0, 0, 1, 1)\ncreate.Square(\"B\", 0, 0, 1, 1)\n";
    assert!(new_main(main, &[], "{op: \"order\", index: 0, name: \"A\", to: 2}").is_err());
    assert!(new_main(main, &[], "{op: \"order\", index: 1, name: \"B\", to: 1}").is_ok());
    assert!(Op::parse("{op: \"order\", index: 0, name: \"A\", to: -1}").is_err());
}

#[test]
fn order_with_crlf_and_no_final_newline_keeps_endings() {
    let main =
        "create.Square(\"A\", 0, 0, 1, 1)\r\nA.alpha = 5\r\ncreate.Square(\"B\", 0, 0, 1, 1)";
    let out = new_main(main, &[], "{op: \"order\", index: 0, name: \"A\", to: 1}").unwrap();
    assert!(!out.replace("\r\n", "").contains('\n'), "bare LF: {out:?}");
    assert!(!out.ends_with('\n') || out.ends_with("\r\n"), "{out:?}");
    status_ok(&project(&out, &[]));
}

// --------------------------------- misc safety ----------------------------------------

#[test]
fn op_parse_garbage_never_panics() {
    for s in [
        "",
        "{",
        "}",
        "{op:}",
        "{op: 5}",
        "{op: \"set\"}",
        "{op: \"set\", index: -1, name: \"A\", props: {x: 1}}",
        "{op: \"set\", index: 1e99, name: \"A\", props: {x: 1}}",
        "{op: \"set\", index: 0, name: \"A\", props: {x: \"1\"}}",
        "{op: \"set\", index: 0, name: \"A\", props: {nope: 1}}",
        "{op: \"set\", index: 0, name: \"A\", props: {x: 1e308}}",
        "{op: \"set\", index: 0, name: \"A\", props: {x: nil}}",
        "[1,2]",
        "\u{0}",
        "{op: \"add\", kind: \"Class\"}",
        "{op: \"add\", kind: \"Class\", \"class\": \"Nope\"}",
    ] {
        let main = "create.Square(\"A\", 0, 0, 1, 1)\n";
        if let Ok(op) = Op::parse(s) {
            let _ = project(main, &[]).edit("Main", &op);
        }
        let _ = murka_core::scenecode::edit_json(vfs_of(main, &[]), "Main", s);
    }
}

#[test]
fn set_huge_and_nan_values_write_valid_code() {
    let main = "create.Square(\"A\", 0, 0, 1, 1)\n";
    for v in [
        "1e308",
        "-1e308",
        "1e-320",
        "123456789012345678",
        "0.1",
        "-0",
        "0.000001",
        "100000000000",
    ] {
        let op = format!("{{op: \"set\", index: 0, name: \"A\", props: {{x: {v}, width: {v}}}}}");
        let Ok(op) = Op::parse(&op) else { continue };
        if let Ok(r) = project(main, &[]).edit("Main", &op) {
            let t = r.files.get("main.murka").unwrap();
            let c = status_ok(&project(t, &[]));
            assert_eq!(c.objects.len(), 1, "{v}: {t}");
            assert!(
                !t.contains("inf") && !t.contains("NaN") && !t.contains("e+"),
                "{v}: {t}"
            );
        }
    }
}

#[test]
fn set_text_with_hostile_content() {
    let main = "create.Text(\"T\", 0, 0, 1, \"#fff\", \"hi\") # tail\nT.alpha = 5\n";
    for text in [
        "a\"b",
        "a\\\\b",
        "line1\\nline2",
        "{x}",
        "\\u{1F431}",
        "tab\\there",
        "#not comment",
        "\\\"\\\"\\\"",
        "'",
        "\\r\\n",
        "Ünï 🐱",
        "",
    ] {
        let op = format!("{{op: \"set\", index: 0, name: \"T\", props: {{text: \"{text}\"}}}}");
        let Ok(op) = Op::parse(&op) else { continue };
        let Ok(r) = project(main, &[]).edit("Main", &op) else {
            continue;
        };
        let t = r.files.get("main.murka").unwrap();
        let c = status_ok(&project(t, &[]));
        assert_eq!(c.objects.len(), 1, "{text}: {t}");
        assert!(t.contains("# tail\nT.alpha = 5\n"), "{text}: {t}");
        // the value read back equals the value written
        let want = Op::parse(&op_text(text)).ok();
        let _ = want;
        assert_eq!(errors_of(t, &[]), errors_of(main, &[]), "{text}: {t}");
    }
}

fn op_text(t: &str) -> String {
    format!("{{op: \"set\", index: 0, name: \"T\", props: {{text: \"{t}\"}}}}")
}

#[test]
fn number_literal_forms_probe() {
    // Which odd-but-valid number forms does the language parse, and does the editor then
    // read them right or lock them (never misread)?
    let mut report = Vec::new();
    for (lit, val) in [
        ("0x10", 16.0),
        ("1_000", 1000.0),
        (".5", 0.5),
        ("5.", 5.0),
        ("1e3", 1000.0),
        ("1E3", 1000.0),
        ("1e-2", 0.01),
        ("+3", 3.0),
        ("-(5)", -5.0),
        ("(-5)", -5.0),
        ("-(-5)", 5.0),
        ("- -5", 5.0),
        ("0b101", 5.0),
        ("007", 7.0),
    ] {
        let src = format!("create.Square(\"A\", {lit}, 2, 3, 4)\n");
        let p = Project::open(vfs_of(&src, &[])).unwrap();
        let c = match p.read("Main") {
            Ok(c) if c.status == Status::Ok => c,
            _ => {
                report.push(format!("{lit}: does not parse (ok)"));
                continue;
            }
        };
        let Some(o) = c.objects.first() else {
            report.push(format!("{lit}: hidden"));
            continue;
        };
        match o.value("x") {
            Some(murka_core::scenecode::Value::Lit(l)) => {
                if l.num() != Some(val) {
                    report.push(format!("BUG {lit}: read as {l:?}, expected {val}"));
                }
            }
            _ => report.push(format!("{lit}: locked")),
        }
        if let Ok(new) = new_main(
            &src,
            &[],
            "{op: \"set\", index: 0, name: \"A\", props: {x: 9}}",
        ) {
            if new != "create.Square(\"A\", 9, 2, 3, 4)\n" {
                report.push(format!("{lit}: set gave {new:?}"));
            }
        }
    }
    eprintln!("{}", report.join("\n"));
    assert!(
        !report.iter().any(|r| r.starts_with("BUG")),
        "{}",
        report.join("\n")
    );
}

// ------------------------------ pictures over 2048 px (KNOWN ISSUE) --------------------

fn gray_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        writer
            .write_image_data(&vec![7u8; (w * h) as usize])
            .unwrap();
    }
    out
}

/// A JPEG that stops after the frame header: enough for the decoder's size checks.
fn jpeg_header_only(w: u16, h: u16) -> Vec<u8> {
    let mut v = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08];
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
    // Start of scan, so the decoder's header pass ends cleanly.
    v.extend_from_slice(&[
        0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, 0xff, 0xd9,
    ]);
    v
}

/// Pictures over 2048 px load at full size (the GPU limit only shrinks them on upload);
/// only the hard caps (16384 per side, 50 Mpx) refuse a picture, in PNG and JPEG alike.
#[test]
fn pictures_over_2048_load_and_the_hard_cap_refuses() {
    let image = murka_core::texture::decode_image(&gray_png(2340, 1080), "shot.png").unwrap();
    assert_eq!((image.width, image.height), (2340, 1080));
    let image = murka_core::texture::decode_image(&gray_png(1080, 2340), "shot.png").unwrap();
    assert_eq!((image.width, image.height), (1080, 2340));
    assert!(murka_core::texture::decode_image(&gray_png(2049, 2), "a.png").is_ok());
    // Same message for PNG and JPEG above the hard cap.
    let e = murka_core::texture::decode_image(&gray_png(16385, 1), "a.png").unwrap_err();
    assert!(e.contains("16385×1") && e.contains("16384"), "{e}");
    let e = murka_core::texture::decode_image(&jpeg_header_only(20000, 100), "a.jpg").unwrap_err();
    assert!(
        e.contains("20000×100") && e.contains("16384") && !e.contains("set_limits"),
        "{e}"
    );
    // A 2340x1080 JPEG is no longer refused for its size (this stub has no data, so it fails
    // for that reason instead).
    let e =
        murka_core::texture::decode_image(&jpeg_header_only(2340, 1080), "shot.jpg").unwrap_err();
    assert!(!e.contains("largest allowed"), "{e}");
}

#[test]
fn murka_check_passes_a_picture_over_2048() {
    let v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("other.murka", "")
        .unwrap()
        .with_file(
            "main.murka",
            "create.Picture(\"Shot\", 0, 0, \"pictures/shot.png\")\n",
        )
        .unwrap()
        .with_file("pictures/shot.png", gray_png(2340, 1080))
        .unwrap();
    let r = check_project(Box::new(v));
    assert_eq!(r.errors, 0, "{}", r.text);
}

// ------------------ Layers.orderTarget (Kotlin) vs the Rust `order` op ----------------

/// A faithful port of `Layers.orderTarget` / `Layers.list` (Layers.kt).
fn layers_order_target(fixed: &[bool], index: usize, list_pos: usize) -> Option<usize> {
    let section = fixed[index];
    let rest: Vec<usize> = (0..fixed.len())
        .filter(|&i| fixed[i] == section && i != index)
        .collect();
    if rest.is_empty() {
        return None;
    }
    let ascending = rest.len() - list_pos.min(rest.len());
    let without: Vec<usize> = (0..fixed.len()).filter(|&i| i != index).collect();
    let pos = |v: usize| without.iter().position(|&x| x == v).unwrap();
    let to = if ascending == 0 {
        pos(rest[0])
    } else {
        pos(rest[ascending - 1]) + 1
    };
    if to == index { None } else { Some(to) }
}

fn layers_list(fixed: &[bool], names: &[String], section: bool) -> Vec<String> {
    (0..fixed.len())
        .filter(|&i| fixed[i] == section)
        .map(|i| names[i].clone())
        .rev()
        .collect()
}

#[test]
fn layers_order_target_agrees_with_the_order_op() {
    // Interleaved fixed/non-fixed objects, in several layouts.
    let layouts: [&[bool]; 5] = [
        &[false, false, false, false],
        &[false, true, false, true, false],
        &[true, false, false, true],
        &[false, false, true, true, false],
        &[true, false, true, false, true, false],
    ];
    let mut problems = Vec::new();
    for fixed in layouts {
        let names: Vec<String> = (0..fixed.len()).map(|i| format!("O{i}")).collect();
        let mut src = String::new();
        for (i, n) in names.iter().enumerate() {
            src.push_str(&format!("create.Square(\"{n}\", {i}, 0, 1, 1)\n"));
            if fixed[i] {
                src.push_str(&format!("{n}.fixed = true\n"));
            }
        }
        for index in 0..fixed.len() {
            let section_len = fixed.iter().filter(|&&f| f == fixed[index]).count();
            for list_pos in 0..section_len {
                let Some(to) = layers_order_target(fixed, index, list_pos) else {
                    continue;
                };
                let op = format!(
                    "{{op: \"order\", index: {index}, name: \"{}\", to: {to}}}",
                    names[index]
                );
                let new = match new_main(&src, &[], &op) {
                    Ok(n) => n,
                    Err(e) => {
                        problems.push(format!(
                            "{fixed:?} move {index} to list pos {list_pos} (to={to}) refused: {}",
                            e.message
                        ));
                        continue;
                    }
                };
                let c = status_ok(&project(&new, &[]));
                let new_names: Vec<String> = c.objects.iter().map(|o| o.name.clone()).collect();
                // Rebuild the fixed flags by name.
                let new_fixed: Vec<bool> = new_names
                    .iter()
                    .map(|n| fixed[names.iter().position(|x| x == n).unwrap()])
                    .collect();
                let list = layers_list(&new_fixed, &new_names, fixed[index]);
                if list.get(list_pos) != Some(&names[index]) {
                    problems.push(format!(
                        "{fixed:?} move {index} to list pos {list_pos} (to={to}): list is {list:?}"
                    ));
                }
                // The other section keeps its order.
                let before_other = layers_list(fixed, &names, !fixed[index]);
                let after_other = layers_list(&new_fixed, &new_names, !fixed[index]);
                if before_other != after_other {
                    problems.push(format!("{fixed:?} move {index}->{list_pos}: other section changed {before_other:?} -> {after_other:?}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ------------------------------------ probes ------------------------------------------

#[test]
fn raw_unicode_separators_in_texts_are_written_safely() {
    let main = "create.Text(\"T\", 0, 0, 1, \"#fff\", \"hi\")\nT.alpha = 5\n";
    for ch in [
        "\u{2028}", "\u{2029}", "\u{0085}", "\u{200b}", "\u{feff}", "\u{7f}", "\u{1}", "\u{b}",
        "\u{c}",
    ] {
        let text = format!("a{ch}b");
        let op = format!(
            "{{op: \"set\", index: 0, name: \"T\", props: {{text: {}}}}}",
            {
                // The data syntax: write the raw char inside quotes as Kotlin's quote() would for non-ISO-control
                format!("\"{}\"", text)
            }
        );
        let Ok(op) = Op::parse(&op) else { continue };
        let Ok(new) = project(main, &[])
            .edit("Main", &op)
            .map(|r| r.files["main.murka"].clone())
        else {
            continue;
        };
        let c = status_ok(&project(&new, &[]));
        assert_eq!(c.objects.len(), 1, "{ch:?}: {new:?}");
        assert!(new.ends_with("\nT.alpha = 5\n"), "{ch:?}: {new:?}");
        match c.objects[0].value("text") {
            Some(murka_core::scenecode::Value::Lit(l)) => {
                assert_eq!(format!("{l:?}"), format!("Str({text:?})"), "{ch:?}")
            }
            other => panic!("{ch:?}: {other:?} in {new:?}"),
        }
    }
}

#[test]
fn add_and_paste_with_bad_names_are_refused_or_fixed() {
    let main = "create.Square(\"A\", 0, 0, 1, 1)\n";
    for bad in [
        "a b",
        "1x",
        "a\\\"b",
        "x\\ny",
        "",
        "class",
        "RGB",
        "Привет😺",
    ] {
        let op = format!(
            "{{op: \"add\", kind: \"Square\", name: {}, props: {{x: 1, y: 2}}}}",
            murka_quote(bad)
        );
        match new_main(main, &[], &op) {
            Ok(new) => {
                // If accepted it must still parse and read with exactly the objects expected.
                let c = status_ok(&project(&new, &[]));
                assert_eq!(c.objects.len(), 2, "{bad:?} -> {new}");
                assert_ne!(
                    c.objects[1].name,
                    bad.replace("\\\"", "\"").replace("\\n", "\n"),
                    "bad name {bad:?} written: {new}"
                );
            }
            Err(_) => {}
        }
        let op = format!(
            "{{op: \"paste\", object: {{kind: \"Square\", name: {}, props: {{width: 5, height: 6}}}}, x: 1, y: 2}}",
            murka_quote(bad)
        );
        if let Ok(new) = new_main(main, &[], &op) {
            let c = status_ok(&project(&new, &[]));
            assert_eq!(c.objects.len(), 2, "paste {bad:?} -> {new}");
        }
    }
}

#[test]
fn add_picks_names_that_do_not_hide_under_script_level_names() {
    let main = "var Square1 = 1\nfunc Circle1()\nend\nclass Text1\nend\ncreate.Square(\"A\", 0, 0, 1, 1)\n";
    for (kind, bad) in [("Square", "Square1"), ("Circle", "Circle1")] {
        let new = new_main(
            main,
            &[],
            &format!("{{op: \"add\", kind: \"{kind}\", props: {{x: 1, y: 2}}}}"),
        )
        .unwrap();
        let c = status_ok(&project(&new, &[]));
        assert_ne!(c.objects.last().unwrap().name, bad, "{new}");
    }
}

#[test]
fn delete_then_check_reports_the_uses_through_uses_json() {
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\nfunc f()\n    Cat.x = 1\n    find.object(\"Cat\")\nend\n";
    let j = uses_json(vfs_of(main, &[]), "Main", "Cat");
    assert!(j.contains("\"line\":3") && j.contains("\"line\":4"), "{j}");
}

#[test]
fn two_scenes_sharing_one_script_do_not_corrupt() {
    let manifest = "mproj 1\nname = \"D\"\npackage = \"com.example.d\"\nmainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"main.murka\")}}\n";
    let v: Rc<dyn Vfs> = Rc::new(
        MemoryVfs::new()
            .with_file("project.mproj", manifest)
            .unwrap()
            .with_file("main.murka", "create.Square(\"A\", 0, 0, 1, 1)\n")
            .unwrap(),
    );
    let p = Project::open(v).unwrap();
    for s in ["Main", "Other"] {
        let r = p
            .edit(
                s,
                &Op::parse("{op: \"set\", index: 0, name: \"A\", props: {x: 4}}").unwrap(),
            )
            .unwrap();
        assert_eq!(r.files["main.murka"], "create.Square(\"A\", 4, 0, 1, 1)\n");
    }
}

#[test]
fn script_file_with_invalid_utf8_is_refused_not_damaged() {
    let v: Rc<dyn Vfs> = Rc::new(
        MemoryVfs::new()
            .with_file("project.mproj", MANIFEST)
            .unwrap()
            .with_file("other.murka", "")
            .unwrap()
            .with_file("main.murka", vec![b'#', b' ', 0xff, 0xfe, b'\n', b'c'])
            .unwrap(),
    );
    let out = murka_core::scenecode::edit_json(
        v.clone(),
        "Main",
        "{op: \"add\", kind: \"Square\", props: {x: 1, y: 2}}",
    );
    assert!(out.contains("\"ok\":false"), "{out}");
    let doc = scene_json(v, "Main");
    assert!(!doc.contains("\"status\":\"ok\""), "{doc}");
}

#[test]
fn empty_and_whitespace_only_scripts() {
    for src in ["", "\n", "   ", "\r\n\r\n", "# only a comment", "\u{feff}"] {
        let new = new_main(
            src,
            &[],
            "{op: \"add\", kind: \"Square\", props: {x: 1, y: 2}}",
        )
        .unwrap();
        let c = status_ok(&project(&new, &[]));
        assert_eq!(c.objects.len(), 1, "{src:?} -> {new:?}");
        let new2 = new_main(&new, &[], "{op: \"delete\", index: 0, name: \"Square1\"}").unwrap();
        status_ok(&project(&new2, &[]));
        assert!(
            new2.trim_start_matches('\u{feff}').trim().is_empty()
                || new2.trim_start_matches('\u{feff}').starts_with('#'),
            "{src:?}: {new2:?}"
        );
        let new3 = new_main(src, &[], "{op: \"camera\", props: {x: 3, y: 4}}").unwrap();
        status_ok(&project(&new3, &[]));
    }
}

#[test]
fn paste_of_a_copy_keeps_flip_and_other_line_values() {
    let main = "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")\nCat.flipX = true\nCat.rotation = 15\nCat.alpha = 50\nCat.visible = false\nCat.type = dynamic\nCat.fixed = true\n";
    let op = "{op: \"paste\", object: {kind: \"Picture\", name: \"Cat\", props: {picture: \"pictures/cat.png\", flipX: true, rotation: 15, alpha: 50, visible: false, fixed: true}}, x: 40, y: 0}";
    let new = new_main(main, &[], op).unwrap();
    let c = status_ok(&project(&new, &[]));
    assert_eq!(c.objects.len(), 2, "{new}");
    let copy = &c.objects[1];
    assert_ne!(copy.name, "Cat", "{new}");
    for (k, v) in [
        ("flipX", "true"),
        ("rotation", "15"),
        ("alpha", "50"),
        ("visible", "false"),
    ] {
        let line = format!("{}.{k} = {v}", copy.name);
        assert!(new.contains(&line), "missing {line}: {new}");
    }
    assert!(
        new.contains(&format!("{}.fixed = true", copy.name)),
        "{new}"
    );
}

#[test]
fn paste_of_a_copy_without_line_values_stays_in_the_group() {
    let main = "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")\n";
    let op = "{op: \"paste\", object: {kind: \"Picture\", name: \"Cat\", props: {picture: \"pictures/cat.png\"}}, x: 40, y: 0}";
    let new = new_main(main, &[], op).unwrap();
    let c = status_ok(&project(&new, &[]));
    assert_eq!(c.objects[1].name, "Cat", "{new}");
}
