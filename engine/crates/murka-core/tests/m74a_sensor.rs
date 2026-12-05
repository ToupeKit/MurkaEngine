//! `body.sensor` (user decision 74a, `docs/engine-api.md` §10.2, §22.12): a sensor body
//! touches (collision handlers, `isTouching`) but never pushes or is pushed; it still falls.
//! `isGrounded` and `move` ignore sensors. Also the class-body line, run-time toggling, every
//! shape kind (outline, `.mcol`, flipX), scene files, hints and the scene editor's switch.

use std::rc::Rc;

use murka_core::scenecode::{Lit, Op, Project, Value};
use murka_core::vfs::Vfs;
use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Placed: {file: res(\"placed.mscn\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

const PLACED: &str = "mscn 1\nnode Placed: Node\n    node Zone: GameObject\n        \
    size = [100.0, 100.0]\n        shape = \"Square\"\n        type = \"static\"\n        \
    body.sensor = true\n    end\n    node Box: GameObject\n        y = 200.0\n        \
    size = [20.0, 20.0]\n        shape = \"Square\"\n        type = \"dynamic\"\n    end\nend\n";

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

fn open(main: &str) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("placed.mscn", PLACED)
        .unwrap()
        // the left half is opaque: the outline is a 20x40 rectangle on the left
        .with_file("pictures/left.png", png(40, 40, |x, _| x < 20))
        .unwrap()
        .with_file(
            "collisions/feet.mcol",
            "mcol 1\nsize = [100, 20]\nshapes = [{circle: [-40, 0, 10]}, {circle: [40, 0, 10]}]\n",
        )
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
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

/// The first error that stops the game (compile or run time), rendered.
fn error_of(main: &str) -> String {
    let (mut game, _) = open(main);
    let mut r = game.start();
    for _ in 0..5 {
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

fn count(out: &str, line: &str) -> usize {
    out.lines().filter(|l| *l == line).count()
}

const FLOOR: &str = "create.Square(\"Floor\", 0, -100, 600, 20).type = static\n";

// ---- collisions ------------------------------------------------------------------------------

#[test]
fn a_sensor_reports_collisions_in_both_orders_once() {
    // The sensor is the newer object (Fish) and the older one (Bait); handlers written in
    // either order run, once per start of touching, with event.other.
    let src = format!(
        "{FLOOR}\
         create.Square(\"Bait\", 100, -60, 40, 40)\n\
         Bait.type = dynamic\n\
         Bait.body.sensor = true\n\
         Bait.gravity = 0\n\
         var cat = create.Square(\"Cat\", 0, -70, 40, 40)\n\
         cat.type = dynamic\n\
         var f = create.Square(\"Fish\", 0, 100, 30, 20)\n\
         f.type = dynamic\n\
         f.body.sensor = true\n\
         class Walker\n    func collision(other)\n        print(\"walker\", other.name)\n    end\nend\n\
         func collision(\"Cat\", \"Fish\")\n    print(\"cat-fish\", event.other.name)\nend\n\
         func collision(\"Fish\", \"Cat\")\n    print(\"fish-cat\", event.other.name)\nend\n\
         func collision(\"Bait\", \"Cat\")\n    print(\"bait-cat\", event.other.name)\nend\n\
         func collision(\"Cat\", \"Bait\")\n    print(\"cat-bait\", event.other.name)\nend\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n    steps += 1\n    if steps > 60 and steps < 120 then Cat.move(3, 0) end\nend\n"
    );
    let (_, out) = run(&src, 200);
    assert_eq!(count(&out, "cat-fish Fish"), 1, "{out}");
    assert_eq!(count(&out, "fish-cat Cat"), 1, "{out}");
    assert_eq!(count(&out, "bait-cat Cat"), 1, "{out}");
    assert_eq!(count(&out, "cat-bait Bait"), 1, "{out}");
}

#[test]
fn class_handlers_of_a_sensor_class_and_its_visitor() {
    let src = format!(
        "{FLOOR}\
         class Fish\n    type = dynamic\n    size = 30, 20\n    body.sensor = true\n\
         \x20   func collision(other)\n        print(\"fish touched\", other.name)\n    end\nend\n\
         class Cat\n    type = dynamic\n    size = 40, 40\n\
         \x20   func collision(other)\n        print(\"cat touched\", other.name)\n    end\nend\n\
         create.class.Cat(\"Cat\", 0, -70)\n\
         create.class.Fish(\"Fish\", 0, 100)\n"
    );
    let (game, out) = run(&src, 200);
    assert_eq!(count(&out, "fish touched Cat"), 1, "{out}");
    assert_eq!(count(&out, "cat touched Fish"), 1, "{out}");
    // The fish fell through the cat and the floor, and touched the floor too.
    assert_eq!(count(&out, "fish touched Floor"), 1, "{out}");
    assert!(pos(&game, "Fish").1 < -150.0, "{:?}", pos(&game, "Fish"));
}

#[test]
fn a_sensor_never_pushes_a_dynamic_body() {
    // A heavy sensor falls onto a resting box, and one is made inside it: the box does not
    // move, its speed stays zero.
    let src = format!(
        "{FLOOR}\
         var b = create.Square(\"Box\", 0, -70, 40, 40)\n\
         b.type = dynamic\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
         \x20   steps += 1\n\
         \x20   if steps == 60 then\n\
         \x20       var s = create.Square(\"Anvil\", 0, 200, 200, 200)\n\
         \x20       s.type = dynamic\n\
         \x20       s.gravity = 300\n\
         \x20       s.body.sensor = true\n\
         \x20       var t = create.Square(\"Inside\", 10, -70, 30, 30)\n\
         \x20       t.type = dynamic\n\
         \x20       t.body.sensor = true\n\
         \x20   end\n\
         end\n\
         func collision(\"Box\", \"Anvil\")\n    print(\"hit\")\nend\n"
    );
    let (mut game, out) = open(&src);
    game.start().unwrap();
    for _ in 0..60 {
        game.frame(DT).unwrap();
    }
    let rest = pos(&game, "Box");
    let mut worst: f64 = 0.0;
    for _ in 0..120 {
        game.frame(DT).unwrap();
        let p = pos(&game, "Box");
        worst = worst.max((p.0 - rest.0).abs()).max((p.1 - rest.1).abs());
    }
    game.vm().flush_output();
    assert_eq!(count(&out.contents(), "hit"), 1, "{}", out.contents());
    assert!(worst < 1e-6, "the box moved {worst} px");
    let w = game.world();
    let id = w.tree.find_by_name("Box").unwrap();
    let v = w.physics.velocity(id).unwrap();
    assert!(v[0].abs() < 1e-6 && v[1].abs() < 1e-6, "{v:?}");
}

#[test]
fn a_dynamic_sensor_falls_with_gravity_and_a_floating_one_floats() {
    let src = format!(
        "{FLOOR}\
         var a = create.Square(\"Falls\", 0, 100, 20, 20)\n\
         a.type = dynamic\n\
         a.body.sensor = true\n\
         var b = create.Square(\"Floats\", 100, 100, 20, 20)\n\
         b.type = dynamic\n\
         b.body.sensor = true\n\
         b.gravity = 0\n\
         var c = create.Square(\"Plain\", -100, 100, 20, 20)\n\
         c.type = dynamic\n"
    );
    let (game, _) = run(&src, 30);
    // Half a second of free fall: like a plain body.
    let (sensor_y, plain_y) = (pos(&game, "Falls").1, pos(&game, "Plain").1);
    assert!(sensor_y < 0.0, "{sensor_y}");
    assert!((sensor_y - plain_y).abs() < 1e-6, "{sensor_y} vs {plain_y}");
    assert_eq!(pos(&game, "Floats").1, 100.0);
}

#[test]
fn sensors_sense_sensors_but_static_pairs_stay_silent() {
    // Two dynamic sensors overlap: one event. A static sensor on a static floor and a static
    // sensor made inside a kinematic box: none (as for contacts, one body must be dynamic).
    let src = format!(
        "{FLOOR}\
         var a = create.Square(\"A\", 0, 100, 40, 40)\n\
         a.type = dynamic\n\
         a.gravity = 0\n\
         a.body.sensor = true\n\
         var b = create.Square(\"B\", 10, 100, 40, 40)\n\
         b.type = dynamic\n\
         b.gravity = 0\n\
         b.body.sensor = true\n\
         var z = create.Square(\"Zone\", 0, -100, 40, 40)\n\
         z.type = static\n\
         z.body.sensor = true\n\
         var k = create.Square(\"Lift\", 200, 0, 40, 40)\n\
         k.type = kinematic\n\
         k.body.shape = \"box\"\n\
         var kz = create.Square(\"LiftZone\", 200, 0, 60, 60)\n\
         kz.type = static\n\
         kz.body.sensor = true\n\
         func collision(\"A\", \"B\")\n    print(\"a-b\")\nend\n\
         func collision(\"Zone\", \"Floor\")\n    print(\"zone-floor\")\nend\n\
         func collision(\"LiftZone\", \"Lift\")\n    print(\"zone-lift\")\nend\n\
         func update(dt)\n\
         \x20   if A.isTouching(\"B\") and B.isTouching(\"A\") then print(\"touching\") end\n\
         \x20   if Zone.isTouching(\"Floor\") or LiftZone.isTouching(\"Lift\") then print(\"static touch\") end\n\
         end\n"
    );
    let (_, out) = run(&src, 30);
    assert_eq!(count(&out, "a-b"), 1, "{out}");
    assert!(count(&out, "touching") > 20, "{out}");
    assert_eq!(count(&out, "zone-floor"), 0, "{out}");
    assert_eq!(count(&out, "zone-lift"), 0, "{out}");
    assert_eq!(count(&out, "static touch"), 0, "{out}");
}

#[test]
fn a_static_sensor_zone_reports_a_dynamic_visitor_and_is_touching_both_ways() {
    let src = "\
         var z = create.Square(\"Zone\", 0, 0, 100, 100)\n\
         z.type = static\n\
         z.body.sensor = true\n\
         var b = create.Square(\"Ball\", 0, 200, 20, 20)\n\
         b.type = dynamic\n\
         func collision(\"Zone\", \"Ball\")\n    print(\"enter\")\nend\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
         \x20   steps += 1\n\
         \x20   if Ball.isTouching(\"Zone\") and Zone.isTouching(Ball) then print(\"in\", steps) end\n\
         \x20   if Ball.isTouching.class(\"GameObject\") then print(\"class\") end\n\
         end\n";
    let (game, out) = run(src, 90);
    assert_eq!(count(&out, "enter"), 1, "{out}");
    let inside: Vec<&str> = out.lines().filter(|l| l.starts_with("in ")).collect();
    assert!(!inside.is_empty() && inside.len() < 40, "{out}");
    assert!(out.contains("class"), "{out}");
    // The ball fell through the zone.
    assert!(pos(&game, "Ball").1 < -100.0);
}

// ---- isGrounded and move ---------------------------------------------------------------------

#[test]
fn nothing_stands_on_a_sensor() {
    // A box floating just above a static sensor slab, or inside it, is not grounded; a box
    // just above a plain slab is. A sensor is never grounded, not even on a plain slab.
    let src = "\
         var s = create.Square(\"SensorSlab\", 0, 0, 200, 20)\n\
         s.type = static\n\
         s.body.sensor = true\n\
         create.Square(\"Slab\", 300, 0, 200, 20).type = static\n\
         var a = create.Square(\"OnSensor\", 0, 21, 20, 20)\n\
         a.type = dynamic\n\
         a.gravity = 0\n\
         var b = create.Square(\"OnSlab\", 300, 21, 20, 20)\n\
         b.type = dynamic\n\
         b.gravity = 0\n\
         var c = create.Square(\"Inside\", 50, 0, 10, 10)\n\
         c.type = dynamic\n\
         c.gravity = 0\n\
         var d = create.Square(\"SensorOnSlab\", 350, 21, 20, 20)\n\
         d.type = dynamic\n\
         d.gravity = 0\n\
         d.body.sensor = true\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
         \x20   steps += 1\n\
         \x20   if steps == 2 or steps == 10 then\n\
         \x20       print(OnSensor.isGrounded, OnSlab.isGrounded, Inside.isGrounded, SensorOnSlab.isGrounded)\n\
         \x20   end\n\
         end\n";
    let (_, out) = run(src, 20);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        ["false true false false", "false true false false"],
        "{out}"
    );
}

#[test]
fn a_cat_is_not_grounded_on_a_fish_and_falls_through_it() {
    let src = format!(
        "{FLOOR}\
         var f = create.Square(\"Fish\", 0, 0, 80, 20)\n\
         f.type = static\n\
         f.body.sensor = true\n\
         var c = create.Square(\"Cat\", 0, 60, 40, 40)\n\
         c.type = dynamic\n\
         var was = false\n\
         func physicsUpdate(dt)\n\
         \x20   if Cat.y < 40 and Cat.y > -40 and Cat.isGrounded then was = true end\n\
         end\n\
         func update(dt)\n    if was then print(\"grounded on fish\") end\nend\n"
    );
    let (game, out) = run(&src, 120);
    assert!(!out.contains("grounded on fish"), "{out}");
    // It landed on the floor (top -90): center -70.
    assert!(
        (pos(&game, "Cat").1 + 70.0).abs() < 1.0,
        "{:?}",
        pos(&game, "Cat")
    );
}

#[test]
fn move_walks_through_sensors_but_stops_at_walls() {
    // Dynamic and kinematic walkers, a static sensor wall and a loose dynamic sensor in the
    // way: both walk through; a plain wall further on stops them.
    let src = "\
         var w = create.Square(\"SensorWall\", 100, 0, 20, 400)\n\
         w.type = static\n\
         w.body.sensor = true\n\
         var l = create.Square(\"Loose\", 150, 0, 20, 400)\n\
         l.type = dynamic\n\
         l.gravity = 0\n\
         l.body.sensor = true\n\
         create.Square(\"Wall\", 300, 0, 20, 400).type = static\n\
         var d = create.Square(\"Walker\", 0, 0, 20, 20)\n\
         d.type = dynamic\n\
         d.gravity = 0\n\
         var k = create.Square(\"Lift\", 0, 100, 20, 20)\n\
         k.type = kinematic\n\
         k.body.shape = \"box\"\n\
         func physicsUpdate(dt)\n\
         \x20   Walker.move(4, 0)\n\
         \x20   Lift.move(4, 0)\n\
         end\n";
    let (game, _) = run(src, 120);
    // The plain wall's left side is at 290: the walkers (half 10) stop at 280.
    let (wx, _) = pos(&game, "Walker");
    let (kx, _) = pos(&game, "Lift");
    assert!((wx - 280.0).abs() < 1.0, "walker at {wx}");
    assert!((kx - 280.0).abs() < 1.0, "lift at {kx}");
    // The loose sensor was not pushed.
    assert_eq!(pos(&game, "Loose").0, 150.0);
}

// ---- settings --------------------------------------------------------------------------------

#[test]
fn toggling_at_run_time_rebuilds_the_shapes() {
    // A box rests on a lid; the lid becomes a sensor: the box falls through onto the floor.
    // A falling sensor becomes solid: it lands on the floor.
    let src = format!(
        "{FLOOR}\
         create.Square(\"Lid\", 0, 0, 200, 20).type = static\n\
         var b = create.Square(\"Box\", 0, 40, 40, 40)\n\
         b.type = dynamic\n\
         var f = create.Square(\"Fish\", 200, 100, 20, 20)\n\
         f.type = dynamic\n\
         f.body.sensor = true\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
         \x20   steps += 1\n\
         \x20   if steps == 60 then\n\
         \x20       print(\"before\", Lid.body.sensor, math.round(Box.y))\n\
         \x20       Lid.body.sensor = true\n\
         \x20       print(\"after\", Lid.body.sensor)\n\
         \x20   end\n\
         \x20   if steps == 20 then Fish.body.sensor = false end\n\
         end\n"
    );
    let (game, out) = run(&src, 180);
    assert!(out.contains("before false 30"), "{out}");
    assert!(out.contains("after true"), "{out}");
    assert!(
        (pos(&game, "Box").1 + 70.0).abs() < 1.0,
        "{:?}",
        pos(&game, "Box")
    );
    assert!(
        (pos(&game, "Fish").1 + 80.0).abs() < 1.0,
        "{:?}",
        pos(&game, "Fish")
    );
    let w = game.world();
    let fish = w.tree.find_by_name("Fish").unwrap();
    assert_eq!(w.physics.shape_count(fish), 1);
}

#[test]
fn class_body_line_inheritance_and_read_back() {
    let src = "\
         class Pickup\n    type = dynamic\n    gravity = 0\n    body.sensor = true\nend\n\
         class Coin extends Pickup\nend\n\
         class Solid extends Pickup\n    body.sensor = false\nend\n\
         class Plain\n    type = dynamic\nend\n\
         var c = create.class.Coin(\"Coin\", 0, 0)\n\
         var s = create.class.Solid(\"Solid\", 100, 0)\n\
         var p = create.class.Plain(\"Plain\", 200, 0)\n\
         print(c.body.sensor, s.body.sensor, p.body.sensor)\n\
         class Probe\n    func ready()\n        print(\"self\", body.sensor, self.body.sensor)\n        body.sensor = true\n        print(\"now\", body.sensor)\n    end\nend\n\
         create.class.Probe(\"Probe\", 0, 0)\n";
    let (_, out) = run(src, 2);
    assert!(out.contains("true false false"), "{out}");
    assert!(out.contains("self false false"), "{out}");
    assert!(out.contains("now true"), "{out}");
}

#[test]
fn every_shape_kind_can_be_a_sensor() {
    // Outline of a picture (the left half), a .mcol file of two circles (also mirrored), a
    // circle: each falls through the floor and reports the floor once.
    let src = format!(
        "{FLOOR}\
         var a = create.Square(\"Outline\", -200, 50, 40, 40)\n\
         a.texture = load.texture(\"pictures/left.png\")\n\
         a.type = dynamic\n\
         a.body.sensor = true\n\
         var b = create.Square(\"Feet\", 0, 50, 100, 20)\n\
         b.collision = load.collision(\"collisions/feet.mcol\")\n\
         b.type = dynamic\n\
         b.body.sensor = true\n\
         b.flipX = true\n\
         var c = create.Circle(\"Round\", 200, 50, 15)\n\
         c.type = dynamic\n\
         c.body.sensor = true\n\
         func collision(\"Floor\", \"Outline\")\n    print(\"outline\")\nend\n\
         func collision(\"Floor\", \"Feet\")\n    print(\"feet\")\nend\n\
         func collision(\"Floor\", \"Round\")\n    print(\"round\")\nend\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
         \x20   steps += 1\n\
         \x20   if steps == 5 then Feet.flipX = false end\n\
         end\n"
    );
    let (game, out) = run(&src, 120);
    for (name, line) in [("Outline", "outline"), ("Feet", "feet"), ("Round", "round")] {
        assert_eq!(count(&out, line), 1, "{name}: {out}");
        assert!(pos(&game, name).1 < -150.0, "{name} {:?}", pos(&game, name));
    }
    let w = game.world();
    let feet = w.tree.find_by_name("Feet").unwrap();
    assert_eq!(w.physics.shape_count(feet), 2);
}

#[test]
fn a_mcol_sensor_reports_one_touch_for_two_pieces() {
    // Both circles of the file overlap the box at once: one event.
    let src = "\
         var s = create.Square(\"Feet\", 0, 0, 100, 20)\n\
         s.collision = load.collision(\"collisions/feet.mcol\")\n\
         s.type = static\n\
         s.body.sensor = true\n\
         var b = create.Square(\"Bar\", 0, 100, 120, 10)\n\
         b.type = dynamic\n\
         b.body.canRotate = false\n\
         func collision(\"Feet\", \"Bar\")\n    print(\"touch\")\nend\n";
    let (game, out) = run(src, 90);
    assert_eq!(count(&out, "touch"), 1, "{out}");
    assert!(pos(&game, "Bar").1 < -50.0);
}

#[test]
fn a_scene_file_sets_body_sensor() {
    let src =
        "scene.switch(\"Placed\")\nfunc collision(\"Zone\", \"Box\")\n    print(\"zone\")\nend\n";
    let (game, _) = run(src, 90);
    let w = game.world();
    let zone = w.tree.find_by_name("Zone").unwrap();
    assert!(w.tree.get(zone).unwrap().kind.object().unwrap().body_sensor);
    // The box fell through the zone.
    assert!(pos(&game, "Box").1 < -100.0);
}

// ---- hints -----------------------------------------------------------------------------------

#[test]
fn wrong_values_and_names_show_the_usage() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\no.type = dynamic\n";
    for (src, want) in [
        ("o.body.sensor = 5", "usage: obj.body.sensor = true / false"),
        (
            "o.body.sensor = \"yes\"",
            "example: Coin.body.sensor = true",
        ),
        (
            "o.body.sensor = nil",
            "usage: obj.body.sensor = true / false",
        ),
        (
            "var v = 1\no.body.sensor = v",
            "usage: obj.body.sensor = true / false",
        ),
        ("o.isTrigger = true", "usage: obj.body.sensor = true"),
        ("o.sensor = true", "usage: obj.body.sensor = true"),
        ("o.isSensor = true", "usage: obj.body.sensor = true"),
        ("o.body.isTrigger = true", "'sensor'"),
        ("o.body.isSensor = true", "'sensor'"),
    ] {
        let t = error_of(&format!("{o}{src}\n"));
        assert!(t.contains(want), "{src}:\n{t}");
    }
    let t = error_of(
        "class Fish\n    type = dynamic\n    body.sensor = 5\nend\ncreate.class.Fish(\"F\", 0, 0)\n",
    );
    assert!(t.contains("usage: obj.body.sensor = true / false"), "{t}");
}

// ---- the scene editor ------------------------------------------------------------------------

const SCENE_MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn project(main: &str) -> Project {
    let vfs: Rc<dyn Vfs> = Rc::new(
        MemoryVfs::new()
            .with_file("project.mproj", SCENE_MANIFEST)
            .unwrap()
            .with_file("main.murka", main)
            .unwrap(),
    );
    Project::open(vfs).unwrap()
}

fn sensor_of(main: &str, i: usize) -> Value {
    project(main).read("Main").unwrap().objects[i]
        .value("sensor")
        .cloned()
        .unwrap_or_else(|| panic!("no sensor value: {main}"))
}

fn set_sensor(main: &str, value: bool) -> String {
    let p = project(main);
    let op = Op::parse(&format!(
        "{{op: \"set\", index: 0, name: \"Cat\", props: {{sensor: {value}}}}}"
    ))
    .unwrap();
    let r = p
        .edit("Main", &op)
        .unwrap_or_else(|e| panic!("refused: {e:?}"));
    r.files
        .into_iter()
        .find(|(f, _)| f == "main.murka")
        .map_or_else(|| main.to_owned(), |(_, t)| t)
}

#[test]
fn the_scene_editor_reads_and_writes_the_sensor_switch() {
    let src = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.type = dynamic\nCat.alpha = 50\n";
    assert_eq!(sensor_of(src, 0), Value::Lit(Lit::Bool(false)));
    let on = set_sensor(src, true);
    assert_eq!(on, format!("{src}Cat.body.sensor = true\n"));
    assert_eq!(sensor_of(&on, 0), Value::Lit(Lit::Bool(true)));
    // Back to the default deletes the line.
    assert_eq!(set_sensor(&on, false), src);
    // A new line goes after the Collision choice.
    let shaped = "create.Square(\"Cat\", 0, 0, 40, 40)\nCat.body.shape = \"box\"\n";
    assert_eq!(
        set_sensor(shaped, true),
        format!("{shaped}Cat.body.sensor = true\n")
    );
    // From the class body.
    let class = "class Fish\n    type = dynamic\n    body.sensor = true\nend\n\
                 create.class.Fish(\"Cat\", 0, 0)\n";
    assert_eq!(sensor_of(class, 0), Value::Lit(Lit::Bool(true)));
    let off = set_sensor(class, false);
    assert!(
        off.ends_with("create.class.Fish(\"Cat\", 0, 0)\nCat.body.sensor = false\n"),
        "{off}"
    );
    // Paste carries it, after the Collision choice.
    let p = project("");
    let op = Op::parse(
        "{op: \"paste\", object: {kind: \"Square\", name: \"Fish\", props: {width: 40, \
         height: 20, type: \"dynamic\", sensor: true, collision: \"box\"}}, x: 10, y: 0}",
    )
    .unwrap();
    let r = p
        .edit("Main", &op)
        .unwrap_or_else(|e| panic!("refused: {e:?}"));
    let (_, text) = r
        .files
        .into_iter()
        .find(|(f, _)| f == "main.murka")
        .unwrap();
    assert_eq!(
        text,
        "create.Square(\"Fish\", 10, 0, 40, 20)\nFish.type = dynamic\n\
         Fish.body.shape = \"box\"\nFish.body.sensor = true\n"
    );
    // Code locks it.
    let code = "var s = true\ncreate.Square(\"Cat\", 0, 0, 40, 40)\nCat.body.sensor = s\n";
    assert!(matches!(sensor_of(code, 0), Value::Locked { .. }));
}
