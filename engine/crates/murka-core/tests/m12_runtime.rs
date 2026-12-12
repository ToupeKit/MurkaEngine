//! M12: frame animations (`docs/engine-api.md` §12), saves that survive the process (§14),
//! scene switching and preloading (§15), `game.restart`, smooth changes of every documented
//! property (§8) and the hints of the new API.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m12_runtime -- --nocapture` prints the
//! actual error texts.

use murka_core::{Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {file: res(\"other.mscn\"), \
    script: res(\"other.murka\")}}\n";

const OTHER_SCENE: &str = "mscn 1\nnode Other: Node\n    node Placed: GameObject\n        \
    texture = res(\"placed.png\")\n    end\nend\n";

/// A `w`×`h` RGBA picture of one color.
fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn vfs_with(main: &str, other: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap()
        .with_file("other.mscn", OTHER_SCENE)
        .unwrap()
        // Frames of different sizes, so a test can tell them apart by `size`.
        .with_file("f1.png", png(10, 10, [255, 0, 0, 255]))
        .unwrap()
        .with_file("f2.png", png(20, 10, [0, 255, 0, 255]))
        .unwrap()
        .with_file("f3.png", png(30, 10, [0, 0, 255, 255]))
        .unwrap()
        .with_file("still.png", png(40, 40, [9, 9, 9, 255]))
        .unwrap()
        .with_file("placed.png", png(7, 7, [1, 2, 3, 255]))
        .unwrap()
        .with_file("broken.png", "not a picture")
        .unwrap()
        .with_file(
            "tone.wav",
            std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../murka-audio/tests/fixtures/tone_mono.wav"
            ))
            .unwrap(),
        )
        .unwrap()
}

fn open_with(main: &str, other: &str, config: GameConfig) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(vfs_with(main, other)), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn start(main: &str) -> (Game, BufferSink) {
    let (mut game, out) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    (game, out)
}

fn exported() -> GameConfig {
    GameConfig {
        stop_on_error: false,
        ..GameConfig::default()
    }
}

fn run(game: &mut Game, frames: usize) {
    for _ in 0..frames {
        game.frame(DT).unwrap();
    }
}

fn texture_of(game: &mut Game, name: &str) -> Option<String> {
    let id = game.world().tree.find_by_name(name)?;
    let o = game.world().tree.get(id)?.kind.object()?;
    o.texture.as_ref().map(|p| p.as_str().to_owned())
}

fn printed(out: &BufferSink) -> String {
    out.contents()
}

fn rendered_with(main: &str, config: GameConfig) -> String {
    let (mut game, _) = open_with(main, "", config);
    let mut result = game.start();
    for _ in 0..3 {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    let text = match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => text,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("no error for {main:?}"),
    };
    if std::env::var_os("MURKA_BLESS").is_some() {
        println!("---- {main:?}\n{text}");
    }
    text
}

fn rendered(main: &str) -> String {
    rendered_with(main, GameConfig::default())
}

/// The hint lines under the first error (usage, example, note, ...).
fn hint_lines(text: &str) -> usize {
    text.lines()
        .filter(|l| {
            let l = l.trim_start();
            ["usage:", "example:", "note:", "   "]
                .iter()
                .any(|p| l.starts_with(p))
                || l.starts_with("- ")
        })
        .count()
}

const MAKE: &str = "create.Animation(\"Run\", \"f1.png\", \"f2.png\", \"f3.png\")\n\
    var cat = create.Square(\"Cat\", 0, 0, 50, 50)\n";

// ---------------------------------------------------------------------------------------
// Animations
// ---------------------------------------------------------------------------------------

#[test]
fn play_shows_the_first_frame_at_once_and_advances_at_the_speed() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10, true)\n\
         print(cat.animation.name, cat.animation.speed, cat.animation.loop)\n"
    ));
    assert_eq!(printed(&out), "Run 10.0 true\n");
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
    run(&mut game, 6); // 0.1 s
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f2.png"));
    run(&mut game, 6);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f3.png"));
    run(&mut game, 6); // loops
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
}

#[test]
fn defaults_play_once_stop_pause_resume() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.speed = 20\ncat.animation.loop = false\n\
         cat.animation.play(\"Run\")\n\
         func update(dt)\n    print(cat.animation.name)\nend\n"
    ));
    // 20 fps, once: three frames in 0.15 s, then it stays on the last one, name nil.
    run(&mut game, 12);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f3.png"));
    assert!(printed(&out).ends_with("nil\n"), "{}", printed(&out));

    let (mut game, out) = start(&format!(
        "{MAKE}var fresh = create.Square(\"Fresh\", 0, 0, 5, 5)\n\
         print(fresh.animation.name, fresh.animation.speed, fresh.animation.loop)\n\
         cat.animation.play(\"Run\", 10)\n\
         wait(0.15)\ncat.animation.pause\nprint(cat.animation.name)\nwait(1)\n\
         print(\"paused\")\ncat.animation.resume\nwait(0.1)\nprint(\"resumed\")\n\
         cat.animation.stop\nprint(cat.animation.name)\n"
    ));
    assert_eq!(printed(&out), "nil 12.0 true\n");
    run(&mut game, 10);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f2.png"));
    run(&mut game, 60);
    assert!(printed(&out).contains("Run\npaused"));
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f2.png"));
    run(&mut game, 8);
    // Resumed (f3), then stopped: the first frame again.
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
    assert!(
        printed(&out).ends_with("resumed\nnil\n"),
        "{}",
        printed(&out)
    );
    run(&mut game, 30);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
}

#[test]
fn setting_texture_stops_and_playing_again_keeps_the_frame() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\nwait(0.15)\n\
         cat.animation.play(\"Run\", 10)\nprint(\"again\")\nwait(0.05)\n\
         cat.texture = load.texture(\"still.png\")\nprint(cat.animation.name, cat.size)\n"
    ));
    run(&mut game, 9);
    assert!(printed(&out).contains("again"));
    // Playing the same animation did not go back to the first frame.
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f2.png"));
    run(&mut game, 5);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("still.png"));
    assert!(
        printed(&out).ends_with("nil [50.0, 50.0]\n"),
        "{}",
        printed(&out)
    );
    run(&mut game, 30);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("still.png"));
}

#[test]
fn an_object_without_a_size_takes_the_frame_size() {
    let (mut game, out) = start(
        "create.Animation(\"Run\", [\"f1.png\", \"f2.png\"])\n\
         class Thing\nend\nvar a = create.class.Thing(\"A\", 0, 0)\n\
         a.animation.play(\"Run\", 10)\nprint(a.size)\nwait(0.1)\nprint(a.size)\n",
    );
    run(&mut game, 7);
    assert_eq!(printed(&out), "[10.0, 10.0]\n[20.0, 10.0]\n");
}

#[test]
fn game_paused_and_time_scale_apply_to_animations() {
    let (mut game, _) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\ngame.paused = true\n"
    ));
    run(&mut game, 30);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
    let (mut game, _) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\ngame.timeScale = 0.5\n"
    ));
    run(&mut game, 7); // 0.058 s of game time
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f1.png"));
    run(&mut game, 6);
    assert_eq!(texture_of(&mut game, "Cat").as_deref(), Some("f2.png"));
}

#[test]
fn speed_changes_smoothly_and_zero_freezes() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\ncat.animation.speed.smooth = 0, 0.5\n\
         wait(0.6)\nprint(cat.animation.speed)\n"
    ));
    run(&mut game, 40);
    assert_eq!(printed(&out), "0.0\n");
    let frozen = texture_of(&mut game, "Cat");
    run(&mut game, 60);
    assert_eq!(texture_of(&mut game, "Cat"), frozen);
}

#[test]
fn animations_survive_scene_switches_and_restart_objects_do_not() {
    let main = "global runs = 0\nruns += 1\nprint(\"main\", runs)\n\
                if runs == 1 then\n    create.Animation(\"Run\", \"f1.png\", \"f2.png\")\nend\n\
                var c = create.Square(\"Cat\", 0, 0, 5, 5)\nc.animation.play(\"Run\", 10)\n\
                func update(dt)\n    if runs == 1 then scene.switch(\"Other\") end\n\
                if runs == 2 then game.restart end\nend\n";
    let other = "print(\"other\", Placed.animation.name)\nPlaced.animation.play(\"Run\")\n\
                 print(Placed.animation.name)\nscene.switch(\"Main\")\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 4);
    let text = printed(&out);
    // Main → Other (the animation is still known) → Main (runs 2) → restart (globals
    // start again; "Run" is still defined, so runs == 1 defines it again without error).
    assert!(
        text.starts_with("main 1\nother nil\nRun\nmain 2\nmain 1\n"),
        "{text}"
    );
}

#[test]
fn errors_stop_dev_runs_with_usage() {
    let unknown = rendered(&format!("{MAKE}cat.animation.play(\"Rum\")\n"));
    assert!(
        unknown.contains("there is no animation named 'Rum' (did you mean 'Run'?)"),
        "{unknown}"
    );
    assert!(unknown.contains("usage: obj.animation.play(name, fps = 12, loop = true)"));

    let none = rendered("create.Square(\"Cat\", 0, 0, 5, 5).animation.play(\"Run\")\n");
    assert!(none.contains("create.Animation(\"CatRun\""), "{none}");

    let fps_text = rendered(&format!("{MAKE}cat.animation.play(\"Run\", \"12\")\n"));
    assert!(fps_text.contains("argument 2"), "{fps_text}");
    assert!(fps_text.contains("12, not \"12\""), "{fps_text}");
    assert!(hint_lines(&fps_text) <= 6, "{fps_text}");

    let negative = rendered(&format!(
        "{MAKE}var f = -5\ncat.animation.play(\"Run\", f)\n"
    ));
    assert!(
        negative.contains("the fps of animation.play must be 0 or more, got -5"),
        "{negative}"
    );
    let negative = rendered(&format!("{MAKE}var f = -5\ncat.animation.speed = f\n"));
    assert!(negative.contains("must be 0 or more, got -5"), "{negative}");

    let set = rendered(&format!("{MAKE}cat.animation = \"Run\"\n"));
    assert!(set.contains("Cat.animation cannot be set"), "{set}");
    assert!(
        set.contains("Cat.animation.play(\"CatRun\", 12, true)"),
        "{set}"
    );

    let missing = rendered("create.Animation(\"Run\", \"f1.png\", \"nope.png\")\n");
    assert!(missing.contains("there is no file 'nope.png'"), "{missing}");
    assert!(missing.contains("usage: create.Animation(name, picture, ...)"));
    let broken = rendered("create.Animation(\"Run\", \"broken.png\")\n");
    assert!(
        broken.contains("cannot read the picture 'broken.png'"),
        "{broken}"
    );
    let empty = rendered("create.Animation(\"Run\")\n");
    assert!(empty.contains("create.Animation"), "{empty}");
    let number = rendered("create.Animation(\"Run\", 5)\n");
    assert!(number.contains("a picture path in quotes"), "{number}");
    let loop_text = rendered(&format!("{MAKE}cat.animation.play(\"Run\", 12, \"yes\")\n"));
    assert!(loop_text.contains("argument 3"), "{loop_text}");
    let set_name = rendered(&format!("{MAKE}cat.animation.name = \"Run\"\n"));
    assert!(
        set_name.contains("animation.name cannot be set"),
        "{set_name}"
    );
}

#[test]
fn exported_games_clamp_the_speed_and_go_on() {
    let (mut game, out) = open_with(
        &format!(
            "{MAKE}var f = -5\ncat.animation.play(\"Run\", f)\nprint(cat.animation.speed)\n\
             cat.animation.speed = 0 - 1\nprint(cat.animation.speed)\n"
        ),
        "",
        exported(),
    );
    game.start().unwrap();
    run(&mut game, 2);
    assert_eq!(printed(&out), "0.0\n0.0\n");
}

#[test]
fn beginner_mistakes_get_the_right_way() {
    for (src, want) in [
        (
            format!("{MAKE}cat.animation.start(\"Run\")\n"),
            "Player.animation.play(\"CatRun\")",
        ),
        (
            "create.ANIMATION(\"Run\", \"f1.png\")\n".to_owned(),
            "create.Animation",
        ),
        (
            format!("{MAKE}cat.play(\"Run\")\n"),
            "animations play through obj.animation",
        ),
        (format!("{MAKE}cat.animation.fps = 3\n"), "animation.speed"),
        ("var b = save.load(\"best\")\n".to_owned(), "load.data(key)"),
        ("var b = load.save(\"best\")\n".to_owned(), "load.data(key)"),
        ("scene.load(\"Other\")\n".to_owned(), "scene.preload"),
        ("scene.change(\"Other\")\n".to_owned(), "scene.switch"),
        ("game.reload\n".to_owned(), "game.restart"),
        (
            "load.animation(\"Run\", \"f1.png\")\n".to_owned(),
            "create.Animation",
        ),
    ] {
        let text = rendered(&src);
        assert!(text.contains(want), "{src:?} → {text}");
        assert!(hint_lines(&text) <= 6, "{src:?} → {text}");
    }
}

#[test]
fn check_reports_missing_literal_frames() {
    let report = check_project(Box::new(vfs_with(
        "create.Animation(\"Run\", \"f1.png\", \"nope.png\", \"gone.jpg\")\n\
         create.Animation(\"Ok\", \"f1.png\")\n",
        "",
    )));
    assert_eq!(report.errors, 2, "{}", report.text);
    assert!(report.text.contains("there is no file 'nope.png'"));
    assert!(report.text.contains("there is no file 'gone.jpg'"));
}

// ---------------------------------------------------------------------------------------
// Saves
// ---------------------------------------------------------------------------------------

#[test]
fn saves_are_read_back_by_a_new_game() {
    let dir = std::env::temp_dir().join(format!("murka-m12-saves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let config = || GameConfig {
        save_dir: Some(dir.clone()),
        ..GameConfig::default()
    };
    let src = "var n = load.data(\"runs\", 0) + 1\nsave.data(\"runs\", n)\n\
               global best = 7\nsave.all()\nprint(n, load.data(\"best\"))\n";
    for round in 1..=3 {
        let (mut game, out) = open_with(src, "", config());
        game.start().unwrap();
        // Written at the end of the frame, without an explicit flush.
        run(&mut game, 1);
        assert_eq!(printed(&out), format!("{round} 7\n"));
        drop(game);
    }
    let file = std::fs::read_to_string(dir.join("save.msav")).unwrap();
    assert!(file.contains("runs = 3"), "{file}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_game_set_save_dir_before_start_uses_it() {
    let dir = std::env::temp_dir().join(format!("murka-m12-setdir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (mut game, _) = open_with("save.data(\"k\", [1, \"a\"])\n", "", GameConfig::default());
    game.set_save_dir(Some(dir.clone()));
    game.start().unwrap();
    run(&mut game, 1);
    let file = std::fs::read_to_string(dir.join("save.msav")).unwrap();
    assert!(file.contains("k = [1, \"a\"]"), "{file}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------------------

#[test]
fn preload_decodes_the_pictures_of_the_scene() {
    let (mut game, _) = start("scene.preload(\"Other\")\n");
    let before = game.world().textures.len();
    assert_eq!(before, 1, "placed.png decoded by preload");
    run(&mut game, 1);
    // Unknown scenes are an error with the name.
    let text = rendered("scene.preload(\"Nope\")\n");
    assert!(text.contains("Nope"), "{text}");
}

#[test]
fn leaving_a_scene_ends_its_objects_waits_tweens_and_bodies() {
    let main = "global visits = 0\nvisits += 1\nprint(\"main\", visits)\n\
                var a = create.Square(\"A\", 0, 0, 5, 5)\na.type = dynamic\n\
                a.x.smooth = 500, 10\nload.audio(\"Tone\", \"tone.wav\")\n\
                audio.play(\"Tone\", true)\n\
                func update(dt)\n    if visits == 1 then scene.switch(\"Other\") end\nend\n\
                wait(0.5)\nprint(\"late\")\n";
    let other = "print(\"other\", find.object(\"A\"), Placed.x)\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 60);
    assert_eq!(printed(&out), "main 1\nother nil 0.0\n");
    // The new scene's physics world has no bodies of the old one; sounds go on.
    assert_eq!(game.world().physics.body_count(), 0);
    let tone = game.world().audio.find("Tone").unwrap();
    assert_eq!(game.world().audio.playing(tone), 1);
}

// ---------------------------------------------------------------------------------------
// Smooth changes of every documented property (§8)
// ---------------------------------------------------------------------------------------

#[test]
fn every_documented_property_changes_smoothly() {
    let (mut game, out) = start(
        "var o = create.Square(\"O\", 0, 0, 10, 10)\n\
         o.texture = load.texture(\"still.png\")\n\
         var t = create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"hi\")\n\
         load.audio(\"Tone\", \"tone.wav\")\n\
         class Hero\n    var hp = 100\n    var power: int = 10\nend\n\
         var h = create.class.Hero(\"H\", 0, 0)\n\
         o.x.smooth = 100, 1\nt.y.smooth = -50, 1\nh.xy.smooth = 10, 20, 1\n\
         o.scale.smooth = 3, 1\no.rotation.smooth = 90, 1\no.alpha.smooth = 0, 1\n\
         o.size.smooth = 30, 40, 1\no.color.smooth = 255, 0, 0, 1\nt.color.r.smooth = 200, 1\n\
         o.texture.scale.smooth = 2, 1\no.texture.rounding.smooth = 8, 1\n\
         o.rounding.smooth = 6, 1\no.gravity.smooth = 0, 1\nt.scale.smooth = 2, 1\n\
         camera.zoom.smooth = 2, 1\ncamera.offset.smooth = 0, -100, 1\n\
         camera.x.smooth = 40, 1\nTone.volume.smooth = 0, 1\naudio.volume.smooth = 50, 1\n\
         h.hp.smooth = 0, 1\nh.power.smooth = 0, 1\n\
         wait(1.1)\n\
         print(o.x, t.y, h.xy, o.scale, o.rotation, o.alpha)\n\
         print(o.size, o.color, t.color.r, o.texture.scale, o.texture.rounding)\n\
         print(o.rounding, o.gravity, t.scale, camera.zoom, camera.offset, camera.x)\n\
         print(Tone.volume, audio.volume, h.hp, h.power)\n",
    );
    run(&mut game, 70);
    assert_eq!(
        printed(&out),
        "100.0 -50.0 [10.0, 20.0] 3.0 90.0 0.0\n\
         [30.0, 40.0] RGB(255, 0, 0) 200.0 2.0 8.0\n\
         6.0 0.0 2.0 2.0 [0.0, -100.0] 40.0\n\
         0.0 50.0 0 0\n"
    );
}

#[test]
fn smooth_changes_stop_with_the_scene_and_on_a_direct_set() {
    let (mut game, out) = start(
        "var o = create.Square(\"O\", 0, 0, 10, 10)\no.x.smooth = 100, 1\nwait(0.5)\n\
         o.x = 7\nwait(1)\nprint(o.x)\n",
    );
    run(&mut game, 100);
    assert_eq!(printed(&out), "7.0\n");
}
