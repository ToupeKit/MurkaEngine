//! Mixer tests: everything is rendered into buffers (no device).

use std::sync::Arc;
use std::time::{Duration, Instant};

use murka_audio::{
    AudioController, Bus, EndReason, Mixer, PcmSound, PlayOptions, Sound, channel, decode,
};

const RATE: u32 = 48_000;

fn pcm(rate: u32, channels: u16, samples: Vec<i16>) -> Sound {
    Sound::Pcm(Arc::new(PcmSound {
        rate,
        channels,
        samples,
    }))
}

/// `frames` frames of a constant mono value (as i16 of `level` in -1..1).
fn constant(frames: usize, level: f32) -> Sound {
    pcm(RATE, 1, vec![(level * 32768.0) as i16; frames])
}

fn setup(voices: usize) -> (AudioController, Mixer) {
    let (c, mut m) = channel(voices);
    m.set_output_rate(RATE);
    (c, m)
}

fn render(m: &mut Mixer, frames: usize) -> Vec<f32> {
    let mut out = vec![1.0; frames * 2];
    m.render(&mut out);
    out
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn silence_without_voices() {
    let (_c, mut m) = setup(32);
    let out = render(&mut m, 512);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn one_voice_plays_and_finishes() {
    let (mut c, mut m) = setup(32);
    let sound = constant(100, 0.5);
    let id = c.play(&sound, 7, PlayOptions::default()).unwrap();
    assert_eq!(c.playing(7), 1);
    let out = render(&mut m, 200);
    // Centered: both channels carry the sound at its level.
    for f in 0..99 {
        assert!(close(out[f * 2], 0.5), "frame {f}: {}", out[f * 2]);
        assert!(close(out[f * 2 + 1], 0.5));
    }
    assert!(out[150 * 2..].iter().all(|&s| s == 0.0));
    let ended = c.update();
    assert_eq!(ended, vec![(id, 7, EndReason::Finished)]);
    assert_eq!(c.playing(7), 0);
    assert_eq!(m.active_voices(), 0);
}

#[test]
fn stereo_sound_keeps_its_sides() {
    let (mut c, mut m) = setup(32);
    let sound = pcm(RATE, 2, [16384i16, -8192].repeat(50));
    c.play(&sound, 1, PlayOptions::default()).unwrap();
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.5) && close(out[1], -0.25));
}

#[test]
fn resampling_interpolates_linearly() {
    let (mut c, mut m) = setup(32);
    // Half the output rate: every source frame lasts two output frames.
    let ramp: Vec<i16> = (0..10).map(|i| i * 1000).collect();
    c.play(&pcm(RATE / 2, 1, ramp), 1, PlayOptions::default())
        .unwrap();
    let out = render(&mut m, 30);
    for f in 0..18 {
        let expected = f as f32 * 500.0 / 32768.0;
        assert!(close(out[f * 2], expected), "frame {f}: {}", out[f * 2]);
    }
    // Twice the output rate: every other source frame.
    let (mut c, mut m) = setup(32);
    let ramp: Vec<i16> = (0..40).map(|i| i * 100).collect();
    c.play(&pcm(RATE * 2, 1, ramp), 1, PlayOptions::default())
        .unwrap();
    let out = render(&mut m, 10);
    for f in 0..10 {
        let expected = (f * 2) as f32 * 100.0 / 32768.0;
        assert!(close(out[f * 2], expected), "frame {f}: {}", out[f * 2]);
    }
}

#[test]
fn looping_repeats_until_stopped() {
    let (mut c, mut m) = setup(32);
    let sound = constant(10, 0.25);
    let looped = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    let id = c.play(&sound, 3, looped).unwrap();
    let out = render(&mut m, 1000);
    assert!(out.chunks(2).all(|f| close(f[0], 0.25)));
    assert!(c.update().is_empty());
    c.stop_group(3);
    // The stop fades out within a few milliseconds.
    let out = render(&mut m, 1000);
    assert!(out[..2].iter().all(|&s| s > 0.2));
    assert!(out[600..].iter().all(|&s| s == 0.0));
    assert_eq!(c.update(), vec![(id, 3, EndReason::Stopped)]);
}

#[test]
fn volume_of_a_voice_and_of_a_group() {
    let (mut c, mut m) = setup(32);
    let sound = constant(48_000, 0.5);
    let half = PlayOptions {
        gain: 0.5,
        ..PlayOptions::default()
    };
    c.play(&sound, 1, half).unwrap();
    let out = render(&mut m, 100);
    assert!(close(out[0], 0.25) && close(out[199], 0.25));
    // A change ramps over a few milliseconds, then holds.
    c.set_group_gain(1, 1.0);
    let out = render(&mut m, 1000);
    assert!(out[0] < 0.26);
    assert!(close(out[1998], 0.5));
    c.set_group_gain(2, 0.0); // another group: no change
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.5));
}

#[test]
fn pan_moves_the_sound_sideways() {
    let (mut c, mut m) = setup(32);
    let left = PlayOptions {
        pan: -1.0,
        ..PlayOptions::default()
    };
    c.play(&constant(100, 0.5), 1, left).unwrap();
    let out = render(&mut m, 10);
    assert!(out[0] > 0.6 && close(out[1], 0.0), "{:?}", &out[..2]);
}

#[test]
fn buses_and_master() {
    let (mut c, mut m) = setup(32);
    let music = PlayOptions {
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    c.play(&constant(48_000, 0.25), 1, music).unwrap();
    c.play(&constant(48_000, 0.25), 2, PlayOptions::default())
        .unwrap();
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.5));
    c.set_bus_gain(Bus::Effects, 0.0);
    render(&mut m, 100); // the change slides over one buffer
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.25), "{}", out[0]);
    c.set_master_gain(0.5);
    render(&mut m, 100);
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.125), "{}", out[0]);
    c.set_bus_gain(Bus::Music, 0.0);
    render(&mut m, 100);
    assert!(render(&mut m, 10).iter().all(|&s| s == 0.0));
}

#[test]
fn limiter_keeps_loud_mixes_below_one() {
    let (mut c, mut m) = setup(32);
    for g in 0..4 {
        c.play(&constant(1000, 0.9), g, PlayOptions::default())
            .unwrap();
    }
    let out = render(&mut m, 100);
    for &s in &out {
        assert!(s < 1.0 && s > 0.8, "{s}");
    }
    // Quiet sounds pass unchanged.
    let (mut c, mut m) = setup(32);
    c.play(&constant(1000, 0.3), 1, PlayOptions::default())
        .unwrap();
    assert!(close(render(&mut m, 10)[0], 0.3));
}

#[test]
fn voice_limit_steals_the_oldest_effect() {
    let (mut c, mut m) = setup(4);
    let sound = constant(10_000, 0.1);
    let first = c.play(&sound, 1, PlayOptions::default()).unwrap();
    render(&mut m, 10);
    for g in 2..=5 {
        c.play(&sound, g, PlayOptions::default()).unwrap();
    }
    render(&mut m, 10);
    assert_eq!(m.active_voices(), 4);
    assert_eq!(c.update(), vec![(first, 1, EndReason::Stolen)]);
    assert_eq!(c.voice_count(), 4);

    // Looping sounds are never stolen: a new sound is not started.
    let (mut c, mut m) = setup(2);
    let looped = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    c.play(&sound, 1, looped).unwrap();
    c.play(&sound, 2, looped).unwrap();
    let third = c.play(&sound, 3, PlayOptions::default()).unwrap();
    render(&mut m, 10);
    assert_eq!(c.update(), vec![(third, 3, EndReason::Rejected)]);
    assert_eq!(m.active_voices(), 2);
}

#[test]
fn pause_and_resume() {
    let (mut c, mut m) = setup(32);
    let sound = constant(48_000, 0.5);
    c.play(&sound, 1, PlayOptions::default()).unwrap();
    c.play(&sound, 2, PlayOptions::default()).unwrap();
    render(&mut m, 100);
    c.pause_group(1);
    render(&mut m, 1000);
    let out = render(&mut m, 10);
    assert!(close(out[0], 0.5), "only group 2 plays: {}", out[0]);
    c.resume_group(1);
    render(&mut m, 1000);
    // 0.5 + 0.5 through the limiter.
    assert!(close(render(&mut m, 10)[0], 0.9));
    // The engine pause: silence, and nothing moves on.
    c.set_paused(true);
    assert!(render(&mut m, 48_000).iter().all(|&s| s == 0.0));
    c.set_paused(false);
    assert!(render(&mut m, 10)[0] > 0.8);
    assert!(c.update().is_empty());
}

#[test]
fn streamed_sound_plays_through_the_worker() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/tone_mono.wav"
    ))
    .unwrap();
    let sound = decode::load_with_threshold(bytes, Some("wav"), 0.0).unwrap();
    assert!(sound.is_stream());
    let (mut c, mut m) = setup(32);
    let id = c.play(&sound, 9, PlayOptions::default()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut peak = 0.0f32;
    let mut frames = 0usize;
    loop {
        let out = render(&mut m, 256);
        let loud = out.iter().filter(|s| s.abs() > 1e-4).count();
        frames += loud / 2;
        peak = out.iter().fold(peak, |p, s| p.max(s.abs()));
        let ended = c.update();
        if !ended.is_empty() {
            assert_eq!(ended, vec![(id, 9, EndReason::Finished)]);
            break;
        }
        assert!(Instant::now() < deadline, "the stream never ended");
        std::thread::sleep(Duration::from_millis(1));
    }
    // 0.1 s at 22050 Hz is about 0.1 s at 48 kHz too.
    assert!(peak > 0.45 && peak < 0.55, "{peak}");
    assert!((4000..=5000).contains(&frames), "{frames}");
}

#[test]
fn looped_stream_keeps_playing_until_stopped() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/tone_mono.wav"
    ))
    .unwrap();
    let sound = decode::load_with_threshold(bytes, Some("wav"), 0.0).unwrap();
    let (mut c, mut m) = setup(32);
    let looped = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    let id = c.play(&sound, 1, looped).unwrap();
    // More than three times the file's length.
    let mut loud = 0usize;
    let start = Instant::now();
    while loud < 48_000 / 10 * 3 {
        let out = render(&mut m, 480);
        loud += out.chunks(2).filter(|f| f[0].abs() > 1e-4).count();
        assert!(c.update().is_empty(), "a looping stream ended");
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    c.stop_group(1);
    render(&mut m, 1000);
    assert_eq!(c.update(), vec![(id, 1, EndReason::Stopped)]);
}

// ---------------------------------------------------------------------------------------
// The game's pause (`game.paused`) and command bursts
// ---------------------------------------------------------------------------------------

/// Loud frames (left channel above `min`).
fn loud(out: &[f32], min: f32) -> usize {
    out.chunks(2).filter(|f| f[0] > min).count()
}

#[test]
fn game_pause_holds_every_voice_where_it_is() {
    let (mut c, mut m) = setup(32);
    // 10 000 frames long: an effect and a looping sound.
    c.play(&constant(10_000, 0.4), 1, PlayOptions::default())
        .unwrap();
    let looped = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    c.play(&constant(10_000, 0.2), 2, looped).unwrap();
    let mut heard = loud(&render(&mut m, 4000), 0.3);
    c.set_game_paused(true);
    // Fades out (256 frames), then silence for a long time; nothing ends.
    heard += loud(&render(&mut m, 1000), 0.3);
    assert!(render(&mut m, 48_000).iter().all(|&s| s == 0.0));
    assert!(c.update().is_empty());
    assert_eq!(m.active_voices(), 2);
    c.set_game_paused(false);
    let out = render(&mut m, 10_000);
    heard += loud(&out, 0.3);
    // The effect went on from where it was: about 10 000 frames heard in all (minus the
    // fades), not 4000 + what was left after a skip.
    assert!(
        (9300..=10_000).contains(&heard),
        "{heard} frames of the effect"
    );
    let ended = c.update();
    assert_eq!(ended.len(), 1, "only the effect ended: {ended:?}");
    assert_eq!(ended[0].1, 1);
    assert_eq!(c.playing(2), 1);
}

#[test]
fn a_group_paused_by_the_script_stays_paused_after_the_game_pause() {
    let (mut c, mut m) = setup(32);
    let s = constant(48_000, 0.4);
    c.play(&s, 1, PlayOptions::default()).unwrap();
    c.play(&s, 2, PlayOptions::default()).unwrap();
    render(&mut m, 100);
    c.pause_group(1);
    c.set_game_paused(true);
    render(&mut m, 1000);
    c.set_game_paused(false);
    render(&mut m, 1000);
    // Only group 2 is heard.
    assert!(close(render(&mut m, 10)[0], 0.4));
    c.resume_group(1);
    render(&mut m, 1000);
    assert!(render(&mut m, 10)[0] > 0.7);
    // A pause of the script during the game pause is kept too.
    c.set_game_paused(true);
    render(&mut m, 1000);
    c.pause_group(2);
    c.set_game_paused(false);
    render(&mut m, 1000);
    assert!(close(render(&mut m, 10)[0], 0.4));
}

#[test]
fn a_sound_played_during_the_game_pause_starts_when_it_ends() {
    let (mut c, mut m) = setup(32);
    c.set_game_paused(true);
    c.play(&constant(1000, 0.5), 1, PlayOptions::default())
        .unwrap();
    assert!(render(&mut m, 5000).iter().all(|&s| s == 0.0));
    assert!(c.update().is_empty());
    c.set_game_paused(false);
    let out = render(&mut m, 2000);
    // From its first frame, at full volume (no fade-in for a sound not heard yet).
    assert!(close(out[0], 0.5), "{}", out[0]);
    assert!((999..=1000).contains(&loud(&out, 0.4)));
    // Stopped during the pause: it never plays.
    c.set_game_paused(true);
    c.play(&constant(1000, 0.5), 3, PlayOptions::default())
        .unwrap();
    render(&mut m, 100);
    c.stop_group(3);
    render(&mut m, 100);
    c.set_game_paused(false);
    assert!(render(&mut m, 2000).iter().all(|&s| s == 0.0));
}

#[test]
fn a_burst_of_commands_keeps_the_last_state() {
    let (mut c, mut m) = setup(32);
    let s = constant(48_000, 0.5);
    c.play(&s, 1, PlayOptions::default()).unwrap();
    c.play(&s, 2, PlayOptions::default()).unwrap();
    // Nobody renders: far more than the queue holds.
    for _ in 0..5000 {
        c.pause_group(1);
        c.resume_group(1);
        c.pause_group(2);
        c.set_group_gain(2, 0.3);
        c.set_master_gain(0.9);
    }
    c.stop_group(1);
    c.resume_group(2);
    c.set_master_gain(1.0);
    c.set_group_gain(2, 1.0);
    // The rest waits on the game thread and goes out over the next updates.
    for _ in 0..20 {
        c.update();
        render(&mut m, 512);
    }
    c.update();
    assert_eq!(c.take_dropped(), 0, "no command was lost");
    assert_eq!(c.playing(1), 0, "the final stop arrived");
    assert_eq!(c.playing(2), 1);
    assert!(close(render(&mut m, 10)[0], 0.5));
}
