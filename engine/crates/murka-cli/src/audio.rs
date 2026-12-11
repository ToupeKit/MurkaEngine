//! Desktop audio output (`docs/ARCHITECTURE.md` §9): a cpal stream on the default output
//! device (ALSA; PipeWire and PulseAudio through their ALSA plugins) whose callback renders
//! the game's [`Mixer`].
//!
//! No device, or one that cannot be opened, is not an error: the game runs silently with a
//! warning (its mixer stays in the game, which renders it into nothing).

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, OutputCallbackInfo, SampleFormat, SizedSample, StreamConfig};
use murka_audio::Mixer;
use murka_i18n::t;
use murka_runtime::Player;

/// Frames rendered per mixer call; a longer device buffer is filled in several calls.
const CHUNK_FRAMES: usize = 1024;

/// A running output stream; the sound stops when it is dropped.
pub struct AudioOutput {
    _stream: cpal::Stream,
}

/// Starts sound output for `player`. `None` (after a warning) when there is no usable
/// device.
pub fn start(player: &mut Player) -> Option<AudioOutput> {
    match open(player) {
        Ok(output) => Some(output),
        Err(e) => {
            eprintln!("murka: warning: {}", t!(CliAudioNoSound, reason = e));
            None
        }
    }
}

fn open(player: &mut Player) -> Result<AudioOutput, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| t!(CliAudioNoDevice))?;
    let supported = device
        .default_output_config()
        .map_err(|e| t!(CliAudioNoFormat, error = e.to_string()))?;
    let format = supported.sample_format();
    let config = supported.config();
    let mut mixer = player
        .game_mut()
        .take_mixer()
        .ok_or_else(|| t!(CliAudioMixerInUse))?;
    mixer.set_output_rate(config.sample_rate);
    let built = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, mixer),
        SampleFormat::I16 => build::<i16>(&device, &config, mixer),
        SampleFormat::U16 => build::<u16>(&device, &config, mixer),
        SampleFormat::I32 => build::<i32>(&device, &config, mixer),
        SampleFormat::F64 => build::<f64>(&device, &config, mixer),
        other => Err(Box::new((
            t!(CliAudioBadSampleFormat, format = other.to_string()),
            Some(mixer),
        ))),
    };
    let stream = match built {
        Ok(stream) => stream,
        Err(failed) => {
            let (message, mixer) = *failed;
            // Back to the game, so sounds still start and end without a device.
            if let Some(mixer) = mixer {
                player.game_mut().return_mixer(mixer);
            }
            return Err(message);
        }
    };
    stream
        .play()
        .map_err(|e| t!(CliAudioCannotStart, error = e.to_string()))?;
    Ok(AudioOutput { _stream: stream })
}

/// Builds the stream; gives the mixer back if that fails before the callback owns it.
fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mixer: Mixer,
) -> Result<cpal::Stream, Box<(String, Option<Mixer>)>>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = usize::from(config.channels.max(1));
    // The callback needs the mixer by value; it comes back through this slot if the stream
    // cannot be built (cpal drops the callback then, so keep a way out).
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(mixer)));
    let in_callback = std::sync::Arc::clone(&slot);
    let mut mixer: Option<Mixer> = None;
    let mut stereo = vec![0.0f32; CHUNK_FRAMES * 2];
    let callback = move |out: &mut [T], _: &OutputCallbackInfo| {
        if mixer.is_none() {
            // Once, on the first callback: take the mixer out of the slot (`try_lock`
            // never blocks; nobody else holds it while the stream runs).
            mixer = in_callback.try_lock().ok().and_then(|mut m| m.take());
        }
        let Some(m) = mixer.as_mut() else {
            out.fill(T::from_sample(0.0));
            return;
        };
        render_into(m, out, channels, &mut stereo);
    };
    let errors = |e: cpal::Error| {
        eprintln!(
            "murka: warning: {}",
            t!(CliAudioOutputError, error = e.to_string())
        )
    };
    match device.build_output_stream::<T, _, _>(*config, callback, errors, None) {
        Ok(stream) => Ok(stream),
        Err(e) => {
            let message = t!(CliAudioCannotOpen, error = e.to_string());
            Err(Box::new((
                message,
                slot.lock().ok().and_then(|mut m| m.take()),
            )))
        }
    }
}

/// Renders the mixer (stereo) into a device buffer of `channels` channels.
fn render_into<T>(mixer: &mut Mixer, out: &mut [T], channels: usize, stereo: &mut [f32])
where
    T: SizedSample + FromSample<f32>,
{
    for block in out.chunks_mut(CHUNK_FRAMES * channels) {
        let frames = block.len() / channels;
        let buf = &mut stereo[..frames * 2];
        mixer.render(buf);
        for (frame, s) in block.chunks_exact_mut(channels).zip(buf.chunks_exact(2)) {
            if channels == 1 {
                frame[0] = T::from_sample((s[0] + s[1]) * 0.5);
            } else {
                frame[0] = T::from_sample(s[0]);
                frame[1] = T::from_sample(s[1]);
                for extra in &mut frame[2..] {
                    *extra = T::from_sample(0.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_goes_to_any_channel_count() {
        let (_c, mut m) = murka_audio::channel(4);
        let mut stereo = vec![0.0; CHUNK_FRAMES * 2];
        for channels in [1usize, 2, 6] {
            let mut out = vec![1.0f32; 3000 * channels];
            render_into(&mut m, &mut out, channels, &mut stereo);
            assert!(out.iter().all(|&s| s == 0.0), "{channels}");
        }
        let mut out = vec![1i16; 100];
        render_into(&mut m, &mut out, 2, &mut stereo);
        assert!(out.iter().all(|&s| s == 0));
    }
}
