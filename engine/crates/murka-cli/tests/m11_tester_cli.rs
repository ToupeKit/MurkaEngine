//! M11 tester: sounds through the real `murka` binary: shutdown with music, check vs run,
//! exit codes and messages a beginner would see.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MANIFEST: &str = "mproj 1\nname = \"Sound\"\npackage = \"com.example.sound\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../murka-audio/tests/fixtures/{name}"))
}

/// A mono 16-bit WAV of a constant level (11 s at 8 kHz is streamed).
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

fn project(name: &str, script: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m11t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sounds")).unwrap();
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    std::fs::copy(fixture("tone_mono.wav"), dir.join("sounds/jump.wav")).unwrap();
    std::fs::copy(fixture("tone.ogg"), dir.join("sounds/music.ogg")).unwrap();
    std::fs::write(dir.join("sounds/long.wav"), wav(8000, 8000 * 11, 6000)).unwrap();
    dir
}

struct Result {
    code: Option<i32>,
    text: String,
    timed_out: bool,
}

/// Runs `murka args`, killing it after `secs`.
fn murka(args: &[&str], secs: u64) -> Result {
    let mut child = Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run murka");
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut timed_out = false;
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if Instant::now() > deadline => {
                timed_out = true;
                child.kill().unwrap();
                break;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let o = child.wait_with_output().unwrap();
    Result {
        code: o.status.code(),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
        timed_out,
    }
}

#[test]
fn headless_run_with_looping_streamed_music_exits_cleanly() {
    let d = project(
        "stream_exit",
        "load.audio(\"Long\", \"sounds/long.wav\")\nload.audio(\"Ogg\", \"sounds/music.ogg\")\n\
         Long.play(true)\nOgg.play(true)\nwait(0.3)\nLong.volume.smooth = 0, 0.3\n",
    );
    let r = murka(
        &["run", "--headless", "--frames", "90", d.to_str().unwrap()],
        30,
    );
    assert!(
        !r.timed_out,
        "murka hung at exit with music playing:\n{}",
        r.text
    );
    assert_eq!(r.code, Some(0), "{}", r.text);
    assert!(!r.text.contains("panicked"), "{}", r.text);
}

#[test]
fn headless_run_with_game_exit_and_music_exits_cleanly() {
    let d = project(
        "exit_music",
        "load.audio(\"Long\", \"sounds/long.wav\")\nLong.play(true)\nwait(0.2)\ngame.exit\n",
    );
    let r = murka(
        &["run", "--headless", "--frames", "600", d.to_str().unwrap()],
        30,
    );
    assert!(!r.timed_out, "{}", r.text);
    assert_eq!(r.code, Some(0), "{}", r.text);
}

#[test]
fn a_script_error_with_music_playing_exits_with_1_and_does_not_hang() {
    let d = project(
        "error_music",
        "load.audio(\"Long\", \"sounds/long.wav\")\nLong.play(true)\nwait(0.1)\nvar v = 500\nLong.volume = v\n",
    );
    let r = murka(
        &["run", "--headless", "--frames", "600", d.to_str().unwrap()],
        30,
    );
    assert!(!r.timed_out, "{}", r.text);
    assert_eq!(r.code, Some(1), "{}", r.text);
    assert!(r.text.contains("main.murka:5"), "{}", r.text);
    assert!(r.text.contains("must be 0 to 100"), "{}", r.text);
}

#[test]
fn check_and_run_agree_on_a_missing_sound_file() {
    let d = project(
        "agree",
        "load.audio(\"Boom\", \"sounds/boom.wav\")\naudio.play(\"Boom\")\n",
    );
    let c = murka(&["check", d.to_str().unwrap()], 30);
    assert_ne!(c.code, Some(0), "{}", c.text);
    assert!(c.text.contains("main.murka:1:"), "{}", c.text);
    let r = murka(
        &["run", "--headless", "--frames", "2", d.to_str().unwrap()],
        30,
    );
    assert_eq!(r.code, Some(1), "{}", r.text);
    assert!(r.text.contains("main.murka:1:"), "{}", r.text);
    assert!(
        r.text.contains("there is no file 'sounds/boom.wav'"),
        "{}",
        r.text
    );
}

#[test]
fn check_warns_about_an_object_and_a_sound_with_one_name() {
    let d = project(
        "e2warn",
        "load.audio(\"Jump\", \"sounds/jump.wav\")\ncreate.Square(\"Jump\", 0, 0, 10, 10)\nJump.alpha = 50\n",
    );
    let c = murka(&["check", d.to_str().unwrap()], 30);
    assert!(
        c.text.contains("'Jump' is both an object and a sound"),
        "{}",
        c.text
    );
    assert!(c.text.contains("main.murka:3:"), "{}", c.text);
}

#[test]
fn run_without_any_audio_device_still_works() {
    // The test machine may have no sound card: either way a headless run succeeds and says
    // nothing about audio.
    let d = project(
        "nodevice",
        "load.audio(\"J\", \"sounds/jump.wav\")\nJ.play\n",
    );
    let r = murka(
        &["run", "--headless", "--frames", "10", d.to_str().unwrap()],
        30,
    );
    assert_eq!(r.code, Some(0), "{}", r.text);
    assert!(!r.text.to_lowercase().contains("audio"), "{}", r.text);
}

#[test]
fn a_zero_byte_and_a_one_byte_sound_file_are_reported_with_the_line() {
    for (name, bytes) in [("zero", Vec::<u8>::new()), ("one", vec![0u8])] {
        let d = project(
            &format!("bad_{name}"),
            "load.audio(\"Z\", \"sounds/z.mp3\")\n",
        );
        std::fs::write(d.join("sounds/z.mp3"), bytes).unwrap();
        let r = murka(
            &["run", "--headless", "--frames", "2", d.to_str().unwrap()],
            30,
        );
        assert_eq!(r.code, Some(1), "{name}: {}", r.text);
        assert!(r.text.contains("main.murka:1:"), "{name}: {}", r.text);
        assert!(!r.text.contains("panicked"), "{name}: {}", r.text);
    }
}
