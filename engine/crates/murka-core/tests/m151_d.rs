//! M15.1 part D (`docs/m15.1.md` §6, answers 80a–84a): `Scroll` objects — live membership by
//! name, member coordinates, clipping (`PushClip`/`PopClip`), the range, fling, touches
//! (`pressed` at once, `released` with `event.scrolled` when the scroll takes the finger),
//! `fixed`, `.mscn` scrolls, the scene-code reader and the error hints.

use murka_core::scenecode::scene_json;
use murka_core::vfs::{MemoryVfs, Vfs};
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

    fn touch(&mut self, phase: TouchPhase, x: f64, y: f64) {
        self.game.touch_at(phase, 0, x, y);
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

/// Lines of a snapshot that mention `name` (or the clip lines).
fn lines_of<'a>(snapshot: &'a str, what: &str) -> Vec<&'a str> {
    snapshot.lines().filter(|l| l.contains(what)).collect()
}

// A shop of three items, 100 px apart downwards, in a 400×200 scroll.
const SHOP: &str = "create.Scroll(\"Shop\", 0, 0, 400, 200)\n\
    Shop.objects = \"Item\"\n\
    for i in range(3) do\n    create.Square(\"Item\", 0, 50 - i * 100, 300, 80)\nend\n";

// ---- drawing and clipping ------------------------------------------------------------------

#[test]
fn members_are_drawn_inside_a_clip_and_move_with_the_scroll_position() {
    let mut r = run(SHOP, &["Shop.scroll.y = 60"]);
    let before = r.snapshot();
    let clip = lines_of(&before, "clip");
    assert_eq!(
        clip,
        [
            "world \"Shop\" clip (-200, -100) to (200, 100)",
            "world \"Shop\" end clip"
        ],
        "{before}"
    );
    // The see-through scroll draws no background; its members come between the clip lines.
    let items: Vec<&str> = before.lines().skip(1).collect();
    assert!(items[0].contains("clip"), "{before}");
    assert!(items[1].contains("\"Item\" rect at (0, 50)"), "{before}");
    assert!(items[3].contains("\"Item\" rect at (0, -150)"), "{before}");
    assert!(items[4].contains("end clip"), "{before}");
    // Scrolled down by 60: the content moves up.
    r.act("Shop.scroll.y = 60");
    let after = r.snapshot();
    assert!(after.contains("\"Item\" rect at (0, 110)"), "{after}");
    assert!(after.contains("\"Item\" rect at (0, -90)"), "{after}");
}

#[test]
fn a_scroll_color_draws_a_background_behind_the_members() {
    let mut r = run(&format!("{SHOP}Shop.color = RGB(10, 20, 30)\n"), &[]);
    let s = r.snapshot();
    let first = s.lines().nth(1).unwrap();
    assert!(
        first.starts_with("world \"Shop\" rect at (0, 0) size (400, 200)"),
        "{s}"
    );
    assert!(s.lines().nth(2).unwrap().contains("clip"), "{s}");
}

#[test]
fn a_hidden_scroll_draws_nothing_and_takes_no_touches() {
    let mut r = run(
        &format!("{SHOP}Shop.visible = false\nfunc pressed(\"Item\")\n    print(\"p\")\nend\n"),
        &[],
    );
    let s = r.snapshot();
    assert!(!s.contains("Item") && !s.contains("clip"), "{s}");
    r.touch(TouchPhase::Down, 0.0, 50.0);
    r.touch(TouchPhase::Up, 0.0, 50.0);
    assert_eq!(r.out.contents(), "");
}

// ---- coordinates ----------------------------------------------------------------------------

#[test]
fn members_keep_the_coordinates_they_were_given() {
    let mut r = run(
        "create.Scroll(\"Shop\", 100, 0, 400, 200)\ncreate.Square(\"A\", 150, -30, 50, 50)\n\
         Shop.objects = \"A\"\n",
        &[
            "create.Square(\"Low\", 100, -400, 10, 10)",
            "Shop.objects = \"A\", \"Low\"",
            "Shop.scroll.y = 50",
            "Shop.x = 200",
            "A.xy = 0, 0",
            "print(A.x, A.y)",
            "print(A.x, A.y, Shop.scroll.y)",
            "print(A.x)",
        ],
    );
    r.frames(1);
    assert_eq!(r.eval("A.x, A.y"), "150.0 -30.0");
    // Scrolling changes only where it is drawn.
    r.act("create.Square(\"Low\", 100, -400, 10, 10)");
    r.act("Shop.objects = \"A\", \"Low\"");
    r.act("Shop.scroll.y = 50");
    assert_eq!(r.eval("A.x, A.y, Shop.scroll.y"), "150.0 -30.0 50.0");
    let s = r.snapshot();
    assert!(s.contains("\"A\" rect at (150, 20)"), "{s}");
    // Moving the scroll moves its members (and their x/y).
    r.act("Shop.x = 200");
    assert_eq!(r.eval("A.x"), "250.0");
    // Setting a member's x/y uses the same coordinates.
    r.act("A.xy = 0, 0");
    assert_eq!(r.eval("A.x, A.y"), "0.0 0.0");
    let s = r.snapshot();
    assert!(s.contains("\"A\" rect at (0, 50)"), "{s}");
}

#[test]
fn members_can_move_smoothly_in_the_same_coordinates() {
    let mut r = run(
        "create.Scroll(\"Shop\", 100, 0, 400, 200)\ncreate.Square(\"A\", 100, 0, 50, 50)\n\
         Shop.objects = \"A\"\nA.x.smooth = 140, 0.5\n",
        &["print(A.x)"],
    );
    r.frames(40);
    assert_eq!(r.eval("A.x"), "140.0");
}

#[test]
fn removed_members_go_back_where_they_are_drawn() {
    let mut r = run(
        &format!("{SHOP}Shop.scroll.y = 40\n"),
        &["Shop.objects = nil", "print(find.objects(\"Item\")[0].y)"],
    );
    r.frames(1);
    r.act("Shop.objects = nil");
    let s = r.snapshot();
    assert!(
        !s.contains("clip (") || lines_of(&s, "Item").len() == 3,
        "{s}"
    );
    // Where they were drawn (moved up by 40), now plain objects.
    assert!(s.contains("\"Item\" rect at (0, 90)"), "{s}");
    let item_lines = lines_of(&s, "Item");
    let clip_end = s.lines().position(|l| l.contains("end clip")).unwrap();
    let first_item = s.lines().position(|l| l.contains("Item")).unwrap();
    assert!(first_item > clip_end, "{s}");
    assert_eq!(item_lines.len(), 3);
    assert_eq!(r.eval("find.objects(\"Item\")[0].y"), "90.0");
}

// ---- membership -----------------------------------------------------------------------------

#[test]
fn objects_made_later_with_a_member_name_join() {
    let mut r = run(
        SHOP,
        &[
            "create.Square(\"Item\", 0, -250, 300, 80)",
            "create.Square(\"Other\", 0, -500, 10, 10)",
            "Other.name = \"Item\"",
            "print(Shop.scroll.maxY, Shop.scroll.maxX)",
            "print(Shop.scroll.maxY)",
            "print(len(Shop.objects), Shop.objects[0])",
        ],
    );
    r.frames(1);
    // Content from y = 90 down to -190; the area goes down to -100: 90 px to scroll.
    assert_eq!(r.eval("Shop.scroll.maxY, Shop.scroll.maxX"), "90.0 0.0");
    r.act("create.Square(\"Item\", 0, -250, 300, 80)");
    assert_eq!(r.eval("Shop.scroll.maxY"), "190.0");
    // The new one is drawn inside the clip too.
    let s = r.snapshot();
    let end = s.lines().position(|l| l.contains("end clip")).unwrap();
    let last_item = s
        .lines()
        .collect::<Vec<_>>()
        .iter()
        .rposition(|l| l.contains("Item"))
        .unwrap();
    assert!(last_item < end, "{s}");
    // Renamed out: it leaves the scroll; renamed in: it joins.
    r.act("create.Square(\"Other\", 0, -500, 10, 10)");
    r.act("Other.name = \"Item\"");
    assert_eq!(r.eval("Shop.scroll.maxY"), "405.0");
    assert_eq!(r.eval("len(Shop.objects), Shop.objects[0]"), "1 Item");
}

#[test]
fn objects_takes_objects_and_names() {
    let mut r = run(
        "create.Scroll(\"Shop\", 0, 0, 400, 200)\nvar a = create.Square(\"A\", 0, 0, 10, 10)\n\
         create.Square(\"B\", 0, 0, 10, 10)\nShop.objects = a, \"B\"\n\
         print(Shop.objects)\n",
        &[],
    );
    r.frames(1);
    assert_eq!(
        r.out.contents(),
        "[<GameObject>, \"B\"]\n",
        "objects reads back as written"
    );
    let s = r.snapshot();
    assert_eq!(lines_of(&s, "clip").len(), 2, "{s}");
}

#[test]
fn a_member_destroyed_with_its_scroll() {
    let mut r = run(
        &format!("{SHOP}destroy.object(Shop)\n"),
        &["print(len(find.objects(\"Item\")))"],
    );
    r.frames(1);
    assert_eq!(r.eval("len(find.objects(\"Item\"))"), "0");
}

#[test]
fn a_scroll_in_a_scene_file_takes_its_objects() {
    let scene = "mscn 1\n\nnode Main: Node\n    node Shop: Scroll\n        size = [400.0, 200.0]\n\
        objects = [\"A\"]\n        direction = \"horizontal\"\n    end\n\
        node A: GameObject\n        x = 300.0\n        size = [100.0, 100.0]\n        shape = \"Square\"\n    end\nend\n";
    let mut r = run_in(
        scene,
        "",
        &[
            "print(Shop.scroll.maxX, Shop.scroll.maxY, A.x)",
            "print(Shop.direction)",
        ],
    );
    let s = r.snapshot();
    assert!(
        s.contains("world \"Shop\" clip (-200, -100) to (200, 100)"),
        "{s}"
    );
    let clip = s.lines().position(|l| l.contains("clip (")).unwrap();
    let a = s.lines().position(|l| l.contains("\"A\"")).unwrap();
    assert!(a > clip, "{s}");
    // Horizontal: the right edge at 350 is 150 past the area's right edge.
    assert_eq!(
        r.eval("Shop.scroll.maxX, Shop.scroll.maxY, A.x"),
        "150.0 0.0 300.0"
    );
    assert_eq!(r.eval("Shop.direction"), "horizontal");
}

// ---- touches --------------------------------------------------------------------------------

const TOUCH: &str = "func pressed(\"Item\")\n    print(\"pressed\", event.object.y)\nend\n\
    func released(\"Item\")\n    print(\"released\", event.scrolled)\nend\n\
    func hold(\"Item\")\n    print(\"hold\")\nend\n";

#[test]
fn a_tap_on_a_member_presses_and_releases_it() {
    let mut r = run(&format!("{SHOP}{TOUCH}"), &["print(Shop.scroll.y)"]);
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 10.0, 50.0);
    r.frames(1);
    // A small move, inside the deadzone (10).
    r.game.touch_at(TouchPhase::Move, 0, 10.0, 56.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Up, 0, 10.0, 56.0);
    r.frames(1);
    let out = r.out.contents();
    assert!(out.starts_with("pressed 50.0\n"), "{out}");
    assert!(out.contains("hold\n"), "{out}");
    assert!(out.ends_with("released false\n"), "{out}");
    assert_eq!(r.eval("Shop.scroll.y"), "0.0");
}

#[test]
fn a_drag_past_the_deadzone_releases_the_member_and_scrolls() {
    let mut r = run(
        &format!("{SHOP}Shop.momentum = false\n{TOUCH}"),
        &["print(Shop.scroll.y)"],
    );
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 10.0, 50.0);
    r.frames(1);
    assert_eq!(r.out.contents().lines().next(), Some("pressed 50.0"));
    // Up by 30: past the deadzone at once; the scroll takes the finger from 30 on.
    r.game.touch_at(TouchPhase::Move, 0, 10.0, 80.0);
    r.frames(1);
    let out = r.out.contents();
    assert!(out.contains("released true\n"), "{out}");
    let at_release = out.len();
    r.game.touch_at(TouchPhase::Move, 0, 10.0, 120.0);
    r.frames(5);
    // No hold after the release, and nothing else is pressed.
    assert_eq!(&r.out.contents()[at_release..], "");
    assert_eq!(r.eval("Shop.scroll.y"), "40.0");
    r.game.touch_at(TouchPhase::Up, 0, 10.0, 120.0);
    r.frames(10);
    // Lifting releases nothing more; without momentum the list stays.
    assert!(!r.out.contents()[at_release..].contains("released"));
    assert_eq!(r.eval("Shop.scroll.y"), "40.0");
}

#[test]
fn a_drag_stops_at_the_ends_of_the_range() {
    let mut r = run(
        &format!("{SHOP}Shop.momentum = false\n"),
        &["print(Shop.scroll.y)"],
    );
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 0.0, -50.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, 0.0, -30.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, 0.0, 500.0);
    r.frames(1);
    assert_eq!(r.eval("Shop.scroll.y"), "90.0");
    // Down again: back to the start, not past it.
    r.game.touch_at(TouchPhase::Move, 0, 0.0, -600.0);
    r.frames(1);
    assert_eq!(r.eval("Shop.scroll.y"), "0.0");
    r.game.touch_at(TouchPhase::Up, 0, 0.0, -600.0);
    r.frames(1);
}

#[test]
fn a_finger_on_the_empty_area_scrolls_after_the_deadzone() {
    // A member far right of the finger: the finger lands on the empty area.
    let mut r = run(
        &format!("{SHOP}Shop.momentum = false\n"),
        &["print(Shop.scroll.y)"],
    );
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 190.0, 0.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, 190.0, 8.0);
    r.frames(1);
    assert_eq!(r.eval("Shop.scroll.y"), "0.0");
    r.game.touch_at(TouchPhase::Move, 0, 190.0, 40.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, 190.0, 60.0);
    r.frames(1);
    assert_eq!(r.eval("Shop.scroll.y"), "20.0");
    r.game.touch_at(TouchPhase::Up, 0, 190.0, 60.0);
    r.frames(1);
}

#[test]
fn a_horizontal_scroll_ignores_vertical_moves() {
    let mut r = run(
        "create.Scroll(\"Row\", 0, 0, 200, 100)\nRow.direction = horizontal\n\
         Row.momentum = false\nRow.objects = \"Card\"\n\
         for i in range(4) do\n    create.Square(\"Card\", -50 + i * 100, 0, 90, 90)\nend\n",
        &[
            "print(Row.scroll.maxX, Row.scroll.maxY)",
            "print(Row.scroll.x)",
        ],
    );
    r.frames(1);
    assert_eq!(r.eval("Row.scroll.maxX, Row.scroll.maxY"), "195.0 0.0");
    r.game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    r.frames(1);
    // Vertical: no scrolling however far.
    r.game.touch_at(TouchPhase::Move, 0, 0.0, 40.0);
    r.frames(1);
    assert_eq!(r.eval("Row.scroll.x"), "0.0");
    // Left by 50 from the start: past the deadzone at 50, then 30 more.
    r.game.touch_at(TouchPhase::Move, 0, -50.0, 40.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, -80.0, 40.0);
    r.frames(1);
    assert_eq!(r.eval("Row.scroll.x"), "30.0");
    let s = r.snapshot();
    assert!(s.contains("\"Card\" rect at (-80, 0)"), "{s}");
    r.game.touch_at(TouchPhase::Up, 0, -80.0, 40.0);
    r.frames(1);
}

#[test]
fn a_quick_swipe_flings_and_stops_at_the_end() {
    let mut r = run(
        &format!(
            "{SHOP}for i in range(20) do\n    create.Square(\"Item\", 0, -300 - i * 100, 300, 80)\nend\n"
        ),
        &[
            "Shop.scroll.y = 0",
            "print(Shop.scroll.maxY)",
            "print(Shop.scroll.y)",
        ],
    );
    r.frames(1);
    let max: f64 = r.eval("Shop.scroll.maxY").parse().unwrap();
    assert!(max > 2000.0, "{max}");
    r.game.touch_at(TouchPhase::Down, 0, 0.0, -50.0);
    r.frames(1);
    // 40 px per frame upwards: 2400 px a second.
    for k in 1..=6 {
        r.game
            .touch_at(TouchPhase::Move, 0, 0.0, -50.0 + 40.0 * f64::from(k));
        r.frames(1);
    }
    let at_lift: f64 = r.eval("Shop.scroll.y").parse().unwrap();
    r.game.touch_at(TouchPhase::Up, 0, 0.0, 190.0);
    r.frames(10);
    let later: f64 = r.eval("Shop.scroll.y").parse().unwrap();
    assert!(later > at_lift + 100.0, "{at_lift} -> {later}");
    // It slows down and stops (at the end at the latest).
    r.frames(300);
    let end: f64 = r.eval("Shop.scroll.y").parse().unwrap();
    r.frames(30);
    let still: f64 = r.eval("Shop.scroll.y").parse().unwrap();
    assert_eq!(end, still);
    assert!(end <= max);
    // A finger down stops a running fling.
    r.act("Shop.scroll.y = 0");
    r.game.touch_at(TouchPhase::Down, 0, 0.0, -50.0);
    r.frames(1);
    for k in 1..=4 {
        r.game
            .touch_at(TouchPhase::Move, 0, 0.0, -50.0 + 50.0 * f64::from(k));
        r.frames(1);
    }
    r.game.touch_at(TouchPhase::Up, 0, 0.0, 150.0);
    r.frames(3);
    r.game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    r.frames(1);
    let held: f64 = r.eval("Shop.scroll.y").parse().unwrap();
    r.frames(10);
    assert_eq!(r.eval("Shop.scroll.y").parse::<f64>().unwrap(), held);
    r.game.touch_at(TouchPhase::Up, 0, 0.0, 0.0);
    r.frames(1);
}

#[test]
fn a_fling_hits_the_end_of_a_short_list() {
    let mut r = run(SHOP, &["print(Shop.scroll.y)"]);
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 0.0, -90.0);
    r.frames(1);
    for k in 1..=4 {
        r.game
            .touch_at(TouchPhase::Move, 0, 0.0, -90.0 + 20.0 * f64::from(k));
        r.frames(1);
    }
    r.game.touch_at(TouchPhase::Up, 0, 0.0, -10.0);
    r.frames(120);
    assert_eq!(r.eval("Shop.scroll.y"), "90.0");
}

#[test]
fn the_parts_outside_the_area_take_no_touches() {
    // The third item (y = -150) is below the area (down to -100).
    let mut r = run(
        &format!(
            "{SHOP}create.Square(\"Under\", 0, -150, 400, 100)\n\
         func pressed(\"Under\")\n    print(\"under\")\nend\n{TOUCH}"
        ),
        &["Shop.scroll.y = 90"],
    );
    r.frames(1);
    r.touch(TouchPhase::Down, 0.0, -140.0);
    r.touch(TouchPhase::Up, 0.0, -140.0);
    assert_eq!(r.out.contents(), "under\n");
    // Scrolled into view, it takes the touch.
    r.act("Shop.scroll.y = 90");
    r.frames(1);
    r.touch(TouchPhase::Down, 0.0, -60.0);
    r.touch(TouchPhase::Up, 0.0, -60.0);
    assert!(
        r.out
            .contents()
            .ends_with("pressed -150.0\nhold\nreleased false\n"),
        "{}",
        r.out.contents()
    );
}

#[test]
fn a_scroll_covers_what_is_below_it() {
    let mut r = run(
        "create.Square(\"Back\", 0, 0, 800, 800)\nfunc pressed(\"Back\")\n    print(\"back\")\nend\n\
         create.Scroll(\"Shop\", 0, 0, 400, 200)\n",
        &[],
    );
    r.frames(1);
    r.touch(TouchPhase::Down, 0.0, 0.0);
    r.touch(TouchPhase::Up, 0.0, 0.0);
    assert_eq!(r.out.contents(), "");
    // Outside the scroll's area the touch goes through as before.
    r.touch(TouchPhase::Down, 0.0, 300.0);
    r.touch(TouchPhase::Up, 0.0, 300.0);
    assert_eq!(r.out.contents(), "back\n");
}

// ---- space: not fixed by default (83b) ------------------------------------------------------

#[test]
fn a_scroll_follows_the_camera_unless_fixed() {
    let mut r = run(
        &format!("{SHOP}camera.x = 300\nfunc pressed(\"Item\")\n    print(\"p\")\nend\n"),
        &["Shop.fixed = true"],
    );
    let s = r.snapshot();
    assert!(s.contains("camera (300, 0)"), "{s}");
    assert!(s.contains("world \"Shop\" clip"), "{s}");
    // The screen center shows x = 300: no item there.
    r.touch(TouchPhase::Down, 0.0, 50.0);
    r.touch(TouchPhase::Up, 0.0, 50.0);
    assert_eq!(r.out.contents(), "");
    // The item at x = 0 is at -300 on the screen.
    r.touch(TouchPhase::Down, -300.0, 50.0);
    r.touch(TouchPhase::Up, -300.0, 50.0);
    assert_eq!(r.out.contents(), "p\n");
    // Fixed: on the screen; its members are fixed with it (their own `fixed` is ignored).
    r.act("Shop.fixed = true");
    let s = r.snapshot();
    assert!(
        s.contains("fixed \"Shop\" clip (-200, -100) to (200, 100)"),
        "{s}"
    );
    assert!(s.contains("fixed \"Item\" rect at (0, 50)"), "{s}");
    r.touch(TouchPhase::Down, 0.0, 50.0);
    r.touch(TouchPhase::Up, 0.0, 50.0);
    assert_eq!(r.out.contents(), "p\np\n");
}

#[test]
fn dragging_a_world_scroll_follows_the_finger_at_any_zoom() {
    let mut r = run(
        &format!("{SHOP}Shop.momentum = false\ncamera.zoom = 2\n"),
        &["print(Shop.scroll.y)"],
    );
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    r.frames(1);
    r.game.touch_at(TouchPhase::Move, 0, 0.0, 40.0);
    r.frames(1);
    // 40 screen pixels at zoom 2 are 20 world pixels.
    r.game.touch_at(TouchPhase::Move, 0, 0.0, 80.0);
    r.frames(1);
    assert_eq!(r.eval("Shop.scroll.y"), "20.0");
    r.game.touch_at(TouchPhase::Up, 0, 0.0, 80.0);
    r.frames(1);
}

// ---- properties -----------------------------------------------------------------------------

#[test]
fn scroll_position_is_kept_in_the_range_and_changes_smoothly() {
    let mut r = run(
        SHOP,
        &[
            "Shop.scroll.y = 5000",
            "Shop.scroll.y.smooth = 0, 0.3",
            "Shop.direction = \"both\"",
            "print(Shop.scroll.y)",
            "print(Shop.deadzone, Shop.direction, Shop.momentum, Shop.fixed)",
            "print(Shop.direction)",
            "print(Shop is Scroll, Shop is GameObject)",
        ],
    );
    r.frames(1);
    r.act("Shop.scroll.y = 5000");
    assert_eq!(r.eval("Shop.scroll.y"), "90.0");
    r.act("Shop.scroll.y.smooth = 0, 0.3");
    r.frames(30);
    assert_eq!(r.eval("Shop.scroll.y"), "0.0");
    assert_eq!(
        r.eval("Shop.deadzone, Shop.direction, Shop.momentum, Shop.fixed"),
        "10.0 vertical true false"
    );
    r.act("Shop.direction = \"both\"");
    assert_eq!(r.eval("Shop.direction"), "both");
    assert_eq!(r.eval("Shop is Scroll, Shop is GameObject"), "true true");
}

#[test]
fn lowercase_create_scroll_works() {
    let mut r = run(
        "var s = create.scroll(\"S\", 0, 0, 100, 100)\nprint(s)\n",
        &[],
    );
    r.frames(1);
    assert_eq!(r.out.contents(), "<Scroll \"S\">\n");
}

// ---- errors and hints -----------------------------------------------------------------------

#[test]
fn wrong_argument_counts_are_compile_errors_with_the_usage() {
    let text = rendered("create.Scroll(\"Shop\", 0, 0, 600)\n");
    assert!(text.contains("create.Scroll"), "{text}");
    assert!(
        text.contains("usage: create.Scroll(name, x, y, width, height)"),
        "{text}"
    );
    assert!(
        text.contains("example: create.Scroll(\"Shop\", 0, 0, 600, 800)"),
        "{text}"
    );
}

#[test]
fn physics_objects_and_scrolls_cannot_be_members() {
    let text = rendered(
        "create.Scroll(\"Shop\", 0, 0, 400, 200)\ncreate.Square(\"Ball\", 0, 0, 10, 10)\n\
         Ball.type = dynamic\nShop.objects = \"Ball\"\n",
    );
    assert!(text.contains("'Ball' has a physics body"), "{text}");
    assert!(text.contains("usage: scroll.objects = "), "{text}");

    let text = rendered(
        "create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.objects = \"Inner\"\n\
         create.Scroll(\"Inner\", 0, 0, 100, 100)\n",
    );
    assert!(text.contains("scrolls do not nest"), "{text}");

    let text = rendered(
        "create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.objects = \"Item\"\n\
         create.Square(\"Item\", 0, 0, 10, 10)\nItem.type = dynamic\n",
    );
    assert!(text.contains("is inside the scroll 'Shop'"), "{text}");

    let text = rendered("create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.type = static\n");
    assert!(text.contains("a scroll has no physics body"), "{text}");

    let text = rendered("create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.objects = 5\n");
    assert!(
        text.contains("objects needs names in quotes or objects"),
        "{text}"
    );
}

#[test]
fn wrong_choice_words_name_the_allowed_ones() {
    let text = rendered("create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.direction = \"up\"\n");
    assert!(
        text.contains("\"vertical\", \"horizontal\", \"both\""),
        "{text}"
    );
    assert!(
        text.contains("usage: scroll.direction = vertical / horizontal / both"),
        "{text}"
    );
    let text = rendered("create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.deadzone = -5\n");
    assert!(text.contains("deadzone"), "{text}");
}

#[test]
fn a_released_object_left_by_its_scroll_has_no_hold() {
    // `hold` of a class member (its own handler) stops too when the scroll takes the finger.
    let mut r = run(
        "class Item\n    func hold()\n        print(\"hold\")\n    end\n    func released()\n        \
         print(\"rel\", event.scrolled)\n    end\nend\n\
         create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.objects = \"I\"\nShop.momentum = false\n\
         create.class.Item(\"I\", 0, 0)\n",
        &[],
    );
    r.frames(1);
    r.game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    r.frames(2);
    r.game.touch_at(TouchPhase::Move, 0, 0.0, -30.0);
    r.frames(1);
    let at = r.out.contents().len();
    r.frames(5);
    assert_eq!(&r.out.contents()[at..], "");
    assert!(r.out.contents().contains("hold\n"));
    assert!(
        r.out.contents().ends_with("rel true\n"),
        "{}",
        r.out.contents()
    );
    r.game.touch_at(TouchPhase::Up, 0, 0.0, -30.0);
    r.frames(1);
}

// ---- scene code (`docs/m15.1.md` §11) -------------------------------------------------------

#[test]
fn the_scene_reader_understands_scroll_lines_and_keeps_the_spelling() {
    let script = "create.scroll(\"Shop\", 0, 10, 400, 600)\nShop.objects = \"Skin1\", \"Skin2\"\n\
        Shop.direction = horizontal\nShop.deadzone = 15\nShop.momentum = false\nShop.fixed = true\n\
        create.Square(\"Skin1\", 0, 0, 100, 100)\n";
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", script)
        .unwrap();
    let vfs: std::rc::Rc<dyn Vfs> = std::rc::Rc::new(vfs);
    let json = scene_json(vfs, "Main");
    assert!(json.contains("\"kind\":\"Scroll\""), "{json}");
    assert!(json.contains("\"objects\":[\"Skin1\",\"Skin2\"]"), "{json}");
    assert!(json.contains("\"direction\":\"horizontal\""), "{json}");
    assert!(json.contains("\"deadzone\":15"), "{json}");
    assert!(json.contains("\"momentum\":false"), "{json}");
    assert!(
        json.contains("\"width\":400") && json.contains("\"height\":600"),
        "{json}"
    );
}

#[test]
fn nodes_inside_a_scroll_block_are_members() {
    let scene = "mscn 1\n\nnode Main: Node\n    node Shop: Scroll\n        size = [200.0, 100.0]\n\
        node A: GameObject\n            y = -80.0\n            size = [50.0, 50.0]\n\
        shape = \"Square\"\n        end\n    end\nend\n";
    let mut r = run_in(
        scene,
        "",
        &["print(Shop.scroll.maxY, A.y, len(Shop.objects))"],
    );
    let s = r.snapshot();
    let clip = s.lines().position(|l| l.contains("clip (")).unwrap();
    let a = s.lines().position(|l| l.contains("\"A\"")).unwrap();
    assert!(a > clip, "{s}");
    assert_eq!(
        r.eval("Shop.scroll.maxY, A.y, len(Shop.objects)"),
        "55.0 -80.0 1"
    );
}
