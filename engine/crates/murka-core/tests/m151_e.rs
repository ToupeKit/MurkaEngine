//! M15.1 part E (`docs/m15.1.md` §8, answers 83b–88a): `Joystick` objects — the default
//! look, `fixed` / `dynamic` / `following`, `strength` / `direction` / `angle` / `active`,
//! `deadzone`, fingers (each joystick holds one; two joysticks at once; other fingers still
//! press buttons), `pressed`/`hold`/`released`, the camera, `.mscn` joysticks, the scene-code
//! reader and edits, and the error hints.

use std::rc::Rc;

use murka_core::scenecode::{Op, Project, scene_json};
use murka_core::vfs::{MemoryVfs, Vfs};
use murka_core::{DrawList, Game, GameConfig, GameError, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

/// A white `w`×`h` PNG.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| [255u8; 4]).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

struct Run {
    game: Game,
    out: BufferSink,
    actions: Vec<String>,
}

/// `main` plus a `func input(event)` that runs action `i` on the key `"act{i}"`.
fn with_actions(main: &str, actions: &[String]) -> String {
    let mut s = main.to_owned();
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str("func input(event)\n    if event.type == \"key\" then\n");
    for (i, a) in actions.iter().enumerate() {
        s.push_str(&format!(
            "        if event.key == \"act{i}\" then\n            {a}\n        end\n"
        ));
    }
    s.push_str("    end\nend\n");
    s
}

fn open_scene(scene: &str, main: &str, actions: &[&str]) -> Result<Run, GameError> {
    let actions: Vec<String> = actions.iter().map(|a| (*a).to_owned()).collect();
    let main = with_actions(main, &actions);
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", scene)
        .unwrap()
        .with_file("main.murka", main.as_str())
        .unwrap()
        .with_file("knob.png", png(8, 8))
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config)?;
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start()?;
    Ok(Run { game, out, actions })
}

fn run_in(scene: &str, main: &str, actions: &[&str]) -> Run {
    match open_scene(scene, main, actions) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

fn run(main: &str, actions: &[&str]) -> Run {
    run_in(EMPTY_SCENE, main, actions)
}

/// The text of the first error (compile or run time) of a game.
fn rendered(main: &str) -> String {
    let mut r = match open_scene(EMPTY_SCENE, main, &[]) {
        Ok(r) => r,
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
        Err(e) => return e.render(),
    };
    for _ in 0..3 {
        match r.game.frame(DT) {
            Ok(_) => {}
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    panic!("expected an error for {main:?}");
}

impl Run {
    fn frames(&mut self, n: usize) -> DrawList {
        let mut last = None;
        for _ in 0..n {
            match self.game.frame(DT) {
                Ok(list) => last = Some(list.clone()),
                Err(e) => panic!("unexpected error: {}", e.render()),
            }
        }
        last.expect("at least one frame")
    }

    fn snapshot(&mut self) -> String {
        let list = self.frames(1);
        list.snapshot(&self.game.world().tree)
    }

    /// Finger `id` at screen `x`, `y`, then one frame.
    fn touch(&mut self, phase: TouchPhase, id: i64, x: f64, y: f64) {
        self.game.touch_at(phase, id, x, y);
        self.frames(1);
    }

    fn act(&mut self, code: &str) -> String {
        let Some(i) = self.actions.iter().position(|a| a == code) else {
            panic!("action {code:?} is not registered");
        };
        let before = self.out.contents().len();
        self.game.key(&format!("act{i}"));
        self.frames(1);
        self.out.contents()[before..].trim_end().to_owned()
    }

    fn eval(&mut self, expr: &str) -> String {
        self.act(&format!("print({expr})"))
    }
}

/// Lines of a snapshot that mention `what`.
fn lines_of<'a>(snapshot: &'a str, what: &str) -> Vec<&'a str> {
    snapshot.lines().filter(|l| l.contains(what)).collect()
}

const VALUES: &str =
    "print(Move.strength, Move.direction.x, Move.direction.y, Move.angle, Move.active)";

// A fixed joystick of radius 100 centered at (-200, -300) in a 400×400 area.
const MOVE: &str = "create.Joystick(\"Move\", -200, -300, 400, 400, 100)\n";

// ---- the default look ----------------------------------------------------------------------

#[test]
fn the_default_look_is_a_translucent_base_and_knob() {
    let mut r = run(MOVE, &[]);
    let s = r.snapshot();
    assert_eq!(
        lines_of(&s, "\"Move\""),
        [
            "world \"Move\" circle at (-200, -300) r 100 #ffffff4d",
            "world \"Move\" circle at (-200, -300) r 50 #ffffffb3",
        ],
        "{s}"
    );
}

#[test]
fn knob_color_channels_can_be_written() {
    let mut r = run(
        &format!("{MOVE}Move.knob.color.r = 0\nMove.knob.color.a = 50\nprint(Move.knob.color.r)\n"),
        &[],
    );
    let s = r.snapshot();
    assert_eq!(
        lines_of(&s, "\"Move\""),
        [
            "world \"Move\" circle at (-200, -300) r 100 #ffffff4d",
            "world \"Move\" circle at (-200, -300) r 50 #00ffff80",
        ],
        "{s}"
    );
    assert_eq!(r.out.contents(), "0.0\n");
}

#[test]
fn colors_pictures_and_knob_size_style_the_joystick() {
    let mut r = run(
        &format!(
            "{MOVE}Move.color = RGB(255, 0, 0)\nMove.alpha = 50\nMove.knob.color = \
             RGBA(0, 0, 255, 100)\nMove.knob.size = 60\nMove.knob.texture = \
             load.texture(\"knob.png\")\nprint(Move.knob.size, Move.knob.color.b, \
             Move.knob.texture)\n"
        ),
        &["Move.knob.texture = nil", "Move.visible = false"],
    );
    let s = r.snapshot();
    let lines = lines_of(&s, "\"Move\"");
    assert_eq!(
        lines[0], "world \"Move\" circle at (-200, -300) r 100 #ff000080",
        "{s}"
    );
    assert!(
        lines[1].starts_with("world \"Move\" sprite \"knob.png\" at (-200, -300) size (60, 60)"),
        "{s}"
    );
    assert!(lines[1].ends_with("#0000ff80"), "{s}");
    assert!(
        r.out.contents().starts_with("60.0 255.0 <Texture"),
        "{}",
        r.out.contents()
    );
    r.act("Move.knob.texture = nil");
    let s = r.snapshot();
    assert!(
        s.contains("world \"Move\" circle at (-200, -300) r 30 #0000ff80"),
        "{s}"
    );
    r.act("Move.visible = false");
    let s = r.snapshot();
    assert!(!s.contains("Move"), "{s}");
}

// ---- values (85a) --------------------------------------------------------------------------

#[test]
fn a_fixed_joystick_reports_strength_direction_and_angle() {
    let mut r = run(MOVE, &[VALUES]);
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
    // Half way to the right.
    r.touch(TouchPhase::Down, 0, -150.0, -300.0);
    assert_eq!(r.act(VALUES), "50 0.5 0.0 90.0 true");
    // Past the edge, straight up: the knob stops at the radius.
    r.touch(TouchPhase::Move, 0, -200.0, -100.0);
    assert_eq!(r.act(VALUES), "100 0.0 1.0 0.0 true");
    let s = r.snapshot();
    assert!(
        s.contains("world \"Move\" circle at (-200, -200) r 50"),
        "{s}"
    );
    // Down and left, a quarter of the radius.
    r.touch(
        TouchPhase::Move,
        0,
        -200.0 - 17.677_669_5,
        -300.0 - 17.677_669_5,
    );
    let v = r.act(VALUES);
    assert!(v.starts_with("25 -0.17677"), "{v}");
    assert!(v.contains(" 225.0") && v.ends_with(" true"), "{v}");
    // Release: everything back to 0 and the knob back to the center.
    r.touch(TouchPhase::Up, 0, -200.0, -300.0);
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
    let s = r.snapshot();
    assert_eq!(lines_of(&s, "at (-200, -300)").len(), 2, "{s}");
}

#[test]
fn the_users_strength_example_works() {
    let mut r = run(
        &format!(
            "{MOVE}create.Square(\"Cat\", 0, 0, 10, 10)\nclass Cat\nend\nglobal speed = -1\n\
             func update(dt)\n    if Move.strength == 0 then\n        speed = 0\n    elif \
             Move.strength < 51 then\n        speed = 3\n    elif Move.strength == 100 then\n        \
             speed = 7\n    end\nend\n"
        ),
        &["print(speed)"],
    );
    r.frames(1);
    assert_eq!(r.eval("speed"), "0");
    r.touch(TouchPhase::Down, 0, -160.0, -300.0);
    assert_eq!(r.eval("speed"), "3");
    r.touch(TouchPhase::Move, 0, -200.0, -500.0);
    assert_eq!(r.eval("speed"), "7");
}

#[test]
fn inside_the_deadzone_everything_is_zero() {
    let mut r = run(&format!("{MOVE}Move.deadzone = 20\n"), &[VALUES]);
    r.touch(TouchPhase::Down, 0, -185.0, -300.0);
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil true");
    r.touch(TouchPhase::Move, 0, -179.0, -300.0);
    assert_eq!(r.act(VALUES), "21 0.21 0.0 90.0 true");
    r.touch(TouchPhase::Up, 0, -179.0, -300.0);
}

// ---- dynamic and following (86a, 87b) ------------------------------------------------------

#[test]
fn an_untouched_dynamic_joystick_is_hidden_and_appears_under_the_finger() {
    let mut r = run(&format!("{MOVE}Move.type = dynamic\n"), &[VALUES]);
    let s = r.snapshot();
    assert!(!s.contains("Move"), "{s}");
    // Lands at (-100, -250), inside the area: the base is drawn there, nothing pushed.
    r.touch(TouchPhase::Down, 0, -100.0, -250.0);
    let s = r.snapshot();
    assert_eq!(
        lines_of(&s, "\"Move\""),
        [
            "world \"Move\" circle at (-100, -250) r 100 #ffffff4d",
            "world \"Move\" circle at (-100, -250) r 50 #ffffffb3",
        ],
        "{s}"
    );
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil true");
    // Down by 50 from where it landed.
    r.touch(TouchPhase::Move, 0, -100.0, -300.0);
    assert_eq!(r.act(VALUES), "50 0.0 -0.5 180.0 true");
    // Far away: the base stays (dynamic does not follow).
    r.touch(TouchPhase::Move, 0, 200.0, -250.0);
    assert_eq!(r.act(VALUES), "100 1.0 0.0 90.0 true");
    let s = r.snapshot();
    assert!(s.contains("circle at (-100, -250) r 100"), "{s}");
    assert!(s.contains("circle at (0, -250) r 50"), "{s}");
    r.touch(TouchPhase::Up, 0, 200.0, -250.0);
    let s = r.snapshot();
    assert!(!s.contains("Move"), "{s}");
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
}

#[test]
fn a_following_joystick_drags_its_base_after_the_finger() {
    let mut r = run(
        &format!("{MOVE}Move.type = \"following\"\n"),
        &[VALUES, "print(Move.type)"],
    );
    assert!(!r.snapshot().contains("Move"));
    r.touch(TouchPhase::Down, 0, -200.0, -300.0);
    // 250 right: the base moves 150 so the finger is at the edge.
    r.touch(TouchPhase::Move, 0, 50.0, -300.0);
    let s = r.snapshot();
    assert_eq!(
        lines_of(&s, "\"Move\""),
        [
            "world \"Move\" circle at (-50, -300) r 100 #ffffff4d",
            "world \"Move\" circle at (50, -300) r 50 #ffffffb3",
        ],
        "{s}"
    );
    assert_eq!(r.act(VALUES), "100 1.0 0.0 90.0 true");
    // Back toward the base: it stays where it was dragged.
    r.touch(TouchPhase::Move, 0, 0.0, -300.0);
    assert_eq!(r.act(VALUES), "50 0.5 0.0 90.0 true");
    assert_eq!(r.eval("Move.type"), "following");
    r.touch(TouchPhase::Up, 0, 0.0, -300.0);
    assert!(!r.snapshot().contains("Move"));
}

#[test]
fn a_finger_outside_the_area_does_not_start_it() {
    let mut r = run(&format!("{MOVE}Move.type = dynamic\n"), &[VALUES]);
    r.touch(TouchPhase::Down, 0, 100.0, 300.0);
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
    assert!(!r.snapshot().contains("Move"));
    // Sliding into the area later does not take it either.
    r.touch(TouchPhase::Move, 0, -200.0, -300.0);
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
    r.touch(TouchPhase::Up, 0, -200.0, -300.0);
}

// ---- fingers ---------------------------------------------------------------------------------

#[test]
fn two_fingers_drive_two_joysticks_and_a_third_presses_a_button() {
    let mut r = run(
        "create.Joystick(\"Left\", -200, 0, 300, 300, 100)\n\
         create.Joystick(\"Right\", 200, 0, 300, 300, 100)\n\
         create.Square(\"Fire\", 0, 400, 100, 100)\n\
         func pressed(\"Fire\")\n    print(\"fire\")\nend\n",
        &["print(Left.direction.x, Right.direction.y, Left.active, Right.active)"],
    );
    r.game.touch_at(TouchPhase::Down, 1, -200.0, 0.0);
    r.game.touch_at(TouchPhase::Down, 2, 200.0, 0.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 1, -100.0, 0.0);
    r.game.touch_at(TouchPhase::Move, 2, 200.0, -50.0);
    r.frames(1);
    assert_eq!(
        r.eval("Left.direction.x, Right.direction.y, Left.active, Right.active"),
        "1.0 -0.5 true true"
    );
    r.touch(TouchPhase::Down, 3, 0.0, 400.0);
    assert_eq!(r.out.contents().lines().last(), Some("fire"));
    // Each joystick keeps its own finger, even when the fingers cross over.
    r.game.touch_at(TouchPhase::Move, 1, 150.0, 0.0);
    r.frames(1);
    assert_eq!(
        r.eval("Left.direction.x, Right.direction.y, Left.active, Right.active"),
        "1.0 -0.5 true true"
    );
    r.touch(TouchPhase::Up, 1, 150.0, 0.0);
    assert_eq!(
        r.eval("Left.direction.x, Right.direction.y, Left.active, Right.active"),
        "0.0 -0.5 false true"
    );
    r.touch(TouchPhase::Up, 2, 200.0, -50.0);
    r.touch(TouchPhase::Up, 3, 0.0, 400.0);
}

#[test]
fn a_held_joystick_lets_a_second_finger_through_to_what_is_below() {
    let mut r = run(
        "create.Square(\"Under\", 0, 0, 400, 400)\nfunc pressed(\"Under\")\n    \
         print(\"under\")\nend\ncreate.Joystick(\"Move\", 0, 0, 400, 400, 100)\n\
         func pressed(\"Move\")\n    print(\"move\")\nend\n",
        &[VALUES],
    );
    r.touch(TouchPhase::Down, 1, 50.0, 0.0);
    assert_eq!(r.out.contents(), "move\n");
    r.touch(TouchPhase::Down, 2, 0.0, -100.0);
    assert_eq!(r.out.contents(), "move\nunder\n");
    // The second finger does not move the joystick.
    r.touch(TouchPhase::Move, 2, 0.0, -150.0);
    assert_eq!(r.act(VALUES), "50 0.5 0.0 90.0 true");
    r.touch(TouchPhase::Up, 2, 0.0, -150.0);
    r.touch(TouchPhase::Up, 1, 50.0, 0.0);
}

#[test]
fn pressed_hold_and_released_run_on_the_joystick_and_it_keeps_the_finger() {
    let mut r = run(
        &format!(
            "{MOVE}create.Square(\"Btn\", 300, 300, 100, 100)\n\
             func pressed(\"Btn\")\n    print(\"btn\")\nend\n\
             func pressed(\"Move\")\n    print(\"p\", Move.strength)\nend\n\
             func hold(\"Move\")\n    holds += 1\nend\n\
             func released(\"Move\")\n    print(\"r\", Move.strength, Move.active)\nend\n\
             global holds = 0\n"
        ),
        &["print(holds > 0)"],
    );
    r.touch(TouchPhase::Down, 0, -150.0, -300.0);
    assert_eq!(r.out.contents(), "p 50\n");
    r.frames(3);
    assert_eq!(r.eval("holds > 0"), "true");
    // Sliding out of the area (onto a button) keeps the joystick: no release, no press.
    r.touch(TouchPhase::Move, 0, 300.0, 300.0);
    r.frames(2);
    assert!(!r.out.contents().contains("r ") && !r.out.contents().contains("btn"));
    r.touch(TouchPhase::Up, 0, 300.0, 300.0);
    assert!(
        r.out.contents().ends_with("r 0 false\n"),
        "{}",
        r.out.contents()
    );
}

#[test]
fn a_class_joystick_gets_its_own_pressed() {
    let mut r = run(
        "class Pad extends Joystick\n    type = \"dynamic\"\n    func pressed()\n        \
         print(\"pad\", self.type, active)\n    end\nend\n\
         var p = create.class.Pad(\"P\", 0, 0)\np.size = 300, 300\n",
        &[],
    );
    r.touch(TouchPhase::Down, 0, 10.0, 10.0);
    assert_eq!(r.out.contents(), "pad dynamic true\n");
    r.touch(TouchPhase::Up, 0, 10.0, 10.0);
}

#[test]
fn hiding_or_destroying_a_held_joystick_lets_go() {
    let mut r = run(
        &format!("{MOVE}func released(\"Move\")\n    print(\"r\")\nend\n"),
        &["Move.visible = false", "Move.visible = true", VALUES],
    );
    r.touch(TouchPhase::Down, 0, -150.0, -300.0);
    r.act("Move.visible = false");
    assert!(r.out.contents().contains("r\n"), "{}", r.out.contents());
    r.act("Move.visible = true");
    assert_eq!(r.act(VALUES), "0 0.0 0.0 nil false");
    r.touch(TouchPhase::Up, 0, -150.0, -300.0);
}

// ---- space: not fixed by default (83b) ------------------------------------------------------

#[test]
fn a_joystick_follows_the_camera_unless_fixed() {
    let mut r = run(
        "create.Joystick(\"Move\", 0, 0, 400, 400, 100)\ncamera.x = 300\n",
        &[VALUES, "Move.fixed = true", "camera.x = 350"],
    );
    let s = r.snapshot();
    assert!(s.contains("world \"Move\" circle at (0, 0) r 100"), "{s}");
    // The joystick at world x = 0 is at -300 on the screen.
    r.touch(TouchPhase::Down, 0, -250.0, 0.0);
    assert_eq!(r.act(VALUES), "50 0.5 0.0 90.0 true");
    // The camera moves under the finger: the finger is further right in the world.
    r.act("camera.x = 350");
    r.frames(1);
    assert_eq!(r.act(VALUES), "100 1.0 0.0 90.0 true");
    r.touch(TouchPhase::Up, 0, -250.0, 0.0);
    // Fixed: on the screen, touched in screen coordinates.
    r.act("Move.fixed = true");
    let s = r.snapshot();
    assert!(s.contains("fixed \"Move\" circle at (0, 0) r 100"), "{s}");
    r.touch(TouchPhase::Down, 0, 0.0, 50.0);
    assert_eq!(r.act(VALUES), "50 0.0 0.5 0.0 true");
    r.touch(TouchPhase::Up, 0, 0.0, 50.0);
}

// ---- properties -----------------------------------------------------------------------------

#[test]
fn defaults_and_lowercase_create() {
    let mut r = run(
        "var j = create.joystick(\"J\", 1, 2, 300, 200, 80)\n\
         print(j, j.type, j.radius, j.deadzone, j.size, j.knob.size, j.fixed)\n\
         print(j is Joystick, j is GameObject)\n",
        &[],
    );
    r.frames(1);
    assert_eq!(
        r.out.contents(),
        "<Joystick \"J\"> fixed 80.0 10.0 [300.0, 200.0] 80.0 false\ntrue true\n"
    );
}

// ---- errors and hints -----------------------------------------------------------------------

#[test]
fn wrong_argument_counts_are_compile_errors_with_the_usage() {
    let text = rendered("create.Joystick(\"Move\", 0, 0, 400, 400)\n");
    assert!(
        text.contains("usage: create.Joystick(name, x, y, width, height, radius)"),
        "{text}"
    );
    assert!(
        text.contains("example: create.Joystick(\"Move\", -400, -250, 500, 500, 100)"),
        "{text}"
    );
}

#[test]
fn a_bare_fixed_inside_a_class_says_to_use_quotes() {
    let text = rendered(
        "class Pad extends Joystick\n    type = fixed\nend\ncreate.class.Pad(\"P\", 0, 0)\n",
    );
    assert!(
        text.contains("must be fixed, dynamic or following"),
        "{text}"
    );
    assert!(text.contains("inside a class, fixed means"), "{text}");
    assert!(text.contains("type = \"fixed\""), "{text}");
    assert!(
        text.contains("usage: joystick.type = fixed / dynamic / following"),
        "{text}"
    );
}

#[test]
fn inside_a_class_method_fixed_is_still_the_property() {
    // `fixed` became an engine constant (`Move.type = fixed`); a class member hides it.
    let mut r = run(
        "class Hud\n    func ready()\n        fixed = true\n        print(fixed, self.fixed)\n    \
         end\nend\ncreate.class.Hud(\"H\", 0, 0)\nprint(fixed, H.fixed)\n",
        &[],
    );
    r.frames(1);
    assert_eq!(r.out.contents(), "true true\nfixed true\n");
}

#[test]
fn physics_words_and_body_parts_are_errors_on_a_joystick() {
    let text = rendered(&format!("{MOVE}Move.type = static\n"));
    assert!(
        text.contains("must be fixed, dynamic or following"),
        "{text}"
    );
    assert!(text.contains("has no physics body"), "{text}");
    let text = rendered(&format!("{MOVE}Move.type = \"flying\"\n"));
    assert!(
        text.contains("\"fixed\", \"dynamic\", \"following\""),
        "{text}"
    );
    let text = rendered(&format!("{MOVE}Move.body.shape = \"box\"\n"));
    assert!(text.contains("'Move' is a Joystick"), "{text}");
    let text = rendered(&format!("{MOVE}Move.strength = 5\n"));
    assert!(text.contains("strength"), "{text}");
    let text = rendered(&format!("{MOVE}Move.radius = -5\n"));
    assert!(text.contains("radius"), "{text}");
}

#[test]
fn a_joystick_cannot_be_inside_a_scroll() {
    let text = rendered(&format!(
        "create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.objects = \"Move\"\n{MOVE}"
    ));
    assert!(
        text.contains("'Move' is a Joystick and cannot be inside the scroll 'Shop'"),
        "{text}"
    );
}

// ---- .mscn and scene code -------------------------------------------------------------------

#[test]
fn a_joystick_placed_in_a_scene_file_works() {
    let scene = "mscn 1\n\nnode Main: Node\n    node Move: Joystick\n        x = 100.0\n\
        size = [300.0, 300.0]\n        type = \"dynamic\"\n        radius = 80.0\n\
        knob.size = 40.0\n        fixed = true\n    end\nend\n";
    let mut r = run_in(
        scene,
        "",
        &[
            "print(Move.type, Move.radius, Move.knob.size, Move.fixed)",
            VALUES,
        ],
    );
    assert_eq!(
        r.eval("Move.type, Move.radius, Move.knob.size, Move.fixed"),
        "dynamic 80.0 40.0 true"
    );
    assert!(!r.snapshot().contains("Move"));
    r.touch(TouchPhase::Down, 0, 100.0, 0.0);
    r.touch(TouchPhase::Move, 0, 140.0, 0.0);
    assert_eq!(r.act(VALUES), "50 0.5 0.0 90.0 true");
    let s = r.snapshot();
    assert!(s.contains("fixed \"Move\" circle at (140, 0) r 20"), "{s}");
}

fn scene_vfs(script: &str) -> Rc<dyn Vfs> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", script)
        .unwrap();
    Rc::new(vfs)
}

#[test]
fn the_scene_reader_understands_joystick_lines_and_keeps_the_spelling() {
    let script = "create.joystick(\"Move\", -400, -250, 500, 400, 120)\n\
        Move.type = following\nMove.deadzone = 5\nMove.fixed = true\n\
        Move.knob.size = 60\nMove.knob.color = RGB(255, 0, 0)\n\
        create.Joystick(\"Aim\", 400, -250, 500, 400, 100)\nAim.type = \"dynamic\"\n";
    let json = scene_json(scene_vfs(script), "Main");
    assert!(json.contains("\"kind\":\"Joystick\""), "{json}");
    assert!(json.contains("\"type\":\"following\""), "{json}");
    assert!(json.contains("\"radius\":120"), "{json}");
    assert!(json.contains("\"deadzone\":5"), "{json}");
    assert!(json.contains("\"knob.size\":60"), "{json}");
    assert!(
        json.contains("\"width\":500") && json.contains("\"height\":400"),
        "{json}"
    );
    assert!(json.contains("\"type\":\"dynamic\""), "{json}");
    // A joystick has no physics choices in the panel.
    let code = Project::open(scene_vfs(script))
        .unwrap()
        .read("Main")
        .unwrap();
    let aim = &code.objects[1];
    assert!(aim.value("collision").is_none() && aim.value("sensor").is_none());
}

fn edit(script: &str, op: &str) -> Result<String, String> {
    let p = Project::open(scene_vfs(script)).unwrap();
    let op = Op::parse(op).unwrap();
    match p.edit("Main", &op) {
        Ok(result) => Ok(result
            .files
            .into_iter()
            .find(|(path, _)| path == "main.murka")
            .map(|(_, t)| t)
            .unwrap_or_else(|| script.to_owned())),
        Err(e) => Err(format!("{e:?}")),
    }
}

#[test]
fn the_scene_editor_can_add_and_change_joysticks() {
    let added = edit(
        "",
        "{op: \"add\", kind: \"Joystick\", props: {x: -300, y: -200}}",
    )
    .unwrap();
    assert_eq!(
        added,
        "create.Joystick(\"Joystick1\", -300, -200, 400, 400, 100)\n"
    );
    let changed = edit(
        &added,
        "{op: \"set\", index: 0, name: \"Joystick1\", props: {type: \"following\", radius: \
         80, \"knob.size\": 50, deadzone: 4}}",
    )
    .unwrap();
    assert!(
        changed.starts_with("create.Joystick(\"Joystick1\", -300, -200, 400, 400, 80)\n"),
        "{changed}"
    );
    assert!(
        changed.contains("Joystick1.type = following\n"),
        "{changed}"
    );
    assert!(changed.contains("Joystick1.knob.size = 50\n"), "{changed}");
    assert!(changed.contains("Joystick1.deadzone = 4\n"), "{changed}");
    // Back to the default type: the line goes.
    let back = edit(
        &changed,
        "{op: \"set\", index: 0, name: \"Joystick1\", props: {type: \"fixed\"}}",
    )
    .unwrap();
    assert!(!back.contains(".type"), "{back}");
    // A body type is not a joystick's.
    let refused = edit(
        &added,
        "{op: \"set\", index: 0, name: \"Joystick1\", props: {type: \"static\"}}",
    );
    assert!(refused.is_err(), "{refused:?}");
    // And a joystick type is not a square's.
    let refused = edit(
        "create.Square(\"A\", 0, 0, 10, 10)\n",
        "{op: \"set\", index: 0, name: \"A\", props: {type: \"following\"}}",
    );
    assert!(refused.is_err(), "{refused:?}");
}
