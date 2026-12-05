//! M14.1 tester: adversarial scene-code edits of collision / body.shape lines.

#![allow(dead_code)]

use std::rc::Rc;

use murka_core::scenecode::{EditError, Lit, LockReason, Op, Project, SceneCode, Status, Value};
use murka_core::vfs::{MemoryVfs, Vfs};

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

fn vfs(main: &str, more: &[(&str, &str)]) -> Rc<dyn Vfs> {
    let mut v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("pictures/cat.png", vec![0u8; 4])
        .unwrap();
    if !more.iter().any(|(p, _)| *p == "other.murka") {
        v = v.with_file("other.murka", "").unwrap();
    }
    for (p, t) in more {
        v = v.with_file(p, *t).unwrap();
    }
    Rc::new(v)
}

fn project(main: &str, more: &[(&str, &str)]) -> Project {
    Project::open(vfs(main, more)).unwrap()
}

fn read(main: &str) -> SceneCode {
    read_with(main, &[])
}

fn read_with(main: &str, more: &[(&str, &str)]) -> SceneCode {
    let code = project(main, more).read("Main").unwrap();
    assert_eq!(code.status, Status::Ok, "{main}");
    code
}

/// The changed range of `old` → `new`: common prefix and suffix in bytes.
fn changed(old: &str, new: &str) -> (usize, usize, usize) {
    let p = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let max = old.len().min(new.len()) - p;
    let s = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max)
        .take_while(|(a, b)| a == b)
        .count();
    (p, old.len() - s, new.len() - s)
}

/// Runs `op` on the scene `scene`, checks the inverse replace, returns the new texts.
fn edit_in(
    main: &str,
    more: &[(&str, &str)],
    scene: &str,
    op: &str,
) -> Result<Vec<(String, String)>, EditError> {
    let p = project(main, more);
    let op = Op::parse(op).unwrap();
    let result = p.edit(scene, &op)?;
    let mut out = Vec::new();
    for (path, new) in &result.files {
        let old = p.sources.files.get(path).unwrap();
        let (start, old_end, new_end) = changed(old, new);
        // Applying the inverse replace gives the original text.
        let restored = format!(
            "{}{}{}",
            &new[..start],
            &old[start..old_end],
            &new[new_end..]
        );
        assert_eq!(&restored, old);
        out.push((path.clone(), new.clone()));
    }
    Ok(out)
}

/// `op` on Main; the new text of main.murka.
fn edit(main: &str, op: &str) -> String {
    match edit_in(main, &[], "Main", op) {
        Ok(files) => files
            .into_iter()
            .find(|(p, _)| p == "main.murka")
            .map(|(_, t)| t)
            .unwrap_or_else(|| main.to_owned()),
        Err(e) => panic!("{op} refused: {e:?}\n{main}"),
    }
}

fn refused(main: &str, op: &str) -> EditError {
    match edit_in(main, &[], "Main", op) {
        Ok(files) => panic!("{op} was not refused: {files:?}"),
        Err(e) => e,
    }
}

fn lit(code: &SceneCode, i: usize, key: &str) -> Lit {
    match code.objects[i].value(key) {
        Some(Value::Lit(l)) => l.clone(),
        other => panic!("{key} of object {i}: {other:?}"),
    }
}

fn num(code: &SceneCode, i: usize, key: &str) -> f64 {
    lit(code, i, key)
        .num()
        .unwrap_or_else(|| panic!("{key} is not a number"))
}

fn locked(code: &SceneCode, i: usize, key: &str) -> (u32, LockReason) {
    match code.objects[i].value(key) {
        Some(Value::Locked { line, reason }) => (*line, *reason),
        other => panic!("{key} of object {i} is not locked: {other:?}"),
    }
}

const CAT: &str = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.type = dynamic\n";

fn set(src: &str, value: &str) -> String {
    edit(
        src,
        &format!("{{op: \"set\", index: 0, name: \"Cat\", props: {{collision: {value}}}}}"),
    )
}

fn try_set(src: &str, value: &str) -> Result<String, EditError> {
    let op = format!("{{op: \"set\", index: 0, name: \"Cat\", props: {{collision: {value}}}}}");
    edit_in(src, &[], "Main", &op).map(|f| {
        f.into_iter()
            .find(|(p, _)| p == "main.murka")
            .map(|(_, t)| t)
            .unwrap_or_else(|| src.to_owned())
    })
}

/// The script still reads as a scene (status Ok) and the object keeps its place.
fn still_valid(text: &str) -> SceneCode {
    let code = project(text, &[]).read("Main").unwrap();
    assert_eq!(code.status, Status::Ok, "invalid after edit:\n{text}");
    code
}

#[test]
fn hostile_paths_survive_the_round_trip() {
    for path in [
        "collisions/a b.mcol",
        "collisions/ы.mcol",
        "collisions/日本.mcol",
        "collisions/a'b.mcol",
        "collisions/a#b.mcol",
        "collisions/a{b}.mcol",
        "collisions/a$b.mcol",
        "collisions/a\\\\b.mcol",
        "collisions/a\\\"b.mcol",
        "collisions/a\\nb.mcol",
        "collisions/.mcol",
        "a.mcol",
        "A.MCOL",
        "collisions/x.mpl.mcol",
    ] {
        let r = try_set(CAT, &format!("\"{path}\""));
        match r {
            Err(e) => {
                println!("{path:?}: refused: {}", e.message);
                assert!(!e.message.is_empty());
            }
            Ok(out) => {
                println!("{path:?}: {}", out.lines().last().unwrap());
                let code = still_valid(&out);
                match lit(&code, 0, "collision") {
                    Lit::Collision(p) => {
                        // the path read back must be what the panel sent (unescaped)
                        let want = path
                            .replace("\\\\", "\\")
                            .replace("\\\"", "\"")
                            .replace("\\n", "\n");
                        assert_eq!(p, want, "path changed through the file: {out}");
                    }
                    other => panic!("{path:?}: read back as {other:?}\n{out}"),
                }
            }
        }
    }
}

#[test]
fn crlf_and_missing_final_newline() {
    let crlf = "create.Square(\"Cat\", 0, 0, 40, 40)\r\nCat.type = dynamic\r\nCat.alpha = 50\r\n";
    let out = try_set(crlf, "\"collisions/cat.mcol\"").unwrap();
    still_valid(&out);
    assert!(out.contains("Cat.collision = load.collision(\"collisions/cat.mcol\")"));
    // no stray lone \n inside a CRLF file is nice but not required; the file must stay valid
    let no_nl = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.type = dynamic";
    let out = try_set(no_nl, "\"box\"").unwrap();
    still_valid(&out);
    assert!(out.contains("Cat.body.shape = \"box\""), "{out}");
    assert!(!out.contains("dynamicCat"), "glued lines: {out}");
    // object created on the last line without newline
    let last = "create.Square(\"Cat\", 0, 0, 40, 40)";
    let out = try_set(last, "\"box\"").unwrap();
    still_valid(&out);
    assert!(!out.contains(")Cat"), "glued: {out}");
    // set then automatic on CRLF restores the text
    let back = try_set(&try_set(crlf, "\"box\"").unwrap(), "nil").unwrap();
    assert_eq!(back, crlf, "round trip changed the CRLF file: {back:?}");
}

#[test]
fn repeated_edits_keep_the_file_valid_and_idempotent() {
    let values = [
        "\"box\"",
        "\"circle\"",
        "\"texture\"",
        "\"a.mcol\"",
        "\"b/c.mcol\"",
        "nil",
        "\"auto\"",
        "\"collision\"",
    ];
    let mut r = 12345u64;
    let mut text = format!("{CAT}Cat.alpha = 50  # keep\nCat.x = 3\n");
    for step in 0..300 {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        let v = values[(r % values.len() as u64) as usize];
        match try_set(&text, v) {
            Ok(out) => {
                still_valid(&out);
                assert!(
                    out.contains("Cat.alpha = 50  # keep"),
                    "step {step} {v}: lost line\n{out}"
                );
                assert!(
                    out.contains("Cat.x = 3"),
                    "step {step} {v}: lost line\n{out}"
                );
                // idempotent
                let again = try_set(&out, v)
                    .unwrap_or_else(|e| panic!("step {step} {v} second time: {e:?}\n{out}"));
                assert_eq!(again, out, "step {step} {v} not idempotent");
                assert!(
                    out.matches("load.collision").count() <= 1,
                    "dup lines: {out}"
                );
                assert!(out.matches("body.shape").count() <= 1, "dup lines: {out}");
                text = out;
            }
            Err(e) => println!("step {step} {v}: refused {}", e.message),
        }
    }
}

#[test]
fn collision_value_where_there_is_a_comment_and_shape_both() {
    let src = format!(
        "{CAT}Cat.body.shape = \"box\"  # square\nCat.collision = load.collision(\"collisions/a.mcol\")  # file\n"
    );
    // set to circle: must leave a valid file; comments not required to survive
    let out = try_set(&src, "\"circle\"").unwrap();
    still_valid(&out);
    let code = read(&out);
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Str("circle".into()),
        "{out}"
    );
    let out = try_set(&src, "nil").unwrap();
    let code = still_valid(&out);
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil, "{out}");
}

#[test]
fn class_with_body_shape_and_automatic() {
    let src = "class K\n    type = static\n    body.shape = \"box\"\nend\ncreate.class.K(\"Cat\", 0, 0)\n";
    let out = try_set(src, "nil").unwrap();
    let code = still_valid(&out);
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Nil,
        "automatic must override the class: {out}"
    );
    // choosing a file over a class that has a file in an ancestor
    let src = "class A\n    type = static\n    collision = load.collision(\"collisions/a.mcol\")\nend\n\
               class B extends A\nend\ncreate.class.B(\"Cat\", 0, 0)\n";
    let code = read(src);
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Collision("collisions/a.mcol".into())
    );
    let out = try_set(src, "nil").unwrap();
    let code = still_valid(&out);
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil, "{out}");
}

#[test]
fn paste_hostile_names_and_paths() {
    for name in ["Cat", "Cat2", "Кот", "A B", "a\\\"b", "x.y"] {
        let op = format!(
            "{{op: \"paste\", object: {{kind: \"Square\", name: \"{name}\", props: {{width: 40, \
             height: 40, type: \"dynamic\", collision: \"collisions/a b.mcol\"}}}}, x: 10, y: 0}}"
        );
        for base in ["", CAT] {
            match edit_in(base, &[], "Main", &op) {
                Ok(files) => {
                    let text = files
                        .into_iter()
                        .find(|(p, _)| p == "main.murka")
                        .map(|f| f.1)
                        .unwrap_or_default();
                    let proj = project(&text, &[]);
                    let code = proj.read("Main");
                    match code {
                        Ok(c) if c.status == Status::Ok => {}
                        other => println!(
                            "name {name:?} base {base:?}: invalid result {:?}\n{text}",
                            other.map(|c| c.status)
                        ),
                    }
                }
                Err(e) => println!("name {name:?}: refused {}", e.message),
            }
        }
    }
}

#[test]
fn paste_twice_gets_distinct_names() {
    let op = "{op: \"paste\", object: {kind: \"Square\", name: \"Cat\", props: {width: 40, \
              height: 40, type: \"dynamic\", collision: \"collisions/cat.mcol\"}}, x: 10, y: 0}";
    let once = edit("", op);
    let twice = edit(&once, op);
    let thrice = edit(&twice, op);
    let code = still_valid(&thrice);
    assert_eq!(code.objects.len(), 3);
    let names: Vec<_> = code.objects.iter().map(|o| o.name.clone()).collect();
    let mut dedup = names.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(
        dedup.len(),
        3,
        "names not distinct (69a): {names:?}\n{thrice}"
    );
    for i in 0..3 {
        assert_eq!(
            lit(&code, i, "collision"),
            Lit::Collision("collisions/cat.mcol".into()),
            "object {i}\n{thrice}"
        );
    }
}

#[test]
fn paste_with_body_shape_and_collision_props_together() {
    let op = "{op: \"paste\", object: {kind: \"Square\", name: \"Cat\", props: {width: 40, \
              height: 40, type: \"dynamic\", collision: \"box\"}}, x: 0, y: 0}";
    let out = edit("", op);
    let code = still_valid(&out);
    assert_eq!(lit(&code, 0, "collision"), Lit::Str("box".into()));
    // pasting into a file whose last line is a comment without newline
    let out = edit("# the end", op);
    still_valid(&out);
}
