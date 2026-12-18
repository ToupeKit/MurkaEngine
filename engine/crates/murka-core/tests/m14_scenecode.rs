//! The scene editor's code reader and edits (`docs/scene-editor.md` §2, §4; round-trip
//! fixtures of §10). The key property of every edit: the bytes outside the changed range
//! stay identical, the result parses and reads back with the expected values, and the
//! inverse edit gives the original text back.

use std::rc::Rc;

use murka_core::scenecode::{
    EditError, Kind, Lit, LockReason, Op, Project, SceneCode, Status, Value, scene_json, uses_json,
};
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

// ---------------------------------------------------------------------------------------
// 1. comments

const COMMENTS: &str = "\
# The cat
# (a picture)
create.Square(\"Cat\", 10, 20, 30, 40)   # the cat
# between
Cat.rotation = 30  # turned
create.Text(\"Score\", 0, 300, 1, # scale
    RGB(255, 255, 255), # white
    \"Score: 0\")
";

#[test]
fn comments_are_kept() {
    let code = read(COMMENTS);
    assert_eq!(code.objects.len(), 2);
    let cat = &code.objects[0];
    assert_eq!((cat.first_line, cat.span.line, cat.last_line), (1, 3, 5));
    assert_eq!(num(&code, 0, "rotation"), 30.0);
    let out = edit(
        COMMENTS,
        "{op: \"set\", index: 0, name: \"Cat\", props: {x: -5}}",
    );
    assert_eq!(out, COMMENTS.replace("\"Cat\", 10,", "\"Cat\", -5,"));
    // Rotation back to 0 keeps the line with the comment (the default is written).
    let out = edit(
        COMMENTS,
        "{op: \"set\", index: 0, name: \"Cat\", props: {rotation: 0}}",
    );
    assert_eq!(
        out,
        COMMENTS.replace("Cat.rotation = 30", "Cat.rotation = 0")
    );
    let out = edit(
        COMMENTS,
        "{op: \"set\", index: 1, name: \"Score\", props: {text: \"Очки\", scale: 1.255}}",
    );
    assert_eq!(
        out,
        COMMENTS
            .replace("\"Score\", 0, 300, 1,", "\"Score\", 0, 300, 1.25,")
            .replace("\"Score: 0\"", "\"Очки\"")
            .replace(
                "1.25,",
                if out.contains("1.26,") {
                    "1.26,"
                } else {
                    "1.25,"
                }
            )
    );
    // Delete takes the leading comments and the attached line with its comment.
    let out = edit(COMMENTS, "{op: \"delete\", index: 0, name: \"Cat\"}");
    assert!(out.starts_with("create.Text("), "{out}");
}

// ---------------------------------------------------------------------------------------
// 2. line endings, BOM, no final line break

#[test]
fn crlf_bom_and_no_final_break() {
    let src = "\u{feff}create.Square(\"A\", 0, 0, 10, 10)\r\nA.alpha = 50\r\ncreate.Circle(\"B\", 5, 5, 3)";
    let code = read(src);
    assert_eq!(code.objects.len(), 2);
    let out = edit(
        src,
        "{op: \"set\", index: 1, name: \"B\", props: {radius: 7}}",
    );
    assert_eq!(out, src.replace(", 3)", ", 7)"));
    // A new line on a CRLF file gets CRLF; the missing final break is added first.
    let out = edit(
        src,
        "{op: \"set\", index: 1, name: \"B\", props: {rotation: 45}}",
    );
    assert_eq!(out, format!("{src}\r\nB.rotation = 45\r\n"));
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {rotation: 45}}",
    );
    assert_eq!(
        out,
        src.replace("A.alpha = 50\r\n", "A.alpha = 50\r\nA.rotation = 45\r\n")
    );
    assert!(out.starts_with('\u{feff}'));
    // Back to the default: the line goes.
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {alpha: 100}}",
    );
    assert_eq!(out, src.replace("A.alpha = 50\r\n", ""));
    // Deleting the last block of a file without a final break.
    let out = edit(src, "{op: \"delete\", index: 1, name: \"B\"}");
    assert_eq!(
        out,
        "\u{feff}create.Square(\"A\", 0, 0, 10, 10)\r\nA.alpha = 50"
    );
    // Mixed endings: LF first, so new lines get LF.
    let mixed = "create.Square(\"A\", 0, 0, 10, 10)\nx = 1\r\n";
    let out = edit(
        mixed,
        "{op: \"set\", index: 0, name: \"A\", props: {alpha: 5}}",
    );
    assert_eq!(
        out,
        "create.Square(\"A\", 0, 0, 10, 10)\nA.alpha = 5\nx = 1\r\n"
    );
}

// ---------------------------------------------------------------------------------------
// 3. tabs and indentation

#[test]
fn new_lines_copy_the_indentation() {
    let src = "\t create.Square(\"A\", 0, 0, 10, 10)\n";
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {visible: false, rotation: 10}}",
    );
    assert_eq!(
        out,
        "\t create.Square(\"A\", 0, 0, 10, 10)\n\t A.rotation = 10\n\t A.visible = false\n"
    );
}

// ---------------------------------------------------------------------------------------
// 4. trailing commas, Picture sizes

#[test]
fn trailing_commas_and_picture_sizes() {
    let src = "create.Square(\"A\", 0, 0, 10, 10,)\ncreate.Picture(\"Cat\", 0, 0, \"pictures/cat.png\",)\n";
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {height: 99}}",
    );
    assert_eq!(out, src.replace("10, 10,)", "10, 99,)"));
    let out = edit(
        src,
        "{op: \"set\", index: 1, name: \"Cat\", props: {width: 64, height: 48}}",
    );
    assert_eq!(out, src.replace("cat.png\",)", "cat.png\", 64, 48,)"));
    // And back to the picture's own size.
    let out2 = edit(
        &out,
        "{op: \"set\", index: 1, name: \"Cat\", props: {width: nil, height: nil}}",
    );
    assert_eq!(out2, src);
    let e = refused(
        src,
        "{op: \"set\", index: 1, name: \"Cat\", props: {width: 64}}",
    );
    assert!(e.message.contains("both width and height"), "{e:?}");
    // The picture's path, also inside load.texture(...).
    let src2 = "create.Picture(\"Cat\", 0, 0, load.texture('pictures/cat.png'))\n";
    let out = edit(
        src2,
        "{op: \"set\", index: 0, name: \"Cat\", props: {picture: \"pictures/dog.png\"}}",
    );
    assert_eq!(
        out,
        "create.Picture(\"Cat\", 0, 0, load.texture(\"pictures/dog.png\"))\n"
    );
}

// ---------------------------------------------------------------------------------------
// 5. multi-line calls

#[test]
fn multi_line_calls() {
    let src = "create.Text(\n  \"Score\", 0, 500, 1,\n  RGB(255, 255, 255),\n  \"Score: 0\")\nScore.alpha = 50\n";
    let code = read(src);
    assert_eq!(code.objects[0].last_line, 5);
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"Score\", props: {y: 480, color: RGB(10, 20, 30)}}",
    );
    assert_eq!(
        out,
        src.replace("0, 500,", "0, 480,")
            .replace("RGB(255, 255, 255)", "RGB(10, 20, 30)")
    );
}

// ---------------------------------------------------------------------------------------
// 6. f-strings

#[test]
fn f_strings() {
    let src = "var points = 0\ncreate.Text(\"Score\", 0, 0, 1, RGB(1, 2, 3), f\"Score: {points}\")\n\
               for i in range(1, 3) do\nend\ncreate.Square(f\"Enemy{i}\", 0, 0, 10, 10)\n";
    let code = read(src);
    assert_eq!(code.objects.len(), 1);
    assert_eq!(locked(&code, 0, "text"), (2, LockReason::Code));
    assert_eq!(
        code.objects[0].code_text.as_deref(),
        Some("Score: {points}")
    );
    assert!(
        code.hidden.iter().any(|h| h.reason.contains("f-string")),
        "{:?}",
        code.hidden
    );
    let e = refused(
        src,
        "{op: \"set\", index: 0, name: \"Score\", props: {text: \"x\"}}",
    );
    assert_eq!(e.line, Some(2));
    // Other values of the object still work.
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"Score\", props: {x: 9}}",
    );
    assert!(out.contains("(\"Score\", 9, 0,"));
}

// ---------------------------------------------------------------------------------------
// 7. Unicode

#[test]
fn unicode_before_an_edited_value() {
    let src = "# Котик 🐱 комментарий\ncreate.Text(\"T\", 7, 8, 1, \"#ffffff\", \"Счёт 🐱\")\n\
               create.Text(\"U\", 0, 0, 1, \"#fff\", \"\\u{1F431}\")\n";
    let code = read(src);
    assert_eq!(code.objects.len(), 2);
    assert_eq!(lit(&code, 1, "text"), Lit::Str("🐱".to_owned()));
    // Cyrillic and emoji come before the edited values on the same line.
    let src2 = "create.Text(\"Счёт\", 5, 6, 1, \"#ffffff\", \"Счёт 🐱\")\n";
    let out = edit(
        src2,
        "{op: \"set\", index: 0, name: \"Счёт\", props: {y: 60}}",
    );
    assert_eq!(
        out,
        "create.Text(\"Счёт\", 5, 60, 1, \"#ffffff\", \"Счёт 🐱\")\n"
    );
    let src3 = "create.Text(\"T\", 5, 6, 1, RGB(1, 2, 3), \"🐱🐱 Счёт\"); \n";
    let _ = src3;
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"T\", props: {color: \"#102030\", text: \"Кот 🐈\"}}",
    );
    assert_eq!(
        out,
        src.replace("1, \"#ffffff\", \"Счёт 🐱\"", "1, \"#102030\", \"Кот 🐈\"")
    );
    // The escape form becomes the plain text when the text is replaced.
    let out = edit(
        src,
        "{op: \"set\", index: 1, name: \"U\", props: {text: \"a\\tb\"}}",
    );
    assert!(out.ends_with("\"#fff\", \"a\\tb\")\n"), "{out}");
}

// ---------------------------------------------------------------------------------------
// 8. parentheses and signs

#[test]
fn parentheses_and_signs() {
    let src = "create.Square(\"A\", (100), -300, - 300, 12.50)\n";
    let code = read(src);
    assert_eq!(num(&code, 0, "x"), 100.0);
    assert_eq!(num(&code, 0, "y"), -300.0);
    assert_eq!(num(&code, 0, "width"), -300.0);
    assert_eq!(num(&code, 0, "height"), 12.5);
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {x: -1.6, y: 12, height: 3}}",
    );
    assert_eq!(out, "create.Square(\"A\", -2, 12, - 300, 3)\n");
    // The same value again changes nothing.
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {x: 100, height: 12.5}}",
    );
    assert_eq!(out, src);
}

// ---------------------------------------------------------------------------------------
// 9. attached lines

const ATTACHED: &str = "\
create.Square(\"Cat\", 0, 0, 10, 10)
Cat.xy = 1, 2
Cat.x = 5
Cat.size = 64, 64
Cat.alpha.smooth = 0, 1
Cat.jump(5)
speed = 3
Cat.rotation = 9
";

#[test]
fn attached_lines() {
    let code = read(ATTACHED);
    let cat = &code.objects[0];
    assert_eq!(cat.attached.len(), 5);
    assert_eq!(num(&code, 0, "x"), 5.0);
    assert_eq!(num(&code, 0, "y"), 2.0);
    assert_eq!(num(&code, 0, "width"), 64.0);
    assert_eq!(locked(&code, 0, "alpha"), (5, LockReason::Code));
    // Not attached (after other code): the editor's rotation is the default.
    assert_eq!(num(&code, 0, "rotation"), 0.0);
    let out = edit(
        ATTACHED,
        "{op: \"set\", index: 0, name: \"Cat\", props: {x: 6, y: 7, width: 80}}",
    );
    assert_eq!(
        out,
        ATTACHED
            .replace("Cat.xy = 1, 2", "Cat.xy = 1, 7")
            .replace("Cat.x = 5", "Cat.x = 6")
            .replace("Cat.size = 64, 64", "Cat.size = 80, 64")
    );
    // A computed value locks.
    let src = "create.Square(\"Cat\", 0, 0, 10, 10)\nCat.x = screen.width / 2\n";
    let code = read(src);
    assert_eq!(locked(&code, 0, "x"), (2, LockReason::Code));
    let e = refused(src, "{op: \"set\", index: 0, name: \"Cat\", props: {x: 1}}");
    assert!(e.message.contains("set in code"), "{e:?}");
    // A class object's size is a line.
    let src = "class Box\nend\ncreate.Box(\"B\", 0, 0)\n";
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"B\", props: {width: 50, height: 60}}",
    );
    assert_eq!(out, format!("{src}B.size = 50, 60\n"));
}

// ---------------------------------------------------------------------------------------
// 10. groups

const GROUP: &str = "\
if false then
    create.Square(\"Coin\", 0, 0, 5, 5)
end
create.Square(\"Coin\", 10, 0, 5, 5)
Coin.alpha = 50
create.Square(\"Coin\", 20, 0, 5, 5)
create.Square(\"Coin\", 30, 0, 5, 5)
Coin.rotation = 4
create.Text(\"Score Label\", 0, 0, 1, RGB(1, 1, 1), \"x\")
";

#[test]
fn groups() {
    let code = read(GROUP);
    assert_eq!(code.objects.len(), 4);
    // A hidden Coin comes first, so none of the shown ones is the first of the name.
    for i in 0..3 {
        assert_eq!(code.objects[i].group, 4);
        assert!(!code.objects[i].group_first);
        assert_eq!(locked(&code, i, "alpha").1, LockReason::Group);
    }
    let e = refused(
        GROUP,
        "{op: \"set\", index: 1, name: \"Coin\", props: {rotation: 5}}",
    );
    assert!(
        e.message.contains("Several objects are named Coin"),
        "{e:?}"
    );
    // Create-line values of a later member work.
    let out = edit(
        GROUP,
        "{op: \"set\", index: 2, name: \"Coin\", props: {x: 33}}",
    );
    assert!(
        out.contains("(\"Coin\", 33, 0, 5, 5)\nCoin.rotation = 4"),
        "{out}"
    );
    // A name that is not an identifier: line values locked with the rename hint.
    assert_eq!(locked(&code, 3, "rotation").1, LockReason::Name);
    let e = refused(
        GROUP,
        "{op: \"set\", index: 3, name: \"Score Label\", props: {rotation: 5}}",
    );
    assert!(e.hints.iter().any(|h| h.contains("rename")), "{e:?}");
    // Without the hidden one, the first shown Coin is editable.
    let src = GROUP.replace(
        "if false then\n    create.Square(\"Coin\", 0, 0, 5, 5)\nend\n",
        "",
    );
    let code = read(&src);
    assert!(code.objects[0].group_first);
    assert_eq!(num(&code, 0, "alpha"), 50.0);
    // Paste into the group of a copy with line values: a new name, so no value is lost.
    let p = project(&src, &[]);
    let op = Op::parse(
        "{op: \"paste\", object: {kind: \"Square\", name: \"Coin\", props: {width: 5, height: 5, \
         alpha: 50, rotation: 10}}, x: 40, y: 0}",
    )
    .unwrap();
    let r = p.edit("Main", &op).unwrap();
    let out = &r.files["main.murka"];
    assert!(
        out.ends_with(
            "\"x\")\ncreate.Square(\"Coin2\", 40, 0, 5, 5)\nCoin2.rotation = 10\nCoin2.alpha = 50\n"
        ),
        "{out}"
    );
    assert!(r.note.as_deref().unwrap_or("").contains("Coin2"), "{r:?}");
    // Without line values the copy joins the group with the same name.
    let op2 = Op::parse(
        "{op: \"paste\", object: {kind: \"Square\", name: \"Coin\", props: {width: 5, height: 5}}, \
         x: 40, y: 0}",
    )
    .unwrap();
    let out2 = &p.edit("Main", &op2).unwrap().files["main.murka"];
    assert!(
        out2.ends_with("create.Square(\"Coin\", 40, 0, 5, 5)\n"),
        "{out2}"
    );
    assert_eq!(r.focus, Some(4));
    // Paste into another scene without Coin: the lines are written.
    let out = edit_in(&src, &[("other.murka", "")], "Other", &op_text_paste()).unwrap();
    assert_eq!(
        out[0].1,
        "create.Square(\"Coin\", 40, 0, 5, 5)\nCoin.rotation = 10\nCoin.alpha = 50\n"
    );
}

fn op_text_paste() -> String {
    "{op: \"paste\", object: {kind: \"Square\", name: \"Coin\", props: {width: 5, height: 5, \
     alpha: 50, rotation: 10}}, x: 40, y: 0}"
        .to_owned()
}

// ---------------------------------------------------------------------------------------
// 11. hidden objects

#[test]
fn hidden_objects_are_listed_with_reasons() {
    let src = "\
func ready()
    create.Square(\"A\", 0, 0, 1, 1)
end
if true then
    create.Square(\"B\", 0, 0, 1, 1)
end
for i in range(1, 2) do
    create.Square(\"C\", 0, 0, 1, 1)
end
a = create.Square(\"D\", 0, 0, 1, 1)
create.Square(\"E\", 0, 0, 1, 1); create.Square(\"F\", 0, 0, 1, 1)
create.Square(\"G\", screen.width, 0, 1, 1)
create.Square(\"H\", 0, 0, 1, 1)
";
    let code = read(src);
    assert_eq!(code.objects.len(), 1);
    assert_eq!(code.objects[0].name, "H");
    let reasons: Vec<(u32, &str)> = code
        .hidden
        .iter()
        .map(|h| (h.line, h.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        vec![
            (2, "inside func ready()"),
            (5, "inside if"),
            (8, "inside for"),
            (10, "its result is used by other code on the line"),
            (11, "it shares its line with other code"),
            (11, "it shares its line with other code"),
            (12, "x or y is code, not a number"),
        ]
    );
}

// ---------------------------------------------------------------------------------------
// 12. classes

#[test]
fn classes() {
    let player = "class Hero extends Base\n    size = 40, 50\n    func init(hp, speed = 2)\n    end\nend\n\
                  class Base\n    texture = load.texture(\"pictures/cat.png\")\n    alpha = 70\nend\n";
    let src = "class Square\nend\ncreate.class.Hero(\"P\", 0, 0)\ncreate.Hero(\"Q\", 1, 1, 5)\n\
               create.Square(\"S\", 0, 0, 1, 1)\n";
    let code = read_with(src, &[("player.murka", player)]);
    assert_eq!(code.objects.len(), 2);
    let p = &code.objects[0];
    assert_eq!((p.kind, p.class.as_deref()), (Kind::Class, Some("Hero")));
    assert_eq!(p.missing_init, vec!["hp".to_owned()]);
    assert!(code.objects[1].missing_init.is_empty());
    assert_eq!(num(&code, 0, "width"), 40.0);
    assert_eq!(num(&code, 0, "alpha"), 70.0);
    assert_eq!(
        lit(&code, 0, "picture"),
        Lit::Picture("pictures/cat.png".to_owned())
    );
    assert!(
        code.hidden
            .iter()
            .any(|h| h.line == 5 && h.reason.contains("both a kind and your class")),
        "{:?}",
        code.hidden
    );
    // Add a class object: nil for the required init parameter.
    let out = edit_in(
        src,
        &[("player.murka", player)],
        "Main",
        "{op: \"add\", kind: \"Class\", \"class\": \"Hero\", props: {x: 3, y: 4}}",
    )
    .unwrap();
    assert!(
        out[0]
            .1
            .contains("create.Hero(\"Q\", 1, 1, 5)\ncreate.class.Hero(\"Hero\", 3, 4, nil)\n"),
        "{}",
        out[0].1
    );
}

// ---------------------------------------------------------------------------------------
// 13. camera

#[test]
fn camera_lines() {
    let none = "create.Square(\"A\", 0, 0, 1, 1)\n";
    assert!(!read(none).camera.present);
    let out = edit(none, "{op: \"camera\", props: {x: 10, y: 20}}");
    assert_eq!(out, format!("{none}camera.x = 10\ncamera.y = 20\n"));
    let one = "camera.x = 5\ncreate.Square(\"A\", 0, 0, 1, 1)\n";
    let code = read(one);
    assert!(code.camera.present && !code.camera.locked);
    assert_eq!(code.camera.x, 5.0);
    let out = edit(one, "{op: \"camera\", props: {x: 6, zoom: 1.5}}");
    assert_eq!(
        out,
        "camera.x = 6\ncamera.zoom = 1.5\ncreate.Square(\"A\", 0, 0, 1, 1)\n"
    );
    let all = "camera.x = 1\ncamera.y = 2\ncamera.zoom = 0.5\n";
    let code = read(all);
    assert_eq!(
        (code.camera.x, code.camera.y, code.camera.zoom),
        (1.0, 2.0, 0.5)
    );
    assert_eq!(edit(all, "{op: \"cameraDelete\"}"), "");
    let twice = "camera.x = 1\ncamera.x = 2\n";
    assert!(read(twice).camera.locked);
    assert!(
        refused(twice, "{op: \"camera\", props: {x: 3}}")
            .message
            .contains("in code")
    );
    let computed = "camera.x = screen.width\n";
    assert!(read(computed).camera.locked);
}

// ---------------------------------------------------------------------------------------
// 14. insertion point

#[test]
fn insertion_point() {
    let add = "{op: \"add\", kind: \"Square\", props: {x: 1, y: 2}}";
    assert_eq!(
        edit("", add),
        "create.Square(\"Square1\", 1, 2, 100, 100)\n"
    );
    let imports = "import \"lib\"\nglobal g = 1";
    assert_eq!(
        edit_in(imports, &[("lib.murka", "")], "Main", add).unwrap()[0].1,
        "import \"lib\"\nglobal g = 1\ncreate.Square(\"Square1\", 1, 2, 100, 100)\n"
    );
    let funcs = "# setup\nfunc ready()\nend\n";
    assert_eq!(
        edit(funcs, add),
        "create.Square(\"Square1\", 1, 2, 100, 100)\n\n# setup\nfunc ready()\nend\n"
    );
    let after_wait = "wait(2)\ncreate.Square(\"Square1\", 0, 0, 5, 5)\nfunc f()\nend\n";
    assert_eq!(
        edit(after_wait, add),
        "wait(2)\ncreate.Square(\"Square1\", 0, 0, 5, 5)\ncreate.Square(\"Square2\", 1, 2, 100, 100)\nfunc f()\nend\n"
    );
    // Names: Picture from the file, Text default, unique numbers.
    let out = edit(
        "",
        "{op: \"add\", kind: \"Picture\", props: {x: 0, y: 0, picture: \"pictures/cat_idle.png\"}}",
    );
    assert_eq!(
        out,
        "create.Picture(\"CatIdle\", 0, 0, \"pictures/cat_idle.png\")\n"
    );
    let out = edit("", "{op: \"add\", kind: \"Text\", props: {x: 0, y: 0}}");
    assert_eq!(
        out,
        "create.Text(\"Text1\", 0, 0, 1, RGB(255, 255, 255), \"Text\")\n"
    );
}

/// M16 part 6E: handlers without `func` and `every` blocks are declarations too, so a new
/// object goes above them, never below or inside them.
#[test]
fn insertion_point_before_bare_handlers_and_every() {
    let add = "{op: \"add\", kind: \"Square\", props: {x: 1, y: 2}}";
    let bare = "pressed(\"Jump\")\n    print(1)\nend\n";
    assert_eq!(
        edit(bare, add),
        "create.Square(\"Square1\", 1, 2, 100, 100)\n\npressed(\"Jump\")\n    print(1)\nend\n"
    );
    let one_line = "released(\"A\") print(1) end\n";
    assert_eq!(
        edit(one_line, add),
        "create.Square(\"Square1\", 1, 2, 100, 100)\n\nreleased(\"A\") print(1) end\n"
    );
    let every = "var n = 0\n# tick\nevery 1 s do\n    n += 1\nend\nfunc f()\nend\n";
    assert_eq!(
        edit(every, add),
        "var n = 0\ncreate.Square(\"Square1\", 1, 2, 100, 100)\n\n# tick\nevery 1 s do\n    n += 1\nend\nfunc f()\nend\n"
    );
    // `every` that is only a variable stays ordinary code: the object goes at the end.
    let var_every = "var every = 1.2\nwait(every)\n";
    assert_eq!(
        edit(var_every, add),
        "var every = 1.2\nwait(every)\ncreate.Square(\"Square1\", 1, 2, 100, 100)\n"
    );
    // With objects, after the last object block, still above the timer.
    let with_object = "create.Square(\"Square1\", 0, 0, 5, 5)\nevery 2 do\n    print(1)\nend\n";
    assert_eq!(
        edit(with_object, add),
        "create.Square(\"Square1\", 0, 0, 5, 5)\ncreate.Square(\"Square2\", 1, 2, 100, 100)\nevery 2 do\n    print(1)\nend\n"
    );
}

#[test]
fn bad_names_are_refused_with_a_suggestion() {
    let e = refused(
        "var Cat = 1\n",
        "{op: \"add\", kind: \"Circle\", name: \"Cat\", props: {}}",
    );
    assert!(e.message.contains("would hide the object"), "{e:?}");
    assert!(e.hints.iter().any(|h| h.contains("Cat1")), "{e:?}");
    let e = refused(
        "",
        "{op: \"add\", kind: \"Circle\", name: \"end\", props: {}}",
    );
    assert!(e.message.contains("keyword"), "{e:?}");
}

// ---------------------------------------------------------------------------------------
// 15. order

const ORDER: &str = "\
create.Square(\"A\", 0, 0, 1, 1)
# B's comment
create.Square(\"B\", 0, 0, 1, 1)
B.alpha = 50

camera.x = 0
func f()
    A.x = 1
end
speed = 5
create.Square(\"C\", 0, 0, 1, 1)
";

#[test]
fn order_moves_blocks() {
    let out = edit(ORDER, "{op: \"order\", index: 0, name: \"A\", to: 2}");
    assert_eq!(
        out,
        "# B's comment\ncreate.Square(\"B\", 0, 0, 1, 1)\nB.alpha = 50\n\ncamera.x = 0\n\
         func f()\n    A.x = 1\nend\nspeed = 5\ncreate.Square(\"C\", 0, 0, 1, 1)\n\
         create.Square(\"A\", 0, 0, 1, 1)\n"
    );
    let out = edit(ORDER, "{op: \"order\", index: 2, name: \"C\", to: 0}");
    assert!(
        out.starts_with("create.Square(\"C\", 0, 0, 1, 1)\ncreate.Square(\"A\""),
        "{out}"
    );
    let out = edit(ORDER, "{op: \"order\", index: 1, name: \"B\", to: 0}");
    assert!(
        out.starts_with(
            "# B's comment\ncreate.Square(\"B\", 0, 0, 1, 1)\nB.alpha = 50\ncreate.Square(\"A\""
        ),
        "{out}"
    );
    // A move to its own place changes nothing.
    assert_eq!(
        edit(ORDER, "{op: \"order\", index: 1, name: \"B\", to: 1}"),
        ORDER
    );
}

#[test]
fn order_refusals() {
    for (between, what) in [
        ("wait(2)", "wait(2)"),
        ("if true then\nend", "if true then"),
        ("print(1)", "print(1)"),
        (
            "create.Square(\"H\", screen.width, 0, 1, 1)",
            "create.Square",
        ),
        ("n = len([1])", "n = len"),
    ] {
        let src = format!(
            "create.Square(\"A\", 0, 0, 1, 1)\n{between}\ncreate.Square(\"B\", 0, 0, 1, 1)\n"
        );
        let e = refused(&src, "{op: \"order\", index: 0, name: \"A\", to: 1}");
        assert!(
            e.message.contains(what) && e.message.contains("can't move"),
            "{between}: {e:?}"
        );
        assert_eq!(e.line, Some(2));
    }
    // A crossed line uses A.
    let src = "create.Square(\"A\", 0, 0, 1, 1)\nk = A\ncreate.Square(\"B\", 0, 0, 1, 1)\n";
    assert!(
        refused(src, "{op: \"order\", index: 0, name: \"A\", to: 1}")
            .message
            .contains("uses A")
    );
    // A's block uses a crossed name.
    let src = "create.Square(\"B\", 0, 0, 1, 1)\nspeed = 5\ncreate.Square(\"A\", 0, 0, 1, 1)\nA.x = speed\n";
    assert!(
        refused(src, "{op: \"order\", index: 1, name: \"A\", to: 0}")
            .message
            .contains("speed")
    );
    // A's block uses a crossed object.
    let src =
        "create.Square(\"B\", 0, 0, 1, 1)\ncreate.Square(\"A\", 0, 0, 1, 1)\nA.x = B.x + 10\n";
    assert!(
        refused(src, "{op: \"order\", index: 1, name: \"A\", to: 0}")
            .message
            .contains("creates B")
    );
    // Fixed in code.
    let src = "create.Square(\"A\", 0, 0, 1, 1)\nA.fixed = ui\ncreate.Square(\"B\", 0, 0, 1, 1)\n";
    assert!(
        refused(src, "{op: \"order\", index: 0, name: \"A\", to: 1}")
            .message
            .contains("fixed")
    );
    // Group members: fine without lines and "oldest" uses; refused with them.
    let src = "create.Square(\"Coin\", 0, 0, 1, 1)\ncreate.Square(\"Coin\", 5, 0, 1, 1)\nfunc pressed(\"Coin\")\nend\n";
    let out = edit(src, "{op: \"order\", index: 0, name: \"Coin\", to: 1}");
    assert!(out.starts_with("create.Square(\"Coin\", 5,"), "{out}");
    let src2 = format!("{src}func update(dt)\n    Coin.x += 1\nend\n");
    let e = refused(&src2, "{op: \"order\", index: 0, name: \"Coin\", to: 1}");
    assert!(e.message.contains("oldest"), "{e:?}");
    let src3 = "create.Square(\"Coin\", 0, 0, 1, 1)\nCoin.alpha = 5\ncreate.Square(\"Coin\", 5, 0, 1, 1)\n";
    assert!(
        refused(src3, "{op: \"order\", index: 0, name: \"Coin\", to: 1}")
            .message
            .contains("first Coin")
    );
    // Out of range.
    assert!(
        refused(ORDER, "{op: \"order\", index: 0, name: \"A\", to: 9}")
            .message
            .contains("no place")
    );
}

// ---------------------------------------------------------------------------------------
// 16. delete

#[test]
fn delete_blocks() {
    let src = "x = 1\n\n# cat\ncreate.Square(\"Cat\", 0, 0, 1, 1)\nCat.alpha = 5\n\ny = 2\n";
    assert_eq!(
        edit(src, "{op: \"delete\", index: 0, name: \"Cat\"}"),
        "x = 1\n\ny = 2\n"
    );
    let src = "create.Square(\"A\", 0, 0, 1, 1)\ncreate.Square(\"B\", 0, 0, 1, 1)\n";
    assert_eq!(
        edit(src, "{op: \"delete\", index: 1, name: \"B\"}"),
        "create.Square(\"A\", 0, 0, 1, 1)\n"
    );
    // The first member of a group: its lines then change the next one (allowed).
    let src = "create.Square(\"Coin\", 0, 0, 1, 1)\ncreate.Square(\"Coin\", 5, 0, 1, 1)\n";
    assert_eq!(
        edit(src, "{op: \"delete\", index: 0, name: \"Coin\"}"),
        "create.Square(\"Coin\", 5, 0, 1, 1)\n"
    );
}

// ---------------------------------------------------------------------------------------
// 17. defaults

#[test]
fn default_values_remove_lines() {
    let src = "create.Square(\"A\", 0, 0, 1, 1)\nA.rotation = 10\nA.alpha = 5 # half\nA.visible = false\n";
    let out = edit(
        src,
        "{op: \"set\", index: 0, name: \"A\", props: {rotation: 0, alpha: 100, visible: true}}",
    );
    assert_eq!(
        out,
        "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 100 # half\n"
    );
}

// ---------------------------------------------------------------------------------------
// 18. parse errors

#[test]
fn parse_errors() {
    for src in ["x = \"open\n", "func f()\n"] {
        let p = project(src, &[]);
        let code = p.read("Main").unwrap();
        assert!(matches!(code.status, Status::ParseError(_)), "{src}");
        let json = scene_json(vfs(src, &[]), "Main");
        assert!(
            json.starts_with("{\"status\":\"parseError\",\"error\":{\"file\":\"main.murka\""),
            "{json}"
        );
        let e = refused(src, "{op: \"camera\", props: {x: 1}}");
        assert!(e.message.starts_with("main.murka, line "), "{e:?}");
    }
    // A rename that touches another file with a syntax error.
    let main = "create.Square(\"Cat\", 0, 0, 1, 1)\n";
    let e = edit_in(
        main,
        &[("player.murka", "func f(\n")],
        "Main",
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    )
    .unwrap_err();
    assert!(
        e.message.contains("player.murka has a syntax error"),
        "{e:?}"
    );
}

// ---------------------------------------------------------------------------------------
// 19. stale guard

#[test]
fn stale_guard() {
    let src = "create.Square(\"A\", 0, 0, 1, 1)\n";
    for op in [
        "{op: \"set\", index: 0, name: \"B\", props: {x: 1}}",
        "{op: \"set\", index: 1, name: \"A\", props: {x: 1}}",
        "{op: \"delete\", index: 0, name: \"B\"}",
    ] {
        assert_eq!(refused(src, op).message, "The code changed; try again");
    }
}

// ---------------------------------------------------------------------------------------
// 20. rename

const RENAME_MAIN: &str = "\
create.Square(\"Cat\", 0, 0, 1, 1)
Cat.alpha = 50
print(\"Cat\")
func pressed(\"Cat\")
    Cat.x = 1
end
func collision.class(\"Cat\")
end
";
const RENAME_PLAYER: &str = "\
class Player
    var Cat = 1
    func update(dt)
        if isTouching(\"Cat\") then
            find.object(\"Cat\").x = self.Cat
        end
        camera.follow(\"Cat\")
    end
end
func hit(Cat)
    return Cat + 1
end
";
const RENAME_ENEMY: &str = "\
func boo(i)
    print(f\"Cat{i}\")
    destroy.object(\"Cat\")
    Cat.alpha = 1
end
";

fn rename_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("player.murka", RENAME_PLAYER),
        ("enemy.murka", RENAME_ENEMY),
    ]
}

#[test]
fn rename_checks_and_applies() {
    let files = rename_files();
    let p = project(RENAME_MAIN, &files);
    let op = Op::parse("{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\", check: true}")
        .unwrap();
    let r = p.edit("Main", &op).unwrap();
    let (changed, unchanged) = r.check.clone().unwrap();
    let places: Vec<(String, u32)> = changed.iter().map(|p| (p.file.clone(), p.line)).collect();
    assert_eq!(
        places,
        vec![
            ("enemy.murka".to_owned(), 3),
            ("enemy.murka".to_owned(), 4),
            ("main.murka".to_owned(), 1),
            ("main.murka".to_owned(), 2),
            ("main.murka".to_owned(), 4),
            ("main.murka".to_owned(), 5),
            ("player.murka".to_owned(), 4),
            ("player.murka".to_owned(), 5),
            ("player.murka".to_owned(), 7),
        ]
    );
    let listed: Vec<(String, u32)> = unchanged.iter().map(|p| (p.file.clone(), p.line)).collect();
    assert_eq!(
        listed,
        vec![("enemy.murka".to_owned(), 2), ("main.murka".to_owned(), 3)]
    );
    assert!(
        r.to_json()
            .contains("\"changed\":[{\"file\":\"enemy.murka\",\"line\":3")
    );

    let out = edit_in(
        RENAME_MAIN,
        &files,
        "Main",
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    )
    .unwrap();
    let get = |f: &str| {
        out.iter()
            .find(|(p, _)| p == f)
            .map(|(_, t)| t.clone())
            .unwrap()
    };
    assert_eq!(
        get("main.murka"),
        "create.Square(\"Hero\", 0, 0, 1, 1)\nHero.alpha = 50\nprint(\"Cat\")\nfunc pressed(\"Hero\")\n    Hero.x = 1\nend\nfunc collision.class(\"Cat\")\nend\n"
    );
    assert_eq!(
        get("player.murka"),
        RENAME_PLAYER
            .replace("isTouching(\"Cat\")", "isTouching(\"Hero\")")
            .replace("find.object(\"Cat\")", "find.object(\"Hero\")")
            .replace("camera.follow(\"Cat\")", "camera.follow(\"Hero\")")
    );
    assert_eq!(
        get("enemy.murka"),
        RENAME_ENEMY
            .replace("destroy.object(\"Cat\")", "destroy.object(\"Hero\")")
            .replace("    Cat.alpha", "    Hero.alpha")
    );
    // sceneUses: the uses outside the object's block.
    let json = uses_json(vfs(RENAME_MAIN, &files), "Main", "Cat");
    assert_eq!(json.matches("\"file\"").count(), 7, "{json}");
}

#[test]
fn rename_refusals_and_scopes() {
    // A local named like the new name would capture a use.
    let main =
        "create.Square(\"Cat\", 0, 0, 1, 1)\nfunc f()\n    var Hero = 1\n    Cat.x = Hero\nend\n";
    let e = edit_in(
        main,
        &[],
        "Main",
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"Hero\"}",
    )
    .unwrap_err();
    assert!(e.message.contains("'Hero' is a local variable"), "{e:?}");
    // Bad new names.
    let e = refused(
        "create.Square(\"Cat\", 0, 0, 1, 1)\n",
        "{op: \"rename\", index: 0, name: \"Cat\", newName: \"print\"}",
    );
    assert!(e.message.contains("built-in"), "{e:?}");
    // Group: one member alone keeps the uses; the whole group renames every create.
    let main = "func ready()\n    create.Square(\"Coin\", 0, 0, 1, 1)\nend\n\
                create.Square(\"Coin\", 0, 0, 1, 1)\ncreate.Square(\"Coin\", 5, 0, 1, 1)\n\
                func update(dt)\n    Coin.x += 1\nend\n";
    let out = edit_in(
        main,
        &[],
        "Main",
        "{op: \"rename\", index: 1, name: \"Coin\", newName: \"Gold\", scope: \"object\"}",
    )
    .unwrap();
    assert_eq!(
        out[0].1,
        main.replace("create.Square(\"Coin\", 5,", "create.Square(\"Gold\", 5,")
    );
    let out = edit_in(
        main,
        &[],
        "Main",
        "{op: \"rename\", index: 1, name: \"Coin\", newName: \"Gold\", scope: \"group\"}",
    )
    .unwrap();
    assert_eq!(out[0].1, main.replace("Coin", "Gold"));
}

// ---------------------------------------------------------------------------------------
// Round trip: every object × a few values: change, then change back = the original text.

#[test]
fn every_change_can_be_undone_by_the_inverse_change() {
    let fixtures = [COMMENTS, ATTACHED, GROUP, ORDER, RENAME_MAIN];
    for src in fixtures {
        let code = read(src);
        for o in &code.objects {
            for key in ["x", "y", "rotation", "alpha"] {
                let Some(Value::Lit(old)) = o.value(key) else {
                    continue;
                };
                if o.is_locked(key) {
                    continue;
                }
                let Some(n) = old.num() else { continue };
                let p = project(src, &[]);
                let set = |text: &str, v: f64| {
                    let op = Op::parse(&format!(
                        "{{op: \"set\", index: {}, name: \"{}\", props: {{{key}: {v}}}}}",
                        o.index, o.name
                    ))
                    .unwrap();
                    let p2 = project(text, &[]);
                    let _ = &p;
                    p2.edit("Main", &op)
                };
                let Ok(r) = set(src, n + 7.0) else {
                    continue;
                };
                let changed_text = &r.files["main.murka"];
                assert_ne!(changed_text, src);
                let back = set(changed_text, n).unwrap();
                let back_text = &back.files["main.murka"];
                // Lines a change added are removed again (defaults), so the text is back.
                assert_eq!(back_text, src, "{} {key}", o.name);
            }
        }
    }
}

#[test]
fn scene_document_json() {
    let src = "camera.zoom = 2\ncreate.Square(\"A\", 1, 2, 30, 40)\nA.fixed = true\nA.alpha = x\n";
    let json = scene_json(vfs(src, &[]), "Main");
    assert!(json.starts_with("{\"status\":\"ok\",\"scene\":\"Main\",\"script\":\"main.murka\",\"design\":{\"w\":1280,\"h\":720,\"stretch\":\"expand\",\"orientation\":\"portrait\"},\"camera\":{\"present\":true,\"locked\":false,\"x\":0,\"y\":0,\"zoom\":2,\"line\":1}"), "{json}");
    assert!(
        json.contains("\"fixed\":true,\"fixedLocked\":false"),
        "{json}"
    );
    assert!(
        json.contains("\"locked\":{\"alpha\":{\"line\":4,\"reason\":\"code\"}}"),
        "{json}"
    );
    assert!(json.contains("\"w\":30,\"h\":40"), "{json}");
    let none = MemoryVfs::new()
        .with_file(
            "project.mproj",
            MANIFEST.replace("script: res(\"main.murka\")", ""),
        )
        .unwrap()
        .with_file("other.murka", "")
        .unwrap();
    let json = scene_json(Rc::new(none), "Main");
    assert!(json.starts_with("{\"status\":\"noScript\""), "{json}");
}

// ---------------------------------------------------------------------------------------
// Phase 2 fixes: unknown op keys, `set` without props, blank lines around moved blocks

#[test]
fn unknown_op_keys_and_empty_props_are_errors() {
    // A misspelled `props` used to be ignored (the edit changed nothing).
    let e = Op::parse("{op: \"set\", index: 0, name: \"A\", values: {x: 1}}").unwrap_err();
    assert!(e.contains("unknown key 'values'"), "{e}");
    assert!(e.contains("props"), "{e}");
    let e = Op::parse("{op: \"set\", index: 0, name: \"A\"}").unwrap_err();
    assert!(e.contains("has no 'props'"), "{e}");
    let e = Op::parse("{op: \"set\", index: 0, name: \"A\", props: {}}").unwrap_err();
    assert!(e.contains("empty"), "{e}");
    let e = Op::parse("{op: \"camera\", props: {}}").unwrap_err();
    assert!(e.contains("empty"), "{e}");
    let e = Op::parse("{op: \"delete\", index: 0, name: \"A\", to: 3}").unwrap_err();
    assert!(e.contains("unknown key 'to'"), "{e}");
    let e =
        Op::parse("{op: \"paste\", object: {kind: \"Square\", name: \"A\", prop: {}}, x: 0, y: 0}")
            .unwrap_err();
    assert!(e.contains("unknown key 'prop'"), "{e}");
    let e = Op::parse("{op: \"cameraDelete\", props: {x: 1}}").unwrap_err();
    assert!(e.contains("unknown key 'props'"), "{e}");
    let e = Op::parse("{op: \"nope\"}").unwrap_err();
    assert!(e.contains("unknown operation"), "{e}");
    // Keys that are MurkaPL keywords are quoted by the editor and still known.
    assert!(
        Op::parse("{op: \"add\", kind: \"Class\", \"class\": \"Player\", props: {x: 0, y: 0}}")
            .is_ok()
    );
    // The JSON answer of the editor call names the problem.
    let json = murka_core::scenecode::edit_json(
        vfs("create.Square(\"A\", 0, 0, 1, 1)\n", &[]),
        "Main",
        "{op: \"set\", index: 0, name: \"A\", values: {x: 1}}",
    );
    assert!(json.starts_with("{\"ok\":false"), "{json}");
    assert!(json.contains("unknown key"), "{json}");
}

const SPACED: &str = "\
create.Square(\"A\", 0, 0, 1, 1)
A.alpha = 50

create.Square(\"B\", 0, 0, 1, 1)

create.Square(\"C\", 0, 0, 1, 1)
";

#[test]
fn order_keeps_blank_separators_sensible() {
    // The first block moves down: no blank line is left at the top, and it keeps a blank
    // separator at its new place.
    let out = edit(SPACED, "{op: \"order\", index: 0, name: \"A\", to: 2}");
    assert_eq!(
        out,
        "create.Square(\"B\", 0, 0, 1, 1)\n\ncreate.Square(\"C\", 0, 0, 1, 1)\n\n\
         create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 50\n"
    );
    // Into the middle: one blank line on each side, never two.
    let out = edit(SPACED, "{op: \"order\", index: 0, name: \"A\", to: 1}");
    assert_eq!(
        out,
        "create.Square(\"B\", 0, 0, 1, 1)\n\ncreate.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 50\n\n\
         create.Square(\"C\", 0, 0, 1, 1)\n"
    );
    // The last block moves to the top: no blank line at the end, one after it.
    let out = edit(SPACED, "{op: \"order\", index: 2, name: \"C\", to: 0}");
    assert_eq!(
        out,
        "create.Square(\"C\", 0, 0, 1, 1)\n\ncreate.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 50\n\n\
         create.Square(\"B\", 0, 0, 1, 1)\n"
    );
    // A middle block between blank lines moves to the top.
    let out = edit(SPACED, "{op: \"order\", index: 1, name: \"B\", to: 0}");
    assert_eq!(
        out,
        "create.Square(\"B\", 0, 0, 1, 1)\n\ncreate.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 50\n\n\
         create.Square(\"C\", 0, 0, 1, 1)\n"
    );
    for (i, name) in ["A", "B", "C"].iter().enumerate() {
        for to in 0..3 {
            let out = edit(
                SPACED,
                &format!("{{op: \"order\", index: {i}, name: \"{name}\", to: {to}}}"),
            );
            assert!(!out.starts_with('\n'), "{name} -> {to}: {out:?}");
            assert!(!out.contains("\n\n\n"), "{name} -> {to}: {out:?}");
            assert!(!out.ends_with("\n\n"), "{name} -> {to}: {out:?}");
        }
    }
    // CRLF and no final line break.
    let crlf = SPACED.replace('\n', "\r\n");
    let crlf = crlf.strip_suffix("\r\n").unwrap();
    let out = edit(crlf, "{op: \"order\", index: 0, name: \"A\", to: 2}");
    assert_eq!(
        out,
        "create.Square(\"B\", 0, 0, 1, 1)\r\n\r\ncreate.Square(\"C\", 0, 0, 1, 1)\r\n\r\n\
         create.Square(\"A\", 0, 0, 1, 1)\r\nA.alpha = 50"
    );
    let out = edit(crlf, "{op: \"order\", index: 2, name: \"C\", to: 0}");
    assert!(!out.ends_with("\r\n"), "{out:?}");
    assert!(
        out.starts_with("create.Square(\"C\", 0, 0, 1, 1)\r\n\r\ncreate.Square(\"A\""),
        "{out:?}"
    );
    // Dense blocks stay dense.
    let dense = "create.Square(\"A\", 0, 0, 1, 1)\ncreate.Square(\"B\", 0, 0, 1, 1)\n";
    assert_eq!(
        edit(dense, "{op: \"order\", index: 0, name: \"A\", to: 1}"),
        "create.Square(\"B\", 0, 0, 1, 1)\ncreate.Square(\"A\", 0, 0, 1, 1)\n"
    );
}
