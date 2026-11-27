//! M6 in the headless engine: the camera module (follow, smooth, offset, limits, stop,
//! reset), `screen.*` with stretch modes, and decoded textures (sizes, errors).

use murka_core::{Game, GameConfig, GameError, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

/// A 100×100 `expand` design, so camera math is easy to follow.
const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Level: {file: res(\"level.mscn\"), script: res(\"level.murka\")}}\n\
    display = {width: 100, height: 100, stretch: \"expand\", orientation: \"portrait\"}\n";

const PNG_2X2: &[u8] = include_bytes!("../../../tests/projects/scenes/sprites/player.png");
const JPG_8X8: &[u8] = include_bytes!("../../../tests/projects/two-buttons/sprites/player.jpg");

fn project(main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("pic.png", PNG_2X2)
        .unwrap()
        .with_file("pic.jpg", JPG_8X8)
        .unwrap()
        .with_file("broken.png", "not a picture")
        .unwrap()
        .with_file("level.murka", "print(find.object(\"A\").size)\n")
        .unwrap()
}

fn open(vfs: MemoryVfs) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn start(main: &str) -> (Game, BufferSink) {
    let (mut game, out) = open(project(main));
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

/// The camera part of the snapshot's first line: `(x, y) zoom z`.
fn camera(game: &Game) -> String {
    let snapshot = game.snapshot();
    let first = snapshot.lines().next().unwrap_or_default();
    first
        .split_once("camera ")
        .map(|(_, rest)| rest.to_owned())
        .unwrap_or_default()
}

fn error_of(main: &str, n: usize) -> String {
    let (mut game, _) = open(project(main));
    let mut result = game.start();
    for _ in 0..n {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) => text,
        Err(e) => panic!("unexpected error {}", e.render()),
        Ok(()) => panic!("expected an error"),
    }
}

#[test]
fn follow_with_offset_moves_with_the_object() {
    let (mut game, _) = start(
        "create.Square(\"P\", 100, 0, 10, 10)\ncamera.follow(\"P\")\ncamera.offset = 0, 50\n\
         func update(dt)\n    P.x += 1\nend\n",
    );
    frames(&mut game, 1);
    // update runs before the camera follows: P is at 101 when the frame is drawn.
    assert_eq!(camera(&game), "(101, 50) zoom 1");
    frames(&mut game, 9);
    assert_eq!(camera(&game), "(110, 50) zoom 1");
}

#[test]
fn camera_xy_are_current_in_the_first_update_and_right_after_follow() {
    // The scene script follows P (and then sets the offset): the first `update` already
    // sees the camera on P, and so does code right after `camera.follow`.
    let (mut game, out) = start(
        "create.Square(\"P\", 100, 20, 10, 10)\ncamera.follow(\"P\")\nprint(camera.x, camera.y)\n\
         camera.offset = 0, 50\nfunc update(dt)\n    print(camera.x, camera.y)\nend\n",
    );
    frames(&mut game, 1);
    assert_eq!(out.contents(), "100.0 20.0\n100.0 70.0\n");
    // A smooth camera still glides from where it is.
    let (mut game, out) = start(
        "create.Square(\"P\", 100, 0, 10, 10)\ncamera.smooth = 1\ncamera.follow(\"P\")\n\
         func update(dt)\n    print(camera.x)\nend\n",
    );
    frames(&mut game, 1);
    assert_eq!(out.contents(), "0.0\n");
}

#[test]
fn follow_accepts_an_object_and_smooth_catches_up_in_about_its_seconds() {
    let (mut game, _) = start(
        "var p = create.Square(\"P\", 0, 0, 10, 10)\ncamera.follow(p)\ncamera.smooth = 1\np.x = 100\n",
    );
    frames(&mut game, 60);
    // After `smooth` seconds 95% of the way is done (1 - e^-3).
    assert_eq!(camera(&game), "(95.021, 0) zoom 1");
    frames(&mut game, 240);
    assert_eq!(camera(&game), "(100, 0) zoom 1");
}

#[test]
fn moving_the_camera_or_stop_ends_following() {
    let (mut game, out) = start(
        "create.Square(\"P\", 10, 0, 10, 10)\ncamera.follow(\"P\")\n\
         func update(dt)\n    P.x += 10\nend\n\
         wait(0.05)\ncamera.x = 5\nprint(camera.x)\nwait(0.05)\nprint(camera.x)\n\
         camera.follow(\"P\")\nwait(0.05)\ncamera.stop\nvar stopped = camera.x\nwait(0.05)\n\
         print(camera.x == stopped)\ncamera.zoom = 3\ncamera.reset\nprint(camera.x, camera.y, camera.zoom)\n",
    );
    frames(&mut game, 30);
    assert_eq!(out.contents(), "5.0\n5.0\ntrue\n0.0 0.0 1.0\n");
}

#[test]
fn a_destroyed_target_stops_following() {
    let (mut game, _) = start(
        "create.Square(\"P\", 40, 30, 10, 10)\ncamera.follow(\"P\")\nwait(0.05)\ndestroy.object(\"P\")\n",
    );
    frames(&mut game, 10);
    assert_eq!(camera(&game), "(40, 30) zoom 1");
}

#[test]
fn follow_errors() {
    let e = error_of("camera.follow(\"Nobody\")\n", 0);
    assert!(e.contains("no object named 'Nobody'"), "{e}");
    let e = error_of("camera.follow(5)\n", 0);
    assert!(
        e.contains("camera.follow needs an object or its name"),
        "{e}"
    );
    let e = error_of("func draw()\n    camera.follow(\"A\")\nend\n", 1);
    assert!(
        e.contains("inside func draw()") || e.contains("draw()"),
        "{e}"
    );
}

#[test]
fn limits_keep_the_view_inside() {
    let (mut game, out) = start(
        "create.Square(\"P\", 1000, -1000, 10, 10)\ncamera.follow(\"P\")\n\
         camera.limit.right = 500\ncamera.limit.bottom = -200\n\
         func update(dt)\n    print(camera.x, camera.y)\nend\n",
    );
    frames(&mut game, 1);
    // Half of the 100×100 view: the center stays 50 inside the lines.
    assert_eq!(camera(&game), "(450, -150) zoom 1");
    frames(&mut game, 1);
    // The camera itself stopped at the limit (it follows the clamped goal), already in the
    // first update.
    assert_eq!(out.contents(), "450.0 -150.0\n450.0 -150.0\n");

    // Limits also hold for a camera moved by hand, without following.
    let (mut game, _) = start("camera.x = -400\ncamera.zoom = 2\ncamera.limit.left = -300\n");
    frames(&mut game, 1);
    assert_eq!(camera(&game), "(-275, 0) zoom 2");
}

#[test]
fn screen_size_follows_the_surface_and_the_stretch_mode() {
    let (mut game, out) =
        start("func update(dt)\n    print(screen.width, screen.height, screen.dpi)\nend\n");
    frames(&mut game, 1);
    game.engine.world.set_surface_size(400, 200);
    frames(&mut game, 1);
    game.engine.world.set_dpi(320.0);
    game.engine.world.set_surface_size(100, 300);
    frames(&mut game, 1);
    assert_eq!(
        out.contents(),
        "100.0 100.0 160.0\n200.0 100.0 160.0\n100.0 300.0 320.0\n"
    );
}

#[test]
fn textures_give_objects_their_size() {
    let (mut game, out) = start(
        "var a = create.Square(\"A\", 0, 0, 1, 1)\na.size = nil\nprint(a.size)\n\
         a.texture = load.texture(\"pic.png\")\nprint(a.size)\n\
         a.texture = load.texture(\"pic.jpg\")\nprint(a.size)\n\
         a.size = 30, 20\nprint(a.size)\na.size = nil\na.scale = 2\na.texture.rounding = 3\n\
         print(a.size)\na.texture = nil\nprint(a.size)\n",
    );
    frames(&mut game, 1);
    assert_eq!(
        out.contents(),
        "[100.0, 100.0]\n[2.0, 2.0]\n[8.0, 8.0]\n[30.0, 20.0]\n[8.0, 8.0]\n[100.0, 100.0]\n"
    );
}

#[test]
fn textured_objects_draw_with_the_picture_size_and_scaled_rounding() {
    let (mut game, _) = start(
        "var a = create.Square(\"A\", 0, 0, 1, 1)\na.size = nil\na.texture = load.texture(\"pic.jpg\")\n\
         a.scale = 2\na.texture.rounding = 3\n",
    );
    frames(&mut game, 1);
    let snapshot = game.snapshot();
    assert!(
        snapshot.contains(
            "world \"A\" sprite \"pic.jpg\" at (0, 0) size (16, 16) rot 0 round 6 tscale 1 #ffffffff"
        ),
        "{snapshot}"
    );
}

#[test]
fn size_changes_smoothly_from_the_picture_size() {
    let (mut game, out) = start(
        "var a = create.Square(\"A\", 0, 0, 1, 1)\na.size = nil\na.texture = load.texture(\"pic.jpg\")\n\
         a.size.smooth = 18, 28, 1\nwait(2)\nprint(a.size)\n",
    );
    frames(&mut game, 150);
    assert_eq!(out.contents(), "[18.0, 28.0]\n");
}

#[test]
fn broken_pictures_are_errors_of_load_texture() {
    let e = error_of("load.texture(\"broken.png\")\n", 0);
    assert!(
        e.contains("main.murka:1") && e.contains("cannot read the picture 'broken.png'"),
        "{e}"
    );
}

#[test]
fn broken_pictures_in_scenes_stop_the_scene() {
    let vfs = project("scene.switch(\"Level\")\n")
        .with_file(
            "level.mscn",
            "mscn 1\nnode Level: Node\n    node A: GameObject\n        texture = res(\"broken.png\")\n    end\nend\n",
        )
        .unwrap();
    let (mut game, _) = open(vfs);
    game.start().unwrap();
    let e = match game.frame(DT) {
        Err(e) => e.render(),
        Ok(_) => panic!("expected an error"),
    };
    assert!(
        e.contains("cannot start scene 'Level'") && e.contains("'broken.png'"),
        "{e}"
    );
}

#[test]
fn pictures_of_placed_objects_are_decoded_when_the_scene_starts() {
    // The scene script (level.murka) reads the size right at the start.
    let vfs = project("scene.switch(\"Level\")\n")
        .with_file(
            "level.mscn",
            "mscn 1\nnode Level: Node\n    node A: GameObject\n        texture = res(\"pic.jpg\")\n    end\nend\n",
        )
        .unwrap();
    let (mut game, out) = open(vfs);
    game.start().unwrap();
    frames(&mut game, 2);
    assert_eq!(out.contents(), "[8.0, 8.0]\n");
    assert_eq!(game.world().textures.len(), 1);
}
