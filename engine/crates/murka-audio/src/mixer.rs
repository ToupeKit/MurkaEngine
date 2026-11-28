//! The mixer (`docs/ARCHITECTURE.md` §9): voices of decoded or streamed sounds mixed into
//! interleaved stereo `f32` at the device rate, with linear resampling, per-voice volume
//! and pan, looping, the master / music / effects buses and a soft limiter.
//!
//! [`Mixer::render`] runs on the device's audio callback thread and is real-time safe: it
//! never allocates, locks or does I/O. Commands arrive on a lock-free queue; sounds that a
//! voice no longer needs go back to the game thread in [`Event`]s, so their memory is freed
//! there and not in the callback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rtrb::{Consumer, Producer};

use crate::decode::PcmSound;

/// Default number of voices that play at the same time.
pub const MAX_VOICES: usize = 32;

/// Length of a volume change (and of the fade of stop and pause), in output frames:
/// about 5 ms at 48 kHz, short enough to feel instant and long enough not to click.
const RAMP_FRAMES: u32 = 256;

/// The loudest gain a voice, bus or the master can have (+24 dB): larger (and infinite)
/// gains are cut to this, so a sum of voices always stays finite.
pub const MAX_GAIN: f32 = 16.0;

/// A gain the mixer can use: NaN and negative values are silence, infinity is
/// [`MAX_GAIN`].
fn sane_gain(gain: f32) -> f32 {
    if gain.is_nan() {
        0.0
    } else {
        gain.clamp(0.0, MAX_GAIN)
    }
}

/// A pan the mixer can use: -1 to 1, center for NaN.
fn sane_pan(pan: f32) -> f32 {
    if pan.is_nan() {
        0.0
    } else {
        pan.clamp(-1.0, 1.0)
    }
}

/// Where the limiter starts bending the curve (below it the signal is untouched).
const LIMIT_KNEE: f32 = 0.8;

/// A mixer bus. The master bus is applied to everything after the other two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bus {
    Music = 0,
    Effects = 1,
}

/// The samples of a voice.
pub enum Source {
    Pcm(Arc<PcmSound>),
    Stream(StreamSource),
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Source::Pcm(p) => write!(f, "Pcm({} frames)", p.frames()),
            Source::Stream(s) => write!(f, "Stream({} Hz)", s.rate),
        }
    }
}

/// The reading end of a music stream filled by the worker thread.
pub struct StreamSource {
    pub(crate) samples: Consumer<f32>,
    /// Set by the worker after the last sample is in the ring buffer.
    pub(crate) done: Arc<AtomicBool>,
    pub(crate) rate: u32,
    pub(crate) channels: u16,
}

/// What a voice plays and how.
#[derive(Debug)]
pub struct PlayRequest {
    pub voice: u32,
    /// The sound the voice belongs to: group commands act on every voice of a group.
    pub group: u32,
    pub source: Source,
    /// Start again from the beginning at the end (decoded sounds; streams loop in the
    /// worker).
    pub looped: bool,
    /// Linear gain.
    pub gain: f32,
    /// -1 left, 0 center, 1 right.
    pub pan: f32,
    pub bus: Bus,
}

/// A command from the game thread.
#[derive(Debug)]
pub enum Command {
    Play(PlayRequest),
    StopGroup(u32),
    PauseGroup(u32),
    ResumeGroup(u32),
    /// Linear gain of every voice of the group.
    GroupGain(u32, f32),
    BusGain(Bus, f32),
    MasterGain(f32),
    StopAll,
    /// The engine is paused (app in the background): silence, nothing moves on.
    Paused(bool),
    /// The game is paused (`game.paused`): every voice fades out and waits where it is, and
    /// voices started meanwhile wait from the start. Their own pause (`PauseGroup`) is kept.
    GamePaused(bool),
}

/// Why a voice ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Finished,
    Stopped,
    /// Taken over by a new sound because all voices were busy.
    Stolen,
    /// Not started: all voices were busy with looping sounds.
    Rejected,
}

/// A message from the mixer to the game thread.
#[derive(Debug)]
pub enum Event {
    /// The voice is gone; its source comes back so its memory is freed on the game thread.
    Ended {
        voice: u32,
        group: u32,
        reason: EndReason,
        source: Source,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Playing,
    /// Fading out, then paused.
    Pausing,
    Paused,
    /// Fading out, then removed.
    Stopping,
}

/// One step of reading a source.
enum Fetch {
    Frame([f32; 2]),
    /// A stream whose worker is behind: nothing to read yet.
    Starved,
    End,
}

struct Voice {
    id: u32,
    group: u32,
    source: Source,
    looped: bool,
    bus: Bus,
    pan: f32,
    /// The gain set by the game.
    gain: f32,
    /// The gain applied now (ramps towards the target).
    current: f32,
    step: f32,
    ramp_left: u32,
    state: State,
    /// Next frame of a decoded sound.
    position: usize,
    /// Linear interpolation between `prev` and `next` at `frac`.
    prev: [f32; 2],
    next: [f32; 2],
    frac: f64,
    primed: bool,
    /// The source has ended; the last frame is being played out.
    draining: bool,
    ended: bool,
    /// The game is paused: silent and waiting (see [`Command::GamePaused`]).
    held: bool,
    /// Start order, for stealing the oldest voice.
    serial: u64,
}

impl Voice {
    fn target(&self) -> f32 {
        match self.state {
            State::Playing if !self.held => self.gain,
            State::Playing | State::Pausing | State::Paused | State::Stopping => 0.0,
        }
    }

    fn retarget(&mut self) {
        let target = self.target();
        if !self.primed || target == self.current {
            // Nothing was heard yet (a stream may still wait for its first samples), or
            // nothing changes: no fade.
            self.current = target;
            self.ramp_left = 0;
            self.step = 0.0;
            return;
        }
        self.ramp_left = RAMP_FRAMES;
        self.step = (target - self.current) / RAMP_FRAMES as f32;
    }

    fn rate(&self) -> u32 {
        match &self.source {
            Source::Pcm(p) => p.rate,
            Source::Stream(s) => s.rate,
        }
    }

    fn fetch(&mut self) -> Fetch {
        match &mut self.source {
            Source::Pcm(pcm) => {
                let channels = usize::from(pcm.channels.max(1));
                let frames = pcm.samples.len() / channels;
                if self.position >= frames {
                    if self.looped && frames > 0 {
                        self.position = 0;
                    } else {
                        return Fetch::End;
                    }
                }
                let i = self.position * channels;
                self.position += 1;
                let s = |k: usize| f32::from(pcm.samples[i + k]) / 32768.0;
                if channels == 1 {
                    let v = s(0);
                    Fetch::Frame([v, v])
                } else {
                    Fetch::Frame([s(0), s(1)])
                }
            }
            Source::Stream(stream) => {
                let channels = usize::from(stream.channels.clamp(1, 2));
                if stream.samples.slots() < channels {
                    return if stream.done.load(Ordering::Acquire) && stream.samples.slots() == 0 {
                        Fetch::End
                    } else {
                        Fetch::Starved
                    };
                }
                let mut frame = [0.0; 2];
                for slot in frame.iter_mut().take(channels) {
                    *slot = stream.samples.pop().unwrap_or(0.0);
                }
                if channels == 1 {
                    frame[1] = frame[0];
                }
                Fetch::Frame(frame)
            }
        }
    }

    /// Reads the first two frames. `false` while a stream has nothing yet.
    fn prime(&mut self) -> bool {
        if self.primed {
            return true;
        }
        match self.fetch() {
            Fetch::Frame(f) => self.prev = f,
            Fetch::Starved => return false,
            Fetch::End => {
                self.ended = true;
                return false;
            }
        }
        self.next = match self.fetch() {
            Fetch::Frame(f) => f,
            // A one-frame sound, or a stream that has only one frame so far (rare): the
            // interpolation ends in silence.
            Fetch::Starved | Fetch::End => [0.0; 2],
        };
        self.primed = true;
        true
    }

    /// Mixes the voice into `out` (interleaved stereo). `ratio` is source frames per output
    /// frame; `bus` the bus gain (start and end of this buffer, interpolated).
    fn mix(&mut self, out: &mut [f32], ratio: f64, bus: (f32, f32)) {
        if self.state == State::Paused || self.ended {
            return;
        }
        if self.ramp_left == 0 {
            // A stop or pause without a fade (see `retarget`) takes effect at once, also for
            // a stream that has no samples yet; a voice held by the game's pause waits here
            // without reading.
            match self.state {
                State::Stopping => {
                    self.ended = true;
                    return;
                }
                State::Pausing => {
                    self.state = State::Paused;
                    return;
                }
                State::Playing if self.held => return,
                State::Playing | State::Paused => {}
            }
        }
        if !self.prime() {
            return;
        }
        // Constant-power pan law.
        let angle = (self.pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let (pan_l, pan_r) = (
            angle.cos() * std::f32::consts::SQRT_2,
            angle.sin() * std::f32::consts::SQRT_2,
        );
        let frames = out.len() / 2;
        let bus_step = if frames > 0 {
            (bus.1 - bus.0) / frames as f32
        } else {
            0.0
        };
        let mut bus_gain = bus.0;
        for frame in out.chunks_exact_mut(2) {
            if self.ramp_left > 0 {
                self.current += self.step;
                self.ramp_left -= 1;
                if self.ramp_left == 0 {
                    self.current = self.target();
                    match self.state {
                        State::Pausing => {
                            self.state = State::Paused;
                            return;
                        }
                        State::Stopping => {
                            self.ended = true;
                            return;
                        }
                        // Faded out for the game's pause: wait here.
                        State::Playing if self.held => return,
                        State::Playing | State::Paused => {}
                    }
                }
            }
            let t = self.frac as f32;
            let g = self.current * bus_gain;
            bus_gain += bus_step;
            frame[0] += (self.prev[0] + (self.next[0] - self.prev[0]) * t) * g * pan_l;
            frame[1] += (self.prev[1] + (self.next[1] - self.prev[1]) * t) * g * pan_r;
            self.frac += ratio;
            while self.frac >= 1.0 {
                match self.fetch() {
                    Fetch::Frame(f) => {
                        self.frac -= 1.0;
                        self.prev = self.next;
                        self.next = f;
                    }
                    Fetch::Starved => {
                        // Wait for the worker at this position (a short gap, no skip).
                        self.frac = self.frac.min(1.0);
                        return;
                    }
                    Fetch::End => {
                        if self.draining {
                            self.ended = true;
                            return;
                        }
                        // Play out the last frame, sliding into silence.
                        self.draining = true;
                        self.frac -= 1.0;
                        self.prev = self.next;
                        self.next = [0.0; 2];
                    }
                }
            }
        }
    }
}

/// The soft limiter: unchanged below [`LIMIT_KNEE`], then bent smoothly so that the output
/// never goes past 1.
fn limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= LIMIT_KNEE {
        return x;
    }
    let room = 1.0 - LIMIT_KNEE;
    if a.is_nan() {
        return 0.0;
    }
    let over = (a - LIMIT_KNEE) / room;
    // x / (1 + x) = 1 - 1 / (1 + x) has slope 1 at 0 and tends to 1: continuous in value and
    // slope at the knee (written so that infinity gives 1, not NaN).
    let bent = LIMIT_KNEE + room * (1.0 - 1.0 / (1.0 + over));
    bent.copysign(x)
}

/// The mixer. Created with [`crate::channel`]; moved to the audio callback.
pub struct Mixer {
    commands: Consumer<Command>,
    events: Producer<Event>,
    voices: Vec<Voice>,
    max_voices: usize,
    rate: u32,
    bus_gain: [f32; 2],
    bus_applied: [f32; 2],
    master_gain: f32,
    master_applied: f32,
    paused: bool,
    /// The game is paused (see [`Command::GamePaused`]).
    held: bool,
    serial: u64,
    /// Sources that could not be sent back (full event queue), kept until there is room,
    /// so they are never freed on this thread.
    pending: Vec<Event>,
}

impl Mixer {
    pub(crate) fn new(
        commands: Consumer<Command>,
        events: Producer<Event>,
        max_voices: usize,
        rate: u32,
    ) -> Mixer {
        let max_voices = max_voices.max(1);
        Mixer {
            commands,
            events,
            voices: Vec::with_capacity(max_voices),
            max_voices,
            rate: rate.max(1),
            bus_gain: [1.0; 2],
            bus_applied: [1.0; 2],
            master_gain: 1.0,
            master_applied: 1.0,
            paused: false,
            held: false,
            serial: 0,
            pending: Vec::with_capacity(max_voices * 2),
        }
    }

    /// The output rate in frames per second. Set it before the first [`Mixer::render`] (and
    /// again when a new device stream has another rate); not from the callback.
    pub fn set_output_rate(&mut self, rate: u32) {
        self.rate = rate.max(1);
    }

    pub fn output_rate(&self) -> u32 {
        self.rate
    }

    /// Voices playing or paused now (as of the last render).
    pub fn active_voices(&self) -> usize {
        self.voices.len()
    }

    fn send(&mut self, event: Event) {
        if let Err(rtrb::PushError::Full(event)) = self.events.push(event) {
            if self.pending.len() < self.pending.capacity() {
                self.pending.push(event);
            } else {
                // Never reached with the queue sizes of `channel` unless the game thread
                // stops reading; then forget the source rather than free it here.
                std::mem::forget(event);
            }
        }
    }

    fn end_voice(&mut self, index: usize, reason: EndReason) {
        let v = self.voices.swap_remove(index);
        self.send(Event::Ended {
            voice: v.id,
            group: v.group,
            reason,
            source: v.source,
        });
    }

    fn play(&mut self, r: PlayRequest) {
        if self.voices.len() >= self.max_voices {
            // Steal the oldest voice that does not loop (an effect that is almost over).
            let oldest = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| !v.looped && !matches!(v.source, Source::Stream(_)))
                .min_by_key(|(_, v)| v.serial)
                .map(|(i, _)| i);
            match oldest {
                Some(i) => self.end_voice(i, EndReason::Stolen),
                None => {
                    self.send(Event::Ended {
                        voice: r.voice,
                        group: r.group,
                        reason: EndReason::Rejected,
                        source: r.source,
                    });
                    return;
                }
            }
        }
        self.serial += 1;
        let mut v = Voice {
            id: r.voice,
            group: r.group,
            source: r.source,
            looped: r.looped,
            bus: r.bus,
            pan: sane_pan(r.pan),
            gain: sane_gain(r.gain),
            current: 0.0,
            step: 0.0,
            ramp_left: 0,
            state: State::Playing,
            position: 0,
            prev: [0.0; 2],
            next: [0.0; 2],
            frac: 0.0,
            primed: false,
            draining: false,
            ended: false,
            held: self.held,
            serial: self.serial,
        };
        // Start at full gain: sounds begin at a zero crossing far more often than they end
        // at one, and a fade-in would soften drum hits.
        v.current = v.target();
        self.voices.push(v);
    }

    fn for_group(&mut self, group: u32, f: impl Fn(&mut Voice)) {
        for v in self.voices.iter_mut().filter(|v| v.group == group) {
            f(v);
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Play(r) => self.play(r),
            Command::StopGroup(g) => self.for_group(g, |v| {
                v.state = State::Stopping;
                v.retarget();
            }),
            Command::PauseGroup(g) => self.for_group(g, |v| {
                if v.state == State::Playing {
                    v.state = State::Pausing;
                    v.retarget();
                }
            }),
            Command::ResumeGroup(g) => self.for_group(g, |v| {
                if matches!(v.state, State::Paused | State::Pausing) {
                    v.state = State::Playing;
                    v.retarget();
                }
            }),
            Command::GroupGain(g, gain) => self.for_group(g, |v| {
                v.gain = sane_gain(gain);
                if v.state == State::Playing {
                    v.retarget();
                }
            }),
            Command::BusGain(bus, gain) => self.bus_gain[bus as usize] = sane_gain(gain),
            Command::MasterGain(gain) => self.master_gain = sane_gain(gain),
            Command::StopAll => {
                for v in &mut self.voices {
                    v.state = State::Stopping;
                    v.retarget();
                }
            }
            Command::Paused(p) => self.paused = p,
            Command::GamePaused(p) => {
                self.held = p;
                for v in &mut self.voices {
                    v.held = p;
                    if v.state == State::Playing {
                        v.retarget();
                    }
                }
            }
        }
    }

    /// Fills `out` (interleaved stereo `f32`, so its length is even) with the next frames.
    /// Real-time safe.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        while !self.pending.is_empty() && self.events.slots() > 0 {
            let e = self.pending.swap_remove(0);
            self.send(e);
        }
        while let Ok(command) = self.commands.pop() {
            self.apply(command);
        }
        if self.paused {
            return;
        }
        let rate = f64::from(self.rate);
        let master = (self.master_applied, self.master_gain);
        for i in 0..self.voices.len() {
            let bus = self.voices[i].bus as usize;
            let b = (
                self.bus_applied[bus] * master.0,
                self.bus_gain[bus] * master.1,
            );
            let ratio = f64::from(self.voices[i].rate()) / rate;
            self.voices[i].mix(out, ratio, b);
        }
        self.master_applied = self.master_gain;
        self.bus_applied = self.bus_gain;
        let mut i = 0;
        while i < self.voices.len() {
            if self.voices[i].ended {
                let reason = if self.voices[i].state == State::Stopping {
                    EndReason::Stopped
                } else {
                    EndReason::Finished
                };
                self.end_voice(i, reason);
            } else {
                i += 1;
            }
        }
        for s in out.iter_mut() {
            *s = limit(*s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_is_continuous_and_bounded() {
        assert_eq!(limit(0.5), 0.5);
        assert_eq!(limit(-0.8), -0.8);
        assert!((limit(0.8001) - 0.8001).abs() < 1e-4);
        assert!(limit(10.0) < 1.0 && limit(10.0) > 0.95);
        assert!(limit(-1000.0) > -1.0);
        assert_eq!(limit(f32::INFINITY), 1.0);
        assert_eq!(limit(f32::NEG_INFINITY), -1.0);
        assert_eq!(limit(f32::NAN), 0.0);
        let mut last = 0.0;
        for i in 0..2000 {
            let y = limit(i as f32 * 0.005);
            assert!(y >= last);
            last = y;
        }
    }
}
