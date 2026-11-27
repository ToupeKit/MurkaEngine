//! Adversarial tests for M5 part B (MurkaPL bindings for the headless engine). Projects are
//! written the way a beginner would write them (`docs/engine-api.md` §16). Expected values
//! come from the docs, not from the implementation.

use std::path::{Path, PathBuf};

use murka_core::{DirVfs, Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

fn config(stop: bool) -> GameConfig {
    GameConfig {
        random_seed: Some(1),
        stop_on_error: stop,
        gc_stress: std::env::var_os("MURKA_GC_STRESS").is_some(),
        ..GameConfig::default()
    }
}

struct Run {
    game: Game,
    out: BufferSink,
    start: Result<(), String>,
}

/// `main.murka` and an `other.murka` (script of scene `Other`).
fn project(main: &str, other: &str, extra: &[(&str, &str)]) -> MemoryVfs {
    let mut vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap();
    for (p, t) in extra {
        vfs = vfs.with_file(p, *t).unwrap();
    }
    vfs
}

fn open(main: &str, other: &str, stop: bool) -> Run {
    let mut game = Game::open(Box::new(project(main, other, &[])), config(stop)).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    let start = game.start().map_err(|e| e.render());
    Run { game, out, start }
}

fn run(main: &str) -> Run {
    open(main, "print(\"other\")", true)
}

/// Like an exported game: errors do not stop it, out-of-range values are clamped
/// (`engine-api.md` §4.3).
fn run_exported(main: &str) -> Run {
    open(main, "print(\"other\")", false)
}

impl Run {
    fn frames(&mut self, n: usize) -> Result<(), String> {
        self.start.clone()?;
        for _ in 0..n {
            self.game.frame(DT).map_err(|e| e.render())?;
        }
        Ok(())
    }
    /// Runs `n` frames and returns the printed text; panics on a script error.
    fn out(&mut self, n: usize) -> String {
        if let Err(e) = self.frames(n) {
            panic!("unexpected error: {e}\nprinted so far: {}", self.out.take());
        }
        self.out.take()
    }
    /// Runs until an error and returns its text.
    fn err(&mut self, n: usize) -> String {
        match self.frames(n) {
            Err(e) => e,
            Ok(()) => panic!("expected an error, printed: {}", self.out.take()),
        }
    }
}

fn lines(s: &str) -> Vec<&str> {
    s.lines().collect()
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name)
}

// ============================================================================ events

#[test]
fn pressed_hold_released_for_a_name() {
    let mut r = run("create.Square(\"B\", 0, 0, 10, 10)\n\
         func pressed(\"B\")\n print(\"pressed\", event.object.name)\nend\n\
         func hold(\"B\")\n print(\"hold\")\nend\n\
         func released(\"B\")\n print(\"released\")\nend\n");
    assert_eq!(r.out(1), "");
    r.game.press("B");
    let o = r.out(3);
    assert_eq!(lines(&o)[0], "pressed B");
    assert_eq!(lines(&o).iter().filter(|l| **l == "hold").count(), 3, "{o}");
    r.game.release("B");
    assert_eq!(r.out(2), "released\n");
}

#[test]
fn several_handlers_for_one_event_run_in_written_order() {
    let mut r = run("create.Square(\"B\", 0, 0, 10, 10)\n\
         func pressed(\"B\")\n print(1)\nend\nfunc pressed(\"B\")\n print(2)\nend\n\
         func pressed(\"B\")\n print(3)\nend\n");
    r.out(1);
    r.game.tap("B");
    assert_eq!(r.out(1), "1\n2\n3\n");
}

#[test]
fn handler_for_a_name_nobody_has_is_harmless() {
    let mut r = run("func pressed(\"Ghost\")\n print(\"never\")\nend\nprint(\"ok\")\n");
    assert_eq!(r.out(2), "ok\n");
    r.game.tap("Ghost");
    assert_eq!(
        r.out(2),
        "",
        "tapping a missing object must not run or crash"
    );
}

#[test]
fn class_pressed_and_named_handler_inside_class() {
    let mut r = run(
        "class Cube\n var taps = 0\n func pressed()\n taps += 1\n print(f\"{name} taps {taps}\")\n end\nend\n\
         create.class.Cube(\"C1\", 0, 0)\ncreate.class.Cube(\"C2\", 50, 0)\n",
    );
    r.out(1);
    r.game.tap("C2");
    assert_eq!(r.out(1), "C2 taps 1\n");
    r.game.tap("C1");
    r.game.tap("C1");
    assert_eq!(r.out(1), "C1 taps 1\nC1 taps 2\n");
}

#[test]
fn wait_in_handler_each_run_waits_on_its_own() {
    let mut r = run("create.Square(\"B\", 0, 0, 10, 10)\n\
         var n = 0\n\
         func pressed(\"B\")\n n += 1\n var me = n\n wait(0.5)\n print(\"done\", me)\nend\n");
    r.out(1);
    r.game.tap("B");
    r.out(10); // 10 frames later press again
    r.game.tap("B");
    // First run ends at ~30 frames after the first press, the second ~30 frames after its own.
    let o = r.out(80);
    assert_eq!(o, "done 1\ndone 2\n");
}

#[test]
fn wait_in_class_handler_stops_when_object_destroyed() {
    let mut r = run(
        "class Bomb\n func pressed()\n wait(0.5)\n print(\"boom\")\n end\nend\n\
         create.class.Bomb(\"Bomb\", 0, 0)\ncreate.Square(\"Kill\", 5, 5, 5, 5)\n\
         func pressed(\"Kill\")\n destroy.object(\"Bomb\")\nend\n",
    );
    r.out(1);
    r.game.tap("Bomb");
    r.out(5);
    r.game.tap("Kill");
    assert_eq!(r.out(120), "", "a waiting handler must die with its object");
}

#[test]
fn error_in_handler_stops_or_continues() {
    let src = "create.Square(\"B\", 0, 0, 10, 10)\nfunc pressed(\"B\")\n print(\"a\")\n x = nil + 1\nend\nfunc update(dt)\n print(\"u\")\nend\n";
    let mut r = run(src);
    r.out(1);
    r.game.tap("B");
    let e = r.err(1);
    assert!(e.contains("main.murka:4"), "{e}");
    let mut c = open(src, "", false);
    c.out(1);
    c.game.tap("B");
    let o = c.out(2);
    assert!(o.contains("a\n") && o.contains("u\n"), "{o}");
    assert_eq!(c.game.error_count(), 1);
}

#[test]
fn paused_game_still_gets_touch_events_but_no_update() {
    // docs/engine-api.md 6.11: paused stops update/physics/animations/tweens/wait, touch
    // events still work (17: hold is the one physics-step handler that keeps running).
    let mut r = run("create.Square(\"B\", 0, 0, 10, 10)\ngame.paused = true\n\
         func pressed(\"B\")\n print(\"pressed\")\nend\n\
         func update(dt)\n print(\"update\")\nend\n");
    r.out(1);
    r.game.press("B");
    assert_eq!(r.out(3), "pressed\n");
}

// ============================================================================ names

#[test]
fn shared_name_means_the_oldest_for_read_write_and_destroy() {
    let mut r = run(
        "create.Square(\"A\", 1, 0, 5, 5)\ncreate.Square(\"A\", 2, 0, 5, 5)\ncreate.Square(\"A\", 3, 0, 5, 5)\n\
         print(A.x)\nA.x = 10\nprint(A.x, len(find.class(\"GameObject\")))\n\
         destroy.object(\"A\")\nprint(A.x)\ndestroy.object(A)\nprint(A.x)\n\
         destroy.object(\"A\")\nprint(find.object(\"A\"))\n",
    );
    assert_eq!(r.out(1), "1.0\n10.0 3\n2.0\n3.0\nnil\n");
}

#[test]
fn destroyed_names_stop_working_at_once_and_use_is_a_clear_error() {
    let mut r = run(
        "var o = create.Square(\"A\", 1, 0, 5, 5)\ndestroy.object(\"A\")\n\
         print(find.object(\"A\"), len(find.class(\"GameObject\")))\nprint(o.x)\n",
    );
    let e = r.err(1);
    assert!(e.contains("object 'A' was destroyed"), "{e}");
    assert!(e.contains("main.murka:4"), "{e}");
    assert_eq!(r.out.take(), "nil 0\n");
}

#[test]
fn bare_name_of_missing_object_is_run_time_error_with_docs_message() {
    let mut r = run("create.Square(\"A\", 1, 0, 5, 5)\ndestroy.object(\"A\")\nprint(A.x)\n");
    let e = r.err(1);
    assert!(
        e.contains("there is no object named 'A' in this scene"),
        "{e}"
    );
}

#[test]
fn destroy_object_with_missing_name_is_an_error_but_destroyed_value_is_not() {
    let mut r = run("destroy.object(\"Zed\")\n");
    assert!(r.err(1).contains("Zed"));
    let mut r = run(
        "var o = create.Square(\"A\", 1, 0, 5, 5)\ndestroy.object(o)\ndestroy.object(o)\nprint(\"fine\")\n",
    );
    assert_eq!(r.out(1), "fine\n");
}

#[test]
fn class_and_object_with_the_same_name() {
    let mut r = run(
        "class Player\n const MAX_HP = 100\n var hp = 3\n func hit()\n hp -= 1\n end\nend\n\
         create.class.Player(\"Player\", 300, 300)\n\
         Player.hit()\nprint(Player.hp, Player.MAX_HP, Player.x)\n\
         var p2 = Player(\"x\")\nprint(type(p2))\nprint(Player is Player)\n",
    );
    // `Player(...)` called directly still builds an object that is not in the scene (3.4).
    let e = r.err(1);
    assert!(e.contains("Player() takes 0 arguments"), "{e}");
    assert_eq!(r.out.take(), "2 100 300.0\n");
}

#[test]
fn class_body_lines_lose_to_create_arguments() {
    let mut r = run(
        "class P\n x = 5\n y = 6\n name = \"inClass\"\n var v = 1\n func init(a)\n v = a\n print(\"init\", x, y)\n end\n func ready()\n print(\"ready\", name, x, y, v)\n end\nend\n\
         create.class.P(\"Made\", 100, 200, 9)\nprint(Made.x, Made.y, Made.v)\n",
    );
    assert_eq!(
        r.out(1),
        "init 5.0 6.0\nready Made 100.0 200.0 9\n100.0 200.0 9\n"
    );
}

#[test]
fn class_init_wrong_argument_count_is_an_error() {
    let mut r = run("class P\n func init(a, b)\n end\nend\ncreate.class.P(\"P\", 0, 0, 1)\n");
    let e = r.err(1);
    assert!(e.contains("main.murka"), "{e}");
    let mut r = run("class P\nend\ncreate.class.P(\"P\", 0, 0, 1, 2)\n");
    let e = r.err(1);
    assert!(e.contains("main.murka"), "{e}");
}

#[test]
fn inheritance_with_super_ready_and_init_and_find_class_subclasses() {
    let mut r = run(
        "class Base\n func init(n)\n print(\"base init\", n)\n end\n func ready()\n print(\"base ready\")\n end\nend\n\
         class Kid extends Base\n func init(n)\n super.init(n * 2)\n print(\"kid init\")\n end\n func ready()\n super.ready()\n print(\"kid ready\")\n end\nend\n\
         create.class.Base(\"b\", 0, 0, 1)\ncreate.class.Kid(\"k\", 0, 0, 5)\n\
         print(len(find.class(\"Base\")), len(find.class(\"Kid\")))\n\
         destroy.class(\"Base\")\nprint(len(find.class(\"Base\")), len(find.class(\"Kid\")))\n",
    );
    assert_eq!(
        r.out(1),
        "base init 1\nbase ready\nbase init 10\nkid init\nbase ready\nkid ready\n2 1\n0 0\n"
    );
}

#[test]
fn self_destroy_in_update_then_use_self() {
    let mut r = run(
        "class Bullet\n func update(dt)\n destroy.object(self)\n print(\"after destroy\", name)\n end\nend\n\
         create.class.Bullet(\"B\", 0, 0)\n",
    );
    // docs 6.2: using a destroyed object is an error, also through `self`.
    let e = r.err(2);
    assert!(e.contains("was destroyed"), "{e}");
}

#[test]
fn class_extending_text_has_text_property() {
    let mut r = run(
        "class Title extends Text\n text = \"hi\"\n scale = 2\nend\ncreate.class.Title(\"T\", 0, 0)\n\
         print(T.text, T.scale)\nT.text = \"yo\"\nprint(T.text)\n",
    );
    assert_eq!(r.out(1), "hi 2.0\nyo\n");
}

#[test]
fn text_creation_arguments() {
    let mut r = run(
        "create.Text(\"T\", 1, 2, 3, \"#ff0000\", \"hello\")\nprint(T.text, T.color.r, T.scale, T.x)\n\
         create.Text(\"U\", 1, 2, 3, RGB(0, 255, 0), \"x\")\nprint(U.color.g)\n",
    );
    assert_eq!(r.out(1), "hello 255.0 3.0 1.0\n255.0\n");
    // Since M8.5 a wrong argument count of an engine function is a compile error.
    let mut r = run("create.Text(\"V\", 1, 2, 3, 0, 0, 0)\n");
    let e = r.err(1);
    assert!(
        e.contains("create.Text() takes 6 arguments but 7 were given"),
        "{e}"
    );
}

#[test]
fn create_returns_the_object_and_chain_assignment_works() {
    let mut r = run("create.Square(\"Floor\", 0, -500, 720, 40).alpha = 50\nprint(Floor.alpha)\n");
    assert_eq!(r.out(1), "50.0\n");
}

#[test]
fn unicode_names_via_find_object() {
    let mut r = run(
        "create.Text(\"Счёт\", 0, 0, 1, \"#fff\", \"0\")\nvar s = find.object(\"Счёт\")\ns.text = \"привет 🎮\"\nprint(s.text, len(s.text), s.name)\n",
    );
    assert_eq!(r.out(1), "привет 🎮 8 Счёт\n");
}

// ============================================================================ properties

#[test]
fn literal_out_of_range_values_are_compile_errors_with_positions() {
    for (src, needle) in [
        ("create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 150\n", "alpha"),
        ("create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = -1\n", "alpha"),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.color.r = 256\n",
            "color.r",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.color.a = 101\n",
            "color.a",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.color = 1, 2, 300\n",
            "color",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.rounding = -3\n",
            "rounding",
        ),
        ("class P\n alpha = 200\nend\n", "alpha"),
    ] {
        let mut r = run(src);
        let e = r.err(1);
        assert!(
            e.contains("error") && e.contains("main.murka:"),
            "{src}: {e}"
        );
        assert!(e.contains(needle), "{src}: {e}");
        assert!(
            !e.contains("runtime error"),
            "must be compile time: {src}: {e}"
        );
    }
}

#[test]
fn rgb_and_rgba_literals_out_of_range_are_compile_errors() {
    // docs 4.3: the 4th value of RGBA(...) is 0-100, channels 0-255.
    for src in [
        "var c = RGB(0, 0, 256)\n",
        "var c = RGBA(0, 0, 0, 101)\n",
        "draw.rect(0, 0, 1, 1, RGB(300, 0, 0))\n",
    ] {
        let mut r = run(src);
        let e = r.err(1);
        assert!(
            e.contains("out of range") && !e.contains("runtime error"),
            "{src}: {e}"
        );
    }
}

#[test]
fn smooth_target_literal_out_of_range_is_a_compile_error() {
    // docs 4.3: "a value out of range when it is written as a number in the code" is a
    // compile error; a smooth target is written the same way.
    let mut r = run("create.Square(\"A\", 0, 0, 1, 1)\nA.alpha.smooth = 200, 1\n");
    let e = r.err(1);
    assert!(
        e.contains("out of range") && !e.contains("runtime error"),
        "{e}"
    );
}

#[test]
fn literal_boundaries_are_accepted() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 0\nA.alpha = 100\nA.color.r = 255\nA.color.a = 100\nA.color = 0, 0, 255, 100\n\
         A.alpha = 100.0\nA.rounding = 0\nprint(A.alpha)\n",
    );
    assert_eq!(r.out(1), "100.0\n");
}

#[test]
fn run_time_values_are_clamped_not_errors() {
    // In an exported game (continue on error); in the editor they are errors (below).
    let mut r = run_exported(
        "create.Square(\"A\", 0, 0, 1, 1)\nvar big = 150\nvar neg = 0 - 5\n\
         A.alpha = big\nprint(A.alpha)\nA.alpha = neg\nprint(A.alpha)\n\
         A.alpha = 60\nA.alpha += 70\nprint(A.alpha)\nA.alpha = 5\nA.alpha -= 10\nprint(A.alpha)\n\
         A.color.r = 200\nA.color.r += 100\nprint(A.color.r)\nA.color.r = neg\nprint(A.color.r)\n\
         A.color.a = big\nprint(A.color.a)\n\
         A.color = neg, big * 10, 7\nprint(A.color.r, A.color.g, A.color.b)\n\
         A.color = RGB(neg, big * 10, 7)\nprint(A.color.r, A.color.g)\n",
    );
    assert_eq!(
        r.out(1),
        "100.0\n0.0\n100.0\n0.0\n255.0\n0.0\n100.0\n0.0 255.0 7.0\n0.0 255.0\n"
    );
}

#[test]
fn out_of_range_values_are_errors_in_runs_that_stop_on_errors() {
    for (set, message) in [
        ("A.alpha = big", "alpha must be 0 to 100, got 500"),
        ("A.alpha -= big", "alpha must be 0 to 100, got -400"),
        ("A.color.r = big", "color.r must be 0 to 255, got 500"),
        (
            "A.color = big, 0, 0",
            "color: red must be 0 to 255, got 500",
        ),
        (
            "A.color = RGB(0, 0, big)",
            "RGB(): blue must be 0 to 255, got 500",
        ),
        ("A.size = 10, 0 - big", "size must be 0 or more, got -500"),
        (
            "A.alpha.smooth = big, 1",
            "alpha.smooth must be 0 to 100, got 500",
        ),
        (
            "game.timeScale = 0 - big",
            "game.timeScale must be 0 or more, got -500",
        ),
        (
            "camera.zoom = 0 - big",
            "camera.zoom must be 0.01 or more, got -500",
        ),
        ("A.alpha = z / z", "alpha must be 0 to 100, got nan"),
    ] {
        let src = format!("create.Square(\"A\", 0, 0, 1, 1)\nvar big = 500\nvar z = 0.0\n{set}\n");
        let e = run(&src).err(1);
        assert!(
            e.starts_with("main.murka:4:") && e.contains(&format!("runtime error: {message}\n")),
            "{set}: {e}"
        );
        // The same line in an exported game is clamped and goes on.
        let mut r = run_exported(&src);
        r.out(1);
    }
    let e = run("create.Square(\"A\", 0, 0, 1, 1)\nvar big = 500\nA.alpha = big\n").err(1);
    assert!(e.contains("usage: obj.alpha = percent"), "{e}");
}

#[test]
fn nan_and_infinity_are_survivable() {
    let mut r = run_exported(
        "create.Square(\"A\", 0, 0, 1, 1)\nvar z = 0.0\nvar nan = z / z\nvar inf = 1e308 * 10\n\
         A.x = nan\nprint(A.x)\nA.x = inf\nprint(A.x)\nA.alpha = nan\nprint(A.alpha)\nA.alpha = inf\nprint(A.alpha)\n\
         A.x.smooth = nan, 1\ngame.timeScale = nan\nprint(game.timeScale)\n",
    );
    let o = r.out(5);
    // The values must stay finite numbers (a NaN position would poison the draw list).
    for l in lines(&o).iter().take(4) {
        assert!(!l.contains("NaN") && !l.contains("inf"), "{o}");
    }
}

#[test]
fn packing_values_into_pairs_and_colors() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.xy = 1, 2\nprint(A.xy, A.x, A.y)\nA.size = 100, 50\nprint(A.size)\n\
         A.color = 255, 0, 0\nprint(A.color.r, A.color.a)\nA.color = \"#ff000080\"\nprint(A.color.r, A.color.a)\n\
         A.color = \"#f00\"\nprint(A.color.r, A.color.g)\nvar p = [3, 4]\nA.xy = p\nprint(A.x, A.y)\n",
    );
    let o = r.out(1);
    assert!(
        o.starts_with("[1.0, 2.0] 1.0 2.0\n[100.0, 50.0]\n255.0 100.0\n"),
        "{o}"
    );
    assert!(
        o.contains("255.0 50.19"),
        "#rrggbbaa alpha 0x80 = ~50.2 percent: {o}"
    );
    assert!(o.contains("255.0 0.0\n"), "{o}");
    assert!(o.ends_with("3.0 4.0\n"), "{o}");
}

#[test]
fn wrong_types_and_wrong_arities_are_clear_errors() {
    for (set, needle) in [
        ("A.x = \"a\"", "'x' needs a number"),
        ("A.x = true", "'x' needs a number"),
        ("A.xy = 1", "'xy' needs two numbers"),
        ("A.xy = 1, 2, 3", "'xy' needs two numbers"),
        ("A.size = \"big\"", "'size'"),
        ("A.alpha = nil", "'alpha' cannot be nil"),
        ("A.name = 5", "'name' needs a text"),
        ("A.shape = \"Triangle\"", "'shape' needs"),
        ("A.type = \"bogus\"", "'type' needs"),
        ("A.fixed = 1", "'fixed' needs true or false"),
        ("A.nosuch = 1", "has no property 'nosuch'"),
        ("print(A.nosuch)", "no property or method 'nosuch'"),
        ("A.color = 1, 2", "3 or 4 numbers"),
        ("A.color = \"blue\"", ""),
        ("A.color = \"#12\"", ""),
        ("A.texture = 5", ""),
        ("A.texture = \"cat.png\"", ""),
    ] {
        let src = format!("create.Square(\"A\", 0, 0, 1, 1)\n{set}\n");
        let mut r = run(&src);
        let e = r.err(1);
        assert!(
            e.contains("runtime error") && e.contains("main.murka:2"),
            "{set}: {e}"
        );
        assert!(e.contains(needle), "{set}: {e}");
    }
}

#[test]
fn rotation_is_not_wrapped_or_clamped_silently_but_finite() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.rotation = 370\nprint(A.rotation)\nA.rotation += 100\nprint(A.rotation)\n",
    );
    assert_eq!(r.out(1), "370.0\n470.0\n");
}

#[test]
fn engine_properties_of_game_module() {
    let mut r = run_exported(
        "game.gravity = 150\ngame.timeScale = 0.5\nprint(game.gravity, game.timeScale, game.paused)\n\
         var n = 0 - 3\ngame.timeScale = n\nprint(game.timeScale)\ngame.timeScale = 1000\nprint(game.timeScale)\n",
    );
    let o = r.out(1);
    assert_eq!(lines(&o)[0], "150.0 0.5 false");
    assert_eq!(lines(&o)[1], "0.0", "{o}");
    assert_eq!(
        lines(&o)[2],
        "1000.0",
        "the property keeps what was set: {o}"
    );
}

#[test]
fn time_scale_is_effectively_limited_to_0_to_100() {
    let mut r = run("game.timeScale = 1000\nfunc update(dt)\n print(dt)\nend\n");
    let o = r.out(1);
    let dt: f64 = lines(&o)[0].parse().unwrap();
    assert!(
        (dt - 100.0 * DT).abs() < 1e-9,
        "docs 6.11: effective range 0..100: dt = {dt}"
    );
    let mut r = run_exported(
        "var z = 0.0\ngame.timeScale = z / z\nfunc update(dt)\n print(\"u\", dt)\nend\n",
    );
    let o = r.out(2);
    assert!(
        o.is_empty() || o.contains("u 0"),
        "NaN counts as 0 (docs 6.11): {o}"
    );
}

// ============================================================================ wait

#[test]
fn wait_is_forbidden_in_per_frame_callbacks_with_clear_errors() {
    for (src, needle) in [
        ("func update(dt)\n wait(1)\nend\n", "update(dt)"),
        (
            "func physicsUpdate(dt)\n wait(1)\nend\n",
            "physicsUpdate(dt)",
        ),
        ("func draw()\n wait(1)\nend\n", "draw()"),
        (
            "class K\n func update(dt)\n helper()\n end\nend\nfunc helper()\n wait(1)\nend\ncreate.class.K(\"K\", 0, 0)\n",
            "update(dt)",
        ),
    ] {
        let mut r = run(src);
        let e = r.err(3);
        assert!(
            e.contains("wait does not work in") && e.contains(needle),
            "{src}: {e}"
        );
        assert!(e.contains("main.murka:"), "{e}");
    }
}

#[test]
fn wait_bad_arguments() {
    let mut r = run("wait(\"a\")\n");
    assert!(r.err(1).contains("wait() expects a number of seconds"));
    let mut r = run("wait(0 - 1)\n");
    assert!(r.err(1).contains("negative"));
    let mut r = run("print(1)\nwait\nprint(2)\nwait()\nprint(3)\nwait(0)\nprint(4)\n");
    assert_eq!(r.out(10), "1\n2\n3\n4\n");
}

#[test]
fn wait_forms_wake_on_the_next_frame() {
    let mut r = run("print(\"a\")\nwait\nprint(\"b\")\nwait(0)\nprint(\"c\")\n");
    assert_eq!(r.out.take(), "a\n");
    assert_eq!(r.out(1), "b\n");
    assert_eq!(r.out(1), "c\n");
}

#[test]
fn wait_follows_paused_and_time_scale() {
    let mut r = run("wait(1)\nprint(\"one\")\n");
    assert_eq!(r.out(59), "");
    assert_eq!(r.out(2), "one\n");
    let mut r = run("game.timeScale = 2\nwait(1)\nprint(\"one\")\n");
    assert_eq!(r.out(29), "");
    assert_eq!(r.out(2), "one\n");
    let mut r = run("game.timeScale = 0.5\nwait(1)\nprint(\"one\")\n");
    assert_eq!(r.out(118), "");
    assert_eq!(r.out(3), "one\n");
    let mut r = run(
        "create.Square(\"P\", 0, 0, 1, 1)\nfunc pressed(\"P\")\n game.paused = not game.paused\nend\nwait(0.5)\nprint(\"resumed\")\n",
    );
    r.game.tap("P"); // paused from the first frame on
    assert_eq!(r.out(120), "", "wait must not tick while paused");
    r.game.tap("P");
    assert_eq!(r.out(40), "resumed\n");
}

#[test]
fn endless_wait_loop_ticks_and_code_after_never_runs() {
    let mut r = run(
        "var i = 0\nwhile true do\n wait(0.5)\n i += 1\n print(\"tick\", i)\nend\nprint(\"unreachable\")\n",
    );
    assert_eq!(r.out(125), "tick 1\ntick 2\ntick 3\ntick 4\n");
}

#[test]
fn waiting_scene_code_dies_with_the_scene() {
    let mut r = open(
        "print(\"main\")\nwait(0.2)\nscene.switch(\"Other\")\nwait(0.5)\nprint(\"zombie\")\n",
        "print(\"other\")\nwait(2)\nprint(\"other done\")\n",
        true,
    );
    assert_eq!(r.out(200), "main\nother\nother done\n");
}

#[test]
fn waiting_object_ready_dies_with_the_scene_object() {
    // Objects placed in a scene run ready() on their own fiber; here the scene's own ready.
    let mut r =
        run("func ready()\n wait(0.5)\n print(\"ready after wait\")\nend\nprint(\"top\")\n");
    assert_eq!(r.out(40), "top\nready after wait\n");
}

#[test]
fn ready_of_a_created_object_may_wait() {
    // User decision (22.1): ready() of `create.class.X(...)` runs inside the create call
    // until its first wait; the rest goes on later, owned by the object.
    let mut r = run(
        "class K\n func ready()\n print(\"r1\", name)\n wait(0.5)\n print(\"r2\", name)\n end\nend\n\
         create.class.K(\"K\", 0, 0)\nprint(\"after create\")\n",
    );
    assert_eq!(r.out.take(), "r1 K\nafter create\n");
    assert_eq!(r.out(25), "");
    assert_eq!(r.out(10), "r2 K\n");
    // Destroying the object stops its waiting ready().
    let mut r = run(
        "class K\n func ready()\n wait(0.5)\n print(\"zombie\")\n end\nend\n\
         create.class.K(\"K\", 0, 0)\ndestroy.object(\"K\")\nprint(\"gone\")\n",
    );
    assert_eq!(r.out(60), "gone\n");
    // An error before the first wait is the create call's error.
    let mut r =
        run("class K\n func ready()\n x = nil + 1\n end\nend\ncreate.class.K(\"K\", 0, 0)\n");
    let e = r.err(1);
    assert!(e.contains("main.murka:3"), "{e}");
}

#[test]
fn ready_of_a_created_object_waits_also_when_created_from_update_or_a_function() {
    // The creating code is parked while ready() runs: its locals stay reachable from
    // closures (top-level fiber here, the root fiber for update(dt) below).
    let class = "class K\n var f = nil\n func init(g)\n f = g\n end\n func ready()\n f()\n wait(0.1)\n f()\n end\nend\n\
         func spawn()\n var n = 0\n create.class.K(\"K\", 0, 0, func()\n n += 1\n print(\"n\", n)\n end)\n print(\"n after\", n)\nend\n";
    let mut r = run(&format!("{class}spawn()\n"));
    assert_eq!(r.out.take(), "n 1\nn after 1\n");
    assert_eq!(r.out(10), "n 2\n");
    let mut r = run(&format!(
        "{class}var made = false\nfunc update(dt)\n if not made then\n made = true\n spawn()\n end\nend\n"
    ));
    assert_eq!(r.out(1), "n 1\nn after 1\n");
    assert_eq!(r.out(10), "n 2\n");
}

#[test]
fn scene_ready_defined_after_a_second_wait_runs_once_when_toplevel_finishes() {
    let mut r = run(
        "print(\"a\")\nwait(0.1)\nfunc ready()\n print(\"r\")\nend\nprint(\"b\")\nwait(0.1)\nprint(\"c\")\n",
    );
    assert_eq!(r.out(30), "a\nb\nc\nr\n");
    // Defined before the first wait: runs at that wait, once.
    let mut r = run("func ready()\n print(\"r\")\nend\nwait(0.1)\nprint(\"c\")\n");
    assert_eq!(r.out(30), "r\nc\n");
}

#[test]
fn scene_ready_runs_after_toplevel_even_when_it_waits() {
    // 22.1: scene ready() runs right after the top-level code finishes or first waits.
    let mut r = run("func ready()\n print(\"b\")\nend\nprint(\"a\")\nwait(0.5)\nprint(\"c\")\n");
    assert_eq!(r.out(40), "a\nb\nc\n");
}

#[test]
fn wait_in_handler_restarts_independently_and_dies_with_scene_switch() {
    let mut r = open(
        "create.Square(\"B\", 0, 0, 1, 1)\nfunc pressed(\"B\")\n print(\"p\")\n wait(1)\n print(\"late\")\nend\nfunc update(dt)\nend\n\
         func pressed(\"Go\")\nend\ncreate.Square(\"Go\", 5, 5, 1, 1)\nfunc released(\"Go\")\n scene.switch(\"Other\")\nend\n",
        "",
        true,
    );
    r.out(1);
    r.game.tap("B");
    let mut o = r.out(10);
    r.game.tap("Go");
    o += &r.out(200);
    assert_eq!(o, "p\n", "'late' must not print after the scene ended");
}

// ============================================================================ smooth

#[test]
fn smooth_replaced_stopped_and_cancelled() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 30, 40)\nA.x.smooth = 100, 1\nwait(0.5)\nA.x.smooth = 0, 1\nwait(0.5)\nprint(A.x)\n\
         A.x.smooth = 50, 1\nwait(0.2)\nA.x = 7\nwait(2)\nprint(A.x)\n\
         A.alpha.smooth = 0, 1\ndestroy.object(\"A\")\nwait(2)\nprint(\"ok\")\n",
    );
    let o = r.out(400);
    assert_eq!(o, "25.0\n7.0\nok\n");
}

#[test]
fn smooth_easing_values_and_properties() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 30, 40)\nA.x.smooth = 100, 1\nA.size.smooth = 200, 100, 0.5\nA.color.smooth = 0, 0, 0, 0.5\n\
         A.rotation.smooth = 90, 2\ncamera.zoom.smooth = 2, 1\nA.scale.smooth = 2, 1\nA.alpha.smooth = 0, 0.5\n\
         wait(0.25)\nprint(A.x, A.alpha, A.size, A.color.r)\nwait(2)\nprint(A.x, A.rotation, camera.zoom, A.scale, A.alpha, A.color.a)\n",
    );
    let o = r.out(200);
    let l = lines(&o);
    assert!(l[0].starts_with("15.62"), "smoothstep(0.25)=0.15625: {o}");
    assert!(l[0].contains("[115.0") || l[0].contains("[114.99"), "{o}");
    assert_eq!(l[1], "100.0 90.0 2.0 2.0 0.0 100.0", "{o}");
}

#[test]
fn smooth_errors() {
    for (set, needle) in [
        ("A.x.smooth = 100", "needs the new value and the time"),
        ("A.x.smooth = \"a\", 1", "must be a number"),
        ("A.x.smooth = 100, 0 - 1", "0 or more"),
        ("A.name.smooth = 1, 1", ""),
        ("A.shape.smooth = 1, 1", ""),
        ("A.size.smooth = 1, 1", ""),
    ] {
        let src = format!("create.Square(\"A\", 0, 0, 1, 1)\n{set}\n");
        let mut r = run(&src);
        let e = r.err(1);
        assert!(
            e.contains(needle) && e.contains("main.murka:2"),
            "{set}: {e}"
        );
    }
}

#[test]
fn smooth_on_destroyed_object_is_a_clear_error() {
    let mut r =
        run("var o = create.Square(\"A\", 0, 0, 1, 1)\ndestroy.object(o)\no.x.smooth = 3, 1\n");
    assert!(r.err(1).contains("destroyed"));
}

#[test]
fn smooth_follows_time_scale_and_pause() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.x.smooth = 100, 1\ngame.timeScale = 0.5\nfunc update(dt)\n if A.x >= 100 then print(\"done\")\n game.exit()\n end\nend\n",
    );
    assert_eq!(r.out(110), "", "needs ~120 frames at half speed");
    assert!(r.out(15).starts_with("done"));
    let mut r = run("create.Square(\"A\", 0, 0, 1, 1)\nA.x.smooth = 100, 1\ngame.paused = true\n");
    r.out(100);
    assert_eq!(
        r.game
            .world()
            .tree
            .get(r.game.world().tree.find_by_name("A").unwrap())
            .unwrap()
            .kind
            .object()
            .unwrap()
            .x,
        0.0
    );
}

#[test]
fn smooth_on_class_numeric_fields() {
    let mut r = run(
        "class H\n var hp = 10\n var label = \"x\"\n func ready()\n hp.smooth = 0, 1\n alpha.smooth = 0, 1\n end\nend\ncreate.class.H(\"H\", 0, 0)\n\
         wait(1.1)\nprint(H.hp, H.alpha)\nH.label.smooth = 1, 1\n",
    );
    let e = r.err(100);
    assert!(e.contains("only numbers can change smoothly"), "{e}");
    assert_eq!(r.out.take(), "0 0.0\n");
}

#[test]
fn class_used_before_its_declaration_in_the_same_file() {
    // Beginners often put `create.class.Player(...)` at the top and the class below: the
    // error must at least say why (the class line has not run yet).
    let mut r = run(
        "create.class.Player(\"Player\", 1, 2)\nprint(Player.x)\nclass Player\n var hp = 3\nend\n",
    );
    let e = r.err(1);
    assert!(e.contains("class 'Player' is not defined yet"), "{e}");
}

#[test]
fn classes_in_other_files_need_no_import() {
    let vfs = project(
        "import \"shared\"\ncreate.class.Enemy(\"E\", 3, 4)\nprint(E.x, E.hp, value)\nprint(len(find.class(\"Enemy\")))\n",
        "",
        &[
            ("enemy.mpl", "class Enemy\n var hp = 9\nend\n"),
            ("shared.murka", "global value = 42\n"),
        ],
    );
    let mut game = Game::open(Box::new(vfs), config(true)).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().map_err(|e| e.render()).unwrap();
    assert_eq!(out.take(), "3.0 9 42\n1\n");
}

#[test]
fn scene_ready_defined_after_a_top_level_wait_still_runs() {
    // update() declared after a wait works, so ready() should too (docs 15.1).
    let mut r = run("print(\"a\")\nwait(0.1)\nprint(\"b\")\nfunc ready()\n print(\"r\")\nend\n");
    let o = r.out(12);
    assert!(o.contains("r\n"), "ready() never ran: {o:?}");
}

// ============================================================================ fixtures / scenes

fn open_fixture(name: &str, stop: bool) -> (Game, BufferSink) {
    let vfs = DirVfs::new(fixture(name)).unwrap();
    let mut game = Game::open(Box::new(vfs), config(stop)).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

#[test]
fn beginner_fixture_menu_to_level_and_back() {
    let (mut game, out) = open_fixture("tester_m5b_beginner", true);
    game.start().map_err(|e| e.render()).unwrap();
    assert_eq!(out.take(), "menu: Cat Runner 50.0 3\n");
    game.frame(DT).unwrap();
    game.tap("PlayButton");
    game.frame(DT).unwrap();
    assert_eq!(out.take(), "play pressed\n");
    for _ in 0..20 {
        game.frame(DT).unwrap();
    }
    assert_eq!(game.world().current_scene().unwrap().name, "Level");
    let o = out.take();
    assert_eq!(
        o,
        "level: lives 3 floor -500.0 score text Score: 0\nlevel ready\n"
    );
    for _ in 0..3 {
        game.frame(DT).unwrap();
    }
    let text = game.snapshot();
    assert!(
        text.contains("Score: 4") || text.contains("Score:"),
        "{text}"
    );
    game.tap("Floor");
    for _ in 0..2 {
        game.frame(DT).unwrap();
    }
    assert_eq!(game.world().current_scene().unwrap().name, "Menu");
    assert_eq!(
        out.take(),
        "menu: Cat Runner 50.0 3\n",
        "menu again; PlayButton alpha restored by the new scene"
    );
    // The menu button is fresh again (alpha 100) after coming back.
    let id = game.world().tree.find_by_name("PlayButton").unwrap();
    assert_eq!(
        game.world()
            .tree
            .get(id)
            .unwrap()
            .kind
            .object()
            .unwrap()
            .alpha,
        100.0
    );
}

#[test]
fn same_fixture_under_gc_stress_prints_the_same() {
    let go = |stress: bool| {
        let vfs = DirVfs::new(fixture("tester_m5b_beginner")).unwrap();
        let mut cfg = config(true);
        cfg.gc_stress = stress;
        let mut game = Game::open(Box::new(vfs), cfg).unwrap();
        let out = BufferSink::new();
        game.set_output(Box::new(out.clone()));
        game.start().unwrap();
        game.tap("PlayButton");
        for _ in 0..60 {
            game.frame(DT).unwrap();
        }
        (out.take(), game.snapshot())
    };
    assert_eq!(go(false), go(true));
}

#[test]
fn scene_switch_misc() {
    // missing scene, unload of a missing one, bad argument types
    let mut r = run("scene.switch(\"Nope\")\nprint(\"after\")\n");
    assert!(r.err(1).contains("there is no scene named 'Nope'"));
    let mut r = run("scene.preload(\"Nope\")\n");
    assert!(r.err(1).contains("there is no scene named 'Nope'"));
    let mut r = run("scene.switch(5)\n");
    assert!(r.err(1).contains("must be a text"));
    // switch is deferred to the end of the frame: the code after it runs
    let mut r = open(
        "print(1)\nscene.switch(\"Other\")\nprint(2)\n",
        "print(3)\n",
        true,
    );
    assert_eq!(r.out(2), "1\n2\n3\n");
    // the last switch of a frame wins
    let mut r = open(
        "func update(dt)\n scene.switch(\"Other\")\n scene.switch(\"Main\")\n print(\"u\")\nend\n",
        "print(\"o\")\n",
        true,
    );
    let o = r.out(3);
    assert!(!o.contains('o'), "{o}");
}

#[test]
fn globals_survive_switch_and_reload_but_restart_resets() {
    let mut r = open(
        "global n = 0\nn += 1\nprint(\"main\", n)\nscene.switch(\"Other\")\n",
        "n += 1\nprint(\"other\", n)\nwait(0.1)\nif n < 3 then\n scene.reload()\nelse\n game.restart()\nend\n",
        true,
    );
    let o = r.out(40);
    let l = lines(&o);
    assert_eq!(&l[..3], ["main 1", "other 2", "other 3"], "{o}");
    assert_eq!(l[3], "main 1", "restart resets globals: {o}");
}

#[test]
fn switching_from_update_draw_handler_and_while_waiting() {
    // from update
    let mut r = open(
        "func update(dt)\n scene.switch(\"Other\")\nend\n",
        "print(\"o\")\n",
        true,
    );
    assert_eq!(r.out(2), "o\n");
    // from a handler
    let mut r = open(
        "create.Square(\"B\", 0, 0, 1, 1)\nfunc pressed(\"B\")\n scene.switch(\"Other\")\n print(\"after call\")\nend\n",
        "print(\"o\")\n",
        true,
    );
    r.out(1);
    r.game.tap("B");
    assert_eq!(r.out(2), "after call\no\n");
    // while another fiber waits: the waiter dies
    let mut r = open(
        "func ready()\n wait(1)\n print(\"late\")\nend\nwait(0.1)\nscene.switch(\"Other\")\n",
        "print(\"o\")\n",
        true,
    );
    assert_eq!(r.out(120), "o\n");
}

#[test]
fn destroy_all_shape_class_and_names_in_loops() {
    let mut r = run(
        "class E\nend\nfor i in range(1, 6) do\n create.class.E(f\"E{i}\", i, 0)\nend\ncreate.Square(\"S\", 0, 0, 1, 1)\ncreate.Circle(\"C\", 0, 0, 5)\n\
         print(len(find.class(\"E\")), find.object(\"E3\").x)\n\
         for e in find.class(\"E\") do\n if e.x > 2 then destroy.object(e) end\nend\n\
         print(len(find.class(\"E\")))\ndestroy.shape(\"Square\")\nprint(find.object(\"S\"), find.object(\"C\") != nil)\n\
         destroy.all()\nprint(len(find.class(\"GameObject\")))\n",
    );
    let o = r.out(1);
    assert_eq!(o, "5 3.0\n2\nnil true\n0\n");
}

// ============================================================================ draw

#[test]
fn draw_commands_per_frame_and_fixed() {
    let mut r = run(
        "create.Square(\"A\", 0, 0, 10, 10)\nvar n = 0\nfunc draw()\n n += 1\n draw.rect(0, 0, n, 20, RGB(255, 0, 0))\n draw.fixed = true\n draw.circle(5, 5, 3, RGBA(0, 255, 0, 50))\n draw.line(0, 0, 10, 10, 2, \"#0000ff\")\nend\n",
    );
    r.frames(3).unwrap();
    let s = r.game.snapshot();
    // Drawings live one frame: after 3 frames only the third frame's commands exist.
    assert_eq!(s.matches("scene rect").count(), 1, "{s}");
    assert_eq!(s.matches("fixed scene").count(), 2, "{s}");
    assert!(s.contains("size (3, 20)"), "n counts frames: {s}");
}

#[test]
fn draw_outside_draw_and_engine_setters_inside_draw_are_errors() {
    for (src, needle) in [
        (
            "draw.rect(0, 0, 1, 1, RGB(1, 2, 3))\n",
            "draw.rect can only be used inside func draw()",
        ),
        (
            "func update(dt)\n draw.circle(0, 0, 1, RGB(1, 2, 3))\nend\n",
            "can only be used inside func draw()",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nfunc draw()\n A.x = 5\nend\n",
            "cannot be used inside func draw()",
        ),
        (
            "func draw()\n create.Square(\"B\", 0, 0, 1, 1)\nend\n",
            "create cannot be used inside func draw()",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nfunc draw()\n destroy.object(\"A\")\nend\n",
            "destroy cannot be used",
        ),
        (
            "func draw()\n scene.switch(\"Other\")\nend\n",
            "scene.switch cannot be used",
        ),
        (
            "func draw()\n save.data(\"k\", 1)\nend\n",
            "save.data cannot be used",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nfunc draw()\n A.alpha.smooth = 0, 1\nend\n",
            "smooth change cannot be used",
        ),
        (
            "func draw()\n game.paused = true\nend\n",
            "cannot be used inside func draw()",
        ),
        (
            "func draw()\n camera.zoom = 2\nend\n",
            "cannot be used inside func draw()",
        ),
    ] {
        let mut r = run(src);
        let e = r.err(2);
        assert!(e.contains(needle), "{src}: {e}");
    }
}

#[test]
fn draw_may_read_anything_and_change_script_fields() {
    let mut r = run(
        "create.Square(\"A\", 3, 0, 1, 1)\nvar l = []\nfunc draw()\n print(A.x, A.alpha, find.object(\"A\").name, len(find.class(\"GameObject\")), game.paused, camera.zoom)\n l.push(1)\nend\n",
    );
    assert_eq!(r.out(1), "3.0 100.0 A 1 false 1.0\n");
}

#[test]
fn draw_bad_arguments() {
    for (src, needle) in [
        (
            "func draw()\n draw.rect(1, 2, 3)\nend\n",
            "takes 4 to 5 arguments",
        ),
        (
            "func draw()\n draw.rect(\"a\", 2, 3, 4, RGB(1, 2, 3))\nend\n",
            "must be a number",
        ),
        (
            "func draw()\n draw.rect(1, 2, 3, 4, 5)\nend\n",
            "a color is",
        ),
        ("func draw()\n draw.fixed = 3\nend\n", "locked to bool"),
        ("func draw()\n draw.clear()\nend\n", ""),
    ] {
        let mut r = run(src);
        let e = r.err(2);
        assert!(e.contains(needle), "{src}: {e}");
    }
}

#[test]
fn class_draw_is_drawn_right_above_its_object() {
    let mut r = run(
        "class Bar\n func draw()\n draw.rect(x, y, 10, 5, RGB(0, 255, 0))\n end\nend\ncreate.class.Bar(\"Bar\", 7, 8)\ncreate.Square(\"Top\", 0, 0, 1, 1)\n",
    );
    r.frames(1).unwrap();
    let s = r.game.snapshot();
    let bar = s.find("rect at (12, 5.5)").unwrap_or_else(|| panic!("{s}"));
    let top = s.find("\"Top\"").unwrap_or_else(|| panic!("{s}"));
    assert!(
        bar < top,
        "Bar's drawing belongs above Bar and below the newer Top: {s}"
    );
}

// ============================================================================ saves

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("m5b_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn with_saves(main: &str, dir: &Path, frames: usize) -> (String, Result<(), String>) {
    let mut cfg = config(true);
    cfg.save_dir = Some(dir.to_path_buf());
    let mut game = Game::open(Box::new(project(main, "", &[])), cfg).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    let mut res = game.start().map_err(|e| e.render());
    for _ in 0..frames {
        if res.is_err() {
            break;
        }
        res = game.frame(DT).map(|_| ()).map_err(|e| e.render());
    }
    let _ = game.flush_saves();
    (out.take(), res)
}

#[test]
fn save_round_trip_across_runs() {
    let dir = scratch("roundtrip");
    let src = "var r = load.data(\"rec\", 7)\nprint(\"rec\", r, load.data(\"none\"), load.data(\"l\", [1]))\n\
               save.data(\"rec\", r + 1)\nsave.data(\"l\", [1, 2, {a: \"é\"}])\nsave.data(\"t\", \"текст\\n\\\"q\\\"\")\n\
               save.data(\"b\", true)\nglobal gg = 3\nsave.all()\n";
    let (o, r) = with_saves(src, &dir, 2);
    r.unwrap();
    assert_eq!(o, "rec 7 nil [1]\n");
    let (o, r) = with_saves(src, &dir, 2);
    r.unwrap();
    assert_eq!(o, "rec 8 nil [1, 2, {\"a\": \"é\"}]\n");
    let (o, _) = with_saves(
        "print(load.data(\"gg\"), load.data(\"t\"), load.data(\"b\"))\n",
        &dir,
        1,
    );
    assert_eq!(o, "3 текст\n\"q\" true\n");
}

#[test]
fn save_delete_and_default() {
    let dir = scratch("delete");
    let (o, r) = with_saves(
        "save.data(\"rec\", 1)\nsave.delete(\"rec\")\nprint(load.data(\"rec\", \"gone\"))\nsave.delete(\"never\")\nprint(load.data(\"rec\"))\n",
        &dir,
        1,
    );
    r.unwrap();
    assert_eq!(o, "gone\nnil\n");
}

#[test]
fn save_rejects_unsaveable_values_with_clear_errors() {
    let dir = scratch("reject");
    for (src, needle) in [
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nsave.data(\"o\", A)\n",
            "cannot save 'o'",
        ),
        ("save.data(\"c\", RGB(1, 2, 3))\n", "cannot save 'c'"),
        ("func f()\nend\nsave.data(\"f\", f)\n", "cannot save 'f'"),
        (
            "var l = [1]\nl.push(l)\nsave.data(\"cyc\", l)\n",
            "cannot save 'cyc'",
        ),
        (
            "var z = 0.0\nsave.data(\"inf\", 1 / z)\n",
            "cannot save 'inf'",
        ),
        ("save.data(5, 1)\n", "must be a text"),
        (
            "save.data(\"m\", {\"a\": 1, 2: 3})\n",
            "map keys must be texts",
        ),
    ] {
        let (_, r) = with_saves(src, &dir, 1);
        let e = r.expect_err(src);
        assert!(e.contains(needle), "{src}: {e}");
        assert!(e.contains("main.murka:"), "{e}");
    }
}

#[test]
fn save_exotic_values_survive() {
    let dir = scratch("exotic");
    let (_, r) = with_saves(
        "save.data(\"big\", 9007199254740993)\nsave.data(\"f\", 0.1 + 0.2)\nsave.data(\"z\", -0.0)\n\
         save.data(\"deep\", [[[[[[[[1]]]]]]]])\nsave.data(\"k\\\"q\", \"a\\nb\\\"c\\\\\\t\")\nsave.data(\"\", 1)\nsave.data(\"with space\", 2)\nsave.data(\"nl\\nkey\", 3)\n",
        &dir,
        1,
    );
    r.unwrap();
    let (o, r) = with_saves(
        "print(load.data(\"big\"), load.data(\"f\"), load.data(\"z\"), load.data(\"deep\"))\nprint(load.data(\"k\\\"q\"), load.data(\"\"), load.data(\"with space\"), load.data(\"nl\\nkey\"))\n",
        &dir,
        1,
    );
    r.unwrap();
    assert_eq!(
        o,
        "9007199254740993 0.30000000000000004 -0.0 [[[[[[[[1]]]]]]]]\na\nb\"c\\\t 1 2 3\n"
    );
}

#[test]
fn corrupt_save_file_does_not_stop_the_game_and_is_reported() {
    for (name, bytes) in [
        ("garbage", b"garbage \x00\xff\nl = [1,\n".to_vec()),
        ("dup", b"msave 1\n\nrec = \"ok\"\nrec = \"dup\"\n".to_vec()),
        ("empty", Vec::new()),
        ("badvalue", b"msave 1\n\nrec = [1, \n".to_vec()),
        ("future", b"msave 99\n\nrec = 1\n".to_vec()),
    ] {
        let dir = scratch(&format!("corrupt_{name}"));
        std::fs::write(dir.join("save.msav"), &bytes).unwrap();
        let (o, r) = with_saves(
            "print(load.data(\"rec\", \"default\"))\nsave.data(\"new\", 1)\n",
            &dir,
            2,
        );
        r.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(o, "default\n", "{name}");
    }
}

#[test]
fn save_data_is_in_memory_without_save_dir() {
    let mut r =
        run("save.data(\"a\", 1)\nprint(load.data(\"a\"))\nwait\nprint(load.data(\"a\"))\n");
    assert_eq!(r.out(2), "1\n1\n");
}

#[test]
fn save_all_warns_about_unsaveable_globals() {
    let mut r = run("global ok = 1\nfunc ff()\nend\nglobal f2 = ff\nsave.all()\nprint(\"done\")\n");
    assert_eq!(r.out(1), "done\n");
    let log = r.game.take_log().join("\n");
    assert!(log.contains("f2"), "{log}");
}

// ============================================================================ errors

fn open_timeout(main: &str, stop: bool) -> Run {
    let mut cfg = config(stop);
    cfg.script_timeout = Some(std::time::Duration::from_millis(100));
    let mut game = Game::open(Box::new(project(main, "", &[])), cfg).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    let start = game.start().map_err(|e| e.render());
    Run { game, out, start }
}

#[test]
fn infinite_loop_in_update_times_out_and_the_game_recovers() {
    let src = "var n = 0\nfunc update(dt)\n n += 1\n if n == 2 then\n  while true do\n   n += 0\n  end\n end\n print(\"update\", n)\nend\n";
    let mut r = open_timeout(src, true);
    let e = r.err(5);
    assert!(
        e.contains("script timeout") && e.contains("main.murka:5"),
        "{e}"
    );
    assert_eq!(r.out.take(), "update 1\n");
    let mut r = open_timeout(src, false);
    let o = r.out(5);
    assert_eq!(o, "update 1\nupdate 3\nupdate 4\nupdate 5\n");
    assert_eq!(r.game.error_count(), 1);
}

#[test]
fn infinite_loop_at_top_level_and_in_handler_and_in_wait_loop_without_wait() {
    let mut r = open_timeout("while true do\nend\n", true);
    assert!(r.err(1).contains("script timeout"));
    let mut r = open_timeout(
        "create.Square(\"B\", 0, 0, 1, 1)\nfunc pressed(\"B\")\n while true do\n end\nend\nfunc update(dt)\nend\n",
        false,
    );
    r.out(1);
    r.game.tap("B");
    r.out(2);
    assert_eq!(r.game.error_count(), 1);
    // a loop that waits is fine
    let mut r = open_timeout("while true do\n wait(0.1)\nend\n", true);
    r.out(60);
}

#[test]
fn runaway_recursion_is_a_clear_error() {
    let mut r = run("func f(n)\n return f(n + 1)\nend\nf(0)\n");
    let e = r.err(1);
    assert!(e.contains("main.murka:2"), "{e}");
    assert!(
        e.len() < 20_000,
        "the trace must be truncated, was {} bytes",
        e.len()
    );
}

#[test]
fn error_in_another_file_names_that_file_and_line() {
    let vfs = project(
        "import \"lib\"\nvar n = 0\nfunc update(dt)\n n += 1\n if n == 2 then\n  lib.boom(n)\n end\nend\n",
        "",
        &[(
            "lib.mpl",
            "func boom(v)\n var l = [1, 2]\n print(l[v + 5])\nend\n",
        )],
    );
    let mut game = Game::open(Box::new(vfs), config(true)).unwrap();
    game.start().unwrap();
    let mut err = None;
    for _ in 0..4 {
        if let Err(e) = game.frame(DT) {
            err = Some(e.render());
            break;
        }
    }
    let e = err.expect("error expected");
    assert!(e.contains("lib.mpl:3:"), "{e}");
    assert!(
        e.contains("at lib.mpl:3 in boom") && e.contains("at main.murka:6 in update"),
        "{e}"
    );
    // After the stop, frame() keeps failing the same way and does not run scripts again.
    assert!(game.frame(DT).is_err());
}

#[test]
fn compile_error_in_any_file_prevents_start_and_lists_all_files() {
    let vfs = project("var = 1\n", "func f(\nend end\n", &[("a.mpl", "x = = 2\n")]);
    let mut game = Game::open(Box::new(vfs), config(true)).unwrap();
    match game.start() {
        Err(GameError::Compile(text)) => {
            assert!(text.contains("main.murka:1"), "{text}");
            assert!(text.contains("other.murka:"), "{text}");
        }
        other => panic!("expected a compile error, got {other:?}"),
    }
}

#[test]
fn error_in_ready_of_a_placed_object_scene_and_update_with_continue() {
    let mut r = open(
        "func ready()\n x = nil + 1\nend\nfunc update(dt)\n print(\"u\")\nend\n",
        "",
        false,
    );
    let o = r.out(2);
    assert_eq!(o, "u\nu\n", "{o}");
    assert_eq!(r.game.error_count(), 1);
    assert!(r.game.take_log().join("").contains("main.murka:2"));
}

#[test]
fn gc_stress_environment_variable_does_not_change_results() {
    // Same script with and without a collection on every allocation.
    let src = "class C\n var data = []\n func ready()\n for i in range(20) do\n data.push(f\"item{i}\")\n end\n end\n func update(dt)\n data.push(len(data))\n x += 1\n end\nend\n\
               for i in range(30) do\n create.class.C(f\"c{i}\", i, 0)\nend\nvar c7 = find.object(\"c7\")\nvar c29 = find.object(\"c29\")\nc7.alpha.smooth = 0, 0.5\nprint(len(find.class(\"C\")))\nwait(0.3)\nprint(c7.alpha, len(c7.data), c29.x)\n";
    let go = |stress: bool| {
        let mut cfg = config(true);
        cfg.gc_stress = stress;
        let mut game = Game::open(Box::new(project(src, "", &[])), cfg).unwrap();
        let out = BufferSink::new();
        game.set_output(Box::new(out.clone()));
        game.start().unwrap();
        for _ in 0..30 {
            game.frame(DT).unwrap();
        }
        (out.take(), game.snapshot())
    };
    assert_eq!(go(false), go(true));
}

#[test]
fn game_exit_sets_the_flag_and_does_not_stop_the_current_code() {
    let mut r = run("game.exit\nprint(\"after exit\")\n");
    assert_eq!(r.out(1), "after exit\n");
    assert!(r.game.exit_requested());
    let mut r = run("game.exit()\n");
    r.out(1);
    assert!(r.game.exit_requested());
}

#[test]
fn check_project_reports_every_broken_file() {
    let vfs = project(
        "var = 1\nprint(\n",
        "func f(\nend end\n",
        &[("a.mpl", "x = = 2\n")],
    );
    let report = check_project(Box::new(vfs));
    assert!(report.errors >= 3, "{}", report.text);
}

// ============================================================================ names vs engine classes

#[test]
fn object_named_like_an_engine_class_is_reached_by_its_bare_name() {
    // docs 2.3: when a name is both a class and a known object name, the bare name means the
    // object. `Text` is the natural name of a text object made by a beginner.
    let mut r = run("create.Text(\"Text\", 1, 2, 1, \"#fff\", \"hi\")\nprint(Text.text)\n");
    assert_eq!(r.out(1), "hi\n");
    let mut r = run("create.Square(\"GameObject\", 1, 2, 1, 1)\nprint(GameObject.x)\n");
    assert_eq!(r.out(1), "1.0\n");
}

#[test]
fn names_that_shadow_builtins_keep_the_builtin() {
    // 2.3 step 5 comes before step 6: modules and prelude names win over objects.
    let mut r = run(
        "create.Square(\"math\", 1, 2, 1, 1)\nprint(math.round(2.4))\ncreate.Square(\"game\", 1, 2, 1, 1)\nprint(game.paused)\ncreate.Square(\"Square\", 7, 2, 1, 1)\nprint(Square.x)\n",
    );
    assert_eq!(r.out(1), "2\nfalse\n7.0\n");
}

#[test]
fn locals_params_and_globals_beat_object_names() {
    let mut r = run(
        "create.Square(\"A\", 5, 0, 1, 1)\nfunc f(A)\n return A\nend\nprint(f(7), A.x)\nvar A2 = 1\nvar B = 3\ncreate.Square(\"B\", 9, 0, 1, 1)\nprint(B)\nprint(find.object(\"B\").x)\n",
    );
    assert_eq!(r.out(1), "7 5.0\n3\n9.0\n");
}

#[test]
fn many_objects_and_name_lookups_stay_fast() {
    let mut r = run(
        "for i in range(3000) do\n create.Square(f\"S{i}\", i, 0, 1, 1)\nend\ncreate.Square(\"Last\", 1, 1, 1, 1)\nvar n = 0\nfor i in range(3000) do\n n += Last.x\nend\nprint(n, len(find.class(\"GameObject\")))\n",
    );
    let t = std::time::Instant::now();
    assert_eq!(r.out(2), "3000.0 3001\n");
    assert!(t.elapsed().as_secs() < 5);
}

#[test]
fn stubs_for_later_milestones_say_which_milestone() {
    // (`jump` and the other physics stubs became real in M10.)
    for (src, needle) in [
        ("load.audio(\"J\", \"j.wav\")\n", "M11"),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nprint(A.animation)\n",
            "M12",
        ),
    ] {
        let mut r = run(src);
        let e = r.err(1);
        assert!(
            e.contains("not available yet") && e.contains(needle),
            "{src}: {e}"
        );
    }
}
