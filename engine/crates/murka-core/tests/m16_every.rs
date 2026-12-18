//! M16 part 5 (`docs/m16.md` §5): `every N unit do ... end` timers in a running game, on the
//! virtual clock (60 frames of 1/60 s = 1 s of game time).

use murka_core::vfs::MemoryVfs;
use murka_core::{Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}, \
    Other: {file: res(\"main.mscn\"), script: res(\"other.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
}

fn open_files(main: &str, other: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config)?;
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start()?;
    Ok(Run { game, out })
}

fn run(main: &str) -> Run {
    match open_files(main, "") {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

impl Run {
    fn frames(&mut self, n: usize) -> String {
        for _ in 0..n {
            if let Err(e) = self.game.frame(DT) {
                panic!("unexpected error: {}", e.render());
            }
        }
        self.out.take()
    }
}

/// The first error of a game (compile or run time), rendered.
fn rendered(main: &str) -> String {
    let mut r = match open_files(main, "") {
        Ok(r) => r,
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
        Err(e) => panic!("unexpected error {e}"),
    };
    for _ in 0..120 {
        match r.game.frame(DT) {
            Ok(_) => {}
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    panic!("expected an error for {main:?}");
}

#[test]
fn the_first_run_comes_after_the_time() {
    let mut r = run("every 1 s do\n    print(\"tick\")\nend\n");
    assert_eq!(r.frames(59), "");
    assert_eq!(r.frames(1), "tick\n");
    assert_eq!(r.frames(59), "");
    assert_eq!(r.frames(1), "tick\n");
    // No unit: seconds; the one-line form.
    let mut r = run("every 2 do print(\"two\") end\n");
    assert_eq!(r.frames(119), "");
    assert_eq!(r.frames(1), "two\n");
    // Minutes and hours.
    let mut r = run("every 1 m do print(\"minute\") end\nevery 1 h do print(\"hour\") end\n");
    assert_eq!(r.frames(59 * 60), "");
    assert_eq!(r.frames(62), "minute\n");
}

#[test]
fn thirty_milliseconds_run_about_33_times_a_second() {
    let src = "\
var n = 0
every 30 ms do
    n += 1
end
every 1 s do
    print(n)
end
";
    let mut r = run(src);
    // Due at 0.03 k <= 1.0: 33 runs, some frames one and some two.
    assert_eq!(r.frames(60), "33\n");
    assert_eq!(r.frames(60), "66\n");
}

#[test]
fn tiny_times_run_at_most_ten_times_a_frame() {
    let src = "\
var n = 0
every 1 ms do
    n += 1
end
func update(dt)
    print(n)
end
";
    let mut r = run(src);
    // The ANIMATE step comes before update(dt): 10 runs in each frame, the rest dropped.
    assert_eq!(r.frames(3), "10\n20\n30\n");
}

#[test]
fn the_timer_follows_pause_and_time_scale() {
    let src = "\
create.Square(\"P\", 0, 0, 50, 50)
pressed(\"P\")
    game.paused = not game.paused
end
every 1 s do
    print(\"tick\")
end
";
    let mut r = run(src);
    assert_eq!(r.frames(30), "");
    r.game.tap("P");
    // Paused: no game time passes.
    assert_eq!(r.frames(120), "");
    r.game.tap("P");
    assert_eq!(r.frames(28), "");
    assert_eq!(r.frames(4), "tick\n");

    // Twice as fast: 1 s of game time in 30 frames.
    let mut r = run("game.timeScale = 2\nevery 1 s do print(\"tick\") end\n");
    assert_eq!(r.frames(29), "");
    assert_eq!(r.frames(1), "tick\n");
}

#[test]
fn a_run_that_still_waits_skips_the_next_runs() {
    let src = "\
every 1 s do
    print(\"run\")
    wait 2.5
    print(\"done\")
end
";
    let mut r = run(src);
    assert_eq!(r.frames(60), "run\n");
    // Due at 2 s and 3 s while the run waits: skipped.
    assert_eq!(r.frames(149), "");
    assert_eq!(r.frames(2), "done\n");
    // The next run is at 4 s, on the timer's own schedule.
    assert_eq!(r.frames(28), "");
    assert_eq!(r.frames(2), "run\n");
}

#[test]
fn break_stops_the_timer_and_continue_ends_a_run() {
    let src = "\
var n = 0
every 1 s do
    n += 1
    if n == 3 then
        break
    end
    for i in range(5) do
        if i == 1 then break end
    end
    print(\"tick\", n)
end
var m = 0
every 1 s do
    m += 1
    if m % 2 == 1 then
        continue
    end
    print(\"even\", m)
end
";
    let mut r = run(src);
    assert_eq!(r.frames(60), "tick 1\n");
    assert_eq!(r.frames(60), "tick 2\neven 2\n");
    // The third run breaks: no more "tick".
    assert_eq!(r.frames(60), "");
    assert_eq!(r.frames(60), "even 4\n");
    // break after a wait stops it too.
    let mut r = run("every 1 s do\n    wait 0.5\n    print(\"once\")\n    break\nend\n");
    assert_eq!(r.frames(120), "once\n");
    assert_eq!(r.frames(240), "");
}

#[test]
fn class_body_timers_belong_to_each_object() {
    let src = "\
class Enemy
    var hp = 3
    every 500 ms do
        hp -= 1
        print(name, hp)
        if hp == 0 then
            destroy.object(self)
        end
    end
end
create.class.Enemy(\"A\", 0, 0)
wait 250 ms
create.class.Enemy(\"B\", 0, 0)
";
    let mut r = run(src);
    assert_eq!(r.frames(30), "A 2\n");
    assert_eq!(r.frames(15), "B 2\n");
    assert_eq!(r.frames(15), "A 1\n");
    assert_eq!(r.frames(15), "B 1\n");
    assert_eq!(r.frames(15), "A 0\n");
    assert_eq!(r.frames(15), "B 0\n");
    // Both destroyed: their timers are gone.
    assert_eq!(r.frames(120), "");
}

#[test]
fn a_destroyed_owner_stops_its_timers_also_while_a_run_waits() {
    let src = "\
class Spawner
    func ready()
        every 1 s do
            print(\"spawn\")
            wait 0.5
            print(\"after\")
        end
    end
end
create.class.Spawner(\"S\", 0, 0)
every 1250 ms do
    destroy.object(\"S\")
    break
end
";
    let mut r = run(src);
    assert_eq!(r.frames(60), "spawn\n");
    // Destroyed at 1.25 s, while the run waits for 1.5 s.
    assert_eq!(r.frames(180), "");
}

#[test]
fn timers_stop_when_the_scene_ends() {
    let main = "\
every 1 s do
    print(\"main tick\")
end
every 1500 ms do
    scene.switch(\"Other\")
end
";
    let other = "print(\"other\")\n";
    let mut r = match open_files(main, other) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    };
    assert_eq!(r.frames(60), "main tick\n");
    let out = r.frames(240);
    assert_eq!(out, "other\n");
}

#[test]
fn every_in_ready_and_top_level_if() {
    let src = "\
var debug = true
if debug then
    every 1 s do print(\"debug\") end
end
func ready()
    every 2 s do print(\"ready\") end
end
";
    let mut r = run(src);
    assert_eq!(r.frames(60), "debug\n");
    assert_eq!(r.frames(60), "debug\nready\n");
}

#[test]
fn every_and_its_units_stay_names_elsewhere() {
    // The example game's `var every = 1.2` and `wait(every)`.
    let src = "\
var every = 0.5
func ready()
    wait(every)
    print(\"waited\", every)
end
";
    let mut r = run(src);
    assert_eq!(r.frames(31), "waited 0.5\n");
    // A function named every.
    let mut r = run("func every(n)\n    print(\"my every\", n)\nend\nevery(3)\nevery 4\n");
    assert_eq!(r.frames(1), "my every 3\nmy every 4\n");
    // `m` and `s` as variables: `every m s do` is every `m` seconds.
    let src = "\
var m = 0.5
var s = 2
print(m * s)
every m s do
    print(\"half\")
end
every s do
    print(\"two\")
end
";
    let mut r = run(src);
    assert_eq!(r.frames(1), "1.0\n");
    assert_eq!(r.frames(29), "half\n");
    // Any expression for the time, read once: changing `s` later changes nothing.
    let src = "\
var delay = 0.25
every delay * 2 s do
    print(\"tick\")
end
delay = 10
";
    let mut r = run(src);
    assert_eq!(r.frames(30), "tick\n");
}

#[test]
fn every_in_the_wrong_place_is_a_compile_error() {
    let cases = [
        (
            "func update(dt)\n    every 1 s do print(1) end\nend\n",
            "every cannot be used in update(dt): it would start a new timer every frame",
        ),
        (
            "class P\n    func draw()\n        every 1 s do end\n    end\nend\n",
            "every cannot be used in draw()",
        ),
        (
            "create.Square(\"A\", 0, 0, 10, 10)\npressed(\"A\")\n    every 1 s do print(1) end\nend\n",
            "every can be written only at the top level of a file, in a class body or in ready()",
        ),
        (
            "func spawn()\n    every 1 s do print(1) end\nend\n",
            "every can be written only at the top level of a file, in a class body or in ready()",
        ),
        (
            "for i in range(3) do\n    every 1 s do print(i) end\nend\n",
            "every can be written only at the top level of a file, in a class body or in ready()",
        ),
        (
            "func ready()\n    while true do\n        every 1 s do end\n        wait 1\n    end\nend\n",
            "every can be written only at the top level of a file, in a class body or in ready()",
        ),
        (
            "every 1 s do\n    every 2 s do print(1) end\nend\n",
            "every can be written only at the top level of a file, in a class body or in ready()",
        ),
    ];
    for (src, wanted) in cases {
        let e = rendered(src);
        assert!(e.contains(wanted), "{src}\n{e}");
        assert!(e.contains("usage: every time unit do ... end"), "{e}");
        assert!(e.contains("example: every 1 s do timer += 1 end"), "{e}");
    }
}

#[test]
fn other_errors_of_every() {
    let e = rendered("every 1 s do\n    return\nend\n");
    assert!(
        e.contains("return cannot be used inside every: write break to stop the timer"),
        "{e}"
    );
    // A function literal inside may return.
    let mut r = run("every 1 s do\n    var f = func() return 5 end\n    print(f())\nend\n");
    assert_eq!(r.frames(60), "5\n");

    let e = rendered("every 0 ms do print(1) end\n");
    assert!(
        e.contains("the time of every must be more than 0, found 0"),
        "{e}"
    );
    let e = rendered("every 1s do print(1) end\n");
    assert!(e.contains("invalid number literal"), "{e}");
    assert!(
        e.contains("note: write a space between the number and the unit: 1 s"),
        "{e}"
    );
    let e = rendered("every 30ms do print(1) end\n");
    assert!(e.contains("30 ms"), "{e}");
    let e = rendered("every 2 sec do print(1) end\n");
    assert!(
        e.contains("unknown time unit 'sec': use ms, s, m or h (no unit means seconds)"),
        "{e}"
    );
    let e = rendered("every 2 s\n    print(1)\nend\n");
    assert!(
        e.contains("every needs a time and do: every 1 s do ... end"),
        "{e}"
    );
    let e = rendered("every do print(1) end\n");
    assert!(e.contains("every needs a time and do"), "{e}");
    // Run-time checks of the time.
    let e = rendered("var t = \"soon\"\nevery t do print(1) end\n");
    assert!(
        e.contains("every needs a number for its time, got string"),
        "{e}"
    );
    let e = rendered("var t = 0\nevery t s do print(1) end\n");
    assert!(
        e.contains("every needs a time greater than 0, got 0"),
        "{e}"
    );
    let e = rendered("var t = math.inf\nevery t do print(1) end\n");
    assert!(e.contains("every needs a finite time"), "{e}");
    // `ready()` called by hand from update(dt) would start a timer every frame.
    let e =
        rendered("func ready()\n    every 1 s do end\nend\nfunc update(dt)\n    ready()\nend\n");
    assert!(
        e.contains(
            "every can be written only at the top level of a file, in a class body or in ready()"
        ),
        "{e}"
    );
}

#[test]
fn an_error_in_a_run_keeps_the_timer() {
    let src = "\
var n = 0
every 1 s do
    n += 1
    if n == 1 then
        var l = []
        print(l[5])
    end
    print(\"run\", n)
end
";
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", src)
        .unwrap()
        .with_file("other.murka", "")
        .unwrap();
    // An exported game logs errors and goes on.
    let config = GameConfig {
        stop_on_error: false,
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    for _ in 0..120 {
        game.frame(DT).unwrap();
    }
    assert_eq!(game.error_count(), 1);
    assert_eq!(out.take(), "run 2\n");
}
