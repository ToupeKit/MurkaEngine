//! Sounds of a game (`docs/engine-api.md` §2.4, §13; `docs/ARCHITECTURE.md` §9): loaded
//! sounds by name and by path, their volumes, the master volume, volume fades
//! (`.volume.smooth`), and the [`AudioController`] that sends commands to the mixer.
//!
//! The [`Mixer`] is made here too. A host with an audio device takes it
//! ([`AudioState::take_mixer`]) and renders it from the device callback; without one (tests,
//! `murka run --headless`, a desktop without sound) the mixer stays here and is rendered
//! into a scratch buffer each frame (a null output), so sounds start, end and free their
//! memory as they would with a device.

use murka_i18n::t;
use std::collections::HashMap;

use murka_audio::{AudioController, Bus, Mixer, PlayOptions, Sound};

use crate::vfs::{ResPath, Vfs};

/// Volumes are percent, 0 to 100 (`engine-api.md` §4.3).
pub const VOLUME_MAX: f64 = 100.0;

/// At most this much time is rendered into the null output per frame (a long frame is
/// clamped by the engine anyway).
const NULL_OUTPUT_MAX_SECONDS: f64 = 0.25;

/// The mixer gain of a volume in percent: squared, so equal steps of the volume sound like
/// equal steps of loudness (50 is about -12 dB, which sounds about half as loud).
pub fn gain(volume: f64) -> f32 {
    let v = (volume / VOLUME_MAX).clamp(0.0, 1.0);
    (v * v) as f32
}

/// One loaded sound. Its index in [`AudioState`] is the mixer group of its copies.
pub struct SoundEntry {
    /// `load.audio` name; `None` for a sound played by path (`audio.play("hit.ogg")`).
    pub name: Option<String>,
    pub path: ResPath,
    pub sound: Sound,
    /// Percent, applies to every copy.
    pub volume: f64,
}

/// What a volume fade changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeTarget {
    Master,
    Sound(usize),
}

struct Fade {
    target: FadeTarget,
    from: f64,
    to: f64,
    duration: f64,
    elapsed: f64,
}

/// The audio part of the [`crate::World`].
pub struct AudioState {
    controller: AudioController,
    mixer: Option<Mixer>,
    sounds: Vec<SoundEntry>,
    by_name: HashMap<String, usize>,
    by_path: HashMap<ResPath, usize>,
    master: f64,
    fades: Vec<Fade>,
    scratch: Vec<f32>,
    /// Messages for the log (sounds that could not start).
    pub(crate) warnings: Vec<String>,
    /// `volume = 0.5` was already explained once.
    pub(crate) warned_fraction: bool,
    /// Sounds that did not start this frame: (index, how many times, why), logged once per
    /// sound at the end of the frame.
    failed: Vec<(usize, usize, String)>,
    /// `game.paused`, as last sent to the mixer.
    game_paused: bool,
}

impl Default for AudioState {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioState {
    pub fn new() -> AudioState {
        let (controller, mixer) = murka_audio::channel(murka_audio::MAX_VOICES);
        AudioState {
            controller,
            mixer: Some(mixer),
            sounds: Vec::new(),
            by_name: HashMap::new(),
            by_path: HashMap::new(),
            master: VOLUME_MAX,
            fades: Vec::new(),
            scratch: Vec::new(),
            warnings: Vec::new(),
            warned_fraction: false,
            failed: Vec::new(),
            game_paused: false,
        }
    }

    /// The mixer, for a host that renders it from its audio device. Taken once; afterwards
    /// there is no null output.
    pub fn take_mixer(&mut self) -> Option<Mixer> {
        self.mixer.take()
    }

    /// Gives a mixer back (the host's device failed): the null output renders it again.
    pub fn return_mixer(&mut self, mixer: Mixer) {
        self.mixer = Some(mixer);
    }

    /// The app is paused (in the background) or back: no sound while paused, and sounds
    /// go on where they were.
    pub fn set_output_paused(&mut self, paused: bool) {
        self.controller.set_paused(paused);
    }

    /// `game.paused`: every sound pauses where it is (and new ones wait) until the game
    /// goes on; a sound paused by the script stays paused then.
    pub fn set_game_paused(&mut self, paused: bool) {
        if paused != self.game_paused {
            self.game_paused = paused;
            self.controller.set_game_paused(paused);
        }
    }

    /// Loads a sound file (decoded now if short, otherwise kept compressed to be streamed).
    fn decode(vfs: &dyn Vfs, path: &ResPath) -> Result<Sound, String> {
        let bytes = vfs.read(path).map_err(|e| {
            t!(
                CoreAudioCannotRead,
                path = path.as_str(),
                error = e.to_string()
            )
        })?;
        let ext = path.extension().map(str::to_ascii_lowercase);
        murka_audio::load(bytes, ext.as_deref()).map_err(|e| {
            t!(
                CoreAudioFileError,
                path = path.as_str(),
                error = e.to_string()
            )
        })
    }

    /// `load.audio(name, path)`: the sound's index. Loading the same name again replaces
    /// its file (copies that play go on with the old one); the same file is read once.
    pub fn load_named(
        &mut self,
        vfs: &dyn Vfs,
        name: &str,
        path: &ResPath,
    ) -> Result<usize, String> {
        if let Some(&i) = self.by_name.get(name) {
            if self.sounds[i].path == *path {
                return Ok(i);
            }
            let sound = self.sound_for(vfs, path)?;
            let entry = &mut self.sounds[i];
            entry.path = path.clone();
            entry.sound = sound;
            return Ok(i);
        }
        let sound = self.sound_for(vfs, path)?;
        self.sounds.push(SoundEntry {
            name: Some(name.to_owned()),
            path: path.clone(),
            sound,
            volume: VOLUME_MAX,
        });
        let i = self.sounds.len() - 1;
        self.by_name.insert(name.to_owned(), i);
        Ok(i)
    }

    /// The decoded data of `path`, shared with another sound of the same file.
    fn sound_for(&self, vfs: &dyn Vfs, path: &ResPath) -> Result<Sound, String> {
        match self.sounds.iter().find(|s| s.path == *path) {
            Some(s) => Ok(s.sound.clone()),
            None => Self::decode(vfs, path),
        }
    }

    /// The sound of `audio.play("sounds/hit.ogg")`, loaded on first use.
    pub fn load_path(&mut self, vfs: &dyn Vfs, path: &ResPath) -> Result<usize, String> {
        if let Some(&i) = self.by_path.get(path) {
            return Ok(i);
        }
        let sound = self.sound_for(vfs, path)?;
        self.sounds.push(SoundEntry {
            name: None,
            path: path.clone(),
            sound,
            volume: VOLUME_MAX,
        });
        let i = self.sounds.len() - 1;
        self.by_path.insert(path.clone(), i);
        Ok(i)
    }

    /// The index of the sound named `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    pub fn sound(&self, index: usize) -> Option<&SoundEntry> {
        self.sounds.get(index)
    }

    /// Names of the loaded sounds (for "did you mean").
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.by_name.keys().map(String::as_str)
    }

    fn group(index: usize) -> u32 {
        u32::try_from(index).unwrap_or(u32::MAX)
    }

    /// Starts a copy of the sound. A streamed sound (music) starts again from the
    /// beginning instead of playing twice over itself; short sounds overlap.
    pub fn play(&mut self, index: usize, looped: bool) {
        let Some(entry) = self.sounds.get(index) else {
            return;
        };
        let group = Self::group(index);
        let stream = entry.sound.is_stream();
        if stream {
            self.controller.stop_group(group);
        }
        let options = PlayOptions {
            looped,
            gain: gain(entry.volume),
            pan: 0.0,
            bus: if stream { Bus::Music } else { Bus::Effects },
        };
        let sound = entry.sound.clone();
        if let Err(e) = self.controller.play(&sound, group, options) {
            match self.failed.iter_mut().find(|f| f.0 == index) {
                Some(f) => f.1 += 1,
                None => self.failed.push((index, 1, e.to_string())),
            }
        }
    }

    pub fn pause(&mut self, index: usize) {
        self.controller.pause_group(Self::group(index));
    }

    pub fn resume(&mut self, index: usize) {
        self.controller.resume_group(Self::group(index));
    }

    pub fn stop(&mut self, index: usize) {
        self.cancel_fade(FadeTarget::Sound(index));
        self.controller.stop_group(Self::group(index));
    }

    /// Copies of the sound that play (or are paused), as of the last frame.
    pub fn playing(&self, index: usize) -> usize {
        self.controller.playing(Self::group(index))
    }

    /// Every copy of every sound that plays, as of the last frame.
    pub fn voice_count(&self) -> usize {
        self.controller.voice_count()
    }

    pub fn volume(&self, target: FadeTarget) -> f64 {
        match target {
            FadeTarget::Master => self.master,
            FadeTarget::Sound(i) => self.sounds.get(i).map_or(VOLUME_MAX, |s| s.volume),
        }
    }

    /// Sets a volume (percent, clamped to 0–100) and stops a fade of it.
    pub fn set_volume(&mut self, target: FadeTarget, volume: f64) {
        self.cancel_fade(target);
        self.apply_volume(target, volume);
    }

    fn apply_volume(&mut self, target: FadeTarget, volume: f64) {
        // Infinity is cut to the nearest allowed value like any other number; NaN is 0.
        let v = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, VOLUME_MAX)
        };
        match target {
            FadeTarget::Master => {
                self.master = v;
                self.controller.set_master_gain(gain(v));
            }
            FadeTarget::Sound(i) => {
                if let Some(s) = self.sounds.get_mut(i) {
                    s.volume = v;
                    self.controller.set_group_gain(Self::group(i), gain(v));
                }
            }
        }
    }

    fn cancel_fade(&mut self, target: FadeTarget) {
        self.fades.retain(|f| f.target != target);
    }

    /// `.volume.smooth = to, seconds`: replaces a running fade of the same volume.
    pub fn fade(&mut self, target: FadeTarget, to: f64, seconds: f64) {
        self.cancel_fade(target);
        let from = self.volume(target);
        if seconds <= 0.0 {
            self.apply_volume(target, to);
            return;
        }
        self.fades.push(Fade {
            target,
            from,
            to: to.clamp(0.0, VOLUME_MAX),
            duration: seconds,
            elapsed: 0.0,
        });
    }

    /// Moves the fades on by `dt` game seconds (with a soft start and end, like the other
    /// smooth changes).
    pub fn advance_fades(&mut self, dt: f64) {
        let mut fades = std::mem::take(&mut self.fades);
        for f in &mut fades {
            f.elapsed += dt;
            let p = (f.elapsed / f.duration).clamp(0.0, 1.0);
            let eased = p * p * (3.0 - 2.0 * p);
            self.apply_volume(f.target, f.from + (f.to - f.from) * eased);
        }
        fades.retain(|f| f.elapsed < f.duration);
        // A fade started while applying (none today) would be in `self.fades`.
        fades.append(&mut self.fades);
        self.fades = fades;
    }

    /// End of a frame of `real_dt` seconds: renders the null output if no device took the
    /// mixer, then reads the mixer's events.
    pub fn end_frame(&mut self, real_dt: f64) {
        self.controller.flush();
        if let Some(mixer) = self.mixer.as_mut() {
            let seconds = real_dt.clamp(0.0, NULL_OUTPUT_MAX_SECONDS);
            let frames = (seconds * f64::from(mixer.output_rate())).round() as usize;
            self.scratch.resize(frames * 2, 0.0);
            mixer.render(&mut self.scratch);
        }
        self.controller.update();
        // Lost plays are reported by sound below; other commands are never lost.
        self.controller.take_dropped();
        for (index, count, why) in std::mem::take(&mut self.failed) {
            let Some(entry) = self.sounds.get(index) else {
                continue;
            };
            let what = entry.name.as_deref().unwrap_or(entry.path.as_str());
            let message = if count == 1 {
                t!(CoreAudioDidNotStart, what = what, why = why)
            } else {
                t!(
                    CoreAudioDidNotStartTimes,
                    what = what,
                    count = count,
                    why = why
                )
            };
            self.warnings.push(format!("warning: {message}\n"));
        }
    }

    /// `game.restart`: every sound stops and the volumes go back to 100. Loaded sounds stay
    /// loaded.
    pub fn restart(&mut self) {
        self.fades.clear();
        self.controller.stop_all();
        self.apply_volume(FadeTarget::Master, VOLUME_MAX);
        for i in 0..self.sounds.len() {
            self.apply_volume(FadeTarget::Sound(i), VOLUME_MAX);
        }
    }

    pub(crate) fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::MemoryVfs;

    fn wav(frames: usize) -> Vec<u8> {
        let data = frames * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&1u16.to_le_bytes()); // mono
        b.extend_from_slice(&48_000u32.to_le_bytes());
        b.extend_from_slice(&96_000u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data as u32).to_le_bytes());
        b.extend(std::iter::repeat_n([0x00u8, 0x20], frames).flatten());
        b
    }

    fn vfs() -> MemoryVfs {
        MemoryVfs::new()
            .with_file("a.wav", wav(4800))
            .unwrap()
            .with_file("b.wav", wav(48_000))
            .unwrap()
    }

    #[test]
    fn gain_is_squared_percent() {
        assert_eq!(gain(100.0), 1.0);
        assert_eq!(gain(50.0), 0.25);
        assert_eq!(gain(0.0), 0.0);
        assert_eq!(gain(150.0), 1.0);
        assert_eq!(gain(-5.0), 0.0);
    }

    #[test]
    fn sounds_by_name_and_path() {
        let vfs = vfs();
        let mut a = AudioState::new();
        let p = ResPath::new("a.wav").unwrap();
        let i = a.load_named(&vfs, "Jump", &p).unwrap();
        assert_eq!(a.load_named(&vfs, "Jump", &p).unwrap(), i);
        assert_eq!(a.find("Jump"), Some(i));
        let j = a.load_path(&vfs, &p).unwrap();
        assert_ne!(i, j);
        assert_eq!(a.load_path(&vfs, &p).unwrap(), j);
        let q = ResPath::new("b.wav").unwrap();
        assert_eq!(a.load_named(&vfs, "Jump", &q).unwrap(), i);
        assert_eq!(a.sound(i).unwrap().path, q);
        assert!(
            a.load_named(&vfs, "X", &ResPath::new("none.wav").unwrap())
                .is_err()
        );
    }

    #[test]
    fn null_output_plays_sounds_to_the_end() {
        let vfs = vfs();
        let mut a = AudioState::new();
        let i = a
            .load_named(&vfs, "Jump", &ResPath::new("a.wav").unwrap())
            .unwrap();
        a.play(i, false);
        a.play(i, false);
        a.end_frame(0.05);
        assert_eq!(a.playing(i), 2);
        // 0.1 s long.
        a.end_frame(0.06);
        assert_eq!(a.playing(i), 0);
        a.play(i, true);
        for _ in 0..10 {
            a.end_frame(0.05);
        }
        assert_eq!(a.playing(i), 1);
        a.stop(i);
        a.end_frame(0.05);
        assert_eq!(a.voice_count(), 0);
        assert!(a.take_warnings().is_empty());
    }

    #[test]
    fn fades_reach_their_target() {
        let mut a = AudioState::new();
        a.fade(FadeTarget::Master, 0.0, 1.0);
        a.advance_fades(0.5);
        assert!((a.volume(FadeTarget::Master) - 50.0).abs() < 1e-9);
        a.advance_fades(0.6);
        assert_eq!(a.volume(FadeTarget::Master), 0.0);
        a.fade(FadeTarget::Master, 80.0, 1.0);
        a.set_volume(FadeTarget::Master, 30.0);
        a.advance_fades(1.0);
        assert_eq!(a.volume(FadeTarget::Master), 30.0);
        a.fade(FadeTarget::Master, 70.0, 0.0);
        assert_eq!(a.volume(FadeTarget::Master), 70.0);
        a.restart();
        assert_eq!(a.volume(FadeTarget::Master), 100.0);
    }
}
