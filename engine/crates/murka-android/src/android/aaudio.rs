//! AAudio output of the player (`docs/ARCHITECTURE.md` §9, §13.3): a float, low-latency,
//! shared output stream whose data callback renders the game's [`Mixer`].
//!
//! - The stream stops when the activity pauses and starts again when it resumes.
//! - When the device goes away (`AAUDIO_ERROR_DISCONNECTED`: headphones unplugged, a
//!   Bluetooth device switched off), the error callback starts a thread that closes the old
//!   stream and opens a new one on the new default device; AAudio forbids closing a stream
//!   from its own callbacks.
//!
//! The mixer lives in [`Shared`]. Only the data callback of the open stream touches it, or
//! a thread that holds the `stream` lock while no stream is open (to set the new rate).

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};

use murka_audio::Mixer;

use super::ffi::*;
use crate::logcat;

/// Frames rendered per mixer call when the device has more than two channels.
const CHUNK_FRAMES: usize = 1024;

/// The open stream (a raw pointer the AAudio calls take).
struct Stream(*mut AAudioStream);

// SAFETY: an AAudio stream handle may be used from any thread; every use goes through the
// `Shared::stream` mutex (control calls) or is the stream's own callback.
unsafe impl Send for Stream {}

struct State {
    stream: Option<Stream>,
    /// The activity is paused: a reopened stream stays stopped.
    paused: bool,
}

struct Shared {
    state: Mutex<State>,
    /// See the module comment for who may touch it.
    mixer: UnsafeCell<Mixer>,
    /// Channels of the open stream (written under the `state` lock before the stream
    /// starts, read by its callback).
    channels: UnsafeCell<usize>,
    /// Stereo scratch for devices with another channel count.
    scratch: UnsafeCell<Vec<f32>>,
}

// SAFETY: `mixer`, `channels` and `scratch` are used by one thread at a time: the data
// callback of the open stream, or a thread holding `state` while no stream is open (AAudio
// runs no callback of a closed stream, and only one stream is open at a time).
unsafe impl Sync for Shared {}
// SAFETY: as above; the mixer itself is `Send`.
unsafe impl Send for Shared {}

/// The player's sound output.
pub struct AudioOutput {
    shared: Arc<Shared>,
}

fn result_text(r: aaudio_result_t) -> String {
    // SAFETY: AAudio_convertResultToText returns a static NUL-terminated string (or null).
    let text = unsafe { AAudio_convertResultToText(r) };
    if text.is_null() {
        return format!("error {r}");
    }
    // SAFETY: non-null, static and NUL-terminated (see above).
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

fn check(r: aaudio_result_t, what: &str) -> Result<(), String> {
    if r == AAUDIO_OK {
        Ok(())
    } else {
        Err(format!("{what}: {}", result_text(r)))
    }
}

unsafe extern "C" fn data_callback(
    _stream: *mut AAudioStream,
    user_data: *mut c_void,
    audio_data: *mut c_void,
    num_frames: i32,
) -> i32 {
    let ok = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `user_data` is the `Shared` of the `AudioOutput` that opened this stream;
        // it outlives the stream (the stream is closed before the last `Arc` goes).
        let shared = unsafe { &*(user_data as *const Shared) };
        let frames = usize::try_from(num_frames).unwrap_or(0);
        // SAFETY: only this callback uses these while the stream is open (module comment).
        let (mixer, channels, scratch) = unsafe {
            (
                &mut *shared.mixer.get(),
                *shared.channels.get(),
                &mut *shared.scratch.get(),
            )
        };
        // SAFETY: AAudio passes a buffer of `num_frames * channels` floats (the stream's
        // format is float, checked when it opened).
        let out =
            unsafe { std::slice::from_raw_parts_mut(audio_data as *mut f32, frames * channels) };
        render(mixer, out, channels, scratch);
    }));
    if ok.is_ok() {
        AAUDIO_CALLBACK_RESULT_CONTINUE
    } else {
        AAUDIO_CALLBACK_RESULT_STOP
    }
}

/// Renders stereo into a buffer of `channels` channels.
fn render(mixer: &mut Mixer, out: &mut [f32], channels: usize, scratch: &mut [f32]) {
    if channels == 2 {
        mixer.render(out);
        return;
    }
    for block in out.chunks_mut(CHUNK_FRAMES * channels) {
        let frames = block.len() / channels;
        let stereo = &mut scratch[..frames * 2];
        mixer.render(stereo);
        for (frame, s) in block.chunks_exact_mut(channels).zip(stereo.chunks_exact(2)) {
            if channels == 1 {
                frame[0] = (s[0] + s[1]) * 0.5;
            } else {
                frame[0] = s[0];
                frame[1] = s[1];
                frame[2..].fill(0.0);
            }
        }
    }
}

unsafe extern "C" fn error_callback(
    stream: *mut AAudioStream,
    user_data: *mut c_void,
    error: aaudio_result_t,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if error != AAUDIO_ERROR_DISCONNECTED {
            logcat::write_engine_message(&format!("warning: audio output: {}", result_text(error)));
            return;
        }
        // SAFETY: as in `data_callback`; a clone of the `Arc` keeps it alive for the thread.
        let shared = unsafe {
            Arc::increment_strong_count(user_data as *const Shared);
            Arc::from_raw(user_data as *const Shared)
        };
        let lost = stream as usize;
        // Closing the stream from its own callback is not allowed: another thread does it.
        let spawned = std::thread::Builder::new()
            .name("murka-audio-reopen".to_owned())
            .spawn(move || {
                let mut state = lock(&shared);
                if state.stream.as_ref().map(|s| s.0 as usize) != Some(lost) {
                    // Already replaced or closed.
                    return;
                }
                close(&mut state);
                match open(&shared, &mut state) {
                    Ok(()) => logcat::info("audio output moved to the new device"),
                    Err(e) => {
                        // `resume` tries again.
                        close(&mut state);
                        logcat::write_engine_message(&format!(
                            "warning: no sound after the audio device changed: {e}"
                        ));
                    }
                }
            });
        if let Err(e) = spawned {
            logcat::write_engine_message(&format!("warning: cannot reopen audio: {e}"));
        }
    }));
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    // A panic while holding the lock leaves a consistent state (the stream is either open
    // or not), so a poisoned lock is used as it is.
    shared
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Stops and closes the open stream (its callbacks have ended when this returns).
fn close(state: &mut State) {
    if let Some(Stream(s)) = state.stream.take() {
        // SAFETY: `s` is an open stream owned by `state`; it is not used after closing.
        unsafe {
            AAudioStream_requestStop(s);
            AAudioStream_close(s);
        }
    }
}

/// Opens a stream on the default output device; starts it unless paused. Needs the `state`
/// lock and no open stream.
fn open(shared: &Arc<Shared>, state: &mut State) -> Result<(), String> {
    debug_assert!(state.stream.is_none());
    let user = Arc::as_ptr(shared) as *mut c_void;
    let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
    // SAFETY: plain AAudio builder calls on a builder this function owns and deletes; the
    // callbacks get `user`, which stays valid while the stream is open (see
    // `data_callback`).
    let stream = unsafe {
        check(
            AAudio_createStreamBuilder(&mut builder),
            "cannot create an audio stream builder",
        )?;
        AAudioStreamBuilder_setDirection(builder, AAUDIO_DIRECTION_OUTPUT);
        AAudioStreamBuilder_setFormat(builder, AAUDIO_FORMAT_PCM_FLOAT);
        AAudioStreamBuilder_setChannelCount(builder, 2);
        AAudioStreamBuilder_setSharingMode(builder, AAUDIO_SHARING_MODE_SHARED);
        AAudioStreamBuilder_setPerformanceMode(builder, AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
        AAudioStreamBuilder_setDataCallback(builder, data_callback, user);
        AAudioStreamBuilder_setErrorCallback(builder, error_callback, user);
        let mut stream: *mut AAudioStream = std::ptr::null_mut();
        let opened = AAudioStreamBuilder_openStream(builder, &mut stream);
        AAudioStreamBuilder_delete(builder);
        check(opened, "cannot open the audio output")?;
        stream
    };
    // SAFETY: `stream` was just opened and is not started yet, so no callback runs.
    let (rate, channels, format) = unsafe {
        (
            AAudioStream_getSampleRate(stream),
            AAudioStream_getChannelCount(stream),
            AAudioStream_getFormat(stream),
        )
    };
    let channels = usize::try_from(channels).unwrap_or(0);
    if format != AAUDIO_FORMAT_PCM_FLOAT || channels == 0 || rate <= 0 {
        // SAFETY: the stream is open and not started; closed once here.
        unsafe { AAudioStream_close(stream) };
        return Err(format!(
            "the audio output has no float format (format {format}, {channels} channels, {rate} Hz)"
        ));
    }
    // SAFETY: no stream is open whose callback could use these (we hold `state`, and the
    // new stream has not started).
    unsafe {
        (*shared.mixer.get()).set_output_rate(u32::try_from(rate).unwrap_or(48_000));
        *shared.channels.get() = channels;
    }
    state.stream = Some(Stream(stream));
    if !state.paused {
        // SAFETY: an open stream owned by `state`.
        let started = unsafe { AAudioStream_requestStart(stream) };
        check(started, "cannot start the audio output")?;
    }
    logcat::info(&format!("audio output: {rate} Hz, {channels} channels"));
    Ok(())
}

impl AudioOutput {
    /// Opens and starts the output. On failure the mixer comes back with the message.
    pub fn open(mixer: Mixer) -> Result<AudioOutput, Box<(String, Option<Mixer>)>> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                stream: None,
                paused: false,
            }),
            mixer: UnsafeCell::new(mixer),
            channels: UnsafeCell::new(2),
            scratch: UnsafeCell::new(vec![0.0; CHUNK_FRAMES * 2]),
        });
        let opened = {
            let mut state = lock(&shared);
            let r = open(&shared, &mut state);
            if r.is_err() {
                close(&mut state);
            }
            r
        };
        match opened {
            Ok(()) => Ok(AudioOutput { shared }),
            // A reopen thread could hold a clone only after a stream ran.
            Err(e) => Err(Box::new((
                e,
                Arc::try_unwrap(shared).ok().map(|s| s.mixer.into_inner()),
            ))),
        }
    }

    /// The activity paused: the stream stops.
    pub fn pause(&self) {
        let mut state = lock(&self.shared);
        state.paused = true;
        if let Some(Stream(s)) = state.stream.as_ref() {
            // SAFETY: an open stream owned by `state`.
            let r = unsafe { AAudioStream_requestStop(*s) };
            if r != AAUDIO_OK {
                logcat::write_engine_message(&format!(
                    "warning: cannot stop the audio output: {}",
                    result_text(r)
                ));
            }
        }
    }

    /// The activity is back: the stream starts again (or a new one opens, if the device
    /// went away while paused).
    pub fn resume(&self) {
        let mut state = lock(&self.shared);
        state.paused = false;
        let started = state.stream.as_ref().map(|Stream(s)| {
            // SAFETY: an open stream owned by `state`.
            unsafe { AAudioStream_requestStart(*s) }
        });
        if started == Some(AAUDIO_OK) {
            return;
        }
        close(&mut state);
        if let Err(e) = open(&self.shared, &mut state) {
            close(&mut state);
            logcat::write_engine_message(&format!("warning: no sound: {e}"));
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        // Closed before `Shared` can go: no callback runs after this.
        let mut state = lock(&self.shared);
        state.paused = true;
        close(&mut state);
    }
}
