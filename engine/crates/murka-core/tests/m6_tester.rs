//! Tester M6 (headless): dynamic range clamping of the new properties, the camera's
//! getters, what a scene script sees of `screen.*` and edge cases of `draw.*`.

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;
const PNG_2X2: &[u8] = include_bytes!("../../../tests/projects/scenes/sprites/player.png");

fn open(main: &str, display: &str) -> (Game, BufferSink) {
    open_with(main, display, GameConfig::default())
}

fn open_with(main: &str, display: &str, config: GameConfig) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            format!(
                "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
                 scenes = {{Main: {{script: res(\"main.murka\")}}}}\n{display}\n"
            ),
        )
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("pic.png", PNG_2X2)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

const D100: &str =
    "display = {width: 100, height: 100, stretch: \"expand\", orientation: \"portrait\"}";

fn run(main: &str, n: usize) -> String {
    run_with(main, n, GameConfig::default())
}

/// Like an exported game: out-of-range values are clamped, not errors (engine-api.md §4.3).
fn run_exported(main: &str, n: usize) -> String {
    run_with(
        main,
        n,
        GameConfig {
            stop_on_error: false,
            ..GameConfig::default()
        },
    )
}

fn run_with(main: &str, n: usize, config: GameConfig) -> String {
    let (mut game, out) = open_with(main, D100, config);
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    for _ in 0..n {
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
    out.contents()
}

#[test]
fn dynamic_out_of_range_values_are_clamped() {
    let out = run_exported(
        "var o = create.Square(\"A\", 0, 0, 10, 10)\nvar big = 500\nvar neg = -5\n\
         o.alpha = big\nprint(o.alpha)\no.alpha = neg\nprint(o.alpha)\n\
         o.rounding = neg\nprint(o.rounding)\no.color = big, neg, 5\nprint(o.color)\n\
         camera.zoom = neg\nprint(camera.zoom)\ncamera.smooth = neg\nprint(camera.smooth)\n",
        0,
    );
    assert_eq!(out, "100.0\n0.0\n0.0\nRGB(255, 0, 5)\n0.01\n0.0\n");
}

#[test]
fn draw_with_extreme_arguments_does_not_panic() {
    let out = run(
        "func draw()\n  draw.circle(0, 0, -5, RGB(1, 1, 1))\n  draw.line(0, 0, 1, 1, 0, RGB(1, 1, 1))\n\
         draw.rect(0, 0, -10, -10, RGB(1, 1, 1))\n  draw.rect(0, 0, 1e30, 10, RGB(1, 1, 1))\n\
         draw.circle(0, 0, 1e30, RGB(1, 1, 1))\nend\nprint(\"ok\")\n",
        3,
    );
    assert_eq!(out, "ok\n");
}

#[test]
fn nan_and_infinity_do_not_poison_the_camera() {
    let out = run_exported(
        "var z = 0.0\nvar n = z / z\ncamera.x = n\ncamera.zoom = n\ncamera.offset = n, n\n\
         func update(dt)\n  print(camera.x == camera.x, camera.zoom == camera.zoom)\nend\n",
        1,
    );
    assert_eq!(out, "true true\n", "the camera kept NaN");
}

#[test]
fn scene_script_and_ready_see_the_real_screen_size() {
    // BUG: the scene script and ready() run before the platform reports its surface size.
    // The surface is known before `start` on a real run, so set it first.
    let display =
        "display = {width: 100, height: 200, stretch: \"expand\", orientation: \"portrait\"}";
    let (mut game, out) = open(
        "print(screen.width)\nfunc ready()\n  print(screen.width)\nend\n",
        display,
    );
    game.engine.world.set_surface_size(400, 200);
    game.start().unwrap();
    game.frame(DT).unwrap();
    assert_eq!(out.contents(), "400.0\n400.0\n");
}

#[test]
fn texture_equality_in_scripts() {
    let (mut game, out) = open(
        "var t = load.texture(\"pic.png\")\nvar o = create.Square(\"A\", 0, 0, 10, 10)\no.texture = t\n\
         print(o.texture == t)\nprint(t == load.texture(\"pic.png\"))\n",
        D100,
    );
    game.start().unwrap();
    assert_eq!(out.contents(), "true\ntrue\n");
}

#[test]
fn destroyed_follow_target_and_new_follow_by_name_after_destroy() {
    let main = "var a = create.Square(\"A\", 50, 0, 10, 10)\ncamera.follow(\"A\")\n\
         var n = 0\nfunc update(dt)\n  n += 1\n  if n == 3 then\n    destroy.object(A)\n  end\n\
         if n == 5 then\n    create.Square(\"A\", -70, 0, 10, 10)\n    camera.follow(\"A\")\n  end\n\
         print(camera.x)\nend\n";
    let out = run(main, 8);
    let xs: Vec<&str> = out.lines().collect();
    assert_eq!(xs.len(), 8, "{out}");
    assert_eq!(xs[3], "50.0", "camera must stay where it was: {out}");
    assert_eq!(
        xs[7], "-70.0",
        "a new target of the same name must be followed: {out}"
    );
}

#[test]
fn script_error_kinds_for_view_calls() {
    for (src, needle) in [
        ("camera.follow(\"Nope\")\n", "no object named 'Nope'"),
        (
            "var o = create.Square(\"A\", 0, 0, 1, 1)\no.texture = 5\n",
            "texture needs load.texture",
        ),
        ("screen.width = 5\n", "read-only"),
        ("camera.limit.left = \"x\"\n", "needs a number"),
    ] {
        let (mut game, _) = open(src, D100);
        match game.start() {
            Err(GameError::Script(t)) => assert!(t.contains(needle), "{src}: {t}"),
            other => panic!("{src}: {:?}", other.map(|_| ())),
        }
    }
}
