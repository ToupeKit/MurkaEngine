//! M15.1 part C (`docs/m15.1.md` §5, §5.1): `obj.shake`, `camera.shake` and `Camera` as
//! another spelling of the `camera` module (reserved object name), with their error hints.

use std::rc::Rc;

use murka_core::draw::{DrawCmd, Space};
use murka_core::scenecode::{Op, Project, Status};
use murka_core::vfs::{MemoryVfs, Vfs};
use murka_core::{DrawList, Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
}

fn open_scene(scene: &str, main: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", scene)
        .unwrap()
        .with_file("main.murka", main)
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
    match open_scene(EMPTY_SCENE, main) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

/// The text of the first error (compile or run time) of a game.
fn rendered_in(scene: &str, main: &str) -> String {
    let mut r = match open_scene(scene, main) {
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

fn rendered(main: &str) -> String {
    rendered_in(EMPTY_SCENE, main)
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

    fn tap(&mut self, x: f64, y: f64) {
        self.game.touch_at(murka_core::TouchPhase::Down, 0, x, y);
        self.frames(1);
        self.game.touch_at(murka_core::TouchPhase::Up, 0, x, y);
        self.frames(1);
    }
}

/// Centers of the `Rect` items, in drawing order, with their space.
fn rects(list: &DrawList) -> Vec<([f32; 2], Space)> {
    list.items
        .iter()
        .filter_map(|i| match &i.cmd {
            DrawCmd::Rect { center, .. } => Some((*center, i.space)),
            _ => None,
        })
        .collect()
}

fn center(list: &DrawList, index: usize) -> [f32; 2] {
    rects(list)[index].0
}

fn dist(a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    ((a[0] - b[0]).abs(), (a[1] - b[1]).abs())
}

// ---- object shake ----------------------------------------------------------------------------

const ONE_SQUARE: &str = "create.Square(\"A\", 100, 50, 40, 40)\n";

#[test]
fn object_shake_moves_only_the_drawn_image_within_the_magnitude() {
    let mut r = run(&format!(
        "{ONE_SQUARE}A.shake(10, 8, 0.5)\nfunc update(dt)\n    print(A.x, A.y)\nend\n"
    ));
    let mut moved = false;
    for frame in 0..30 {
        let list = r.frames(1);
        let c = center(&list, 0);
        let (dx, dy) = dist(c, [100.0, 50.0]);
        // The strength fades linearly from 10 to 0 over 0.5 s.
        let limit = 10.0 * (1.0 - (frame as f32 + 1.0) / 30.0) + 0.01;
        assert!(
            dx <= limit && dy <= limit,
            "frame {frame}: {c:?} limit {limit}"
        );
        moved |= dx > 0.1 || dy > 0.1;
    }
    assert!(moved, "the image never moved");
    // `x` and `y` never changed.
    let printed = r.out.take();
    assert!(printed.lines().all(|l| l == "100.0 50.0"), "{printed}");
}

#[test]
fn object_shake_ends_after_its_seconds() {
    let mut r = run(&format!("{ONE_SQUARE}A.shake(10, 8, 0.5)\n"));
    let list = r.frames(32);
    assert_eq!(center(&list, 0), [100.0, 50.0]);
    // And stays still afterwards.
    assert_eq!(center(&r.frames(20), 0), [100.0, 50.0]);
}

#[test]
fn shake_with_zero_magnitude_or_zero_seconds_stops_the_running_shake() {
    for stop in ["A.shake(0, 0, 0)", "A.shake(5, 5, 0)", "A.shake(0, 5, 3)"] {
        let mut r = run(&format!("{ONE_SQUARE}A.shake(10, 8, 5)\n"));
        r.frames(3);
        // Stop through a tap, so it happens between frames of a running game.
        let mut r2 = run(&format!(
            "{ONE_SQUARE}A.shake(10, 8, 5)\nfunc pressed(\"A\")\n    {stop}\nend\n"
        ));
        r2.frames(3);
        r2.tap(100.0, 50.0);
        assert_eq!(center(&r2.frames(1), 0), [100.0, 50.0], "{stop}");
        drop(r);
    }
}

#[test]
fn a_new_shake_replaces_the_running_one() {
    let mut r = run(&format!(
        "{ONE_SQUARE}A.shake(100, 8, 5)\nfunc pressed(\"A\")\n    A.shake(2, 8, 5)\nend\n"
    ));
    r.frames(3);
    r.tap(100.0, 50.0);
    for _ in 0..30 {
        let (dx, dy) = dist(center(&r.frames(1), 0), [100.0, 50.0]);
        assert!(dx <= 2.01 && dy <= 2.01, "{dx} {dy}");
    }
}

#[test]
fn paused_game_holds_the_shake_and_it_goes_on_afterwards() {
    let mut r = run(&format!(
        "{ONE_SQUARE}A.shake(10, 8, 2)\nfunc pressed(\"A\")\n    game.paused = not game.paused\nend\n"
    ));
    r.frames(10);
    // The tap lands on the unshaken box: hit tests do not see the shake.
    r.tap(100.0, 50.0);
    let held = center(&r.frames(1), 0);
    for _ in 0..30 {
        assert_eq!(center(&r.frames(1), 0), held);
    }
    r.tap(100.0, 50.0);
    let mut changed = false;
    for _ in 0..30 {
        changed |= center(&r.frames(1), 0) != held;
    }
    assert!(changed, "the shake did not go on after unpausing");
}

#[test]
fn time_scale_zero_holds_the_shake() {
    let mut r = run(&format!(
        "{ONE_SQUARE}A.shake(10, 8, 2)\ngame.timeScale = 0\n"
    ));
    let first = center(&r.frames(1), 0);
    for _ in 0..20 {
        assert_eq!(center(&r.frames(1), 0), first);
    }
}

#[test]
fn children_shake_with_their_parent() {
    let scene = "mscn 1\n\nnode Main: Node\n    node P: GameObject\n        x = 100.0\n        y = 0.0\n        \
                 size = [40.0, 40.0]\n        shape = \"Square\"\n        node C: GameObject\n            \
                 x = 30.0\n            y = 0.0\n            size = [10.0, 10.0]\n            \
                 shape = \"Square\"\n        end\n    end\nend\n";
    let mut r =
        open_scene(scene, "P.shake(20, 6, 1)\n").unwrap_or_else(|e| panic!("{}", e.render()));
    let mut moved = false;
    for _ in 0..20 {
        let list = r.frames(1);
        let parent = center(&list, 0);
        let child = center(&list, 1);
        // The child keeps its place relative to the parent.
        assert!(
            (child[0] - parent[0] - 30.0).abs() < 0.001,
            "{parent:?} {child:?}"
        );
        assert!((child[1] - parent[1]).abs() < 0.001);
        moved |= (parent[0] - 100.0).abs() > 0.1 || parent[1].abs() > 0.1;
    }
    assert!(moved);
}

#[test]
fn a_shaking_falling_object_stays_close_to_an_unshaken_twin() {
    // Render interpolation moves dynamic objects between steps; the shake is added on top of
    // that pose, never mixed into the body.
    let mut r = run(
        "create.Square(\"S\", -100, 300, 40, 40)\nS.type = dynamic\n\
         create.Square(\"T\", 100, 300, 40, 40)\nT.type = dynamic\n\
         S.shake(8, 10, 2)\nfunc update(dt)\n    print(S.y - T.y)\nend\n",
    );
    for _ in 0..90 {
        let list = r.frames(1);
        let s = center(&list, 0);
        let t = center(&list, 1);
        assert!((s[1] - t[1]).abs() <= 8.01, "{s:?} {t:?}");
    }
    // The bodies fell identically.
    let printed = r.out.take();
    assert!(printed.lines().all(|l| l.trim() == "0.0"), "{printed}");
}

#[test]
fn a_fixed_object_shakes_by_itself() {
    let mut r = run(&format!("{ONE_SQUARE}A.fixed = true\nA.shake(10, 8, 1)\n"));
    let mut moved = false;
    for _ in 0..30 {
        let list = r.frames(1);
        let (c, space) = rects(&list)[0];
        assert_eq!(space, Space::Screen);
        moved |= c != [100.0, 50.0];
    }
    assert!(moved);
}

#[test]
fn a_destroyed_object_has_no_shake_left_and_a_new_one_starts_clean() {
    let mut r = run(&format!(
        "{ONE_SQUARE}A.shake(10, 8, 5)\nfunc pressed(\"A\")\n    destroy.object(A)\n    \
         create.Square(\"A\", 100, 50, 40, 40)\nend\n"
    ));
    r.frames(3);
    r.tap(100.0, 50.0);
    assert_eq!(center(&r.frames(5), 0), [100.0, 50.0]);
}

// ---- camera shake ------------------------------------------------------------------------------

#[test]
fn camera_shake_moves_the_view_within_the_magnitude_and_ends() {
    let mut r = run(&format!(
        "{ONE_SQUARE}create.Square(\"Hud\", 0, 0, 10, 10)\nHud.fixed = true\ncamera.x = 20\n\
         camera.shake(50, 5, 1)\nfunc update(dt)\n    print(camera.x, camera.y)\nend\n"
    ));
    let mut moved = false;
    for frame in 0..60 {
        let list = r.frames(1);
        let limit = 50.0 * (1.0 - (frame as f32 + 1.0) / 60.0) + 0.01;
        let (dx, dy) = dist([list.camera.x, list.camera.y], [20.0, 0.0]);
        assert!(
            dx <= limit && dy <= limit,
            "frame {frame}: {:?}",
            list.camera
        );
        moved |= dx > 0.5 || dy > 0.5;
        // World items keep their place (the view moves); the fixed object stays still.
        let all = rects(&list);
        assert_eq!(all[0], ([100.0, 50.0], Space::World));
        assert_eq!(all[1], ([0.0, 0.0], Space::Screen));
    }
    assert!(moved);
    let printed = r.out.take();
    assert!(printed.lines().all(|l| l == "20.0 0.0"), "{printed}");
    let list = r.frames(3);
    assert_eq!((list.camera.x, list.camera.y), (20.0, 0.0));
}

#[test]
fn camera_shake_zero_stops_it_and_works_while_following() {
    // (Touches map through the shaken view, so the stop comes from `update`, not a tap.)
    let mut r = run(&format!(
        "{ONE_SQUARE}global n = 0\ncamera.follow(\"A\")\ncamera.shake(40, 5, 5)\n\
         func update(dt)\n    n = n + 1\n    if n == 10 then camera.shake(0, 0, 0) end\nend\n"
    ));
    let mut moved = false;
    for _ in 0..9 {
        let list = r.frames(1);
        moved |= (list.camera.x, list.camera.y) != (100.0, 50.0);
    }
    assert!(moved);
    // `update` of frame 10 stops it before that frame is drawn.
    for _ in 0..5 {
        let list = r.frames(1);
        assert_eq!((list.camera.x, list.camera.y), (100.0, 50.0));
    }
}

#[test]
fn camera_shake_follows_the_zoom_in_screen_pixels() {
    let mut r = run("camera.zoom = 2\ncamera.shake(40, 5, 5)\n");
    for _ in 0..30 {
        let list = r.frames(1);
        // 40 screen pixels are 20 world units at zoom 2.
        assert!(list.camera.x.abs() <= 20.01 && list.camera.y.abs() <= 20.01);
    }
}

// ---- Camera = camera ----------------------------------------------------------------------------

#[test]
fn camera_is_another_spelling_of_the_camera_module_for_every_member() {
    let mut r = run("create.Square(\"A\", 100, 50, 40, 40)\n\
         Camera.x = 10\nCamera.y = 20\nprint(Camera.x, camera.y)\n\
         Camera.zoom = 2\nprint(camera.zoom)\n\
         Camera.offset = 1, 2\nprint(camera.offset)\n\
         Camera.smooth = 0.5\nprint(camera.smooth)\n\
         Camera.limit.left = -100\nprint(camera.limit.left, Camera.limit.left)\n\
         Camera.follow(\"A\")\nprint(camera.x, camera.y)\n\
         Camera.stop\nCamera.reset\nprint(camera.zoom, Camera.x)\n\
         Camera.shake(0, 0, 0)\nCamera.shake(5, 5, 1)\n\
         Camera.zoom.smooth = 3, 0.1\n\
         print(A is GameObject, A is Camera)\n");
    let out = r.frames(1);
    let _ = out;
    let printed = r.out.take();
    assert!(printed.starts_with("10.0 20.0\n2.0\n"), "{printed}");
    assert!(printed.contains("-100.0 -100.0\n"), "{printed}");
    assert!(printed.contains("1.0 0.0\n"), "{printed}");
    assert!(printed.ends_with("true false\n"), "{printed}");
}

#[test]
fn camera_zoom_smooth_through_the_alias_changes_the_zoom() {
    let mut r = run("Camera.zoom.smooth = 3, 0.5\n");
    let list = r.frames(40);
    assert!(
        (list.camera.zoom - 3.0).abs() < 1e-4,
        "{}",
        list.camera.zoom
    );
}

#[test]
fn camera_shake_through_the_alias_shakes_the_view() {
    let mut r = run("Camera.shake(30, 5, 1)\n");
    let mut moved = false;
    for _ in 0..20 {
        let list = r.frames(1);
        moved |= list.camera.x != 0.0 || list.camera.y != 0.0;
    }
    assert!(moved);
}

#[test]
fn a_file_that_declares_camera_itself_keeps_its_own_meaning() {
    let mut r = run("class Camera\n    var n = 3\nend\nprint(Camera().n)\n");
    r.frames(1);
    assert_eq!(r.out.take(), "3\n");
}

#[test]
fn an_unknown_camera_member_is_a_compile_error_that_names_camera() {
    let t = rendered("Camera.zom = 2\n");
    assert!(t.contains("zom"), "{t}");
}

// ---- the reserved name --------------------------------------------------------------------------

#[test]
fn a_literal_object_name_camera_is_a_compile_error() {
    for code in [
        "create.Square(\"Camera\", 0, 0, 5, 5)\n",
        "create.square(\"Camera\", 0, 0, 5, 5)\n",
        "create.Circle(\"Camera\", 0, 0, 5)\n",
        "create.Text(\"Camera\", 0, 0, 1, RGB(1, 2, 3), \"x\")\n",
        "create.Picture(\"Camera\", 0, 0, \"a.png\")\n",
        "class K\nend\ncreate.class.K(\"Camera\", 0, 0)\n",
        "class K\nend\ncreate.K(\"Camera\", 0, 0)\n",
    ] {
        let t = rendered(code);
        assert!(
            t.contains("the name 'Camera' is the camera (camera.x, Camera.zoom, ...)")
                && t.contains("CameraTarget"),
            "{code}\n{t}"
        );
    }
}

#[test]
fn an_object_name_made_at_run_time_cannot_be_camera() {
    let t = rendered("var n = \"Cam\" + \"era\"\ncreate.Square(n, 0, 0, 5, 5)\n");
    assert!(t.contains("the name 'Camera' is the camera"), "{t}");
    assert!(t.contains("example: create.Square(\"CameraTarget\""), "{t}");
    let t = rendered("var n = \"Cam\" + \"era\"\nclass K\nend\ncreate.class.K(n, 0, 0)\n");
    assert!(t.contains("the name 'Camera' is the camera"), "{t}");
    let t = rendered("create.Square(\"A\", 0, 0, 5, 5)\nvar n = \"Cam\" + \"era\"\nA.name = n\n");
    assert!(t.contains("the name 'Camera' is the camera"), "{t}");
}

#[test]
fn a_scene_node_named_camera_must_be_the_camera() {
    let bad = "mscn 1\n\nnode Main: Node\n    node Camera: GameObject\n    end\nend\n";
    let t = rendered_in(bad, "print(1)\n");
    assert!(t.contains("the name 'Camera' is the camera"), "{t}");
    // Of kind Camera it is the scene's camera: Camera.zoom controls it.
    let good =
        "mscn 1\n\nnode Main: Node\n    node Camera: Camera\n        zoom = 2.0\n    end\nend\n";
    let mut r = open_scene(
        good,
        "print(Camera.zoom)\nCamera.zoom = 3\nprint(camera.zoom)\n",
    )
    .unwrap_or_else(|e| panic!("{}", e.render()));
    r.frames(1);
    assert_eq!(r.out.take(), "2.0\n3.0\n");
}

// ---- errors and hints ---------------------------------------------------------------------------

#[test]
fn shake_needs_three_arguments_and_says_how() {
    let t = rendered(&format!("{ONE_SQUARE}A.shake(10, 8)\n"));
    assert!(t.contains("shake"), "{t}");
    assert!(t.contains("3 arguments"), "{t}");
    assert!(
        t.contains("usage: obj.shake(magnitude, frequency, seconds)"),
        "{t}"
    );
    assert!(t.contains("example: Player.shake(10, 8, 0.5)"), "{t}");
    assert!(
        t.contains("magnitude in pixels, frequency = shakes per second, seconds = how long"),
        "{t}"
    );
    let t = rendered("camera.shake(10)\n");
    assert!(
        t.contains("usage: camera.shake(magnitude, frequency, seconds)"),
        "{t}"
    );
}

#[test]
fn shake_values_are_checked_with_hints() {
    for (call, what) in [
        ("A.shake(-1, 5, 1)", "magnitude must be 0 or more"),
        ("A.shake(20000, 5, 1)", "magnitude must be at most"),
        ("A.shake(10, 100, 1)", "frequency must be from 0.1 to 60"),
        ("A.shake(10, 0, 1)", "frequency must be from 0.1 to 60"),
        ("A.shake(10, 5, -2)", "seconds must be 0 or more"),
    ] {
        let t = rendered(&format!("{ONE_SQUARE}{call}\n"));
        assert!(t.contains(what), "{call}\n{t}");
        assert!(t.contains("usage: obj.shake("), "{call}\n{t}");
    }
    let t = rendered(&format!("{ONE_SQUARE}A.shake(\"big\", 5, 1)\n"));
    assert!(t.contains("must be a number"), "{t}");
}

#[test]
fn shake_cannot_run_inside_draw() {
    let t = rendered(&format!(
        "{ONE_SQUARE}func draw()\n    A.shake(5, 5, 1)\nend\n"
    ));
    assert!(t.contains("draw() must not change the game"), "{t}");
}

// ---- the scene editor's code reader --------------------------------------------------------------

fn project(main: &str) -> Project {
    let vfs: Rc<dyn Vfs> = Rc::new(
        MemoryVfs::new()
            .with_file(
                "project.mproj",
                "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\nmainScene = \"Main\"\n\
                 scenes = {Main: {script: res(\"main.murka\")}}\n",
            )
            .unwrap()
            .with_file("main.murka", main)
            .unwrap(),
    );
    Project::open(vfs).unwrap()
}

#[test]
fn the_scene_editor_reads_and_edits_camera_lines_in_either_spelling() {
    let src = "Camera.x = 5\nCamera.zoom = 2\ncreate.Square(\"A\", 0, 0, 1, 1)\n";
    let p = project(src);
    let code = p.read("Main").unwrap();
    assert_eq!(code.status, Status::Ok);
    assert!(code.camera.present && !code.camera.locked);
    assert_eq!((code.camera.x, code.camera.zoom), (5.0, 2.0));
    // Values are replaced in place; a new line keeps the user's spelling.
    let op = Op::parse("{op: \"camera\", props: {x: 7, y: 9}}").unwrap();
    let new = &p.edit("Main", &op).unwrap().files["main.murka"];
    assert_eq!(
        new,
        "Camera.x = 7\nCamera.zoom = 2\nCamera.y = 9\ncreate.Square(\"A\", 0, 0, 1, 1)\n"
    );
    // The lowercase spelling stays lowercase.
    let p = project("camera.x = 5\ncreate.Square(\"A\", 0, 0, 1, 1)\n");
    let new = &p.edit("Main", &op).unwrap().files["main.murka"];
    assert!(new.starts_with("camera.x = 7\ncamera.y = 9\n"), "{new}");
}

#[test]
fn the_scene_editor_refuses_camera_as_an_object_name() {
    let p = project("create.Square(\"A\", 0, 0, 1, 1)\n");
    let op = Op::parse("{op: \"add\", kind: \"Square\", name: \"Camera\", props: {x: 1}}").unwrap();
    let e = p.edit("Main", &op);
    assert!(e.is_err(), "{e:?}");
}
