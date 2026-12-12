//! M10 in the headless engine (`docs/engine-api.md` §10, §22.6): bodies of objects, landing,
//! `isGrounded`, jump height, `move` with collisions (dynamic and kinematic), `isTouching`,
//! collision handlers (order, `event.other`, destroying inside one), scene switches,
//! pause and `timeScale`, gravity, teleports, scene files, determinism, the debug outlines
//! and the hints for habits from other engines.

use murka_core::draw::DrawCmd;
use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}, \
    Placed: {file: res(\"placed.mscn\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

const PLACED: &str = "mscn 1\nnode Placed: Node\n    node Floor: GameObject\n        y = -100.0\n        \
    size = [400.0, 20.0]\n        shape = \"Square\"\n        type = \"static\"\n    end\n    \
    node Box: GameObject\n        y = 100.0\n        size = [40.0, 40.0]\n        \
    shape = \"Square\"\n        type = \"dynamic\"\n    end\nend\n";

fn open_with(main: &str, config: GameConfig) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file(
            "other.murka",
            "print(\"other\", len(find.class(\"GameObject\")))\n",
        )
        .unwrap()
        .with_file("placed.mscn", PLACED)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

/// Runs `frames` frames and returns the game and what it printed.
fn run(main: &str, frames: usize) -> (Game, String) {
    let (mut game, out) = open_with(main, GameConfig::default());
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
    let (mut game, _) = open_with(main, GameConfig::default());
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

/// `x`, `y`, `rotation` of the (oldest) object named `name`.
fn pose(game: &Game, name: &str) -> (f64, f64, f64) {
    let w = game.world();
    let id = w.tree.find_by_name(name).expect(name);
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    (o.x, o.y, o.rotation)
}

const FLOOR_AND_BOX: &str = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"Box\", 0, 100, 40, 40)\n\
b.type = dynamic\n";

#[test]
fn a_falling_box_lands_on_a_static_floor() {
    let (game, _) = run(FLOOR_AND_BOX, 150);
    let (x, y, rotation) = pose(&game, "Box");
    // Floor top at -90, half the box 20: it rests at -70 (within Box2D's slop).
    assert!((y + 70.0).abs() < 1.0, "y = {y}");
    // It lands flat (Box2D's contact solver may nudge it a little).
    assert!(x.abs() < 1.0 && rotation.abs() < 0.01, "{x} {rotation}");
    assert_eq!(game.world().physics.body_count(), 2);
    let (fx, fy, _) = pose(&game, "Floor");
    assert_eq!((fx, fy), (0.0, -100.0), "a static floor never moves");
}

#[test]
fn objects_placed_in_a_scene_file_get_bodies() {
    let (game, _) = run("scene.switch(\"Placed\")\n", 150);
    let (_, y, _) = pose(&game, "Box");
    assert!((y + 70.0).abs() < 1.0, "y = {y}");
}

#[test]
fn is_grounded_on_the_floor_but_not_in_the_air_or_at_a_wall() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         create.Square(\"Wall\", 300, 0, 20, 400).type = static\n\
         var c = create.Square(\"Side\", 270, 150, 40, 40)\n\
         c.type = dynamic\n\
         c.gravity = 0\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             Side.move(4, 0)\n\
             if steps == 1 then print(\"start\", Box.isGrounded) end\n\
             if steps == 100 then\n\
                 print(\"rest\", Box.isGrounded)\n\
                 print(\"wall\", Side.isTouching(\"Wall\"), Side.isGrounded)\n\
             end\n\
         end\n"
    );
    let (_, out) = run(&src, 110);
    assert_eq!(out, "start false\nrest true\nwall true false\n");
}

#[test]
fn jump_height_follows_the_speed_and_gravity() {
    // v² / 2g = 490² / 1960 = 122.5 pixels.
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\nvar base = 0\nvar peak = -1000\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 90 then\n\
                 base = Box.y\n\
                 Box.jump(490)\n\
             end\n\
             if steps > 90 and Box.y > peak then peak = Box.y end\n\
             if steps == 100 then print(\"air\", Box.isGrounded) end\n\
             if steps == 200 then print(\"back\", Box.isGrounded) end\n\
         end\n\
         func update(dt)\n\
             if steps == 200 then print(peak - base) end\n\
         end\n"
    );
    let (_, out) = run(&src, 200);
    let mut lines = out.lines();
    assert_eq!(lines.next(), Some("air false"));
    assert_eq!(lines.next(), Some("back true"));
    let height: f64 = lines.next().unwrap().parse().unwrap();
    assert!((height - 122.5).abs() < 3.0, "jump height {height}");
}

#[test]
fn jump_needs_a_dynamic_object() {
    let e = error_of("create.Square(\"A\", 0, 0, 10, 10).jump(5)\n");
    assert!(
        e.contains("jump works only on dynamic objects, and 'A' is not: it has no physics"),
        "{e}"
    );
    assert!(e.contains("A.type = dynamic"), "{e}");
    let e = error_of("var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = static\na.jump(5)\n");
    assert!(e.contains("it is static"), "{e}");
}

#[test]
fn move_stops_a_dynamic_object_at_a_wall() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         create.Square(\"Wall\", 150, -50, 20, 80).type = static\n\
         Box.body.canRotate = false\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps > 60 then Box.move(5, 0) end\n\
         end\n"
    );
    let (game, _) = run(&src, 150);
    let (x, y, _) = pose(&game, "Box");
    // Wall's left side at 140, half the box 20: it stops at 120.
    assert!(x > 110.0 && x < 120.5, "x = {x}");
    assert!((y + 70.0).abs() < 1.5, "y = {y}");
}

#[test]
fn move_walks_about_the_given_distance_and_keeps_falling() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         Box.body.canRotate = false\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps > 60 and steps <= 90 then Box.move(5, 0) end\n\
         end\n"
    );
    let (game, _) = run(&src, 150);
    let (x, y, _) = pose(&game, "Box");
    // 30 steps of 5 pixels on the floor; friction takes a little, nothing keeps sliding.
    assert!(x > 135.0 && x <= 151.0, "x = {x}");
    assert!((y + 70.0).abs() < 1.0, "y = {y}");
}

#[test]
fn objects_without_a_body_move_at_once() {
    let (_, out) = run(
        "var a = create.Square(\"A\", 0, 0, 10, 10)\na.move(3, -4)\nprint(a.x, a.y)\n\
         a.type = static\na.move(1, 1)\nprint(a.xy)\n",
        1,
    );
    assert_eq!(out, "3.0 -4.0\n[4.0, -3.0]\n");
}

#[test]
fn kinematic_objects_stop_at_the_first_obstacle_and_need_a_shape() {
    let src = "\
create.Square(\"Wall\", 200, 0, 20, 200).type = static\n\
var k = create.Square(\"K\", 0, 0, 40, 40)\n\
k.type = kinematic\n\
k.body.shape = \"box\"\n\
var g = create.Square(\"Ghost\", 0, 120, 40, 40)\n\
g.type = kinematic\n\
func physicsUpdate(dt)\n\
    K.move(10, 0)\n\
    Ghost.move(10, 0)\n\
end\n";
    let (game, _) = run(src, 60);
    let (x, y, _) = pose(&game, "K");
    // Wall's left side at 190, half of K 20: it stops at 170.
    assert!(x > 165.0 && x <= 170.0, "x = {x}");
    assert_eq!(y, 0.0);
    // Without a shape ("auto" on a kinematic object) nothing stops it.
    let (gx, _, _) = pose(&game, "Ghost");
    assert!((gx - 600.0).abs() < 0.1, "ghost x = {gx}");
}

#[test]
fn a_kinematic_lift_carries_a_dynamic_box() {
    let src = "\
var lift = create.Square(\"Lift\", 0, -100, 300, 20)\n\
lift.type = kinematic\n\
lift.body.shape = \"box\"\n\
var b = create.Square(\"Box\", 0, -50, 40, 40)\n\
b.type = dynamic\n\
b.body.canRotate = false\n\
var steps = 0\n\
func physicsUpdate(dt)\n\
    steps += 1\n\
    if steps > 60 then Lift.move(2, 0) end\n\
end\n";
    let (game, _) = run(src, 120);
    let (lx, _, _) = pose(&game, "Lift");
    let (bx, by, _) = pose(&game, "Box");
    assert!((lx - 120.0).abs() < 0.5, "lift x = {lx}");
    // Friction carries the box along (it does not stay behind).
    assert!(bx > 90.0, "box x = {bx}");
    assert!((by + 70.0).abs() < 1.5, "box y = {by}");
}

#[test]
fn is_touching_by_name_object_and_class() {
    let src = "\
class Platform\n\
    type = static\n\
    size = 400, 20\n\
end\n\
create.class.Platform(\"Floor\", 0, -100)\n\
var b = create.Square(\"Box\", 0, -70, 40, 40)\n\
b.type = dynamic\n\
create.Square(\"Far\", 500, 0, 10, 10).type = static\n\
var frames = 0\n\
func physicsUpdate(dt)\n\
    frames += 1\n\
    if frames == 30 then\n\
        print(Box.isTouching(\"Floor\"), Box.isTouching(Floor), Box.isTouching(\"Far\"))\n\
        print(Box.isTouching.class(\"Platform\"), Box.isTouching.class(\"GameObject\"))\n\
        print(Floor.isTouching(\"Box\"), Far.isTouching(\"Box\"))\n\
    end\n\
end\n";
    let (_, out) = run(src, 40);
    assert_eq!(out, "true true false\ntrue true\ntrue false\n");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nprint(A.isTouching.class(\"Nope\"))\n");
    assert!(e.contains("there is no class named 'Nope'"), "{e}");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nprint(A.isTouching(5))\n");
    assert!(
        e.contains("isTouching needs an object's name in quotes, got int"),
        "{e}"
    );
    assert!(e.contains("usage: obj.isTouching(name)"), "{e}");
}

#[test]
fn collision_handlers_run_in_order_with_event_other() {
    let src = "\
class Ball\n\
    type = dynamic\n\
    shape = \"Circle\"\n\
    size = 40, 40\n\
    func collision(other)\n\
        print(\"method\", other.name)\n\
    end\n\
    func collision(\"Floor\")\n\
        print(\"class name\", event.object.name, event.other.name)\n\
    end\n\
    func collision.class(\"GameObject\")\n\
        print(\"class class\", event.other.name)\n\
    end\n\
end\n\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
create.class.Ball(\"Ball\", 0, 0)\n\
func collision(\"Ball\")\n\
    print(\"top one\", event.object.name, event.other.name)\n\
end\n\
func collision(\"Floor\", \"Ball\")\n\
    print(\"top two\", event.object.name, event.other.name)\n\
end\n\
func collision.class(\"Ball\", \"GameObject\")\n\
    print(\"top class\", event.object.name, event.other.name)\n\
end\n\
func collision(\"Ball\", \"Nothing\")\n\
    print(\"never\")\n\
end\n";
    let (_, out) = run(src, 120);
    assert_eq!(
        out,
        "method Floor\nclass name Ball Floor\nclass class Floor\ntop one Ball Floor\n\
         top two Floor Ball\ntop class Ball Floor\n"
    );
}

#[test]
fn a_class_collision_without_parameters_gets_the_event() {
    let src = "\
class Ball\n\
    type = dynamic\n\
    size = 40, 40\n\
    func collision()\n\
        print(event.object.name, event.other.name)\n\
        wait(0.5)\n\
        print(\"later\")\n\
    end\n\
end\n\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
create.class.Ball(\"Ball\", 0, 0)\n";
    let (_, out) = run(src, 120);
    assert_eq!(out, "Ball Floor\nlater\n");
}

#[test]
fn an_object_destroyed_in_a_collision_handler_stops_colliding() {
    // The box falls on a coin above the floor: the coin goes at once, the box falls on to
    // the floor, and the second handler of the same contact skips the destroyed coin.
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var coin = create.Square(\"Coin\", 0, 0, 40, 10)\n\
coin.type = static\n\
var b = create.Square(\"Box\", 0, 100, 40, 40)\n\
b.type = dynamic\n\
var count = 0\n\
func collision(\"Box\", \"Coin\")\n\
    count += 1\n\
    destroy.object(event.other)\n\
end\n\
func collision(\"Coin\")\n\
    print(\"second\", event.other.name)\n\
end\n\
func collision(\"Box\", \"Floor\")\n\
    print(\"floor\", count, len(find.class(\"GameObject\")))\n\
end\n";
    let (game, out) = run(src, 150);
    assert_eq!(out, "floor 1 2\n");
    let (_, y, _) = pose(&game, "Box");
    assert!((y + 70.0).abs() < 1.0, "y = {y}");
    assert_eq!(game.world().physics.body_count(), 2);
}

#[test]
fn a_scene_switch_ends_the_physics_world() {
    let src = format!("{FLOOR_AND_BOX}func pressed(\"Box\")\n    scene.switch(\"Other\")\nend\n");
    let (mut game, out) = open_with(&src, GameConfig::default());
    game.start().unwrap();
    for _ in 0..10 {
        game.frame(DT).unwrap();
    }
    assert_eq!(game.world().physics.body_count(), 2);
    game.tap("Box");
    for _ in 0..3 {
        game.frame(DT).unwrap();
    }
    game.vm().flush_output();
    assert_eq!(out.contents(), "other 0\n");
    assert_eq!(game.world().physics.body_count(), 0);
}

#[test]
fn pause_and_time_scale_control_the_steps() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         func pressed(\"Floor\")\n    game.paused = not game.paused\nend\n"
    );
    let (mut game, _) = open_with(&src, GameConfig::default());
    game.start().unwrap();
    for _ in 0..10 {
        game.frame(DT).unwrap();
    }
    let before = pose(&game, "Box").1;
    game.press("Floor");
    for _ in 0..30 {
        game.frame(DT).unwrap();
    }
    assert_eq!(pose(&game, "Box").1, before, "nothing falls while paused");

    // Slow motion: half the steps, so the box falls about a quarter of the way.
    let (mut slow, _) = open_with(
        &format!("{FLOOR_AND_BOX}game.timeScale = 0.5\n"),
        GameConfig::default(),
    );
    slow.start().unwrap();
    let (mut normal, _) = open_with(FLOOR_AND_BOX, GameConfig::default());
    normal.start().unwrap();
    for _ in 0..20 {
        slow.frame(DT).unwrap();
        normal.frame(DT).unwrap();
    }
    let fallen_slow = 100.0 - pose(&slow, "Box").1;
    let fallen_normal = 100.0 - pose(&normal, "Box").1;
    assert!(fallen_slow > 0.0);
    let ratio = fallen_slow / fallen_normal;
    assert!(ratio > 0.2 && ratio < 0.3, "ratio {ratio}");
    assert_eq!(slow.engine.physics_steps(), 10);
}

#[test]
fn gravity_is_in_percent() {
    let src = "\
var a = create.Square(\"A\", -100, 0, 20, 20)\na.type = dynamic\n\
var b = create.Square(\"B\", 0, 0, 20, 20)\nb.type = dynamic\nb.gravity = 0\n\
var c = create.Square(\"C\", 100, 0, 20, 20)\nc.type = dynamic\nc.gravity = 200\n";
    let (game, _) = run(src, 30);
    let ya = pose(&game, "A").1;
    let yb = pose(&game, "B").1;
    let yc = pose(&game, "C").1;
    // 0.5 s at 980 px/s²: about 122 pixels.
    assert!((ya + 122.5).abs() < 6.0, "a {ya}");
    assert_eq!(yb, 0.0);
    assert!((yc / ya - 2.0).abs() < 0.05, "c {yc} a {ya}");
    let (game, _) = run(&format!("game.gravity = 0\n{src}"), 30);
    assert_eq!(pose(&game, "A").1, 0.0);
}

#[test]
fn setting_the_position_teleports_the_body() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 60 then Box.xy = 1000, 500 end\n\
         end\n"
    );
    let (game, _) = run(&src, 61);
    let (x, y, _) = pose(&game, "Box");
    assert!((x - 1000.0).abs() < 0.01, "x = {x}");
    assert!(y < 500.0 && y > 495.0, "y = {y}");
}

#[test]
fn circles_roll_and_upright_objects_keep_their_rotation() {
    // A box dropped on the floor's corner tips over; with canRotate = false it does not.
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var a = create.Square(\"Tipping\", 215, 0, 40, 40)\na.type = dynamic\n\
var b = create.Square(\"Upright\", -215, 0, 40, 40)\nb.type = dynamic\nb.body.canRotate = false\n\
var c = create.Circle(\"Ball\", 0, 0, 20)\nc.type = dynamic\n";
    let (game, _) = run(src, 40);
    assert!(pose(&game, "Tipping").2.abs() > 1.0);
    assert_eq!(pose(&game, "Upright").2, 0.0);
    // A circle rests on its radius.
    let (_, y, _) = pose(&game, "Ball");
    assert!((y + 70.0).abs() < 1.0, "ball y = {y}");
}

#[test]
fn shapes_follow_size_and_body_settings() {
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"Box\", 0, 0, 40, 40)\nb.type = dynamic\n\
var steps = 0\n\
func physicsUpdate(dt)\n\
    steps += 1\n\
    if steps == 60 then Box.size = 40, 80 end\n\
end\n";
    let (game, _) = run(src, 120);
    let (_, y, _) = pose(&game, "Box");
    assert!((y + 50.0).abs() < 1.0, "a taller box rests higher: y = {y}");
    // No collision shape: it falls through the floor.
    let (game, _) = run(&format!("{FLOOR_AND_BOX}Box.body.shape = nil\n"), 60);
    assert!(pose(&game, "Box").1 < -200.0);
    // `type = nil` removes the body.
    let (game, _) = run(&format!("{FLOOR_AND_BOX}Box.type = nil\n"), 30);
    assert_eq!(pose(&game, "Box").1, 100.0);
    assert_eq!(game.world().physics.body_count(), 1);
}

#[test]
fn texture_shapes_without_a_picture_are_rectangles_with_a_warning() {
    let (mut game, _) = run(
        "var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = static\na.body.shape = \"texture\"\n",
        3,
    );
    let out = game.take_log().concat();
    let warning = "warning: A has no picture to trace; it uses a rectangle";
    // Said once, not every step.
    assert_eq!(out.matches(warning).count(), 1, "{out}");
    let id = game.world().tree.find_by_name("A").unwrap();
    assert_eq!(game.world().physics.shape_count(id), 1);
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1).body.shape = \"collision\"\n");
    assert!(
        e.contains(
            "A has no collision file; set it first: A.collision = load.collision(\"cat.mcol\")"
        ),
        "{e}"
    );
    assert!(
        e.contains("usage: obj.collision = load.collision(path)"),
        "{e}"
    );
}

#[test]
fn the_same_input_gives_the_same_positions() {
    let src = "\
create.Square(\"Floor\", 0, -250, 700, 20).type = static\n\
for i in range(30) do\n\
    var b = create.Square(f\"B{i}\", (i % 6) * 45 - 120, math.floor(i / 6) * 50, 30, 30)\n\
    b.type = dynamic\n\
    b.rotation = i * 7\n\
end\n\
for i in range(5) do\n\
    var c = create.Circle(f\"C{i}\", i * 50 - 100, 300, 12)\n\
    c.type = dynamic\n\
end\n";
    let (a, _) = run(src, 180);
    let (b, _) = run(src, 180);
    assert_eq!(a.snapshot(), b.snapshot());
    for i in 0..30 {
        let name = format!("B{i}");
        assert_eq!(pose(&a, &name), pose(&b, &name));
    }
}

#[test]
fn the_debug_overlay_outlines_every_body() {
    let config = GameConfig {
        physics_debug: true,
        ..GameConfig::default()
    };
    let (mut game, _) = open_with(FLOOR_AND_BOX, config);
    game.start().unwrap();
    let list = game.frame(DT).unwrap().clone();
    let lines = list
        .items
        .iter()
        .filter(|i| matches!(i.cmd, DrawCmd::Line { .. }) && i.node.is_none())
        .count();
    assert_eq!(lines, 8, "two boxes of 4 lines");
    // The outlines come last, above everything.
    assert!(matches!(
        list.items.last().unwrap().cmd,
        DrawCmd::Line { .. }
    ));
    game.set_physics_debug(false);
    let list = game.frame(DT).unwrap();
    assert!(
        list.items
            .iter()
            .all(|i| !matches!(i.cmd, DrawCmd::Line { .. }))
    );
}

#[test]
fn habits_from_other_engines_show_the_murka_way() {
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nA.velocity = 5\n");
    assert!(e.contains("there is no speed to set"), "{e}");
    assert!(e.contains("usage: obj.move(dx, dy)"), "{e}");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nA.addForce(0, 5)\n");
    assert!(e.contains("there are no forces"), "{e}");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nA.rigidbody = 1\n");
    assert!(e.contains("obj.type = dynamic"), "{e}");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nprint(A.gravityScale)\n");
    assert!(e.contains("obj.gravity"), "{e}");
    let e = error_of("create.Square(\"A\", 0, 0, 1, 1)\nprint(A.is_on_floor)\n");
    assert!(e.contains("obj.isGrounded"), "{e}");
    let e = error_of("func onCollisionEnter(\"A\")\nend\n");
    assert!(
        e.contains("unknown event 'onCollisionEnter' (this engine's event is collision)"),
        "{e}"
    );
    let e = error_of("class P\n    func ready()\n        addForce(0, 5)\n    end\nend\n");
    assert!(
        e.contains("undefined name 'addForce' (there are no forces"),
        "{e}"
    );

    // A callback named like another engine's is a warning (it would never run).
    let (mut game, _) = open_with(
        "class P\n    func onCollisionEnter(other)\n    end\nend\nfunc _physics_process(delta)\nend\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    let log = game.take_log().join("");
    assert!(
        log.contains("the engine never calls 'onCollisionEnter': write func collision(other)"),
        "{log}"
    );
    assert!(
        log.contains("the engine never calls '_physics_process': write func physicsUpdate(dt)"),
        "{log}"
    );
}

#[test]
fn the_platformer_example_runs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/platformer");
    let vfs = murka_core::DirVfs::new(&dir).unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    game.set_output(Box::new(BufferSink::new()));
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..60 {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
    }
    // The player stands on the ground; holding the right button walks, the jump button
    // jumps.
    let (x0, y0, _) = pose(&game, "Player");
    assert!((y0 + 268.0).abs() < 1.5, "player y = {y0}");
    // Not too far: the first platform hangs over the ground further right.
    game.press("RightBtn");
    for _ in 0..15 {
        game.frame(DT).unwrap();
    }
    game.release("RightBtn");
    let (x1, _, _) = pose(&game, "Player");
    assert!(x1 > x0 + 60.0, "walked from {x0} to {x1}");
    game.tap("JumpBtn");
    for _ in 0..15 {
        game.frame(DT).unwrap();
    }
    let (_, y2, _) = pose(&game, "Player");
    assert!(y2 > y0 + 60.0, "jumped from {y0} to {y2}");
    let log = game.take_log().join("");
    assert!(!log.contains("warning"), "{log}");
}

// ---------------------------------------------------------------- move never presses (fixer)

/// `x`, `y` of `name` after `frames` frames.
fn end_pose(src: &str, frames: usize, name: &str) -> (f64, f64) {
    let (game, _) = run(src, frames);
    let (x, y, _) = pose(&game, name);
    (x, y)
}

#[test]
fn move_into_a_wall_in_the_air_slides_down_with_any_friction() {
    // Holding "right" next to a wall in the air must not hold the object up, also when it
    // is very grippy (move never presses into the wall, so friction has nothing to grip).
    for friction in ["0", "60", "200"] {
        let src = format!(
            "create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
             create.Square(\"Wall\", 100, 0, 20, 600).type = static\n\
             var b = create.Square(\"Box\", 0, 200, 40, 40)\nb.type = dynamic\n\
             b.body.canRotate = false\nb.body.friction = {friction}\n\
             func physicsUpdate(dt)\n Box.move(5, 0)\nend\n"
        );
        let (x, y) = end_pose(&src, 240, "Box");
        assert!(
            (y + 70.0).abs() < 1.5,
            "friction {friction}: stuck at y = {y}"
        );
        assert!(x > 68.0 && x < 70.5, "friction {friction}: x = {x}");
    }
}

#[test]
fn move_pushes_a_loose_crate_and_stops_when_it_is_stuck() {
    // The player pushes the crate to the wall, then both stay on the floor: no squeezing,
    // no launch, the crate does not climb the wall.
    let src = "create.Square(\"Floor\", 0, -100, 1000, 20).type = static\n\
         create.Square(\"Wall\", 300, -60, 20, 60).type = static\n\
         var p = create.Square(\"Player\", -200, -70, 40, 40)\np.type = dynamic\n\
         p.body.canRotate = false\n\
         var c = create.Square(\"Crate\", -100, -70, 40, 40)\nc.type = dynamic\n\
         var steps = 0\nvar top = -1000\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps > 10 then Player.move(6, 0) end\n\
             if steps > 10 and Player.y > top then top = Player.y end\n\
             if steps == 60 then print(\"crate\", Crate.x) end\n\
             if steps == 400 then print(\"end\", Player.x, Player.y, Crate.x, Crate.y, top) end\n\
         end\n";
    let (_, out) = run(src, 400);
    let v: Vec<f64> = out
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    assert!(v[0] > 0.0, "the crate was not pushed: {out}");
    let (px, py, cx, cy, top) = (v[1], v[2], v[3], v[4], v[5]);
    // Wall's left side at 290: crate stops at 270, player at 230.
    assert!(cx > 266.0 && cx < 270.5, "{out}");
    assert!(px > 226.0 && px < 230.5, "{out}");
    assert!((py + 70.0).abs() < 1.5 && (cy + 70.0).abs() < 1.5, "{out}");
    assert!(top < -68.0, "the player went up: {out}");
}

#[test]
fn move_walks_up_a_gentle_slope() {
    // A ramp of 20 degrees counts as ground (groundCheck.angle 45): move(4, 0) climbs it.
    let src = "var r = create.Square(\"Ramp\", 0, 0, 800, 20)\nr.type = static\nr.rotation = -20\n\
         var b = create.Square(\"Box\", -200, -20, 30, 30)\nb.type = dynamic\n\
         b.body.canRotate = false\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n steps += 1\n if steps > 30 then Box.move(4, 0) end\nend\n";
    let (x, y) = end_pose(src, 120, "Box");
    assert!(x > 100.0, "did not walk up the ramp: x = {x}");
    assert!(y > 40.0, "did not climb: y = {y}");
}

#[test]
fn move_on_two_axes_slides_along_a_wall() {
    // Top-down (no gravity): a diagonal move into a wall keeps the part along it.
    let src = "game.gravity = 0\n\
         create.Square(\"Wall\", 100, 0, 20, 2000).type = static\n\
         var b = create.Square(\"Box\", 60, 0, 40, 40)\nb.type = dynamic\n\
         func physicsUpdate(dt)\n Box.move(3, 3)\nend\n";
    let (x, y) = end_pose(src, 60, "Box");
    assert!(x < 70.5, "went into the wall: x = {x}");
    assert!(y > 160.0, "did not slide along the wall: y = {y}");
}

#[test]
fn move_into_a_lift_that_comes_toward_it_in_the_air_does_not_hold_it_up() {
    // The platformer case: holding "right" against the side of a lift that moves left.
    let src = "create.Square(\"Floor\", 0, -300, 2000, 20).type = static\n\
         var l = create.Square(\"Lift\", 200, 0, 180, 24)\nl.type = kinematic\nl.body.shape = \"box\"\n\
         l.rounding = 8\n\
         var p = create.Square(\"Player\", 70, 10, 48, 64)\np.type = dynamic\np.rounding = 12\n\
         p.body.canRotate = false\n\
         func physicsUpdate(dt)\n Lift.move(-2, 0)\n Player.move(6, 0)\nend\n";
    let (game, _) = run(src, 90);
    let (_, y, _) = pose(&game, "Player");
    assert!(
        (y + 258.0).abs() < 2.0,
        "held up at y = {y} (floor rest is -258)"
    );
}

#[test]
fn a_kinematic_object_pushes_a_loose_box_and_stops_at_a_stuck_one() {
    let src = "create.Square(\"Floor\", 0, -100, 1000, 20).type = static\n\
         create.Square(\"Wall\", 300, -40, 20, 100).type = static\n\
         var k = create.Square(\"K\", -200, -60, 60, 40)\nk.type = kinematic\nk.body.shape = \"box\"\n\
         var b = create.Square(\"Box\", 0, -70, 40, 40)\nb.type = dynamic\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n steps += 1\n if steps > 10 then K.move(4, 0) end\nend\n";
    let (game, _) = run(src, 300);
    let (kx, _, _) = pose(&game, "K");
    let (bx, by, _) = pose(&game, "Box");
    // Wall's left side at 290: the box stops at 270, K (half width 30) at 220.
    assert!(bx > 266.0 && bx < 270.5, "box x = {bx}");
    assert!((by + 70.0).abs() < 1.5, "box squeezed out: y = {by}");
    assert!(kx > 215.0 && kx < 220.5, "K x = {kx}");
}

// ---------------------------------------------------------------- body.friction, body.bounce

#[test]
fn a_bouncy_ball_comes_back_to_about_64_percent_of_its_height() {
    // bounce 80: restitution 0.8, so 0.8² = 64% of the drop height.
    let src = "create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
         var b = create.Circle(\"Ball\", 0, 410, 20)\nb.type = dynamic\nb.body.bounce = 80\n\
         var prev = 410\nvar falling = true\nvar bounced = false\nvar peak = -1000\nvar done = false\n\
         func physicsUpdate(dt)\n\
             if done then return end\n\
             if falling and Ball.y > prev then falling = false\n bounced = true end\n\
             if bounced then\n\
                 if Ball.y > peak then peak = Ball.y end\n\
                 if Ball.y < prev then\n print(peak)\n done = true\n end\n\
             end\n\
             prev = Ball.y\n\
         end\n";
    let (_, out) = run(src, 240);
    let peak: f64 = out.trim().parse().unwrap_or_else(|_| panic!("{out}"));
    // Rest height -70 (floor top -90 + radius 20): dropped from 480 above it.
    let ratio = (peak + 70.0) / 480.0;
    assert!((0.55..0.72).contains(&ratio), "ratio {ratio} (peak {peak})");
}

#[test]
fn no_bounce_by_default() {
    let src = "create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
         var b = create.Circle(\"Ball\", 0, 410, 20)\nb.type = dynamic\n\
         var top = -1000\nvar steps = 0\n\
         func physicsUpdate(dt)\n steps += 1\n if steps > 70 and Ball.y > top then top = Ball.y end\n\
         if steps == 200 then print(top) end\nend\n";
    let (_, out) = run(src, 200);
    let top: f64 = out.trim().parse().unwrap_or_else(|_| panic!("{out}"));
    assert!(top < -68.0, "bounced up to {top}");
}

/// How far a box slides down a 20 degree ramp in 2 seconds with `body.friction = friction`.
fn slide_on_ramp(friction: &str) -> f64 {
    let src = format!(
        "var r = create.Square(\"Ramp\", 0, 0, 1200, 20)\nr.type = static\nr.rotation = -20\n\
         var b = create.Square(\"Box\", 200, 110, 40, 40)\nb.type = dynamic\nb.rotation = -20\n\
         b.body.friction = {friction}\n"
    );
    let (x, _) = end_pose(&src, 120, "Box");
    200.0 - x
}

#[test]
fn friction_zero_slides_down_a_ramp_further_than_friction_100() {
    let ice = slide_on_ramp("0");
    let grippy = slide_on_ramp("100");
    assert!(ice > 200.0, "ice slid only {ice}");
    assert!(grippy < 5.0, "grippy slid {grippy}");
    assert!(ice > grippy + 100.0, "ice {ice}, grippy {grippy}");
}

#[test]
fn friction_and_bounce_change_the_body_at_run_time() {
    let src = "var b = create.Square(\"Box\", 0, 0, 40, 40)\nb.type = static\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n steps += 1\n\
             if steps == 3 then\n Box.body.friction = 10\n Box.body.bounce = 50\n end\n\
         end\n";
    let (mut game, _) = open_with(src, GameConfig::default());
    game.start().unwrap();
    game.frame(DT).unwrap();
    let id = game.world().tree.find_by_name("Box").unwrap();
    let (f, r) = game.world().physics.material(id).unwrap();
    assert!((f - 0.6).abs() < 1e-6 && r == 0.0, "defaults: {f} {r}");
    for _ in 0..5 {
        game.frame(DT).unwrap();
    }
    let (f, r) = game.world().physics.material(id).unwrap();
    assert!(
        (f - 0.1).abs() < 1e-6 && (r - 0.5).abs() < 1e-6,
        "changed: {f} {r}"
    );
}

#[test]
fn friction_and_bounce_ranges_and_mistakes() {
    // Literals out of range are compile errors (L15).
    let e = error_of("var b = create.Square(\"B\", 0, 0, 10, 10)\nb.body.bounce = 150\n");
    assert!(e.contains("out of range") && e.contains("0 to 100"), "{e}");
    let e = error_of("var b = create.Square(\"B\", 0, 0, 10, 10)\nb.body.friction = -1\n");
    assert!(e.contains("out of range") && e.contains("0 to 200"), "{e}");
    // Computed values: an error at run time when the run stops on errors...
    let e =
        error_of("var b = create.Square(\"B\", 0, 0, 10, 10)\nvar v = 300\nb.body.friction = v\n");
    assert!(e.contains("body.friction must be 0 to 200, got 300"), "{e}");
    assert!(e.contains("usage: obj.body.friction = 0..200"), "{e}");
    // ...and clamped in exported games.
    let config = GameConfig {
        stop_on_error: false,
        ..GameConfig::default()
    };
    let (mut game, out) = open_with(
        "var b = create.Square(\"B\", 0, 0, 10, 10)\nvar v = 300\nb.body.friction = v\n\
         b.body.bounce = -v\nprint(b.body.friction, b.body.bounce)\n",
        config,
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "200.0 0.0\n");
    // Habits from other engines point to the two properties.
    for (line, want) in [
        ("b.restitution = 0.8", "obj.body.bounce"),
        ("b.bounciness = 0.8", "obj.body.bounce"),
        ("b.body.restitution = 0.8", "obj.body.bounce"),
        ("b.physicsMaterial = 1", "obj.body.friction"),
        ("b.friction = 0", "obj.body.friction"),
    ] {
        let e = error_of(&format!(
            "var b = create.Square(\"B\", 0, 0, 10, 10)\n{line}\n"
        ));
        assert!(e.contains(want), "[{line}] {e}");
    }
}

#[test]
fn friction_and_bounce_in_a_scene_file() {
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {Main: {file: res(\"main.mscn\")}}\n",
        )
        .unwrap()
        .with_file(
            "main.mscn",
            "mscn 1\nnode Main: Node\n    node Ice: GameObject\n        size = [100.0, 20.0]\n        \
             type = \"static\"\n        body.friction = 0.0\n        body.bounce = 250.0\n    end\nend\n",
        )
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    game.start().unwrap();
    game.frame(DT).unwrap();
    let id = game.world().tree.find_by_name("Ice").unwrap();
    // Out of range in a file is clamped on load.
    assert_eq!(game.world().physics.material(id), Some((0.0, 1.0)));
}
