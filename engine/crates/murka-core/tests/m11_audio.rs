//! M11: sounds from scripts (`docs/engine-api.md` §2.4, §13): `load.audio`, `audio.play`,
//! named sounds (`audio.Jump`, bare `Jump`), `pause/stop/resume/play/volume`,
//! `volume.smooth`, `audio.volume`, range errors and error hints. The game renders its mixer
//! into a null output (no device), so sounds start and end in game time.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m11_audio -- --nocapture` prints the
//! actual error texts.

use murka_core::{Game, GameConfig, GameError, MemoryVfs, check_project};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../murka-audio/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn vfs(main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        // 0.1 s
        .with_file("jump.wav", fixture("tone_mono.wav"))
        .unwrap()
        .with_file("sounds/music.ogg", fixture("tone.ogg"))
        .unwrap()
        .with_file("coin.mp3", fixture("tone.mp3"))
        .unwrap()
        .with_file("broken.ogg", fixture("broken.ogg"))
        .unwrap()
}

fn open_with(main: &str, config: GameConfig) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(vfs(main)), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn open(main: &str) -> (Game, BufferSink) {
    open_with(main, GameConfig::default())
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

/// The first error that stops the game (compile or runtime), rendered.
fn rendered(main: &str) -> String {
    let (mut game, _) = open(main);
    let mut result = game.start();
    for _ in 0..3 {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => text,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("expected an error for {main:?}"),
    }
}

/// Each case: the source and texts the error must contain. Hints stay short.
fn check_errors(cases: &[(&str, &[&str])]) {
    let bless = std::env::var_os("MURKA_BLESS").is_some();
    let mut failed = Vec::new();
    for (src, parts) in cases {
        let got = rendered(src);
        if bless {
            println!("---- {src:?}\n{got}");
        }
        for part in *parts {
            if !got.contains(part) {
                failed.push(format!("source {src:?}: missing {part:?} in\n{got}"));
            }
        }
        let hints = got
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                t.starts_with("usage:") || t.starts_with("example:") || t.starts_with("note:")
            })
            .count();
        if hints > 6 {
            failed.push(format!("source {src:?}: {hints} hint lines\n{got}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn load_and_play_by_name() {
    let (mut game, out) = open(
        "var s = load.audio(\"Jump\", \"jump.wav\")\nprint(s)\naudio.play(\"Jump\")\n\
         print(audio.Jump, Jump)\n",
    );
    game.start().unwrap();
    run(&mut game, 1);
    game.vm().flush_output();
    assert_eq!(
        out.contents(),
        "<Sound \"Jump\">\n<Sound \"Jump\"> <Sound \"Jump\">\n"
    );
    assert_eq!(playing(&game, "Jump"), 1);
    // 0.1 s long: over after a few frames.
    run(&mut game, 10);
    assert_eq!(playing(&game, "Jump"), 0);
    assert_eq!(game.error_count(), 0);
}

#[test]
fn copies_overlap_and_methods_act_on_all_of_them() {
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nJump.play(true)\naudio.play(\"Jump\", true)\n\
         wait(0.3)\nJump.stop\n",
    );
    game.start().unwrap();
    run(&mut game, 10);
    assert_eq!(playing(&game, "Jump"), 2);
    run(&mut game, 20);
    assert_eq!(playing(&game, "Jump"), 0);
}

#[test]
fn paused_sounds_resume() {
    let (mut game, _) =
        open("load.audio(\"Jump\", \"jump.wav\")\nJump.play\nJump.pause\nwait(1)\nJump.resume\n");
    game.start().unwrap();
    run(&mut game, 50);
    // Paused for a second: still there.
    assert_eq!(playing(&game, "Jump"), 1);
    run(&mut game, 20);
    assert_eq!(playing(&game, "Jump"), 0);
}

#[test]
fn sounds_play_by_path() {
    // Played by path (loaded on first use): a looping OGG and a 0.5 s MP3.
    let (mut game, _) = open("audio.play(\"sounds/music.ogg\", true)\naudio.play(\"coin.mp3\")\n");
    game.start().unwrap();
    run(&mut game, 1);
    assert_eq!(game.world().audio.voice_count(), 2);
    run(&mut game, 60);
    // The MP3 (0.5 s) ended, the looping OGG goes on.
    assert_eq!(game.world().audio.voice_count(), 1);
}

#[test]
fn volumes_are_percent() {
    let (mut game, out) = open(
        "load.audio(\"Music\", \"sounds/music.ogg\")\nprint(Music.volume, audio.volume)\n\
         Music.volume = 80\naudio.volume = 25\nprint(Music.volume, audio.Music.volume, audio.volume)\n",
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "100.0 100.0\n80.0 80.0 25.0\n");
}

#[test]
fn volume_changes_smoothly() {
    let (mut game, out) = open(
        "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.play(true)\n\
         Music.volume.smooth = 0, 1\naudio.volume.smooth = 50, 0.5\n\
         wait(0.5)\nprint(math.round(audio.volume))\nwait(0.6)\nprint(Music.volume)\n",
    );
    game.start().unwrap();
    run(&mut game, 80);
    game.vm().flush_output();
    assert_eq!(out.contents(), "50\n0.0\n");
    // A set volume stops the fade.
    let (mut game, out) = open(
        "audio.volume.smooth = 0, 1\nwait(0.2)\naudio.volume = 70\nwait(1)\nprint(audio.volume)\n",
    );
    game.start().unwrap();
    run(&mut game, 80);
    game.vm().flush_output();
    assert_eq!(out.contents(), "70.0\n");
}

#[test]
fn a_fraction_volume_gets_a_warning() {
    let (mut game, _) = open(
        "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.volume = 0.5\naudio.volume = 0.3\n",
    );
    game.start().unwrap();
    run(&mut game, 1);
    let log = game.take_log().join("");
    assert!(
        log.contains("warning: volume = 0.5 is 0.5 percent, almost silent"),
        "{log}"
    );
    assert!(log.contains("write 50 for 0.5 of full"), "{log}");
    // Once per game.
    assert_eq!(log.matches("almost silent").count(), 1, "{log}");
}

#[test]
fn exported_games_clamp_volumes() {
    let config = GameConfig {
        stop_on_error: false,
        ..GameConfig::default()
    };
    let (mut game, out) = open_with(
        "load.audio(\"Music\", \"sounds/music.ogg\")\nvar v = 500\nMusic.volume = v\n\
         audio.volume = -v\nprint(Music.volume, audio.volume)\n",
        config,
    );
    game.start().unwrap();
    game.vm().flush_output();
    assert_eq!(out.contents(), "100.0 0.0\n");
    assert_eq!(game.error_count(), 0);
}

#[test]
fn object_and_sound_with_the_same_name() {
    let (mut game, out) = open(
        "load.audio(\"Jump\", \"jump.wav\")\ncreate.Square(\"Jump\", 0, 0, 10, 10)\n\
         print(Jump)\naudio.Jump.play\n",
    );
    game.start().unwrap();
    run(&mut game, 1);
    game.vm().flush_output();
    assert_eq!(out.contents(), "<GameObject \"Jump\">\n");
    assert_eq!(playing(&game, "Jump"), 1);
    let log = game.take_log().join("");
    assert!(
        log.contains("'Jump' is both an object and a sound; this means the object"),
        "{log}"
    );
    assert!(log.contains("audio.Jump"), "{log}");
}

#[test]
fn restart_stops_sounds_and_resets_volumes() {
    let (mut game, out) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nprint(audio.volume)\n\
         if load.data(\"runs\", 0) == 0 then\n    save.data(\"runs\", 1)\n    Jump.play(true)\n    \
         audio.volume = 20\n    wait(0.1)\n    game.restart\nend\n",
    );
    game.start().unwrap();
    run(&mut game, 20);
    game.vm().flush_output();
    assert_eq!(out.contents(), "100.0\n100.0\n");
    assert_eq!(playing(&game, "Jump"), 0);
}

#[test]
fn engine_pause_holds_sounds() {
    let (mut game, _) = open("load.audio(\"Jump\", \"jump.wav\")\nJump.play\n");
    game.start().unwrap();
    game.set_audio_paused(true);
    run(&mut game, 60);
    assert_eq!(playing(&game, "Jump"), 1);
    game.set_audio_paused(false);
    run(&mut game, 20);
    assert_eq!(playing(&game, "Jump"), 0);
}

#[test]
fn a_host_can_take_the_mixer() {
    let (mut game, _) = open("load.audio(\"Jump\", \"jump.wav\")\nJump.play\n");
    let mut mixer = game.take_mixer().unwrap();
    assert!(game.take_mixer().is_none());
    game.start().unwrap();
    run(&mut game, 30);
    // Nobody renders: the sound has not moved on.
    assert_eq!(playing(&game, "Jump"), 1);
    let mut buf = vec![0.0f32; 48_000 * 2 / 5];
    mixer.render(&mut buf);
    assert!(buf.iter().any(|s| s.abs() > 0.1));
    run(&mut game, 1);
    assert_eq!(playing(&game, "Jump"), 0);
    game.return_mixer(mixer);
}

#[test]
fn errors_show_how_to_write_it() {
    check_errors(&[
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.volume = 150\n",
            &["error", "150", "'volume'"],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nvar v = 150\nMusic.volume = v\n",
            &[
                "error: volume must be 0 to 100, got 150",
                "usage: sound.volume = percent",
                "note: volumes are percent",
                "note: an exported game does not stop here",
            ],
        ),
        (
            "var v = -1\naudio.volume = v\n",
            &["error: audio.volume must be 0 to 100, got -1"],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.volume = \"loud\"\n",
            &[
                "volume must be a number, got string",
                "usage: sound.volume = percent",
            ],
        ),
        (
            "load.audio(\"Jump\", \"jump.wav\")\naudio.playSound(\"Jump\")\n",
            &[
                "error: module 'audio' has no member 'playSound' (use audio.play(name))",
                "usage: audio.play(name)",
                "example: audio.play(\"Jump\")",
            ],
        ),
        (
            "load.audio(\"Jump\", \"jump.wav\")\nsound.play(\"Jump\")\n",
            &[
                "'sound'",
                "sounds are in the audio module",
                "usage: audio.play(name)",
            ],
        ),
        (
            "var s = load.sound(\"jump.wav\")\n",
            &[
                "module 'load' has no member 'sound'",
                "usage: load.audio(name, path)",
            ],
        ),
        (
            "load.audio(\"Jump\", \"nope.wav\")\n",
            &[
                "error: there is no file 'nope.wav' in the project",
                "usage: load.audio(name, path)",
                "note: paths are relative",
            ],
        ),
        (
            "load.audio(\"Jump\", \"jump.png\")\n",
            &["load.audio needs a wav, ogg, mp3 file, got 'jump.png'"],
        ),
        (
            "load.audio(\"Bad\", \"broken.ogg\")\n",
            &[
                "not a WAV, OGG Vorbis or MP3 sound",
                "note: sounds are WAV, OGG (Vorbis) or MP3 files",
            ],
        ),
        (
            "load.audio(\"Jump\", \"jump.wav\")\naudio.play(\"Jmup\")\n",
            &[
                "error: there is no sound named 'Jmup' (did you mean 'Jump'?)",
                "usage: audio.play(nameOrPath, repeat = false)",
            ],
        ),
        (
            "audio.play(\"Boom\")\n",
            &[
                "there is no sound named 'Boom'",
                "load.audio(\"Boom\", \"boom.wav\")",
            ],
        ),
        (
            "audio.play(\"sounds/boom.ogg\")\n",
            &["there is no file 'sounds/boom.ogg' in the project"],
        ),
        (
            "load.audio(\"Jump\", \"jump.wav\")\naudio.play(\"Jump\", 1)\n",
            &[
                "argument 2 (repeat) of audio.play() must be true (repeat forever) or false, got int",
            ],
        ),
        (
            "var n = \"Nope\"\naudio.play(n)\nfunc f()\n    audio.Nope.stop\nend\nf()\n",
            &["there is no sound named 'Nope'"],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.loop = true\n",
            &[
                "repeat forever with Music.play(true)",
                "usage: sound.play(true)",
            ],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.vol = 50\n",
            &["did you mean 'volume'?"],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nMusic.volume.smooth = 0\n",
            &["volume.smooth"],
        ),
        (
            "load.audio(\"Music\", \"sounds/music.ogg\")\nvar t = 120\nMusic.volume.smooth = t, 1\n",
            &["volume.smooth must be 0 to 100, got 120"],
        ),
        (
            "audio.mute\n",
            &["write audio.volume = 0", "usage: audio.volume = 0"],
        ),
        (
            "load.audio(\"Jump\", \"jump.wav\")\naudio.Jump = 5\n",
            &["audio.Jump cannot be set: sounds are made with load.audio"],
        ),
    ]);
}

#[test]
fn murka_check_finds_missing_sound_files() {
    let vfs = vfs(
        "load.audio(\"Jump\", \"jump.wav\")\nload.audio(\"Coin\", \"sounds/coin.wav\")\n\
         audio.play(\"Jump\")\naudio.play(\"sounds/hit.ogg\")\naudio.play(\"sounds/music.ogg\")\n",
    );
    let report = check_project(Box::new(vfs));
    let text = report.text.clone();
    assert!(
        text.contains("main.murka:2:") && text.contains("there is no file 'sounds/coin.wav'"),
        "{text}"
    );
    assert!(text.contains("there is no file 'sounds/hit.ogg'"), "{text}");
    assert!(!text.contains("'jump.wav'"), "{text}");
    assert!(!text.contains("sounds/music.ogg"), "{text}");
    assert!(!text.contains("'Jump'"), "{text}");
}

#[test]
fn murka_check_finds_audio_mistakes() {
    let report = check_project(Box::new(vfs("audio.playMusic(\"Music\")\n")));
    let text = report.text.clone();
    assert!(
        text.contains("module 'audio' has no member 'playMusic'"),
        "{text}"
    );
    // A sound may be named like a mistake: then it is that sound.
    let report = check_project(Box::new(vfs(
        "load.audio(\"mute\", \"jump.wav\")\naudio.mute.play\n",
    )));
    assert_eq!(report.errors, 0, "{}", report.text);
}

#[test]
fn game_paused_pauses_sounds_and_new_ones_wait() {
    // jump.wav is 0.1 s: while the game is paused it never ends.
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\nload.audio(\"Loop\", \"jump.wav\")\n\
         create.Square(\"P\", -100, 0, 10, 10)\ncreate.Square(\"U\", 100, 0, 10, 10)\n\
         Jump.play\nLoop.play(true)\ngame.paused = true\n\
         func pressed(\"P\")\n    Jump.play\nend\n\
         func pressed(\"U\")\n    game.paused = false\nend\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    assert_eq!(playing(&game, "Jump"), 1, "a paused game holds its sounds");
    assert_eq!(playing(&game, "Loop"), 1);
    // Played during the pause: waits.
    game.tap("P");
    run(&mut game, 30);
    assert_eq!(playing(&game, "Jump"), 2);
    // The game goes on: both copies play to their end, the loop goes on.
    game.tap("U");
    run(&mut game, 30);
    assert!(!game.world().game.paused);
    assert_eq!(playing(&game, "Jump"), 0);
    assert_eq!(playing(&game, "Loop"), 1);
    assert_eq!(game.error_count(), 0, "{:?}", game.take_log());
}

#[test]
fn game_restart_lets_sounds_play_again_after_a_pause() {
    let (mut game, _) = open(
        "load.audio(\"Jump\", \"jump.wav\")\ncreate.Square(\"R\", 0, 0, 10, 10)\n\
         game.paused = true\nJump.play\nfunc pressed(\"R\")\n    game.restart\nend\n",
    );
    game.start().unwrap();
    run(&mut game, 30);
    assert_eq!(playing(&game, "Jump"), 1);
    // `game.restart` stops every sound; the script pauses again and plays a new copy.
    game.tap("R");
    run(&mut game, 30);
    assert_eq!(playing(&game, "Jump"), 1);
    assert!(game.world().game.paused);
}
