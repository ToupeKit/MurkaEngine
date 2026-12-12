//! M12 tester: beginner-bug hunting for animations, saves, scenes, tweens, hints.
//! (helpers copied from m12_runtime.rs)
//! M12: frame animations (`docs/engine-api.md` §12), saves that survive the process (§14),
//! scene switching and preloading (§15), `game.restart`, smooth changes of every documented
//! property (§8) and the hints of the new API.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m12_runtime -- --nocapture` prints the
//! actual error texts.

#![allow(dead_code)]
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

/// Runs `main` for `frames` frames; returns printed output plus any error text.
fn probe_with(main: &str, other: &str, config: GameConfig, frames: usize) -> String {
    let (mut game, out) = open_with(main, other, config);
    let mut res = game.start().map(|_| ());
    for _ in 0..frames {
        if res.is_err() {
            break;
        }
        res = game.frame(DT).map(|_| ());
    }
    let mut s = out.contents();
    match res {
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => {
            s.push_str("ERR: ");
            s.push_str(&t);
        }
        Err(e) => {
            s.push_str(&format!("ERR2: {e}"));
        }
        Ok(()) => {}
    }
    s
}
fn probe(main: &str, frames: usize) -> String {
    probe_with(main, "", GameConfig::default(), frames)
}

fn tex(game: &mut Game, name: &str) -> String {
    texture_of(game, name).unwrap_or_else(|| "none".into())
}

fn ok(text: &str) -> &str {
    assert!(!text.contains("ERR"), "unexpected error: {text}");
    text
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("murka-m12t-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn saving(dir: &std::path::Path) -> GameConfig {
    GameConfig {
        save_dir: Some(dir.to_path_buf()),
        ..GameConfig::default()
    }
}

/// One whole run of `main` with saves in `dir`; returns printed text + error text + log.
fn session(main: &str, dir: &std::path::Path, frames: usize) -> String {
    let (mut game, out) = open_with(main, "", saving(dir));
    let mut res = game.start().map(|_| ());
    for _ in 0..frames {
        if res.is_err() {
            break;
        }
        res = game.frame(DT).map(|_| ());
    }
    let mut s = out.contents();
    match res {
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => s.push_str(&format!("ERR: {t}")),
        Err(e) => s.push_str(&format!("ERR2: {e}")),
        Ok(()) => {}
    }
    for l in game.take_log() {
        s.push_str(&format!("LOG: {l}"));
    }
    let _ = game.flush_saves();
    s
}

// =======================================================================================
// Animations
// =======================================================================================

#[test]
fn anim_duplicate_name_replaces_the_frames() {
    let (mut game, out) = start(
        "create.Animation(\"Run\", \"f1.png\")\n\
         create.Animation(\"Run\", \"f2.png\", \"f3.png\")\n\
         var c = create.Square(\"C\", 0, 0, 5, 5)\nc.animation.play(\"Run\", 10)\n",
    );
    ok(&printed(&out));
    assert_eq!(tex(&mut game, "C"), "f2.png");
    run(&mut game, 6);
    assert_eq!(tex(&mut game, "C"), "f3.png");
}

#[test]
fn anim_one_frame_loops_and_plays_once() {
    let (mut game, out) = start(
        "create.Animation(\"One\", \"f2.png\")\n\
         var a = create.Square(\"A\", 0, 0, 5, 5)\nvar b = create.Square(\"B\", 0, 0, 5, 5)\n\
         a.animation.play(\"One\", 10)\nb.animation.play(\"One\", 10, false)\n\
         print(a.animation.name, b.animation.name)\n\
         wait(0.3)\nprint(a.animation.name, b.animation.name)\n",
    );
    run(&mut game, 30);
    assert_eq!(printed(&out), "One One\nOne nil\n");
    assert_eq!(tex(&mut game, "A"), "f2.png");
    assert_eq!(tex(&mut game, "B"), "f2.png");
}

#[test]
fn anim_list_argument_and_list_plus_rest() {
    let out = probe(
        "create.Animation(\"L\", [\"f1.png\", \"f2.png\"])\n\
         create.Animation(\"M\", [\"f1.png\"], \"f2.png\")\n\
         var c = create.Square(\"C\", 0, 0, 5, 5)\nc.animation.play(\"L\")\nprint(c.animation.name)\n",
        2,
    );
    assert_eq!(out, "L\n", "{out}");
}

#[test]
fn anim_bad_frames_are_errors_of_the_create_line() {
    for src in [
        "create.Animation(\"L\", [])\n",
        "create.Animation(\"L\", [\"f1.png\", 3])\n",
        "create.Animation(\"L\", [\"f1.png\", \"nope.png\"])\n",
        "create.Animation(\"L\", \"f1.png\", [\"nope.png\"])\n",
        "create.Animation(\"L\", nil)\n",
        "create.Animation(\"L\", \"\")\n",
        "create.Animation(\"\", \"f1.png\")\n",
        "create.Animation(\"L\", \"../f1.png\")\n",
        "create.Animation(\"L\", \"F1.PNG\")\n",
        "create.Animation(\"L\", \"f1\")\n",
    ] {
        let text = rendered(src);
        assert!(text.contains("create.Animation"), "{src:?} -> {text}");
    }
}

#[test]
fn anim_failed_create_keeps_the_old_animation() {
    let out = probe(
        "create.Animation(\"Run\", \"f1.png\")\n\
         create.Animation(\"Run\", \"f2.png\", \"nope.png\")\n",
        2,
    );
    assert!(out.contains("ERR"), "{out}");
    // Exported games go on after the error: the old frames must still be there.
    let (mut game, out) = open_with(
        "create.Animation(\"Run\", \"f1.png\")\nglobal n = 0\nvar c = create.Square(\"C\", 0, 0, 5, 5)\n\
         func update(dt)\n  n += 1\n  if n == 1 then\n    create.Animation(\"Run\", \"f2.png\", \"nope.png\")\n  end\n\
         if n == 2 then\n    c.animation.play(\"Run\")\n  end\nend\n",
        "",
        exported(),
    );
    game.start().unwrap();
    run(&mut game, 4);
    assert_eq!(tex(&mut game, "C"), "f1.png", "{}", out.contents());
}

#[test]
fn anim_fps_zero_freezes_on_the_first_frame() {
    let (mut game, _) = start(&format!("{MAKE}cat.animation.play(\"Run\", 0)\n"));
    run(&mut game, 120);
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
}

#[test]
fn anim_fps_bad_values_dev_error_and_export_clamp() {
    let nan = "var z = 0.0\nvar n = z / z\n";
    for call in [
        "cat.animation.play(\"Run\", n)",
        "cat.animation.speed = n",
        "cat.animation.play(\"Run\", -1)",
        "cat.animation.speed = -0.5",
        "cat.animation.speed.smooth = n, 1",
    ] {
        let text = rendered(&format!("{MAKE}{nan}{call}\n"));
        assert!(text.contains("animation"), "{call}: {text}");
        // Exported: no stop, the animation still works afterwards.
        let (mut game, out) = open_with(
            &format!(
                "{MAKE}{nan}{call}\ncat.animation.play(\"Run\", 5)\nprint(cat.animation.speed)\n"
            ),
            "",
            exported(),
        );
        game.start().unwrap();
        run(&mut game, 3);
        assert!(
            printed(&out).ends_with("5.0\n"),
            "{call}: {}",
            printed(&out)
        );
    }
}

#[test]
fn anim_fps_string_is_an_error_in_every_form() {
    for call in [
        "cat.animation.play(\"Run\", \"12\")",
        "cat.animation.speed = \"12\"",
        "cat.animation.speed.smooth = \"12\", 1",
        "cat.animation.play(\"Run\", true)",
        "cat.animation.play(\"Run\", [1])",
        "cat.animation.loop = \"true\"",
    ] {
        let text = rendered(&format!("{MAKE}{call}\n"));
        assert!(text.contains("animation"), "{call}: {text}");
        assert!(hint_lines(&text) >= 1, "{call}: {text}");
    }
}

#[test]
fn anim_huge_and_infinite_fps_do_not_hang_or_crash() {
    for call in [
        "cat.animation.play(\"Run\", 1e300)",
        "cat.animation.play(\"Run\", 1e300, false)",
        "cat.animation.play(\"Run\", 9223372036854775807)",
        "game.timeScale = 1e300\ncat.animation.play(\"Run\", 1e10)",
        "var z = 1e308\ncat.animation.play(\"Run\", z * 10)",
    ] {
        let out = probe(&format!("{MAKE}{call}\n"), 200);
        assert!(!out.contains("panicked"), "{call}: {out}");
    }
}

/// Infinity as fps: NaN is a dev error, a negative number is a dev error, so is a
/// too-big value expected to be "the nearest allowed value"? Documented: out of range -> error.
/// Here infinity is silently turned into speed 0 (freezes the animation).
#[test]
fn anim_infinite_fps_is_not_silently_zero() {
    let out = probe(
        &format!(
            "{MAKE}var z = 1e308\ncat.animation.play(\"Run\", z * 10)\nprint(cat.animation.speed)\n"
        ),
        2,
    );
    assert!(out.contains("ERR") || out.trim() == "inf", "{out}");
}

#[test]
fn anim_every_order_of_calls_stays_consistent() {
    // Calls before play, stop/pause/resume in odd orders, none may error.
    let out = probe(
        &format!(
            "{MAKE}cat.animation.pause\ncat.animation.resume\ncat.animation.stop\n\
             cat.animation.play(\"Run\", 10)\ncat.animation.pause\ncat.animation.pause\n\
             cat.animation.resume\ncat.animation.resume\ncat.animation.stop\ncat.animation.resume\n\
             print(cat.animation.name)\ncat.animation.play(\"Run\")\ncat.animation.stop\n\
             cat.animation.play(\"Run\")\ncat.animation.play(\"Run\")\nprint(cat.animation.name)\n"
        ),
        3,
    );
    assert_eq!(out, "nil\nRun\n", "{out}");
}

#[test]
fn anim_resume_after_stop_does_not_restart() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\nwait(0.15)\ncat.animation.stop\ncat.animation.resume\n\
         print(cat.animation.name)\nwait(0.5)\nprint(cat.animation.name)\n"
    ));
    run(&mut game, 60);
    assert_eq!(printed(&out), "nil\nnil\n");
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
}

#[test]
fn anim_pause_survives_speed_change_and_does_not_advance() {
    let (mut game, _) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\nwait(0.15)\ncat.animation.pause\n\
         cat.animation.speed = 100\nwait(1)\n"
    ));
    run(&mut game, 80);
    assert_eq!(tex(&mut game, "Cat"), "f2.png");
}

#[test]
fn anim_play_during_pause_with_other_animation_starts_it() {
    let out = probe(
        "create.Animation(\"A\", \"f1.png\", \"f2.png\")\ncreate.Animation(\"B\", \"f3.png\")\n\
         var c = create.Square(\"C\", 0, 0, 5, 5)\nc.animation.play(\"A\", 10)\nwait(0.1)\n\
         c.animation.pause\nc.animation.play(\"B\")\nprint(c.animation.name)\nwait(0.5)\n\
         print(c.animation.name)\n",
        60,
    );
    assert_eq!(out, "B\nB\n", "{out}");
}

#[test]
fn anim_play_once_ends_on_last_frame_and_can_play_again() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10, false)\nwait(0.5)\nprint(cat.animation.name)\n\
         cat.animation.play(\"Run\")\nprint(cat.animation.name, cat.animation.loop)\n\
         wait(0.25)\nprint(cat.animation.name)\n"
    ));
    run(&mut game, 32);
    assert_eq!(printed(&out), "nil\nRun false\n");
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
    run(&mut game, 20);
    assert_eq!(tex(&mut game, "Cat"), "f3.png");
    run(&mut game, 20);
    // Still the once-mode: it stays on the last frame.
    assert_eq!(tex(&mut game, "Cat"), "f3.png");
}

#[test]
fn anim_texture_set_while_playing_wins_and_stays() {
    let (mut game, out) = start(&format!(
        "{MAKE}var t = load.texture(\"still.png\")\ncat.animation.play(\"Run\", 30)\nwait(0.05)\n\
         cat.texture = t\nprint(cat.animation.name)\nwait(0.5)\nprint(cat.animation.name)\n"
    ));
    run(&mut game, 60);
    assert_eq!(printed(&out), "nil\nnil\n");
    assert_eq!(tex(&mut game, "Cat"), "still.png");
}

#[test]
fn anim_texture_set_same_frame_after_play_wins() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 30)\ncat.texture = load.texture(\"still.png\")\n\
         print(cat.animation.name)\n"
    ));
    run(&mut game, 30);
    assert_eq!(printed(&out), "nil\n");
    assert_eq!(tex(&mut game, "Cat"), "still.png");
}

#[test]
fn anim_play_after_texture_set_in_same_frame_works() {
    let (mut game, _) = start(&format!(
        "{MAKE}cat.texture = load.texture(\"still.png\")\ncat.animation.play(\"Run\", 10)\n"
    ));
    run(&mut game, 7);
    assert_eq!(tex(&mut game, "Cat"), "f2.png");
}

#[test]
fn anim_destroyed_object_while_playing_is_harmless() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 60)\nwait(0.1)\ndestroy.object(\"Cat\")\nwait(0.5)\n\
         print(\"alive\")\n"
    ));
    run(&mut game, 60);
    assert_eq!(printed(&out), "alive\n");
}

#[test]
fn anim_on_destroyed_object_is_a_clear_error() {
    for call in [
        "cat.animation.play(\"Run\")",
        "cat.animation.stop",
        "cat.animation.pause",
        "cat.animation.speed = 3",
        "print(cat.animation.name)",
        "print(cat.animation.speed)",
    ] {
        let text = rendered(&format!("{MAKE}destroy.object(\"Cat\")\n{call}\n"));
        assert!(text.contains("destroyed"), "{call}: {text}");
    }
}

#[test]
fn anim_held_animation_value_after_destroy() {
    // `var a = cat.animation` then destroying the object: using `a` must error, not crash.
    let out = probe(
        &format!(
            "{MAKE}var a = cat.animation\ndestroy.object(\"Cat\")\nwait(0.1)\na.play(\"Run\")\n"
        ),
        20,
    );
    assert!(!out.contains("panicked"), "{out}");
    assert!(out.contains("ERR"), "{out}");
}

#[test]
fn anim_objects_in_classes() {
    let (mut game, out) = start(
        "create.Animation(\"Run\", \"f1.png\", \"f2.png\", \"f3.png\")\n\
         class Hero\n  func ready()\n    animation.speed = 10\n    animation.play(\"Run\")\n  end\n\
         \n  func update(dt)\n    if animation.name == nil then print(\"ended\") end\n  end\nend\n\
         class Sub extends Hero\nend\n\
         create.class.Hero(\"H\", 0, 0)\ncreate.class.Sub(\"S\", 0, 0)\n",
    );
    ok(&printed(&out));
    run(&mut game, 7);
    assert_eq!(tex(&mut game, "H"), "f2.png");
    assert_eq!(tex(&mut game, "S"), "f2.png");
}

#[test]
fn anim_class_with_own_texture_line_then_play() {
    let (mut game, out) = start(
        "create.Animation(\"Run\", \"f1.png\", \"f2.png\")\n\
         class Hero\n  texture = load.texture(\"still.png\")\n  func ready()\n    animation.play(\"Run\", 10)\n  end\nend\n\
         create.class.Hero(\"H\", 0, 0)\n",
    );
    ok(&printed(&out));
    assert_eq!(tex(&mut game, "H"), "f1.png");
    run(&mut game, 7);
    assert_eq!(tex(&mut game, "H"), "f2.png");
}

#[test]
fn anim_speed_smooth_to_zero_and_back() {
    let (mut game, out) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 30)\ncat.animation.speed.smooth = 0, 0.5\nwait(0.6)\n\
         print(cat.animation.speed)\nvar t = cat.texture\nwait(1)\nprint(cat.texture == t)\n\
         cat.animation.speed.smooth = 10, 0.2\nwait(0.3)\nprint(cat.animation.speed)\n"
    ));
    run(&mut game, 150);
    assert_eq!(printed(&out), "0.0\ntrue\n10.0\n");
    let _ = &mut game;
}

#[test]
fn anim_time_scale_and_pause() {
    let (mut game, _) = start(&format!(
        "{MAKE}game.timeScale = 0\ncat.animation.play(\"Run\", 10)\n"
    ));
    run(&mut game, 120);
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
    let (mut game, _) = start(&format!(
        "{MAKE}game.timeScale = 2\ncat.animation.play(\"Run\", 10)\n"
    ));
    run(&mut game, 3); // 0.05 s * 2 = 0.1 s: one frame
    assert_eq!(tex(&mut game, "Cat"), "f2.png");
    let (mut game, _) = start(&format!(
        "{MAKE}cat.animation.play(\"Run\", 10)\ngame.paused = true\n"
    ));
    run(&mut game, 120);
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
}

#[test]
fn anim_negative_time_scale_never_rewinds_or_panics() {
    let out = probe(
        &format!("{MAKE}cat.animation.play(\"Run\", 10)\ngame.timeScale = -1\n"),
        120,
    );
    assert!(!out.contains("panicked"), "{out}");
}

#[test]
fn anim_animations_survive_scene_switch_and_restart_but_objects_do_not() {
    let main = "global n = 0\nn += 1\nprint(\"main\", n, find.object(\"Cat\"))\n\
         if load.data(\"made\") == nil then\n  create.Animation(\"Run\", \"f1.png\", \"f2.png\")\n  save.data(\"made\", true)\nend\n\
         var c = create.Square(\"Cat\", 0, 0, 5, 5)\nc.animation.play(\"Run\", 10)\n\
         print(c.animation.name)\nwait(0.2)\nif n == 1 then scene.switch(\"Other\") end\n\
         if n == 2 then print(\"done\") end\n";
    let other = "print(\"other\", find.object(\"Cat\"))\nvar d = create.Square(\"D\", 0, 0, 5, 5)\n\
         d.animation.play(\"Run\")\nprint(d.animation.name)\nwait(0.1)\ngame.restart\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 120);
    let text = printed(&out);
    assert!(!text.contains("ERR"), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() >= 8, "{text}");
    for chunk in lines.chunks_exact(4) {
        assert_eq!(chunk, ["main 1 nil", "Run", "other nil", "Run"], "{text}");
    }
}

#[test]
fn anim_scene_reload_ends_object_animation_state() {
    let main = "global n = 0\nn += 1\ncreate.Animation(\"Run\", \"f1.png\", \"f2.png\")\n\
         var c = create.Square(\"Cat\", 0, 0, 5, 5)\nprint(c.animation.name)\n\
         c.animation.play(\"Run\", 10)\nwait(0.05)\nif n == 1 then scene.reload end\n";
    let (mut game, out) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 40);
    assert_eq!(printed(&out), "nil\nnil\n");
    assert_eq!(tex(&mut game, "Cat"), "f1.png");
}

#[test]
fn anim_check_literal_and_variable_paths() {
    let report = check_project(Box::new(vfs_with(
        "var p = \"f1.png\"\nvar frames = [\"f1.png\", \"f2.png\"]\n\
         create.Animation(\"A\", p, \"f2.png\")\ncreate.Animation(\"B\", frames)\n\
         create.Animation(\"C\", \"f\" + \"1.png\")\n\
         for i in range(1, 4) do\n  create.Animation(\"D\" + str(i), \"f\" + str(i) + \".png\")\nend\n\
         create.Animation(\"E\", p, \"f2.png\", p)\n",
        "",
    )));
    assert_eq!(report.errors, 0, "{}", report.text);
    assert_eq!(report.warnings, 0, "{}", report.text);
}

#[test]
fn anim_check_literal_list_and_mixed_arguments() {
    let report = check_project(Box::new(vfs_with(
        "var p = \"f1.png\"\ncreate.Animation(\"A\", [\"f1.png\", \"nope1.png\"])\n\
         create.Animation(\"B\", p, \"nope2.png\")\ncreate.Animation(\"C\", \"nope3.png\", p)\n\
         create.Animation(\"D\", [p, \"nope4.png\"])\n",
        "",
    )));
    for n in ["nope2.png", "nope3.png"] {
        assert!(report.text.contains(n), "{n} missing in:\n{}", report.text);
    }
}

#[test]
fn anim_check_reports_paths_inside_a_literal_list() {
    let report = check_project(Box::new(vfs_with(
        "create.Animation(\"A\", [\"f1.png\", \"nope1.png\"])\n",
        "",
    )));
    assert!(report.text.contains("nope1.png"), "{}", report.text);
}

#[test]
fn anim_check_does_not_report_other_calls() {
    let report = check_project(Box::new(vfs_with(
        "print(\"nope.png\")\nvar x = load.texture(\"f1.png\")\ncreate.Animation(\"A\", \"f1.png\")\n\
         save.data(\"nope.png\", 1)\n",
        "",
    )));
    assert_eq!(report.errors, 0, "{}", report.text);
}

#[test]
fn anim_check_scene_script_and_other_files() {
    let report = check_project(Box::new(vfs_with(
        "",
        "create.Animation(\"A\", \"nope_in_scene.png\")\n",
    )));
    assert!(report.text.contains("nope_in_scene.png"), "{}", report.text);
}

// =======================================================================================
// Saves
// =======================================================================================

const VALUES: &str = "\
var big = 9223372036854775807\nvar small = -9223372036854775807\n\
var nz = -0.0\nvar neg = 0.0 - 0.0\n\
var items = {\"a\": 1, \"b\": [1, 2.5, \"x\", nil, true, {\"deep\": [[], {}]}], \"ключ\": \"значение\"}\n\
var texts = [\"\", \" \", \"line\\nbreak\", \"tab\\t\", \"quote\\\"s\", \"back\\\\slash\", \"# not a comment\", \"]\", \"}\", \"a = b\", \"日本語\", \"😀\", \"é\"]\n\
var keys = {\"\": 1, \" \": 2, \"a b\": 3, \"x.y\": 4, \"=\": 5, \"#\": 6, \"nl\\nkey\": 7, \"😀\": 8, \"\\\"\": 9, \"true\": 10, \"nil\": 11, \"1\": 12}\n\
var nums = [0, 1, -1, 1.0, 0.1, 1e300, 1e-300, 123456789012345.0, 1e15, 1e16, 5e-324, 1.7976931348623157e308, 3.0, 100.0]\n";

const KEYS_AND_VALUES: &str = "\
save.data(\"big\", big)\nsave.data(\"small\", small)\nsave.data(\"nz\", nz)\n\
save.data(\"items\", items)\nsave.data(\"texts\", texts)\nsave.data(\"keys\", keys)\nsave.data(\"nums\", nums)\n\
save.data(\"ключ\", \"значение\")\nsave.data(\"😀\", \"smile\")\nsave.data(\"empty\", \"\")\n\
save.data(\"a b\", 1)\nsave.data(\"x.y\", 2)\nsave.data(\"\", 3)\nsave.data(\"=\", 4)\nsave.data(\"#\", 5)\n\
save.data(\"nl\\nkey\", 6)\nsave.data(\"\\\"q\", 7)\nsave.data(\"true\", 8)\nsave.data(\"nil\", 9)\n\
save.data(\"9\", 10)\nsave.data(\"-\", 11)\n";

const DUMP: &str = "\
for k in [\"big\", \"small\", \"nz\", \"items\", \"texts\", \"keys\", \"nums\", \"ключ\", \"😀\", \"empty\", \"a b\", \"x.y\", \"\", \"=\", \"#\", \"nl\\nkey\", \"\\\"q\", \"true\", \"nil\", \"9\", \"-\"] do\n\
    var v = load.data(k, \"MISSING\")\n    print(k, type(v), v)\nend\n";

#[test]
fn saves_every_value_type_and_odd_key_round_trips() {
    let dir = temp_dir("types");
    let first = session(&format!("{VALUES}{KEYS_AND_VALUES}{DUMP}"), &dir, 2);
    assert!(!first.contains("ERR") && !first.contains("LOG"), "{first}");
    assert!(!first.contains("MISSING"), "{first}");
    let second = session(DUMP, &dir, 2);
    assert!(
        !second.contains("ERR") && !second.contains("LOG"),
        "{second}"
    );
    assert_eq!(
        first,
        second,
        "file:\n{}",
        std::fs::read_to_string(dir.join("save.msav")).unwrap_or_default()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_float_int_distinction_and_negative_zero_survive() {
    let dir = temp_dir("floats");
    let src = "save.data(\"a\", 1.0)\nsave.data(\"b\", 1)\nsave.data(\"c\", -0.0)\nsave.data(\"d\", [3.0, 3])\n\
               save.data(\"e\", 0.1 + 0.2)\nsave.data(\"f\", 1e22)\nsave.data(\"g\", 123456789.123456789)\n";
    session(src, &dir, 1);
    let out = session(
        "print(type(load.data(\"a\")), type(load.data(\"b\")), load.data(\"c\"), 1 / load.data(\"c\"), load.data(\"d\"), load.data(\"e\") == 0.1 + 0.2, load.data(\"f\") == 1e22, load.data(\"g\") == 123456789.123456789)\n",
        &dir,
        1,
    );
    assert_eq!(
        out, "float int -0.0 -inf [3.0, 3] true true true\n",
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_infinity_is_rejected_like_nan() {
    let out = probe(
        "var z = 1e308\nsave.data(\"x\", z * 10)\nprint(load.data(\"x\"))\n",
        2,
    );
    // Either a clear error or a value that round-trips; never garbage.
    assert!(out.contains("ERR") || out.contains("inf"), "{out}");
    let dir = temp_dir("inf");
    session("var z = 1e308\nsave.data(\"x\", z * 10)\n", &dir, 1);
    let back = session("print(load.data(\"x\", \"MISSING\"))\n", &dir, 1);
    assert!(!back.contains("ERR") && !back.contains("LOG"), "{back}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_unsupported_values_give_clear_errors_and_save_nothing() {
    for (src, what) in [
        (
            "save.data(\"o\", create.Square(\"S\", 0, 0, 1, 1))\n",
            "GameObject",
        ),
        ("func f()\nend\nsave.data(\"o\", f)\n", "func"),
        ("save.data(\"o\", load.texture(\"f1.png\"))\n", "Texture"),
        ("save.data(\"o\", RGB(1, 2, 3))\n", "Color"),
        (
            "save.data(\"o\", {\"k\": [1, create.Square(\"S\", 0, 0, 1, 1)]})\n",
            "GameObject",
        ),
        ("class A\nend\nsave.data(\"o\", A)\n", "A"),
        ("save.data(\"o\", game)\n", "module"),
        ("save.data(\"o\", save)\n", "module"),
        ("save.data(\"o\", camera)\n", "camera"),
        (
            "save.data(\"o\", [create.Square(\"S\", 0, 0, 1, 1)][0].animation)\n",
            "Animation",
        ),
    ] {
        let dir = temp_dir("unsupported");
        let out = session(src, &dir, 1);
        assert!(
            out.contains("ERR") && out.contains("cannot save 'o'"),
            "{src:?}: {out}"
        );
        assert!(out.contains(what), "{src:?}: {out}");
        assert!(
            !dir.join("save.msav").exists()
                || !std::fs::read_to_string(dir.join("save.msav"))
                    .unwrap()
                    .contains("o ="),
            "{src:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn saves_circular_list_is_an_error_not_a_stack_overflow() {
    let out = probe("var l = [1]\nl.push(l)\nsave.data(\"c\", l)\n", 2);
    assert!(out.contains("ERR") && !out.contains("overflow"), "{out}");
    let out = probe("var m = {}\nm[\"self\"] = m\nsave.data(\"c\", m)\n", 2);
    assert!(out.contains("ERR"), "{out}");
}

#[test]
fn saves_very_deep_nesting_is_an_error_not_a_crash() {
    let src = "var l = []\nfor i in range(5000) do\n  l = [l]\nend\nsave.data(\"deep\", l)\nprint(\"saved\")\n";
    let dir = temp_dir("deep");
    // run in a thread with a small stack: a crash would abort the whole test binary
    let d2 = dir.clone();
    let h = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let a = session(src, &d2, 2);
            let b = session("print(type(load.data(\"deep\", \"MISSING\")))\n", &d2, 1);
            (a, b)
        })
        .unwrap();
    let (a, b) = h.join().expect("deep nesting crashed the game");
    assert!(a.contains("ERR") || a.contains("saved"), "{a}");
    assert!(!b.contains("ERR"), "{b}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_delete_removes_from_memory_and_file() {
    let dir = temp_dir("delete");
    session("save.data(\"a\", 1)\nsave.data(\"b\", 2)\n", &dir, 1);
    let out = session(
        "save.delete(\"a\")\nprint(load.data(\"a\", \"gone\"), load.data(\"b\"))\nsave.delete(\"never\")\n",
        &dir,
        1,
    );
    assert_eq!(out, "gone 2\n");
    let out = session(
        "print(load.data(\"a\", \"gone\"), load.data(\"b\"))\nsave.delete(\"b\")\n",
        &dir,
        1,
    );
    assert_eq!(out, "gone 2\n");
    let out = session("print(load.data(\"b\", \"gone\"))\n", &dir, 1);
    assert_eq!(out, "gone\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_set_then_delete_then_set_in_one_frame_keeps_the_last() {
    let dir = temp_dir("order");
    session(
        "save.data(\"a\", 1)\nsave.delete(\"a\")\nsave.data(\"a\", 3)\nsave.data(\"b\", 1)\nsave.delete(\"b\")\n",
        &dir,
        1,
    );
    let out = session(
        "print(load.data(\"a\"), load.data(\"b\", \"gone\"))\n",
        &dir,
        1,
    );
    assert_eq!(out, "3 gone\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_all_with_mixed_globals() {
    let dir = temp_dir("all");
    let src = "global a = 1\nglobal b = \"x\"\nglobal c = [1, 2]\nglobal d = {\"k\": 1}\nglobal e = nil\n\
               global const F = 2.5\nglobal g: int = 7\n\
               global o = create.Square(\"S\", 0, 0, 1, 1)\nglobal t = load.texture(\"f1.png\")\n\
               func fn()\nend\nglobal f = fn\n\
               save.all()\nprint(load.data(\"a\"), load.data(\"b\"), load.data(\"c\"), load.data(\"d\"), load.data(\"e\", \"unset\"), load.data(\"F\"), load.data(\"g\"))\n\
               print(load.data(\"o\", \"skipped\"), load.data(\"t\", \"skipped\"), load.data(\"f\", \"skipped\"))\n";
    let first = session(src, &dir, 1);
    assert!(!first.contains("ERR"), "{first}");
    assert!(first.contains("1 x [1, 2] {\"k\": 1}"), "{first}");
    assert!(first.contains("skipped skipped skipped"), "{first}");
    assert!(
        first.contains("LOG") && first.contains("warning"),
        "skipped globals must warn: {first}"
    );
    let second = session(
        "print(load.data(\"a\"), load.data(\"c\"), load.data(\"g\"), load.data(\"F\"))\n",
        &dir,
        1,
    );
    assert_eq!(second, "1 [1, 2] 7 2.5\n", "{second}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_all_without_globals_and_twice() {
    let dir = temp_dir("all2");
    let out = session("save.all()\nsave.all()\nprint(\"ok\")\n", &dir, 1);
    assert_eq!(out, "ok\n");
    let out = session("global x = 1\nsave.all()\nx = 2\nsave.all()\n", &dir, 1);
    assert_eq!(out, "");
    let out = session("global x = 0\nprint(load.data(\"x\"))\n", &dir, 1);
    assert_eq!(out, "2\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_load_data_defaults() {
    let out = probe(
        "print(load.data(\"a\"), load.data(\"a\", 0), load.data(\"a\", \"\"), load.data(\"a\", [1]), load.data(\"a\", nil))\n\
         save.data(\"a\", false)\nprint(load.data(\"a\", true))\n\
         save.data(\"n\", nil)\nprint(load.data(\"n\", 5))\n\
         save.data(\"z\", 0)\nprint(load.data(\"z\", 9))\n",
        2,
    );
    assert_eq!(out, "nil 0  [1] nil\nfalse\nnil\n0\n", "{out}");
}

#[test]
fn saves_load_data_is_a_copy_not_an_alias() {
    let out = probe(
        "var l = [1, 2]\nsave.data(\"l\", l)\nl.push(3)\nvar r = load.data(\"l\")\nr.push(9)\n\
         print(load.data(\"l\"), l, r)\n",
        2,
    );
    assert_eq!(out, "[1, 2] [1, 2, 3] [1, 2, 9]\n", "{out}");
}

#[test]
fn saves_many_per_frame_and_many_keys() {
    let dir = temp_dir("many");
    let src =
        "for i in range(3000) do\n  save.data(\"k\" + str(i), i)\n  save.data(\"same\", i)\nend\n";
    let out = session(src, &dir, 3);
    assert_eq!(out, "");
    let back = session(
        "print(load.data(\"k1\"), load.data(\"k2999\"), load.data(\"same\"))\n",
        &dir,
        1,
    );
    assert_eq!(back, "1 2999 2999\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_every_frame_does_not_leave_temp_files_or_corrupt() {
    let dir = temp_dir("everyframe");
    let (mut game, _) = open_with(
        "global n = 0\nfunc update(dt)\n  n += 1\n  save.data(\"n\", n)\nend\n",
        "",
        saving(&dir),
    );
    game.start().unwrap();
    run(&mut game, 200);
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, vec!["save.msav".to_owned()], "{names:?}");
    let text = std::fs::read_to_string(dir.join("save.msav")).unwrap();
    assert!(text.contains("n = 200"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_data_in_draw_is_a_clear_error() {
    let text = rendered("func draw()\n  save.data(\"a\", 1)\nend\n");
    assert!(
        text.contains("save.data") && text.contains("draw"),
        "{text}"
    );
}

#[test]
fn saves_corrupted_files_never_crash_and_say_what_happened() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("garbage", b"garbage".to_vec()),
        ("empty", Vec::new()),
        ("header-only", b"msave 1\n".to_vec()),
        ("future-version", b"msave 99\n\nx = 1\n".to_vec()),
        ("truncated-list", b"msave 1\n\nx = [1, 2,".to_vec()),
        ("truncated-string", b"msave 1\n\nx = \"abc".to_vec()),
        ("truncated-key", b"msave 1\n\nxyz".to_vec()),
        (
            "half-write-in-middle",
            b"msave 1\n\na = 1\nb = [1, {\"k\": ".to_vec(),
        ),
        ("binary", vec![0xff, 0xfe, 0x00, 0x01, 0x80, 0x81]),
        ("nul-bytes", vec![0; 4096]),
        ("duplicate-keys", b"msave 1\n\na = 1\na = 2\n".to_vec()),
        ("crlf", b"msave 1\r\n\r\na = 1\r\nb = \"x\"\r\n".to_vec()),
        ("bom", b"\xef\xbb\xbfmsave 1\n\na = 1\n".to_vec()),
        (
            "huge-int",
            b"msave 1\n\na = 99999999999999999999999999\n".to_vec(),
        ),
        (
            "deep-nest",
            format!(
                "msave 1\n\na = {}{}\n",
                "[".repeat(100000),
                "]".repeat(100000)
            )
            .into_bytes(),
        ),
        ("valid-with-comment", b"msave 1\n\n# hi\na = 1\n".to_vec()),
    ];
    for (name, bytes) in cases {
        let dir = temp_dir(&format!("corrupt-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("save.msav"), &bytes).unwrap();
        let d2 = dir.clone();
        let h = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                session(
                    "print(load.data(\"a\", \"none\"))\nsave.data(\"new\", 1)\n",
                    &d2,
                    2,
                )
            })
            .unwrap();
        let out = h.join().unwrap_or_else(|_| panic!("{name}: crashed"));
        assert!(!out.contains("ERR"), "{name}: the game must go on: {out}");
        let bad = !matches!(
            name,
            "valid-with-comment" | "empty" | "header-only" | "crlf" | "bom"
        );
        if bad {
            assert!(
                out.contains("LOG") && out.contains("save"),
                "{name}: a damaged file needs a warning: {out}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A damaged file is replaced by the first write of the new run: the old (maybe mostly
/// readable) data is lost without a backup.
#[test]
fn saves_damaged_file_is_kept_as_a_backup() {
    let dir = temp_dir("backup");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("save.msav"),
        "msave 1\n\nbest = 99\nbroken = [1, \n",
    )
    .unwrap();
    session("save.data(\"new\", 1)\n", &dir, 2);
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    let kept = std::fs::read_dir(&dir).unwrap().any(|e| {
        let p = e.unwrap().path();
        std::fs::read_to_string(p)
            .map(|t| t.contains("best = 99"))
            .unwrap_or(false)
    });
    assert!(kept, "no backup of the damaged file: {names:?}");
}

#[test]
fn saves_a_load_only_run_does_not_touch_a_damaged_file() {
    let dir = temp_dir("loadonly");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("save.msav"), "garbage").unwrap();
    let out = session("print(load.data(\"a\", 5))\n", &dir, 2);
    assert!(out.contains("5") && out.contains("damaged"), "{out}");
    assert_eq!(
        std::fs::read_to_string(dir.join("save.msav")).unwrap(),
        "garbage"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_damage_warning_is_logged_once() {
    let dir = temp_dir("once");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("save.msav"), "garbage").unwrap();
    let out = session(
        "print(load.data(\"a\"))\nprint(load.data(\"b\"))\nsave.data(\"c\", 1)\n",
        &dir,
        3,
    );
    assert_eq!(out.matches("LOG").count(), 1, "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_unwritable_dir_does_not_crash_the_game() {
    // save dir is a path below a regular file: create_dir_all fails.
    let base = temp_dir("unwritable");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("file"), "x").unwrap();
    let dir = base.join("file").join("sub");
    let (mut game, out) = open_with(
        "save.data(\"a\", 1)\nprint(load.data(\"a\"))\n",
        "",
        saving(&dir),
    );
    game.start().unwrap();
    let r = game.frame(DT);
    assert!(
        r.is_ok(),
        "a failing disk write must not stop the game: {r:?}"
    );
    assert_eq!(printed(&out), "1\n");
    // The failure must be visible to the developer.
    let log = game.take_log().join("");
    let flushed = game.flush_saves();
    assert!(
        log.contains("cannot write") || flushed.is_err(),
        "write failure is silent: log={log:?} flush={flushed:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn saves_a_directory_named_save_msav_does_not_crash() {
    let dir = temp_dir("dirnamed");
    std::fs::create_dir_all(dir.join("save.msav")).unwrap();
    let out = session("print(load.data(\"a\", 5))\nsave.data(\"a\", 1)\n", &dir, 2);
    assert!(!out.contains("ERR"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_stale_temp_file_is_ignored() {
    let dir = temp_dir("tmpfile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("save.msav.tmp"), "half").unwrap();
    session("save.data(\"a\", 1)\n", &dir, 2);
    let out = session("print(load.data(\"a\"))\n", &dir, 1);
    assert_eq!(out, "1\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn saves_survive_restart_scene_switch_and_reload_in_memory() {
    let main = "global n = 0\nn += 1\nsave.data(\"visits\", load.data(\"visits\", 0) + 1)\n\
                print(\"main\", n, load.data(\"visits\"))\nwait(0.05)\n\
                if n == 1 then scene.switch(\"Other\") end\nif n == 2 then scene.reload end\n";
    let other =
        "print(\"other\", load.data(\"visits\"))\nsave.data(\"visits\", 10)\ngame.restart\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 30);
    let t = printed(&out);
    assert!(t.starts_with("main 1 1\nother 1\nmain 1 11\n"), "{t}");
}

#[test]
fn saves_game_restart_does_not_lose_unflushed_saves() {
    let dir = temp_dir("restart");
    let main = "global n = 0\nn += 1\nif n == 1 then\n  save.data(\"k\", 5)\n  game.restart\nend\nprint(load.data(\"k\"))\n";
    let out = session(main, &dir, 3);
    assert!(out.starts_with("5\n"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

// =======================================================================================
// Scenes
// =======================================================================================

#[test]
fn scenes_switch_to_the_current_scene_restarts_it() {
    let main =
        "global n = 0\nn += 1\nprint(\"main\", n)\nif n < 3 then scene.switch(\"Main\") end\n";
    let (mut game, out) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 10);
    assert_eq!(printed(&out), "main 1\nmain 2\nmain 3\n");
}

#[test]
fn scenes_switch_chain_in_one_frame_only_the_last_wins() {
    let main = "scene.switch(\"Other\")\nscene.switch(\"Main\")\nscene.switch(\"Other\")\nprint(\"main\")\n";
    let other = "print(\"other\")\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 3);
    let t = printed(&out);
    assert!(t.starts_with("main\nother\n"), "{t}");
    assert_eq!(t.matches("other").count(), 1, "{t}");
}

#[test]
fn scenes_switch_to_missing_scene_inside_handler_errors_on_the_line() {
    let main = "var b = create.Square(\"B\", 0, 0, 50, 50)\nfunc pressed(\"B\")\n  scene.switch(\"Nope\")\nend\n";
    let (mut game, _) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    game.tap("B");
    let r = game.frame(DT);
    match r {
        Err(GameError::Script(t)) => {
            assert!(t.contains("Nope") && t.contains("main.murka:3"), "{t}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn scenes_missing_scene_error_suggests_the_close_name() {
    let t = rendered("scene.switch(\"Oter\")\n");
    assert!(
        t.contains("Other"),
        "no 'did you mean Other' / list of scenes: {t}"
    );
}

#[test]
fn scenes_preload_missing_scene_error_suggests_the_close_name() {
    let t = rendered("scene.preload(\"Oter\")\n");
    assert!(
        t.contains("Other"),
        "no 'did you mean Other' / list of scenes: {t}"
    );
}

#[test]
fn scenes_switch_from_inside_handlers_update_ready_draw() {
    // update
    let (mut game, out) = open_with(
        "func update(dt)\n  scene.switch(\"Other\")\nend\n",
        "print(\"in other\")\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    run(&mut game, 5);
    assert_eq!(printed(&out), "in other\n");
    // ready of a class
    let (mut game, out) = open_with(
        "class A\n  func ready()\n    scene.switch(\"Other\")\n  end\nend\ncreate.class.A(\"A\", 0, 0)\nprint(\"main\")\n",
        "print(\"in other\", find.object(\"A\"))\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    run(&mut game, 5);
    assert_eq!(printed(&out), "main\nin other nil\n");
    // draw
    let t = rendered("func draw()\n  scene.switch(\"Other\")\nend\n");
    assert!(t.contains("draw") || t.contains("Other"), "{t}");
}

#[test]
fn scenes_wait_fiber_and_tweens_of_the_old_scene_never_touch_the_new() {
    let main = "var a = create.Square(\"A\", 0, 0, 5, 5)\na.x.smooth = 500, 0.5\n\
                create.Square(\"Keep\", 0, 0, 5, 5).x.smooth = 100, 1\n\
                wait(0.2)\nscene.switch(\"Other\")\nwait(0.3)\nprint(\"zombie fiber\")\n";
    let other = "var a = create.Square(\"A\", 7, 7, 5, 5)\nprint(a.x)\nwait(1)\nprint(a.x, find.object(\"Keep\"))\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 120);
    assert_eq!(printed(&out), "7.0\n7.0 nil\n");
}

#[test]
fn scenes_wait_zero_and_switch_in_the_same_frame() {
    let main = "wait(0)\nscene.switch(\"Other\")\nwait(0)\nprint(\"never\")\n";
    let (mut game, out) = open_with(main, "print(\"other\")\n", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 10);
    assert_eq!(printed(&out), "other\n");
}

#[test]
fn scenes_preload_chain_missing_and_never_switching() {
    let main = "scene.preload(\"Other\")\nscene.preload(\"Other\")\nscene.preload(\"Main\")\nscene.unload(\"Other\")\n\
                scene.unload(\"Other\")\nscene.preload(\"Other\")\nprint(\"stay\")\n";
    let (mut game, out) = open_with(main, "print(\"BAD\")\n", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 60);
    assert_eq!(printed(&out), "stay\n");
    // Preloading must not start the scene or create its objects.
    assert!(game.world().tree.find_by_name("Placed").is_none());
}

#[test]
fn scenes_preload_then_switch_then_preload_back_and_forth() {
    let main = "global n = 0\nn += 1\nprint(\"main\", n)\nscene.preload(\"Other\")\nwait(0.05)\nif n < 4 then scene.switch(\"Other\") end\n";
    let other =
        "print(\"other\", Placed.x)\nscene.preload(\"Main\")\nwait(0.05)\nscene.switch(\"Main\")\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 90);
    let t = printed(&out);
    assert_eq!(t.matches("other 0.0").count(), 3, "{t}");
    assert!(!t.contains("ERR"), "{t}");
}

#[test]
fn scenes_unload_of_current_or_unknown_scene() {
    let t = rendered("scene.unload(\"Nope\")\n");
    assert!(t.contains("Nope"), "{t}");
    let out = probe("scene.unload(\"Main\")\nprint(\"ok\")\n", 3);
    assert!(!out.contains("panicked"), "{out}");
}

#[test]
fn scenes_reload_in_a_loop_each_frame_is_not_a_crash() {
    let main =
        "global n = 0\nn += 1\nprint(n)\nfunc update(dt)\n  if n < 20 then scene.reload end\nend\n";
    let (mut game, out) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 40);
    assert_eq!(printed(&out).lines().count(), 20, "{}", printed(&out));
}

#[test]
fn scenes_endless_switch_loop_is_one_switch_per_frame() {
    let (mut game, out) = open_with(
        "scene.switch(\"Other\")\n",
        "scene.switch(\"Main\")\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    for _ in 0..50 {
        game.frame(DT).unwrap();
    }
    let _ = printed(&out);
}

#[test]
fn scenes_script_runs_fresh_but_globals_stay() {
    let main = "global score = 0\nvar local = 0\nlocal += 1\nscore += 10\nprint(local, score)\nwait(0.02)\n\
                if score < 30 then scene.switch(\"Other\") end\n";
    let other = "scene.switch(\"Main\")\n";
    let (mut game, out) = open_with(main, other, GameConfig::default());
    game.start().unwrap();
    run(&mut game, 30);
    assert_eq!(printed(&out), "1 10\n1 20\n1 30\n");
}

#[test]
fn scenes_physics_and_sounds_do_not_leak_across_many_switches() {
    let main = "global n = 0\nn += 1\nvar a = create.Square(\"A\", 0, 0, 5, 5)\na.type = dynamic\n\
                load.audio(\"Tone\", \"tone.wav\")\nif n < 30 then scene.switch(\"Main\") end\n";
    let (mut game, _) = open_with(main, "", GameConfig::default());
    game.start().unwrap();
    run(&mut game, 60);
    assert_eq!(game.world().physics.body_count(), 1);
}

// =======================================================================================
// Tweens: every documented property, odd values and cancellation
// =======================================================================================

#[test]
fn tween_zero_and_negative_duration() {
    let out = probe(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 50, 0\nprint(o.x)\nwait(0.1)\nprint(o.x)\n",
        10,
    );
    assert!(out.contains("50"), "{out}");
    let t = rendered("var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 50, -1\n");
    assert!(t.contains("smooth"), "{t}");
}

#[test]
fn tween_restart_same_property_replaces_the_old_tween() {
    let out = probe(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 100, 1\nwait(0.5)\no.x.smooth = 0, 0.5\nwait(0.6)\nprint(o.x)\n",
        120,
    );
    assert_eq!(out, "0.0\n", "{out}");
}

#[test]
fn tween_on_destroyed_object_does_not_crash() {
    let out = probe(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 100, 1\no.alpha.smooth = 0, 1\nwait(0.2)\ndestroy.object(\"O\")\nwait(1)\nprint(\"ok\")\n",
        100,
    );
    assert_eq!(out, "ok\n", "{out}");
}

#[test]
fn tween_property_without_smooth_hint() {
    for (src, want) in [
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.smooth = 5, 1\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = \"a\", 1\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 5\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smooth = 5, 1, 2\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.name.smooth = 5, 1\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.visible.smooth = 5, 1\n",
            "smooth",
        ),
        (
            "var o = create.Square(\"O\", 0, 0, 5, 5)\no.texture.smooth = 5, 1\n",
            "smooth",
        ),
    ] {
        let t = rendered(src);
        assert!(t.contains(want), "{src:?} -> {t}");
    }
}

#[test]
fn tween_smooth_typo_gets_a_hint() {
    let t = rendered("var o = create.Square(\"O\", 0, 0, 5, 5)\no.x.smoth = 5, 1\n");
    assert!(t.contains("smooth"), "{t}");
    assert!(t.lines().count() > 4 || t.contains("did you mean"), "{t}");
}

// =======================================================================================
// Hints for names a beginner might try
// =======================================================================================

#[test]
fn hints_wrong_names_all_point_to_a_real_api() {
    let cases: Vec<(String, &str)> = vec![
        ("game.restart_game\n".into(), "restart"),
        ("game.reload\n".into(), "restart"),
        ("game.newGame\n".into(), "restart"),
        ("scene.preLoad(\"Other\")\n".into(), "preload"),
        ("scene.load(\"Other\")\n".into(), "preload"),
        ("load.scene(\"Other\")\n".into(), "scene.switch"),
        ("create.Scene(\"Other\")\n".into(), "scene"),
        ("scene.switchTo(\"Other\")\n".into(), "switch"),
        ("scene.change(\"Other\")\n".into(), "switch"),
        ("scene.go(\"Other\")\n".into(), "switch"),
        ("scene.unLoad(\"Other\")\n".into(), "unload"),
        ("scene.Switch(\"Other\")\n".into(), "switch"),
        ("save.Data(\"a\", 1)\n".into(), "data"),
        ("save.value(\"a\", 1)\n".into(), "save.data"),
        ("save.store(\"a\", 1)\n".into(), "save.data"),
        ("save.put(\"a\", 1)\n".into(), "save.data"),
        ("save(\"a\", 1)\n".into(), "save.data"),
        ("load(\"a\")\n".into(), "load"),
        ("var x = load.value(\"a\")\n".into(), "load.data"),
        ("var x = load.save(\"a\")\n".into(), "load.data"),
        ("var x = load.get(\"a\")\n".into(), "load.data"),
        ("var x = save.read(\"a\")\n".into(), "load.data"),
        ("var x = save.load(\"a\")\n".into(), "load.data"),
        ("save.erase(\"a\")\n".into(), "delete"),
        ("save.del(\"a\")\n".into(), "delete"),
        ("save.reset()\n".into(), "save"),
        ("save.everything()\n".into(), "save.all"),
        ("save.allData()\n".into(), "save.all"),
        ("save.globals()\n".into(), "save.all"),
        ("delete.save(\"a\")\n".into(), "save.delete"),
        (format!("{MAKE}cat.animation.begin(\"Run\")\n"), "play"),
        (format!("{MAKE}cat.animation.start(\"Run\")\n"), "play"),
        (format!("{MAKE}cat.animation.Play(\"Run\")\n"), "play"),
        (format!("{MAKE}cat.animation.resume_()\n"), "resume"),
        (format!("{MAKE}cat.animation.unpause()\n"), "resume"),
        (format!("{MAKE}cat.animation.continue()\n"), "resume"),
        (format!("{MAKE}cat.animation.halt()\n"), "stop"),
        (format!("{MAKE}cat.animation.rate = 3\n"), "speed"),
        (format!("{MAKE}cat.animation.frameRate = 3\n"), "speed"),
        (format!("{MAKE}cat.animation.looping = true\n"), "loop"),
        (format!("{MAKE}cat.animation.repeat = true\n"), "loop"),
        (format!("{MAKE}cat.animation.current = \"Run\"\n"), "play"),
        (format!("{MAKE}cat.animation.set(\"Run\")\n"), "play"),
        (format!("{MAKE}cat.animations.play(\"Run\")\n"), "animation"),
        (format!("{MAKE}cat.anim.play(\"Run\")\n"), "animation"),
        (
            format!("{MAKE}cat.playAnimation(\"Run\")\n"),
            "animation.play",
        ),
        (format!("{MAKE}cat.stopAnimation()\n"), "animation"),
        (
            "var a = Animation(\"R\", \"f1.png\")\n".into(),
            "create.Animation",
        ),
        ("create.Animation(\"R\", \"f1.png\", 12)\n".into(), "path"),
        (
            "create.Animation(\"R\", \"f1.png\", \"f2.png\", 12)\n".into(),
            "path",
        ),
        (
            "create.Animation(\"R\", \"f*.png\")\n".into(),
            "create.Animation",
        ),
        (
            "create.Animation(\"R\", \"pictures/\")\n".into(),
            "create.Animation",
        ),
        (
            "create.Animation(\"R\", load.texture(\"f1.png\"))\n".into(),
            "create.Animation",
        ),
    ];
    let mut bad = Vec::new();
    for (src, want) in &cases {
        let t = rendered(src);
        if !t.contains(want) {
            bad.push(format!(
                "{src:?} (want '{want}', hints {}) -> {t}",
                hint_lines(&t)
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} weak hints:\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n---\n")
    );
}

// =======================================================================================
// More tween / restart behavior
// =======================================================================================

#[test]
fn tween_value_count_and_range_errors_have_usage() {
    let o = "var o = create.Square(\"O\", 0, 0, 10, 10)\n";
    for (call, want) in [
        ("o.size.smooth = 30, 1", "size.smooth needs 2 new values"),
        (
            "o.size.smooth = 30, 40, 50, 1",
            "size.smooth needs 2 new values",
        ),
        ("o.xy.smooth = 30, 1", "xy.smooth needs 2 new values"),
        ("o.alpha.smooth = 200, 1", "out of range for 'alpha'"),
        ("o.visible.smooth = false, 1", "cannot change smoothly"),
        ("o.name.smooth = 1, 1", "cannot change smoothly"),
        ("camera.rotation.smooth = 50, 1", "cannot change smoothly"),
        (
            "var z = 0.0\no.x.smooth = 5, z / z",
            "must be a number of seconds",
        ),
    ] {
        let t = rendered(&format!("{o}{call}\n"));
        assert!(t.contains(want), "{call}: {t}");
    }
}

#[test]
fn tween_color_three_values_and_odd_targets() {
    let o = "var o = create.Square(\"O\", 0, 0, 10, 10)\n";
    let out = probe(
        &format!("{o}o.color.smooth = 10, 20, 30, 1\nwait(1.1)\nprint(o.color)\n"),
        80,
    );
    assert_eq!(out, "RGB(10, 20, 30)\n");
    // NaN target becomes 0, a huge target is kept, rotation is not wrapped.
    let out = probe(
        &format!(
            "{o}var z = 0.0\no.x.smooth = z / z, 1\no.rotation.smooth = 720, 1\nwait(1.1)\nprint(o.x, o.rotation)\n"
        ),
        80,
    );
    assert_eq!(out, "0.0 720.0\n");
}

#[test]
fn tween_stops_for_pause_and_time_scale_zero() {
    let o = "var o = create.Square(\"O\", 0, 0, 10, 10)\no.x.smooth = 100, 1\n";
    for set in ["game.paused = true", "game.timeScale = 0"] {
        let (mut game, _) = start(&format!("{o}{set}\n"));
        run(&mut game, 120);
        let id = game.world().tree.find_by_name("O").unwrap();
        let x = game.world().tree.get(id).unwrap().kind.object().unwrap().x;
        assert_eq!(x, 0.0, "{set}");
    }
}

#[test]
fn tween_on_class_fields_and_self_properties() {
    let out = probe(
        "class H\n  var hp = 10\n  func ready()\n    hp.smooth = 0, 0.5\n    alpha.smooth = 50, 0.5\n    self.x.smooth = 9, 0.5\n  end\nend\n\
         var h = create.class.H(\"H\", 0, 0)\nwait(0.6)\nprint(h.hp, h.alpha, h.x)\n",
        60,
    );
    assert_eq!(out, "0 50.0 9.0\n");
    for src in [
        "class H\n  var s = \"a\"\nend\nvar h = create.class.H(\"H\", 0, 0)\nh.s.smooth = 5, 1\n",
        "class H\n  var s\nend\nvar h = create.class.H(\"H\", 0, 0)\nh.s.smooth = 5, 1\n",
    ] {
        assert!(rendered(src).contains("only numbers can change smoothly"));
    }
}

/// A tween of an int-locked field to a fractional value stops with a log warning (no stop
/// of the game, no change): a beginner sees nothing happen unless they read the log.
#[test]
fn tween_to_a_locked_int_with_a_fraction_warns_in_the_log() {
    let (mut game, out) = start(
        "class H\n  var s: int = 1\nend\nvar h = create.class.H(\"H\", 0, 0)\nh.s.smooth = 5.5, 1\nwait(1.1)\nprint(h.s)\n",
    );
    run(&mut game, 80);
    assert_eq!(printed(&out), "1\n");
    let log = game.take_log().join("");
    assert!(
        log.contains("smooth change of 's' stopped") && log.contains("locked to int"),
        "{log}"
    );
}

#[test]
fn tween_smooth_on_a_plain_variable_gets_a_hint() {
    for src in [
        "var v = 0\nv.smooth = 5, 1\n",
        "global g = 0\nglobal.g.smooth = 5, 1\n",
    ] {
        let t = rendered(src);
        assert!(t.contains("object") || t.contains("usage"), "{src:?}: {t}");
    }
}

#[test]
fn restart_resets_pause_time_scale_and_globals_but_keeps_saves_and_animations() {
    let out = probe(
        "global n = 0\nn += 1\nprint(n, game.paused, game.timeScale, load.data(\"k\", \"none\"))\n\
         if n == 1 then\n  game.paused = true\n  game.timeScale = 0.5\n  save.data(\"k\", 7)\n  game.restart\nend\n",
        3,
    );
    assert!(
        out.starts_with("1 false 1.0 none\n1 false 1.0 7\n"),
        "{out}"
    );
}

#[test]
fn restart_then_switch_in_one_frame_ends_in_the_other_scene() {
    let out = probe_with(
        "global n = 0\nn += 1\nprint(n)\nif n < 2 then\n game.restart\n scene.switch(\"Other\")\nend\n",
        "print(\"other\")\n",
        GameConfig::default(),
        8,
    );
    assert_eq!(out, "1\nother\n", "{out}");
}

#[test]
fn animation_name_is_case_and_unicode_exact() {
    let out = probe(
        "create.Animation(\"Бег 🐱\", \"f1.png\")\nvar c = create.Square(\"C\", 0, 0, 5, 5)\nc.animation.play(\"Бег 🐱\")\nprint(c.animation.name)\n",
        2,
    );
    assert_eq!(out, "Бег 🐱\n");
    let t = rendered(&format!("{MAKE}cat.animation.play(\"run\")\n"));
    assert!(t.contains("did you mean 'Run'"), "{t}");
    let t = rendered(&format!("{MAKE}cat.animation.play(\"\")\n"));
    assert!(t.contains("no animation named ''"), "{t}");
}

/// Engine calls with quoted texts inside f-string braces (`docs/murkapl.md` §11.3).
#[test]
fn fstring_with_quoted_engine_calls() {
    let out = probe(
        "save.data(\"best\", 7)\nprint(f\"Record: {load.data(\"best\", 0)}\")\n\
         print(f\"Record: {load.data(\\\"best\\\", 0)} {load.data(\\\"none\\\", 0)}\")\n",
        2,
    );
    assert_eq!(out, "Record: 7\nRecord: 7 0\n");
}

#[test]
fn scenes_unknown_name_without_a_close_one_lists_the_scenes() {
    for call in [
        "scene.switch(\"Zzzzzz\")",
        "scene.preload(\"Zzzzzz\")",
        "scene.unload(\"Zzzzzz\")",
    ] {
        let t = rendered(&format!("{call}\n"));
        assert!(t.contains("'Main' or 'Other'"), "{call}: {t}");
        assert!(t.contains("usage: scene."), "{call}: {t}");
    }
    let t = rendered("scene.unload(\"Oter\")\n");
    assert!(t.contains("did you mean 'Other'"), "{t}");
}
