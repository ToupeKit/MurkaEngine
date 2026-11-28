//! M11 tester: mixer edge cases, streaming and decoder robustness. Everything is rendered
//! into buffers (no device) from synthetic sounds made here.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use murka_audio::{
    AudioController, Bus, EndReason, Mixer, PcmSound, PlayOptions, Sound, channel, decode,
};

const RATE: u32 = 48_000;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn pcm(rate: u32, channels: u16, samples: Vec<i16>) -> Sound {
    Sound::Pcm(Arc::new(PcmSound {
        rate,
        channels,
        samples,
    }))
}

fn constant(rate: u32, frames: usize, level: f32) -> Sound {
    pcm(rate, 1, vec![(level * 32767.0) as i16; frames])
}

fn setup_at(voices: usize, rate: u32) -> (AudioController, Mixer) {
    let (c, mut m) = channel(voices);
    m.set_output_rate(rate);
    (c, m)
}

fn setup(voices: usize) -> (AudioController, Mixer) {
    setup_at(voices, RATE)
}

fn render(m: &mut Mixer, frames: usize) -> Vec<f32> {
    let mut out = vec![1.0; frames * 2];
    m.render(&mut out);
    out
}

fn all_sane(out: &[f32]) -> bool {
    out.iter().all(|s| s.is_finite() && s.abs() <= 1.0)
}

/// A RIFF/WAVE file. `format` 1 = integer PCM, 3 = float.
fn wav_bytes(format: u16, rate: u32, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&format.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    b.extend_from_slice(&block.to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(data);
    b
}

/// 16-bit mono WAV of a constant level.
fn wav_const(rate: u32, frames: usize, level: i16) -> Vec<u8> {
    let data: Vec<u8> = std::iter::repeat_n(level.to_le_bytes(), frames)
        .flatten()
        .collect();
    wav_bytes(1, rate, 1, 16, &data)
}

fn play(c: &mut AudioController, s: &Sound, group: u32) -> u32 {
    c.play(s, group, PlayOptions::default()).unwrap()
}

// ---------------------------------------------------------------------------------------
// Mixer
// ---------------------------------------------------------------------------------------

#[test]
fn more_than_32_plays_at_once_stay_within_the_limit() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 20_000, 0.3);
    for i in 0..200 {
        play(&mut c, &s, i % 5);
    }
    let out = render(&mut m, 512);
    assert!(all_sane(&out), "output left [-1, 1]");
    assert_eq!(m.active_voices(), 32);
    // Every play is accounted for: 168 stolen early, 32 still playing.
    let ended = c.update();
    assert_eq!(ended.len(), 168);
    assert!(ended.iter().all(|e| e.2 == EndReason::Stolen));
    assert_eq!(c.voice_count(), 32);
    c.stop_all();
    render(&mut m, 1000);
    c.update();
    assert_eq!(c.voice_count(), 0);
    assert_eq!(m.active_voices(), 0);
}

#[test]
fn many_loud_voices_stay_in_range() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 5000, 1.0);
    for g in 0..32 {
        play(&mut c, &s, g);
    }
    for _ in 0..5 {
        let out = render(&mut m, 256);
        assert!(all_sane(&out));
    }
    // Negative full scale too.
    let n = pcm(RATE, 1, vec![i16::MIN; 5000]);
    for g in 0..32 {
        play(&mut c, &n, g);
    }
    assert!(all_sane(&render(&mut m, 256)));
}

#[test]
fn loud_gain_values_are_limited() {
    for which in 0..3 {
        let (mut c, mut m) = setup(32);
        play(&mut c, &constant(RATE, 5000, 1.0), 1);
        match which {
            0 => c.set_group_gain(1, 1e30),
            1 => c.set_master_gain(1e30),
            _ => c.set_bus_gain(Bus::Effects, 1e30),
        }
        assert!(all_sane(&render(&mut m, 512)), "gain kind {which}");
    }
}

#[test]
fn nan_gains_never_reach_the_output() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 5000, 0.5);
    play(&mut c, &s, 1);
    c.set_group_gain(1, f32::NAN);
    c.set_master_gain(f32::NAN);
    c.set_bus_gain(Bus::Effects, f32::NAN);
    assert!(all_sane(&render(&mut m, 512)));
}

#[test]
fn infinite_gain_never_reaches_the_output() {
    let (mut c, mut m) = setup(32);
    // Silent samples: inf * 0 = NaN.
    play(&mut c, &constant(RATE, 5000, 0.0), 1);
    c.set_group_gain(1, f32::INFINITY);
    assert!(all_sane(&render(&mut m, 512)), "silent sound, inf gain");
    // Loud samples: inf must be limited.
    let (mut c, mut m) = setup(32);
    play(&mut c, &constant(RATE, 5000, 0.5), 1);
    c.set_master_gain(f32::INFINITY);
    assert!(all_sane(&render(&mut m, 512)), "loud sound, inf master");
    // Finite gains whose product overflows f32.
    let (mut c, mut m) = setup(32);
    play(&mut c, &constant(RATE, 5000, 0.5), 1);
    c.set_group_gain(1, 1e30);
    c.set_master_gain(1e30);
    c.set_bus_gain(Bus::Effects, 1e30);
    assert!(all_sane(&render(&mut m, 512)), "overflowing product");
}

#[test]
fn nan_pan_never_reaches_the_output() {
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        pan: f32::NAN,
        ..PlayOptions::default()
    };
    c.play(&constant(RATE, 5000, 0.5), 1, o).unwrap();
    assert!(all_sane(&render(&mut m, 512)));
}

#[test]
fn nan_and_infinite_play_gain_never_reach_the_output() {
    let (mut c, mut m) = setup(32);
    for g in [f32::NAN, f32::NEG_INFINITY, -5.0, 1e30] {
        let o = PlayOptions {
            gain: g,
            ..PlayOptions::default()
        };
        c.play(&constant(RATE, 5000, 0.5), 1, o).unwrap();
        let out = render(&mut m, 512);
        assert!(all_sane(&out), "gain {g}");
    }
}

#[test]
fn volume_zero_is_silent_and_the_voice_still_ends() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 1000, 1.0);
    let o = PlayOptions {
        gain: 0.0,
        ..PlayOptions::default()
    };
    let id = c.play(&s, 1, o).unwrap();
    let out = render(&mut m, 2000);
    assert!(out.iter().all(|&x| x == 0.0));
    assert_eq!(c.update(), vec![(id, 1, EndReason::Finished)]);
}

#[test]
fn sample_rates_keep_duration_and_level() {
    for out_rate in [8000u32, 44_100, 48_000] {
        for src_rate in [8000u32, 22_050, 44_100, 48_000] {
            let (mut c, mut m) = setup_at(32, out_rate);
            // Half a second of a constant level.
            let frames = (src_rate / 2) as usize;
            let s = constant(src_rate, frames, 0.5);
            let id = play(&mut c, &s, 1);
            let total = out_rate as usize; // render 1 s
            let mut out = Vec::new();
            for _ in 0..(total / 100) {
                out.extend(render(&mut m, 100));
            }
            assert!(all_sane(&out));
            let first_zero = out.chunks(2).position(|f| f[0] == 0.0).unwrap();
            let expect = (out_rate / 2) as usize;
            assert!(
                first_zero.abs_diff(expect) <= 3,
                "src {src_rate} -> out {out_rate}: ended at {first_zero}, expected {expect}"
            );
            // Level stays flat (no dips) except for the last frame sliding to silence.
            // The last source frame slides into silence over ceil(out/src) output frames.
            let slide = (out_rate / src_rate) as usize + 3;
            for (i, f) in out
                .chunks(2)
                .take(first_zero.saturating_sub(slide))
                .enumerate()
            {
                assert!(
                    (f[0] - 0.5).abs() < 2e-3 && (f[1] - 0.5).abs() < 2e-3,
                    "src {src_rate} -> out {out_rate}: frame {i} = {f:?}"
                );
            }
            assert_eq!(c.update(), vec![(id, 1, EndReason::Finished)]);
        }
    }
}

#[test]
fn stereo_at_another_rate_keeps_the_sides() {
    let (mut c, mut m) = setup_at(32, 44_100);
    let mut samples = Vec::new();
    for _ in 0..22_050 {
        samples.extend([16384i16, 0]);
    }
    play(&mut c, &pcm(22_050, 2, samples), 1);
    let out = render(&mut m, 1000);
    for f in out.chunks(2).take(900) {
        assert!(f[0] > 0.2, "{f:?}");
        assert!(f[1].abs() < 1e-3, "{f:?}");
    }
}

#[test]
fn loop_seam_has_no_gap_at_the_same_rate() {
    let (mut c, mut m) = setup(32);
    // A ramp, so a skipped or repeated frame at the seam shows.
    let n = 1000usize;
    let samples: Vec<i16> = (0..n).map(|i| (i as i16) * 20).collect();
    let o = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    c.play(&pcm(RATE, 1, samples), 1, o).unwrap();
    let out = render(&mut m, n * 5 + 37);
    for i in 0..(n * 4) {
        let a = out[i * 2];
        let b = out[(i + n) * 2];
        assert!((a - b).abs() < 1e-4, "frame {i}: {a} vs {b} (period {n})");
    }
}

#[test]
fn loop_seam_has_no_gap_when_resampling() {
    for (src, out_rate) in [(22_050u32, 48_000u32), (44_100, 48_000), (48_000, 44_100)] {
        let (mut c, mut m) = setup_at(32, out_rate);
        let o = PlayOptions {
            looped: true,
            ..PlayOptions::default()
        };
        // A constant: any gap or dip at a seam is a visible deviation.
        c.play(&constant(src, 777, 0.5), 1, o).unwrap();
        let out = render(&mut m, out_rate as usize);
        assert!(all_sane(&out));
        for (i, f) in out.chunks(2).enumerate() {
            assert!(
                (f[0] - 0.5).abs() < 2e-3,
                "src {src} out {out_rate}: frame {i} = {}",
                f[0]
            );
        }
    }
}

#[test]
fn looped_tiny_sounds_do_not_hang_or_glitch() {
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    // One frame, a zero-length sound, and a stereo one-frame sound, all looped.
    c.play(&constant(RATE, 1, 0.5), 1, o).unwrap();
    c.play(&pcm(RATE, 1, Vec::new()), 2, o).unwrap();
    c.play(&pcm(RATE, 2, vec![1000, 2000]), 3, o).unwrap();
    let out = render(&mut m, 1000);
    assert!(all_sane(&out));
    // The empty sound ended on its own; the other two still go.
    assert_eq!(m.active_voices(), 2);
    let ended = c.update();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].1, 2);
}

#[test]
fn zero_length_and_one_frame_sounds_end() {
    let (mut c, mut m) = setup(32);
    let a = play(&mut c, &pcm(RATE, 1, Vec::new()), 1);
    let b = play(&mut c, &pcm(RATE, 1, vec![8000]), 2);
    let out = render(&mut m, 100);
    assert!(all_sane(&out));
    let mut ended = c.update();
    ended.sort_by_key(|e| e.0);
    assert_eq!(
        ended,
        vec![(a, 1, EndReason::Finished), (b, 2, EndReason::Finished)]
    );
}

#[test]
fn very_short_sound_is_audible() {
    // 3 frames at 48 kHz (62 microseconds): should still make some sound.
    let (mut c, mut m) = setup(32);
    play(&mut c, &pcm(RATE, 1, vec![20000, 20000, 20000]), 1);
    let out = render(&mut m, 16);
    assert!(out[0] > 0.5 && out[2] > 0.5, "{:?}", &out[..8]);
    assert_eq!(m.active_voices(), 0);
}

#[test]
fn stop_pause_and_resume_during_ramps() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 100_000, 0.5);

    // Stop right after pause, in the same buffer: still ends, and no click above the level.
    let id = play(&mut c, &s, 1);
    render(&mut m, 100);
    c.pause_group(1);
    c.stop_group(1);
    let out = render(&mut m, 2000);
    assert!(all_sane(&out));
    assert!(out[1990 * 2..].iter().all(|&x| x == 0.0));
    assert_eq!(c.update(), vec![(id, 1, EndReason::Stopped)]);

    // Stop in the middle of the pause ramp.
    let id = play(&mut c, &s, 2);
    render(&mut m, 100);
    c.pause_group(2);
    render(&mut m, 100);
    c.stop_group(2);
    let out = render(&mut m, 2000);
    assert!(all_sane(&out));
    assert_eq!(c.update(), vec![(id, 2, EndReason::Stopped)]);

    // Stop of a fully paused voice.
    let id = play(&mut c, &s, 3);
    render(&mut m, 100);
    c.pause_group(3);
    render(&mut m, 2000);
    c.stop_group(3);
    render(&mut m, 2000);
    assert_eq!(c.update(), vec![(id, 3, EndReason::Stopped)]);

    // Resume while stopping does not bring the voice back.
    let id = play(&mut c, &s, 4);
    render(&mut m, 100);
    c.stop_group(4);
    render(&mut m, 50);
    c.resume_group(4);
    render(&mut m, 2000);
    assert_eq!(c.update(), vec![(id, 4, EndReason::Stopped)]);

    // Pause while stopping does not keep the voice alive.
    let id = play(&mut c, &s, 5);
    render(&mut m, 100);
    c.stop_group(5);
    render(&mut m, 50);
    c.pause_group(5);
    render(&mut m, 2000);
    assert_eq!(c.update(), vec![(id, 5, EndReason::Stopped)]);
    assert_eq!(m.active_voices(), 0);
}

#[test]
fn stop_has_no_click() {
    // The level falls smoothly: no step bigger than a fraction of the level.
    let (mut c, mut m) = setup(32);
    play(&mut c, &constant(RATE, 100_000, 0.5), 1);
    render(&mut m, 100);
    c.stop_group(1);
    let out = render(&mut m, 600);
    let mut worst = 0.0f32;
    for w in out.chunks(2).collect::<Vec<_>>().windows(2) {
        worst = worst.max((w[0][0] - w[1][0]).abs());
    }
    assert!(worst < 0.01, "step {worst}");
}

#[test]
fn stop_while_the_engine_is_paused_takes_effect_afterwards() {
    let (mut c, mut m) = setup(32);
    let id = play(&mut c, &constant(RATE, 100_000, 0.5), 1);
    render(&mut m, 100);
    c.set_paused(true);
    c.stop_group(1);
    assert!(render(&mut m, 1000).iter().all(|&x| x == 0.0));
    c.set_paused(false);
    render(&mut m, 1000);
    assert_eq!(c.update(), vec![(id, 1, EndReason::Stopped)]);
}

#[test]
fn render_buffer_sizes() {
    let (mut c, mut m) = setup(32);
    let s: Vec<i16> = (0..5000).map(|i| ((i * 37) % 20000) as i16).collect();
    let sound = pcm(44_100, 1, s);
    let o = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    c.play(&sound, 1, o).unwrap();
    // Empty buffer, one float (odd), three floats.
    m.render(&mut []);
    let mut one = [9.0f32];
    m.render(&mut one);
    assert!(one[0].is_finite() && one[0].abs() <= 1.0);
    let mut three = [9.0f32; 3];
    m.render(&mut three);
    assert!(
        three.iter().all(|s| s.is_finite() && s.abs() <= 1.0),
        "{three:?}"
    );

    // The same audio in any chunking (fresh mixers, no commands in between).
    let reference = {
        let (mut c, mut m) = setup(32);
        c.play(&sound, 1, o).unwrap();
        render(&mut m, 3000)
    };
    for chunk in [1usize, 2, 3, 7, 255, 257, 1000] {
        let (mut c, mut m) = setup(32);
        c.play(&sound, 1, o).unwrap();
        let mut got = Vec::new();
        while got.len() < 6000 {
            let n = chunk.min((6000 - got.len()) / 2);
            got.extend(render(&mut m, n));
        }
        for (i, (a, b)) in got.iter().zip(&reference).enumerate() {
            assert!((a - b).abs() < 1e-4, "chunk {chunk}, float {i}: {a} vs {b}");
        }
    }
}

#[test]
fn mono_and_stereo_mix_together() {
    let (mut c, mut m) = setup(32);
    play(&mut c, &constant(RATE, 1000, 0.25), 1);
    play(&mut c, &pcm(RATE, 2, vec![8192; 2000]), 2);
    let out = render(&mut m, 100);
    assert!(all_sane(&out));
    assert!((out[0] - 0.5).abs() < 1e-2, "{}", out[0]);
}

#[test]
fn fast_play_and_stop_cycles_do_not_leak_voices() {
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 50_000, 0.5);
    for _ in 0..500 {
        play(&mut c, &s, 1);
        c.stop_group(1);
        render(&mut m, 300);
        c.update();
    }
    render(&mut m, 1000);
    c.update();
    assert_eq!(c.voice_count(), 0);
    assert_eq!(m.active_voices(), 0);
}

#[test]
fn command_queue_overflow_is_reported_not_fatal() {
    // Nobody renders: the queue fills up; play must fail cleanly and report drops.
    let (mut c, mut m) = setup(32);
    let s = constant(RATE, 100, 0.5);
    let mut failed = 0;
    for _ in 0..3000 {
        if c.play(&s, 1, PlayOptions::default()).is_err() {
            failed += 1;
        }
    }
    assert!(failed > 0);
    assert!(c.take_dropped() > 0);
    // After the mixer catches up it works again.
    render(&mut m, 100);
    c.update();
    assert!(c.play(&s, 1, PlayOptions::default()).is_ok());
}

// ---------------------------------------------------------------------------------------
// Streaming
// ---------------------------------------------------------------------------------------

/// 11 s of a constant level at 8000 Hz: streamed.
fn long_stream(level: i16) -> Sound {
    let s = decode::load(wav_const(8000, 8000 * 11, level), Some("wav")).unwrap();
    assert!(s.is_stream());
    s
}

/// Renders until `done` says stop or the deadline passes; returns all output.
fn render_until(
    m: &mut Mixer,
    c: &mut AudioController,
    secs: u64,
    mut done: impl FnMut(&[f32], &mut AudioController) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        let out = render(m, 480);
        assert!(all_sane(&out));
        if done(&out, c) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

#[test]
fn long_file_plays_to_the_end_and_loops() {
    let s = long_stream(10_000);
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    c.play(&s, 1, o).unwrap();
    // 11 s of audio plus a bit of the second pass: real streaming speed is bounded only by
    // the worker, so wait for "loud frames >= 12 s".
    let mut loud = 0usize;
    let ok = render_until(&mut m, &mut c, 30, |out, c| {
        loud += out.chunks(2).filter(|f| f[0] > 0.01).count();
        assert!(c.update().is_empty(), "a looping stream ended");
        loud >= 12 * 48_000
    });
    assert!(ok, "only {loud} loud frames in 30 s");
    c.stop_group(1);
    render(&mut m, 1000);
    assert_eq!(c.update().len(), 1);
}

#[test]
fn restarting_streamed_music_many_times() {
    let s = long_stream(10_000);
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    // What the engine does for `Music.play(true)`: stop the group, then start again.
    for _ in 0..100 {
        c.stop_group(1);
        c.play(&s, 1, o).unwrap();
        render(&mut m, 128);
        c.update();
    }
    let ok = render_until(&mut m, &mut c, 10, |_, c| {
        c.update();
        c.playing(1) == 1
    });
    assert!(ok, "never settled on one copy: {}", c.playing(1));
    assert_eq!(m.active_voices(), 1);
}

#[test]
fn restarting_streamed_music_every_frame_keeps_voices_low() {
    // `Music.play(true)` in update(): a stop and a start per frame (60 fps = 800 frames of
    // audio), rendered without waiting for the worker.
    let s = long_stream(10_000);
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    let mut peak = 0;
    for _ in 0..200 {
        c.stop_group(1);
        c.play(&s, 1, o).unwrap();
        render(&mut m, 800);
        c.update();
        peak = peak.max(m.active_voices());
    }
    // Old copies must not pile up while the new one waits for its first samples.
    assert!(peak <= 4, "{peak} copies of one music at the same time");
}

#[test]
fn stopping_a_stream_that_has_no_samples_yet_ends_it() {
    let s = long_stream(10_000);
    for _ in 0..50 {
        let (mut c, mut m) = setup(32);
        c.play(&s, 1, PlayOptions::default()).unwrap();
        c.stop_group(1);
        // Not waiting for the worker.
        render(&mut m, 2000);
        render(&mut m, 2000);
        assert_eq!(m.active_voices(), 0, "a stopped stream is still there");
    }
}

#[test]
fn many_streamed_copies_are_limited_and_cleaned_up() {
    let s = long_stream(5000);
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        bus: Bus::Music,
        ..PlayOptions::default()
    };
    for g in 0..80 {
        c.play(&s, g, o).unwrap();
    }
    let out = render(&mut m, 480);
    assert!(all_sane(&out));
    assert_eq!(m.active_voices(), 32);
    let rejected = c
        .update()
        .iter()
        .filter(|e| e.2 == EndReason::Rejected)
        .count();
    assert_eq!(rejected, 48);
    c.stop_all();
    let ok = render_until(&mut m, &mut c, 10, |_, c| {
        c.update();
        c.voice_count() == 0
    });
    assert!(ok, "voices left: {}", c.voice_count());
}

#[test]
fn dropping_the_controller_with_streams_does_not_hang() {
    let s = long_stream(5000);
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (mut c, mut m) = setup(32);
        let o = PlayOptions {
            looped: true,
            bus: Bus::Music,
            ..PlayOptions::default()
        };
        for g in 0..10 {
            c.play(&s, g, o).unwrap();
        }
        render(&mut m, 480);
        // The game ends: the controller goes first, the mixer is still alive (device).
        drop(c);
        render(&mut m, 480);
        drop(m);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("dropping the controller hung");
    t.join().unwrap();
}

#[test]
fn dropping_the_mixer_first_then_the_controller_does_not_hang() {
    let s = long_stream(5000);
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (mut c, mut m) = setup(32);
        for g in 0..5 {
            c.play(&s, g, PlayOptions::default()).unwrap();
        }
        render(&mut m, 480);
        drop(m);
        c.update();
        drop(c);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("dropping hung");
    t.join().unwrap();
}

#[test]
fn a_stream_that_never_got_a_mixer_slot_does_not_hang_the_worker() {
    // Streams queued, never rendered, controller dropped.
    let s = long_stream(5000);
    let (tx, rx) = mpsc::channel();
    let t = std::thread::spawn(move || {
        let (mut c, _m) = setup(32);
        for g in 0..10 {
            let _ = c.play(&s, g, PlayOptions::default());
        }
        drop(c);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("dropping hung");
    t.join().unwrap();
}

#[test]
fn stream_of_a_corrupted_long_file_ends_instead_of_hanging() {
    // Valid header and first packet, then garbage: the data claims 11 s but the file stops.
    let mut bytes = wav_const(8000, 8000 * 11, 8000);
    bytes.truncate(44 + 20_000);
    let s = match decode::load(bytes, Some("wav")) {
        Ok(s) => s,
        Err(_) => return, // an error at load is fine too
    };
    let (mut c, mut m) = setup(32);
    let id = c.play(&s, 1, PlayOptions::default()).unwrap();
    let mut ended = None;
    let ok = render_until(&mut m, &mut c, 10, |_, c| {
        ended = c.update().first().copied();
        ended.is_some()
    });
    assert!(ok, "a truncated stream never ended");
    assert_eq!(ended.unwrap().0, id);
}

#[test]
fn stream_of_a_truncated_looped_file_ends_not_spins() {
    let mut bytes = wav_const(8000, 8000 * 11, 8000);
    bytes.truncate(44); // no data at all, header says 11 s
    let Ok(s) = decode::load(bytes, Some("wav")) else {
        return;
    };
    let (mut c, mut m) = setup(32);
    let o = PlayOptions {
        looped: true,
        ..PlayOptions::default()
    };
    c.play(&s, 1, o).unwrap();
    let ok = render_until(&mut m, &mut c, 10, |_, c| !c.update().is_empty());
    assert!(ok, "a looped empty stream never ended");
}

// ---------------------------------------------------------------------------------------
// Decoders
// ---------------------------------------------------------------------------------------

/// Whatever `load` says, playing the result must be safe.
fn survives(label: &str, bytes: Vec<u8>, ext: Option<&str>) -> Result<Sound, String> {
    match decode::load(bytes, ext) {
        Ok(s) => {
            let (mut c, mut m) = setup(32);
            if c.play(&s, 1, PlayOptions::default()).is_ok() {
                for _ in 0..20 {
                    let out = render(&mut m, 480);
                    assert!(all_sane(&out), "{label}: output not sane");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            Ok(s)
        }
        Err(e) => {
            let text = e.to_string();
            assert!(text.len() > 10, "{label}: error text too short: {text:?}");
            Err(text)
        }
    }
}

#[test]
fn zero_length_and_tiny_files_are_errors() {
    for ext in [Some("wav"), Some("ogg"), Some("mp3"), Some("flac"), None] {
        for bytes in [
            vec![],
            vec![0u8],
            vec![0u8; 3],
            b"RIFF".to_vec(),
            b"OggS".to_vec(),
        ] {
            let label = format!("{ext:?} {} bytes", bytes.len());
            let r = survives(&label, bytes, ext);
            assert!(r.is_err(), "{label} should be an error");
        }
    }
}

#[test]
fn text_and_random_bytes_are_errors() {
    let mut noise = Vec::new();
    let mut x = 12345u32;
    for _ in 0..4000 {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        noise.push((x >> 24) as u8);
    }
    for ext in [Some("wav"), Some("ogg"), Some("mp3")] {
        let r = survives("noise", noise.clone(), ext);
        // MP3 sync search may find a "frame" in noise; it must not panic, an error is
        // expected for wav and ogg.
        if ext != Some("mp3") {
            assert!(r.is_err(), "{ext:?}");
        }
        let r = survives(
            "text",
            b"hello, this is not a sound file at all\n".repeat(50),
            ext,
        );
        assert!(r.is_err(), "{ext:?}");
    }
}

#[test]
fn truncated_real_files_never_panic() {
    for name in ["tone_mono.wav", "tone_stereo.wav", "tone.ogg", "tone.mp3"] {
        let full = fixture(name);
        let ext = name.rsplit('.').next();
        for cut in [
            1usize,
            4,
            12,
            20,
            40,
            44,
            45,
            100,
            full.len() / 4,
            full.len() / 2,
            full.len() - 1,
        ] {
            if cut >= full.len() {
                continue;
            }
            let _ = survives(&format!("{name} cut at {cut}"), full[..cut].to_vec(), ext);
        }
    }
}

#[test]
fn truncated_data_chunks_play_what_is_there() {
    // A WAV that claims more data than the file has (an interrupted download).
    let mut bytes = wav_const(22_050, 22_050, 8000);
    bytes.truncate(44 + 4000);
    let s = survives("truncated wav", bytes, Some("wav")).expect("a cut WAV still has sound");
    match s {
        Sound::Pcm(p) => assert!((1900..=2000).contains(&p.frames()), "{}", p.frames()),
        Sound::Stream(_) => panic!("short sound streamed"),
    }
}

#[test]
fn corrupted_middle_of_real_files_never_panics() {
    for name in ["tone.ogg", "tone.mp3", "tone_mono.wav"] {
        let ext = name.rsplit('.').next();
        for seed in 0..40u32 {
            let mut b = fixture(name);
            let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
            for _ in 0..8 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (x as usize >> 4) % b.len();
                b[at] ^= (x >> 24) as u8 | 1;
            }
            let _ = survives(&format!("{name} seed {seed}"), b, ext);
        }
    }
}

#[test]
fn wrong_extensions_still_decode_or_say_so() {
    for (name, ext) in [
        ("tone.ogg", "wav"),
        ("tone.mp3", "ogg"),
        ("tone_mono.wav", "mp3"),
        ("tone.ogg", "txt"),
        ("tone.mp3", "WAV"),
    ] {
        let _ = survives(&format!("{name} as .{ext}"), fixture(name), Some(ext));
    }
    // A text file named .wav must be an error that says it is not a sound.
    let e = decode::load(b"just text".to_vec(), Some("wav")).unwrap_err();
    assert!(
        e.to_string().contains("not a WAV, OGG Vorbis or MP3"),
        "{e}"
    );
}

#[test]
fn odd_wav_variants_decode_or_fail_cleanly() {
    // 8-bit unsigned, 24-bit, 32-bit float, 4 channels, 8 channels.
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("u8 mono", wav_bytes(1, 8000, 1, 8, &[200u8; 800])),
        (
            "24-bit mono",
            wav_bytes(1, 8000, 1, 24, &[0x00, 0x00, 0x40].repeat(800)),
        ),
        (
            "f32 mono",
            wav_bytes(3, 8000, 1, 32, &0.5f32.to_le_bytes().repeat(800)),
        ),
        (
            "f32 loud mono (2.0)",
            wav_bytes(3, 8000, 1, 32, &2.0f32.to_le_bytes().repeat(800)),
        ),
        (
            "f32 nan mono",
            wav_bytes(3, 8000, 1, 32, &f32::NAN.to_le_bytes().repeat(800)),
        ),
        (
            "4 channels",
            wav_bytes(1, 8000, 4, 16, &[0x00, 0x20].repeat(3200)),
        ),
        (
            "8 channels",
            wav_bytes(1, 8000, 8, 16, &[0x00, 0x20].repeat(6400)),
        ),
        ("rate 1", wav_bytes(1, 1, 1, 16, &[0x00, 0x20].repeat(10))),
        (
            "rate 192000",
            wav_bytes(1, 192_000, 1, 16, &[0x00, 0x20].repeat(19200)),
        ),
    ];
    for (label, bytes) in cases {
        if let Ok(Sound::Pcm(p)) = survives(label, bytes, Some("wav")) {
            assert!(
                p.channels == 1 || p.channels == 2,
                "{label}: {}",
                p.channels
            );
            assert!(p.rate > 0);
        }
    }
}

#[test]
fn wav_with_zero_rate_or_zero_channels_is_an_error() {
    for (label, bytes) in [
        ("rate 0", wav_bytes(1, 0, 1, 16, &[0x00, 0x20].repeat(100))),
        (
            "0 channels",
            wav_bytes(1, 8000, 0, 16, &[0x00, 0x20].repeat(100)),
        ),
        (
            "0 bits",
            wav_bytes(1, 8000, 1, 0, &[0x00, 0x20].repeat(100)),
        ),
    ] {
        let r = survives(label, bytes, Some("wav"));
        assert!(r.is_err(), "{label}: should be an error, got {r:?}");
    }
}

#[test]
fn huge_data_size_in_the_header_is_not_trusted() {
    let mut b = wav_const(8000, 100, 8000);
    // data length 4 GB - 1.
    b[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    let s = survives("huge data size", b, Some("wav"));
    if let Ok(Sound::Pcm(p)) = s {
        assert!(p.frames() <= 100);
    }
}

#[test]
fn a_silent_sound_is_not_an_error() {
    let s = decode::load(wav_const(8000, 800, 0), Some("wav"));
    assert!(s.is_ok(), "{s:?}");
}

#[test]
fn full_scale_negative_sample_stays_in_range() {
    let data: Vec<u8> = std::iter::repeat_n(i16::MIN.to_le_bytes(), 800)
        .flatten()
        .collect();
    let s = decode::load(wav_bytes(1, 48_000, 1, 16, &data), Some("wav")).unwrap();
    let (mut c, mut m) = setup(32);
    c.play(&s, 1, PlayOptions::default()).unwrap();
    let out = render(&mut m, 400);
    assert!(all_sane(&out));
    assert!(out[10] < -0.5);
}
