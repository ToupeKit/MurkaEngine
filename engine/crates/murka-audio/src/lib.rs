//! Audio decoding, the [`Mixer`] (a pure function from commands to samples), command and
//! event queues, and music streaming (`docs/ARCHITECTURE.md` §9).
//!
//! [`channel`] makes the two ends: the [`AudioController`] stays on the game thread and
//! sends commands; the [`Mixer`] goes to the device's audio callback and renders. Contains
//! no device output: AAudio and cpal backends live in the platform crates and call
//! [`Mixer::render`].

pub mod decode;
pub mod mixer;
mod stream;

use std::collections::{HashMap, VecDeque};

use rtrb::{Consumer, Producer, RingBuffer};

pub use decode::{DecodeError, EncodedSound, PcmSound, STREAM_THRESHOLD_SECONDS, Sound, load};
pub use mixer::{Bus, Command, EndReason, Event, MAX_VOICES, Mixer, PlayRequest, Source};
pub use stream::AHEAD_SECONDS;

/// Output rate of a mixer before a backend sets the device's rate.
pub const DEFAULT_RATE: u32 = 48_000;

/// Room in the command queue: far more than a game sends between two audio callbacks.
const COMMAND_CAPACITY: usize = 1024;

/// Makes a controller and its mixer (`max_voices` at the same time, [`MAX_VOICES`] by
/// default).
pub fn channel(max_voices: usize) -> (AudioController, Mixer) {
    let (commands_tx, commands_rx) = RingBuffer::new(COMMAND_CAPACITY);
    // Every command can end at most a few voices; room for all of them, so the mixer never
    // has to keep a sound it is done with.
    let (events_tx, events_rx) = RingBuffer::new(COMMAND_CAPACITY + max_voices * 4);
    let mixer = Mixer::new(commands_rx, events_tx, max_voices, DEFAULT_RATE);
    let controller = AudioController {
        commands: commands_tx,
        events: events_rx,
        next_voice: 1,
        voices: HashMap::new(),
        worker: None,
        dropped: 0,
        backlog: Backlog::new(max_voices),
    };
    (controller, mixer)
}

/// Options of [`AudioController::play`].
#[derive(Clone, Copy, Debug)]
pub struct PlayOptions {
    pub looped: bool,
    /// Linear gain.
    pub gain: f32,
    pub pan: f32,
    pub bus: Bus,
}

impl Default for PlayOptions {
    fn default() -> Self {
        PlayOptions {
            looped: false,
            gain: 1.0,
            pan: 0.0,
            bus: Bus::Effects,
        }
    }
}

/// Why a sound did not start.
#[derive(Debug)]
pub enum PlayError {
    /// The command queue is full (the mixer is not running, or far behind).
    QueueFull,
    /// The music worker thread could not be started.
    Worker(String),
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::QueueFull => f.write_str("the audio output is not keeping up"),
            PlayError::Worker(e) => write!(f, "cannot start the music thread: {e}"),
        }
    }
}

impl std::error::Error for PlayError {}

/// The game thread's end: sends commands to the [`Mixer`], reads its events and owns the
/// music worker thread.
pub struct AudioController {
    commands: Producer<Command>,
    events: Consumer<Event>,
    next_voice: u32,
    /// Voices that were started and have not ended, by voice id → group.
    voices: HashMap<u32, u32>,
    worker: Option<stream::Worker>,
    /// Plays lost to a full queue since the last [`AudioController::take_dropped`].
    dropped: usize,
    /// Commands that did not fit into the queue, sent when there is room again.
    backlog: Backlog,
}

/// What a command changes, for merging commands in the [`Backlog`]: of two commands with
/// the same key and nothing in between that they depend on, only the last one matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// Stop, pause or resume of a group: see [`Backlog::push`].
    State(u32),
    GroupGain(u32),
    BusGain(Bus),
    MasterGain,
    Paused,
    GamePaused,
}

/// Commands waiting on the game thread for room in the queue (a burst of thousands of
/// commands in one frame). They keep their order, and state and gain commands are merged so
/// the backlog stays small: what matters is that the last state wins (a final `stop` is
/// never lost). Plays are not merged; at most `max_plays` wait, later ones fail.
struct Backlog {
    commands: VecDeque<Option<Command>>,
    /// Absolute index of `commands[0]`.
    base: usize,
    /// The latest mergeable command of each key, by absolute index.
    latest: HashMap<Key, usize>,
    plays: usize,
    max_plays: usize,
}

impl Backlog {
    fn new(max_voices: usize) -> Backlog {
        Backlog {
            commands: VecDeque::new(),
            base: 0,
            latest: HashMap::new(),
            plays: 0,
            max_plays: max_voices.max(1),
        }
    }

    fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    fn get(&self, index: usize) -> Option<&Command> {
        index
            .checked_sub(self.base)
            .and_then(|i| self.commands.get(i))
            .and_then(Option::as_ref)
    }

    fn remove(&mut self, index: usize) {
        if let Some(slot) = index
            .checked_sub(self.base)
            .and_then(|i| self.commands.get_mut(i))
        {
            *slot = None;
        }
    }

    fn append(&mut self, key: Option<Key>, command: Command) {
        if let Some(key) = key {
            self.latest.insert(key, self.base + self.commands.len());
        }
        self.commands.push_back(Some(command));
    }

    /// Adds a command, merging it with an earlier one when only the last of them matters.
    /// A play comes back as `Err` when too many plays wait already.
    fn push(&mut self, command: Command) -> Result<(), Command> {
        let key = match &command {
            Command::Play(r) => {
                if self.plays >= self.max_plays {
                    return Err(command);
                }
                // Stops and pauses before a play act on the older copies only.
                self.latest.remove(&Key::State(r.group));
                self.plays += 1;
                self.append(None, command);
                return Ok(());
            }
            Command::StopAll => {
                self.latest.retain(|k, _| !matches!(k, Key::State(_)));
                self.append(None, command);
                return Ok(());
            }
            Command::StopGroup(g) | Command::PauseGroup(g) | Command::ResumeGroup(g) => {
                let key = Key::State(*g);
                if let Some(&i) = self.latest.get(&key) {
                    match self.get(i) {
                        // A voice that stops stays stopping: later state commands do
                        // nothing.
                        Some(Command::StopGroup(_)) => return Ok(()),
                        // Of a run of pauses and resumes the last one decides; a stop
                        // decides alone.
                        Some(_) => self.remove(i),
                        None => {}
                    }
                }
                key
            }
            Command::GroupGain(g, _) => Key::GroupGain(*g),
            Command::BusGain(b, _) => Key::BusGain(*b),
            Command::MasterGain(_) => Key::MasterGain,
            Command::Paused(_) => Key::Paused,
            Command::GamePaused(_) => Key::GamePaused,
        };
        // A gain (or pause flag) applies to every voice there is: the last one wins.
        if !matches!(key, Key::State(_)) {
            if let Some(&i) = self.latest.get(&key) {
                self.remove(i);
            }
        }
        self.append(Some(key), command);
        Ok(())
    }

    /// Sends what fits into the queue, oldest first.
    fn flush(&mut self, queue: &mut Producer<Command>) {
        while let Some(front) = self.commands.front_mut() {
            match front.take() {
                None => {}
                Some(command) => {
                    let play = matches!(command, Command::Play(_));
                    if let Err(rtrb::PushError::Full(command)) = queue.push(command) {
                        *front = Some(command);
                        return;
                    }
                    if play {
                        self.plays -= 1;
                    }
                }
            }
            self.commands.pop_front();
            let sent = self.base;
            self.base += 1;
            self.latest.retain(|_, &mut i| i != sent);
        }
    }
}

impl AudioController {
    /// Sends a command now, or keeps it in the backlog while the queue is full (or older
    /// commands wait). `false` for a play that was dropped.
    fn send(&mut self, command: Command) -> bool {
        if !self.backlog.is_empty() {
            self.backlog.flush(&mut self.commands);
        }
        let command = if self.backlog.is_empty() {
            match self.commands.push(command) {
                Ok(()) => return true,
                Err(rtrb::PushError::Full(command)) => command,
            }
        } else {
            command
        };
        match self.backlog.push(command) {
            Ok(()) => true,
            Err(command) => {
                self.dropped += 1;
                // Freed here, on the game thread, like every source.
                drop(command);
                false
            }
        }
    }

    /// Sends the commands waiting for room in the queue (also done by
    /// [`AudioController::update`]).
    pub fn flush(&mut self) {
        self.backlog.flush(&mut self.commands);
    }

    /// Starts a copy of `sound` in `group`; returns its voice id.
    pub fn play(
        &mut self,
        sound: &Sound,
        group: u32,
        options: PlayOptions,
    ) -> Result<u32, PlayError> {
        if self.commands.slots() == 0 && self.backlog.plays >= self.backlog.max_plays {
            self.dropped += 1;
            return Err(PlayError::QueueFull);
        }
        let source = match sound {
            Sound::Pcm(pcm) => Source::Pcm(std::sync::Arc::clone(pcm)),
            Sound::Stream(data) => {
                if self.worker.is_none() {
                    let worker =
                        stream::Worker::spawn().map_err(|e| PlayError::Worker(e.to_string()))?;
                    self.worker = Some(worker);
                }
                let worker = self
                    .worker
                    .as_ref()
                    .ok_or_else(|| PlayError::Worker("not running".to_owned()))?;
                let source = worker
                    .start(std::sync::Arc::clone(data), options.looped)
                    .ok_or_else(|| PlayError::Worker("it stopped".to_owned()))?;
                Source::Stream(source)
            }
        };
        let voice = self.next_voice;
        self.next_voice = self.next_voice.wrapping_add(1).max(1);
        let request = PlayRequest {
            voice,
            group,
            source,
            looped: options.looped && !sound.is_stream(),
            gain: options.gain,
            pan: options.pan,
            bus: options.bus,
        };
        if !self.send(Command::Play(request)) {
            return Err(PlayError::QueueFull);
        }
        self.voices.insert(voice, group);
        Ok(voice)
    }

    pub fn stop_group(&mut self, group: u32) {
        self.send(Command::StopGroup(group));
    }

    pub fn pause_group(&mut self, group: u32) {
        self.send(Command::PauseGroup(group));
    }

    pub fn resume_group(&mut self, group: u32) {
        self.send(Command::ResumeGroup(group));
    }

    /// Linear gain of every copy of the group (new copies get the gain of their
    /// [`PlayOptions`]).
    pub fn set_group_gain(&mut self, group: u32, gain: f32) {
        self.send(Command::GroupGain(group, gain));
    }

    pub fn set_bus_gain(&mut self, bus: Bus, gain: f32) {
        self.send(Command::BusGain(bus, gain));
    }

    pub fn set_master_gain(&mut self, gain: f32) {
        self.send(Command::MasterGain(gain));
    }

    pub fn stop_all(&mut self) {
        self.send(Command::StopAll);
    }

    /// The engine is paused (app in the background) or resumed: the mixer renders silence
    /// and nothing moves on while paused.
    pub fn set_paused(&mut self, paused: bool) {
        self.send(Command::Paused(paused));
    }

    /// The game is paused (`game.paused`) or goes on: every voice fades out and waits where
    /// it is; voices started meanwhile wait too. A group paused by the game keeps its own
    /// pause when the game goes on.
    pub fn set_game_paused(&mut self, paused: bool) {
        self.send(Command::GamePaused(paused));
    }

    /// Reads the mixer's events (call once per frame): frees the sounds of ended voices.
    /// Returns the ended voices.
    pub fn update(&mut self) -> Vec<(u32, u32, EndReason)> {
        self.flush();
        let mut ended = Vec::new();
        while let Ok(event) = self.events.pop() {
            match event {
                Event::Ended {
                    voice,
                    group,
                    reason,
                    source,
                } => {
                    self.voices.remove(&voice);
                    ended.push((voice, group, reason));
                    // Freed here, on the game thread (a stream's ring buffer too, which
                    // tells the worker to drop its job).
                    drop(source);
                }
            }
        }
        ended
    }

    /// Copies of `group` that started and have not ended (as of the last
    /// [`AudioController::update`]).
    pub fn playing(&self, group: u32) -> usize {
        self.voices.values().filter(|&&g| g == group).count()
    }

    /// Every voice that started and has not ended.
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// How many plays were lost to a full queue since the last call (other commands wait
    /// on the game thread until there is room, so they are never lost).
    pub fn take_dropped(&mut self) -> usize {
        std::mem::take(&mut self.dropped)
    }
}

/// Version of this crate (shared by the whole workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_triple() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }
}
