//! M8: touch input, the `touch` module, `pressed`/`hold`/`released` from real fingers,
//! `input(event)` and Back (`docs/engine-api.md` §6.8, §7, §22.3). Touches are injected in
//! screen coordinates (`Game::touch_at`: game pixels, origin at the center, y up) unless a
//! test is about surface pixels.

use std::path::PathBuf;

use murka_core::{DirVfs, Game, GameConfig, MemoryVfs, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

fn config() -> GameConfig {
    GameConfig {
        random_seed: Some(1),
        gc_stress: std::env::var_os("MURKA_GC_STRESS").is_some(),
        ..GameConfig::default()
    }
}

struct Run {
    game: Game,
    out: BufferSink,
}

fn start(game: Game) -> Run {
    let mut game = game;
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    if let Err(e) = game.start() {
        panic!("the game did not start: {}", e.render());
    }
    Run { game, out }
}

fn run_with(main: &str, other: &str) -> Run {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap();
    start(Game::open(Box::new(vfs), config()).unwrap())
}

fn run(main: &str) -> Run {
    run_with(main, "")
}

fn fixture(name: &str) -> Run {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name);
    start(Game::open(Box::new(DirVfs::new(dir).unwrap()), config()).unwrap())
}

impl Run {
    /// Runs `n` frames and returns what was printed; panics on an error.
    fn out(&mut self, n: usize) -> String {
        for _ in 0..n {
            if let Err(e) = self.game.frame(DT) {
                panic!(
                    "unexpected error: {}\nprinted: {}",
                    e.render(),
                    self.out.take()
                );
            }
        }
        self.out.take()
    }

    fn err(&mut self, n: usize) -> String {
        for _ in 0..n {
            if let Err(e) = self.game.frame(DT) {
                return e.render();
            }
        }
        panic!("expected an error, printed: {}", self.out.take());
    }

    fn down(&mut self, id: i64, x: f64, y: f64) {
        self.game.touch_at(TouchPhase::Down, id, x, y);
    }
    fn mv(&mut self, id: i64, x: f64, y: f64) {
        self.game.touch_at(TouchPhase::Move, id, x, y);
    }
    fn up(&mut self, id: i64, x: f64, y: f64) {
        self.game.touch_at(TouchPhase::Up, id, x, y);
    }

    fn x_of(&self, name: &str) -> f64 {
        let w = self.game.world();
        let id = w.tree.find_by_name(name).unwrap();
        w.tree.get(id).unwrap().kind.object().unwrap().x
    }
}

fn count(text: &str, line: &str) -> usize {
    text.lines().filter(|l| *l == line).count()
}

/// Handlers that print what happened to the object named `name`.
fn logging(name: &str) -> String {
    format!(
        "func pressed(\"{name}\")\n    print(\"pressed {name}\")\nend\n\
         func hold(\"{name}\")\n    print(\"hold {name}\")\nend\n\
         func released(\"{name}\")\n    print(\"released {name}\")\nend\n"
    )
}

// ---- the user's two-button game ---------------------------------------------------------------

/// The player is a dynamic body (M10): `move` goes through Box2D's 32-bit positions, so
/// positions are equal up to float noise.
#[track_caller]
fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 0.01, "got {got}, want {want}");
}

#[test]
fn two_buttons_move_the_player_while_a_finger_holds_them() {
    let mut r = fixture("two-buttons");
    r.out(1);
    near(r.x_of("Player"), 300.0);
    // InLeft is a 100×100 square at (-300, -100): touch near its corner.
    r.down(0, -340.0, -60.0);
    r.out(10);
    // One `hold` per physics step (60 Hz), 5 pixels each.
    near(r.x_of("Player"), 250.0);
    r.up(0, -340.0, -60.0);
    r.out(5);
    near(r.x_of("Player"), 250.0);
    r.down(3, -150.0, -100.0);
    r.out(4);
    r.up(3, -150.0, -100.0);
    r.out(2);
    near(r.x_of("Player"), 270.0);
    // Between the buttons: nothing.
    r.down(0, -225.0, -100.0);
    r.out(5);
    r.up(0, -225.0, -100.0);
    r.out(1);
    near(r.x_of("Player"), 270.0);
}

#[test]
fn two_buttons_with_two_fingers_at_once() {
    let mut r = fixture("two-buttons");
    r.out(1);
    // Both buttons held: the moves cancel out.
    r.down(0, -300.0, -100.0);
    r.down(1, -150.0, -100.0);
    r.out(6);
    near(r.x_of("Player"), 300.0);
    // The second finger lifts; the first keeps moving the player left.
    r.up(1, -150.0, -100.0);
    r.out(4);
    near(r.x_of("Player"), 280.0);
    r.up(0, -300.0, -100.0);
    r.out(1);
    near(r.x_of("Player"), 280.0);
}

#[test]
fn surface_pixels_go_through_the_stretch_mode() {
    let mut r = fixture("two-buttons");
    // A phone half the design size: InLeft's center (-300, -100) is pixel (30, 370).
    r.game.engine.world.set_surface_size(360, 640);
    r.out(1);
    r.game.touch(TouchPhase::Down, 0, 30.0, 370.0);
    r.out(2);
    near(r.x_of("Player"), 290.0);
    r.game.touch(TouchPhase::Up, 0, 30.0, 370.0);
    r.out(1);
    near(r.x_of("Player"), 290.0);
}

// ---- pressed / hold / released ------------------------------------------------------------------

#[test]
fn pressed_hold_released_from_a_finger() {
    let mut r = run(&format!(
        "create.Square(\"B\", 0, 0, 100, 100)\n{}",
        logging("B")
    ));
    r.out(1);
    r.down(0, 10.0, 10.0);
    let o = r.out(3);
    assert_eq!(o.lines().next(), Some("pressed B"), "{o}");
    assert_eq!(count(&o, "hold B"), 3, "{o}");
    r.up(0, 10.0, 10.0);
    // The release frame runs no hold.
    assert_eq!(r.out(2), "released B\n");
    // A touch beside the object does nothing.
    r.down(0, 60.0, 0.0);
    r.up(0, 60.0, 0.0);
    assert_eq!(r.out(2), "");
}

#[test]
fn event_touch_tells_which_finger() {
    let mut r = run("create.Square(\"B\", 100, 50, 100, 100)\n\
         func pressed(\"B\")\n    print(event.object.name, event.touch.x, event.touch.y, event.touch.id, event.x, event.id)\nend\n\
         func hold(\"B\")\n    print(\"hold\", event.touch.x)\nend\n\
         func released(\"B\")\n    print(\"released\", event.touch.x, event.touch.id)\nend\n");
    r.out(1);
    r.down(7, 120.0, 40.0);
    assert_eq!(r.out(1), "B 120.0 40.0 7 120.0 7\nhold 120.0\n");
    r.mv(7, 110.0, 40.0);
    assert_eq!(r.out(1), "hold 110.0\n");
    r.up(7, 105.0, 41.0);
    assert_eq!(r.out(1), "released 105.0 7\n");
    // Presses injected by name (tests) have no finger.
    let mut r = run(
        "create.Square(\"B\", 0, 0, 10, 10)\nfunc pressed(\"B\")\n    print(event.touch)\nend\n",
    );
    r.game.tap("B");
    assert_eq!(r.out(1), "nil\n");
}

#[test]
fn sliding_off_releases_and_never_presses_again() {
    let mut r = run(&format!(
        "create.Square(\"A\", 0, 0, 100, 100)\ncreate.Square(\"B\", 200, 0, 100, 100)\n{}{}",
        logging("A"),
        logging("B")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed A\nhold A\n");
    // Slides off A onto B: A is released, B is not pressed (one finger, one object).
    r.mv(0, 200.0, 0.0);
    assert_eq!(r.out(3), "released A\n");
    // Back onto A: still nothing until the finger lifts and goes down again.
    r.mv(0, 0.0, 0.0);
    assert_eq!(r.out(2), "");
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "");
    r.down(0, 200.0, 0.0);
    assert_eq!(r.out(1), "pressed B\nhold B\n");
    r.up(0, 200.0, 0.0);
    assert_eq!(r.out(1), "released B\n");
}

#[test]
fn an_object_that_moves_away_under_a_still_finger_is_released() {
    let mut r = run(&format!(
        "create.Square(\"B\", 0, 0, 100, 100)\n{}\n\
         func pressed(\"B\")\n    B.x = 500\nend\n",
        logging("B")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    // The press moved B away: the finger is no longer on it.
    assert_eq!(r.out(2), "pressed B\nreleased B\n");
}

#[test]
fn class_pressed_means_this_object() {
    let mut r = run(
        "class Cube\n    var taps = 0\n    func pressed()\n        taps += 1\n        print(f\"{name} {taps} {event.object.name}\")\n    end\n\
         \n    func released()\n        print(\"up\", name)\n    end\nend\n\
         create.class.Cube(\"C1\", 0, 0)\ncreate.class.Cube(\"C2\", 300, 0)\n",
    );
    r.out(1);
    r.down(0, 300.0, 0.0);
    r.up(0, 300.0, 0.0);
    r.down(1, 0.0, 0.0);
    r.up(1, 0.0, 0.0);
    r.down(1, 10.0, -10.0);
    assert_eq!(r.out(1), "C2 1 C2\nup C2\nC1 1 C1\nup C1\nC1 2 C1\n");
}

#[test]
fn objects_sharing_a_name_each_react() {
    let mut r = run(
        "create.Square(\"Enemy\", -200, 0, 100, 100)\ncreate.Square(\"Enemy\", 200, 0, 100, 100)\n\
         func pressed(\"Enemy\")\n    print(\"hit\", event.object.x)\nend\n",
    );
    r.out(1);
    r.down(0, 200.0, 0.0);
    r.up(0, 200.0, 0.0);
    r.down(0, -200.0, 0.0);
    r.up(0, -200.0, 0.0);
    assert_eq!(r.out(1), "hit 200.0\nhit -200.0\n");
}

#[test]
fn class_handler_for_a_name_runs_for_every_object_of_the_class() {
    let mut r = run(
        "class Watcher\n    func pressed(\"Button\")\n        print(name, \"saw\", event.object.name)\n    end\nend\n\
         create.class.Watcher(\"W1\", 900, 900)\ncreate.class.Watcher(\"W2\", 900, 900)\n\
         create.Square(\"Button\", 0, 0, 50, 50)\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(1), "W1 saw Button\nW2 saw Button\n");
}

// ---- hit testing ------------------------------------------------------------------------------------

#[test]
fn only_the_topmost_object_is_pressed() {
    let mut r = run(&format!(
        "create.Square(\"Old\", 0, 0, 100, 100)\ncreate.Square(\"New\", 20, 0, 100, 100)\n{}{}",
        logging("Old"),
        logging("New")
    ));
    r.out(1);
    r.down(0, 10.0, 0.0);
    assert_eq!(r.out(1), "pressed New\nhold New\n");
    r.up(0, 10.0, 0.0);
    r.out(1);
    // Where only the old one is.
    r.down(0, -40.0, 0.0);
    assert_eq!(r.out(1), "pressed Old\nhold Old\n");
}

#[test]
fn objects_without_press_handlers_do_not_block() {
    let mut r = run(&format!(
        "create.Square(\"Button\", 0, 0, 100, 100)\ncreate.Square(\"Glass\", 0, 0, 400, 400)\n{}",
        logging("Button")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed Button\nhold Button\n");
    // A handler only for `released` still makes an object take touches.
    let mut r = run(&format!(
        "create.Square(\"Button\", 0, 0, 100, 100)\ncreate.Square(\"Glass\", 0, 0, 400, 400)\n{}\
         func released(\"Glass\")\n    print(\"glass\")\nend\n",
        logging("Button")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "glass\n");
}

#[test]
fn fixed_buttons_are_above_world_objects_and_ignore_the_camera() {
    let mut r = run(&format!(
        "create.Square(\"World\", 0, 0, 200, 200)\ncreate.Square(\"Hud\", 0, 0, 100, 100).fixed = true\n\
         create.Square(\"Far\", 1200, 0, 100, 100)\n\
         create.Square(\"Front\", 0, 0, 200, 200)\n{}{}{}{}",
        logging("World"),
        logging("Hud"),
        logging("Far"),
        logging("Front")
    ));
    r.out(1);
    // Hud is older than Front but fixed, so it is on top.
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed Hud\nreleased Hud\n");
    r.down(0, 80.0, 0.0);
    r.up(0, 80.0, 0.0);
    assert_eq!(r.out(1), "pressed Front\nreleased Front\n");
    // The camera moves right: the screen center is world x 1000 now, the Hud stays.
    let mut r2 = run(&format!(
        "create.Square(\"Hud\", 0, 0, 100, 100).fixed = true\n\
         create.Square(\"Far\", 1200, 0, 100, 100)\ncamera.x = 1000\n{}{}",
        logging("Hud"),
        logging("Far")
    ));
    r2.out(1);
    r2.down(0, 0.0, 0.0);
    r2.up(0, 0.0, 0.0);
    r2.down(1, 200.0, 0.0);
    r2.up(1, 200.0, 0.0);
    assert_eq!(
        r2.out(1),
        "pressed Hud\nreleased Hud\npressed Far\nreleased Far\n"
    );
}

#[test]
fn camera_zoom_and_touch_coordinates() {
    let mut r = run("create.Square(\"B\", 100, 0, 20, 20)\ncamera.zoom = 2\n\
         func pressed(\"B\")\n    print(touch.x, touch.y, event.touch.x)\nend\n");
    r.out(1);
    // Screen (200, 0) at zoom 2 is world (100, 0).
    r.down(0, 200.0, 10.0);
    assert_eq!(r.out(1), "100.0 5.0 100.0\n");
}

#[test]
fn rotated_scaled_and_round_objects() {
    let mut r = run(
        "var r = create.Square(\"Bar\", 0, 0, 200, 20)\nr.rotation = 90\n\
         create.Circle(\"Ball\", 400, 0, 50)\n\
         var s = create.Square(\"Big\", -400, 0, 10, 10)\ns.scale = 10\n\
         func pressed(\"Bar\")\n    print(\"bar\")\nend\n\
         func pressed(\"Ball\")\n    print(\"ball\")\nend\n\
         func pressed(\"Big\")\n    print(\"big\")\nend\n",
    );
    r.out(1);
    for (x, y) in [
        (0.0, 80.0),    // along the turned bar: hit
        (80.0, 0.0),    // where the bar was before turning: miss
        (430.0, 30.0),  // inside the circle
        (440.0, 40.0),  // in the circle's square corner: miss
        (-445.0, 45.0), // scale 10 makes 10×10 into 100×100
        (-455.0, 0.0),  // outside
    ] {
        r.down(0, x, y);
        r.up(0, x, y);
    }
    assert_eq!(r.out(1), "bar\nball\nbig\n");
}

#[test]
fn children_of_objects_follow_their_parent() {
    // A child object placed in a scene file moves with its parent.
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n",
        )
        .unwrap()
        .with_file(
            "main.mscn",
            "mscn 1\nnode Main: Node\n    node Ship: GameObject\n        x = 300.0\n        \
             shape = \"Square\"\n        node Gun: GameObject\n            x = 100.0\n            \
             size = [20.0, 20.0]\n            shape = \"Square\"\n        end\n    end\nend\n",
        )
        .unwrap()
        .with_file(
            "main.murka",
            "func pressed(\"Gun\")\n    print(\"gun\")\nend\n",
        )
        .unwrap();
    let mut r = start(Game::open(Box::new(vfs), config()).unwrap());
    r.out(1);
    r.down(0, 400.0, 0.0);
    r.up(0, 400.0, 0.0);
    r.down(0, 100.0, 0.0);
    r.up(0, 100.0, 0.0);
    assert_eq!(r.out(1), "gun\n");
}

// ---- several fingers ----------------------------------------------------------------------------------

#[test]
fn each_finger_works_on_its_own() {
    let mut r = run(&format!(
        "create.Square(\"Left\", -200, 0, 100, 100)\ncreate.Square(\"Right\", 200, 0, 100, 100)\n{}{}",
        logging("Left"),
        logging("Right")
    ));
    r.out(1);
    r.down(0, -200.0, 0.0);
    r.out(1);
    // While Left is held, a second finger presses Right.
    r.down(1, 200.0, 0.0);
    let o = r.out(1);
    assert_eq!(o, "pressed Right\nhold Left\nhold Right\n");
    r.up(0, -200.0, 0.0);
    assert_eq!(r.out(1), "released Left\nhold Right\n");
    r.up(1, 200.0, 0.0);
    assert_eq!(r.out(1), "released Right\n");
}

#[test]
fn two_fingers_on_one_object_hold_it_once_per_step() {
    let mut r = run(&format!(
        "create.Square(\"B\", 0, 0, 200, 200)\n{}",
        logging("B")
    ));
    r.out(1);
    r.down(0, -50.0, 0.0);
    r.down(1, 50.0, 0.0);
    let o = r.out(2);
    assert_eq!(count(&o, "pressed B"), 2, "{o}");
    assert_eq!(count(&o, "hold B"), 2, "{o}");
}

#[test]
fn the_touch_module() {
    let mut r = run(
        "func update(dt)\n    var second = touch[1]\n    var s = \"-\"\n    if second then\n        s = f\"{second.x},{second.y},{second.id}\"\n    end\n    \
         print(touch.pressed, touch.count, touch.x, touch.y, touch.id, s, touch[2])\nend\n",
    );
    // No finger yet: (0, 0), id nil.
    assert_eq!(r.out(1), "false 0 0.0 0.0 nil - nil\n");
    r.down(4, 10.0, 20.0);
    assert_eq!(r.out(1), "true 1 10.0 20.0 4 - nil\n");
    r.down(9, -30.0, 40.0);
    assert_eq!(r.out(1), "true 2 10.0 20.0 4 -30.0,40.0,9 nil\n");
    // The first finger lifts: the second becomes touch[0].
    r.up(4, 11.0, 21.0);
    assert_eq!(r.out(1), "true 1 -30.0 40.0 9 - nil\n");
    // All lifted: touch.x/y stay where the first finger was last.
    r.mv(9, -35.0, 45.0);
    r.up(9, -36.0, 46.0);
    assert_eq!(r.out(1), "false 0 -36.0 46.0 nil - nil\n");
}

#[test]
fn touch_index_errors_and_snapshots() {
    let mut r = run(
        "print(touch[-1], touch[0])\nvar f = nil\nfunc update(dt)\n    if f == nil and touch.pressed then\n        f = touch[0]\n    end\n    if f then\n        print(f.x)\n    end\nend\n",
    );
    assert_eq!(r.out(1), "nil nil\n");
    r.down(0, 5.0, 5.0);
    assert_eq!(r.out(1), "5.0\n");
    // A stored finger is a snapshot of that moment.
    r.mv(0, 50.0, 5.0);
    assert_eq!(r.out(1), "5.0\n");
    let mut r = run("func update(dt)\n    print(touch[\"a\"])\nend\n");
    let e = r.err(1);
    assert!(e.contains("touch[...] needs a whole number"), "{e}");
}

#[test]
fn without_multitouch_the_game_sees_one_finger() {
    let mut r = run(&format!(
        "game.multitouch = false\ncreate.Square(\"A\", -200, 0, 100, 100)\ncreate.Square(\"B\", 200, 0, 100, 100)\n{}{}\
         func update(dt)\n    print(\"count\", touch.count)\nend\n",
        logging("A"),
        logging("B")
    ));
    r.out(1);
    r.down(0, -200.0, 0.0);
    r.down(1, 200.0, 0.0);
    assert_eq!(r.out(1), "pressed A\nhold A\ncount 1\n");
    // The ignored finger's lift is not seen either, even after the first finger lifts.
    r.up(0, -200.0, 0.0);
    r.up(1, 200.0, 0.0);
    assert_eq!(r.out(1), "released A\ncount 0\n");
    // Multitouch is on by default.
    let mut r = run("func update(dt)\n    print(game.multitouch, touch.count)\nend\n");
    r.down(0, 0.0, 0.0);
    r.down(1, 1.0, 1.0);
    assert_eq!(r.out(1), "true 2\n");
}

// ---- pause, scenes, destroy -----------------------------------------------------------------------

#[test]
fn touches_work_while_paused() {
    let mut r = run(&format!(
        "create.Square(\"Resume\", 0, 0, 100, 100)\ngame.paused = true\n{}\
         func update(dt)\n    print(\"update\")\nend\n\
         func released(\"Resume\")\n    game.paused = false\nend\n",
        logging("Resume")
    ));
    assert_eq!(r.out(1), "");
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(2), "pressed Resume\nhold Resume\nhold Resume\n");
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "released Resume\nupdate\n");
}

#[test]
fn a_scene_switch_lets_go_of_objects() {
    let mut r = run_with(
        &format!(
            "create.Square(\"B\", 0, 0, 100, 100)\n{}\nfunc pressed(\"B\")\n    scene.switch(\"Other\")\nend\n",
            logging("B")
        ),
        &format!(
            "create.Square(\"B\", 0, 0, 100, 100)\nprint(\"other\")\n{}",
            logging("B")
        ),
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    // The finger stays down into the new scene but presses nothing there.
    let o = r.out(3);
    assert_eq!(o, "pressed B\nhold B\nother\n");
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "");
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed B\nhold B\n");
}

#[test]
fn destroying_a_held_object_is_safe() {
    let mut r = run(&format!(
        "create.Square(\"B\", 0, 0, 100, 100)\n{}\nfunc pressed(\"B\")\n    destroy.object(\"B\")\nend\n",
        logging("B")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(3), "pressed B\n");
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "");
}

// ---- input(event) and keys ------------------------------------------------------------------------

#[test]
fn input_gets_raw_events() {
    let mut r = run(
        "func input(event)\n    print(event.type, event.x, event.y, event.id, event.key, event.object)\nend\n",
    );
    r.out(1);
    r.down(2, 1.0, 2.0);
    r.mv(2, 3.0, 4.0);
    r.up(2, 5.0, 6.0);
    r.game.key("space");
    assert_eq!(
        r.out(1),
        "down 1.0 2.0 2 nil nil\nmove 3.0 4.0 2 nil nil\nup 5.0 6.0 2 nil nil\nkey nil nil nil space nil\n"
    );
}

#[test]
fn input_in_classes_and_the_scene_in_order() {
    let mut r = run(
        "class Pad\n    func input(event)\n        print(name, event.type)\n    end\nend\n\
         create.class.Pad(\"P1\", 0, 0)\ncreate.class.Pad(\"P2\", 0, 0)\n\
         func input(event)\n    print(\"scene\", event.type)\nend\n",
    );
    r.out(1);
    r.game.key("left");
    assert_eq!(r.out(1), "scene key\nP1 key\nP2 key\n");
}

#[test]
fn input_runs_after_the_press_handlers_and_cannot_wait() {
    let mut r = run(
        "create.Square(\"B\", 0, 0, 100, 100)\nfunc pressed(\"B\")\n    print(\"pressed\")\nend\n\
         func input(event)\n    print(\"input\", event.type)\nend\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed\ninput down\n");
    let mut r = run("func input(event)\n    wait(1)\nend\n");
    r.out(1);
    r.game.key("a");
    let e = r.err(1);
    assert!(e.contains("wait does not work in input(event)"), "{e}");
}

#[test]
fn back_never_closes_the_game_by_itself() {
    // No back(): Back does nothing, with or without input(event).
    let mut r = run("print(\"start\")\n");
    r.out(1);
    r.game.key("back");
    r.out(1);
    assert!(!r.game.exit_requested());
    let mut r = run("func input(event)\n    print(event.type)\nend\n");
    r.game.key("back");
    assert_eq!(r.out(1), "key\n");
    assert!(!r.game.exit_requested());
    // Reading event.key changes nothing either.
    let mut r = run("func input(event)\n    print(event.key)\nend\n");
    r.game.key("back");
    assert_eq!(r.out(1), "back\n");
    assert!(!r.game.exit_requested());
    // Other keys never run back().
    let mut r = run("func back()\n    game.exit\nend\n");
    r.game.key("space");
    r.out(1);
    assert!(!r.game.exit_requested());
}

#[test]
fn back_handler_runs_and_can_exit_or_switch() {
    let mut r = run("func back()\n    game.exit\nend\n");
    r.out(1);
    r.game.key("back");
    r.out(1);
    assert!(r.game.exit_requested());
    let mut r = run_with(
        "func back()\n    scene.switch(\"Other\")\nend\n",
        "print(\"menu\")\n",
    );
    r.game.key("back");
    assert_eq!(r.out(1), "menu\n");
    assert!(!r.game.exit_requested());
    // input(event) runs first, then back(); two Backs run it twice.
    let mut r = run(
        "func input(event)\n    print(\"input\")\nend\nfunc back()\n    print(\"back\")\nend\n",
    );
    r.out(1);
    r.game.key("back");
    r.game.key("back");
    assert_eq!(r.out(1), "input\nback\ninput\nback\n");
}

#[test]
fn back_handler_may_wait() {
    let mut r = run("func back()\n    print(\"bye\")\n    wait(0.5)\n    game.exit\nend\n");
    r.out(1);
    r.game.key("back");
    assert_eq!(r.out(1), "bye\n");
    assert!(!r.game.exit_requested());
    for _ in 0..40 {
        r.out(1);
    }
    assert!(r.game.exit_requested());
}

#[test]
fn back_handler_in_an_imported_file() {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", "import \"menu\"\n")
        .unwrap()
        .with_file("menu.murka", "func back()\n    print(\"menu back\")\nend\n")
        .unwrap()
        .with_file("other.murka", "")
        .unwrap();
    let mut r = start(Game::open(Box::new(vfs), config()).unwrap());
    r.out(1);
    r.game.key("back");
    assert_eq!(r.out(1), "menu back\n");
}

#[test]
fn back_takes_no_name_and_no_arguments() {
    for (script, expect) in [
        (
            "func back(\"Menu\")\n    game.exit\nend\n",
            "back() takes no name: write func back()",
        ),
        (
            "func back(event)\n    game.exit\nend\n",
            "back() takes no arguments: write func back()",
        ),
    ] {
        let vfs = MemoryVfs::new()
            .with_file("project.mproj", MANIFEST)
            .unwrap()
            .with_file("main.murka", script)
            .unwrap()
            .with_file("other.murka", "")
            .unwrap();
        let mut game = Game::open(Box::new(vfs), config()).unwrap();
        let e = game.start().expect_err("must not compile").render();
        assert!(e.contains(expect), "{e}");
    }
}
