//! M16 parts 4, 1 and 2 (`docs/m16.md` §4, §1, §2) in a running game: event handlers
//! without `func`, calls without parentheses (`wait 500 ms` on the game clock) and the shape
//! words of `body.shape` without quotes.

use murka_core::vfs::MemoryVfs;
use murka_core::{Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
}

fn open_files(main: &str, extra: &[(&str, &str)]) -> Result<Run, GameError> {
    let mut vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    for (path, text) in extra {
        vfs = vfs.with_file(path, *text).unwrap();
    }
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
    match open_files(main, &[]) {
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
}

/// The first error of a game (compile or run time), rendered.
fn rendered(main: &str) -> String {
    let mut r = match open_files(main, &[]) {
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

/// The compile warnings of a game that starts.
fn warnings(main: &str) -> Vec<String> {
    let mut r = run(main);
    r.frames(1);
    r.game.take_log()
}

// ---- part 4: events without `func` ----------------------------------------------------

const BUTTONS: &str =
    "create.Square(\"Jump\", 0, 0, 50, 50)\ncreate.Square(\"Skin1\", 100, 0, 50, 50)\n";

#[test]
fn pressed_hold_released_without_func() {
    let src = format!(
        "{BUTTONS}\
pressed(\"Jump\")
    print(\"pressed\", event.object.name)
end
hold(\"Jump\")
    print(\"hold\")
end
released(\"Skin1\") print(\"released\") end
"
    );
    let mut r = run(&src);
    r.frames(1);
    r.game.press("Jump");
    let out = r.frames(1);
    assert!(out.starts_with("pressed Jump\n"), "{out:?}");
    assert!(out.contains("hold\n"), "{out:?}");
    r.game.release("Jump");
    r.frames(2);
    r.game.tap("Skin1");
    assert_eq!(r.frames(1), "released\n");
}

#[test]
fn both_forms_give_the_same_handlers() {
    for src in [
        "func pressed(\"Jump\")\n    print(\"a\")\nend\n",
        "pressed(\"Jump\")\n    print(\"a\")\nend\n",
        "pressed(\"Jump\") print(\"a\") end\n",
        "pressed(\"Jump\"); print(\"a\") end\n",
    ] {
        let mut r = run(&format!("{BUTTONS}{src}"));
        r.frames(1);
        r.game.tap("Jump");
        assert_eq!(r.frames(1), "a\n", "{src:?}");
    }
}

const FLOOR_AND_BOX: &str = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"Box\", 0, 100, 40, 40)\n\
b.type = dynamic\n";

#[test]
fn collision_and_collision_class_without_func() {
    let src = format!(
        "{FLOOR_AND_BOX}\
collision(\"Box\", \"Floor\")
    print(\"hit\", event.object.name, event.other.name)
end
"
    );
    let mut r = run(&src);
    let out = r.frames(120);
    assert!(out.starts_with("hit Box Floor\n"), "{out:?}");

    let src = "\
class Crate
end
class Ground
end
var c = create.class.Crate(\"C\", 0, 100)
c.size = 40, 40
c.type = dynamic
var g = create.class.Ground(\"G\", 0, -100)
g.size = 400, 20
g.type = static
collision.class(\"Crate\", \"Ground\")
    print(\"by class\", event.object.name)
end
";
    let mut r = run(src);
    let out = r.frames(120);
    assert!(out.starts_with("by class C\n"), "{out:?}");
}

#[test]
fn back_without_func() {
    let mut r = run("back()\n    print(\"back\")\n    game.exit\nend\n");
    r.frames(1);
    r.game.key("back");
    assert_eq!(r.frames(1), "back\n");
    assert!(r.game.exit_requested());
    assert!(r.game.has_back_handler());
}

#[test]
fn class_body_events_without_func() {
    let src = "\
class Button
    pressed()
        print(\"tapped\", name)
    end
    hold(\"Jump\")
        print(\"jump held for\", name)
    end
end
create.class.Button(\"Play\", 0, 0)
create.Square(\"Jump\", 200, 0, 50, 50)
";
    let mut r = run(src);
    r.frames(1);
    r.game.tap("Play");
    assert_eq!(r.frames(1), "tapped Play\n");
    r.game.press("Jump");
    let out = r.frames(1);
    assert!(out.starts_with("jump held for Play\n"), "{out:?}");
}

#[test]
fn a_file_with_its_own_pressed_calls_it() {
    // `pressed` is the file's own function: `pressed("A")` calls it, with a warning.
    let src = "\
func pressed(name)
    print(\"own\", name)
end
pressed(\"A\")
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "own A\n");
    let log = warnings(src);
    assert!(
        log.iter().any(|l| l.contains(
            "this file has its own 'pressed', so pressed(\"A\") here calls it instead of \
             starting an event handler; rename your 'pressed'"
        )),
        "{log:?}"
    );
    // A variable of that name, too.
    let mut r = run("var hold = func(n) print(\"var\", n) end\nhold(\"B\")\n");
    assert_eq!(r.frames(1), "var B\n");
    // A class method `pressed` does not count: the top level still has handlers.
    let src = "\
class Btn
    func pressed()
        print(\"class\")
    end
end
create.class.Btn(\"B\", 0, 0)
pressed(\"B\")
    print(\"top\")
end
";
    let mut r = run(src);
    r.frames(1);
    r.game.tap("B");
    let out = r.frames(1);
    assert!(out.contains("class\n") && out.contains("top\n"), "{out:?}");
}

#[test]
fn errors_of_events_without_func() {
    // A header inside a function: misplaced, and its `end` does not end the function.
    let e = rendered("func f()\n    pressed(\"A\")\n        print(1)\n    end\nend\n");
    assert!(
        e.contains("event handlers are only allowed at the top level of a file or in a class"),
        "{e}"
    );
    assert!(!e.contains("no matching"), "{e}");
    // `pressed()` at the top level: the name is missing.
    let e = rendered("pressed()\n    print(1)\nend\n");
    assert!(e.contains("undefined name 'pressed'"), "{e}");
    assert!(
        e.contains("note: an event handler needs a name in quotes: pressed(\"Jump\") ... end"),
        "{e}"
    );
    // `pressed "Jump"`: a call of an undefined `pressed`, with the same note.
    let e = rendered("pressed \"Jump\"\n");
    assert!(e.contains("undefined name 'pressed'"), "{e}");
    assert!(e.contains("an event handler needs a name in quotes"), "{e}");
    // A parameter in a class body needs `func`.
    let e = rendered("class P\n    collision(other)\n        print(1)\n    end\nend\n");
    assert!(
        e.contains(
            "a handler without func takes names in quotes; for a parameter write \
             func collision(other) ... end"
        ),
        "{e}"
    );
    // The existing handler messages, in the form the user wrote.
    let e = rendered("pressed(\"A\", b)\nend\n");
    assert!(
        e.contains("an event handler takes names in quotes: pressed(\"Name\"), found name 'b'"),
        "{e}"
    );
    let e = rendered("collision.other(\"A\")\nend\n");
    assert!(
        e.contains("expected 'class' after 'collision.' (write collision.class(\"Name\"))"),
        "{e}"
    );
    let e = rendered("pressed(\"A\", \"B\")\n    print(1)\nend\n");
    assert!(e.contains("usage: pressed(\"Name\") ... end"), "{e}");
    assert!(!e.contains("func pressed(\"Name\")"), "{e}");
    let e = rendered("func pressed(\"A\", \"B\")\n    print(1)\nend\n");
    assert!(e.contains("usage: func pressed(\"Name\") ... end"), "{e}");
    // A missing `end` names the event.
    let e = rendered("pressed(\"A\")\n    print(1)\n");
    assert!(e.contains("this 'pressed' has no matching 'end'"), "{e}");
}

#[test]
fn event_header_lookalikes_stay_expressions() {
    // `pressed("A").x`, `hold("A") + 1`: not headers (no handler and no stray `end`).
    let e = rendered("print(1)\npressed(\"A\").x = 1\n");
    assert!(e.contains("undefined name 'pressed'"), "{e}");
    // Inside a method, a call of the class's own `hold` is a call.
    let src = "\
class P
    func hold(n)
        print(\"own hold\", n)
    end
    func ready()
        hold(\"x\")
    end
end
create.class.P(\"P\", 0, 0)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "own hold x\n");
}

// ---- part 1: calls without parentheses ------------------------------------------------

#[test]
fn calls_without_parentheses_in_a_game() {
    let src = "\
create.Square \"Кот\", 0, 0, 100, 100
Кот.x = 100
class Player
    func ready()
        move 5, 0
        print \"ready\", x
    end
end
create.class.Player \"Hero\", 0, 0
print Кот.x, Hero.x
Hero.move 10, 0
print Hero.x
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "ready 5.0\n100.0 5.0\n15.0\n");
}

#[test]
fn wait_with_units_follows_the_game_clock() {
    let src = "\
func ready()
    wait 500 ms
    print(\"half\")
    wait 1 s
    print(\"one and a half\")
    wait 2
    print(\"three and a half\")
end
";
    let mut r = run(src);
    // 0.5 s = 30 frames at 60 fps.
    assert_eq!(r.frames(29), "");
    assert_eq!(r.frames(2), "half\n");
    assert_eq!(r.frames(58), "");
    assert_eq!(r.frames(2), "one and a half\n");
    assert_eq!(r.frames(118), "");
    assert_eq!(r.frames(2), "three and a half\n");
    // Minutes: nothing after 59 s.
    let mut r = run("func ready()\n    wait 1 m\n    print(\"minute\")\nend\n");
    assert_eq!(r.frames(59 * 60), "");
    assert_eq!(r.frames(62), "minute\n");
}

#[test]
fn values_are_not_actions() {
    let e = rendered("create.Square(\"P\", 0, 0, 10, 10)\nvar s: int = 3\ns -1\n");
    assert!(
        e.contains("'s' is a value, not an action: to change it write s = -1"),
        "{e}"
    );
    assert!(e.contains("note: to subtract write s -= 1"), "{e}");
    let e = rendered("camera.zoom 2\n");
    assert!(
        e.contains("'camera.zoom' is a value, not an action: to change it write camera.zoom = 2"),
        "{e}"
    );
    // An object's property is found at run time; the message is the same
    // (`docs/m16.md` §1.4), also with Cyrillic names and a negative value.
    let e = rendered("create.Square(\"Player\", 0, 0, 10, 10)\nPlayer.x 5\n");
    assert!(
        e.contains(
            "runtime error: 'Player.x' is a value, not an action: to change it write Player.x = 5"
        ),
        "{e}"
    );
    assert!(!e.contains("cannot call"), "{e}");
    let e = rendered("create.Square \"Кот\", 0, 0, 100, 100\nКот.x 5\n");
    assert!(
        e.contains("'Кот.x' is a value, not an action: to change it write Кот.x = 5"),
        "{e}"
    );
    let e = rendered("create.Square(\"Кот\", 0, 0, 100, 100)\nКот.x -1\n");
    assert!(e.contains("to change it write Кот.x = -1"), "{e}");
    assert!(e.contains("note: to subtract write Кот.x -= 1"), "{e}");
    // A method of an object written the same way still runs.
    let mut r = run("create.Square(\"Кот\", 0, 0, 100, 100)\nКот.move 5, 0\nprint(Кот.x)\n");
    assert_eq!(r.frames(1), "5.0\n");
}

// ---- part 2: shape words without quotes -----------------------------------------------

#[test]
fn shape_words_without_quotes() {
    let src = "\
create.Square(\"Cat\", 0, 0, 50, 50)
Cat.type = dynamic
Cat.body.shape = box
print(Cat.body.shape)
Cat.body.shape = circle
print(Cat.body.shape, Cat.body.shape == circle, circle == Cat.body.shape, Cat.body.shape != box)
Cat.body.shape = \"auto\"
print(Cat.body.shape)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "box\ncircle true true true\nauto\n");
}

#[test]
fn class_body_shape_texture_is_the_outline() {
    let src = "\
class Cat
    type = dynamic
    body.shape = texture
end
create.class.Cat(\"C\", 0, 0)
print(C.body.shape)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "texture\n");
    let src = "\
class Cat
    func ready()
        body.shape = texture
        print(body.shape, body.shape == texture, self.body.shape == texture)
    end
end
create.class.Cat(\"C\", 0, 0)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "texture true true\n");
}

#[test]
fn an_object_named_box_is_not_a_shape() {
    let src = "\
create.Square(\"box\", 0, 0, 50, 50)
create.Square(\"Cat\", 100, 0, 50, 50)
Cat.body.shape = box
print(Cat.body.shape, box.x)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "box 0.0\n");
}

#[test]
fn a_variable_named_box_keeps_its_meaning() {
    let src = "\
var box = \"circle\"
create.Square(\"Cat\", 100, 0, 50, 50)
Cat.body.shape = box
print(Cat.body.shape)
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "circle\n");
    let log = warnings(src);
    assert!(
        log.iter().any(|l| l.contains(
            "here 'box' is your variable 'box', not the shape; for the shape write \"box\" in quotes"
        )),
        "{log:?}"
    );
}

#[test]
fn shape_words_elsewhere_and_typos() {
    let e = rendered("x = box\n");
    assert!(e.contains("undefined name 'box'"), "{e}");
    assert!(
        e.contains(
            "note: auto, box, circle, texture and collision without quotes work only after \
             body.shape =; elsewhere write \"box\""
        ),
        "{e}"
    );
    let e = rendered("create.Square(\"Cat\", 0, 0, 5, 5)\nCat.body.shape = rect\n");
    assert!(
        e.contains("undefined name 'rect' (did you mean 'box'?)"),
        "{e}"
    );
    let e = rendered("create.Square(\"Cat\", 0, 0, 5, 5)\nCat.body.shape = Circle\n");
    assert!(
        e.contains("undefined name 'Circle' (did you mean 'circle'?)"),
        "{e}"
    );
}

// ---- the scene editor's reader and writer (`docs/m16.md` §2.4, §4) --------------------

mod scene_editor {
    use std::rc::Rc;

    use murka_core::scenecode::{Lit, Op, Project, Status, Value};
    use murka_core::vfs::{MemoryVfs, Vfs};

    const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
        mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

    const CAT: &str = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.type = dynamic\n";

    fn project(main: &str) -> Project {
        let vfs: Rc<dyn Vfs> = Rc::new(
            MemoryVfs::new()
                .with_file("project.mproj", MANIFEST)
                .unwrap()
                .with_file("main.murka", main)
                .unwrap(),
        );
        Project::open(vfs).unwrap()
    }

    fn collision(main: &str) -> Lit {
        let code = project(main).read("Main").unwrap();
        assert_eq!(code.status, Status::Ok, "{main}");
        match code.objects[0].value("collision") {
            Some(Value::Lit(l)) => l.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn set_shape(main: &str, value: &str) -> String {
        let op = Op::parse(&format!(
            "{{op: \"set\", index: 0, name: \"Cat\", props: {{collision: {value}}}}}"
        ))
        .unwrap();
        let r = project(main).edit("Main", &op).unwrap();
        r.files
            .into_iter()
            .find(|(f, _)| f == "main.murka")
            .map(|(_, t)| t)
            .unwrap()
    }

    #[test]
    fn a_bare_shape_word_is_read_like_the_quoted_one() {
        assert_eq!(
            collision(&format!("{CAT}Cat.body.shape = box\n")),
            Lit::Str("box".into())
        );
        assert_eq!(
            collision(&format!("{CAT}Cat.body.shape = circle\n")),
            Lit::Str("circle".into())
        );
        assert_eq!(
            collision(&format!("{CAT}Cat.body.shape = auto\n")),
            Lit::Nil
        );
    }

    #[test]
    fn new_shape_lines_are_bare_unless_the_script_has_that_name() {
        assert_eq!(
            set_shape(CAT, "\"box\""),
            format!("{CAT}Cat.body.shape = box\n")
        );
        // A bare `box` would be the script's own variable: quotes.
        let src = format!("var box = 1\n{CAT}");
        assert_eq!(
            set_shape(&src, "\"box\""),
            format!("{src}Cat.body.shape = \"box\"\n")
        );
        // Rewriting a quoted line writes the bare word.
        let src = format!("{CAT}Cat.body.shape = \"box\"\n");
        assert_eq!(
            set_shape(&src, "\"circle\""),
            format!("{CAT}Cat.body.shape = circle\n")
        );
    }

    #[test]
    fn scripts_with_new_forms_are_read() {
        let src =
            format!("{CAT}pressed(\"Cat\")\n    Cat.jump 500\nend\nCat.move 5, 0\nwait 500 ms\n");
        let code = project(&src).read("Main").unwrap();
        assert_eq!(code.status, Status::Ok);
        assert_eq!(code.objects.len(), 1);
    }
}
