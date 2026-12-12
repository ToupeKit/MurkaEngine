//! M15.1 part T (tester): edge cases and bad input over the whole milestone — Scroll and
//! Joystick lifecycles and odd numbers, shake, `Enemy[i]`, `function`, background color,
//! orientation. (The language files are `m151_t_lang.rs` and the CLI tests.)

use murka_core::vfs::MemoryVfs;
use murka_core::{DrawList, Game, GameConfig, GameError, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
    /// Script lines run on demand: action `i` runs on the key `"act{i}"`.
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
    open_scene_with(scene, main, actions, true)
}

/// `stop_on_error: false` is how an exported game runs (numbers out of range are made safe
/// instead of being errors).
fn open_scene_with(
    scene: &str,
    main: &str,
    actions: &[&str],
    stop_on_error: bool,
) -> Result<Run, GameError> {
    let actions: Vec<String> = actions.iter().map(|a| (*a).to_owned()).collect();
    let main = with_actions(main, &actions);
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", scene)
        .unwrap()
        .with_file("main.murka", main.as_str())
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        stop_on_error,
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
    /// Runs `n` frames and returns the last draw list.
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

    fn touch(&mut self, phase: TouchPhase, id: i64, x: f64, y: f64) {
        self.game.touch_at(phase, id, x, y);
        self.frames(1);
    }

    /// Runs a registered action (one frame) and returns what it printed.
    fn act(&mut self, code: &str) -> String {
        let Some(i) = self.actions.iter().position(|a| a == code) else {
            panic!("action {code:?} is not registered");
        };
        let before = self.out.contents().len();
        self.game.key(&format!("act{i}"));
        self.frames(1);
        self.out.contents()[before..].trim_end().to_owned()
    }

    /// What the registered action `print(expr)` prints.
    fn eval(&mut self, expr: &str) -> String {
        self.act(&format!("print({expr})"))
    }
}

fn assert_clean(snapshot: &str) {
    let lower = snapshot.to_lowercase();
    assert!(
        !lower.contains("nan") && !lower.contains("inf"),
        "a non-finite number reached the draw list:\n{snapshot}"
    );
}

const SHOP: &str = "create.Scroll(\"Shop\", 0, 0, 400, 200)\n\
    Shop.objects = \"Item\"\n\
    for i in range(3) do\n    create.Square(\"Item\", 0, 50 - i * 100, 300, 80)\nend\n";

const MOVE: &str = "create.Joystick(\"Move\", 0, 0, 400, 400, 100)\n";

// ---- Scroll: odd sizes and numbers -------------------------------------------------------------

#[test]
fn a_scroll_with_no_size_takes_touches_without_trouble() {
    for size in ["0, 0", "0, 100", "100, 0", "-50, -50"] {
        let main = format!(
            "create.Scroll(\"S\", 0, 0, {size})\ncreate.Square(\"A\", 0, 0, 50, 50)\n\
             S.objects = \"A\"\nfunc pressed(\"A\")\n    print(\"p\")\nend\n"
        );
        let mut r = run(&main, &["print(S.scroll.maxX, S.scroll.maxY)"]);
        for (phase, y) in [
            (TouchPhase::Down, 0.0),
            (TouchPhase::Move, -40.0),
            (TouchPhase::Move, -80.0),
            (TouchPhase::Up, -80.0),
        ] {
            r.touch(phase, 0, 0.0, y);
        }
        let s = r.snapshot();
        assert_clean(&s);
        let maxes = r.eval("S.scroll.maxX, S.scroll.maxY");
        assert!(
            !maxes.contains("nan") && !maxes.contains("inf"),
            "size {size}: {maxes}"
        );
    }
}

#[test]
fn a_scroll_made_with_nan_or_infinite_numbers_keeps_the_draw_list_finite() {
    for args in [
        "0/0, 0, 100, 100",
        "0, 0/0, 100, 100",
        "0, 0, 0/0, 100",
        "0, 0, 100, 1/0",
        "0, 0, -1/0, 100",
    ] {
        let main = format!(
            "create.Scroll(\"S\", {args})\ncreate.Square(\"A\", 0, 0, 50, 50)\nS.objects = \"A\"\n"
        );
        // An exported game (no stop on errors) makes the numbers safe; a run that stops on
        // errors refuses nan and inf sizes (see the next test), positions are always safe.
        let mut r = match open_scene_with(EMPTY_SCENE, &main, &[], false) {
            Ok(r) => r,
            Err(e) => panic!("the game did not start: {}", e.render()),
        };
        r.touch(TouchPhase::Down, 0, 0.0, 0.0);
        r.touch(TouchPhase::Move, 0, 0.0, -80.0);
        r.touch(TouchPhase::Up, 0, 0.0, -80.0);
        let s = r.snapshot();
        assert_clean(&s);
    }
}

#[test]
fn nan_and_infinite_sizes_or_radius_are_refused_with_usage_in_a_run_that_stops() {
    for (main, word, usage) in [
        (
            "create.Scroll(\"S\", 0, 0, 0/0, 100)\n",
            "width must be a finite number, got nan",
            "usage: create.Scroll(name, x, y, width, height)",
        ),
        (
            "create.Scroll(\"S\", 0, 0, 100, 1/0)\n",
            "height must be a finite number, got inf",
            "usage: create.Scroll(name, x, y, width, height)",
        ),
        (
            "create.Joystick(\"J\", 0, 0, -1/0, 100, 50)\n",
            "width must be a finite number, got -inf",
            "usage: create.Joystick(name, x, y, width, height, radius)",
        ),
        (
            "create.Joystick(\"J\", 0, 0, 100, 100, 0/0)\n",
            "radius must be a finite number, got nan",
            "usage: create.Joystick(name, x, y, width, height, radius)",
        ),
        (
            "create.Joystick(\"J\", 0, 0, 100, 100, 1/0)\n",
            "radius must be a finite number, got inf",
            "example: create.Joystick(",
        ),
    ] {
        let text = rendered(main);
        assert!(text.contains(word), "{main}: {text}");
        assert!(text.contains(usage), "{main}: {text}");
    }
}

#[test]
fn an_exported_game_makes_nan_sizes_safe_instead_of_stopping() {
    let main =
        "create.Joystick(\"J\", 0, 0, 0/0, 100, 1/0)\ncreate.Scroll(\"S\", 0, 0, 1/0, 0/0)\n";
    let mut r = match open_scene_with(EMPTY_SCENE, main, &[], false) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    };
    r.frames(2);
    assert_clean(&r.snapshot());
}

#[test]
fn a_bare_word_that_is_not_a_choice_says_what_the_property_takes() {
    let text = rendered("create.Joystick(\"J\", 0, 0, 100, 100, 50)\nJ.type = hello\n");
    assert!(text.contains("undefined name 'hello'"), "{text}");
    assert!(
        text.contains("usage: obj.type = dynamic / static"),
        "{text}"
    );
    assert!(text.contains("fixed, dynamic or following"), "{text}");
    let text = rendered("create.Scroll(\"S\", 0, 0, 100, 100)\nS.direction = diagonal\n");
    assert!(
        text.contains("usage: scroll.direction = vertical / horizontal / both"),
        "{text}"
    );
    assert!(
        text.contains("example: Shop.direction = horizontal"),
        "{text}"
    );
    // A word that is a choice, and any other assignment, are unchanged.
    let ok =
        rendered("create.Scroll(\"S\", 0, 0, 100, 100)\nS.direction = vertical\nnope = hello\n");
    assert!(ok.contains("undefined name 'hello'"), "{ok}");
    assert!(!ok.contains("usage: scroll.direction"), "{ok}");
}

#[test]
fn jump_on_a_joystick_or_a_scroll_does_not_ask_for_a_body_type() {
    let text = rendered("create.Joystick(\"J\", 0, 0, 100, 100, 50)\nJ.jump(5)\n");
    assert!(text.contains("is a Joystick"), "{text}");
    assert!(!text.contains("type = dynamic first"), "{text}");
    let text = rendered("create.Scroll(\"S\", 0, 0, 100, 100)\nS.jump(5)\n");
    assert!(text.contains("is a Scroll"), "{text}");
    assert!(!text.contains("type = dynamic first"), "{text}");
    // A plain object keeps the old hint.
    let text = rendered("create.Square(\"Q\", 0, 0, 10, 10)\nQ.jump(5)\n");
    assert!(text.contains("write Q.type = dynamic first"), "{text}");
}

#[test]
fn function_as_a_map_key_is_named_as_written() {
    let text = rendered("var m = {function: 1}\n");
    assert!(text.contains("found 'function'"), "{text}");
    let text = rendered("var m = {func: 1}\n");
    assert!(text.contains("found 'func'"), "{text}");
}

#[test]
fn an_object_index_of_the_wrong_type_shows_the_short_form_and_the_find_object_note() {
    let text = rendered("create.Square(\"E\", 0, 0, 10, 10)\nprint(E[\"x\"])\n");
    assert!(
        text.contains("the number in E[...] must be a whole number, got string"),
        "{text}"
    );
    assert!(text.contains("usage: Name[index]"), "{text}");
    assert!(text.contains("example: Enemy[0].x = 100"), "{text}");
    assert!(text.contains("find.object(\"x\")"), "{text}");
    assert!(!text.contains("find.objectAt"), "{text}");
}

#[test]
fn a_scroll_position_of_infinity_is_clamped_not_stored() {
    let mut r = run(
        &format!("{SHOP}var inf = 1/0\nShop.scroll.y = inf\n"),
        &["print(Shop.scroll.y, Shop.scroll.maxY)"],
    );
    let out = r.eval("Shop.scroll.y, Shop.scroll.maxY");
    // 3 items 100 apart in a 200 tall area: maxY is 90; infinity must clamp to it.
    assert_eq!(out, "90.0 90.0", "scroll.y = infinity");
    assert_clean(&r.snapshot());
}

// ---- Scroll: lifecycle -------------------------------------------------------------------------

#[test]
fn destroying_a_scroll_while_a_finger_drags_it_leaves_no_stuck_finger() {
    let mut r = run(
        &format!(
            "{SHOP}create.Square(\"Btn\", 0, -400, 100, 100)\nfunc pressed(\"Btn\")\n    print(\"btn\")\nend\n"
        ),
        &["destroy.object(Shop)", "print(len(find.objects(\"Item\")))"],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 50.0);
    r.touch(TouchPhase::Move, 0, 0.0, 0.0);
    r.touch(TouchPhase::Move, 0, 0.0, -30.0);
    r.act("destroy.object(Shop)");
    r.touch(TouchPhase::Move, 0, 0.0, -60.0);
    r.touch(TouchPhase::Up, 0, 0.0, -60.0);
    assert_eq!(r.eval("len(find.objects(\"Item\"))"), "0");
    // The same finger id works again at once.
    r.touch(TouchPhase::Down, 0, 0.0, -400.0);
    r.touch(TouchPhase::Up, 0, 0.0, -400.0);
    assert_eq!(r.out.contents().trim_end().lines().last(), Some("btn"));
}

#[test]
fn destroying_the_pressed_member_while_scrolling_does_not_break_the_scroll() {
    let mut r = run(
        &format!("{SHOP}Shop.momentum = false\n"),
        &[
            "destroy.object(Item[0])",
            "print(len(find.objects(\"Item\")), Shop.scroll.y, Shop.scroll.maxY)",
        ],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 50.0);
    r.touch(TouchPhase::Move, 0, 0.0, 20.0);
    r.touch(TouchPhase::Move, 0, 0.0, -20.0);
    r.act("destroy.object(Item[0])");
    r.touch(TouchPhase::Move, 0, 0.0, -40.0);
    r.touch(TouchPhase::Up, 0, 0.0, -40.0);
    let out = r.eval("len(find.objects(\"Item\")), Shop.scroll.y, Shop.scroll.maxY");
    assert!(out.starts_with("2 "), "{out}");
    assert_clean(&r.snapshot());
}

#[test]
fn a_scene_switch_with_fingers_on_a_scroll_and_a_joystick_starts_clean() {
    let manifest = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
        scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}, \
        Other: {file: res(\"other.mscn\"), script: res(\"other.murka\")}}\n";
    let main = "create.Scroll(\"Shop\", -300, 0, 300, 400)\nShop.objects = \"Item\"\n\
        for i in range(5) do\n    create.Square(\"Item\", -300, 150 - i * 100, 200, 80)\nend\n\
        create.Joystick(\"Move\", 300, 0, 300, 400, 100)\n\
        func input(event)\n    if event.type == \"key\" then\n        scene.switch(\"Other\")\n    end\nend\n";
    let other = "create.Square(\"Btn\", 0, 0, 200, 200)\nfunc pressed(\"Btn\")\n    print(\"btn\")\nend\n\
        func released(\"Btn\")\n    print(\"rel\")\nend\n";
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", manifest)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.mscn", "mscn 1\n\nnode Other: Node\nend\n")
        .unwrap()
        .with_file("other.murka", other)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    let mut r = Run {
        game,
        out,
        actions: Vec::new(),
    };
    // Finger 0 drags the scroll, finger 1 holds the joystick, then the scene ends.
    r.touch(TouchPhase::Down, 0, -300.0, 150.0);
    r.touch(TouchPhase::Move, 0, -300.0, 100.0);
    r.touch(TouchPhase::Move, 0, -300.0, 20.0);
    r.touch(TouchPhase::Down, 1, 300.0, 0.0);
    r.touch(TouchPhase::Move, 1, 350.0, 0.0);
    r.game.key("go");
    r.frames(3);
    // Fingers still down in the new scene: lifting them must not break anything.
    r.touch(TouchPhase::Up, 0, -300.0, 20.0);
    r.touch(TouchPhase::Up, 1, 350.0, 0.0);
    // And new touches work.
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    r.touch(TouchPhase::Up, 0, 0.0, 0.0);
    assert!(
        r.out.contents().contains("btn\nrel\n"),
        "{}",
        r.out.contents()
    );
    assert_clean(&r.snapshot());
}

#[test]
fn a_second_finger_taps_a_member_while_the_first_scrolls() {
    let mut r = run(
        &format!(
            "{SHOP}Shop.momentum = false\nfunc pressed(\"Item\")\n    print(\"p\", event.object.y)\nend\n\
             func released(\"Item\")\n    print(\"r\", event.scrolled)\nend\n"
        ),
        &[],
    );
    // Finger 0 on the empty side of the scroll scrolls it (a finger on the area's empty part).
    r.touch(TouchPhase::Down, 0, 190.0, 90.0);
    r.touch(TouchPhase::Move, 0, 190.0, 60.0);
    r.touch(TouchPhase::Move, 0, 190.0, 20.0);
    let before = r.out.contents().len();
    // Finger 1 taps a member while finger 0 is still scrolling.
    r.touch(TouchPhase::Down, 1, 0.0, -20.0);
    r.touch(TouchPhase::Up, 1, 0.0, -20.0);
    let printed = r.out.contents()[before..].to_owned();
    assert!(
        printed.contains("p ") && printed.contains("r false"),
        "the second finger's tap was lost: {printed:?}"
    );
    r.touch(TouchPhase::Up, 0, 190.0, 20.0);
}

#[test]
fn a_fling_ends_when_the_scroll_is_hidden_and_does_not_move_a_hidden_scroll() {
    let mut r = run(SHOP, &["Shop.visible = false", "print(Shop.scroll.y)"]);
    r.touch(TouchPhase::Down, 0, 190.0, 90.0);
    r.touch(TouchPhase::Move, 0, 190.0, 50.0);
    r.touch(TouchPhase::Move, 0, 190.0, 10.0);
    r.touch(TouchPhase::Up, 0, 190.0, 10.0);
    r.act("Shop.visible = false");
    let a = r.eval("Shop.scroll.y");
    r.frames(60);
    let b = r.eval("Shop.scroll.y");
    assert_eq!(a, b, "a hidden scroll kept flinging");
}

// ---- Joystick: odd sizes and numbers -----------------------------------------------------------

#[test]
fn a_joystick_with_radius_zero_gives_sane_values() {
    let mut r = run(
        "create.Joystick(\"Move\", 0, 0, 400, 400, 0)\n",
        &["print(Move.strength, Move.direction.x, Move.direction.y, Move.angle)"],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    r.touch(TouchPhase::Move, 0, 80.0, 0.0);
    let out = r.eval("Move.strength, Move.direction.x, Move.direction.y, Move.angle");
    assert!(!out.contains("nan") && !out.contains("inf"), "{out}");
    let strength: i64 = out.split(' ').next().unwrap().parse().unwrap();
    assert!((0..=100).contains(&strength), "{out}");
    assert_clean(&r.snapshot());
}

#[test]
fn a_joystick_made_with_odd_numbers_stays_finite() {
    for args in [
        "0, 0, 400, 400, 1/0",
        "0, 0, 400, 400, 0/0",
        "0, 0, 0/0, 400, 50",
        "0, 0, 0, 0, 50",
        "0/0, 0, 400, 400, 50",
        "0, 0, -400, -400, 50",
    ] {
        // Like an exported game: nan and inf are made safe (a run that stops on errors
        // refuses them, see nan_and_infinite_sizes_or_radius_are_refused_with_usage...).
        let main = format!("create.Joystick(\"Move\", {args})\n");
        let actions = ["print(Move.strength, Move.direction.x, Move.direction.y, Move.angle)"];
        let mut r = match open_scene_with(EMPTY_SCENE, &main, &actions, false) {
            Ok(r) => r,
            Err(e) => panic!("the game did not start: {}", e.render()),
        };
        r.touch(TouchPhase::Down, 0, 0.0, 0.0);
        r.touch(TouchPhase::Move, 0, 60.0, 30.0);
        let out = r.eval("Move.strength, Move.direction.x, Move.direction.y, Move.angle");
        assert!(
            !out.contains("nan") && !out.contains("inf"),
            "create.Joystick(\"Move\", {args}): {out}"
        );
        let snap = r.snapshot();
        assert_clean(&snap);
    }
}

#[test]
fn a_joystick_with_a_huge_deadzone_stays_at_zero() {
    let mut r = run(
        &format!("{MOVE}Move.deadzone = 100000\n"),
        &["print(Move.strength, Move.direction.x, Move.direction.y, Move.angle)"],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    r.touch(TouchPhase::Move, 0, 190.0, 0.0);
    assert_eq!(
        r.eval("Move.strength, Move.direction.x, Move.direction.y, Move.angle"),
        "0 0.0 0.0 nil"
    );
}

#[test]
fn destroying_a_held_joystick_frees_the_finger_for_other_objects() {
    let mut r = run(
        &format!(
            "create.Square(\"Btn\", 0, 0, 100, 100)\nfunc pressed(\"Btn\")\n    print(\"btn\")\nend\n{MOVE}"
        ),
        &["destroy.object(Move)"],
    );
    // Btn sits under the joystick (made before it): the joystick takes the finger.
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    assert_eq!(r.out.contents(), "");
    r.act("destroy.object(Move)");
    r.touch(TouchPhase::Move, 0, 20.0, 20.0);
    r.touch(TouchPhase::Up, 0, 20.0, 20.0);
    // A fresh tap reaches the button now.
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    assert_eq!(r.out.contents(), "btn\n");
}

#[test]
fn joystick_values_are_zero_again_after_the_finger_lifts() {
    let mut r = run(
        MOVE,
        &["print(Move.strength, Move.direction.x, Move.angle, Move.active)"],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    r.touch(TouchPhase::Move, 0, 90.0, 0.0);
    assert_eq!(
        r.eval("Move.strength, Move.direction.x, Move.angle, Move.active"),
        "90 0.9 90.0 true"
    );
    r.touch(TouchPhase::Up, 0, 90.0, 0.0);
    assert_eq!(
        r.eval("Move.strength, Move.direction.x, Move.angle, Move.active"),
        "0 0.0 nil false"
    );
}

#[test]
fn the_cancel_phase_frees_a_joystick_and_a_scroll_finger_too() {
    let mut r = run(
        &format!("{SHOP}create.Joystick(\"Move\", 600, 0, 400, 400, 100)\n"),
        &["print(Move.active)", "print(Shop.scroll.y)"],
    );
    r.touch(TouchPhase::Down, 0, 600.0, 0.0);
    assert_eq!(r.eval("Move.active"), "true");
    r.touch(TouchPhase::Cancel, 0, 600.0, 0.0);
    assert_eq!(r.eval("Move.active"), "false");
}

fn first_pair_after(line: &str, key: &str) -> (f64, f64) {
    let rest = &line[line.find(key).unwrap() + key.len()..];
    let open = rest.find('(').unwrap();
    let close = rest.find(')').unwrap();
    let mut it = rest[open + 1..close]
        .split(", ")
        .map(|v| v.parse::<f64>().unwrap());
    (it.next().unwrap(), it.next().unwrap())
}

#[test]
fn a_shaking_scroll_moves_its_clip_with_its_members() {
    let mut r = run(&format!("{SHOP}Shop.shake(20, 8, 1)\n"), &[]);
    let mut moved = false;
    for _ in 0..30 {
        let s = r.snapshot();
        let clip = s.lines().find(|l| l.contains("clip (")).unwrap();
        let (cx0, cy0) = first_pair_after(clip, "clip ");
        let item = s.lines().find(|l| l.contains("\"Item\" rect at")).unwrap();
        let (ix, iy) = first_pair_after(item, "rect at ");
        // Unshaken: clip corner (-200, -100)... first item at (0, 50).
        let (dx_clip, dy_clip) = (cx0 + 200.0, cy0 + 100.0);
        let (dx_item, dy_item) = (ix, iy - 50.0);
        assert!(
            (dx_clip - dx_item).abs() < 0.01 && (dy_clip - dy_item).abs() < 0.01,
            "clip moved by ({dx_clip}, {dy_clip}) but the member by ({dx_item}, {dy_item}):\n{s}"
        );
        moved |= dx_clip.abs() > 0.5 || dy_clip.abs() > 0.5;
    }
    assert!(moved, "the scroll never shook");
}

#[test]
fn camera_shake_leaves_a_fixed_scroll_and_its_clip_still() {
    let mut r = run(
        &format!("{SHOP}Shop.fixed = true\ncamera.shake(50, 8, 1)\n"),
        &[],
    );
    for _ in 0..20 {
        let s = r.snapshot();
        assert!(
            s.contains("fixed \"Shop\" clip (-200, -100) to (200, 100)"),
            "{s}"
        );
        assert!(s.contains("fixed \"Item\" rect at (0, 50)"), "{s}");
    }
}

#[test]
fn a_shaking_joystick_hit_area_stays_put() {
    // Shake is visual only: touches use the unshaken place (docs/m15.1.md §5).
    let mut r = run(
        &format!("{MOVE}Move.shake(100, 8, 5)\n"),
        &["print(Move.active)"],
    );
    r.frames(10);
    // Just inside the unshaken area corner.
    r.touch(TouchPhase::Down, 0, 195.0, 195.0);
    assert_eq!(r.eval("Move.active"), "true");
    r.touch(TouchPhase::Up, 0, 195.0, 195.0);
    r.touch(TouchPhase::Down, 0, 205.0, 195.0);
    assert_eq!(r.eval("Move.active"), "false");
}

// ---- find.objects / Enemy[i] --------------------------------------------------------------------

const ENEMIES: &str = "mscn 1\n\nnode Main: Node\n    node Enemy: GameObject\n        x = 1.0\n    end\n\
    node Group: Node\n        node Enemy: GameObject\n            x = 2.0\n        end\n    end\nend\n";

#[test]
fn scene_file_objects_come_before_created_ones_and_names_stay_live() {
    let mut r = run_in(
        ENEMIES,
        "create.Square(\"Enemy\", 3, 0, 10, 10)\nfunc update(dt)\nend\n",
        &[
            "print(Enemy[0].x, Enemy[1].x, Enemy[2].x, Enemy[-1].x)",
            "destroy.object(Enemy[0])\nprint(Enemy[0].x, len(find.objects(\"Enemy\")))",
            "print(find.objects(\"Enemy\")[1].x)",
        ],
    );
    r.frames(1);
    assert_eq!(
        r.eval("Enemy[0].x, Enemy[1].x, Enemy[2].x, Enemy[-1].x"),
        "1.0 2.0 3.0 3.0"
    );
    assert_eq!(r.eval("find.objects(\"Enemy\")[1].x"), "2.0");
}

#[test]
fn an_object_index_works_in_every_position() {
    let mut r = run(
        "for i in range(3) do\n    create.Square(\"E\", i * 10, 0, 10, 10)\nend\n\
         E[1].x += 5\nE[2].alpha.smooth = 0, 0.1\nE[0].move(1, 1)\n\
         var xs = [E[0].x, E[1].x]\nvar n = 0\n\
         for i in range(3) do\n    n += E[i].x\nend\nprint(xs, n, E[1 + 1].x, E[len(find.objects(\"E\")) - 1].x)\n",
        &[],
    );
    r.frames(10);
    assert_eq!(r.out.contents().trim_end(), "[1.0, 15.0] 36.0 20.0 20.0");
    // the alpha tween ran on the third object (alpha 0 hides it from the draw list)
    let s = r.snapshot();
    assert_eq!(s.matches("\"E\" rect").count(), 2, "{s}");
}

#[test]
fn an_index_on_a_name_made_only_in_a_function_is_a_compile_error_with_a_hint() {
    let text = rendered("func f()\n    print(Ghost[0])\nend\nf()\n");
    assert!(text.contains("undefined name 'Ghost'"), "{text}");
}

#[test]
fn a_numbered_object_in_a_handler_header_says_what_to_do_instead() {
    let text = rendered("create.Square(\"E\", 0, 0, 10, 10)\nfunc pressed(E[1])\nend\n");
    assert!(text.contains("error"), "{text}");
    // The user gets the handler hint (docs/m15.1.md §3.2), not just "expected ')'".
    assert!(
        text.contains("event.object") || text.contains("in quotes"),
        "func pressed(E[1]) only says: {text}"
    );
}

#[test]
fn a_float_index_with_no_fraction_follows_the_list_rule() {
    // Lists take only ints today; `E[2.0]` must follow the same rule (docs/m15.1.md §3.2).
    let list = rendered("var l = [1, 2, 3]\nprint(l[1.0])\n");
    assert!(list.contains("must be an int"), "{list}");
    let obj = rendered("create.Square(\"E\", 0, 0, 10, 10)\nprint(E[0.0])\n");
    assert!(obj.contains("whole number"), "{obj}");
}

#[test]
fn the_out_of_range_error_of_an_object_index_shows_the_short_form_usage() {
    let text = rendered("create.Square(\"E\", 0, 0, 10, 10)\nprint(E[3])\n");
    assert!(text.contains("only E[0] exists"), "{text}");
    // docs/m15.1.md §3.2: usage `Name[index]`, example `Enemy[0].x = 100`.
    assert!(
        text.contains("usage: E[index]") || text.contains("usage: Name[index]"),
        "{text}"
    );
}

// ---- function ----------------------------------------------------------------------------------

#[test]
fn function_works_for_every_kind_of_function() {
    let mut r = run(
        "function add(a, b) return a + b end\n\
         var twice = function(x) return x * 2 end\n\
         class K\n    function go(n) return n + 1 end\nend\n\
         create.class.K(\"k\", 0, 0)\n\
         var f: function = add\n\
         print(add(1, 2), twice(4), k.go(1), f(3, 4), type(f), type(twice))\n\
         function inner()\n    function nested() return 7 end\n    return nested()\nend\nprint(inner())\n",
        &[],
    );
    r.frames(1);
    assert_eq!(r.out.contents(), "3 8 2 7 func func\n7\n");
}

#[test]
fn locking_a_variable_to_the_function_type_rejects_other_values() {
    let text = rendered("var f: function = func() end\nf = 5\n");
    assert!(text.contains("error"), "{text}");
    assert!(
        text.contains("func"),
        "the locked type is written func: {text}"
    );
}

#[test]
fn function_cannot_be_a_name_in_any_position() {
    for src in [
        "var function = 1\n",
        "func f(function) end\n",
        "class function\nend\n",
        "global function = 1\n",
        "for function in [1] do end\n",
        "create.Square(\"function\", 0, 0, 1, 1)\nprint(function.x)\n",
    ] {
        let text = rendered(src);
        assert!(text.contains("error"), "{src}: {text}");
        assert!(!text.contains("panicked"), "{src}: {text}");
    }
}

#[test]
fn the_other_languages_hint_still_names_function_and_def() {
    let text = rendered("def f()\nend\n");
    assert!(text.contains("func"), "{text}");
}

// ---- background color --------------------------------------------------------------------------

fn clear_of(rendering: &str) -> Result<String, String> {
    let text = format!(
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
         scenes = {{Main: {{script: res(\"main.murka\")}}}}\n{rendering}"
    );
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", text.as_str())
        .unwrap()
        .with_file("main.murka", "")
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).map_err(|e| e.render())?;
    game.start().map_err(|e| e.render())?;
    let list = game.frame(DT).map_err(|e| e.render())?.clone();
    Ok(list
        .snapshot(&game.world().tree)
        .lines()
        .next()
        .unwrap()
        .to_owned())
}

#[test]
fn the_project_background_color_is_the_clear_color() {
    assert!(clear_of("").unwrap().starts_with("clear #1d1d26ff "));
    assert!(
        clear_of("rendering = {clearColor: \"#ff8800\"}\n")
            .unwrap()
            .starts_with("clear #ff8800ff ")
    );
    // Upper case and the short form are the same colors.
    assert!(
        clear_of("rendering = {clearColor: \"#FF8800\"}\n")
            .unwrap()
            .starts_with("clear #ff8800ff ")
    );
    assert!(
        clear_of("rendering = {clearColor: \"#f80\"}\n")
            .unwrap()
            .starts_with("clear #ff8800ff ")
    );
    // The editor writes #rrggbb and keeps other keys of `rendering`.
    assert!(
        clear_of("rendering = {defaultFilter: \"nearest\", clearColor: \"#000000\"}\n")
            .unwrap()
            .starts_with("clear #000000ff ")
    );
}

#[test]
fn a_bad_background_color_is_a_project_error_that_names_the_key() {
    for bad in [
        "\"red\"",
        "\"#12\"",
        "\"#12345\"",
        "\"ff8800\"",
        "\"#gg0000\"",
        "5",
        "\"\"",
        "nil",
    ] {
        let e = clear_of(&format!("rendering = {{clearColor: {bad}}}\n"))
            .expect_err(&format!("{bad} should be refused"));
        assert!(e.contains("clearColor"), "{bad}: {e}");
    }
}

#[test]
fn a_background_color_is_not_a_script_setting() {
    // docs/m15.1.md §2 (answer 93b): `game.background` does not exist.
    let text = rendered("game.background = RGB(1, 2, 3)\n");
    assert!(text.contains("background"), "{text}");
}

// ---- orientation: odd surfaces ------------------------------------------------------------------

const AUTO_MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 720, height: 1280, stretch: \"expand\", orientation: \"auto\"}\n";

fn auto_game(main: &str) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", AUTO_MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap();
    (game, out)
}

#[test]
fn an_auto_game_survives_degenerate_surfaces() {
    let (mut game, out) = auto_game(
        "create.Scroll(\"S\", 0, 0, 300, 300)\ncreate.Square(\"A\", 0, 0, 50, 50)\nS.objects = \"A\"\n\
         create.Joystick(\"J\", 0, 0, 300, 300, 50)\n\
         func update(dt)\n    print(screen.orientation, screen.width, screen.height)\nend\n",
    );
    for (w, h) in [
        (0, 0),
        (0, 100),
        (100, 0),
        (1, 1),
        (1, 5000),
        (5000, 1),
        (1920, 1080),
        (1080, 1920),
    ] {
        game.engine.set_surface_size(w, h);
        game.touch_at(TouchPhase::Down, 0, 3.0, 4.0);
        let list = game
            .frame(DT)
            .unwrap_or_else(|e| panic!("{w}x{h}: {}", e.render()))
            .clone();
        game.touch_at(TouchPhase::Move, 0, 30.0, 40.0);
        game.frame(DT)
            .unwrap_or_else(|e| panic!("{w}x{h}: {}", e.render()));
        game.touch_at(TouchPhase::Up, 0, 30.0, 40.0);
        game.frame(DT).unwrap();
        assert_clean(&list.snapshot(&game.world().tree));
        let printed = out.contents();
        assert!(
            !printed.to_lowercase().contains("nan") && !printed.contains("inf"),
            "{w}x{h}: {printed}"
        );
    }
    // The last printed values are the normal portrait ones again.
    assert!(
        out.contents().trim_end().ends_with("portrait 720.0 1280.0"),
        "{}",
        out.contents()
    );
}

#[test]
fn turning_the_phone_while_a_joystick_is_held_keeps_the_finger() {
    let (mut game, out) = auto_game(
        "create.Joystick(\"J\", 0, 0, 400, 400, 100)\n\
         func update(dt)\n    print(J.active, J.strength)\nend\n",
    );
    game.engine.set_surface_size(1080, 1920);
    game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    game.frame(DT).unwrap();
    game.touch_at(TouchPhase::Move, 0, 50.0, 0.0);
    game.frame(DT).unwrap();
    game.engine.set_surface_size(1920, 1080);
    game.frame(DT).unwrap();
    game.touch_at(TouchPhase::Move, 0, 50.0, 0.0);
    game.frame(DT).unwrap();
    let last = out.contents().trim_end().lines().last().unwrap().to_owned();
    assert_eq!(last, "true 50", "{}", out.contents());
}

#[test]
fn joystick_angle_runs_clockwise_from_up_through_all_four_sides() {
    let mut r = run(
        MOVE,
        &["print(Move.strength, Move.direction.x, Move.direction.y, Move.angle)"],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    for (x, y, dx, dy, angle) in [
        (0.0, 60.0, "0.0", "0.6", "0.0"),
        (60.0, 0.0, "0.6", "0.0", "90.0"),
        (0.0, -60.0, "0.0", "-0.6", "180.0"),
        (-60.0, 0.0, "-0.6", "0.0", "270.0"),
    ] {
        r.touch(TouchPhase::Move, 0, x, y);
        assert_eq!(
            r.eval("Move.strength, Move.direction.x, Move.direction.y, Move.angle"),
            format!("60 {dx} {dy} {angle}"),
            "finger at ({x}, {y})"
        );
    }
    // Past the radius: strength 100, direction of length 1, base stays (fixed).
    r.touch(TouchPhase::Move, 0, 0.0, 300.0);
    assert_eq!(
        r.eval("Move.strength, Move.direction.x, Move.direction.y, Move.angle"),
        "100 0.0 1.0 0.0"
    );
}

#[test]
fn event_scrolled_is_false_in_pressed_and_released_of_a_tap() {
    let mut r = run(
        &format!(
            "{SHOP}func pressed(\"Item\")\n    print(\"p\", event.scrolled)\nend\n\
             func released(\"Item\")\n    print(\"r\", event.scrolled)\nend\n\
             func hold(\"Item\")\n    print(\"h\", event.scrolled)\nend\n"
        ),
        &[],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 50.0);
    r.touch(TouchPhase::Up, 0, 0.0, 50.0);
    let out = r.out.contents();
    assert!(out.starts_with("p false\n"), "{out}");
    assert!(out.trim_end().ends_with("r false"), "{out}");
}

#[test]
fn an_object_outside_any_scroll_has_no_scrolled_flag_surprise() {
    let mut r = run(
        "create.Square(\"Btn\", 0, 0, 100, 100)\nfunc released(\"Btn\")\n    print(event.scrolled)\nend\n",
        &[],
    );
    r.touch(TouchPhase::Down, 0, 0.0, 0.0);
    r.touch(TouchPhase::Up, 0, 0.0, 0.0);
    let out = r.out.contents();
    // Either false or nil is fine; an error is not (frames would have panicked).
    assert!(out == "false\n" || out == "nil\n", "{out}");
}
