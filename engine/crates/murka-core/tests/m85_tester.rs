//! M8.5 tester: every documented example must compile and run in a project that has the
//! objects, variables, scenes and handlers the examples assume.

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const PNG: &[u8] = include_bytes!("../../../tests/projects/scenes/sprites/player.png");

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Menu: {script: res(\"e.murka\")}, \
    Level1: {script: res(\"e.murka\")}, Level2: {script: res(\"e.murka\")}}\n";

const PRELUDE: &str = "\
create.Square(\"Player\", 0, 0, 50, 50).type = dynamic\n\
create.Square(\"Wall\", 0, 0, 50, 50)\n\
create.Square(\"Coin\", 0, 0, 50, 50)\n\
create.Square(\"Button\", 0, 0, 50, 50)\n\
create.Square(\"Wheel\", 0, 0, 50, 50)\n\
create.Square(\"Balloon\", 0, 0, 50, 50)\n\
create.Square(\"Ghost\", 0, 0, 50, 50)\n\
create.Square(\"Lift\", 0, 0, 50, 50)\n\
create.Square(\"Ground\", 0, 0, 50, 50)\n\
create.Square(\"Avatar\", 0, 0, 50, 50)\n\
create.Square(\"Shadow\", 0, 0, 50, 50)\n\
create.Square(\"Spikes\", 0, 0, 50, 50)\n\
create.Square(\"Left\", 0, 0, 50, 50)\n\
create.Square(\"Jump\", 0, 0, 50, 50)\n\
create.Square(\"PlayButton\", 0, 0, 50, 50)\n\
create.Circle(\"Ball\", 0, 0, 25)\n\
create.Scroll(\"Shop\", 0, 0, 400, 400)\ncreate.Scroll(\"Gallery\", 0, 0, 400, 400)\n\
create.Scroll(\"Map\", 0, 0, 400, 400)\ncreate.Square(\"Skin1\", 0, 0, 50, 50)\n\
create.Square(\"Skin2\", 0, 0, 50, 50)\ncreate.Square(\"Back\", 0, 0, 50, 50)\n\
create.Joystick(\"Move\", 0, 0, 400, 400, 100)\ncreate.Square(\"Cat\", 0, 0, 50, 50)\n\
create.Square(\"Arrow\", 0, 0, 50, 50)\n\
create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")\n\
create.Group(\"Menu\", PlayButton, Score)\n\
load.audio(\"Music\", \"music.wav\")\nload.audio(\"Jump\", \"music.wav\")\n\
create.Animation(\"CatRun\", \"cat1.png\", \"cat2.png\")\n\
var score = 5\nvar lives = 3\nglobal hp = 100\nvar items = [\"key\", \"Bat\", \"a\"]\n\
var enemies = [\"a\"]\nvar stats = {hp: 1}\nvar names = [\"a\", \"b\"]\nvar scores = [3, 1]\n\
var file = \"a.png\"\nvar line = \"a:b\"\nvar name = \"Enemy_1\"\nvar answer = \" x \"\n\
var dx = 3\nvar dy = 4\nvar a = 1\nvar b = 2\nvar x = 1\n";

fn open(main: &str) -> Game {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("e.murka", "")
        .unwrap()
        // A collision file for the `collision` examples (M14.1).
        .with_file(
            "collisions/cat.mcol",
            "mcol 1\nsize = [50, 50]\nshapes = [{circle: [0, 0, 25]}]\n",
        )
        .unwrap()
        // Frames for the animation examples (M12).
        .with_file("cat1.png", PNG)
        .unwrap()
        .with_file("cat2.png", PNG)
        .unwrap()
        // A real sound for the `Music.*` examples (M11).
        .with_file(
            "music.wav",
            std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../murka-audio/tests/fixtures/tone_mono.wav"
            ))
            .unwrap(),
        )
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    game.set_output(Box::new(BufferSink::new()));
    game
}

fn run(main: &str, tap: bool) -> Result<(), String> {
    let mut game = open(main);
    let mut r = game.start().map(|_| ());
    if r.is_ok() && tap {
        game.tap("Player");
    }
    for _ in 0..3 {
        if r.is_err() {
            break;
        }
        r = game.frame(DT).map(|_| ());
    }
    match r {
        Ok(()) => Ok(()),
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => Err(t),
        Err(e) => Err(e.to_string()),
    }
}

/// Examples that need a file that does not exist in the test project.
fn is_asset_error(text: &str) -> bool {
    text.contains("there is no file")
        // `create.Picture` names a picture the test project does not have (M14)
        || text.contains("there is no picture")
        || text.contains("sounds are not available")
        || text.contains("needs physics, which is not available yet")
        // the example needs a texture / a finger / an `other` object that the test lacks
        || text.contains("has no texture")
        || text.contains("has no collision file")
        || text.contains("has no finger")
        || text.contains("nil has no field")
        || text.contains("destroy.object needs an object or its name, got nil")
}

#[test]
fn every_documented_example_runs() {
    let docs: Vec<_> = {
        let mut g = open("");
        g.vm().docs().all()
    };
    let mut failures = Vec::new();
    let mut ok = 0;
    let mut asset = 0;
    for d in docs {
        if d.example.is_empty() {
            continue;
        }
        let ex = d.example;
        // Drop the prelude's variable the example declares itself.
        let mut prelude = PRELUDE.to_owned();
        if let Some(rest) = ex.strip_prefix("var ") {
            let n: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
            prelude = prelude
                .lines()
                .filter(|l| {
                    !(l.starts_with(&format!("var {n} ="))
                        || l.starts_with(&format!("global {n} =")))
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
        }
        let prelude = format!("{prelude}class Enemy\nend\n");
        let wrapped = if d.name.starts_with("Event.") || d.name == "Touch.id" {
            format!(
                "{prelude}func pressed(\"Player\")\n    {}\nend\n",
                ex.replace("then jump(", "then Player.jump(")
            )
        } else if ex.starts_with("func ") {
            format!("{prelude}{ex}\n")
        } else if ex.contains("self")
            || ex.contains("jump(")
            || ex.contains("move(")
            || ex.contains("isGrounded")
        {
            // A dynamic object, so `jump(500)` examples can jump (M10).
            format!(
                "{prelude}class K\n    type = dynamic\n    func ready()\n        {ex}\n    end\nend\ncreate.class.K(\"K\", 0, 0)\n"
            )
        } else if ex.starts_with("draw.") {
            format!("{prelude}func draw()\n    {ex}\nend\n")
        } else if ex.starts_with("create.class.Player") {
            format!(
                "{prelude}class Player2\nend\n{}\n",
                ex.replace("Player(", "Player2(")
            )
        } else {
            format!("{prelude}{ex}\n")
        };
        let tapped = wrapped.contains("func pressed(\"Player\")");
        match run(&wrapped, tapped) {
            Ok(()) => ok += 1,
            Err(t) if is_asset_error(&t) => asset += 1,
            Err(t) => failures.push(format!("[{}] {}\n{}", d.name, ex, t)),
        }
    }
    println!(
        "examples ok: {ok}, needing assets: {asset}, failing: {}",
        failures.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n------\n"));
}

/// (required, optional, variadic) parameter counts from a usage string like
/// `draw.rect(x, y, width, height, color = white)`.
fn arity(usage: &str) -> Option<(usize, usize, bool)> {
    let open = usage.find('(')?;
    let close = usage.rfind(')')?;
    let inner = usage[open + 1..close].trim();
    if inner.is_empty() {
        return Some((0, 0, false));
    }
    let (mut req, mut opt, mut var) = (0, 0, false);
    for p in inner.split(',') {
        let p = p.trim();
        if p == "..." {
            var = true;
        } else if p.contains('=') || p.starts_with('[') {
            opt += 1;
        } else {
            req += 1;
        }
    }
    Some((req, opt, var))
}

fn is_arity_error(t: &str) -> bool {
    t.contains(" takes ") && t.contains(" argument")
}

#[test]
fn documented_arity_matches_the_natives() {
    let docs: Vec<_> = {
        let mut g = open("");
        g.vm().docs().all()
    };
    let mut bad = Vec::new();
    for d in docs {
        if !matches!(
            d.kind,
            murka_lang::DocKind::Function | murka_lang::DocKind::Method
        ) {
            continue;
        }
        let Some((req, opt, var)) = arity(d.usage) else {
            continue;
        };
        let callee = if let Some(m) = d.name.strip_prefix("list.") {
            format!("items.{m}")
        } else if let Some(m) = d.name.strip_prefix("string.") {
            format!("name.{m}")
        } else if let Some(m) = d.name.strip_prefix("map.") {
            format!("stats.{m}")
        } else if let Some(m) = d.name.strip_prefix("GameObject.") {
            format!("Player.{m}")
        } else if let Some(m) = d.name.strip_prefix("Sound.") {
            format!("Music.{m}")
        } else if let Some(m) = d.name.strip_prefix("Animation.") {
            format!("Player.animation.{m}")
        } else if let Some(m) = d.name.strip_prefix("isTouching.") {
            format!("Player.isTouching.{m}")
        } else if d.name.starts_with("Texture.")
            || d.name == "create.Scene"
            || d.name == "wait"
            || d.name == "input"
            // two usages in one line / variadic with a file per argument
            || d.name == "range"
            || d.name == "create.Animation"
            // `objects...` may be none at all (members can be given later)
            || d.name == "create.Group"
            || d.name == "create.group"
            || d.name.starts_with("Group.")
        {
            continue;
        } else {
            d.name.to_owned()
        };
        let args = |n: usize| (0..n).map(|_| "1").collect::<Vec<_>>().join(", ");
        let mut tries: Vec<(usize, bool)> = vec![(req, false), (req + opt, false)];
        // variadic usages (`print(value, ...)`, `math.max(a, b, ...)`) are documented loosely
        if req > 0 && !var {
            tries.push((req - 1, true));
        }
        if !var {
            tries.push((req + opt + 1, true));
        }
        for (n, want_err) in tries {
            let src = format!("{PRELUDE}{callee}({})\n", args(n));
            let r = run(&src, false);
            let arity_err = r.as_ref().err().is_some_and(|t| is_arity_error(t));
            if arity_err != want_err {
                bad.push(format!(
                    "[{}] usage `{}` called with {n} args: expected arity error = {want_err}, got {:?}",
                    d.name, d.usage, r.err().map(|t| t.lines().next().unwrap_or("").to_owned())
                ));
            }
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

// ---- xy.smooth ------------------------------------------------------------------------

/// Runs `main` for `frames` frames of 1/60 s and returns the printed lines.
fn output_of(main: &str, frames: usize) -> Vec<String> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("e.murka", "")
        .unwrap();
    let mut game = Game::open(
        Box::new(vfs),
        GameConfig {
            random_seed: Some(1),
            ..GameConfig::default()
        },
    )
    .unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    for _ in 0..frames {
        game.frame(DT).unwrap();
    }
    out.contents().lines().map(str::to_owned).collect()
}

const SQ: &str = "create.Square(\"A\", 0, 0, 50, 50)\n";

#[test]
fn xy_smooth_moves_both_axes_and_ends_exactly() {
    let src = format!("{SQ}A.xy.smooth = 100, 200, 1\nfunc update(dt)\n    print(A.x, A.y)\nend\n");
    let lines = output_of(&src, 70);
    let last = lines.last().unwrap();
    assert_eq!(last, "100.0 200.0", "after 70 frames (> 1 s): {last}");
    // halfway (frame 30): both axes strictly between start and target, y twice as far as x
    let mid: Vec<f64> = lines[29].split(' ').map(|v| v.parse().unwrap()).collect();
    assert!(
        mid[0] > 0.0 && mid[0] < 100.0 && mid[1] > 0.0 && mid[1] < 200.0,
        "{mid:?}"
    );
    assert!((mid[1] - 2.0 * mid[0]).abs() < 1e-6, "{mid:?}");
}

#[test]
fn x_smooth_after_xy_smooth_replaces_only_x() {
    // xy goes to (100, 200) over 1 s; after 0.25 s x is sent to -100 in 0.25 s: y continues.
    let src = format!(
        "{SQ}A.xy.smooth = 100, 200, 1\nvar n = 0\nfunc update(dt)\n    n += 1\n    if n == 15 then A.x.smooth = -100, 0.25 end\n    print(A.x, A.y)\nend\n"
    );
    let lines = output_of(&src, 70);
    assert_eq!(lines.last().unwrap(), "-100.0 200.0", "{:?}", &lines[60..]);
}

#[test]
fn y_smooth_after_xy_smooth_keeps_x_going() {
    let src = format!(
        "{SQ}A.xy.smooth = 100, 200, 1\nvar n = 0\nfunc update(dt)\n    n += 1\n    if n == 15 then A.y.smooth = 0, 0.25 end\n    print(A.x, A.y)\nend\n"
    );
    let lines = output_of(&src, 70);
    assert_eq!(lines.last().unwrap(), "100.0 0.0", "{:?}", &lines[60..]);
}

#[test]
fn xy_smooth_zero_time_is_immediate_and_new_xy_replaces_old() {
    let src = format!(
        "{SQ}A.xy.smooth = 10, 20, 0\nprint(A.x, A.y)\nA.xy.smooth = 1000, 1000, 5\nA.xy.smooth = 5, 6, 0.5\nfunc update(dt)\n    print(A.x, A.y)\nend\n"
    );
    let lines = output_of(&src, 40);
    assert_eq!(lines.last().unwrap(), "5.0 6.0", "{lines:?}");
}

#[test]
fn xy_smooth_on_text_object_and_after_destroy() {
    let src = "create.Text(\"T\", 0, 0, 1, RGB(1,2,3), \"hi\")\nT.xy.smooth = 10, 10, 0.1\nfunc update(dt)\n    print(T.x)\nend\n";
    assert_eq!(output_of(src, 10).last().unwrap(), "10.0");
    // object destroyed while a smooth change runs: no crash
    let src = format!("{SQ}A.xy.smooth = 10, 10, 1\ndestroy.object(\"A\")\nfunc update(dt) end\n");
    output_of(&src, 5);
}

#[test]
fn xy_smooth_paused_game_stops() {
    let src = format!(
        "{SQ}game.paused = true\nA.xy.smooth = 10, 10, 0.1\nfunc update(dt)\n    print(A.x)\nend\n"
    );
    let lines = output_of(&src, 30);
    assert!(
        lines.iter().all(|l| l == "0") || lines.is_empty(),
        "{lines:?}"
    );
}

#[test]
fn smooth_color_with_rgb_value() {
    // `color` is listed as smoothable and RGB(...) is the documented way to write a color.
    let src = format!("{SQ}A.color.smooth = RGB(255, 0, 0), 0.5\n");
    let r = run(&src, false);
    assert!(r.is_ok(), "{}", r.unwrap_err());
}

#[test]
fn smooth_color_with_numbers_works() {
    let src = format!(
        "{SQ}A.color.smooth = 255, 0, 0, 0.5\nfunc update(dt)\n    print(A.color.r)\nend\n"
    );
    assert_eq!(output_of(&src, 40).last().unwrap(), "255.0");
}

#[test]
fn smooth_of_unsmoothable_name_says_so() {
    let r = run(&format!("{SQ}A.name.smooth = \"b\", 1\n"), false).unwrap_err();
    assert!(r.contains("cannot change smoothly"), "{r}");
}

// ---- hints in errors --------------------------------------------------------------------

#[test]
fn caught_message_has_no_hints_even_for_engine_errors() {
    let src = format!(
        "{SQ}try\n    A.size = 5\ncatch e\n    print(e.message)\nend\ntry\n    A.mov(1, 2)\ncatch e\n    print(e.message)\nend\ntry\n    create.Square(1, 0, 0, 5, 5)\ncatch e\n    print(e.message)\nend\n"
    );
    for l in output_of(&src, 1) {
        assert!(
            !l.contains("usage:")
                && !l.contains("example:")
                && !l.contains("note:")
                && !l.contains('\n'),
            "{l}"
        );
    }
}

#[test]
fn runtime_errors_in_handlers_and_fibers_keep_hints() {
    let src = format!("{SQ}func pressed(\"A\")\n    A.mov(1, 2)\nend\n");
    let mut game = open(&src);
    game.start().unwrap();
    game.tap("A");
    let r = game.frame(DT);
    let text = match r {
        Err(GameError::Script(t)) => t,
        other => panic!("expected script error, got {other:?}"),
    };
    assert!(
        text.contains("did you mean 'move'?") && text.contains("usage: obj.move(dx, dy)"),
        "{text}"
    );

    let src = format!("{SQ}func ready()\n    wait(0.02)\n    A.size = 5\nend\n");
    let text = run(&src, false).unwrap_err();
    assert!(text.contains("usage: obj.size = width, height"), "{text}");
}

#[test]
fn hint_blocks_are_at_most_six_lines_and_never_repeat() {
    // every distinct error from a pile of mistakes: count hint lines per error
    let mistakes = [
        "create.Square(\"A\", 0)",
        "create(\"A\")",
        "destroy()",
        "camera.foo",
        "game.foo",
        "math.foo",
        "random.foo",
        "touch.foo",
        "device.foo",
        "hardware.foo",
        "save.foo",
        "scene.foo",
        "load.foo",
        "find.foo",
        "draw.foo",
        "screen.foo",
        "create.Text(\"T\", 0, 0, 255, 0, 0, \"hi\")",
    ];
    for m in mistakes {
        let text = run(&format!("{PRELUDE}{m}\n"), false).unwrap_err();
        // hint lines: everything after the caret line, up to the `at ...` trace
        let caret_at = text
            .lines()
            .position(|l| l.trim_start().starts_with("| ") && l.contains('^'))
            .expect(&text);
        let hint_lines = text
            .lines()
            .skip(caret_at + 1)
            .take_while(|l| !l.trim_start().starts_with("at "))
            .count();
        assert!(hint_lines <= 6, "{m}: {hint_lines} hint lines\n{text}");
        let usage_blocks = text.matches("usage:").count();
        assert!(usage_blocks <= 1, "{m}: repeated usage block\n{text}");
    }
}

#[test]
fn lifecycle_callbacks_with_wrong_parameters_have_a_location_and_a_right_hint() {
    // The engine calls update(dt) with one argument and ready(), draw() with none.
    let t = run("func update(dt, x)\nend\n", false).unwrap_err();
    assert!(t.contains("main.murka:1"), "no source location:\n{t}");
    let t = run("func draw(dt)\nend\n", false).unwrap_err();
    assert!(
        !t.contains("usage: draw(dt)"),
        "hint contradicts the engine (draw takes no argument):\n{t}"
    );
    assert!(t.contains("main.murka:1"), "no source location:\n{t}");
}

#[test]
fn player_case_typo_suggests_the_object() {
    let t = run(&format!("{SQ}a.x = 5\n"), false).unwrap_err();
    assert!(t.contains("'A'") || t.contains("case"), "{t}");
}

#[test]
fn object_destroy_method_points_to_destroy_object() {
    let t = run(&format!("{SQ}A.destroy()\n"), false).unwrap_err();
    assert!(t.contains("destroy.object"), "{t}");
}

#[test]
fn nil_object_assignment_mentions_find() {
    let t = run("find.object(\"Nope\").x = 5\n", false).unwrap_err();
    assert!(t.contains("Nope") || t.contains("find.object"), "{t}");
}

#[test]
fn engine_property_errors_of_modules_have_usage() {
    for src in [
        "camera.zoom = \"a\"\n",
        "game.paused = 1\n",
        "camera.offset = 5\n",
    ] {
        let t = run(src, false).unwrap_err();
        assert!(t.contains("usage:"), "{src:?}:\n{t}");
    }
}

#[test]
fn smooth_value_errors_have_usage() {
    for src in ["A.alpha.smooth = \"a\", 1\n", "A.alpha.smooth = 0, -1\n"] {
        let t = run(&format!("{SQ}{src}"), false).unwrap_err();
        assert!(t.contains("usage:"), "{src:?}:\n{t}");
    }
}

#[test]
fn xy_with_text_values_is_not_described_as_list() {
    let t = run(&format!("{SQ}A.xy = 1, 2, 3\n"), false).unwrap_err();
    assert!(
        !t.contains("found list"),
        "a beginner never wrote a list:\n{t}"
    );
}

#[test]
fn color_text_name_gets_a_usage_hint() {
    let t = run(&format!("{SQ}A.color = \"red\"\n"), false).unwrap_err();
    assert!(t.contains("usage:") || t.contains("example:"), "{t}");
}

#[test]
fn internal_type_names_do_not_leak() {
    for src in [
        "create.class(\"P\", 0, 0)\n",
        "create.shape.Triangle(\"A\", 0, 0, 1)\n",
    ] {
        let t = run(src, false).unwrap_err();
        assert!(
            !t.contains("ClassFactory") && !t.contains("ShapeFactory has"),
            "{src:?}:\n{t}"
        );
    }
}
