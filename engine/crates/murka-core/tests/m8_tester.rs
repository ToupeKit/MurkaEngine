//! M8 tester: adversarial input scenarios (many fingers, odd event orders, hit testing
//! corners, handlers that change the world, keys).

use murka_core::{Game, GameConfig, MemoryVfs, TouchPhase};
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

fn sq(name: &str, x: i32, y: i32, w: i32, h: i32) -> String {
    format!("create.Square(\"{name}\", {x}, {y}, {w}, {h})\n")
}

// ---- finger bookkeeping ---------------------------------------------------------------------

#[test]
fn ten_fingers_on_ten_buttons_and_ids_are_reused() {
    let mut src = String::new();
    for i in 0..10 {
        src += &sq(&format!("B{i}"), i * 100 - 450, 0, 80, 80);
        src += &format!("func pressed(\"B{i}\")\n    print(\"p{i}\", event.touch.id)\nend\n");
        src += &format!("func released(\"B{i}\")\n    print(\"r{i}\")\nend\n");
    }
    src += "func update(dt)\n    if touch.count > 0 then\n        print(\"count\", touch.count)\n    end\nend\n";
    let mut r = run(&src);
    r.out(1);
    for i in 0..10 {
        r.down(i as i64, (i * 100 - 450) as f64, 0.0);
    }
    let o = r.out(1);
    for i in 0..10 {
        assert!(o.contains(&format!("p{i} {i}\n")), "{o}");
    }
    assert!(o.contains("count 10\n"), "{o}");
    // Lift all, reuse id 3 on another button.
    for i in 0..10 {
        r.up(i as i64, (i * 100 - 450) as f64, 0.0);
    }
    let o = r.out(1);
    assert_eq!(
        o.matches("\nr").count() + usize::from(o.starts_with('r')),
        10,
        "{o}"
    );
    r.down(3, 450.0, 0.0);
    r.up(3, 450.0, 0.0);
    assert_eq!(r.out(1), "p9 3\nr9\n");
}

#[test]
fn up_without_down_and_move_without_down_do_nothing() {
    let mut r = run(&format!(
        "{}{}func input(event)\n    print(\"input\", event.type)\nend\n",
        sq("B", 0, 0, 100, 100),
        logging("B")
    ));
    r.out(1);
    r.up(0, 0.0, 0.0);
    r.mv(0, 0.0, 0.0);
    r.mv(5, 1.0, 1.0);
    assert_eq!(r.out(2), "");
    assert!(!r.game.exit_requested());
}

#[test]
fn cancel_mid_hold_releases_once_and_stops_hold() {
    let mut r = run(&format!("{}{}", sq("B", 0, 0, 100, 100), logging("B")));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.out(3);
    r.game.touch_at(TouchPhase::Cancel, 0, 0.0, 0.0);
    let o = r.out(1);
    assert_eq!(count(&o, "released B"), 1, "{o}");
    assert_eq!(count(&o, "hold B"), 0, "{o}");
    // The up that may come later does nothing.
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(2), "");
}

#[test]
fn duplicate_downs_release_in_between() {
    let mut r = run(&format!("{}{}", sq("B", 0, 0, 100, 100), logging("B")));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.down(0, 10.0, 10.0);
    let o = r.out(1);
    assert!(o.starts_with("pressed B\nreleased B\npressed B\n"), "{o}");
}

#[test]
fn tap_in_one_frame_still_presses_and_releases() {
    let mut r = run(&format!("{}{}", sq("B", 0, 0, 100, 100), logging("B")));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed B\nreleased B\n");
    // Several taps in one frame.
    for _ in 0..3 {
        r.down(0, 0.0, 0.0);
        r.up(0, 0.0, 0.0);
    }
    assert_eq!(r.out(1), "pressed B\nreleased B\n".repeat(3));
    // Down, move off, up in one frame.
    r.down(0, 0.0, 0.0);
    r.mv(0, 400.0, 0.0);
    r.up(0, 400.0, 0.0);
    assert_eq!(r.out(1), "pressed B\nreleased B\n");
    // Two fingers, same frame, interleaved.
    r.down(1, 0.0, 0.0);
    r.down(2, 10.0, 0.0);
    r.up(1, 0.0, 0.0);
    r.up(2, 10.0, 0.0);
    assert_eq!(r.out(1), "pressed B\npressed B\nreleased B\nreleased B\n");
}

#[test]
fn touches_outside_the_screen_and_huge_coordinates() {
    let mut r = run(&format!(
        "{}{}func update(dt)\n    print(touch.x, touch.y)\nend\n",
        sq("B", 0, 0, 100, 100),
        logging("B")
    ));
    r.out(1);
    for (x, y) in [
        (1e300, 1e300),
        (-1e308, 5.0),
        (f64::MAX, f64::MAX),
        (1e9, -1e9),
    ] {
        r.down(0, x, y);
        r.up(0, x, y);
        let o = r.out(1);
        assert!(!o.contains("pressed"), "{o}");
    }
    // NaN / infinity from a host (the file parser rejects them, the Game API does not).
    r.down(0, f64::NAN, f64::INFINITY);
    let o = r.out(2);
    assert!(!o.contains("NaN") && !o.contains("inf"), "{o}");
    r.up(0, f64::NAN, f64::NAN);
    r.out(1);
    // Surface NaN.
    r.game.touch(TouchPhase::Down, 1, f64::NAN, f64::NAN);
    r.game
        .touch(TouchPhase::Move, 1, f64::INFINITY, f64::NEG_INFINITY);
    let o = r.out(2);
    assert!(!o.contains("NaN") && !o.contains("inf"), "{o}");
}

#[test]
fn letterbox_bars_press_nothing_and_map_outside() {
    // keep mode in a wide window: the bars are outside the game screen.
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             display = {width: 720, height: 1280, stretch: \"keep\"}\n\
             scenes = {Main: {script: res(\"main.murka\")}}\n",
        )
        .unwrap()
        .with_file(
            "main.murka",
            format!(
                "{}{}func input(event)\n    print(event.type, event.x)\nend\n",
                sq("Wide", 0, 0, 3000, 3000),
                logging("Wide")
            ),
        )
        .unwrap();
    let mut r = start(Game::open(Box::new(vfs), config()).unwrap());
    r.game.engine.world.set_surface_size(1280, 720);
    r.out(1);
    // Bar at the left edge: surface (10, 360).
    r.game.touch(TouchPhase::Down, 0, 10.0, 360.0);
    r.game.touch(TouchPhase::Up, 0, 10.0, 360.0);
    let o = r.out(1);
    println!("bar touch: {o}");
    // Centre of the surface is the game centre.
    r.game.touch(TouchPhase::Down, 0, 640.0, 360.0);
    r.game.touch(TouchPhase::Up, 0, 640.0, 360.0);
    let o2 = r.out(1);
    assert!(o2.contains("pressed Wide"), "{o2}");
    assert!(
        !o.contains("pressed Wide"),
        "touch in the letterbox bar pressed an object: {o}"
    );
}

// ---- hit testing ----------------------------------------------------------------------------

#[test]
fn overlapping_objects_newest_wins_and_children_above_parent() {
    let mut r = run(&format!(
        "{}{}{}{}{}",
        sq("Old", 0, 0, 100, 100),
        sq("New", 0, 0, 100, 100),
        logging("Old"),
        logging("New"),
        ""
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed New\nreleased New\n");
    // New is destroyed in a handler: the next touch reaches Old.
    let mut r = run(&format!(
        "{}{}{}func pressed(\"New\")\n    destroy.object(\"New\")\nend\n{}",
        sq("Old", 0, 0, 100, 100),
        sq("New", 0, 0, 100, 100),
        "",
        logging("Old")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    r.out(2);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "pressed Old\nreleased Old\n");
}

#[test]
fn zero_size_and_alpha_zero_and_negative_size() {
    let mut r = run(&format!(
        "{}{}{}{}{}{}",
        sq("Zero", 0, 0, 0, 0),
        sq("Thin", 200, 0, 0, 100),
        "var inv = create.Square(\"Inv\", -200, 0, 100, 100)\ninv.alpha = 0\n",
        sq("Neg", 400, 0, -100, -100),
        logging("Zero"),
        logging("Thin") + &logging("Inv") + &logging("Neg")
    ));
    r.out(1);
    // Objects without an area (0x0, 0 wide) are invisible: a finger must not press them.
    for (x, y) in [(0.0, 0.0), (200.0, 0.0)] {
        r.down(0, x, y);
        r.up(0, x, y);
        let o = r.out(1);
        assert_eq!(o, "", "zero-area object pressed at {x},{y}");
    }
    r.down(0, -200.0, 0.0);
    r.up(0, -200.0, 0.0);
    assert_eq!(r.out(1), "pressed Inv\nreleased Inv\n");
}

#[test]
fn camera_moves_and_zooms_with_fixed_and_world() {
    let mut r = run(&format!(
        "{}{}camera.x = 300\ncamera.y = 100\ncamera.zoom = 2\n{}{}",
        sq("W", 300, 100, 50, 50),
        "create.Square(\"F\", 100, 100, 50, 50).fixed = true\n",
        logging("W"),
        logging("F")
    ));
    r.out(1);
    // W is at world (300,100) = screen center under the camera.
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    // F is at screen (100,100).
    r.down(1, 100.0, 100.0);
    r.up(1, 100.0, 100.0);
    // Just outside W at zoom 2: half-size 25 world = 50 screen.
    r.down(2, 49.0, 0.0);
    r.up(2, 49.0, 0.0);
    r.down(2, 51.0, 0.0);
    r.up(2, 51.0, 0.0);
    assert_eq!(
        r.out(1),
        "pressed W\nreleased W\npressed F\nreleased F\npressed W\nreleased W\n"
    );
}

#[test]
fn camera_moving_in_the_same_frame_as_touch() {
    // The finger maps with the camera drawn last: one frame of lag is documented.
    let mut r = run(&format!(
        "{}{}func update(dt)\n    camera.x = camera.x + 100\nend\n",
        sq("W", 0, 0, 50, 50),
        logging("W")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let o = r.out(1);
    println!("{o:?}");
}

#[test]
fn rotated_parent_children_and_nested_scale() {
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n",
        )
        .unwrap()
        .with_file(
            "main.mscn",
            "mscn 1\nnode Main: Node\n    node Ship: GameObject\n        rotation = 90.0\n        scale = 2.0\n        shape = \"Square\"\n        size = [10.0, 10.0]\n        node Gun: GameObject\n            x = 100.0\n            size = [20.0, 20.0]\n            shape = \"Square\"\n        end\n    end\nend\n",
        )
        .unwrap()
        .with_file("main.murka", "func pressed(\"Gun\")\n    print(\"gun\")\nend\nfunc pressed(\"Ship\")\n    print(\"ship\")\nend\n")
        .unwrap();
    let mut r = start(Game::open(Box::new(vfs), config()).unwrap());
    r.out(1);
    // Parent rotated 90 clockwise, scale 2: child local (100,0) -> world (0,-200).
    r.down(0, 0.0, -200.0);
    r.up(0, 0.0, -200.0);
    r.down(0, 200.0, 0.0);
    r.up(0, 200.0, 0.0);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "gun\nship\n");
}

// ---- handlers that change the world ----------------------------------------------------------

#[test]
fn handlers_create_destroy_and_move() {
    let mut r = run(&format!(
        "{}func pressed(\"A\")\n    create.Square(\"B\", 0, 0, 100, 100)\nend\n\
         func pressed(\"B\")\n    print(\"B pressed\")\n    A.x = 1000\nend\n\
         func released(\"A\")\n    print(\"A released\")\nend\n\
         func released(\"B\")\n    print(\"B released\")\nend\n",
        sq("A", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(2), "A released\n");
    // Now B exists above A.
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "B pressed\nB released\n");
}

#[test]
fn wait_in_pressed_and_released_is_allowed() {
    let mut r = run(&format!(
        "{}func pressed(\"B\")\n    print(\"p1\")\n    wait(0.05)\n    print(\"p2\")\nend\n\
         func released(\"B\")\n    wait(0.05)\n    print(\"r2\")\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    let o = r.out(10);
    assert_eq!(o, "p1\np2\nr2\n");
}

#[test]
fn wait_fiber_survives_scene_switch_or_is_cancelled() {
    let mut r = run_with(
        &format!(
            "{}func pressed(\"B\")\n    scene.switch(\"Other\")\n    wait(0.05)\n    print(\"after wait\")\nend\n",
            sq("B", 0, 0, 100, 100)
        ),
        "print(\"other\")\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    let o = r.out(10);
    println!("{o:?}");
    assert_eq!(o, "other\n");
}

#[test]
fn destroy_the_pressed_object_in_hold_and_reuse_name() {
    let mut r = run(&format!(
        "{}func hold(\"B\")\n    print(\"hold\")\n    destroy.object(\"B\")\n    create.Square(\"B\", 0, 0, 100, 100)\nend\n\
         func released(\"B\")\n    print(\"released\")\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let o = r.out(3);
    println!("{o:?}");
    r.up(0, 0.0, 0.0);
    let o = r.out(2);
    println!("{o:?}");
}

#[test]
fn error_in_a_handler_stops_the_game_loop_with_an_error() {
    let mut r = run(&format!(
        "{}func pressed(\"B\")\n    var n = nil\n    print(n.x)\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let e = r.err(2);
    assert!(e.contains("nil"), "{e}");
}

#[test]
fn event_fields_in_handlers() {
    let mut r = run(&format!(
        "{}func pressed(\"B\")\n    print(event.object.name, event.touch.x, event.touch.y, event.touch.id, event.x, event.type)\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(7, 10.0, -20.0);
    println!("{}", r.out(1));
}

#[test]
fn hold_with_time_scale_and_pause() {
    let mut r = run(&format!(
        "{}func hold(\"B\")\n    print(\"hold\")\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.out(3), "hold\n".repeat(3));
    let mut r = run(&format!(
        "{}func hold(\"B\")\n    print(\"hold\")\nend\ngame.timeScale = 2\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let o = r.out(10);
    println!("timeScale 2: {} holds in 10 frames", count(&o, "hold"));
    let mut r = run(&format!(
        "{}func hold(\"B\")\n    print(\"hold\")\nend\ngame.timeScale = 0\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let o = r.out(10);
    println!("timeScale 0: {} holds in 10 frames", count(&o, "hold"));
}

#[test]
fn multitouch_toggled_while_down() {
    let mut r = run(&format!(
        "{}{}{}func pressed(\"A\")\n    game.multitouch = false\nend\nfunc update(dt)\n    print(\"c\", touch.count)\nend\n",
        sq("A", -200, 0, 100, 100),
        sq("B", 200, 0, 100, 100),
        logging("A") + &logging("B")
    ));
    r.out(1);
    r.down(0, -200.0, 0.0);
    r.down(1, 200.0, 0.0);
    let o = r.out(1);
    println!("{o}");
    r.up(0, -200.0, 0.0);
    r.up(1, 200.0, 0.0);
    println!("{}", r.out(1));
}

#[test]
fn multitouch_off_then_on_and_ignored_finger_ids() {
    let mut r = run("game.multitouch = false\nfunc update(dt)\n    print(touch.count)\nend\n");
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.down(1, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    // finger 1 still physically down but ignored; finger 0 goes down again.
    r.down(0, 5.0, 5.0);
    assert_eq!(r.out(1), "1\n");
    r.up(0, 5.0, 5.0);
    r.up(1, 5.0, 5.0);
    // Reuse id 1 normally.
    r.down(1, 1.0, 1.0);
    assert_eq!(r.out(1), "1\n");
}

// ---- keys -------------------------------------------------------------------------------------

#[test]
fn all_named_keys_and_unknown_names() {
    let mut names: Vec<String> = ["back", "left", "right", "up", "down", "space", "enter"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    names.extend(('a'..='z').map(|c| c.to_string()));
    names.extend(('0'..='9').map(|c| c.to_string()));
    names.extend(["Back", "SPACE", "", "f1", "ключ", "a b"].map(String::from));
    let mut r = run("func input(event)\n    print(event.key)\nend\n");
    r.out(1);
    for n in &names {
        r.game.key(n);
    }
    let o = r.out(1);
    assert_eq!(o.lines().count(), names.len(), "{o}");
}

#[test]
fn back_variants() {
    // Back read by a class input and an unrelated scene input: informational only.
    let mut r = run(
        "class P\n    func input(event)\n        if event.key == \"back\" then\n            print(\"handled\")\n        end\n    end\nend\ncreate.class.P(\"P\", 0, 0)\nfunc input(event)\n    print(event.type)\nend\n",
    );
    r.out(1);
    r.game.key("back");
    let o = r.out(1);
    assert!(o.contains("handled"), "{o}");
    assert!(!r.game.exit_requested(), "{o}");
    // Back read only on a touch event does not count for a later back? (event.key on a down).
    let mut r = run("func input(event)\n    print(event.key)\nend\n");
    r.game.key("back");
    r.out(1);
    assert!(!r.game.exit_requested());
    // Two backs in one frame, first handled by a read.
    let mut r = run("func input(event)\n    print(event.key)\nend\n");
    r.game.key("back");
    r.game.key("back");
    r.out(1);
    assert!(!r.game.exit_requested());
    // Back while input errors out.
    let mut r = run("func input(event)\n    var n = nil\n    print(n.x)\nend\n");
    r.game.key("back");
    let e = r.err(1);
    println!("{e}");
    // Back with no back(); back while paused: nothing closes the game.
    let mut r = run("game.paused = true\n");
    r.game.key("back");
    r.out(1);
    assert!(!r.game.exit_requested());
}

#[test]
fn touch_module_values_and_odd_indexes() {
    let mut r = run(
        "func update(dt)\n    print(touch[0], touch[1.5], touch[99999999999], touch[true])\nend\n",
    );
    let e = r.err(1);
    println!("{e}");
    let mut r = run(
        "func update(dt)\n    print(touch.count, touch.id, touch.pressed)\n    touch.x = 5\nend\n",
    );
    let e = r.err(1);
    println!("assign: {e}");
}

// ---- second batch: stale state, restart, other scenes' handlers -----------------------------

fn run_continuing(main: &str) -> Run {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", "")
        .unwrap();
    let cfg = GameConfig {
        stop_on_error: false,
        ..config()
    };
    start(Game::open(Box::new(vfs), cfg).unwrap())
}

#[test]
fn game_restart_in_pressed_lets_go_of_the_finger() {
    let mut r = run(&format!(
        "{}{}func pressed(\"B\")\n    game.restart()\nend\n",
        sq("B", 0, 0, 100, 100),
        logging("B")
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    let o = r.out(3);
    println!("after restart: {o:?}");
    r.up(0, 0.0, 0.0);
    let o2 = r.out(1);
    assert!(
        !o2.contains("released"),
        "stale release after restart: {o2:?}"
    );
}

#[test]
fn scene_switch_from_update_while_held_does_not_release_in_the_new_scene() {
    let mut r = run_with(
        &format!(
            "{}{}var n = 0\nfunc update(dt)\n    n = n + 1\n    if n == 3 then\n        scene.switch(\"Other\")\n    end\nend\n",
            sq("B", 0, 0, 100, 100),
            logging("B")
        ),
        &format!("{}{}", sq("B", 0, 0, 100, 100), logging("B")),
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.out(5);
    r.up(0, 0.0, 0.0);
    let o = r.out(2);
    assert_eq!(o, "", "{o:?}");
}

#[test]
fn handlers_of_other_scenes_and_handlerless_objects_do_not_block() {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file(
            "main.murka",
            format!(
                "{}{}{}func pressed(\"Under\")\n    print(\"under\")\nend\n",
                sq("Under", 0, 0, 100, 100),
                sq("Cover", 0, 0, 100, 100),
                sq("Other", 0, 0, 100, 100)
            ),
        )
        .unwrap()
        .with_file("other.murka", "func pressed(\"Cover\")\n    print(\"WRONG\")\nend\nfunc pressed(\"Other\")\n    print(\"WRONG2\")\nend\n")
        .unwrap();
    let mut r = start(Game::open(Box::new(vfs), config()).unwrap());
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "under\n");
}

#[test]
fn touch_state_inside_pressed_for_a_quick_tap() {
    // A tap that is down and up in one frame: what does the pressed handler see?
    let mut r = run(&format!(
        "{}func pressed(\"B\")\n    print(touch.pressed, touch.count, touch.x, event.touch.x)\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 10.0, 0.0);
    r.mv(0, 30.0, 0.0);
    r.up(0, 30.0, 0.0);
    // Print rather than assert: documents the behaviour.
    println!("quick tap sees: {}", r.out(1));
}

#[test]
fn class_and_file_handlers_and_duplicates_all_run() {
    let mut r = run(
        "class K\n    func pressed()\n        print(\"class own\")\n    end\n    func pressed(\"K1\")\n        print(\"class by name\")\n    end\nend\n\
         create.class.K(\"K1\", 0, 0)\n\
         func pressed(\"K1\")\n    print(\"file 1\")\nend\nfunc pressed(\"K1\")\n    print(\"file 2\")\nend\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    println!("{}", r.out(1));
}

#[test]
fn handler_error_with_continue_keeps_other_handlers_and_events_going() {
    let mut r = run_continuing(&format!(
        "{}func pressed(\"B\")\n    var n = nil\n    print(n.x)\nend\nfunc pressed(\"B\")\n    print(\"second\")\nend\n\
         func input(event)\n    print(\"input\", event.type)\nend\nfunc update(dt)\n    print(\"u\")\nend\n",
        sq("B", 0, 0, 100, 100)
    ));
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    let o = r.out(2);
    println!("{o:?} errors={}", r.game.error_count());
    assert!(r.game.error_count() >= 1);
    assert!(o.contains("input up"), "{o:?}");
    assert!(o.contains("u\n"), "{o:?}");
}

#[test]
fn text_objects_take_touches() {
    let mut r = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255, 255, 255), \"hi\")\nfunc pressed(\"T\")\n    print(\"text\")\nend\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    assert_eq!(r.out(1), "text\n");
}

#[test]
fn input_listener_destroys_objects_and_creates_while_events_flow() {
    let mut r = run(
        "class P\n    func input(event)\n        print(name, event.type)\n        if event.type == \"down\" then\n            destroy.object(self)\n        end\n    end\nend\n\
         create.class.P(\"P1\", 0, 0)\ncreate.class.P(\"P2\", 0, 0)\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    let o = r.out(1);
    println!("{o:?}");
}

#[test]
fn queue_overflow_does_not_lose_the_up() {
    // A host that floods moves before a frame (history batches) must not strand a finger.
    let mut r = run(&format!("{}{}", sq("B", 0, 0, 100, 100), logging("B")));
    r.out(1);
    r.down(0, 0.0, 0.0);
    for i in 0..5000 {
        r.mv(0, (i % 10) as f64, 0.0);
    }
    r.up(0, 0.0, 0.0);
    let o = r.out(1);
    assert_eq!(
        count(&o, "released B"),
        1,
        "Up was dropped by the queue cap: touch stays stuck: {}",
        count(&o, "pressed B")
    );
}

#[test]
fn input_is_dropped_never_panics_on_extreme_game_state() {
    let mut r = run(
        "camera.zoom = 0.01\ncamera.x = 1e300\ncamera.y = -1e300\ncreate.Square(\"B\", 0, 0, 100, 100)\nfunc pressed(\"B\")\n    print(touch.x)\nend\n",
    );
    r.out(1);
    r.down(0, 0.0, 0.0);
    r.up(0, 0.0, 0.0);
    println!("{}", r.out(1));
    let mut r = run("camera.zoom = 0.01\nfunc update(dt)\n    print(touch.x, touch.y)\nend\n");
    r.out(1);
    r.down(0, 1e300, 1e300);
    println!("{}", r.out(1));
}
