//! M14.1 tester, game level: physics with outlines, flips, events, the cat game's landing,
//! and attempts to break the class-body part lines and the `collision` name.

use std::path::{Path, PathBuf};

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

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

const CUP: &str = include_str!("../../../tests/projects/collision/collisions/cup.mcol");

fn vfs(main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("pictures/half.png", png(40, 40, |_, y| y >= 20))
        .unwrap()
        .with_file("pictures/left.png", png(40, 40, |x, _| x < 20))
        .unwrap()
        .with_file("pictures/full.png", png(20, 20, |_, _| true))
        .unwrap()
        .with_file("pictures/empty.png", png(8, 8, |_, _| false))
        .unwrap()
        // a U: walls 8, floor 8, 64x48
        .with_file(
            "pictures/u.png",
            png(64, 48, |x, y| !(8..56).contains(&x) || y >= 40),
        )
        .unwrap()
        .with_file("collisions/cup.mcol", CUP)
        .unwrap()
        .with_file(
            "collisions/left.mcol",
            "mcol 1\nsize = [100, 100]\nshapes = [{rect: [-25, 0, 50, 100]}]\n",
        )
        .unwrap()
        .with_file(
            "collisions/feet.mcol",
            "mcol 1\nsize = [100, 20]\nshapes = [{circle: [-40, 0, 10]}, {circle: [40, 0, 10]}]\n",
        )
        .unwrap()
        .with_file(
            "collisions/box.mcol",
            "mcol 1\nsize = [100, 100]\nshapes = [{rect: [0, 0, 100, 100]}]\n",
        )
        .unwrap()
}

fn open(main: &str) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(vfs(main)), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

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

fn try_run(main: &str, frames: usize) -> Result<String, String> {
    let (mut game, out) = open(main);
    let mut r = game.start();
    for _ in 0..frames {
        if r.is_err() {
            break;
        }
        r = game.frame(DT).map(|_| ());
    }
    game.vm().flush_output();
    match r {
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => Err(t),
        Err(e) => Err(format!("{e}")),
        Ok(()) => Ok(out.contents()),
    }
}

fn pos(game: &Game, name: &str) -> (f64, f64) {
    let w = game.world();
    let id = w.tree.find_by_name(name).expect(name);
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    (o.x, o.y)
}

fn drop_ball(make: &str, x: f64, frames: usize) -> (f64, f64) {
    let src = format!(
        "create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
         {make}\n\
         var b = create.Circle(\"Ball\", {x}, 120, 5)\n\
         b.type = dynamic\n"
    );
    let (game, _) = run(&src, frames);
    pos(&game, "Ball")
}

fn on_top(p: (f64, f64)) -> bool {
    (p.1 - 55.0).abs() < 2.0
}
fn on_floor(p: (f64, f64)) -> bool {
    (p.1 + 185.0).abs() < 2.0
}

// ---------- physics ----------

#[test]
fn concave_u_holds_many_balls() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var u = create.Picture(\"U\", 0, 0, \"pictures/u.png\", 64, 48)\n\
u.type = static\n\
for i in range(6) do\n\
    var b = create.Circle(f\"B{i}\", -10 + i * 4, 60 + i * 12, 4)\n\
    b.type = dynamic\n\
end\n";
    let (game, _) = run(src, 300);
    for i in 0..6 {
        let (x, y) = pos(&game, &format!("B{i}"));
        assert!(x.abs() < 28.0, "ball {i} left the cup: {x}");
        // floor inner top at y = -24 + 8 = -16, ball radius 4
        assert!(y > -16.0 && y < 0.0, "ball {i} y {y}");
    }
}

#[test]
fn fast_ball_does_not_tunnel_through_thin_wall_outline() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var u = create.Picture(\"U\", 0, 0, \"pictures/u.png\", 64, 48)\n\
u.type = static\n\
var b = create.Circle(\"B\", 0, 2000, 4)\n\
b.type = dynamic\n\
b.gravity = 3000\n";
    let (game, _) = run(src, 240);
    let (_, y) = pos(&game, "B");
    assert!(y > -20.0, "fell through the U floor to {y}");
}

#[test]
fn dynamic_concave_body_comes_to_rest() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var u = create.Picture(\"U\", 0, 0, \"pictures/u.png\", 64, 48)\n\
u.type = dynamic\n";
    let (mut game, _) = run(src, 300);
    let a = pos(&game, "U");
    for _ in 0..120 {
        game.frame(DT).unwrap();
    }
    let b = pos(&game, "U");
    assert!(
        (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5,
        "{a:?} {b:?}"
    );
    // rests on the floor: bottom at -190, center 24 above
    assert!((b.1 + 166.0).abs() < 3.0, "{b:?}");
}

#[test]
fn flip_at_runtime_rebuilds_the_body() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/left.png\", 100, 100)\n\
T.type = static\n\
var frames = 0\n\
func update(dt)\n\
    frames += 1\n\
    if frames == 30 then T.flipX = true end\n\
    if frames == 40 then\n\
        var b = create.Circle(\"Ball\", 25, 120, 5)\n\
        b.type = dynamic\n\
    end\n\
end\n";
    let (game, _) = run(src, 200);
    assert!(on_top(pos(&game, "Ball")), "{:?}", pos(&game, "Ball"));
}

#[test]
fn collision_flip_at_runtime_rebuilds() {
    let src = "\
var T = create.Picture(\"T\", 0, 0, \"pictures/left.png\", 100, 100)\n\
T.collision = load.collision(\"collisions/left.mcol\")\n\
T.type = static\n\
var frames = 0\n\
func update(dt)\n\
    frames += 1\n\
    if frames == 30 then T.collision.flipX = true end\n\
    if frames == 40 then\n\
        var b = create.Circle(\"Ball\", 25, 120, 5)\n\
        b.type = dynamic\n\
    end\n\
end\n\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n";
    let (game, _) = run(src, 200);
    assert!(on_top(pos(&game, "Ball")), "{:?}", pos(&game, "Ball"));
}

#[test]
fn resize_at_runtime_rescales_the_pieces() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
T.type = static\n\
T.size = 300, 100\n\
var b = create.Circle(\"Ball\", 120, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 200);
    assert!(on_top(pos(&game, "Ball")), "{:?}", pos(&game, "Ball"));
}

#[test]
fn collision_file_scales_with_object_size() {
    // file is 100x100 box; object 200x50 -> top at y=25, so ball rests at 30
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Square(\"T\", 0, 0, 200, 50)\n\
T.collision = load.collision(\"collisions/box.mcol\")\n\
T.type = static\n\
var b = create.Circle(\"Ball\", 90, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 200);
    let (_, y) = pos(&game, "Ball");
    assert!((y - 30.0).abs() < 2.0, "{y}");
}

#[test]
fn rotated_object_rotates_the_pieces() {
    // left-half rect (x -50..0) rotated 90 degrees cw: left half becomes top half
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Square(\"T\", 0, 0, 100, 100)\n\
T.collision = load.collision(\"collisions/left.mcol\")\n\
T.rotation = 90\n\
T.type = static\n\
var b = create.Circle(\"Ball\", 0, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 200);
    let (_, y) = pos(&game, "Ball");
    // top half occupies y 0..50 -> ball rests at 55
    assert!((y - 55.0).abs() < 2.0, "rotated: {y}");
}

#[test]
fn flip_and_rotation_together() {
    // flipX then rotate 90 cw: mirrored left half = right half; rotated cw 90 -> bottom half
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Square(\"T\", 0, 0, 100, 100)\n\
T.collision = load.collision(\"collisions/left.mcol\")\n\
T.flipX = true\n\
T.rotation = 90\n\
T.type = static\n\
var b = create.Circle(\"Ball\", 0, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 200);
    let (_, y) = pos(&game, "Ball");
    // bottom half occupies y -50..0 -> ball rests at 5
    assert!((y - 5.0).abs() < 2.0, "flip+rot: {y}");
}

#[test]
fn negative_and_zero_size() {
    for size in ["-100, 100", "0, 100", "100, 0", "-1, -1"] {
        let src = format!(
            "var T = create.Square(\"T\", 0, 0, 100, 100)\n\
             T.collision = load.collision(\"collisions/cup.mcol\")\n\
             T.size = {size}\n\
             T.type = dynamic\n"
        );
        let r = try_run(&src, 20);
        // an error is fine, a panic is not
        let _ = r;
    }
}

#[test]
fn destroy_and_recreate_multi_piece_bodies() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var n = 0\n\
func update(dt)\n\
    n += 1\n\
    if n % 5 == 0 then\n\
        var c = create.Square(f\"C{n}\", 0, 100, 100, 60)\n\
        c.collision = load.collision(\"collisions/cup.mcol\")\n\
        c.type = dynamic\n\
    end\n\
    if n % 7 == 0 then\n\
        destroy.object(f\"C{n - 7 + (7 - (n - 7) % 5)}\")\n\
    end\n\
end\n";
    // names may not exist; accept script errors but no panics
    let _ = try_run(src, 300);
    let src = "\
var n = 0\n\
var c = create.Square(\"C\", 0, 100, 100, 60)\n\
c.collision = load.collision(\"collisions/cup.mcol\")\n\
c.type = dynamic\n\
func update(dt)\n\
    n += 1\n\
    if n % 3 == 0 then c.type = static end\n\
    if n % 3 == 1 then c.type = dynamic end\n\
    if n % 3 == 2 then c.collision = nil end\n\
    if n % 3 == 0 then c.collision = load.collision(\"collisions/cup.mcol\") end\n\
end\n";
    run(src, 200);
}

#[test]
fn one_event_per_touch_with_concave_picture_and_ball_rolling() {
    // a ball dropped into a U touches wall/floor pieces: each begin-touch event counts
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var u = create.Picture(\"U\", 0, 0, \"pictures/u.png\", 64, 48)\n\
u.type = static\n\
var b = create.Circle(\"Ball\", 0, 100, 4)\n\
b.type = dynamic\n\
b.body.bounce = 0\n\
func collision(\"Ball\", \"U\")\n\
    print(\"hit\")\n\
end\n";
    let (_, out) = run(src, 200);
    assert_eq!(
        out, "hit\n",
        "a ball landing flat on a U's floor touches several pieces once"
    );
}

#[test]
fn two_pieces_touched_at_once_is_one_event_for_class_handler() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
class Feet\n\
    size = 100, 20\n\
    collision = load.collision(\"collisions/feet.mcol\")\n\
    type = dynamic\n\
    func ready()\n\
        body.canRotate = false\n\
    end\n\
    func collision(other)\n\
        print(\"hit\", other.name)\n\
    end\n\
end\n\
create.class.Feet(\"Feet\", 0, 0)\n";
    let (_, out) = run(src, 200);
    assert_eq!(out, "hit Floor\n");
}

#[test]
fn kinematic_rules() {
    // kinematic with auto picture: no shape (ball falls through)
    let p = drop_ball(
        "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\nT.type = kinematic",
        0.0,
        120,
    );
    assert!(on_floor(p), "kinematic auto should have no shape: {p:?}");
    // kinematic with explicit collision: shape exists
    let p = drop_ball(
        "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
         T.collision = load.collision(\"collisions/box.mcol\")\nT.type = kinematic",
        0.0,
        120,
    );
    assert!(on_top(p), "kinematic with collision file: {p:?}");
    // kinematic with body.shape = "box"
    let p = drop_ball(
        "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
         T.body.shape = \"box\"\nT.type = kinematic",
        0.0,
        120,
    );
    assert!(on_top(p), "kinematic with box: {p:?}");
    // kinematic with "texture"
    let p = drop_ball(
        "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
         T.body.shape = \"texture\"\nT.type = kinematic",
        0.0,
        120,
    );
    assert!(on_top(p), "kinematic with texture: {p:?}");
    // order of lines should not matter: shape set after type
    let p = drop_ball(
        "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\n\
         T.type = kinematic\nT.body.shape = \"box\"",
        0.0,
        120,
    );
    assert!(on_top(p), "kinematic, shape set after type: {p:?}");
}

#[test]
fn kinematic_concave_carries_a_ball() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var u = create.Picture(\"U\", 0, 0, \"pictures/u.png\", 64, 48)\n\
u.body.shape = \"texture\"\n\
u.type = kinematic\n\
\
var b = create.Circle(\"B\", 0, 30, 4)\n\
b.type = dynamic\n\
func physicsUpdate(dt)\n\
    u.move(20 * dt, 0)\n\
end\n";
    let (game, _) = run(src, 180);
    let (bx, by) = pos(&game, "B");
    let (ux, _) = pos(&game, "U");
    assert!(ux > 40.0, "kinematic did not move: {ux}");
    assert!(
        (bx - ux).abs() < 30.0 && by > -16.0,
        "ball not carried: {bx},{by} vs {ux}"
    );
}

#[test]
fn auto_of_empty_picture_falls_back_without_error() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/empty.png\", 100, 100)\n\
T.type = static\n\
var b = create.Circle(\"B\", 0, 120, 5)\n\
b.type = dynamic\n";
    let (game, _) = run(src, 200);
    // docs: failed trace falls back to the rounded box
    assert!(on_top(pos(&game, "B")), "{:?}", pos(&game, "B"));
}

#[test]
fn body_shape_values() {
    for v in [
        "\"auto\"",
        "\"box\"",
        "\"texture\"",
        "\"collision\"",
        "\"circle\"",
        "\"bogus\"",
        "5",
        "nil",
        "true",
        "\"\"",
    ] {
        let src = format!(
            "var T = create.Picture(\"T\", 0, 0, \"pictures/full.png\", 100, 100)\nT.body.shape = {v}\nprint(T.body.shape)\n"
        );
        match try_run(&src, 3) {
            Ok(out) => println!("{v}: ok {out:?}"),
            Err(e) => {
                println!("{v}: error {}", e.lines().next().unwrap_or(""));
                assert!(!e.trim().is_empty());
            }
        }
    }
    // the known-bad ones must be errors with a hint of the valid values
    for v in ["\"bogus\"", "5", "true"] {
        let src = format!("var T = create.Square(\"T\", 0, 0, 10, 10)\nT.body.shape = {v}\n");
        let e = try_run(&src, 2).expect_err(&format!("body.shape = {v} accepted"));
        assert!(
            e.contains("auto") && e.contains("box"),
            "no variants listed: {e}"
        );
    }
}

// ---------- language ----------

#[test]
fn bug_probe_local_named_collision_in_class() {
    // a local variable `collision` shadowing the property inside a method
    let src = "\
class C\n\
    size = 10, 10\n\
    collision = load.collision(\"collisions/box.mcol\")\n\
    func ready()\n\
        var collision = 5\n\
        print(collision)\n\
    end\n\
end\n\
create.class.C(\"C\", 0, 0)\n";
    let r = try_run(src, 2);
    println!("{r:?}");
    match r {
        Ok(out) => assert_eq!(out, "5\n"),
        Err(e) => assert!(e.contains("collision"), "{e}"),
    }
}

#[test]
fn global_named_collision() {
    let src = "global collision = 3\nprint(collision)\n";
    let r = try_run(src, 2);
    println!("global collision: {r:?}");
    // either works or gives a clear message, never panics
    if let Ok(out) = r {
        assert_eq!(out, "3\n");
    }
}

#[test]
fn top_level_var_named_collision_and_handler() {
    let src = "\
var collision = 7\n\
func collision(\"A\", \"B\")\n\
    print(\"ab\")\n\
end\n\
print(collision)\n";
    let r = try_run(src, 2);
    println!("{r:?}");
    if let Ok(out) = r {
        assert_eq!(out, "7\n");
    }
}

#[test]
fn collision_handlers_in_all_forms() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
class Ball\n\
    size = 10, 10\n\
    type = dynamic\n\
    func collision(other)\n\
        print(\"method\", other.name)\n\
    end\n\
end\n\
class Rock\n\
    size = 10, 10\n\
    type = dynamic\n\
end\n\
create.class.Ball(\"Ball\", 0, 0)\n\
create.class.Rock(\"Rock\", 100, 0)\n\
func collision(\"Rock\", \"Floor\")\n\
    print(\"named\")\n\
end\n\
func collision.class(\"Rock\", \"Floor\")\n\
    print(\"class\")\n\
end\n";
    let r = try_run(src, 200);
    println!("{r:?}");
    let out = r.unwrap_or_else(|e| panic!("{e}"));
    assert!(out.contains("method Floor"), "{out}");
    assert!(out.contains("named"), "{out}");
}

#[test]
fn part_lines_in_class_body_order_and_inheritance() {
    // subclass inherits parent's part lines; subclass overrides collision but keeps flip line
    let src = "\
class A\n\
    size = 40, 40\n\
    texture = load.texture(\"pictures/half.png\")\n\
    texture.flipX = true\n\
    collision = load.collision(\"collisions/left.mcol\")\n\
    collision.flipX = true\n\
    func ready()\n\
        print(texture.flipX, collision.flipX)\n\
    end\n\
end\n\
class B extends A\n\
    collision = load.collision(\"collisions/box.mcol\")\n\
end\n\
create.class.A(\"A\", 0, 0)\n\
create.class.B(\"B\", 50, 0)\n";
    let r = try_run(src, 2);
    println!("{r:?}");
    match r {
        Ok(out) => {
            // B sets a new collision: is its flipX reset or kept? print for the report
            assert!(out.starts_with("true true\n"), "{out}");
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn part_lines_weird_forms_do_not_panic() {
    let lines = [
        "texture.flipX = true",
        "texture.flipX.x = true",
        "collision.flipX = true",
        "collision.size = 3",
        "body.shape = \"box\"",
        "body.shape.x = 1",
        "body.bounce = 0.5",
        "body = 5",
        "texture.scale = 2",
        "texture.scale.x = 2",
        "self.texture.flipX = true",
        "self.self.texture = 1",
        "x.y.z = 3",
        "texture.flipX += 1",
        "texture.flipX, collision.flipX = true, true",
        "var texture = 3",
        "var texture.flipX = 3",
        "global texture = 3",
        "func texture()\n    end",
        "func collision()\n    end",
        "func body()\n    end",
        "var body.shape = 3",
        "texture . flipX = true",
        "texture.\n flipX = true",
    ];
    for l in lines {
        for pre in [
            "",
            "    texture = load.texture(\"pictures/half.png\")\n    collision = load.collision(\"collisions/box.mcol\")\n",
        ] {
            let src = format!(
                "class C\n    size = 10, 10\n{pre}    {l}\nend\ncreate.class.C(\"C\", 0, 0)\n"
            );
            let r = std::panic::catch_unwind(|| try_run(&src, 3));
            let r = r.unwrap_or_else(|_| panic!("PANIC for class line {l:?}"));
            if let Err(e) = r {
                assert!(!e.trim().is_empty(), "{l}");
            }
        }
    }
}

#[test]
fn part_line_errors_have_usage() {
    let e = try_run(
        "class C\n    texture = load.texture(\"pictures/half.png\")\n    texture.flipX = 5\nend\ncreate.class.C(\"C\", 0, 0)\n",
        1,
    )
    .unwrap_err();
    assert!(e.contains("true or false"), "{e}");
    let e = try_run(
        "class C\n    body.shape = \"nope\"\nend\ncreate.class.C(\"C\", 0, 0)\n",
        1,
    )
    .unwrap_err();
    assert!(e.contains("auto") && e.contains("box"), "{e}");
}

#[test]
fn load_collision_hostile_paths() {
    for p in [
        "",
        "../x.mcol",
        "/etc/passwd",
        "collisions",
        "collisions/",
        "collisions/nope.mcol",
        "pictures/half.png",
        "COLLISIONS/CUP.MCOL",
        "collisions\\\\cup.mcol",
        "collisions/cup",
        "collisions/cup.mcol ",
        "res://collisions/cup.mcol",
    ] {
        let src = format!("var c = load.collision(\"{p}\")\nprint(c.path)\n");
        let r = std::panic::catch_unwind(|| try_run(&src, 1));
        let r = r.unwrap_or_else(|_| panic!("PANIC for {p:?}"));
        println!(
            "{p:?}: {:?}",
            r.as_ref().map(|s| s.trim().to_string()).map_err(|e| e
                .lines()
                .next()
                .unwrap_or("")
                .to_string())
        );
        if let Err(e) = r {
            assert!(e.contains(".mcol") || e.contains("collision"), "{p:?}: {e}");
        }
    }
    for arg in [
        "",
        "5",
        "nil",
        "true",
        "load.texture(\"pictures/half.png\")",
        "1, 2",
    ] {
        let src = format!("var c = load.collision({arg})\n");
        let r = std::panic::catch_unwind(|| try_run(&src, 1));
        let r = r.unwrap_or_else(|_| panic!("PANIC for arg {arg:?}"));
        assert!(r.is_err(), "load.collision({arg}) accepted");
    }
}

#[test]
fn assigning_wrong_things_to_collision() {
    for v in [
        "5",
        "\"x.mcol\"",
        "load.texture(\"pictures/half.png\")",
        "true",
        "[1]",
    ] {
        let src = format!("var T = create.Square(\"T\", 0, 0, 10, 10)\nT.collision = {v}\n");
        let r = std::panic::catch_unwind(|| try_run(&src, 2));
        let r = r.unwrap_or_else(|_| panic!("PANIC for {v}"));
        println!(
            "collision = {v}: {:?}",
            r.as_ref()
                .map(|_| ())
                .map_err(|e| e.lines().next().unwrap_or("").to_string())
        );
    }
    // on a Text and on a plain Node
    for make in [
        "create.Text(\"T\", 0, 0, \"hi\")",
        "create.Circle(\"T\", 0, 0, 5)",
    ] {
        let src = format!(
            "var T = {make}\nT.collision = load.collision(\"collisions/box.mcol\")\nT.type = static\nprint(T.collision.path)\n"
        );
        let r = std::panic::catch_unwind(|| try_run(&src, 5));
        let r = r.unwrap_or_else(|_| panic!("PANIC for {make}"));
        println!("{make}: {r:?}");
    }
}

#[test]
fn flip_properties_read_back() {
    let src = "\
var T = create.Picture(\"T\", 0, 0, \"pictures/half.png\", 40, 40)\n\
print(T.flipX, T.texture.flipX)\n\
T.texture.flipX = true\n\
print(T.flipX, T.texture.flipX)\n\
T.flipX = true\n\
print(T.flipX, T.texture.flipX)\n\
T.texture = load.texture(\"pictures/left.png\")\n\
print(T.flipX, T.texture.flipX)\n";
    let out = try_run(src, 1).unwrap();
    println!("{out}");
}

// ---------- catgame ----------

fn read_dir(dir: &Path, base: &Path, mut vfs: MemoryVfs) -> MemoryVfs {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            vfs = read_dir(&p, base, vfs);
        } else {
            let rel = p
                .strip_prefix(base)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if rel == "game.murka" {
                continue;
            }
            let mut data = std::fs::read(&p).unwrap();
            if rel == "project.mproj" {
                data = String::from_utf8(data)
                    .unwrap()
                    .replace("mainScene = \"Menu\"", "mainScene = \"Game\"")
                    .into_bytes();
            }
            vfs = vfs.with_file(&rel, data).unwrap();
        }
    }
    vfs
}

fn catgame(extra: &str) -> (Game, BufferSink) {
    let base: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/catgame");
    let mut vfs = read_dir(&base, &base, MemoryVfs::new());
    // append the test script to game.murka
    let old = std::fs::read_to_string(base.join("game.murka")).unwrap();
    vfs = vfs.with_file("game.murka", format!(
            "load.audio(\"JumpSound\", \"sounds/jump.wav\")\nload.audio(\"CatchSound\", \"sounds/catch.wav\")\n\
             load.audio(\"OverSound\", \"sounds/over.wav\")\n\
             create.Animation(\"Run\", \"pictures/cat_run1.png\", \"pictures/cat_run2.png\", \"pictures/cat_run3.png\", \"pictures/cat_run4.png\")\n\
             {extra}\n{old}\n"
        )).unwrap();
    // The game drops fish and rocks at random places; a clock seed made every run different
    // (a rock knocking the cat failed the tests now and then). Seed 3 drops a rock on the
    // standing cat's shoulder at tick 173 and a fish into its walk.
    let config = GameConfig {
        random_seed: Some(CATGAME_SEED),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

const CATGAME_SEED: u64 = 3;

/// Cat.x every tick from `from` to `to` of a catgame run with `extra` (a script that prints
/// `tf Cat.x`).
fn catgame_xs(extra: &str, ticks: u32) -> Vec<(u32, f64)> {
    let (mut game, out) = catgame(extra);
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..ticks {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
    }
    game.vm().flush_output();
    out.contents()
        .lines()
        .filter_map(|l| {
            let (a, b) = l.split_once(' ')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect()
}

#[test]
fn catgame_runs_are_identical() {
    // Same input, same seed: the same game, tick for tick (no HashMap order, clock or
    // thread timing leaks into the simulation).
    let extra = "\
var tf = 0\n\
func update(dt)\n\
    tf += 1\n\
    if tf == 90 then Cat.jump(650) end\n\
    if tf == 260 then Cat.dir = 1 end\n\
    print(tf, Cat.x, Cat.y, len(find.class(\"Fish\")), len(find.class(\"Rock\")))\n\
end\n";
    let run = || {
        let (mut game, out) = catgame(extra);
        game.start().unwrap_or_else(|e| panic!("{}", e.render()));
        for _ in 0..600 {
            game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
        }
        game.vm().flush_output();
        out.contents()
    };
    let first = run();
    assert!(first.lines().count() >= 600, "{first}");
    for _ in 0..3 {
        assert!(run() == first, "two runs of the same game differ");
    }
}

#[test]
fn catgame_knocked_cat_does_not_slide_on() {
    // A rock that hits the standing cat's shoulder pushes it aside; it must stop on the
    // ground, not slide on with no input (the cat had body.friction = 0).
    let extra = "\
var tf = 0\n\
func update(dt)\n\
    tf += 1\n\
    if tf == 100 then create.class.Rock(\"Rock\", 64, -120) end\n\
    if tf >= 90 then print(tf, Cat.x) end\n\
end\n\
func collision(\"Cat\", \"Rock\")\n\
    print(\"hit\", tf)\n\
end\n";
    let xs = catgame_xs(extra, 300);
    let start = xs.iter().find(|r| r.0 == 99).unwrap().1;
    let end = xs.iter().find(|r| r.0 == 300).unwrap().1;
    let moved = xs.iter().map(|r| (r.1 - start).abs()).fold(0.0, f64::max);
    assert!(moved > 0.0, "the rock did not touch the cat: {xs:?}");
    assert!(
        (end - start).abs() < 5.0,
        "the knocked cat slid from {start} to {end}"
    );
}

#[test]
fn catgame_cat_lands_without_snagging() {
    // Jump at frame ~90; record the cat's y every frame; then walk right.
    let extra = "\
var tf = 0\n\
func update(dt)\n\
    tf += 1\n\
    if tf == 90 then Cat.jump(650) end\n\
    if tf == 260 then Cat.dir = 1 end\n\
    if tf >= 60 then print(tf, Cat.x, Cat.y, Cat.isGrounded) end\n\
end\n";
    let (mut game, out) = catgame(extra);
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    for _ in 0..400 {
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
    game.vm().flush_output();
    let text = out.contents();
    let rows: Vec<(u32, f64, f64, String)> = text
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split(' ').collect();
            if p.len() == 4 {
                Some((
                    p[0].parse().ok()?,
                    p[1].parse().ok()?,
                    p[2].parse().ok()?,
                    p[3].to_string(),
                ))
            } else {
                None
            }
        })
        .collect();
    assert!(
        rows.len() > 300,
        "script did not print: {} / {}",
        rows.len(),
        &text[..text.len().min(300)]
    );
    if std::env::var_os("DUMP").is_some() {
        println!("{text}");
    }
    let ground = rows.iter().find(|r| r.0 == 80).unwrap().2;
    let peak = rows.iter().map(|r| r.2).fold(f64::MIN, f64::max);
    assert!(
        peak > ground + 50.0,
        "cat did not jump: ground {ground}, peak {peak}"
    );
    // after landing it must be back at ground level, exactly once grounded
    let end_jump = rows.iter().find(|r| r.0 == 250).unwrap();
    assert!(
        (end_jump.2 - ground).abs() < 1.0,
        "landed at {} vs ground {ground}",
        end_jump.2
    );
    // no horizontal drift while no input
    assert!(
        (end_jump.1 - rows[0].1).abs() < 1.0,
        "drifted: {} vs {}",
        end_jump.1,
        rows[0].1
    );
    // y never dips below ground (no sinking into the floor) by more than 1 px
    let lowest = rows.iter().map(|r| r.2).fold(f64::MAX, f64::min);
    // A 650 px/s landing does not sink into the floor: the dynamic body's safetyFactor keeps
    // the soft contact from dipping (see catgame_landing_depth_outline_vs_box; the old
    // ~5.5 px dip came from the cat_jump.png picture, which was fixed).
    assert!(
        lowest > ground - 1.0,
        "sank into ground: {lowest} vs {ground}"
    );
    // walking after tf==260: x increases about 7 px per tick, y stays at ground
    let walk: Vec<_> = rows.iter().filter(|r| r.0 > 265 && r.0 <= 330).collect();
    for w in walk.windows(2) {
        let dx = w[1].1 - w[0].1;
        assert!(
            (dx - 7.0).abs() < 1.5 || w[1].1 > 500.0,
            "walk stutter at tick {}: dx {dx}",
            w[1].0
        );
        assert!(
            (w[1].2 - ground).abs() < 1.5,
            "walk y {} at tick {}",
            w[1].2,
            w[1].0
        );
        assert_eq!(w[1].3, "true", "not grounded at tick {}", w[1].0);
    }
}

#[test]
fn catgame_cat_stays_grounded_while_texture_flips_between_states() {
    // walk left and right alternately; cat must never report not-grounded while on the floor
    let extra = "\
var tf = 0\n\
var ungrounded = 0\n\
func update(dt)\n\
    tf += 1\n\
    if tf % 50 == 0 then Cat.dir = 1 end\n\
    if tf % 50 == 25 then Cat.dir = -1 end\n\
    if tf > 80 and not Cat.isGrounded then ungrounded += 1 end\n\
    if tf == 600 then print(\"ungrounded\", ungrounded) end\n\
end\n";
    let (mut game, out) = catgame(extra);
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..620 {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
    }
    game.vm().flush_output();
    let text = out.contents();
    let n: u32 = text
        .lines()
        .find_map(|l| l.strip_prefix("ungrounded "))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| panic!("no output: {text}"));
    assert_eq!(
        n, 0,
        "cat flickers to not-grounded {n} ticks while walking on the floor"
    );
}

fn cat_landing(pre: &str) -> (f64, f64) {
    let extra = format!(
        "var tf = 0\n\
         func update(dt)\n\
             tf += 1\n\
             {pre}\n\
             if tf == 90 then Cat.jump(650) end\n\
             if tf >= 60 then print(tf, Cat.y) end\n\
         end\n"
    );
    let (mut game, out) = catgame(&extra);
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..260 {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
    }
    game.vm().flush_output();
    let ys: Vec<(u32, f64)> = out
        .contents()
        .lines()
        .filter_map(|l| {
            let (a, b) = l.split_once(' ')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect();
    if std::env::var_os("MURKA_DUMP").is_some() {
        for r in &ys {
            println!("{} {}", r.0, r.1);
        }
    }
    let ground = ys.iter().find(|r| r.0 == 80).unwrap().1;
    let lowest = ys.iter().map(|r| r.1).fold(f64::MAX, f64::min);
    (ground, lowest)
}

#[test]
fn catgame_landing_depth_outline_vs_box() {
    let (g_auto, low_auto) = cat_landing("");
    let (g_box, low_box) = cat_landing("if tf == 1 then Cat.body.shape = \"box\" end");
    println!(
        "auto: ground {g_auto} lowest {low_auto} sink {}",
        g_auto - low_auto
    );
    println!(
        "box : ground {g_box} lowest {low_box} sink {}",
        g_box - low_box
    );
    // M15.1 (97a): dynamic bodies have a small Box2D safetyFactor, so the box body no longer
    // sinks at all (it sank 7 px before).
    assert!(
        (g_box - low_box) <= 1.0,
        "box landing sinks {:.2} px",
        g_box - low_box
    );
    // The outline body does not sink either now: the old 5.5 px dip was caused by the
    // cat_jump.png picture (fixed), not by the outline body.
    assert!(
        (g_auto - low_auto) <= 1.0,
        "bug: outline landing sinks {:.2} px",
        g_auto - low_auto
    );
}

#[test]
fn reassigning_the_same_texture_every_frame_is_cheap_and_stable() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/half.png\", 100, 100)\n\
T.type = dynamic\n\
var a = load.texture(\"pictures/half.png\")\n\
var b = load.texture(\"pictures/left.png\")\n\
var n = 0\n\
func update(dt)\n\
    n += 1\n\
    T.texture = a\n\
end\n";
    let (mut game, _) = run(src, 240);
    let before = pos(&game, "T");
    let traces = game.world().collisions.trace_count();
    for _ in 0..120 {
        game.frame(DT).unwrap();
    }
    let after = pos(&game, "T");
    assert!(
        (before.1 - after.1).abs() < 0.2 && (before.0 - after.0).abs() < 0.2,
        "{before:?} {after:?}"
    );
    assert_eq!(game.world().collisions.trace_count(), traces, "retraced");
    assert!(traces <= 2, "traces {traces}");
}

#[test]
fn alternating_two_textures_traces_each_once() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var T = create.Picture(\"T\", 0, 0, \"pictures/half.png\", 100, 100)\n\
T.type = static\n\
var a = load.texture(\"pictures/half.png\")\n\
var b = load.texture(\"pictures/left.png\")\n\
var n = 0\n\
func update(dt)\n\
    n += 1\n\
    if n % 2 == 0 then T.texture = a else T.texture = b end\n\
end\n";
    let (game, _) = run(src, 120);
    assert!(
        game.world().collisions.trace_count() <= 3,
        "{}",
        game.world().collisions.trace_count()
    );
}

#[test]
fn uppercase_extension_is_accepted_or_clearly_refused() {
    // The editor's "New collision" dialog can produce `NAME.MCOL` (typed in capitals).
    let vfs = vfs("var c = load.collision(\"collisions/CUP.MCOL\")\nprint(c.path)\n")
        .with_file("collisions/CUP.MCOL", CUP)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    let r = game.start();
    game.vm().flush_output();
    match r {
        Ok(()) => assert_eq!(out.contents(), "collisions/CUP.MCOL\n"),
        Err(e) => panic!(
            "bug: a file the editor can create is refused by the engine: {}",
            e.render()
        ),
    }
}

#[test]
fn picture_flip_and_collision_flip_do_not_leak_between_objects_of_one_class() {
    let src = "\
class K\n\
    size = 40, 40\n\
    collision = load.collision(\"collisions/left.mcol\")\n\
    func flip()\n\
        collision.flipX = true\n\
    end\n\
end\n\
var a = create.class.K(\"A\", 0, 0)\n\
var b = create.class.K(\"B\", 100, 0)\n\
a.flip()\n\
print(a.collision.flipX, b.collision.flipX)\n\
var t = create.Square(\"S\", 0, 100, 10, 10)\n\
t.collision = a.collision\n\
t.collision.flipX = false\n\
print(a.collision.flipX, t.collision.flipX)\n";
    let out = try_run(src, 2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        out, "true false\ntrue false\n",
        "flip switch shared between objects"
    );
}

/// A catgame run with `script` in `update` (`tf` counts frames; it may make one fish named
/// "Fish" near the cat). Falling rocks and the game's own fish are removed at once. Returns
/// the cat's (x, y) after every frame and the frame in which the script's fish was caught
/// (it vanished above the ground).
fn catgame_catch(script: &str, ticks: u32) -> (Vec<(f64, f64)>, Option<usize>) {
    let extra = format!(
        "var tf = 0\n\
         func update(dt)\n\
             tf += 1\n\
             for r in find.class(\"Rock\") do destroy.object(r) end\n\
             for f in find.class(\"Fish\") do if f.y > 250 then destroy.object(f) end end\n\
             {script}\n\
         end\n"
    );
    let (mut game, _) = catgame(&extra);
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    let mut cat = Vec::new();
    let mut fish: Option<(murka_core::NodeId, f64)> = None;
    let mut gone = false;
    let mut caught = None;
    for frame in 1..=ticks as usize {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
        cat.push(pos(&game, "Cat"));
        let tree = &game.world().tree;
        let y_of = |id| tree.get(id).and_then(|n| n.kind.object()).map(|o| o.y);
        match fish {
            None => {
                fish = tree
                    .find_all_by_name("Fish")
                    .iter()
                    .find_map(|&id| y_of(id).filter(|&y| y < 200.0).map(|y| (id, y)));
            }
            Some((id, y)) if !gone => match y_of(id).filter(|_| tree.is_alive(id)) {
                Some(now) => fish = Some((id, now)),
                None => {
                    gone = true;
                    if y > -250.0 {
                        caught = Some(frame);
                    }
                }
            },
            Some(_) => {}
        }
    }
    (cat, caught)
}

#[test]
fn catgame_caught_fish_does_not_push_cat() {
    // Walk, jump, let go of the button and catch a fish in the air (the user's report:
    // "the cat keeps moving although you no longer walk"). A solid fish knocked the cat
    // sideways in the step it was caught: up to 100 px/s, which it kept until a wall while
    // the cat had body.friction = 0, and still about 70 px of drift with friction (the push
    // lasts the whole jump). A caught fish must not move the cat at all.
    let ground_peak = {
        let (cat, _) = catgame_catch("if tf == 105 then Cat.jump(650) end", 200);
        cat.iter().map(|p| p.1).fold(f64::MIN, f64::max)
    };
    for dir in [1.0, -1.0] {
        for (dx, dy) in [(-40.0, 100.0), (0.0, 120.0), (20.0, 120.0), (-40.0, 140.0)] {
            let script = format!(
                "if tf == 100 then Cat.dir = {dir} end\n\
                 if tf == 105 then Cat.jump(650) end\n\
                 if tf == 105 then create.class.Fish(\"Fish\", Cat.x + {}, Cat.y + {dy}) end\n\
                 if tf == 107 then Cat.dir = 0 end\n",
                dx * dir
            );
            let (cat, caught) = catgame_catch(&script, 330);
            let at = caught.unwrap_or_else(|| panic!("dir {dir} fish ({dx}, {dy}) not caught"));
            assert!(at > 107, "caught at {at}, before the button was let go");
            assert!(
                cat[at - 1].1 > -230.0,
                "caught at {at} on the ground: {:?}",
                cat[at - 1]
            );
            let stop = cat[107].0; // after frame 108: the last move is done
            let drift = cat
                .iter()
                .skip(107)
                .map(|p| (p.0 - stop).abs())
                .fold(0.0, f64::max);
            assert!(
                drift < 0.5,
                "dir {dir} fish ({dx}, {dy}) caught at frame {at}: the cat drifted {drift:.1} px \
                 after the button was let go"
            );
        }
    }
    // Caught while still walking: the jump is not cut short, and the cat stops when the
    // button is let go after it.
    let (cat, caught) = catgame_catch(
        "if tf == 100 then Cat.dir = 1 end\n\
         if tf == 105 then Cat.jump(650) end\n\
         if tf == 105 then create.class.Fish(\"Fish\", Cat.x + 150, Cat.y + 170) end\n\
         if tf == 135 then Cat.dir = 0 end\n",
        330,
    );
    let at = caught.expect("the walking cat did not catch the fish");
    assert!(
        at < 135 && cat[at - 1].1 > -200.0,
        "caught at {at}: {:?}",
        cat[at - 1]
    );
    let peak = cat.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    assert!(
        (peak - ground_peak).abs() < 1.0,
        "the fish cut the jump short: peak {peak:.1}, without a fish {ground_peak:.1}"
    );
    let stop = cat[135].0;
    let drift = cat
        .iter()
        .skip(135)
        .map(|p| (p.0 - stop).abs())
        .fold(0.0, f64::max);
    assert!(
        drift < 0.5,
        "the cat drifted {drift:.1} px after the button was let go"
    );
    // Caught standing: a fish falling onto the cat's back does not shove it. The fish is a
    // sensor on the cat's traced outline (it was a box check in the script): the sitting cat's
    // left side is its low tail, so a fish 50 px to the left falls past it; -45 still lands
    // on its back.
    for dx in [-45.0, -25.0, 25.0, 50.0] {
        let (cat, caught) = catgame_catch(
            &format!(
                "if tf == 100 then create.class.Fish(\"Fish\", Cat.x + {dx}, Cat.y + 200) end\n"
            ),
            330,
        );
        assert!(
            caught.is_some(),
            "the standing cat did not catch the fish at {dx}"
        );
        let drift = cat
            .iter()
            .skip(99)
            .map(|p| (p.0 - cat[99].0).abs())
            .fold(0.0, f64::max);
        assert!(
            drift < 0.5,
            "a fish at {dx} shoved the standing cat {drift:.1} px"
        );
    }
}
