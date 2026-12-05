//! M14.1 in the headless engine (`docs/collision-editor.md` §11): bodies from `.mcol` files
//! and traced pictures, the shape choice table (§4.6), mirroring (§3.2), collision events of
//! bodies with several pieces (§3.3), `load.collision` and its errors (§3.4), `obj.collision`
//! as a per-object part, `.mscn` properties, `murka check` and the fixture project.

use std::path::PathBuf;

use murka_core::node::BodyShape;
use murka_core::{DirVfs, Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Placed: {file: res(\"placed.mscn\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

/// A 64×48 U (walls and floor 8 px): concave.
const BOWL: &[u8] = include_bytes!("../../../tests/projects/collision/pictures/bowl.png");
/// The lower-left triangle of 48×48 px.
const RAMP: &[u8] = include_bytes!("../../../tests/projects/collision/pictures/ramp.png");

/// The concave cup of the fixture (100×60, walls 10, floor 10).
const CUP: &str = include_str!("../../../tests/projects/collision/collisions/cup.mcol");

/// The left half of a 100×100 square.
const LEFT: &str = "mcol 1\nsize = [100, 100]\nshapes = [{rect: [-25, 0, 50, 100]}]\n";

/// Two circles at the ends of a 100×20 bar: two feet.
const FEET: &str =
    "mcol 1\nsize = [100, 20]\nshapes = [{circle: [-40, 0, 10]}, {circle: [40, 0, 10]}]\n";

fn png(width: u32, height: u32, opaque: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, width, height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let a = if opaque(x, y) { 255 } else { 0 };
                data.extend_from_slice(&[200, 100, 50, a]);
            }
        }
        w.write_image_data(&data).unwrap();
    }
    out
}

fn vfs(main: &str, placed: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("placed.mscn", placed)
        .unwrap()
        .with_file("pictures/bowl.png", BOWL)
        .unwrap()
        .with_file("pictures/ramp.png", RAMP)
        .unwrap()
        // The lower half of a 40×40 picture is opaque.
        .with_file("pictures/half.png", png(40, 40, |_, y| y >= 20))
        .unwrap()
        // The left half of a 40×40 picture is opaque.
        .with_file("pictures/left.png", png(40, 40, |x, _| x < 20))
        .unwrap()
        .with_file("pictures/empty.png", png(8, 8, |_, _| false))
        .unwrap()
        .with_file("pictures/full.png", png(20, 20, |_, _| true))
        .unwrap()
        .with_file("collisions/cup.mcol", CUP)
        .unwrap()
        .with_file("collisions/left.mcol", LEFT)
        .unwrap()
        .with_file("collisions/feet.mcol", FEET)
        .unwrap()
        .with_file(
            "collisions/broken.mcol",
            "mcol 1\nsize = [10, 10]\nshapes = [\n    {polygon: [[0, 0], [10, 10], [10, 0], [0, 10]]},\n]\n",
        )
        .unwrap()
        .with_file("collisions/newer.mcol", "mcol 2\n")
        .unwrap()
}

fn open(main: &str) -> (Game, BufferSink) {
    let mut game = Game::open(
        Box::new(vfs(main, "mscn 1\nnode Placed: Node\nend\n")),
        GameConfig::default(),
    )
    .unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

/// Runs `frames` frames and returns the game and what it printed.
fn run(main: &str, frames: usize) -> (Game, String) {
    let (mut game, out) = open(main);
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    for _ in 0..frames {
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
    game.vm().flush_output();
    (game, out.contents())
}

/// The first error that stops the game (compile or run time), rendered.
fn error_of(main: &str) -> String {
    let (mut game, _) = open(main);
    let mut r = game.start();
    for _ in 0..3 {
        if r.is_err() {
            break;
        }
        r = game.frame(DT).map(|_| ());
    }
    match r {
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => t,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("expected an error for {main:?}"),
    }
}

fn pos(game: &Game, name: &str) -> (f64, f64) {
    let w = game.world();
    let id = w.tree.find_by_name(name).expect(name);
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    (o.x, o.y)
}

/// A static 100×100 target at (0, 0) made by `make` (a line of code for `T`), and a ball of
/// radius 5 dropped at `x`: where the ball is after 2 seconds.
fn drop_ball(make: &str, x: f64) -> (f64, f64) {
    let src = format!(
        "create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
         {make}\n\
         T.type = static\n\
         var b = create.Circle(\"Ball\", {x}, 120, 5)\n\
         b.type = dynamic\n"
    );
    let (game, _) = run(&src, 120);
    pos(&game, "Ball")
}

/// The ball rests on top of a 100×100 body (y about 55).
fn on_top(p: (f64, f64)) -> bool {
    (p.1 - 55.0).abs() < 2.0
}

/// The ball rests on the outline of the lower half (y about 5).
fn on_half(p: (f64, f64)) -> bool {
    (p.1 - 5.0).abs() < 2.0
}

/// The ball fell through to the floor (y about -185).
fn on_floor(p: (f64, f64)) -> bool {
    (p.1 + 185.0).abs() < 2.0
}

const HALF: &str = "var T = create.Picture(\"T\", 0, 0, \"pictures/half.png\", 100, 100)";

#[test]
fn the_shape_choice_table() {
    // "auto" with a picture: the outline.
    assert!(on_half(drop_ball(HALF, 0.0)));
    // "box": the rectangle of the size.
    assert!(on_top(drop_ball(
        &format!("{HALF}\nT.body.shape = \"box\""),
        0.0
    )));
    // "auto" without a picture: the rectangle.
    assert!(on_top(drop_ball(
        "var T = create.Square(\"T\", 0, 0, 100, 100)",
        0.0
    )));
    // An opaque rectangular picture: the same rectangle as before.
    let full = "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)";
    assert!(on_top(drop_ball(full, 0.0)));
    // "auto" on create.Circle with a picture: the circle (radius 50).
    let circle =
        "var T = create.Circle(\"T\", 0, 0, 50)\nT.texture = load.texture(\"pictures/half.png\")";
    assert!(on_top(drop_ball(circle, 0.0)));
    // A picture that cannot be traced: the rectangle.
    let empty = "var T = create.Picture(\"T\", 0, 0, \"pictures/empty.png\", 100, 100)";
    assert!(on_top(drop_ball(empty, 0.0)));
}

#[test]
fn kinematic_bodies_need_an_explicit_shape() {
    let kinematic = |extra: &str| {
        let src = format!(
            "create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
             {HALF}\n\
             T.type = kinematic\n\
             {extra}\n\
             var b = create.Circle(\"Ball\", 0, 120, 5)\n\
             b.type = dynamic\n"
        );
        let (game, _) = run(&src, 120);
        pos(&game, "Ball")
    };
    assert!(on_floor(kinematic("")));
    assert!(on_half(kinematic("T.body.shape = \"texture\"")));
    assert!(on_top(kinematic("T.body.shape = \"box\"")));
    assert!(on_top(kinematic(
        "T.collision = load.collision(\"collisions/left.mcol\")\nT.collision = nil\nT.body.shape = \"box\""
    )));
}

#[test]
fn a_ball_rests_inside_a_concave_cup() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var cup = create.Square(\"Cup\", 0, -160, 100, 60)\n\
cup.collision = load.collision(\"collisions/cup.mcol\")\n\
cup.type = static\n\
var b = create.Circle(\"Ball\", 0, 100, 10)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 150);
    // The inner floor is at -160 - 30 + 10 = -180: the ball rests on it, inside the walls.
    let (x, y) = pos(&game, "Ball");
    assert!(x.abs() < 1.0 && (y + 170.0).abs() < 1.5, "{x} {y}");
    let id = game.world().tree.find_by_name("Cup").unwrap();
    assert!(game.world().physics.shape_count(id) >= 2);
}

#[test]
fn a_traced_concave_picture_holds_a_ball() {
    let src = "\
var bowl = create.Picture(\"Bowl\", 0, 0, \"pictures/bowl.png\", 128, 96)\n\
bowl.type = static\n\
var b = create.Circle(\"Ball\", 0, 100, 10)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 150);
    // The bowl's floor is 16 px high: -48 + 16 + 10.
    let (x, y) = pos(&game, "Ball");
    assert!(x.abs() < 1.0 && (y + 22.0).abs() < 1.5, "{x} {y}");
}

#[test]
fn mirrors_combine_by_exclusive_or() {
    // The ball at x = 25 misses the left half and hits the mirrored one.
    for (flip, texture_flip, collision_flip) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        let parts = format!("T.flipX = {flip}\nT.texture.flipX = {texture_flip}\n");
        // An outline follows the drawn picture: flipX xor texture.flipX.
        let outline = format!(
            "var T = create.Picture(\"T\", 0, 0, \"pictures/left.png\", 100, 100)\n{parts}"
        );
        let hit = drop_ball(&outline, 25.0);
        assert_eq!(
            on_top(hit),
            flip ^ texture_flip,
            "outline {flip} {texture_flip} {hit:?}"
        );
        // A file follows flipX xor collision.flipX, not texture.flipX.
        let file = format!(
            "var T = create.Picture(\"T\", 0, 0, \"pictures/left.png\", 100, 100)\n\
             T.collision = load.collision(\"collisions/left.mcol\")\n{parts}\
             T.collision.flipX = {collision_flip}\n"
        );
        let hit = drop_ball(&file, 25.0);
        assert_eq!(
            on_top(hit),
            flip ^ collision_flip,
            "file {flip} {texture_flip} {collision_flip} {hit:?}"
        );
    }
}

#[test]
fn a_body_of_several_pieces_collides_once_per_touch() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var f = create.Square(\"Feet\", 0, 0, 100, 20)\n\
f.collision = load.collision(\"collisions/feet.mcol\")\n\
f.body.canRotate = false\n\
f.type = dynamic\n\
func collision(\"Feet\", \"Floor\")\n\
    print(\"landed\", Feet.isTouching(\"Floor\"), Feet.isGrounded)\n\
end\n\
var frames = 0\n\
func update(dt)\n\
    frames += 1\n\
    if frames == 120 then Feet.jump(300) end\n\
end\n";
    let (game, out) = run(src, 300);
    // Two feet touch the floor at once: one event; the jump starts a second one.
    assert_eq!(out, "landed true true\nlanded true true\n");
    let (_, y) = pos(&game, "Feet");
    assert!((y + 180.0).abs() < 1.5, "{y}");
}

#[test]
fn tiny_objects_keep_a_body() {
    let src = "\
var c = create.Square(\"C\", 0, 0, 0.01, 0.01)\n\
c.collision = load.collision(\"collisions/cup.mcol\")\n\
c.type = static\n";
    let (game, _) = run(src, 2);
    let id = game.world().tree.find_by_name("C").unwrap();
    assert_eq!(game.world().physics.shape_count(id), 1);
}

#[test]
fn pictures_are_traced_once_and_frames_do_not_rebuild() {
    let src = "\
for i in range(5) do\n\
    create.Picture(f\"B{i}\", i * 100 - 200, 0, \"pictures/bowl.png\", 64, 48).type = static\n\
end\n\
create.Animation(\"Run\", \"pictures/half.png\", \"pictures/left.png\")\n\
var a = create.Picture(\"A\", 0, 200, \"pictures/full.png\", 40, 40)\n\
a.type = static\n\
a.animation.play(\"Run\", 30, true)\n";
    let (game, _) = run(src, 30);
    let w = game.world();
    // bowl.png and the first frame; the second frame is shown but never traced.
    assert_eq!(w.collisions.trace_count(), 2);
    let id = w.tree.find_by_name("A").unwrap();
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    assert_eq!(
        o.outline_picture().map(|p| p.as_str()),
        Some("pictures/half.png")
    );
}

#[test]
fn a_script_picture_rebuilds_the_body() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
T.type = static\n\
T.texture = load.texture(\"pictures/half.png\")\n\
var b = create.Circle(\"Ball\", 0, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 120);
    assert!(on_half(pos(&game, "Ball")));
}

#[test]
fn collision_values_and_parts() {
    let src = "\
var c = load.collision(\"collisions/left.mcol\")\n\
print(c, c.path, c == load.collision(\"collisions/left.mcol\"))\n\
var cat = create.Square(\"Cat\", 0, 0, 10, 10)\n\
var dog = create.Square(\"Dog\", 50, 0, 10, 10)\n\
print(cat.collision, cat.body.shape)\n\
cat.collision = c\n\
print(cat.collision, cat.body.shape, cat.collision == c)\n\
cat.collision.flipX = true\n\
dog.collision = cat.collision\n\
print(dog.collision.path, dog.collision.flipX, cat.collision.flipX)\n\
cat.body.shape = \"box\"\n\
print(cat.collision.path, cat.body.shape)\n\
cat.body.shape = \"collision\"\n\
cat.collision = nil\n\
print(cat.collision, cat.body.shape)\n\
dog.body.shape = \"box\"\n\
dog.collision = nil\n\
print(dog.body.shape)\n\
cat.texture = load.texture(\"pictures/half.png\")\n\
cat.texture.flipX = true\n\
print(cat.texture.flipX, cat.flipX)\n";
    let (_, out) = run(src, 1);
    assert_eq!(
        out,
        "collision(\"collisions/left.mcol\") collisions/left.mcol true\n\
         nil auto\n\
         collision(\"collisions/left.mcol\") collision true\n\
         collisions/left.mcol false true\n\
         collisions/left.mcol box\n\
         nil auto\n\
         box\n\
         true false\n"
    );
}

#[test]
fn class_bodies_and_handlers_named_collision() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
class Cup\n\
    size = 100, 60\n\
    collision = load.collision(\"collisions/cup.mcol\")\n\
    type = dynamic\n\
    func ready()\n\
        collision.flipX = true\n\
    end\n\
    func collision(other)\n\
        print(\"hit\", other.name, collision.path, collision.flipX)\n\
    end\n\
end\n\
create.class.Cup(\"Cup\", 0, 0)\n";
    let (_, out) = run(src, 120);
    assert_eq!(out, "hit Floor collisions/cup.mcol true\n");
}

#[test]
fn part_lines_in_a_class_body() {
    // `texture.flipX`, `collision.flipX`, `texture.scale` and `body.shape` as class-body
    // lines (§3.1, §3.2), with and without `self.`.
    let src = "\
class Cat\n\
    size = 40, 40\n\
    texture = load.texture(\"pictures/half.png\")\n\
    texture.flipX = true\n\
    texture.scale = 2\n\
    collision = load.collision(\"collisions/left.mcol\")\n\
    self.collision.flipX = true\n\
    body.shape = \"box\"\n\
    func ready()\n\
        print(texture.flipX, texture.scale, collision.flipX, collision.path, body.shape)\n\
    end\n\
end\n\
create.class.Cat(\"Cat\", 0, 0)\n";
    let (game, out) = run(src, 1);
    assert_eq!(out, "true 2.0 true collisions/left.mcol box\n");
    let w = game.world();
    let id = w.tree.find_by_name("Cat").unwrap();
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    assert!(o.texture_flip_x && o.collision_flip_x);
    assert_eq!(o.body_shape, Some(BodyShape::Box));

    // A part of a property the class does not have is a compile error.
    let e = error_of("class Cat\n    look.flipX = true\nend\ncreate.class.Cat(\"Cat\", 0, 0)\n");
    assert!(
        e.contains(
            "cannot set 'look.flipX' in the class body: 'look' is not a property of class Cat"
        ),
        "{e}"
    );
    // The part needs its property first, as in a method.
    let e =
        error_of("class Cat\n    collision.flipX = true\nend\ncreate.class.Cat(\"Cat\", 0, 0)\n");
    assert!(
        e.contains("this object has no collision file yet: set collision = load.collision("),
        "{e}"
    );
    let e = error_of("class Cat\n    texture.flipX = true\nend\ncreate.class.Cat(\"Cat\", 0, 0)\n");
    assert!(e.contains("this object has no texture yet"), "{e}");
    // `murka check` knows the part lines: good ones pass, a wrong value is reported.
    let report = |main: &str| {
        let r = check_project(Box::new(vfs(main, "mscn 1\nnode Placed: Node\nend\n")));
        // The fixture's broken .mcol files have errors of their own.
        let errors = r
            .diagnostics
            .iter()
            .filter(|d| d.error && d.file == "main.murka")
            .count();
        (errors, r.text)
    };
    let (errors, text) = report(src);
    assert_eq!(errors, 0, "{text}");
    // A wrong value stops the run (class-body values are checked when the object is made).
    let e = error_of(
        "class Cat\n    collision = load.collision(\"collisions/left.mcol\")\n    \
         collision.flipX = 1\nend\ncreate.class.Cat(\"Cat\", 0, 0)\n",
    );
    assert!(
        e.contains("main.murka:3") && e.contains("true or false"),
        "{e}"
    );
}

#[test]
fn load_collision_errors() {
    let cases: &[(&str, &[&str])] = &[
        (
            "load.collision(\"cup.mcol\")",
            &[
                "there is no collision file 'cup.mcol' in the project",
                "did you mean 'collisions/cup.mcol'?",
                "usage: load.collision(path)",
            ],
        ),
        (
            "load.collision(\"pictures/half.png\")",
            &[
                "load.collision reads .mcol files made in the collision editor, not 'pictures/half.png'",
                "already collides by its outline",
            ],
        ),
        (
            "load.collision(\"collisions/broken.mcol\")",
            &[
                "the collision file 'collisions/broken.mcol' has an error: line 4: shape 1 (polygon) crosses itself near (5, 5)",
                "open it in the Collision editor to fix it",
            ],
        ),
        (
            "load.collision(\"collisions/newer.mcol\")",
            &["'collisions/newer.mcol' was made by a newer MurkaEngine (mcol 2)"],
        ),
        ("load.collision(5)", &["usage: load.collision(path)"]),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).collision = \"cup.mcol\"",
            &[
                "collision needs a value from load.collision: write Cat.collision = load.collision(\"cup.mcol\")",
                "usage: obj.collision = load.collision(path)",
            ],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).collision = load.texture(\"pictures/half.png\")",
            &[
                "a picture is not a collision; an object with a picture already collides by its outline (body.shape \"auto\")",
            ],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).collision.flipX = true",
            &["Cat has no collision file, so Cat.collision is nil"],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).collision.flipX = 1",
            &["Cat has no collision file"],
        ),
        (
            "var c = create.Square(\"Cat\", 0, 0, 1, 1)\nc.collision = load.collision(\"collisions/cup.mcol\")\nc.collision.flipX = 1",
            &["usage: obj.collision.flipX = true / false"],
        ),
        (
            "load.collision(\"collisions/cup.mcol\").flipX = true",
            &["this collision is not on an object; use obj.collision.flipX"],
        ),
        ("load.collider(\"a.mcol\")", &["did you mean", "collision"]),
        ("load.hitbox(\"a.mcol\")", &["collision"]),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).collider = 1",
            &["collision"],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).body.collision = 1",
            &["obj.collision"],
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"pictures/half.png\").texture.flipY = true",
            &["flipX"],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).texture.flipX = true",
            &["object 'Cat' has no texture"],
        ),
        (
            "create.Square(\"Cat\", 0, 0, 1, 1).body.shape = \"polygon\"",
            &["\"collision\""],
        ),
    ];
    for (line, needles) in cases {
        let e = error_of(&format!("{line}\n"));
        for n in *needles {
            assert!(e.contains(n), "{line}: {n:?} not in\n{e}");
        }
    }
}

#[test]
fn rounding_with_an_outline_warns_once() {
    let src = format!("{HALF}\nT.type = static\nT.rounding = 10\n");
    let (mut game, _) = run(&src, 5);
    let log = game.take_log().concat();
    assert_eq!(
        log.matches("T's body follows its picture's outline, so rounding does not round the body")
            .count(),
        1,
        "{log}"
    );
}

#[test]
fn scene_files_set_collision_and_mirrors() {
    let placed = "mscn 1\nnode Placed: Node\n    node Cat: GameObject\n        \
        body.shape = \"box\"\n        collision = res(\"collisions/cup.mcol\")\n        \
        collision.flipX = true\n        texture.flipX = true\n        type = \"static\"\n    end\n    \
        node Dog: GameObject\n        collision = res(\"collisions/cup.mcol\")\n    end\nend\n";
    let mut game = Game::open(
        Box::new(vfs("scene.switch(\"Placed\")\n", placed)),
        GameConfig::default(),
    )
    .unwrap();
    game.set_output(Box::new(BufferSink::new()));
    game.start().unwrap();
    game.frame(DT).unwrap();
    game.frame(DT).unwrap();
    let w = game.world();
    let object = |name: &str| {
        let id = w.tree.find_by_name(name).unwrap();
        w.tree.get(id).unwrap().kind.object().unwrap().clone()
    };
    let cat = object("Cat");
    assert_eq!(
        cat.collision.as_ref().map(|p| p.as_str()),
        Some("collisions/cup.mcol")
    );
    // body.shape in the file wins wherever it stands.
    assert_eq!(cat.body_shape, Some(BodyShape::Box));
    assert!(cat.collision_flip_x && cat.texture_flip_x);
    assert_eq!(object("Dog").body_shape, Some(BodyShape::Collision));
    // A missing collision file in a scene is an error of the game.
    let broken = "mscn 1\nnode Placed: Node\n    node Cat: GameObject\n        \
        collision = res(\"collisions/nothing.mcol\")\n    end\nend\n";
    let mut game = Game::open(
        Box::new(vfs("scene.switch(\"Placed\")\n", broken)),
        GameConfig::default(),
    )
    .unwrap();
    game.set_output(Box::new(BufferSink::new()));
    let mut r = game.start().map(|_| ());
    for _ in 0..3 {
        r = r.and_then(|()| game.frame(DT).map(|_| ()));
    }
    let e = r.unwrap_err().to_string();
    assert!(e.contains("collisions/nothing.mcol"), "{e}");
}

#[test]
fn check_reports_collision_files_and_literal_paths() {
    let v = vfs(
        "load.collision(\"collisions/broken.mcol\")\nload.collision(\"nope.mcol\")\n",
        "mscn 1\nnode Placed: Node\nend\n",
    );
    let report = check_project(Box::new(v));
    let in_file = |file: &str, needle: &str| {
        report
            .diagnostics
            .iter()
            .any(|d| d.file == file && d.message.contains(needle))
    };
    assert!(
        in_file("collisions/broken.mcol", "shape 1 (polygon) crosses itself"),
        "{}",
        report.text
    );
    assert!(
        in_file("collisions/newer.mcol", "newer MurkaEngine"),
        "{}",
        report.text
    );
    assert!(
        in_file("main.murka", "has an error: line 4"),
        "{}",
        report.text
    );
    assert!(
        in_file("main.murka", "there is no collision file 'nope.mcol'"),
        "{}",
        report.text
    );
    // Good files have no diagnostics.
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|d| d.file == "collisions/cup.mcol"),
        "{}",
        report.text
    );
}

#[test]
fn the_fixture_project_runs() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/collision");
    let mut game = Game::open(Box::new(DirVfs::new(dir).unwrap()), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    for _ in 0..240 {
        game.frame(DT).unwrap();
    }
    game.vm().flush_output();
    assert_eq!(out.contents(), "cup landed\n");
    let near = |name: &str, x: f64, y: f64| {
        let (px, py) = pos(&game, name);
        assert!(
            (px - x).abs() < 1.5 && (py - y).abs() < 1.5,
            "{name} at ({px}, {py})"
        );
    };
    // The cup rests on the floor, its ball inside it.
    near("Cup", -400.0, -250.0);
    near("CupBall", -400.0, -260.0);
    // The bowl's traced outline holds its ball.
    near("BowlBall", 0.0, -258.0);
    // The ramp and its mirror make a valley.
    near("RampBall", 350.0, -275.0);
    assert_eq!(game.world().collisions.trace_count(), 2);
    assert!(game.take_log().is_empty());
}
