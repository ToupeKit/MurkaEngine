//! Render interpolation of physics objects (`docs/ARCHITECTURE.md` §6.3, §8.3): objects with
//! a body are drawn between their poses before and after the last fixed step, so uneven
//! frame times (no step in one frame, two in the next) still give even motion on screen.
//! Scripts see the real values; teleports are not smeared.

use murka_core::draw::DrawCmd;
use murka_core::{DrawList, Game, GameConfig, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;
/// `move(5, 0)` in every 60 Hz step.
const SPEED: f64 = 300.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

/// A ball without gravity that moves 5 pixels to the right in every fixed step.
const BALL: &str = "class Ball\n    type = dynamic\n    gravity = 0\n    size = 20, 20\n    \
    shape = \"Circle\"\n    func physicsUpdate(dt)\n        move(5, 0)\n    end\nend\n\
    create.class.Ball(\"Ball\", 0, 0)\n";

fn start(extra: &str) -> (Game, BufferSink) {
    let main = format!("{BALL}{extra}");
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    (game, out)
}

/// Where the object named `name` is drawn (its own look).
fn drawn_pos(game: &Game, list: &DrawList, name: &str) -> [f64; 2] {
    let id = game.world().tree.find_by_name(name).unwrap();
    list.items
        .iter()
        .filter(|item| item.node == Some(id))
        .find_map(|item| match item.cmd {
            DrawCmd::Rect { center, .. }
            | DrawCmd::Circle { center, .. }
            | DrawCmd::Sprite { center, .. } => Some([f64::from(center[0]), f64::from(center[1])]),
            _ => None,
        })
        .expect("the object is drawn")
}

/// Where the ball really is (what scripts see).
fn real_x(game: &Game) -> f64 {
    let w = game.world();
    let id = w.tree.find_by_name("Ball").unwrap();
    w.tree.get(id).unwrap().kind.object().unwrap().x
}

/// Runs a frame; returns (drawn x, real x).
fn frame(game: &mut Game, dt: f64) -> (f64, f64) {
    let list = game.frame(dt).unwrap().clone();
    (drawn_pos(game, &list, "Ball")[0], real_x(game))
}

#[track_caller]
fn near(got: f64, want: f64, slack: f64) {
    assert!((got - want).abs() <= slack, "got {got}, want {want}");
}

#[test]
fn drawn_between_the_last_two_steps() {
    let (mut game, _) = start("");
    // A new object is drawn where it was made (no step yet).
    let (drawn, real) = frame(&mut game, 0.0);
    assert_eq!((drawn, real), (0.0, 0.0));
    for _ in 0..10 {
        frame(&mut game, DT);
    }
    // Frames of exactly one step: drawn at the start of the last step (one step behind).
    let (drawn, real) = frame(&mut game, DT);
    near(real, 55.0, 0.01);
    near(drawn, real - 5.0, 0.01);
    // Half a step later (no step): halfway between the last two poses.
    let (drawn, real) = frame(&mut game, DT / 2.0);
    near(game.world().physics.render_alpha(), 0.5, 1e-6);
    near(real, 55.0, 0.01);
    near(drawn, 52.5, 0.01);
    // A quarter more: three quarters of the way.
    let (drawn, _) = frame(&mut game, DT / 4.0);
    near(drawn, 53.75, 0.01);
}

#[test]
fn uneven_frames_give_even_motion() {
    let (mut game, _) = start("");
    frame(&mut game, DT);
    frame(&mut game, DT);
    // Frames measured 15 / 18.4 ms apart (a 60 Hz game on a 120 Hz screen): some frames
    // run no step, the next two.
    let mut drawn = Vec::new();
    let mut real = Vec::new();
    let mut dts = Vec::new();
    for i in 0..60 {
        let dt = if i % 2 == 0 { 0.015 } else { 0.0184 };
        let (d, r) = frame(&mut game, dt);
        drawn.push(d);
        real.push(r);
        dts.push(dt);
    }
    let steps_of = |xs: &[f64]| -> Vec<f64> { xs.windows(2).map(|w| w[1] - w[0]).collect() };
    let real_steps = steps_of(&real);
    let drawn_steps = steps_of(&drawn);
    // The real positions jump: frames without a step and frames with two.
    assert!(real_steps.iter().any(|&d| d.abs() < 1e-6));
    assert!(real_steps.iter().any(|&d| d > 9.0));
    // The drawn ones move forward every frame, as far as the frame's time.
    for (i, &d) in drawn_steps.iter().enumerate() {
        assert!(d > 0.0, "frame {i} does not move forward: {d}");
        near(d, SPEED * dts[i + 1], 0.05);
    }
    let max = drawn_steps.iter().cloned().fold(f64::MIN, f64::max);
    let min = drawn_steps.iter().cloned().fold(f64::MAX, f64::min);
    // The only unevenness left is that of the measured frame times (18.4 / 15).
    assert!(max / min < 1.25, "uneven: {min}..{max}");
}

#[test]
fn kinematic_moves_are_interpolated() {
    let (mut game, _) = start(
        "create.Square(\"Lift\", 0, 300, 40, 40).type = kinematic\n\
         Lift.body.shape = \"box\"\n\
         func physicsUpdate(dt)\n    Lift.move(0, -3)\nend\n",
    );
    let mut y_of = |dt: f64| {
        let list = game.frame(dt).unwrap().clone();
        drawn_pos(&game, &list, "Lift")[1]
    };
    for _ in 0..5 {
        y_of(DT);
    }
    let at_step = y_of(DT);
    let half = y_of(DT / 2.0);
    near(half - at_step, -1.5, 0.01);
}

#[test]
fn teleports_are_not_smeared() {
    // The scene script puts the ball back at -200 in the update of frame 10.
    let (mut game, _) = start(
        "var n = 0\nfunc update(dt)\n    n += 1\n    if n == 10 then\n        \
         Ball.x = -200\n    end\nend\n",
    );
    for _ in 0..9 {
        frame(&mut game, DT);
    }
    let (drawn, real) = frame(&mut game, DT);
    assert_eq!((drawn, real), (-200.0, -200.0));
    // No step: still drawn exactly where it was put.
    let (drawn, _) = frame(&mut game, DT / 2.0);
    assert_eq!(drawn, -200.0);
    // The next steps start from there: never between the old place and the new one.
    for _ in 0..5 {
        let (drawn, real) = frame(&mut game, DT * 0.7);
        assert!(
            (-200.0..=real).contains(&drawn),
            "drawn {drawn}, real {real}"
        );
    }
}

#[test]
fn teleport_in_physics_update_starts_the_step_there() {
    let (mut game, _) = start(
        "var n = 0\nfunc physicsUpdate(dt)\n    n += 1\n    if n == 10 then\n        \
         Ball.x = 1000\n    end\nend\n",
    );
    for _ in 0..9 {
        frame(&mut game, DT);
    }
    // Step 10 starts at 1000 and moves to 1005: drawn between them, not from 45.
    let (drawn, real) = frame(&mut game, DT);
    near(real, 1005.0, 0.01);
    near(drawn, 1000.0, 0.01);
    let (drawn, _) = frame(&mut game, DT / 2.0);
    near(drawn, 1002.5, 0.01);
}

#[test]
fn paused_objects_stand_still_where_they_are() {
    // Any key toggles `game.paused`.
    let (mut game, _) = start(
        "func input(event)\n    if event.type == \"key\" then\n        \
         game.paused = not game.paused\n    end\nend\n",
    );
    for _ in 0..5 {
        frame(&mut game, DT);
    }
    frame(&mut game, DT / 2.0);
    game.key("p");
    // While paused the accumulator still runs (for `hold`); the ball must not wobble.
    let (first, real) = frame(&mut game, DT * 0.3);
    assert!(game.world().game.paused);
    // Drawn where it really is (the draw list keeps 32-bit floats).
    near(first, real, 1e-4);
    for _ in 0..7 {
        let (drawn, r) = frame(&mut game, DT * 0.3);
        assert_eq!((drawn, r), (first, real));
    }
    game.key("p");
    // Resumes from where it stood, then moves on.
    let (drawn, _) = frame(&mut game, 0.0);
    assert!(!game.world().game.paused);
    assert_eq!(drawn, first);
    let (drawn, _) = frame(&mut game, DT);
    assert!(drawn >= first);
}

#[test]
fn scripts_see_the_real_values() {
    let (mut game, out) = start("func update(dt)\n    print(Ball.x)\nend\n");
    for _ in 0..3 {
        frame(&mut game, DT);
    }
    out.take();
    let (drawn, real) = frame(&mut game, DT / 2.0);
    assert!(drawn < real);
    let printed: f64 = out.take().trim().parse().unwrap();
    near(printed, real, 1e-9);
}

#[test]
fn the_camera_follows_where_the_object_is_drawn() {
    let (mut game, _) = start("camera.follow(\"Ball\")\n");
    frame(&mut game, DT);
    for i in 0..30 {
        let dt = if i % 2 == 0 { 0.015 } else { 0.0184 };
        let list = game.frame(dt).unwrap().clone();
        let (ball, cam) = (drawn_pos(&game, &list, "Ball")[0], f64::from(list.camera.x));
        // The ball stays in the middle of the screen (no shaking against the camera).
        near(ball, cam, 0.01);
    }
}
