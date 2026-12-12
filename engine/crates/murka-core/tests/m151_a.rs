//! M15.1 part A (`docs/m15.1.md` §1, §3, §4): `function` = `func`, `find.objects`,
//! `obj.exists` and `Enemy[i]`, lowercase `create.square` and friends (also in the scene
//! editor's code reader and edits), with their error hints.

use std::rc::Rc;

use murka_core::scenecode::{Kind, Op, Project, Status};
use murka_core::vfs::{MemoryVfs, Vfs};
use murka_core::{Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 2, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255])
            .unwrap();
    }
    out
}

struct Run {
    game: Game,
    out: BufferSink,
}

fn open(main: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("cat.png", png())
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config)?;
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start()?;
    Ok(Run { game, out })
}

fn run(main: &str) -> Run {
    match open(main) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

impl Run {
    fn frames(&mut self, n: usize) -> String {
        for _ in 0..n {
            if let Err(e) = self.game.frame(DT) {
                panic!("unexpected error: {}", e.render());
            }
        }
        self.out.take()
    }

    fn tap(&mut self, x: f64, y: f64) -> String {
        self.game.touch_at(murka_core::TouchPhase::Down, 0, x, y);
        let mut out = self.frames(1);
        self.game.touch_at(murka_core::TouchPhase::Up, 0, x, y);
        out += &self.frames(1);
        out
    }
}

/// The first error of a game (compile or run time), rendered.
fn rendered(main: &str) -> String {
    let mut r = match open(main) {
        Ok(r) => r,
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
        Err(e) => panic!("unexpected error {e}"),
    };
    for _ in 0..3 {
        match r.game.frame(DT) {
            Ok(_) => {}
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    panic!("expected an error for {main:?}");
}

// ---- §1 function -----------------------------------------------------------------------

#[test]
fn function_is_a_synonym_of_func_for_handlers_and_methods() {
    let mut r = run("create.Square(\"A\", 0, 0, 40, 40)\n\
         function pressed(\"A\")\n    print(\"pressed\")\nend\n\
         function twice(a)\n    return a * 2\nend\n\
         class Cat\n    function ready()\n        print(\"ready\")\n    end\nend\n\
         print(twice(4))\n\
         create.class.Cat(\"Cat\", 100, 100)\n");
    assert_eq!(r.frames(1), "8\nready\n");
    assert_eq!(r.tap(0.0, 0.0), "pressed\n");
}

#[test]
fn function_after_a_dot_is_a_member_name_not_func() {
    let text = rendered("create.Square(\"A\", 0, 0, 10, 10)\nprint(A.function)\n");
    assert!(text.contains("no property or method 'function'"), "{text}");
}

#[test]
fn text_find_gives_nil_and_the_docs_say_so() {
    let mut r = run("print(\"abc\".find(\"z\"))\n");
    assert_eq!(r.frames(1), "nil\n");
    let text = rendered("var x = \"a\".contains(\"a\")\n");
    assert!(!text.contains("-1"), "{text}");
    assert!(text.contains("which is nil when it is not there"), "{text}");
}

#[test]
fn function_cannot_be_a_name_and_messages_say_func() {
    let text = rendered("var function = 5\n");
    assert!(
        text.contains("'function' is a keyword (the same as 'func')"),
        "{text}"
    );
    // The other languages' words still say how to write it.
    let text = rendered("def f()\nend\n");
    assert!(
        text.contains("MurkaPL declares functions with 'func', not 'def'"),
        "{text}"
    );
}

// ---- §3 find.objects, exists, Enemy[i] ----------------------------------------------------

const ENEMIES: &str = "create.Square(\"Enemy\", 0, 0, 10, 10)\n\
     create.Square(\"Enemy\", 50, 0, 10, 10)\n\
     create.Square(\"Enemy\", 100, 0, 10, 10)\n";

#[test]
fn find_objects_lists_same_named_objects_oldest_first() {
    let mut r = run(&format!(
        "{ENEMIES}var list = find.objects(\"Enemy\")\n\
         create.Square(\"Enemy\", 150, 0, 10, 10)\n\
         print(len(list), len(find.objects(\"Enemy\")))\n\
         print(list[0].x, list[1].x, list[2].x)\n\
         print(len(find.objects(\"Nobody\")))\n\
         print(find.objects(\"Enemy\")[3].x)\n"
    ));
    assert_eq!(r.frames(1), "3 4\n0.0 50.0 100.0\n0\n150.0\n");
}

#[test]
fn a_destroyed_object_stays_in_the_snapshot_and_says_exists_false() {
    let mut r = run(&format!(
        "{ENEMIES}var list = find.objects(\"Enemy\")\n\
         print(list[0].exists)\n\
         destroy.object(list[0])\n\
         print(list[0].exists, list[1].exists)\n\
         print(len(list), len(find.objects(\"Enemy\")))\n\
         var alive = 0\n\
         for e in list do\n    if e.exists then alive += 1 end\nend\n\
         print(alive)\n"
    ));
    assert_eq!(r.frames(1), "true\nfalse true\n3 2\n2\n");
    let text = rendered(&format!(
        "{ENEMIES}var list = find.objects(\"Enemy\")\ndestroy.object(list[0])\nlist[0].x = 5\n"
    ));
    assert!(text.contains("was destroyed"), "{text}");
}

#[test]
fn enemy_index_is_find_objects_index() {
    let mut r = run(&format!(
        "{ENEMIES}print(Enemy[0].x, Enemy[1].x, Enemy[2].x, Enemy[-1].x)\n\
         Enemy[1].x = 7\n\
         Enemy[2].x += 1\n\
         var i = 2\n\
         print(Enemy[1].x, Enemy[i].x, Enemy.x)\n\
         Enemy[0].y.smooth = 30, 0.1\n\
         print(find.objects(\"Enemy\")[1] == Enemy[1])\n"
    ));
    assert_eq!(r.frames(1), "0.0 50.0 100.0 100.0\n7.0 101.0 0.0\ntrue\n");
}

#[test]
fn enemy_index_in_a_class_and_in_a_function() {
    let mut r = run(&format!(
        "{ENEMIES}class Boss\n    func hit()\n        Enemy[1].x = 9\n    end\nend\n\
         func shift(n)\n    return Enemy[n].x\nend\n\
         create.class.Boss(\"Boss\", 0, 100)\n\
         Boss.hit()\n\
         print(shift(1), shift(2))\n"
    ));
    assert_eq!(r.frames(1), "9.0 100.0\n");
}

#[test]
fn a_local_named_like_an_object_still_indexes_the_local() {
    let mut r = run(&format!(
        "{ENEMIES}func first(Enemy)\n    return Enemy[0]\nend\n\
         var Enemies = [5, 6]\n\
         print(first([\"a\", \"b\"]), Enemies[1])\n"
    ));
    assert_eq!(r.frames(1), "a 6\n");
}

#[test]
fn enemy_index_out_of_range_says_how_many_exist() {
    let text = rendered(&format!("{ENEMIES}Enemy[9].x = 1\n"));
    assert!(
        text.contains("Enemy[9] is out of range: there are 3 objects named 'Enemy'")
            && text.contains("from 0 to 2")
            && text.contains("usage: Name[index]")
            && text.contains("example: Enemy[0].x = 100"),
        "{text}"
    );
    let text = rendered(&format!(
        "{ENEMIES}destroy.object(Enemy[1])\ndestroy.object(Enemy[1])\nprint(Enemy[1].x)\n"
    ));
    assert!(
        text.contains("there is 1 object named 'Enemy', so only Enemy[0] exists"),
        "{text}"
    );
    let text = rendered(&format!(
        "{ENEMIES}destroy.class(\"GameObject\")\nprint(Enemy[0].x)\n"
    ));
    assert!(text.contains("there is no object named 'Enemy'"), "{text}");
    let text = rendered(&format!("{ENEMIES}print(Enemy[\"a\"])\n"));
    assert!(
        text.contains("the number in Enemy[...] must be a whole number, got string")
            && text.contains("usage: Name[index]"),
        "{text}"
    );
}

#[test]
fn find_objects_errors_show_usage() {
    let text = rendered("find.objects()\n");
    assert!(
        text.contains("find.objects() takes 1 argument but 0 were given")
            && text.contains("usage: find.objects(name)"),
        "{text}"
    );
    let text = rendered("find.objects(5)\n");
    assert!(
        text.contains("argument 1 (name)") && text.contains("usage: find.objects(name)"),
        "{text}"
    );
    let text = rendered("find.objectAt(\"A\")\n");
    assert!(
        text.contains("find.objectAt() takes 2 arguments but 1 was given"),
        "{text}"
    );
}

// ---- §4 lowercase kinds ---------------------------------------------------------------------

#[test]
fn lowercase_kinds_make_the_same_objects() {
    let mut r = run("create.square(\"S\", 1, 2, 30, 40)\n\
         create.circle(\"C\", 3, 4, 5)\n\
         create.text(\"T\", 0, 0, 1, RGB(255, 255, 255), \"hi\")\n\
         create.picture(\"P\", 5, 6, \"cat.png\")\n\
         create.picture(\"Q\", 5, 6, \"cat.png\", 20, 10)\n\
         create.shape.square(\"SS\", 7, 8, 9, 10)\n\
         create.shape.circle(\"SC\", 7, 8, 9)\n\
         create.animation(\"Anim\", \"cat.png\")\n\
         print(S.x, S.size, C.size, T.text, P.size, Q.size, SS.y, SC.y)\n\
         var s = create.Square(\"Cap\", 0, 0, 1, 1)\n\
         print(s.name)\n");
    assert_eq!(
        r.frames(1),
        "1.0 [30.0, 40.0] [10.0, 10.0] hi [2.0, 1.0] [20.0, 10.0] 8.0 8.0\nCap\n"
    );
    let snap = r.game.snapshot();
    for name in ["S", "C", "T", "P", "Q", "SS", "SC", "Cap"] {
        assert!(
            snap.contains(&format!("{name:?}")),
            "{name} missing:\n{snap}"
        );
    }
}

#[test]
fn lowercase_kinds_check_argument_counts_at_compile_time() {
    let text = rendered("create.square(\"S\", 0, 0, 30)\n");
    assert!(
        text.contains("create.square() takes 5 arguments but 4 were given")
            && text.contains("usage: create.Square(name, x, y, width, height)"),
        "{text}"
    );
    let text = rendered("create.picture(\"P\", 0, 0, \"cat.png\", 5)\n");
    assert!(
        text.contains("create.picture() takes 4 or 6 arguments but 5 were given"),
        "{text}"
    );
}

#[test]
fn lowercase_kinds_show_the_capitalized_usage_in_run_time_errors() {
    let text = rendered("var w = \"big\"\ncreate.square(\"S\", 0, 0, w, 10)\n");
    assert!(
        text.contains("argument 4 (width) of create.square() must be a number")
            && text.contains("usage: create.Square(name, x, y, width, height)"),
        "{text}"
    );
}

#[test]
fn other_spellings_of_a_kind_get_a_did_you_mean() {
    let text = rendered("create.SQUARE(\"S\", 0, 0, 1, 1)\n");
    assert!(text.contains("create.Square"), "{text}");
}

#[test]
fn a_class_named_like_a_kind_makes_the_plain_call_unclear() {
    // `class square`: create.square is unclear, create.Square is still the shape.
    let text = rendered("class square\nend\ncreate.square(\"S\", 0, 0, 1, 1)\n");
    assert!(
        text.contains("'square' is both a shape and your class: write create.shape.square(...) or create.class.square(...)"),
        "{text}"
    );
    let mut r = run(
        "class square\nend\ncreate.Square(\"S\", 0, 0, 1, 1)\ncreate.shape.square(\"T\", 0, 0, 1, 1)\ncreate.class.square(\"U\", 0, 0)\n",
    );
    assert_eq!(r.frames(1), "");
    // `class Square`: both spellings are unclear.
    let text = rendered("class Square\nend\ncreate.Square(\"S\", 0, 0, 1, 1)\n");
    assert!(
        text.contains("'Square' is both a shape and your class"),
        "{text}"
    );
    let text = rendered("class Square\nend\ncreate.square(\"S\", 0, 0, 1, 1)\n");
    assert!(
        text.contains("'square' is both a shape and your class 'Square': write create.shape.square(...) or create.class.Square(...)"),
        "{text}"
    );
    // The object kinds with no shape name the classes the same way.
    let text = rendered("class text\nend\ncreate.text(\"T\", 0, 0, 1, RGB(1, 2, 3), \"a\")\n");
    assert!(
        text.contains(
            "'text' is both an engine object kind and your class: write create.class.text(...)"
        ),
        "{text}"
    );
    let text = rendered("class Picture\nend\ncreate.picture(\"P\", 0, 0, \"cat.png\")\n");
    assert!(
        text.contains("'picture' is both an engine object kind and your class 'Picture'"),
        "{text}"
    );
}

#[test]
fn class_names_keep_their_exact_spelling() {
    let mut r = run(
        "class player\n    alpha = 50\nend\nclass Player\n    alpha = 60\nend\n\
         create.player(\"a\", 0, 0)\ncreate.Player(\"b\", 0, 0)\n\
         print(a.alpha, b.alpha)\n",
    );
    assert_eq!(r.frames(1), "50.0 60.0\n");
}

// ---- §4 scene editor reader and edits -----------------------------------------------------

fn project(main: &str) -> Project {
    let vfs: Rc<dyn Vfs> = Rc::new(
        MemoryVfs::new()
            .with_file(
                "project.mproj",
                "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
                 scenes = {Main: {script: res(\"main.murka\")}}\n",
            )
            .unwrap()
            .with_file("main.murka", main)
            .unwrap()
            .with_file("pictures/cat.png", vec![0u8; 4])
            .unwrap(),
    );
    Project::open(vfs).unwrap()
}

const LOWER: &str = "\
create.square(\"Sq\", 10, 20, 30, 40)\n\
Sq.rotation = 15\n\
create.circle(\"Ci\", 1, 2, 3)\n\
create.text(\"Tx\", 0, 300, 1, RGB(255, 255, 255), \"Score\")\n\
create.picture(\"Pi\", 5, 6, \"pictures/cat.png\")\n\
create.shape.square(\"Ss\", 0, 0, 5, 5)\n\
create.shape.circle(\"Sc\", 0, 0, 5)\n";

#[test]
fn the_scene_editor_reads_lowercase_kinds() {
    let code = project(LOWER).read("Main").unwrap();
    assert_eq!(code.status, Status::Ok);
    let kinds: Vec<(Kind, &str)> = code
        .objects
        .iter()
        .map(|o| (o.kind, o.name.as_str()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (Kind::Square, "Sq"),
            (Kind::Circle, "Ci"),
            (Kind::Text, "Tx"),
            (Kind::Picture, "Pi"),
            (Kind::Square, "Ss"),
            (Kind::Circle, "Sc"),
        ]
    );
    assert!(code.hidden.is_empty(), "{:?}", code.hidden);
}

#[test]
fn the_scene_editor_keeps_the_users_spelling_when_it_edits() {
    let p = project(LOWER);
    let op =
        Op::parse("{op: \"set\", index: 0, name: \"Sq\", props: {x: -5, rotation: 30}}").unwrap();
    let result = p.edit("Main", &op).unwrap();
    let new = &result.files["main.murka"];
    assert!(
        new.contains("create.square(\"Sq\", -5, 20, 30, 40)"),
        "{new}"
    );
    assert!(new.contains("Sq.rotation = 30"), "{new}");
    // Everything else is untouched.
    assert_eq!(
        new.replace("-5, 20", "10, 20").replace("= 30", "= 15"),
        LOWER
    );
    let op = Op::parse("{op: \"set\", index: 3, name: \"Pi\", props: {x: 9}}").unwrap();
    let new = &p.edit("Main", &op).unwrap().files["main.murka"];
    assert!(
        new.contains("create.picture(\"Pi\", 9, 6, \"pictures/cat.png\")"),
        "{new}"
    );
}

#[test]
fn the_scene_editor_hides_a_lowercase_kind_that_a_class_makes_unclear() {
    let code = project("class square\nend\ncreate.square(\"S\", 0, 0, 1, 1)\n")
        .read("Main")
        .unwrap();
    assert!(code.objects.is_empty());
    assert!(
        code.hidden
            .iter()
            .any(|h| h.reason.contains("both a kind and your class")),
        "{:?}",
        code.hidden
    );
}

#[test]
fn an_object_cannot_be_assigned_to_an_index_of_its_name() {
    for line in ["Enemy[0] = 5", "Enemy[1] += 5"] {
        let text = rendered(&format!("{ENEMIES}{line}\n"));
        assert!(
            text.contains("'Enemy[...]' is an object, not a place that can be assigned")
                && text.contains("Enemy[0].x = 5"),
            "{text}"
        );
    }
}
