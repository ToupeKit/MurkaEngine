//! M10 adversarial tests (tester): platformer basics, run-time changes, collisions, kinematic
//! lifts, pause/time, bad values, determinism and hints. Written from a beginner's point of view.

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

fn open(main: &str) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file(
            "other.murka",
            "create.Square(\"OtherBox\", 0, 0, 10, 10).type = dynamic\nprint(\"other\")\n",
        )
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

/// Runs `frames` frames; `Err` is the rendered script error.
fn try_run(main: &str, frames: usize) -> Result<(Game, String), String> {
    let (mut game, out) = open(main);
    let render = |e: GameError| match e {
        GameError::Script(t) | GameError::Compile(t) => t,
        e => e.render(),
    };
    game.start().map_err(render)?;
    for _ in 0..frames {
        game.frame(DT).map_err(render)?;
    }
    game.vm().flush_output();
    Ok((game, out.contents()))
}

fn run(main: &str, frames: usize) -> (Game, String) {
    try_run(main, frames).unwrap_or_else(|e| panic!("unexpected error:\n{e}"))
}

fn error_of(main: &str) -> String {
    match try_run(main, 10) {
        Err(e) => e,
        Ok(_) => panic!("expected an error for {main:?}"),
    }
}

fn pose(game: &Game, name: &str) -> (f64, f64, f64) {
    let w = game.world();
    let id = w.tree.find_by_name(name).expect(name);
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    (o.x, o.y, o.rotation)
}

fn nums(out: &str) -> Vec<f64> {
    out.split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect()
}

const FLOOR_AND_BOX: &str = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"Box\", 0, 100, 40, 40)\n\
b.type = dynamic\n";

// ---------------------------------------------------------------- platformer basics

#[test]
fn box_rests_without_jitter_or_sinking() {
    // After landing, y must stay constant (to 0.05 px) for a long time.
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\nvar lo = 1000\nvar hi = -1000\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps > 150 then\n\
                 if Box.y < lo then lo = Box.y end\n\
                 if Box.y > hi then hi = Box.y end\n\
             end\n\
             if steps == 1200 then print(lo, hi) end\n\
         end\n"
    );
    let (_, out) = run(&src, 1200);
    let v = nums(&out);
    assert!(v[1] - v[0] < 0.05, "jitter: {out}");
    assert!((v[0] + 70.0).abs() < 1.0, "sunk or floating: {out}");
}

#[test]
fn is_grounded_right_after_jump_call_is_false_next_step() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 120 then\n\
                 print(\"before\", Box.isGrounded)\n\
                 Box.jump(400)\n\
             end\n\
             if steps == 125 then print(\"after\", Box.isGrounded) end\n\
         end\n"
    );
    let (_, out) = run(&src, 130);
    assert_eq!(out, "before true\nafter false\n");
}

#[test]
fn jump_zero_and_negative_do_not_crash() {
    let src = format!("{FLOOR_AND_BOX}func ready()\n Box.jump(0)\n Box.jump(-300)\nend\n");
    let (g, _) = run(&src, 120);
    let (_, y, _) = pose(&g, "Box");
    assert!(y.is_finite() && y > -100.0, "y = {y}");
}

#[test]
fn walking_into_a_wall_with_move_does_not_pass_or_stick_in_the_air() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         create.Square(\"Wall\", 150, 0, 20, 400).type = static\n\
         Box.body.canRotate = false\n\
         var s = 0\nfunc physicsUpdate(dt)\n s += 1\n if s > 90 then Box.move(20, 0) end\nend\n"
    );
    let (g, _) = run(&src, 300);
    let (x, y, _) = pose(&g, "Box");
    assert!(x < 125.0, "went into the wall: x = {x}");
    assert!((y + 70.0).abs() < 2.0, "y = {y}");
}

#[test]
fn bug_player_pressed_into_a_wall_in_the_air_sticks_to_it() {
    // A beginner holds "right" while jumping next to a wall: the player must slide down.
    let src = format!(
        "{FLOOR_AND_BOX}\
         create.Square(\"Wall\", 100, 0, 20, 600).type = static\n\
         Box.body.canRotate = false\n\
         func physicsUpdate(dt)\n Box.move(5, 0)\nend\n"
    );
    let (g, _) = run(&src, 300);
    let (_, y, _) = pose(&g, "Box");
    assert!(
        (y + 70.0).abs() < 3.0,
        "stuck to the wall in the air at y = {y} (floor rest is -70)"
    );
}

#[test]
fn fast_fall_does_not_tunnel_through_a_thin_floor() {
    let src = "\
create.Square(\"Floor\", 0, 0, 400, 4).type = static\n\
var b = create.Square(\"Box\", 0, 3000, 20, 20)\nb.type = dynamic\n\
game.gravity = 2000\n";
    let (g, _) = run(src, 400);
    let (_, y, _) = pose(&g, "Box");
    assert!(y > -5.0, "tunneled: y = {y}");
}

// ---------------------------------------------------------------- run-time changes

#[test]
fn type_dynamic_static_dynamic_at_run_time() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 10 then Box.type = static end\n\
             if steps == 11 then print(\"y11\", Box.y) end\n\
             if steps == 40 then print(\"y40\", Box.y) end\n\
             if steps == 41 then Box.type = dynamic end\n\
             if steps == 300 then print(\"end\", Box.y) end\n\
         end\n"
    );
    let (_, out) = run(&src, 300);
    let v = nums(&out);
    // frozen while static
    assert!((v[0] - v[1]).abs() < 0.001, "{out}");
    assert!(v[2] < v[1] && (v[2] + 70.0).abs() < 1.0, "{out}");
}

#[test]
fn type_nil_removes_the_body_and_object_stays() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 5 then Box.type = nil end\n\
             if steps == 60 then print(Box.y, Box.isGrounded) end\n\
         end\n"
    );
    let (_, out) = run(&src, 60);
    assert!(out.ends_with("false\n"), "{out}");
    assert!(nums(&out)[0] > 0.0, "{out}");
}

#[test]
fn teleport_x_y_xy_rotation_on_dynamic_body() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 120 then Box.x = 100 end\n\
             if steps == 121 then print(\"x\", Box.x) end\n\
             if steps == 130 then Box.xy = -100, 300 end\n\
             if steps == 131 then print(\"xy\", Box.x, Box.y) end\n\
             if steps == 200 then Box.rotation = 45 end\n\
             if steps == 201 then print(\"rot\", Box.rotation) end\n\
             if steps == 300 then print(\"fin\", Box.x) end\n\
         end\n"
    );
    let (_, out) = run(&src, 300);
    let lines: Vec<&str> = out.lines().collect();
    assert!((nums(lines[0])[0] - 100.0).abs() < 1.0, "{out}");
    let v = nums(lines[1]);
    assert!((v[0] + 100.0).abs() < 1.0 && v[1] > 250.0, "{out}");
    let r = nums(lines[2])[0];
    assert!((r - 45.0).abs() < 2.0, "{out}");
}

#[test]
fn size_change_on_a_resting_box_rebuilds_the_shape() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 120 then Box.size = 40, 100 end\n\
             if steps == 300 then print(Box.y) end\n\
         end\n"
    );
    let (_, out) = run(&src, 300);
    // floor top -90, half height 50 => -40
    assert!((nums(&out)[0] + 40.0).abs() < 2.0, "{out}");
}

#[test]
fn scale_change_rebuilds_the_shape_and_negative_scale_does_not_crash() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 100 then Box.scale = 2 end\n\
             if steps == 200 then print(Box.y) end\n\
             if steps == 210 then Box.scale = -1 end\n\
             if steps == 300 then print(Box.y) end\n\
         end\n"
    );
    let r = try_run(&src, 300);
    let (_, out) = r.unwrap_or_else(|e| panic!("negative scale on a body: {e}"));
    let v = nums(&out);
    assert!((v[0] + 50.0).abs() < 2.0, "scale 2 => half 40: {out}");
    assert!(v[1].is_finite(), "{out}");
}

#[test]
fn size_smooth_and_x_smooth_on_bodies() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         Box.body.canRotate = false\n\
         Box.size.smooth = 80, 80, 1\n\
         Box.x.smooth = 100, 1\n\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 240 then print(Box.x, Box.y) end\n\
         end\n"
    );
    let (_, out) = run(&src, 240);
    let v = nums(&out);
    assert!((v[0] - 100.0).abs() < 3.0, "x smooth: {out}");
    assert!(
        (v[1] + 50.0).abs() < 3.0,
        "y after growth (half 40 on floor top -90): {out}"
    );
}

#[test]
fn rounding_to_capsule_and_circle_rolls() {
    let src = "\
create.Square(\"Slope\", 0, -100, 600, 20).type = static\n\
Slope.rotation = -10\n\
var b = create.Square(\"B\", -100, 50, 40, 40)\nb.type = dynamic\nb.rounding = 20\n\
var c = create.Circle(\"C\", 100, 60, 20)\nc.type = dynamic\n";
    let (g, _) = run(src, 240);
    let (bx, _, _) = pose(&g, "B");
    let (cx, _, cr) = pose(&g, "C");
    assert!(bx.is_finite() && cx.is_finite());
    // A circle on a slope tilted 10 degrees clockwise (rotation -10 => ?) rolls, so it must
    // have turned.
    assert!(cr.abs() > 5.0, "the circle did not roll: rotation {cr}");
}

#[test]
fn can_rotate_false_keeps_rotation_zero_after_collisions() {
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"B\", 0, 100, 40, 40)\nb.type = dynamic\nb.body.canRotate = false\n\
var c = create.Square(\"C\", 15, 300, 40, 40)\nc.type = dynamic\n";
    let (g, _) = run(src, 300);
    let (_, _, r) = pose(&g, "B");
    assert_eq!(r, 0.0);
}

#[test]
fn can_rotate_toggled_at_run_time() {
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
var b = create.Square(\"B\", 0, 100, 40, 40)\nb.type = dynamic\nb.body.canRotate = false\n\
var steps = 0\n\
func physicsUpdate(dt)\n steps += 1\n if steps == 60 then B.body.canRotate = true end\nend\n";
    let (g, _) = run(src, 200);
    let (x, y, _) = pose(&g, "B");
    assert!(x.is_finite() && y.is_finite());
}

// ---------------------------------------------------------------- collisions

#[test]
fn collision_handler_for_unknown_names_is_harmless() {
    let src =
        format!("{FLOOR_AND_BOX}func collision(\"Nobody\", \"Ghost\")\n print(\"never\")\nend\n");
    let (_, out) = run(&src, 200);
    assert_eq!(out, "");
}

#[test]
fn both_bodies_destroyed_in_a_handler() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         func collision(\"Box\", \"Floor\")\n\
             print(\"hit\")\n\
             destroy.object(event.object)\n\
             destroy.object(event.other)\n\
         end\n"
    );
    let (g, out) = run(&src, 200);
    assert_eq!(out, "hit\n");
    assert_eq!(g.world().physics.body_count(), 0);
}

#[test]
fn create_inside_a_collision_handler_makes_a_working_body() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var made = false\n\
         func collision(\"Box\", \"Floor\")\n\
             if not made then\n\
                 made = true\n\
                 var n = create.Square(\"Spawn\", 100, 200, 20, 20)\n\
                 n.type = dynamic\n\
             end\n\
         end\n"
    );
    let (g, _) = run(&src, 300);
    let (_, y, _) = pose(&g, "Spawn");
    assert!(y < -60.0 && y > -90.0, "spawned body y = {y}");
}

#[test]
fn scene_switch_inside_a_collision_handler() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         func collision(\"Box\", \"Floor\")\n scene.switch(\"Other\")\nend\n"
    );
    let (g, out) = run(&src, 300);
    assert_eq!(out, "other\n");
    assert_eq!(g.world().physics.body_count(), 1);
}

#[test]
fn wait_inside_a_collision_handler_resumes() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         func collision(\"Box\", \"Floor\")\n print(\"a\")\n wait(0.5)\n print(\"b\")\nend\n"
    );
    let (_, out) = run(&src, 200);
    assert_eq!(out, "a\nb\n");
}

#[test]
fn wait_in_handler_then_the_object_is_destroyed_meanwhile() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         func collision(\"Box\", \"Floor\")\n\
             wait(0.2)\n\
             print(\"alive\", Box.y)\n\
         end\n\
         var steps = 0\n\
         func update(dt)\n steps += 1\n if steps == 150 then destroy.object(Box) end\nend\n"
    );
    // Either prints or errors cleanly; must not panic.
    let _ = try_run(&src, 250);
}

#[test]
fn class_collision_with_a_subclass() {
    let src = "\
class Enemy\n type = dynamic\n size = 20, 20\nend\n\
class Boss extends Enemy\nend\n\
create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
create.class.Boss(\"Big\", 0, 0)\n\
func collision.class(\"Floor\", \"Enemy\")\n print(\"enemy hit\", event.other.name)\nend\n\
func collision.class(\"Enemy\", \"GameObject\")\n print(\"generic\")\nend\n";
    let r = try_run(src, 200);
    match r {
        Ok((_, out)) => assert!(
            out.contains("enemy hit Big") || out.contains("generic"),
            "{out}"
        ),
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn collision_class_handler_with_subclass_fires() {
    let src = "\
class Enemy\n type = dynamic\n size = 20, 20\nend\n\
class Boss extends Enemy\nend\n\
var f = create.Square(\"Floor\", 0, -100, 400, 20)\nf.type = static\n\
create.class.Boss(\"Big\", 0, 0)\n\
func collision.class(\"Enemy\", \"GameObject\")\n print(\"fired\")\nend\n";
    let (_, out) = run(src, 200);
    assert_eq!(out, "fired\n", "a Boss is an Enemy");
}

#[test]
fn five_hundred_bodies_pile_up() {
    let src = "\
create.Square(\"Floor\", 0, -300, 800, 20).type = static\n\
create.Square(\"WL\", -400, 0, 20, 700).type = static\n\
create.Square(\"WR\", 400, 0, 20, 700).type = static\n\
for i in range(500) do\n\
    var b = create.Square(\"P\", -300 + (i % 30) * 20, -250 + (i / 30) * 22, 16, 16)\n\
    b.type = dynamic\n\
end\n\
func collision(\"P\", \"P\")\nend\n";
    let t = std::time::Instant::now();
    let (g, _) = run(src, 240);
    assert_eq!(g.world().physics.body_count(), 503);
    assert!(t.elapsed().as_secs() < 30, "too slow: {:?}", t.elapsed());
}

// ---------------------------------------------------------------- kinematic

#[test]
fn kinematic_lift_carries_a_player_up() {
    let src = "\
create.Square(\"Floor\", 0, -200, 800, 20).type = static\n\
var l = create.Square(\"Lift\", 0, -150, 120, 20)\nl.type = kinematic\nl.body.shape = \"box\"\n\
var p = create.Square(\"P\", 0, -110, 30, 40)\np.type = dynamic\n\
var steps = 0\n\
func physicsUpdate(dt)\n steps += 1\n Lift.move(0, 2)\nend\n";
    let (g, _) = run(src, 120);
    let (_, py, _) = pose(&g, "P");
    let (_, ly, _) = pose(&g, "Lift");
    assert!(ly > -150.0 + 100.0, "lift y = {ly}");
    assert!(py > ly, "player fell off: p {py}, lift {ly}");
    assert!(
        (py - ly - 30.0).abs() < 3.0,
        "player not riding: p {py}, lift {ly}"
    );
}

#[test]
fn kinematic_move_into_a_wall_stops() {
    let src = "\
var l = create.Square(\"Lift\", 0, 0, 40, 40)\nl.type = kinematic\nl.body.shape = \"box\"\n\
create.Square(\"Wall\", 200, 0, 20, 200).type = static\n\
var d = create.Square(\"D\", 150, 0, 4, 4)\nd.type = dynamic\nd.gravity = 0\n\
func physicsUpdate(dt)\n Lift.move(5, 0)\nend\n";
    let (g, _) = run(src, 200);
    let (x, _, _) = pose(&g, "Lift");
    assert!(x < 200.0 && x.is_finite(), "x = {x}");
}

#[test]
fn kinematic_body_shape_circle_and_nil() {
    let src = "\
var l = create.Square(\"K\", 0, 0, 40, 40)\nl.type = kinematic\nl.body.shape = \"circle\"\n\
var steps = 0\nfunc physicsUpdate(dt)\n steps += 1\n if steps == 5 then K.body.shape = nil end\n\
 if steps == 10 then K.body.shape = \"auto\" end\nend\n";
    run(src, 30);
}

// ---------------------------------------------------------------- pause / time / gravity

#[test]
fn time_scale_values_are_safe() {
    for ts in ["0", "0.5", "2", "100", "-1", "0.0001"] {
        let src = format!("{FLOOR_AND_BOX}game.timeScale = {ts}\n");
        let r = try_run(&src, 120);
        if let Ok((g, _)) = &r {
            let (_, y, _) = pose(g, "Box");
            assert!(y.is_finite(), "timeScale {ts}: y = {y}");
        }
        // an error for a negative value is fine; a panic is not (it would abort the test).
    }
}

#[test]
fn time_scale_zero_freezes_and_half_is_slower() {
    let mk = |ts: &str| {
        let src = format!("{FLOOR_AND_BOX}game.timeScale = {ts}\n");
        let (g, _) = run(&src, 30);
        pose(&g, "Box").1
    };
    let (y0, yh, y1, y2) = (mk("0"), mk("0.5"), mk("1"), mk("2"));
    assert_eq!(y0, 100.0);
    assert!(y0 > yh && yh > y1 && y1 > y2, "{y0} {yh} {y1} {y2}");
}

#[test]
fn game_gravity_zero_negative_and_huge() {
    for g in ["0", "-100", "100000", "1e30"] {
        let src = format!("{FLOOR_AND_BOX}game.gravity = {g}\n");
        let r = try_run(&src, 120);
        match r {
            Ok((game, _)) => {
                let (x, y, _) = pose(&game, "Box");
                assert!(x.is_finite() && y.is_finite(), "gravity {g}: {x} {y}");
            }
            Err(e) => eprintln!("gravity {g}: error {e}"),
        }
    }
    let (game, _) = run(&format!("{FLOOR_AND_BOX}game.gravity = 0\n"), 60);
    assert_eq!(
        pose(&game, "Box").1,
        100.0,
        "gravity 0 must hold the box still"
    );
    let (game, _) = run(
        "var b = create.Square(\"B\", 0, 0, 10, 10)\nb.type = dynamic\ngame.gravity = -100\n",
        60,
    );
    assert!(pose(&game, "B").1 > 50.0, "negative gravity must lift");
}

#[test]
fn per_object_gravity() {
    let src = "\
var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = dynamic\na.gravity = 0\n\
var b = create.Square(\"B\", 50, 0, 10, 10)\nb.type = dynamic\nb.gravity = 200\n\
var c = create.Square(\"C\", 100, 0, 10, 10)\nc.type = dynamic\n";
    let (g, _) = run(src, 30);
    let (ya, yb, yc) = (pose(&g, "A").1, pose(&g, "B").1, pose(&g, "C").1);
    assert_eq!(ya, 0.0);
    assert!(yb < yc && yc < 0.0, "{yb} {yc}");
}

#[test]
fn per_object_gravity_negative_and_nan() {
    let src = "\
var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = dynamic\na.gravity = -100\n";
    let r = try_run(src, 30);
    if let Ok((g, _)) = r {
        assert!(pose(&g, "A").1 > 0.0);
    }
    let e = error_of("var a = create.Square(\"A\", 0, 0, 10, 10)\na.gravity = \"x\"\n");
    assert!(e.contains("gravity"), "{e}");
}

#[test]
fn game_paused_stops_everything_and_a_button_resumes() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         create.Square(\"Resume\", 300, 250, 50, 50)\n\
         func pressed(\"Resume\")\n game.paused = false\nend\n\
         game.paused = true\n"
    );
    let (mut g, _) = run(&src, 60);
    assert_eq!(pose(&g, "Box").1, 100.0, "paused game moved");
    g.tap("Resume");
    for _ in 0..30 {
        g.frame(DT).unwrap();
    }
    assert!(pose(&g, "Box").1 < 100.0, "did not resume");
}

// ---------------------------------------------------------------- bad values

#[test]
fn nan_and_inf_positions_and_sizes_do_not_abort() {
    let cases = [
        "b.x = 0/0",
        "b.y = 1/0",
        "b.xy = 1/0, -1/0",
        "b.size = 0/0, 10",
        "b.size = 1/0, 1/0",
        "b.size = 0, 0",
        "b.size = -10, 10",
        "b.scale = 0",
        "b.scale = -2",
        "b.scale = 1/0",
        "b.rotation = 1/0",
        "b.rounding = 0/0",
        "b.rounding = -5",
        "b.x = 1e300",
        "b.x = 1e38",
        "b.size = 1e30, 1e30",
        "b.gravity = 1/0",
        "b.move(1/0, 0)",
        "b.move(0/0, 0/0)",
        "b.jump(1/0)",
        "b.jump(0/0)",
        "b.jump(1e300)",
    ];
    for c in cases {
        let src = format!(
            "create.Square(\"Floor\", 0, -100, 400, 20).type = static\n\
             var b = create.Square(\"B\", 0, 100, 40, 40)\nb.type = dynamic\n\
             var steps = 0\n\
             func physicsUpdate(dt)\n steps += 1\n if steps == 5 then {c} end\nend\n"
        );
        match try_run(&src, 60) {
            Ok((g, _)) => {
                let (x, y, r) = pose(&g, "B");
                assert!(
                    x.is_finite() && y.is_finite() && r.is_finite(),
                    "{c}: pose {x} {y} {r}"
                );
            }
            Err(e) => eprintln!("[{c}] -> error: {}", e.lines().next().unwrap_or("")),
        }
    }
}

#[test]
fn create_with_nan_and_zero_size_bodies() {
    for args in [
        "0, 0, 0, 0",
        "0, 0, 1/0, 1/0",
        "0/0, 0/0, 10, 10",
        "0, 0, -5, -5",
        "0, 0, 1e30, 1e30",
    ] {
        let src = format!(
            "var b = create.Square(\"B\", {args})\nb.type = dynamic\nvar s = create.Square(\"S\", 0, -50, 100, 10)\ns.type = static\n"
        );
        if let Ok((g, _)) = try_run(&src, 60) {
            let (x, y, _) = pose(&g, "B");
            assert!(x.is_finite() && y.is_finite(), "{args}");
        }
    }
}

#[test]
fn circle_with_zero_and_negative_radius() {
    for r in ["0", "-5", "0.001"] {
        let src = format!("var c = create.Circle(\"C\", 0, 0, {r})\nc.type = dynamic\n");
        let _ = try_run(&src, 30);
    }
}

#[test]
fn destroy_during_physics_update_and_destroy_all() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func physicsUpdate(dt)\n\
             steps += 1\n\
             if steps == 100 then destroy.object(Box) end\n\
             if steps == 101 then print(Floor.isTouching(\"Box\")) end\n\
         end\n"
    );
    let (g, _) = run(&src, 150);
    assert_eq!(g.world().physics.body_count(), 1);
    let (g, _) = run(&format!("{FLOOR_AND_BOX}destroy.all\n"), 5);
    assert_eq!(g.world().physics.body_count(), 0);
}

#[test]
fn destroy_all_inside_a_collision_handler() {
    let src = format!("{FLOOR_AND_BOX}func collision(\"Box\", \"Floor\")\n destroy.all\nend\n");
    let (g, _) = run(&src, 200);
    assert_eq!(g.world().physics.body_count(), 0);
}

#[test]
fn scene_reload_repeatedly_does_not_leak_bodies() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         var steps = 0\n\
         func update(dt)\n steps += 1\n if steps % 5 == 0 then scene.reload end\nend\n"
    );
    let (g, _) = run(&src, 203);
    assert_eq!(g.world().physics.body_count(), 2);
}

#[test]
fn scene_reload_inside_handler_repeats() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         global n = 0\n\
         func collision(\"Box\", \"Floor\")\n n += 1\n if n < 5 then scene.reload end\n print(\"n\", n)\nend\n"
    );
    let (g, out) = run(&src, 600);
    assert!(out.contains("n 5"), "{out}");
    assert_eq!(g.world().physics.body_count(), 2);
}

#[test]
fn is_touching_on_destroyed_and_unknown() {
    let src = format!("{FLOOR_AND_BOX}\nprint(Box.isTouching(\"Nothing\"))\n");
    let (_, out) = run(&src, 5);
    assert_eq!(out, "false\n");
}

#[test]
fn is_touching_with_a_non_text_argument_is_a_clear_error() {
    let e = error_of(&format!("{FLOOR_AND_BOX}\nprint(Box.isTouching(5))\n"));
    assert!(e.contains("isTouching"), "{e}");
}

#[test]
fn the_same_run_twice_is_identical() {
    let src = "\
create.Square(\"Floor\", 0, -200, 600, 20).type = static\n\
for i in range(20) do\n\
    var b = create.Square(\"B\", (i % 5) * 7, i * 30, 20 + i % 3, 20)\n\
    b.type = dynamic\n\
end\n\
var c = create.Circle(\"C\", 5, 700, 15)\nc.type = dynamic\n\
func physicsUpdate(dt)\n if C.isGrounded then print(\"g\") end\nend\n";
    let snap = |g: &Game| {
        let w = g.world();
        let mut v = vec![];
        for n in ["B", "C"] {
            let _ = w;
            v.push(pose(g, n));
        }
        v
    };
    let (g1, o1) = run(src, 400);
    let (g2, o2) = run(src, 400);
    assert_eq!(snap(&g1), snap(&g2));
    assert_eq!(o1, o2);
}

// ---------------------------------------------------------------- hints

#[test]
fn hints_for_other_engine_names_are_helpful() {
    let cases: [(&str, &[&str]); 8] = [
        ("A.velocity = 5", &["move"]),
        ("A.addForce(0, 5)", &["jump"]),
        ("A.applyImpulse(0, 5)", &["jump"]),
        ("A.rigidbody = 1", &["type"]),
        ("A.isOnFloor", &["isGrounded"]),
        (
            "A.body.shape = \"polygon\"",
            &["auto", "box", "circle", "texture", "collision"],
        ),
        ("A.type = \"kinematicc\"", &["dynamic"]),
        ("A.type = 5", &["type"]),
    ];
    for (line, needles) in cases {
        let e = error_of(&format!(
            "var A = create.Square(\"A\", 0, 0, 10, 10)\n{line}\n"
        ));
        for n in needles {
            assert!(e.contains(n), "[{line}] hint lacks '{n}':\n{e}");
        }
    }
}

#[test]
fn jump_on_static_says_how_to_fix() {
    let e = error_of("var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = static\na.jump(10)\n");
    assert!(e.contains("A.type = dynamic"), "{e}");
}

#[test]
fn jump_and_move_argument_errors_show_usage() {
    for line in [
        "A.jump()",
        "A.jump(\"up\")",
        "A.jump(1, 2)",
        "A.move(1)",
        "A.move(\"a\", 1)",
        "A.move()",
    ] {
        let e = error_of(&format!(
            "var A = create.Square(\"A\", 0, 0, 10, 10)\nA.type = dynamic\n{line}\n"
        ));
        assert!(
            e.contains("usage") || e.contains("A.jump(") || e.contains("A.move("),
            "[{line}]\n{e}"
        );
    }
}

#[test]
fn game_gravity_and_timescale_type_errors() {
    for line in [
        "game.gravity = \"low\"",
        "game.timeScale = \"fast\"",
        "game.paused = 3",
        "game.paused = \"yes\"",
    ] {
        let e = error_of(&format!("{line}\n"));
        assert!(e.contains("game."), "[{line}] {e}");
    }
}

#[test]
fn ground_check_settings() {
    let src = format!(
        "{FLOOR_AND_BOX}\
         Box.groundCheck.distance = 50\n\
         Box.groundCheck.angle = 80\n\
         print(Box.groundCheck.distance, Box.groundCheck.angle)\n"
    );
    let (_, out) = run(&src, 5);
    assert_eq!(nums(&out), vec![50.0, 80.0], "{out}");
}

#[test]
fn ground_check_bad_values() {
    for line in [
        "Box.groundCheck.distance = -5",
        "Box.groundCheck.angle = 400",
        "Box.groundCheck.angle = \"a\"",
        "Box.groundCheck.distance = 0/0",
    ] {
        let r = try_run(&format!("{FLOOR_AND_BOX}{line}\n"), 5);
        eprintln!(
            "[{line}] -> {:?}",
            r.map(|(_, o)| o)
                .map_err(|e| e.lines().next().unwrap_or("").to_string())
        );
    }
}

#[test]
fn doc_examples_run() {
    // §10 style examples from the beginner's view.
    let src = "\
class Player\n\
    type = dynamic\n\
    size = 40, 60\n\
    var speed: float = 200\n\
    func update(dt)\n\
        if touch.pressed then move(speed * dt, 0) end\n\
        if isGrounded then jump(500) end\n\
    end\n\
    func collision(other)\n print(\"touched\", other.name)\nend\n\
end\n\
create.Square(\"Ground\", 0, -200, 800, 20).type = static\n\
create.class.Player(\"Player\", 0, 0)\n\
Player.gravity = 150\nPlayer.body.canRotate = false\nPlayer.body.rounding = 5\n";
    let (_, out) = run(src, 200);
    assert!(out.contains("touched Ground"), "{out}");
}
