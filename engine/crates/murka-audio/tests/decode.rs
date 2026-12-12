//! Decoder tests on tiny synthetic fixtures (`tests/fixtures/README.md`).

use murka_audio::{DecodeError, Sound, decode};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn pcm(name: &str) -> std::sync::Arc<murka_audio::PcmSound> {
    let ext = name.rsplit('.').next();
    match decode::load(fixture(name), ext).unwrap() {
        Sound::Pcm(p) => p,
        Sound::Stream(_) => panic!("{name} should be decoded at load"),
    }
}

fn peak(samples: &[i16]) -> f64 {
    samples
        .iter()
        .map(|&s| f64::from(s).abs())
        .fold(0.0, f64::max)
        / 32768.0
}

#[test]
fn wav_mono() {
    let p = pcm("tone_mono.wav");
    assert_eq!((p.rate, p.channels), (22050, 1));
    assert_eq!(p.frames(), 2205);
    assert!((peak(&p.samples) - 0.5).abs() < 0.01);
}

#[test]
fn wav_stereo_keeps_both_channels() {
    let p = pcm("tone_stereo.wav");
    assert_eq!((p.rate, p.channels), (44100, 2));
    assert_eq!(p.frames(), 2205);
    let left: Vec<i16> = p.samples.iter().step_by(2).copied().collect();
    let right: Vec<i16> = p.samples.iter().skip(1).step_by(2).copied().collect();
    assert!((peak(&left) - 0.5).abs() < 0.01);
    assert_eq!(peak(&right), 0.0);
}

#[test]
fn ogg_vorbis() {
    let p = pcm("tone.ogg");
    assert_eq!((p.rate, p.channels), (22050, 1));
    assert!((p.duration() - 0.5).abs() < 0.03, "{}", p.duration());
    assert!((peak(&p.samples) - 0.5).abs() < 0.1, "{}", peak(&p.samples));
}

#[test]
fn mp3_with_an_id3_tag() {
    let p = pcm("tone.mp3");
    assert_eq!((p.rate, p.channels), (22050, 1));
    // Gapless: the encoder's delay and padding are cut off.
    assert!((p.duration() - 0.5).abs() < 0.06, "{}", p.duration());
    assert!((peak(&p.samples) - 0.5).abs() < 0.1, "{}", peak(&p.samples));
}

#[test]
fn the_extension_is_only_a_hint() {
    // An OGG file named .mp3 still plays.
    assert!(decode::load(fixture("tone.ogg"), Some("mp3")).is_ok());
    assert!(decode::load(fixture("tone.ogg"), None).is_ok());
}

#[test]
fn broken_and_empty_files_are_errors() {
    let e = decode::load(fixture("broken.ogg"), Some("ogg")).unwrap_err();
    assert!(matches!(e, DecodeError::Unsupported(_)), "{e:?}");
    assert!(e.to_string().contains("not a WAV, OGG Vorbis or MP3"));
    assert!(decode::load(Vec::new(), Some("wav")).is_err());
    // A WAV header without samples.
    let mut empty = fixture("tone_mono.wav");
    empty.truncate(44);
    empty[40..44].copy_from_slice(&0u32.to_le_bytes());
    assert!(decode::load(empty, Some("wav")).is_err());
}

#[test]
fn long_sounds_are_streamed() {
    for name in ["tone_mono.wav", "tone.ogg", "tone.mp3"] {
        let ext = name.rsplit('.').next();
        let s = decode::load_with_threshold(fixture(name), ext, 0.05).unwrap();
        match s {
            Sound::Stream(e) => {
                assert_eq!((e.rate, e.channels), (22050, 1), "{name}");
            }
            Sound::Pcm(_) => panic!("{name} should be streamed"),
        }
    }
    assert!(
        decode::load(fixture("tone.ogg"), Some("ogg"))
            .unwrap()
            .duration()
            .is_some()
    );
}

/// A 16-bit mono RIFF/WAVE file with any header rate.
fn wav_with_rate(rate: u32, frames: usize) -> Vec<u8> {
    let data = [0x00u8, 0x20].repeat(frames);
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&rate.wrapping_mul(2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    b
}

// Audit A4: a header rate of billions of Hz would make the music ring buffer (half a second
// of samples) gigabytes and the mixer's resampling loop billions of steps per frame.
#[test]
fn absurd_sample_rates_are_refused() {
    for rate in [decode::MAX_SAMPLE_RATE + 1, 4_000_000_000, u32::MAX] {
        for threshold in [10.0, 0.0] {
            let r = decode::load_with_threshold(wav_with_rate(rate, 64), Some("wav"), threshold);
            assert!(
                matches!(r, Err(DecodeError::Unsupported(_))),
                "rate {rate}: {r:?}"
            );
        }
    }
    let ok = decode::load(wav_with_rate(decode::MAX_SAMPLE_RATE, 64), Some("wav")).unwrap();
    assert_eq!(ok.rate(), decode::MAX_SAMPLE_RATE);
}
