//! The scene editor's Collision choice (`docs/collision-editor.md` §6, C8b): the
//! `collision = load.collision("...")` and `body.shape = "..."` lines as one panel value,
//! with the round-trip rules of the scene editor (`docs/scene-editor.md` §4).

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

#[test]
fn the_choice_reads_from_either_line_and_the_last_wins() {
    let code = read(CAT);
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil);
    let code = read(&format!("{CAT}Cat.body.shape = \"box\"\n"));
    assert_eq!(lit(&code, 0, "collision"), Lit::Str("box".into()));
    let code = read(&format!("{CAT}Cat.body.shape = \"auto\"\n"));
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil);
    let code = read(&format!(
        "{CAT}Cat.body.shape = \"box\"\nCat.collision = load.collision(\"collisions/cat.mcol\")\n"
    ));
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Collision("collisions/cat.mcol".into())
    );
    let code = read(&format!(
        "{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")\nCat.body.shape = \"circle\"\n"
    ));
    assert_eq!(lit(&code, 0, "collision"), Lit::Str("circle".into()));
    // `body.shape = "collision"` shows the file it switches back to.
    let code = read(&format!(
        "{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")\nCat.body.shape = \"box\"\n\
         Cat.body.shape = \"collision\"\n"
    ));
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Collision("collisions/cat.mcol".into())
    );
    // `collision = nil` after a file: Automatic again.
    let code = read(&format!(
        "{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")\nCat.collision = nil\n"
    ));
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil);
    // A computed path is code: locked with its line.
    let code = read(&format!(
        "{CAT}Cat.collision = load.collision(\"collisions/\" + \"cat.mcol\")\n"
    ));
    assert_eq!(locked(&code, 0, "collision"), (3, LockReason::Code));
}

#[test]
fn choosing_writes_one_line_after_type() {
    let src = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.type = dynamic\nCat.alpha = 50\n";
    assert_eq!(
        set(src, "\"box\""),
        // A shape word is written without quotes (docs/m16.md §2.4).
        format!("{src}Cat.body.shape = box\n")
    );
    assert_eq!(
        set(src, "\"collisions/cat.mcol\""),
        format!("{src}Cat.collision = load.collision(\"collisions/cat.mcol\")\n")
    );
    // Automatic is the default: nothing to write.
    assert_eq!(set(src, "nil"), src);
    assert_eq!(set(src, "\"auto\""), src);
}

#[test]
fn a_file_replaces_a_body_shape_line_and_back() {
    let src = format!("{CAT}Cat.body.shape = \"box\"\nCat.alpha = 50\n");
    let out = set(&src, "\"collisions/cat.mcol\"");
    assert_eq!(
        out,
        format!("{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")\nCat.alpha = 50\n")
    );
    assert_eq!(
        set(&out, "\"circle\""),
        format!("{CAT}Cat.body.shape = circle\nCat.alpha = 50\n")
    );
    // Another file: the same line, a new path.
    let out2 = set(&out, "\"collisions/dog.mcol\"");
    assert_eq!(
        out2,
        format!("{CAT}Cat.collision = load.collision(\"collisions/dog.mcol\")\nCat.alpha = 50\n")
    );
}

#[test]
fn automatic_removes_both_lines() {
    let src = format!(
        "{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")\nCat.alpha = 50\n\
         Cat.body.shape = \"box\"\n"
    );
    assert_eq!(set(&src, "nil"), format!("{CAT}Cat.alpha = 50\n"));
    // The source is the last line; the earlier one goes too.
    let src = format!(
        "{CAT}Cat.body.shape = \"box\"\nCat.collision = load.collision(\"collisions/cat.mcol\")\n"
    );
    assert_eq!(set(&src, "nil"), CAT);
    assert_eq!(
        set(&src, "\"circle\""),
        format!("{CAT}Cat.body.shape = circle\n")
    );
    // A line with a comment at its end stays, with the automatic value.
    let src = format!("{CAT}Cat.collision = load.collision(\"collisions/cat.mcol\")  # the cup\n");
    assert_eq!(
        set(&src, "nil"),
        format!("{CAT}Cat.collision = nil  # the cup\n")
    );
    let code = read(&set(&src, "nil"));
    assert_eq!(lit(&code, 0, "collision"), Lit::Nil);
}

#[test]
fn class_bodies_and_groups() {
    // The class body chooses a file; Automatic for one object writes body.shape = "auto".
    let src = "class Cup\n    type = dynamic\n    collision = load.collision(\"collisions/cup.mcol\")\nend\n\
               create.class.Cup(\"Cat\", 0, 0)\n";
    let code = read(src);
    assert_eq!(
        lit(&code, 0, "collision"),
        Lit::Collision("collisions/cup.mcol".into())
    );
    let out = set(src, "nil");
    assert_eq!(out, format!("{src}Cat.body.shape = auto\n"));
    assert_eq!(lit(&read(&out), 0, "collision"), Lit::Nil);
    // Class-body part lines are read too.
    let src2 = "class Box2\n    type = static\n    body.shape = \"box\"\nend\n\
                create.class.Box2(\"Cat\", 0, 0)\n";
    assert_eq!(lit(&read(src2), 0, "collision"), Lit::Str("box".into()));
    assert_eq!(set(src2, "\"box\""), src2);
    // Later members of a group: locked by the group.
    let src3 = format!("{CAT}create.Square(\"Cat\", 50, 0, 40, 40)\n");
    let code = read(&src3);
    assert_eq!(locked(&code, 1, "collision").1, LockReason::Group);
    let e = refused(
        &src3,
        "{op: \"set\", index: 1, name: \"Cat\", props: {collision: \"box\"}}",
    );
    assert!(e.message.contains("Several objects are named Cat"), "{e:?}");
    // A computed path is refused.
    let src4 = format!("{CAT}Cat.collision = load.collision(\"c\" + \".mcol\")\n");
    let e = refused(
        &src4,
        "{op: \"set\", index: 0, name: \"Cat\", props: {collision: \"box\"}}",
    );
    assert_eq!(e.line, Some(3), "{e:?}");
    // Bad values are refused with what is allowed.
    let e = refused(
        CAT,
        "{op: \"set\", index: 0, name: \"Cat\", props: {collision: \"polygon\"}}",
    );
    assert!(e.message.contains(".mcol file"), "{e:?}");
}

#[test]
fn paste_and_add_carry_the_choice() {
    let op = "{op: \"paste\", object: {kind: \"Square\", name: \"Cat\", props: {width: 40, \
              height: 40, type: \"dynamic\", collision: \"collisions/cat.mcol\"}}, x: 10, y: 0}";
    let out = edit("", op);
    assert_eq!(
        out,
        "create.Square(\"Cat\", 10, 0, 40, 40)\nCat.type = dynamic\n\
         Cat.collision = load.collision(\"collisions/cat.mcol\")\n"
    );
    // Into the group of Cat: the copy has a line value, so it gets a new name (69a).
    let out = edit(CAT, op);
    assert!(
        out.ends_with(
            "create.Square(\"Cat2\", 10, 0, 40, 40)\nCat2.type = dynamic\n\
             Cat2.collision = load.collision(\"collisions/cat.mcol\")\n"
        ),
        "{out}"
    );
}

#[test]
fn the_document_lists_collision_files() {
    let code = read_with(
        CAT,
        &[(
            "collisions/cat.mcol",
            "mcol 1\nsize = [1, 1]\nshapes = []\n",
        )],
    );
    assert_eq!(code.collisions, vec!["collisions/cat.mcol".to_owned()]);
    let json = murka_core::scenecode::scene_doc_json(&code, None);
    assert!(
        json.contains("\"collisions\":[\"collisions/cat.mcol\"]"),
        "{json}"
    );
    assert!(json.contains("\"collision\":null"), "{json}");
}
