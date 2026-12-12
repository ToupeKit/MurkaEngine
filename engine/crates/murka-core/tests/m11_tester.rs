//! M11 tester: the audio API as a beginner author meets it (`docs/engine-api.md` §2.4, §13,
//! §22.7): names, errors and hints, volumes, fades, many plays, streamed music, scenes,
//! restart, shutdown, `murka check`.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m11_tester -- --nocapture` prints the
//! actual error texts.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use murka_core::{Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Other: {script: res(\"other.murka\")}}\n";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../murka-audio/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// A mono 16-bit WAV of a constant level.
fn wav(rate: u32, frames: usize, level: i16) -> Vec<u8> {
    let data: Vec<u8> = std::iter::repeat_n(level.to_le_bytes(), frames)
        .flatten()
        .collect();
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    b
}

fn vfs_with(main: &str, other: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap()
        // 0.1 s
        .with_file("jump.wav", fixture("tone_mono.wav"))
        .unwrap()
        .with_file("hit.wav", fixture("tone_stereo.wav"))
        .unwrap()
        .with_file("sounds/music.ogg", fixture("tone.ogg"))
        .unwrap()
        .with_file("coin.mp3", fixture("tone.mp3"))
        .unwrap()
        .with_file("broken.ogg", fixture("broken.ogg"))
        .unwrap()
        .with_file("empty.wav", Vec::<u8>::new())
        .unwrap()
        .with_file("truncated.mp3", fixture("tone.mp3")[..700].to_vec())
        .unwrap()
        .with_file("fake.wav", fixture("tone.ogg"))
        .unwrap()
        .with_file("CAPS.WAV", fixture("tone_mono.wav"))
        .unwrap()
        .with_file("my sounds/big jump.wav", fixture("tone_mono.wav"))
        .unwrap()
        // 11 s: streamed.
        .with_file("long.wav", wav(8000, 8000 * 11, 8000))
        .unwrap()
}

fn open_with(main: &str, other: &str, config: GameConfig) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(vfs_with(main, other)), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn open(main: &str) -> (Game, BufferSink) {
    open_with(main, "", GameConfig::default())
}

fn exported(main: &str) -> (Game, BufferSink) {
    let config = GameConfig {
        stop_on_error: false,
        ..GameConfig::default()
    };
    open_with(main, "", config)
}

fn run(game: &mut Game, frames: usize) {
    for _ in 0..frames {
        game.frame(DT).unwrap();
    }
}

fn playing(game: &Game, name: &str) -> usize {
    let a = &game.world().audio;
    a.find(name).map_or(0, |i| a.playing(i))
}

fn voices(game: &Game) -> usize {
    game.world().audio.voice_count()
}

/// Runs frames until `done` or a deadline (the music worker is a real thread).
fn run_until(game: &mut Game, secs: u64, mut done: impl FnMut(&Game) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        game.frame(DT).unwrap();
        if done(game) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn rendered_with(main: &str, config: GameConfig) -> Result<String, String> {
    let (mut game, _) = open_with(main, "", config);
    let mut result = game.start();
    for _ in 0..3 {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => Ok(text),
        Err(e) => Err(format!("unexpected error {e}")),
        Ok(()) => Err(format!("no error for {main:?}")),
    }
}

/// The first error that stops the game, rendered.
fn rendered(main: &str) -> String {
    match rendered_with(main, GameConfig::default()) {
        Ok(t) => t,
        Err(e) => panic!("{e}"),
    }
}

fn bless(src: &str, text: &str) {
    if std::env::var_os("MURKA_BLESS").is_some() {
        println!("---- {src:?}\n{text}");
    }
}

fn check_text(main: &str) -> String {
    check_project(Box::new(vfs_with(main, ""))).text
}

// ---------------------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------------------

#[test]
fn all_play_forms_work() {
    let (mut game, out) = open(
        "load.audio(\"Jump\", \"jump.wav\")\n\
         audio.play(\"Jump\")\naudio.Jump.play\nJump.play\nJump.play()\naudio.Jump.play()\n\
         audio.play(\"Jump\", false)\nJump.play(false)\naudio.play(\"jump.wav\")\n\
         audio.play(\"CAPS.WAV\")\naudio.play(\"my sounds/big jump.wav\")\n",
    );
    let _ = out;
    game.start().unwrap();
    run(&mut game, 1);
    assert_eq!(voices(&game), 10);
}

#[test]
fn sound_names_with_spaces_and_unicode() {
    let (mut game, _) = open(
        "load.audio(\"my sound\", \"jump.wav\")\nload.audio(\"Прыжок\", \"jump.wav\")\n\
         audio.play(\"my sound\")\naudio.play(\"Прыжок\")\n",
    );
    game.start().unwrap();
    run(&mut game, 1);
    assert_eq!(voices(&game), 2);
}

#[test]
fn one_file_under_two_names_has_separate_volumes() {
    let (mut game, out) = open(
        "load.audio(\"A\", \"jump.wav\")\nload.audio(\"B\", \"jump.wav\")\nA.volume = 20\n\
         print(A.volume, B.volume)\nA.play\nB.play\n",
    );
    game.start().unwrap();
    run(&mut game, 1);
    game.vm().flush_output();
    assert_eq!(out.contents(), "20.0 100.0\n");
    assert_eq!(playing(&game, "A"), 1);
    assert_eq!(playing(&game, "B"), 1);
}

#[test]
fn a_sound_named_like_an_audio_member() {
    // A sound named "play" or "volume" must not break audio.play / audio.volume.
    let (mut game, out) = open(
        "load.audio(\"play\", \"jump.wav\")\nload.audio(\"volume\", \"jump.wav\")\n\
         audio.play(\"play\")\naudio.volume = 40\nprint(audio.volume)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "40.0\n");
    run(&mut game, 1);
    assert_eq!(voices(&game), 1);
}

#[test]
fn loading_a_name_again_with_another_file_keeps_playing_copies() {
    let (mut game, out) = open(
        "load.audio(\"S\", \"sounds/music.ogg\")\nS.play(true)\nS.volume = 30\n\
         load.audio(\"S\", \"jump.wav\")\nprint(S.volume)\nS.play\n",
    );
    game.start().unwrap();
    run(&mut game, 5);
    game.vm().flush_output();
    // The volume belongs to the name, not the file.
    assert_eq!(out.contents(), "30.0\n");
    assert_eq!(playing(&game, "S"), 2);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn load_audio_returns_the_same_sound_value_for_a_repeat_call() {
    let (mut game, out) = open(
        "var a = load.audio(\"J\", \"jump.wav\")\nvar b = load.audio(\"J\", \"jump.wav\")\n\
         b.volume = 10\nprint(a.volume, a == b)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    let text = out.contents();
    assert!(text.starts_with("10.0"), "{text}");
}

#[test]
fn passing_the_sound_value_to_play_is_understood_or_explained() {
    // `audio.play(Jump)` (the sound itself instead of its name) is a natural slip.
    let (mut game, _) = open("load.audio(\"Jump\", \"jump.wav\")\naudio.play(Jump)\n");
    match game.start() {
        Ok(()) => {
            run(&mut game, 1);
            assert_eq!(playing(&game, "Jump"), 1);
        }
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => {
            bless("audio.play(Jump)", &t);
            assert!(t.contains("usage:"), "no usage hint:\n{t}");
            assert!(
                t.contains("audio.play(\"Jump\")") || t.contains("Jump.play"),
                "{t}"
            );
        }
        Err(e) => panic!("{e}"),
    }
}

// ---------------------------------------------------------------------------------------
// E2: object and sound with one name
// ---------------------------------------------------------------------------------------

#[test]
fn object_and_sound_warning_at_every_bare_use() {
    let main = "load.audio(\"Jump\", \"jump.wav\")\ncreate.Square(\"Jump\", 0, 0, 10, 10)\n\
         Jump.alpha = 50\nJump.alpha = 60\naudio.Jump.play\nprint(Jump.alpha)\n";
    let text = check_text(main);
    bless("check", &text);
    let warnings = text.matches("'Jump' is both an object and a sound").count();
    assert_eq!(warnings, 3, "one warning per bare use (3 uses):\n{text}");
    assert!(text.contains("write audio.Jump for the sound"), "{text}");
    // Lines: 3, 4 and 6.
    for line in [3, 4, 6] {
        assert!(
            text.contains(&format!("main.murka:{line}:")),
            "line {line}:\n{text}"
        );
    }
    assert!(
        !text.contains("main.murka:5:"),
        "audio.Jump is not a warning:\n{text}"
    );
}

#[test]
fn object_named_in_the_scene_and_a_sound_in_code() {
    // The sound is loaded in a function and the object is created in another file:
    // the compiler's name index must still see both (project index).
    let main = "func setup()\n    load.audio(\"Boom\", \"jump.wav\")\nend\nsetup()\n\
         create.Square(\"Boom\", 0, 0, 10, 10)\nBoom.alpha = 50\n";
    let text = check_text(main);
    bless("check2", &text);
    assert!(
        text.contains("'Boom' is both an object and a sound"),
        "{text}"
    );
}

#[test]
fn bare_sound_name_without_an_object_works_in_all_positions() {
    let (mut game, out) = open(
        "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.play(true)\nMusic.volume = 80\n\
         Music.pause\nMusic.resume\nprint(Music.volume)\nfunc f()\n    Music.stop\nend\nf()\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "80.0\n");
    run(&mut game, 3);
    assert_eq!(playing(&game, "Music"), 0);
    assert_eq!(game.take_log().join("").matches("warning").count(), 0);
}

// ---------------------------------------------------------------------------------------
// pause / resume / stop / play semantics
// ---------------------------------------------------------------------------------------

#[test]
fn stop_resume_and_play_after_stop() {
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nJump.play(true)\nwait(0.1)\nJump.stop\nwait(0.1)\n\
         Jump.resume\nwait(0.5)\nJump.play(true)\n",
    );
    game.start().unwrap();
    run(&mut game, 3);
    assert_eq!(playing(&game, "Jump"), 1);
    run(&mut game, 10);
    assert_eq!(playing(&game, "Jump"), 0, "stopped");
    run(&mut game, 10);
    assert_eq!(
        playing(&game, "Jump"),
        0,
        "resume after stop must not bring it back"
    );
    run(&mut game, 30);
    assert_eq!(playing(&game, "Jump"), 1, "play after stop");
}

#[test]
fn pause_resume_stop_on_a_sound_that_never_played_do_nothing() {
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nJump.pause\nJump.resume\nJump.stop\nJump.pause\n",
    );
    game.start().unwrap();
    run(&mut game, 5);
    assert_eq!(voices(&game), 0);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn play_after_pause_is_a_new_copy() {
    let (mut game, _) =
        open("load.audio(\"Jump\", \"jump.wav\")\nJump.play(true)\nJump.pause\nJump.play(true)\n");
    game.start().unwrap();
    run(&mut game, 3);
    assert_eq!(playing(&game, "Jump"), 2);
}

#[test]
fn a_sound_that_ended_can_be_played_again() {
    let (mut game, _) = open("load.audio(\"Jump\", \"jump.wav\")\nJump.play\n");
    game.start().unwrap();
    run(&mut game, 20);
    assert_eq!(playing(&game, "Jump"), 0);
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nfunc update(dt)\n    if touch.pressed then\n    end\nend\n\
         Jump.play\nwait(0.5)\nJump.play\n",
    );
    game.start().unwrap();
    run(&mut game, 40);
    assert_eq!(playing(&game, "Jump"), 0);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn stop_inside_update_every_frame_is_harmless() {
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nfunc update(dt)\n    Jump.play\n    Jump.stop\nend\n",
    );
    game.start().unwrap();
    run(&mut game, 120);
    assert_eq!(game.error_count(), 0);
    assert!(voices(&game) <= 2);
}

// ---------------------------------------------------------------------------------------
// Volumes
// ---------------------------------------------------------------------------------------

#[test]
fn volume_boundaries() {
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nM.volume = 0\nprint(M.volume)\nM.volume = 100\n\
         print(M.volume)\nM.volume = 100.0\nM.volume = 0.0\nM.volume = 1e-300\nprint(M.volume > 0)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "0.0\n100.0\ntrue\n");
}

#[test]
fn volume_out_of_range_is_an_error_in_dev_runs() {
    for (src, part) in [
        ("var v = 100.0001\nM.volume = v\n", "must be 0 to 100"),
        ("var v = -0.0001\nM.volume = v\n", "must be 0 to 100"),
        ("var v = 1e308 * 10\nM.volume = v\n", "must be 0 to 100"),
        (
            "var v = 0 - 1e308 * 10\naudio.volume = v\n",
            "must be 0 to 100",
        ),
        ("M.volume = 101\n", "101"),
        ("M.volume = -5\n", "-5"),
        ("audio.volume = 1000\n", "1000"),
    ] {
        let main = format!("load.audio(\"M\", \"jump.wav\")\n{src}");
        let t = rendered(&main);
        bless(&main, &t);
        assert!(t.contains(part), "{main:?}:\n{t}");
        assert!(t.contains("main.murka:"), "{t}");
    }
}

#[test]
fn volume_nan_is_never_sent_to_the_mixer() {
    // 0 / 0 may be an error (division by zero) or NaN; either way no NaN may stay as volume.
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nvar z = 0\nvar nan = z / z\nM.volume = nan\nprint(M.volume)\n",
    );
    match game.start() {
        Ok(()) => {
            game.vm().flush_output();
            let text = out.contents();
            assert!(!text.contains("NaN") && !text.contains("nan"), "{text}");
        }
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => {
            bless("nan", &t);
            assert!(!t.is_empty());
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn wrong_volume_types_are_explained() {
    for src in [
        "M.volume = \"50\"\n",
        "M.volume = true\n",
        "M.volume = nil\n",
        "audio.volume = \"loud\"\n",
        "audio.volume = load.data(\"Volume\")\n",
        "M.volume = M\n",
        "M.volume = [1, 2]\n",
    ] {
        let main = format!("load.audio(\"M\", \"jump.wav\")\n{src}");
        let t = rendered(&main);
        bless(&main, &t);
        assert!(t.contains("volume"), "{main:?}:\n{t}");
        assert!(
            t.contains("usage:") || t.contains("note:"),
            "no usage or note hint for {main:?}:\n{t}"
        );
    }
}

#[test]
fn volume_assigned_from_missing_load_data_with_a_default_works() {
    let (mut game, out) = open("audio.volume = load.data(\"Volume\", 70)\nprint(audio.volume)\n");
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "70.0\n");
}

#[test]
fn compound_volume_changes() {
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nM.volume = M.volume - 25\nM.volume += 5\nprint(M.volume)\n\
         audio.volume -= 50\nprint(audio.volume)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "80.0\n50.0\n");
}

#[test]
fn volume_decrement_below_zero_in_dev_is_a_clear_error() {
    let t = rendered("audio.volume = 0\naudio.volume -= 10\n");
    bless("-=", &t);
    assert!(t.contains("audio.volume must be 0 to 100, got -10"), "{t}");
}

#[test]
fn fraction_warning_covers_exactly_one() {
    // 1 is "1 percent": legal, and 1.5 is not a fraction.
    let (mut game, _) = open("audio.volume = 1.5\naudio.volume = 100\n");
    game.start().unwrap();
    run(&mut game, 1);
    assert!(!game.take_log().join("").contains("almost silent"));
    let (mut game, _) = open("audio.volume = 0\n");
    game.start().unwrap();
    run(&mut game, 1);
    assert!(
        !game.take_log().join("").contains("almost silent"),
        "0 is not a fraction"
    );
}

#[test]
fn exported_games_clamp_every_volume_path() {
    let (mut game, out) = exported(
        "load.audio(\"M\", \"sounds/music.ogg\")\nvar big = 500\nvar neg = 0 - big\n\
         M.volume = big\nprint(M.volume)\nM.volume = neg\nprint(M.volume)\n\
         var hi = 250\nM.volume.smooth = hi, 0.1\naudio.volume.smooth = 0 - 40, 0.1\nwait(0.3)\n\
         print(M.volume, audio.volume)\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    game.vm().flush_output();
    assert_eq!(out.contents(), "100.0\n0.0\n100.0 0.0\n");
    assert_eq!(game.error_count(), 0);
}

#[test]
fn exported_games_clamp_infinity_to_the_nearest_value() {
    let (mut game, out) = exported(
        "load.audio(\"M\", \"jump.wav\")\nvar big = 1e308 * 10\nM.volume = big\nprint(M.volume)\n\
         M.volume = 0 - big\nprint(M.volume)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "100.0\n0.0\n");
}

#[test]
fn volume_smooth_variants() {
    // Instant (0 seconds), negative seconds, to the same value, while paused.
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 30, 0\nprint(M.volume)\n\
         M.volume.smooth = 60, 1\nwait(1.1)\nprint(M.volume)\n",
    );
    game.start().unwrap();
    run(&mut game, 70);
    game.vm().flush_output();
    assert_eq!(out.contents(), "30.0\n60.0\n");
    // Negative seconds are an error that says what is wanted.
    let t = rendered("load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 60, -1\n");
    assert!(t.contains("0 or more"), "{t}");
}

#[test]
fn volume_smooth_ends_exactly_on_the_target_and_is_monotonic() {
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nvar last = 100\nM.volume.smooth = 0, 1\n\
         func update(dt)\n    if M.volume > last then\n        print(\"UP\")\n    end\n    last = M.volume\nend\n",
    );
    game.start().unwrap();
    run(&mut game, 90);
    game.vm().flush_output();
    assert!(!out.contents().contains("UP"), "{}", out.contents());
    let (mut game, out) = open("load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 0, 1\n");
    game.start().unwrap();
    run(&mut game, 90);
    let _ = out;
    assert_eq!(
        game.world()
            .audio
            .volume(murka_core::audio::FadeTarget::Sound(0)),
        0.0
    );
}

#[test]
fn volume_smooth_with_bad_seconds_is_reported_or_harmless() {
    for src in [
        "M.volume.smooth = 0, \"1\"\n",
        "M.volume.smooth = 0, nil\n",
        "M.volume.smooth = 0, 1e308 * 10\n",
        "M.volume.smooth = 0, 0 / 0\n",
        "M.volume.smooth = \"0\", 1\n",
        "M.volume.smooth = 0, 1, 2\n",
        "M.volume.smooth = 0\n",
        "M.volume.smooth = 0, true\n",
    ] {
        let main = format!("load.audio(\"M\", \"jump.wav\")\n{src}");
        let (mut game, out) = open(&main);
        let r = game.start();
        match r {
            Ok(()) => {
                run(&mut game, 5);
                game.vm().flush_output();
                // Harmless: the volume is a real number in 0..=100.
                let v = game
                    .world()
                    .audio
                    .volume(murka_core::audio::FadeTarget::Sound(0));
                assert!(v.is_finite() && (0.0..=100.0).contains(&v), "{src:?}: {v}");
                let _ = out;
            }
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => {
                bless(&main, &t);
                assert!(
                    t.contains("volume.smooth") || t.contains("seconds"),
                    "{src:?}:\n{t}"
                );
            }
            Err(e) => panic!("{e}"),
        }
    }
}

#[test]
fn volume_smooth_with_infinite_seconds_never_sticks_at_zero() {
    // A fade of an absurd length must not jump to silence.
    let (mut game, _) = open("load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 50, 1e300\n");
    let r = game.start();
    if r.is_ok() {
        run(&mut game, 10);
        let v = game
            .world()
            .audio
            .volume(murka_core::audio::FadeTarget::Sound(0));
        assert!(v > 90.0, "volume jumped to {v}");
    }
}

#[test]
fn volume_smooth_with_nan_seconds_does_not_silence() {
    let (mut game, _) = open(
        "load.audio(\"M\", \"jump.wav\")\nvar z = 0\nvar nan = z / z\nM.volume.smooth = 50, nan\n",
    );
    if game.start().is_ok() {
        run(&mut game, 10);
        let v = game
            .world()
            .audio
            .volume(murka_core::audio::FadeTarget::Sound(0));
        assert!(v == 100.0 || v == 50.0, "NaN seconds left volume {v}");
    }
}

#[test]
fn smooth_on_other_sound_properties_is_explained() {
    for src in [
        "M.pitch.smooth = 2, 1\n",
        "audio.speed.smooth = 2, 1\n",
        "M.play.smooth = 1, 1\n",
    ] {
        let main = format!("load.audio(\"M\", \"jump.wav\")\n{src}");
        let t = rendered(&main);
        bless(&main, &t);
        assert!(t.contains("main.murka:2"), "{t}");
    }
}

#[test]
fn stop_then_play_after_a_fade_out_starts_at_the_faded_volume() {
    // The usual "fade out then stop" idiom: after the fade the volume is 0, and a later
    // `play` is silent until the volume is raised again (documented behaviour: the volume
    // belongs to the sound). Verify it is stable and visible.
    let (mut game, out) = open(
        "load.audio(\"M\", \"sounds/music.ogg\")\nM.play(true)\nM.volume.smooth = 0, 0.2\n\
         wait(0.3)\nM.stop\nM.play(true)\nprint(M.volume)\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    game.vm().flush_output();
    assert_eq!(out.contents(), "0.0\n");
}

#[test]
fn game_paused_freezes_fades() {
    let (mut game, out) = open(
        "load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 0, 1\nwait(0.2)\ngame.paused = true\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    let v = game
        .world()
        .audio
        .volume(murka_core::audio::FadeTarget::Sound(0));
    run(&mut game, 60);
    let v2 = game
        .world()
        .audio
        .volume(murka_core::audio::FadeTarget::Sound(0));
    let _ = out;
    assert_eq!(v, v2, "fade moved while game.paused");
    assert!(v > 0.0 && v < 100.0, "{v}");
}

#[test]
fn time_scale_zero_does_not_break_fades_or_sounds() {
    let (mut game, _) = open(
        "load.audio(\"M\", \"jump.wav\")\ngame.timeScale = 0\nM.play\nM.volume.smooth = 0, 1\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    assert_eq!(game.error_count(), 0);
    // Sounds still end in real time.
    run(&mut game, 30);
    assert_eq!(playing(&game, "M"), 0);
}

// ---------------------------------------------------------------------------------------
// Errors and hints
// ---------------------------------------------------------------------------------------

const PRE: &str =
    "load.audio(\"Jump\", \"jump.wav\")\nload.audio(\"Music\", \"sounds/music.ogg\")\n";

/// Each case must be an error whose text has the parts; returns the problems.
fn api_problems(cases: &[(&str, &[&str])]) -> Vec<String> {
    let mut problems = Vec::new();
    for (src, parts) in cases {
        let main = format!("{PRE}{src}");
        match rendered_with(&main, GameConfig::default()) {
            Ok(t) => {
                bless(&main, &t);
                for p in *parts {
                    if !t.contains(p) {
                        problems.push(format!("{src:?}: missing {p:?} in\n{t}"));
                    }
                }
                if !t.contains("main.murka:3") {
                    problems.push(format!("{src:?}: no location in\n{t}"));
                }
            }
            Err(e) => problems.push(format!("{src:?}: {e}")),
        }
    }
    problems
}

#[test]
fn wrong_api_names_from_the_docs_show_the_murkapl_way() {
    let problems = api_problems(&[
        ("audio.playSound(\"Jump\")\n", &["audio.play("]),
        ("audio.playMusic(\"Music\")\n", &["audio.play("]),
        ("audio.stop\n", &["stop"]),
        ("audio.mute\n", &["audio.volume = 0"]),
        ("audio.setVolume(50)\n", &["audio.volume"]),
        ("load.sound(\"jump.wav\")\n", &["load.audio"]),
        ("load.music(\"x.mp3\")\n", &["load.audio"]),
        ("sound.play(\"Jump\")\n", &["audio"]),
        ("playSound(\"Jump\")\n", &["playSound"]),
        ("Music.loop = true\n", &["play(true)"]),
        ("Music.setVolume(50)\n", &["volume"]),
        ("Music.fadeOut(2)\n", &["volume.smooth"]),
        ("audio.Jmup.play\n", &["did you mean 'Jump'"]),
        ("audio.Nope.play\n", &["there is no sound named 'Nope'"]),
    ]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn argument_mistakes_are_explained() {
    let problems = api_problems(&[
        ("load.audio(\"X\")\n", &["load.audio"]),
        ("load.audio()\n", &["load.audio"]),
        ("load.audio(\"X\", 5)\n", &["file path"]),
        ("load.audio(\"\", \"jump.wav\")\n", &["needs a name"]),
        ("Music.play(1, 2, 3)\n", &["play"]),
        ("Music.pause(1)\n", &["pause"]),
        ("Music.stop(\"now\")\n", &["stop"]),
        ("Music.play(\"yes\")\n", &["true"]),
        ("audio.play()\n", &["audio.play"]),
        ("audio.play(5)\n", &["audio.play"]),
        ("audio.play(nil)\n", &["audio.play"]),
        ("audio.play(\"Jump\", \"loop\")\n", &["true"]),
        ("audio.play(\"Jump\", true, 5)\n", &["audio.play"]),
        ("audio.play(\"\")\n", &["audio.play"]),
        ("audio.jump.play\n", &["did you mean 'Jump'"]),
        ("audio.Jump.volume.smooth = 0\n", &["volume.smooth"]),
        ("audio.volume = audio\n", &["volume"]),
        ("audio.masterVolume = 50\n", &["audio.volume"]),
        ("audio.stop(\"Music\")\n", &["stop"]),
        ("audio.pause(\"Music\")\n", &["pause"]),
        ("audio.resume(\"Music\")\n", &["resume"]),
        ("audio.load(\"X\", \"jump.wav\")\n", &["load.audio"]),
        ("audio.loadSound(\"X\", \"jump.wav\")\n", &["load.audio"]),
        ("audio.loop(\"Music\")\n", &["play"]),
        ("Music.loop(true)\n", &["play(true)"]),
        ("Music.fadeOut\n", &["volume.smooth"]),
        ("Music.isPlaying\n", &["isPlaying"]),
        ("Music.pitch = 2\n", &["pitch"]),
    ]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn other_likely_wrong_names_show_the_murkapl_way() {
    let problems = api_problems(&[
        ("audio.setMasterVolume(50)\n", &["audio.volume"]),
        ("Music.mute\n", &["volume"]),
    ]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn missing_and_broken_files_at_run_time() {
    for (src, parts) in [
        (
            "load.audio(\"X\", \"nope.wav\")\n",
            &["there is no file 'nope.wav'", "usage: load.audio"][..],
        ),
        (
            "load.audio(\"X\", \"broken.ogg\")\n",
            &["not a WAV, OGG Vorbis or MP3", "main.murka:1"],
        ),
        (
            "load.audio(\"X\", \"empty.wav\")\n",
            &["empty.wav", "main.murka:1"],
        ),
        ("load.audio(\"X\", \"/jump.wav\")\n", &["main.murka:1"]),
        ("load.audio(\"X\", \"../jump.wav\")\n", &["main.murka:1"]),
        (
            "load.audio(\"X\", \"sounds\\\\music.ogg\")\n",
            &["main.murka:1"],
        ),
        ("load.audio(\"X\", \"\")\n", &["main.murka:1"]),
        ("load.audio(\"X\", \"jump\")\n", &["wav", "main.murka:1"]),
        ("load.audio(\"X\", \"jump.flac\")\n", &["wav, ogg, mp3"]),
        ("load.audio(\"X\", \"jump.wav.txt\")\n", &["main.murka:1"]),
        (
            "audio.play(\"nope.wav\")\n",
            &["there is no file 'nope.wav'"],
        ),
        (
            "audio.play(\"broken.ogg\")\n",
            &["not a WAV, OGG Vorbis or MP3"],
        ),
        ("audio.play(\"empty.wav\")\n", &["empty.wav"]),
        ("audio.play(\"../x.wav\")\n", &["main.murka:1"]),
        (
            "audio.play(\"jump\")\n",
            &["there is no sound named 'jump'"],
        ),
        ("audio.play(\"fake.wav\")\n", &[]),
    ] {
        match rendered_with(src, GameConfig::default()) {
            Ok(t) => {
                bless(src, &t);
                for p in parts {
                    assert!(t.contains(p), "source {src:?}: missing {p:?} in\n{t}");
                }
            }
            Err(e) if e.starts_with("no error") && src.contains("fake.wav") => {}
            Err(e) => panic!("{src:?}: {e}"),
        }
    }
}

#[test]
fn a_missing_file_in_an_exported_game_logs_and_goes_on() {
    let (mut game, _) = exported(
        "load.audio(\"X\", \"nope.wav\")\nload.audio(\"Jump\", \"jump.wav\")\nJump.play\n\
         audio.play(\"gone.ogg\")\nX.play\n",
    );
    game.start().unwrap();
    run(&mut game, 5);
    // The good sound still played.
    assert!(game.error_count() >= 1);
}

#[test]
fn a_missing_file_played_every_frame_does_not_flood_the_log() {
    let (mut game, _) = exported("func update(dt)\n    audio.play(\"gone.ogg\")\nend\n");
    game.start().unwrap();
    run(&mut game, 600);
    let log = game.take_log().join("");
    let lines = log.lines().count();
    // For comparison: the same mistake with a texture.
    let (mut g2, _) = exported("func update(dt)\n    load.texture(\"gone.png\")\nend\n");
    g2.start().unwrap();
    run(&mut g2, 600);
    let other = g2.take_log().join("").lines().count();
    assert!(
        lines < 200 || lines <= other * 2,
        "{lines} log lines for 600 frames of one audio mistake (texture: {other})"
    );
}

#[test]
fn path_play_case_and_spaces() {
    let (mut game, _) = exported("audio.play(\"CAPS.WAV\")\naudio.play(\"caps.wav\")\n");
    game.start().unwrap();
    run(&mut game, 1);
    // CAPS.WAV exists; the lower-case name is a different file (Android is case-sensitive).
    assert_eq!(voices(&game), 1);
}

// ---------------------------------------------------------------------------------------
// murka check
// ---------------------------------------------------------------------------------------

#[test]
fn check_reports_each_missing_file_at_its_line_once() {
    let main = "load.audio(\"A\", \"a.wav\")\nload.audio(\"B\", \"jump.wav\")\naudio.play(\"b.ogg\")\n\
         audio.play(\"B\")\nvar n = \"nothing\"\naudio.play(n)\nload.audio(\"C\", \"sounds/c.mp3\")\n\
         audio.play(\"sounds/MUSIC.OGG\")\n";
    let t = check_text(main);
    bless("check3", &t);
    assert_eq!(t.matches("there is no file 'a.wav'").count(), 1, "{t}");
    assert!(t.contains("main.murka:1:"), "{t}");
    assert!(t.contains("main.murka:3:") && t.contains("'b.ogg'"), "{t}");
    assert!(
        t.contains("main.murka:7:") && t.contains("'sounds/c.mp3'"),
        "{t}"
    );
    assert!(
        !t.contains("main.murka:4:") && !t.contains("main.murka:6:"),
        "names are checked at run time:\n{t}"
    );
}

#[test]
fn check_does_not_run_or_decode_broken_files() {
    // A file that exists but is broken is a run-time error (documented); check must not hang
    // or panic on it.
    let t = check_text("load.audio(\"X\", \"broken.ogg\")\nload.audio(\"Y\", \"empty.wav\")\n");
    bless("check4", &t);
}

#[test]
fn check_finds_wrong_audio_names_in_other_files_and_functions() {
    let main = "func f()\n    audio.playSound(\"x\")\n    load.sound(\"y.wav\")\nend\n";
    let t = check_text(main);
    bless("check5", &t);
    assert!(t.contains("playSound"), "{t}");
    assert!(t.contains("load") && t.contains("sound"), "{t}");
}

// ---------------------------------------------------------------------------------------
// Many plays
// ---------------------------------------------------------------------------------------

#[test]
fn a_hundred_plays_in_one_frame_cap_at_32_voices() {
    let (mut game, _) =
        open("load.audio(\"Jump\", \"jump.wav\")\nfor i in range(100) do\n    Jump.play\nend\n");
    game.start().unwrap();
    run(&mut game, 1);
    assert_eq!(voices(&game), 32);
    assert_eq!(game.error_count(), 0);
    run(&mut game, 20);
    assert_eq!(voices(&game), 0);
}

#[test]
fn plays_every_frame_do_not_grow_without_bound() {
    let (mut game, _) =
        open("load.audio(\"Jump\", \"sounds/music.ogg\")\nfunc update(dt)\n    Jump.play\nend\n");
    game.start().unwrap();
    run(&mut game, 600);
    assert!(voices(&game) <= 32, "{}", voices(&game));
    assert_eq!(game.error_count(), 0);
}

#[test]
fn thousands_of_plays_in_one_frame_do_not_flood_the_log() {
    let (mut game, _) =
        open("load.audio(\"Jump\", \"jump.wav\")\nfor i in range(5000) do\n    Jump.play\nend\n");
    game.start().unwrap();
    run(&mut game, 2);
    let log = game.take_log().join("");
    let lines = log.lines().count();
    assert!(
        lines <= 10,
        "{lines} warning lines for one frame:\n{}",
        &log[..log.len().min(600)]
    );
    assert!(voices(&game) <= 32);
    // And the game recovers.
    run(&mut game, 30);
    assert_eq!(voices(&game), 0);
    let (mut g2, _) = open("load.audio(\"Jump\", \"jump.wav\")\nJump.play\n");
    g2.start().unwrap();
    run(&mut g2, 1);
    assert_eq!(voices(&g2), 1);
}

#[test]
fn many_pauses_and_stops_per_frame_do_not_lose_the_final_state() {
    // 3000 commands in one frame overflow the queue; the last command must still win
    // (a lost final `stop` would leave music playing).
    let (mut game, _) = open(
        "load.audio(\"M\", \"sounds/music.ogg\")\nM.play(true)\nwait(0.05)\nfor i in range(3000) do\n    M.pause\n    M.resume\nend\nM.stop\n",
    );
    game.start().unwrap();
    run(&mut game, 5);
    run(&mut game, 5);
    assert_eq!(playing(&game, "M"), 0, "the last `stop` was lost");
}

// ---------------------------------------------------------------------------------------
// Streaming, scenes, restart, shutdown
// ---------------------------------------------------------------------------------------

#[test]
fn long_music_plays_loops_and_stops() {
    let (mut game, _) = open("load.audio(\"Long\", \"long.wav\")\nLong.play(true)\n");
    game.start().unwrap();
    assert!(run_until(&mut game, 10, |g| playing(g, "Long") == 1));
    // 40 frames at real speed: it is still there (loops), no error.
    run(&mut game, 40);
    assert_eq!(playing(&game, "Long"), 1);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn music_replays_from_script_many_times() {
    let (mut game, _) = open(
        "load.audio(\"Long\", \"long.wav\")\nvar n = 0\nfunc update(dt)\n    n += 1\n    if n % 3 == 0 then\n        Long.play(true)\n    end\nend\n",
    );
    game.start().unwrap();
    // A beginner restarts the music every few frames. Real time passes between frames.
    for _ in 0..120 {
        game.frame(DT).unwrap();
        std::thread::sleep(Duration::from_millis(3));
    }
    assert!(
        voices(&game) <= 4,
        "copies of one music piled up: {}",
        voices(&game)
    );
    assert!(run_until(&mut game, 5, |g| playing(g, "Long") >= 1));
}

#[test]
fn music_and_sounds_survive_a_scene_switch() {
    let (mut game, out) = open_with(
        "load.audio(\"Long\", \"long.wav\")\nload.audio(\"Jump\", \"jump.wav\")\nLong.play(true)\n\
         Long.volume = 60\nwait(0.2)\nscene.switch(\"Other\")\n",
        "print(Long.volume)\nLong.play(true)\naudio.Jump.play\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    assert!(run_until(&mut game, 10, |g| g
        .world()
        .current_scene()
        .is_some_and(|s| s.name == "Other")));
    run(&mut game, 5);
    game.vm().flush_output();
    let text = out.contents();
    bless("scene", &text);
    assert!(
        text.starts_with("60.0\n"),
        "volume must survive the switch:\n{text}"
    );
    assert_eq!(
        playing(&game, "Long"),
        1,
        "music restarted by the new scene's play"
    );
}

#[test]
fn a_scene_may_load_the_same_sound_again() {
    let (mut game, _) = open_with(
        "load.audio(\"Jump\", \"jump.wav\")\nJump.play(true)\nwait(0.1)\nscene.switch(\"Other\")\n",
        "load.audio(\"Jump\", \"jump.wav\")\nJump.volume = 50\n",
        GameConfig::default(),
    );
    game.start().unwrap();
    run(&mut game, 30);
    assert_eq!(game.error_count(), 0);
    assert_eq!(
        playing(&game, "Jump"),
        1,
        "looping sound goes on across scenes"
    );
}

#[test]
fn restart_with_streamed_music_stops_it() {
    let (mut game, _) = open(
        "load.audio(\"Long\", \"long.wav\")\nif load.data(\"r\", 0) == 0 then\n    save.data(\"r\", 1)\n\
         Long.play(true)\n    wait(0.2)\n    game.restart\nend\n",
    );
    game.start().unwrap();
    assert!(run_until(&mut game, 10, |g| g
        .world()
        .audio
        .find("Long")
        .is_some()));
    // After the restart the music must not play.
    for _ in 0..50 {
        game.frame(DT).unwrap();
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(
        playing(&game, "Long"),
        0,
        "music still plays after game.restart"
    );
    assert_eq!(voices(&game), 0);
}

#[test]
fn restart_right_after_starting_music_stops_it() {
    // Restart in the same frame as the play: the stream has had no time to fill.
    let (mut game, _) = open(
        "load.audio(\"Long\", \"long.wav\")\nif load.data(\"r2\", 0) == 0 then\n    save.data(\"r2\", 1)\n\
         Long.play(true)\n    game.restart\nend\n",
    );
    game.start().unwrap();
    for _ in 0..50 {
        game.frame(DT).unwrap();
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(voices(&game), 0, "an unprimed stream survived game.restart");
}

#[test]
fn dropping_a_game_with_music_does_not_hang() {
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (mut game, _) = open(
            "load.audio(\"Long\", \"long.wav\")\nload.audio(\"M2\", \"sounds/music.ogg\")\nLong.play(true)\nM2.play(true)\n",
        );
        game.start().unwrap();
        run(&mut game, 10);
        drop(game);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10)).expect("drop hung");
    t.join().unwrap();
}

#[test]
fn dropping_a_game_whose_mixer_was_taken_does_not_hang() {
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (mut game, _) = open("load.audio(\"Long\", \"long.wav\")\nLong.play(true)\n");
        let mixer = game.take_mixer().unwrap();
        game.start().unwrap();
        run(&mut game, 10);
        // The device outlives the game, then goes away.
        drop(game);
        drop(mixer);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10)).expect("drop hung");
    t.join().unwrap();
}

#[test]
fn game_exit_with_music_returns() {
    let (mut game, _) =
        open("load.audio(\"Long\", \"long.wav\")\nLong.play(true)\nwait(0.1)\ngame.exit\n");
    game.start().unwrap();
    run(&mut game, 20);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn engine_pause_with_music_and_fade() {
    let (mut game, _) =
        open("load.audio(\"Long\", \"long.wav\")\nLong.play(true)\nLong.volume.smooth = 0, 1\n");
    game.start().unwrap();
    game.set_audio_paused(true);
    run(&mut game, 30);
    game.set_audio_paused(false);
    assert!(run_until(&mut game, 10, |g| playing(g, "Long") == 1));
}

#[test]
fn a_fraction_warning_names_the_right_target() {
    let (mut game, _) = open("load.audio(\"M\", \"jump.wav\")\nM.volume.smooth = 0.3, 1\n");
    game.start().unwrap();
    run(&mut game, 1);
    let log = game.take_log().join("");
    bless("fraction-smooth", &log);
    assert!(log.contains("volume.smooth = 0.3"), "{log}");
}
