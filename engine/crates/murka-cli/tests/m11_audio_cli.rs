//! M11: sounds through the real `murka` binary: `murka check` on sound files and audio
//! mistakes, headless runs with sounds (null output, never a device).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = "mproj 1\nname = \"Sound\"\npackage = \"com.example.sound\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../murka-audio/tests/fixtures/{name}"))
}

fn project(name: &str, script: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m11_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sounds")).unwrap();
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    std::fs::copy(fixture("tone_mono.wav"), dir.join("sounds/jump.wav")).unwrap();
    std::fs::copy(fixture("tone.ogg"), dir.join("sounds/music.ogg")).unwrap();
    std::fs::copy(fixture("tone.mp3"), dir.join("sounds/coin.mp3")).unwrap();
    dir
}

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(args)
        .output()
        .expect("run murka")
}

fn all(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn check_reports_missing_sound_files() {
    let d = project(
        "check_missing",
        "load.audio(\"Jump\", \"sounds/jump.wav\")\nload.audio(\"Boom\", \"sounds/boom.wav\")\n\
         audio.play(\"Jump\")\naudio.play(\"sounds/hit.ogg\")\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    let text = all(&o);
    assert!(!o.status.success(), "{text}");
    assert!(text.contains("main.murka:2:"), "{text}");
    assert!(
        text.contains("there is no file 'sounds/boom.wav' in the project"),
        "{text}"
    );
    assert!(text.contains("usage: load.audio(name, path)"), "{text}");
    assert!(text.contains("main.murka:4:"), "{text}");
    assert!(text.contains("'sounds/hit.ogg'"), "{text}");
    assert!(!text.contains("sounds/jump.wav'"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
}

#[test]
fn check_reports_audio_mistakes_and_volume_literals() {
    let d = project(
        "check_mistakes",
        "load.audio(\"Music\", \"sounds/music.ogg\")\naudio.playMusic(\"Music\")\n\
         Music.volume = 150\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    let text = all(&o);
    assert!(!o.status.success(), "{text}");
    assert!(
        text.contains("module 'audio' has no member 'playMusic'"),
        "{text}"
    );
    assert!(text.contains("usage: audio.play(name, true)"), "{text}");
    assert!(text.contains("150 is out of range for 'volume'"), "{text}");
}

#[test]
fn check_passes_a_correct_sound_project() {
    let d = project(
        "check_ok",
        "load.audio(\"Jump\", \"sounds/jump.wav\")\nload.audio(\"Music\", \"sounds/music.ogg\")\n\
         audio.play(\"Music\", true)\nJump.play\naudio.Jump.volume = 50\n\
         audio.play(\"sounds/coin.mp3\")\nMusic.volume.smooth = 0, 2\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    assert!(o.status.success(), "{}", all(&o));
}

#[test]
fn headless_runs_play_sounds_without_a_device() {
    let d = project(
        "headless",
        "load.audio(\"Jump\", \"sounds/jump.wav\")\nload.audio(\"Music\", \"sounds/music.ogg\")\n\
         audio.play(\"Music\", true)\nfunc update(dt)\n    Jump.play\nend\n\
         wait(0.5)\nMusic.volume.smooth = 0, 0.2\nwait(0.3)\nprint(Music.volume)\nMusic.stop\n",
    );
    let o = murka(&["run", "--headless", "--frames", "60", d.to_str().unwrap()]);
    let text = all(&o);
    assert!(o.status.success(), "{text}");
    assert!(String::from_utf8_lossy(&o.stdout).contains("0.0"), "{text}");
    // 60 copies started one per frame: the voice limit takes the oldest, quietly.
    assert!(!text.contains("warning"), "{text}");
    assert!(!text.contains("error"), "{text}");
}

#[test]
fn a_broken_sound_file_stops_the_run_with_its_line() {
    let d = project("broken", "load.audio(\"Bad\", \"sounds/bad.ogg\")\n");
    std::fs::write(d.join("sounds/bad.ogg"), "not a sound").unwrap();
    let o = murka(&["run", "--headless", "--frames", "2", d.to_str().unwrap()]);
    let text = all(&o);
    assert!(!o.status.success(), "{text}");
    assert!(text.contains("main.murka:1:1"), "{text}");
    assert!(
        text.contains("not a WAV, OGG Vorbis or MP3 sound"),
        "{text}"
    );
}
