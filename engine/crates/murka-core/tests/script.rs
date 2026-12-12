//! M5 part B: MurkaPL connected to the headless engine (`docs/engine-api.md`). Fixture
//! projects under `engine/tests/projects` and small in-memory projects run N frames; the
//! tests compare printed output, object state and `DrawList` snapshots.

use std::path::PathBuf;

use murka_core::{DirVfs, Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::{BufferSink, Value};

const DT: f64 = 1.0 / 60.0;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name)
}

fn config() -> GameConfig {
    GameConfig {
        random_seed: Some(1),
        // MURKA_GC_STRESS=1 runs every test with a collection on every allocation.
        gc_stress: std::env::var_os("MURKA_GC_STRESS").is_some(),
        ..GameConfig::default()
    }
}

fn open_dir(name: &str) -> (Game, BufferSink) {
    let vfs = DirVfs::new(fixture(name)).unwrap();
    let mut game = Game::open(Box::new(vfs), config()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

/// A project with `main.murka` (and `other.murka`, the script of scene `Other`).
fn project(files: &[(&str, &str)]) -> MemoryVfs {
    let mut vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("other.murka", "")
        .unwrap()
        // A real 2×2 PNG: pictures are decoded since M6.
        .with_file(
            "pic.png",
            &include_bytes!("../../../tests/projects/scenes/sprites/player.png")[..],
        )
        .unwrap();
    for (path, text) in files {
        vfs = vfs.with_file(path, *text).unwrap();
    }
    vfs
}

fn open_with(files: &[(&str, &str)], config: GameConfig) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(project(files)), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn start(files: &[(&str, &str)]) -> (Game, BufferSink) {
    let (mut game, out) = open_with(files, config());
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    (game, out)
}

/// Like [`start`] in an exported game: errors do not stop it and out-of-range values are
/// clamped instead of being errors (`engine-api.md` §4.3).
fn start_exported(files: &[(&str, &str)]) -> (Game, BufferSink) {
    let config = GameConfig {
        stop_on_error: false,
        ..config()
    };
    let (mut game, out) = open_with(files, config);
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    (game, out)
}

fn frames(game: &mut Game, n: usize) {
    for _ in 0..n {
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
}

/// Runs `main.murka`; the first error that stops the game.
fn script_error(main: &str, n: usize) -> String {
    let (mut game, _) = open_with(&[("main.murka", main)], config());
    let mut result = game.start();
    for _ in 0..n {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => text,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("expected an error"),
    }
}

fn compile_error(main: &str) -> String {
    let (mut game, _) = open_with(&[("main.murka", main)], config());
    match game.start() {
        Err(GameError::Compile(text)) => text,
        Err(e) => panic!("expected a compile error, got {}", e.render()),
        Ok(()) => panic!("expected a compile error"),
    }
}

fn x_of(game: &Game, name: &str) -> f64 {
    let w = game.world();
    let id = w.tree.find_by_name(name).unwrap();
    w.tree.get(id).unwrap().kind.object().unwrap().x
}

// ---- fixtures ----------------------------------------------------------------------------

/// The two-button player is a dynamic body (M10): `move` goes through Box2D's 32-bit
/// positions, so its position is equal up to float noise.
#[track_caller]
fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 0.01, "got {got}, want {want}");
}

#[test]
fn two_buttons_with_injected_holds() {
    let (mut game, _) = open_dir("two-buttons");
    game.start().unwrap();
    frames(&mut game, 1);
    near(x_of(&game, "Player"), 300.0);
    // One `hold` per physics step (60 Hz): 10 frames of 1/60 s move by 10 * 5 pixels.
    game.press("InLeft");
    frames(&mut game, 10);
    near(x_of(&game, "Player"), 250.0);
    game.release("InLeft");
    game.press("InRight");
    frames(&mut game, 4);
    game.release("InRight");
    frames(&mut game, 3);
    // The release frame runs no hold: the press frames moved 4 steps.
    near(x_of(&game, "Player"), 270.0);
    // 18 frames of falling (it is dynamic and nothing holds it up since M10). Physics
    // objects are drawn between their last two steps (render interpolation): with frames
    // of exactly one step the drawing shows the pose before the last step (17 steps of
    // falling), while scripts see the real one.
    assert_eq!(
        game.snapshot(),
        "clear #1d1d26ff design 720x1280 camera (0, 0) zoom 1\n\
         world \"Player\" sprite \"sprites/player.jpg\" at (270, 260.085) size (8, 8) rot 0 \
         round 0 tscale 1 #ffffffff\n\
         world \"InLeft\" rect at (-300, -100) size (100, 100) rot 0 round 0 #ffffffff\n\
         world \"InRight\" rect at (-150, -100) size (100, 100) rot 0 round 0 #ffffffff\n"
    );
    assert_eq!(game.error_count(), 0);
}

#[test]
fn scene_switch_globals_and_wait() {
    let (mut game, out) = open_dir("scene-switch");
    game.start().unwrap();
    frames(&mut game, 2);
    assert_eq!(out.take(), "menu, visit 1\n");
    game.tap("Play");
    frames(&mut game, 1);
    assert_eq!(out.take(), "play pressed\n");
    // wait(0.5), then the switch at the end of that frame.
    frames(&mut game, 30);
    assert_eq!(out.take(), "level, visits 1, score 0\n");
    assert_eq!(game.world().current_scene().unwrap().name, "Level");
    frames(&mut game, 60 * 3);
    assert_eq!(out.take(), "score 1\nscore 2\nscore 3\nmenu, visit 2\n");
    // Back in the menu: the global kept its value (its initializer ran only once).
    game.tap("Play");
    frames(&mut game, 31);
    assert_eq!(
        out.take(),
        "play pressed\nlevel, visits 2, score 3\n",
        "score survives the switch too"
    );
    frames(&mut game, 60 * 3);
    // Score 3 → 6, then game.restart(): globals start again.
    assert_eq!(out.take(), "score 4\nscore 5\nscore 6\nmenu, visit 1\n");
    assert_eq!(game.world().current_scene().unwrap().name, "Menu");
}

#[test]
fn classes_create_smooth_find_destroy() {
    let (mut game, out) = open_dir("classes");
    game.start().unwrap();
    assert_eq!(
        out.take(),
        "Hero ready with 3 lives at 0.0, 0.0\nenemies: 2\n"
    );
    frames(&mut game, 1);
    let snapshot = game.snapshot();
    assert!(
        snapshot.contains("world \"Enemy\" circle at (100, 50) r 20 #ffffffff"),
        "{snapshot}"
    );
    assert!(
        snapshot.contains("fixed scene rect at (-285, 590) size (30, 20)"),
        "{snapshot}"
    );
    // Tapping the name hits the oldest "Enemy" (names work like tags).
    game.tap("Enemy");
    frames(&mut game, 1);
    assert_eq!(out.take(), "Enemy at 100.0 was hit\n");
    frames(&mut game, 58);
    assert_eq!(
        out.take(),
        "alpha 0.0, x 59.0\nenemies left: 1\nenemies after destroy.class: 0\n"
    );
    frames(&mut game, 1);
    assert_eq!(
        game.snapshot(),
        "clear #1d1d26ff design 720x1280 camera (0, 0) zoom 1\n\
         fixed scene rect at (-285, 590) size (30, 20) rot 0 round 0 #00ff00ff\n"
    );
}

#[test]
fn mscn_scripts_get_instances_and_fields() {
    let (mut game, _) = open_dir("scenes");
    game.start().unwrap();
    game.tap("PlayButton");
    frames(&mut game, 2);
    assert_eq!(game.world().current_scene().unwrap().name, "Level");
    let id = game.world().tree.find_by_name("Hero").unwrap();
    let value = game.object("Hero").unwrap();
    let vm = game.vm();
    assert_eq!(vm.type_name(value), "Player");
    assert!(matches!(vm.instance_field(value, "speed"), Some(Value::Float(f)) if f == 250.0));
    // Values placed in the scene win over the class body.
    let w = game.world();
    assert_eq!(
        w.tree.get(id).unwrap().kind.object().unwrap().rotation,
        90.0
    );
}

#[test]
fn check_fixtures() {
    for name in ["two-buttons", "scenes", "scene-switch", "classes"] {
        let report = check_project(Box::new(DirVfs::new(fixture(name)).unwrap()));
        assert_eq!(report.errors, 0, "{name}: {}", report.text);
        assert!(report.scripts > 0, "{name}");
    }
}

// ---- names, objects and properties -------------------------------------------------------

#[test]
fn properties_parts_and_clamping() {
    let (_, out) = start_exported(&[(
        "main.murka",
        r##"
create.Square("Box", 10, 20, 100, 50)
Box.alpha -= 150
print(Box.alpha)
Box.alpha = 60
Box.alpha += 70
print(Box.alpha, Box.xy, Box.size)
Box.color = "#ff8000"
Box.color.g += 500
print(Box.color.r, Box.color.g, Box.color.b, Box.color.a)
Box.color = RGBA(1, 2, 3, 40)
print(Box.color.a)
Box.texture = load.texture("pic.png")
Box.texture.scale = 2
print(Box.texture.scale, Box.shape, Box.type)
Box.type = dynamic
Box.body.canRotate = false
print(Box.type, Box.body.canRotate, Box.groundCheck.angle)
Box.texture = nil
print(Box.texture)
Box.x = 0 / 0.0
print(Box.x)
# Computed channels are clamped (literals out of range are compile errors, L15).
var big = 300
c = RGB(big, 0 - 5, 7)
print(c.r, c.g, c.b, type(c))
"##,
    )]);
    assert_eq!(
        out.contents(),
        "0.0\n100.0 [10.0, 20.0] [100.0, 50.0]\n255.0 255.0 0.0 100.0\n40.0\n\
         2.0 Square nil\ndynamic false 45.0\nnil\n0.0\n255.0 0.0 7.0 Color\n"
    );
}

#[test]
fn shared_names_and_identity() {
    let (_, out) = start(&[(
        "main.murka",
        r##"
a = create.Square("Enemy", 1, 0, 10, 10)
b = create.Circle("Enemy", 2, 0, 5)
print(Enemy.x, Enemy == a, find.object("Enemy") == a, find.object("Nope"))
destroy.object("Enemy")
print(Enemy.x, Enemy == b)
try
    print(a.x)
catch e
    print(e.message)
end
destroy.object(a)
print(len(find.class("GameObject")))
"##,
    )]);
    assert_eq!(
        out.contents(),
        "1.0 true true nil\n2.0 true\nobject 'Enemy' was destroyed\n1\n"
    );
}

#[test]
fn missing_objects_are_runtime_errors() {
    let e = script_error(
        "create.Square(\"A\", 0, 0, 1, 1)\ndestroy.all()\nprint(A.x)\n",
        0,
    );
    assert!(
        e.contains("there is no object named 'A' in this scene"),
        "{e}"
    );
    // A typo stays a compile error.
    let e = compile_error("create.Square(\"Player\", 0, 0, 1, 1)\nPlyaer.x = 1\n");
    assert!(e.contains("Plyaer"), "{e}");
}

#[test]
fn class_body_init_and_create_order() {
    let (_, out) = start(&[
        (
            "main.murka",
            "p = create.class.Player(\"P\", 5, 6, 7)\nprint(p.x, p.hp, type(p))\nq = create.Player(\"Q\", 1, 2, 3)\nprint(Q.hp)\n",
        ),
        (
            "player.murka",
            "class Player\n    var hp = 0\n    x = 100\n    func init(hp)\n        self.hp = hp\n        print(\"init\", x)\n    end\n    func ready()\n        print(\"ready\", name, x)\n    end\nend\n",
        ),
    ]);
    assert_eq!(
        out.contents(),
        "init 100.0\nready P 5.0\n5.0 7 Player\ninit 100.0\nready Q 1.0\n3\n"
    );
}

#[test]
fn create_square_with_a_square_class_is_unclear() {
    // A compile error (engine-api.md §6.1), with the position of the call.
    let e = script_error("class Square\nend\ncreate.Square(\"A\", 0, 0, 1, 1)\n", 0);
    assert!(
        e.contains("'Square' is both a shape and your class: write create.shape.Square(...) or create.class.Square(...)"),
        "{e}"
    );
    assert!(
        e.contains("main.murka:3:1") && !e.contains("runtime error"),
        "{e}"
    );
    let e = script_error(
        "class Circle\nend\nfunc f()\n create.Circle(\"A\", 0, 0, 1)\nend\n",
        0,
    );
    assert!(
        e.contains("'Circle' is both a shape") && e.contains("main.murka:4"),
        "{e}"
    );
    // A local named `create` is not the engine module.
    let (_, out) = start(&[(
        "main.murka",
        "class Square\nend\nclass Maker\n    func Square(n)\n        return n\n    end\nend\n\
         func f(create)\n    return create.Square(1)\nend\nprint(f(Maker()))\n",
    )]);
    assert_eq!(out.contents(), "1\n");
    let (_, out) = start(&[(
        "main.murka",
        "class Square\n    func ready()\n        print(\"class\")\n    end\nend\ncreate.shape.Square(\"A\", 0, 0, 1, 1)\ncreate.class.Square(\"B\", 0, 0)\nprint(A.shape, B.shape)\n",
    )]);
    assert_eq!(out.contents(), "class\nSquare nil\n");
}

#[test]
fn later_milestones_say_so() {
    // (`jump` and `isGrounded` work since M10: tests/m10_physics.rs; sounds since M11:
    // tests/m11_audio.rs.)
    // (Animations work since M12: tests/m12_runtime.rs.)
    let e = script_error("create.Animation(\"Run\", \"a.png\")\n", 0);
    assert!(e.contains("there is no file 'a.png'"), "{e}");
    let e = script_error("scene.load(\"Other\")\n", 0);
    assert!(e.contains("scene.preload"), "{e}");
}

#[test]
fn device_and_hardware_come_from_the_host() {
    let main = "print(device.model, device.manufacturer, device.os, device.osVersion)\n\
                print(hardware.cpu, hardware.gpu, hardware.ram, type(hardware.ram))\n";
    let (mut game, out) = open_with(&[("main.murka", main)], config());
    game.engine.world.device = murka_core::engine::DeviceInfo {
        model: "Pixel 7".into(),
        manufacturer: "Google".into(),
        os: "Android".into(),
        os_version: "14".into(),
        cpu: "Tensor G2".into(),
        gpu: "Mali-G710".into(),
        ram_mb: 7680,
    };
    game.start().unwrap();
    assert_eq!(
        out.contents(),
        "Pixel 7 Google Android 14\nTensor G2 Mali-G710 7680 int\n"
    );
    // Unknown values are empty texts and 0; the modules are read-only.
    let (_, out) = start(&[("main.murka", "print(len(device.model), hardware.ram)\n")]);
    assert_eq!(out.contents(), "0 0\n");
    let e = script_error("device.model = \"x\"\n", 0);
    assert!(e.contains("model"), "{e}");
}

#[test]
fn move_is_a_plain_move_until_physics() {
    let (game, _) = start(&[(
        "main.murka",
        "create.Square(\"A\", 0, 0, 1, 1)\nA.move(-5, 2)\nA.move(-5, 2)\n",
    )]);
    assert_eq!(x_of(&game, "A"), -10.0);
}

// ---- callbacks, handlers, wait -----------------------------------------------------------

#[test]
fn callbacks_order_and_dt() {
    let (mut game, out) = start(&[
        (
            "main.murka",
            "create.class.Mover(\"M\", 0, 0)\nfunc update(dt)\n    print(\"scene update\")\nend\nfunc physicsUpdate(dt)\n    print(\"scene physics\", dt == 1 / 60)\nend\n",
        ),
        (
            "mover.murka",
            "class Mover\n    func update(dt)\n        print(\"mover update\")\n    end\n    func physicsUpdate(dt)\n        print(\"mover physics\")\n    end\nend\n",
        ),
    ]);
    frames(&mut game, 1);
    assert_eq!(
        out.contents(),
        "scene physics true\nmover physics\nscene update\nmover update\n"
    );
}

#[test]
fn wait_is_not_allowed_in_per_frame_callbacks() {
    let e = script_error("func update(dt)\n    wait(1)\nend\n", 1);
    assert!(e.contains("wait does not work in update(dt)"), "{e}");
    let e = script_error("func draw()\n    wait\nend\n", 1);
    assert!(e.contains("wait does not work in draw()"), "{e}");
    // ready() of an object made by create.class may wait (user decision, engine-api.md
    // §22.1): it runs inside the create call until its first wait.
    let (mut game, out) = start(&[(
        "main.murka",
        "class A\n    func ready()\n        print(\"ready\")\n        wait(1)\n        print(\"later\")\n    end\nend\n\
         create.class.A(\"A\", 0, 0)\nprint(\"created\")\n",
    )]);
    assert_eq!(out.take(), "ready\ncreated\n");
    frames(&mut game, 61);
    assert_eq!(out.take(), "later\n");
}

#[test]
fn wait_follows_time_scale_and_pause() {
    let (mut game, out) = start(&[(
        "main.murka",
        "game.timeScale = 2\nwait(1)\nprint(\"one\")\ngame.paused = true\nwait(0.1)\nprint(\"never while paused\")\n",
    )]);
    frames(&mut game, 29);
    assert_eq!(out.take(), "");
    frames(&mut game, 1);
    assert_eq!(out.take(), "one\n");
    frames(&mut game, 120);
    assert_eq!(out.take(), "");
    assert!(game.world().game.paused);
}

#[test]
fn handlers_run_on_fibers_and_stop_with_their_object() {
    let (mut game, out) = start(&[(
        "main.murka",
        r##"
class Blinker
    func pressed()
        print("pressed", event.object == self)
        while true do
            wait(0.5)
            print("blink")
        end
    end
    func pressed("Other")
        print("class handler for", event.object.name)
    end
end
create.class.Blinker("B", 0, 0)
create.Square("Other", 0, 0, 1, 1)

func pressed("B")
    print("file handler")
end

func released("B")
    print("released")
    destroy.object("B")
end
"##,
    )]);
    game.press("B");
    frames(&mut game, 1);
    assert_eq!(out.take(), "pressed true\nfile handler\n");
    frames(&mut game, 30);
    assert_eq!(out.take(), "blink\n");
    game.release("B");
    frames(&mut game, 60);
    assert_eq!(
        out.take(),
        "released\n",
        "the waiting code stopped with its object"
    );
    game.tap("Other");
    frames(&mut game, 1);
    // The class handler runs for every Blinker; there is none left.
    assert_eq!(out.take(), "");
}

#[test]
fn draw_only_inside_draw() {
    let e = script_error("draw.rect(0, 0, 1, 1)\n", 0);
    assert!(
        e.contains("draw.rect can only be used inside func draw()"),
        "{e}"
    );
    let e = script_error(
        "create.Square(\"A\", 0, 0, 1, 1)\nfunc draw()\n    A.x = 5\nend\n",
        1,
    );
    assert!(e.contains("draw() must not change the game"), "{e}");
    let (mut game, _) = start(&[(
        "main.murka",
        r##"
class Bar
    shape = "Square"
    func draw()
        draw.line(0, 0, 10, 0, 2, "#ff0000")
        draw.fixed = true
        draw.circle(1, 2, 3)
    end
end
create.class.Bar("Bar", 0, 0)
func draw()
    draw.rect(0, 0, 10, 4, RGBA(0, 0, 255, 50))
end
"##,
    )]);
    frames(&mut game, 1);
    assert_eq!(
        game.snapshot(),
        "clear #1d1d26ff design 720x1280 camera (0, 0) zoom 1\n\
         world \"Bar\" rect at (0, 0) size (100, 100) rot 0 round 0 #ffffffff\n\
         world \"Bar\" line (0, 0) -> (10, 0) width 2 #ff0000ff\n\
         world scene rect at (5, -2) size (10, 4) rot 0 round 0 #0000ff80\n\
         fixed \"Bar\" circle at (1, 2) r 3 #ffffffff\n"
    );
}

#[test]
fn smooth_changes() {
    let (mut game, out) = start(&[(
        "main.murka",
        r##"
create.Square("A", 0, 0, 10, 10)
A.x.smooth = 100, 1
A.size.smooth = 20, 40, 0.5
A.color.smooth = 0, 0, 0, 1
class Counter
    var hp = 10
end
c = create.class.Counter("C", 0, 0)
c.hp.smooth = 0, 1
wait(0.5)
print(A.x > 49.99 and A.x < 50.01, A.size, c.hp)
A.y = 3
A.x = 7
wait(0.5)
print(A.x, A.color.r, c.hp)
"##,
    )]);
    frames(&mut game, 30);
    assert_eq!(out.take(), "true [20.0, 40.0] 5\n");
    frames(&mut game, 30);
    assert_eq!(out.take(), "7.0 0.0 0\n");
    let e = script_error(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.shape.smooth = 1, 1\n",
        0,
    );
    assert!(e.contains("cannot change smoothly"), "{e}");
}

#[test]
fn camera_module() {
    let (mut game, out) = start(&[(
        "main.murka",
        "print(camera.zoom)\ncamera.x = 50\ncamera.zoom = 2\ncamera.limit.left = -100\nprint(camera.x, camera.limit.left)\n",
    )]);
    frames(&mut game, 1);
    assert_eq!(out.contents(), "1.0\n50.0 -100.0\n");
    // The limit wins over camera.x: at zoom 2 half of the 720 wide screen is 180 game
    // pixels, so the center stays at -100 + 180 or more.
    assert!(
        game.snapshot()
            .starts_with("clear #1d1d26ff design 720x1280 camera (80, 0) zoom 2\n"),
        "{}",
        game.snapshot()
    );
}

#[test]
fn game_and_screen_modules() {
    let (mut game, out) = start_exported(&[(
        "main.murka",
        "print(screen.width, screen.height, screen.orientation)\nprint(game.gravity, game.fpsLimit, game.multitouch)\nv = -3\ngame.timeScale = v\nprint(game.timeScale)\ngame.exit()\n",
    )]);
    frames(&mut game, 1);
    assert_eq!(
        out.contents(),
        "720.0 1280.0 portrait\n100.0 60 true\n0.0\n"
    );
    assert!(game.exit_requested());
}

#[test]
fn saves_round_trip_in_memory() {
    let (_, out) = start(&[(
        "main.murka",
        r##"
print(load.data("best"), load.data("best", 0))
save.data("best", {score: 10, names: ["a", "b"]})
print(load.data("best"))
global lives = 3
save.all()
print(load.data("lives"))
save.delete("best")
print(load.data("best", "none"))
try
    save.data("bad", create.Square("A", 0, 0, 1, 1))
catch e
    print(e.message)
end
"##,
    )]);
    assert_eq!(
        out.contents(),
        "nil 0\n{\"score\": 10, \"names\": [\"a\", \"b\"]}\n3\nnone\n\
         cannot save 'bad': a GameObject cannot be stored here\n"
    );
}

#[test]
fn saves_are_written_to_the_save_dir() {
    let dir = std::env::temp_dir().join(format!("murka-script-saves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = || GameConfig {
        save_dir: Some(dir.clone()),
        ..config()
    };
    let (mut game, _) = open_with(
        &[("main.murka", "save.data(\"n\", load.data(\"n\", 0) + 1)\n")],
        cfg(),
    );
    game.start().unwrap();
    frames(&mut game, 1);
    let (mut game, out) = open_with(&[("main.murka", "print(load.data(\"n\"))\n")], cfg());
    game.start().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.contents(), "1\n");
}

// ---- errors and checks -------------------------------------------------------------------

#[test]
fn errors_stop_or_continue() {
    let code = "var n = 0\nfunc update(dt)\n    n += 1\n    if n == 2 then\n        x = nil + 1\n    end\n    print(n)\nend\n";
    let e = script_error(code, 5);
    assert!(e.contains("main.murka:5:"), "{e}");
    let (mut game, out) = open_with(
        &[("main.murka", code)],
        GameConfig {
            stop_on_error: false,
            ..config()
        },
    );
    game.start().unwrap();
    frames(&mut game, 3);
    assert_eq!(out.contents(), "1\n3\n");
    assert_eq!(game.error_count(), 1);
    assert!(game.take_log().concat().contains("runtime error"));
}

#[test]
fn script_timeout_per_call() {
    let (mut game, _) = open_with(
        &[(
            "main.murka",
            "func update(dt)\n    while true do\n    end\nend\n",
        )],
        GameConfig {
            script_timeout: Some(std::time::Duration::from_millis(50)),
            ..config()
        },
    );
    game.start().unwrap();
    let e = game.frame(DT).unwrap_err();
    assert!(e.render().contains("timeout"), "{}", e.render());
}

#[test]
fn range_errors_at_compile_time() {
    let e = compile_error("create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 150\n");
    assert!(
        e.contains("150 is out of range for 'alpha' (0 to 100)"),
        "{e}"
    );
    assert!(e.contains("main.murka:2:11"), "{e}");
    let e = compile_error(
        "class P\n    alpha = -1\n    func ready()\n        rounding = -2\n    end\nend\n",
    );
    assert!(e.contains("-1 is out of range for 'alpha'"), "{e}");
    assert!(
        e.contains("-2 is out of range for 'rounding' (0 or more)"),
        "{e}"
    );
    let e = compile_error(
        "create.Square(\"A\", 0, 0, 1, 1)\nA.color = 300, 0, 0, 50\nA.color.a = 101\ngame.timeScale = -1\n",
    );
    assert!(
        e.contains("300 is out of range for 'color' (0 to 255)"),
        "{e}"
    );
    assert!(
        e.contains("101 is out of range for 'color.a' (0 to 100)"),
        "{e}"
    );
    assert!(e.contains("-1 is out of range for 'game.timeScale'"), "{e}");
    // Computed values are clamped at run time in an exported game, and run-time errors
    // in the editor (engine-api.md §4.3).
    let files = [(
        "main.murka",
        "create.Square(\"A\", 0, 0, 1, 1)\nv = 150\nA.alpha = v\n",
    )];
    start_exported(&files);
    let (mut game, _) = open_with(&files, config());
    let e = game.start().unwrap_err().render();
    assert!(e.contains("alpha must be 0 to 100, got 150"), "{e}");
}

#[test]
fn check_reports_positions() {
    let vfs = project(&[
        ("main.murka", "x = 1 +\n"),
        (
            "lib.murka",
            "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha = 200\n",
        ),
        ("dup.murka", "class Lib\nend\n"),
        ("dup2.murka", "class Lib\nend\n"),
        (
            "scenes/bad.mscn",
            "mscn 1\nnode R: Node\n    node A: GameObject\n        alpha = \"x\"\n    end\nend\n",
        ),
    ]);
    let report = check_project(Box::new(vfs));
    assert!(
        report
            .text
            .contains("main.murka:2:1: error: expected an expression"),
        "{}",
        report.text
    );
    assert!(report.text.contains("lib.murka:2:11"), "{}", report.text);
    assert!(
        report
            .text
            .contains("class 'Lib' is declared in several files"),
        "{}",
        report.text
    );
    assert!(
        report.text.contains("scenes/bad.mscn:4:"),
        "{}",
        report.text
    );
    assert_eq!(report.errors, 4, "{}", report.text);
}

#[test]
fn scene_object_names_are_known_to_the_compiler() {
    let vfs = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n",
        )
        .unwrap()
        .with_file(
            "main.mscn",
            "mscn 1\nnode Main: Node\n    node Ball: GameObject\n        x = 4.0\n    end\nend\n",
        )
        .unwrap()
        .with_file("main.murka", "print(Ball.x)\nBall.x = 9\n")
        .unwrap();
    let mut game = Game::open(Box::new(vfs), config()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    assert_eq!(out.contents(), "4.0\n");
    assert_eq!(x_of(&game, "Ball"), 9.0);
}

/// A project whose scene `Main` has the scene file `main.mscn` and the script `main.murka`.
fn scene_project(mscn: &str, main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file(
            "project.mproj",
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n",
        )
        .unwrap()
        .with_file("main.mscn", mscn)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
}

#[test]
fn objects_named_like_engine_classes_are_reached_by_bare_name() {
    // engine-api.md §2.3: a known object name beats a class name (engine classes too),
    // except where only a class makes sense.
    let (_, out) = start(&[(
        "main.murka",
        "create.Text(\"Text\", 1, 2, 1, \"#fff\", \"hi\")\nprint(Text.text)\nText.text = \"yo\"\n\
         print(Text.text, Text is Text)\nclass Title extends Text\nend\ncreate.class.Title(\"T\", 0, 0)\n\
         var t: Text = T\nprint(T is Text, len(find.class(\"Text\")))\n",
    )]);
    assert_eq!(out.contents(), "hi\nyo true\ntrue 2\n");
    // A `Camera` node placed in the scene.
    let vfs = scene_project(
        "mscn 1\nnode Main: Node\n    node Camera: Camera\n        x = 5.0\n    end\nend\n",
        "print(Camera.x)\nCamera.x = 7\nprint(camera.x)\n",
    );
    let mut game = Game::open(Box::new(vfs), config()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    assert_eq!(out.contents(), "5.0\n7.0\n");
}

#[test]
fn print_shows_object_names_and_colors() {
    let (_, out) = start(&[(
        "main.murka",
        "create.Square(\"A\", 0, 0, 1, 1)\nclass P\nend\ncreate.class.P(\"Hero\", 0, 0)\n\
         create.Text(\"Score\", 0, 0, 1, \"#fff\", \"0\")\nprint(A, Hero, Score)\nprint(f\"{A} / {Score}\")\n\
         print(A.color, RGB(255, 0, 0), RGBA(1, 2, 3, 50), str(RGB(0, 0, 0)))\nA.color.a = 12.5\nprint(A.color)\n\
         var a = find.object(\"A\")\ndestroy.object(a)\nprint(a)\n",
    )]);
    assert_eq!(
        out.contents(),
        "<GameObject \"A\"> <P \"Hero\"> <Text \"Score\">\n<GameObject \"A\"> / <Text \"Score\">\n\
         RGB(255, 255, 255) RGB(255, 0, 0) RGBA(1, 2, 3, 50) RGB(0, 0, 0)\nRGBA(255, 255, 255, 12.5)\n\
         <GameObject \"A\" (destroyed)>\n"
    );
}

#[test]
fn texture_part_of_an_object_without_texture_says_what_to_do() {
    for (src, line) in [
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.texture.scale = 2\n",
            "main.murka:2",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nprint(A.texture.rounding)\n",
            "main.murka:2",
        ),
        (
            "class P\n    func ready()\n        texture.scale = 3\n    end\nend\ncreate.class.P(\"A\", 0, 0)\n",
            "main.murka:3",
        ),
    ] {
        let e = script_error(src, 0);
        assert!(
            e.contains("object 'A' has no texture: set A.texture = load.texture(...) first"),
            "{src}: {e}"
        );
        assert!(e.contains(line), "{src}: {e}");
    }
    // A nil that does not come straight from `obj.texture` keeps the usual message.
    let e = script_error(
        "create.Square(\"A\", 0, 0, 1, 1)\nvar t = A.texture\nvar u = nil\nu.scale = 1\n",
        0,
    );
    assert!(e.contains("cannot set field 'scale' on nil"), "{e}");
    // `obj.texture` is still nil for checks.
    let (_, out) = start(&[(
        "main.murka",
        "create.Square(\"A\", 0, 0, 1, 1)\nprint(A.texture == nil)\n",
    )]);
    assert_eq!(out.contents(), "true\n");
}

#[test]
fn handler_for_an_unknown_name_is_a_warning() {
    let vfs = scene_project(
        "mscn 1\nnode Main: Node\n    node PlayButton: GameObject\n    end\nend\n",
        "func pressed(\"PlayButon\")\nend\nfunc pressed(\"PlayButton\")\nend\n\
         func released(\"Made\")\nend\ncreate.Square(\"Made\", 0, 0, 1, 1)\nfunc hold(\"Zzz\")\nend\n\
         class K\n    func pressed(\"playbutton\")\n    end\nend\nfunc collision.class(\"K\")\nend\n",
    );
    let report = check_project(Box::new(vfs));
    assert_eq!((report.errors, report.warnings), (0, 3), "{}", report.text);
    for needle in [
        "main.murka:1:14: warning: no object named 'PlayButon' is known; check the name (names \
         are case-sensitive); did you mean 'PlayButton'?",
        "main.murka:8:11: warning: no object named 'Zzz' is known; check the name (names are \
         case-sensitive)\n",
        "no object named 'playbutton' is known; check the name (names are case-sensitive); did \
         you mean 'PlayButton'?",
    ] {
        assert!(report.text.contains(needle), "{needle}\n{}", report.text);
    }
}

#[test]
fn missing_scene_script_is_reported_like_check_does() {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("other.murka", "")
        .unwrap();
    let mut game = Game::open(Box::new(vfs), config()).unwrap();
    let e = game.start().map(|_| ()).unwrap_err().render();
    assert_eq!(
        e,
        "error: project.mproj: the script 'main.murka' of scene 'Main' does not exist\n"
    );
}

#[test]
fn rgb_and_smooth_ranges_are_checked_where_literals_are_written() {
    for (src, needle) in [
        (
            "var c = RGB(0, -1, 0)\n",
            "-1 is out of range for RGB() (0 to 255)",
        ),
        (
            "var c = RGBA(0, 0, 0, 101)\n",
            "101 is out of range for RGBA() (0 to 100)",
        ),
        (
            "class P\n    color = RGB(0, 0, 300)\nend\n",
            "300 is out of range for RGB()",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.color.smooth = 0, 256, 0, 1\n",
            "256 is out of range for 'color' (0 to 255)",
        ),
        (
            "create.Square(\"A\", 0, 0, 1, 1)\nA.color.r.smooth = 300, 1\n",
            "300 is out of range for 'color.r'",
        ),
        (
            "class P\n    func ready()\n        alpha.smooth = -5, 1\n    end\nend\n",
            "-5 is out of range for 'alpha' (0 to 100)",
        ),
    ] {
        let e = compile_error(src);
        assert!(e.contains(needle), "{src}: {e}");
    }
    // The time of a smooth change and computed values are not checked; a local `RGB` is
    // not the built-in.
    let (_, out) = start_exported(&[(
        "main.murka",
        "create.Square(\"A\", 0, 0, 1, 1)\nA.alpha.smooth = 50, 300\nvar v = 300\nprint(RGB(v, 0, 0))\n\
         func f(RGB)\n    return RGB(300)\nend\nprint(f(func(x) return x end))\n",
    )]);
    assert_eq!(out.contents(), "RGB(255, 0, 0)\n300\n");
}
