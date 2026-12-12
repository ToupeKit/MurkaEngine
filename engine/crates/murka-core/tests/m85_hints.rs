//! M8.5: error hints of the engine API (`docs/murkapl.md` §22.1, `docs/engine-api.md`):
//! snapshot tests of the full rendered messages, the doc coverage of every engine native
//! and property, and `xy.smooth`.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m85_hints -- --nocapture` prints the
//! actual texts.

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn open(main: &str) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

/// The first error that stops the game (compile or runtime), rendered.
fn rendered(main: &str) -> String {
    let (mut game, _) = open(main);
    let mut result = game.start();
    for _ in 0..3 {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => text,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("expected an error for {main:?}"),
    }
}

fn check(cases: &[(&str, &str)]) {
    let bless = std::env::var_os("MURKA_BLESS").is_some();
    let mut failed = Vec::new();
    for (src, expected) in cases {
        let got = rendered(src);
        if bless {
            println!("---- {src:?}\n{got}");
        } else if got != *expected {
            failed.push(format!(
                "source {src:?}\nexpected:\n{expected}\ngot:\n{got}"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn every_engine_native_and_property_is_documented() {
    let (mut game, _) = open("");
    let vm = game.vm();
    assert_eq!(vm.undocumented(), Vec::<String>::new());
    for doc in vm.docs().all() {
        assert!(!doc.summary.is_empty(), "{}", doc.name);
        if doc.kind != murka_lang::DocKind::Param {
            assert!(
                !doc.usage.is_empty() && !doc.example.is_empty(),
                "{}",
                doc.name
            );
        }
    }
}

#[test]
fn xy_changes_smoothly() {
    let (mut game, out) = open(
        "create.Square(\"A\", 0, 0, 10, 10)\nA.xy.smooth = 100, 200, 1\nwait(0.5)\n\
         A.x.smooth = 0, 0.5\nwait(1)\nprint(A.x, A.y)\n\
         A.xy.smooth = 10, 20, 0\nprint(A.xy)\n",
    );
    game.start().unwrap();
    for _ in 0..120 {
        game.frame(DT).unwrap();
    }
    // `x.smooth` replaced only the x part of the running `xy` change.
    assert_eq!(out.contents(), "0.0 200.0\n[10.0, 20.0]\n");
}

#[test]
fn pair_smooth_targets_are_range_checked() {
    let text = rendered("create.Square(\"A\", 0, 0, 10, 10)\nA.size.smooth = 100, -5, 1\n");
    assert!(
        text.contains("error: -5 is out of range for 'size'"),
        "{text}"
    );
}

#[test]
fn engine_calls() {
    check(&[
        (
            "create.Text(\"Score\", 0, 300, 1, 255, 255, 255, \"Score: 0\")",
            "\
main.murka:1:1: error: create.Text() takes 6 arguments but 8 were given
    1 | create.Text(\"Score\", 0, 300, 1, 255, 255, 255, \"Score: 0\")
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Text(name, x, y, scale, color, text)
  example: create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")
  note: a color is one value: RGB(255, 255, 255), RGBA(255, 0, 0, 50) or \"#ffffff\"
",
        ),
        (
            "create.Text(\"Score\", 0, 300, 1, 255, \"Score: 0\")",
            "\
main.murka:1:1: runtime error: argument 5 (color) of create.Text() must be a color, got int
    1 | create.Text(\"Score\", 0, 300, 1, 255, \"Score: 0\")
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Text(name, x, y, scale, color, text)
  example: create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")
  note: a color is one value: RGB(255, 255, 255), RGBA(255, 0, 0, 50) or \"#ffffff\"
  at main.murka:1 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, \"big\", 10)",
            "\
main.murka:1:1: runtime error: argument 4 (width) of create.Square() must be a number, got string
    1 | create.Square(\"A\", 0, 0, \"big\", 10)
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Square(name, x, y, width, height)
  example: create.Square(\"Wall\", 0, -300, 600, 40)
  at main.murka:1 in <module>
",
        ),
        (
            "create.Square(5, 0, 0, 10, 10)",
            "\
main.murka:1:1: runtime error: argument 1 (name) of create.Square() must be a text in quotes, got int
    1 | create.Square(5, 0, 0, 10, 10)
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Square(name, x, y, width, height)
  example: create.Square(\"Wall\", 0, -300, 600, 40)
  note: a name is a text in quotes: \"Player\"
  at main.murka:1 in <module>
",
        ),
        (
            "func draw()\n    draw.rect(0, 0, 10, 10, 255, 0, 0)\nend",
            "\
main.murka:2:5: error: draw.rect() takes 4 to 5 arguments but 7 were given
    2 |     draw.rect(0, 0, 10, 10, 255, 0, 0)
      |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: draw.rect(x, y, width, height, color = white)
  example:
    func draw()
        draw.rect(-100, 300, 200, 20, RGB(0, 255, 0))
    end
  note: a color is one value: RGB(255, 255, 255), RGBA(255, 0, 0, 50) or \"#ffffff\"
",
        ),
        (
            "x = rgb(1, 2, 3)",
            "\
main.murka:1:5: error: undefined name 'rgb' (did you mean 'RGB'?)
    1 | x = rgb(1, 2, 3)
      |     ^^^
  usage: RGB(red, green, blue)
  example: Player.color = RGB(255, 200, 0)
",
        ),
        (
            "scene.switch",
            "\
main.murka:1:1: error: scene.switch() takes 1 argument but 0 were given
    1 | scene.switch
      | ^^^^^^^^^^^^
  usage: scene.switch(name)
  example: scene.switch(\"Level2\")
",
        ),
        (
            "create(\"A\")",
            "\
main.murka:1:1: error: 'create' is a module, not a function
    1 | create(\"A\")
      | ^^^^^^
  usage:
    create.Square(name, x, y, width, height)     # a rectangle object
    create.Circle(name, x, y, radius)            # a circle object
    create.Text(name, x, y, scale, color, text)  # a text object
  example: create.Square(\"Wall\", 0, -300, 600, 40)
",
        ),
    ]);
}

#[test]
fn engine_members() {
    check(&[
        (
            "camera.zom = 2",
            "\
main.murka:1:8: error: module 'camera' has no member 'zom' (did you mean 'zoom'?)
    1 | camera.zom = 2
      |        ^^^
  usage: camera.zoom = factor
  example: camera.zoom = 1.5
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.opacity = 50",
            "\
main.murka:2:1: runtime error: GameObject has no property 'opacity' (did you mean 'alpha'?)
    2 | A.opacity = 50
      | ^^^^^^^^^
  usage: obj.alpha = percent
  example: Button.alpha = 50
  at main.murka:2 in <module>
",
        ),
        (
            "class Player\n    func jump()\n    end\nend\ncreate.class.Player(\"P\", 0, 0)\nP.jmup()",
            "\
main.murka:6:1: runtime error: Player has no method 'jmup' (did you mean 'jump'?)
    6 | P.jmup()
      | ^^^^^^^^
  usage: obj.jump(speed)
  example: Player.jump(500)
  at main.murka:6 in <module>
",
        ),
        (
            "create.Squar(\"A\", 0, 0, 1, 1)",
            "\
main.murka:1:1: runtime error: module 'create' has no member 'Squar' (did you mean 'Square'?)
    1 | create.Squar(\"A\", 0, 0, 1, 1)
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Square(name, x, y, width, height)
  example: create.Square(\"Wall\", 0, -300, 600, 40)
  at main.murka:1 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.alpha = \"x\"",
            "\
main.murka:2:1: runtime error: 'alpha' needs a number, found string
    2 | A.alpha = \"x\"
      | ^^^^^^^
  usage: obj.alpha = percent
  example: Button.alpha = 50
  at main.murka:2 in <module>
",
        ),
    ]);
}

#[test]
fn smooth_changes_and_handlers() {
    check(&[
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.xy.smooth = 100, 1",
            "\
main.murka:2:1: runtime error: xy.smooth needs 2 new values and the time in seconds
    2 | A.xy.smooth = 100, 1
      | ^^^^^^^^^^^^^^^^^^^^
  usage: object.xy.smooth = x, y, seconds
  example: Player.xy.smooth = 100, 200, 1
  at main.murka:2 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.alpha.smooth = 0",
            "\
main.murka:2:1: error: a smooth change needs the new value and the time in seconds: object.property.smooth = value, seconds
    2 | A.alpha.smooth = 0
      | ^^^^^^^^^^^^^^^^^^
  usage: object.property.smooth = new value, seconds
  example: Button.alpha.smooth = 0, 0.5        # fade out in half a second
  note: for two values the time comes last: Player.xy.smooth = 100, 200, 1
",
        ),
        (
            "func press(\"A\")\nend",
            "\
main.murka:1:6: error: unknown event 'press' (did you mean 'pressed'?)
    1 | func press(\"A\")
      |      ^^^^^
  usage: func pressed(\"Name\") ... end
  example: func pressed(\"PlayButton\") scene.switch(\"Level1\") end
  note: inside a class: func pressed() ... end (this object was tapped)
",
        ),
        (
            "func collision(\"A\", \"B\", \"C\")\nend",
            "\
main.murka:1:6: error: the event 'collision' takes 1 to 2 name(s) in quotes, found 3
    1 | func collision(\"A\", \"B\", \"C\")
      |      ^^^^^^^^^
  usage: func collision(\"A\", \"B\") ... end
  example: func collision(\"Player\", \"Coin\") destroy.object(event.other) end
  note: by class: func collision.class(\"Player\", \"Enemy\") ... end
  note: inside a class: func collision(other) ... end (this object touched other)
  note: event.object is the first one, event.other the one it touched
",
        ),
    ]);
}

#[test]
fn beginner_mistakes_in_the_engine() {
    check(&[
        (
            "func update(dt, x)\nend",
            "\
main.murka:1:6: error: update takes one parameter: func update(dt)
    1 | func update(dt, x)
      |      ^^^^^^^^^
  note: the engine calls update(dt) itself
",
        ),
        (
            "func draw(dt)\nend",
            "\
main.murka:1:6: error: draw takes no parameters: func draw()
    1 | func draw(dt)
      |      ^^^^^^^
  note: the engine calls draw() itself
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.destroy()",
            "\
main.murka:2:1: runtime error: GameObject has no method 'destroy' (objects are removed with destroy.object(obj) or destroy.object(\"Name\"))
    2 | A.destroy()
      | ^^^^^^^^^^^
  usage: destroy.object(obj)
  example: destroy.object(\"Coin\")
  at main.murka:2 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.name.smooth = \"b\", 1",
            "\
main.murka:2:1: runtime error: 'name' cannot change smoothly
    2 | A.name.smooth = \"b\", 1
      | ^^^^^^^^^^^^^^^^^^^^^^
  note: these can change smoothly: x, y, xy, rotation, scale, size, alpha, color, texture.scale, texture.rounding, rounding, gravity
  at main.murka:2 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.color = \"red\"",
            "\
main.murka:2:1: runtime error: 'red' is not a color (use \"#rgb\", \"#rrggbb\" or \"#rrggbbaa\")
    2 | A.color = \"red\"
      | ^^^^^^^
  usage: obj.color = r, g, b
  example: Player.color = 255, 0, 0
  note: a color is 3 or 4 numbers, \"#rrggbb\", RGB(r, g, b) or RGBA(r, g, b, alpha); colors have no names
  at main.murka:2 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nA.xy = 1, 2, 3",
            "\
main.murka:2:1: runtime error: 'xy' needs two numbers, got 3 values
    2 | A.xy = 1, 2, 3
      | ^^^^
  usage: obj.xy = x, y
  example: Player.xy = 0, 200
  at main.murka:2 in <module>
",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\nvar a = 500\nA.alpha = a",
            "\
main.murka:3:1: runtime error: alpha must be 0 to 100, got 500
    3 | A.alpha = a
      | ^^^^^^^
  usage: obj.alpha = percent
  example: Button.alpha = 50
  note: an exported game does not stop here: it uses the nearest allowed value
  at main.murka:3 in <module>
",
        ),
        (
            "find.object(\"Nope\").x = 5",
            "\
main.murka:1:1: runtime error: find.object found no object named 'Nope', so it gave nil (names are case-sensitive; check it with: if obj != nil then)
    1 | find.object(\"Nope\").x = 5
      | ^^^^^^^^^^^^^^^^^^^^^
  at main.murka:1 in <module>
",
        ),
        (
            "print(touch[0].x)",
            "\
main.murka:1:7: runtime error: touch[0] is nil: no finger is down; check touch.count first
    1 | print(touch[0].x)
      |       ^^^^^^^^^^
  at main.murka:1 in <module>
",
        ),
        (
            "create.class(\"P\", 0, 0)",
            "\
main.murka:1:1: runtime error: create.class is not a function: the class name goes after the dot, create.class.ClassName(name, x, y)
    1 | create.class(\"P\", 0, 0)
      | ^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.class.ClassName(name, x, y)
  example: create.class.P(\"P\", 0, 0)
  at main.murka:1 in <module>
",
        ),
        (
            "camera.zoom = \"a\"",
            "\
main.murka:1:1: runtime error: camera.zoom needs a number, found string
    1 | camera.zoom = \"a\"
      | ^^^^^^^^^^^
  usage: camera.zoom = factor
  example: camera.zoom = 1.5
  at main.murka:1 in <module>
",
        ),
    ]);
}
