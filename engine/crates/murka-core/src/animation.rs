//! Frame animations (milestone M12, `docs/engine-api.md` §12, decision D14): named lists of
//! pictures made with `create.Animation(name, frames...)` for the whole game, and the
//! per-object playback state behind `obj.animation`. While an animation plays it sets the
//! object's `texture` to the current frame; the pictures are decoded when the animation is
//! made, so switching frames never reads a file.
//!
//! Keyframe property tracks are after v1; this module only knows pictures.

use std::collections::HashMap;

use crate::vfs::ResPath;

/// Frames per second of `obj.animation` until a script sets `speed` or passes one to
/// `play` (a common rate for hand-drawn loops).
pub const DEFAULT_FPS: f64 = 12.0;

/// Slack for float error when frame times add up.
const TIME_EPSILON: f64 = 1e-9;

/// The animations made with `create.Animation`, by name. They live for the whole game run
/// (scene switches and `game.restart` keep them, like loaded sounds).
#[derive(Clone, Debug, Default)]
pub struct AnimationLibrary {
    defs: HashMap<String, Vec<ResPath>>,
}

impl AnimationLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Defines (or redefines) the animation `name`. `frames` must not be empty.
    pub fn define(&mut self, name: &str, frames: Vec<ResPath>) {
        self.defs.insert(name.to_owned(), frames);
    }

    pub fn frames(&self, name: &str) -> Option<&[ResPath]> {
        self.defs.get(name).map(Vec::as_slice)
    }

    /// Every animation name (sorted, for "did you mean" and messages).
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.defs.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}

/// Where an object's animation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimPhase {
    /// Nothing was played, or `stop` was called: `animation.name` is `nil`.
    Stopped,
    Playing,
    /// `pause`: frozen on the current frame; `resume` goes on from there.
    Paused,
    /// A non-looping animation reached its last frame and stays on it (`name` is `nil`).
    Finished,
}

/// The `animation` part of an object (not a registry property: it is never stored in
/// `.mscn` files).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimState {
    /// The animation of the last `play` (kept after `stop` so `stop` can show its first
    /// frame; cleared when a script sets `texture`).
    pub current: Option<String>,
    pub phase: AnimPhase,
    /// Frames per second (`animation.speed`), 0 or more.
    pub speed: f64,
    /// `animation.loop`.
    pub looped: bool,
    pub frame: usize,
    /// Seconds spent on the current frame.
    pub time: f64,
}

impl Default for AnimState {
    fn default() -> Self {
        AnimState {
            current: None,
            phase: AnimPhase::Stopped,
            speed: DEFAULT_FPS,
            looped: true,
            frame: 0,
            time: 0.0,
        }
    }
}

impl AnimState {
    /// `animation.name`: the playing (or paused) animation.
    pub fn name(&self) -> Option<&str> {
        match self.phase {
            AnimPhase::Playing | AnimPhase::Paused => self.current.as_deref(),
            AnimPhase::Stopped | AnimPhase::Finished => None,
        }
    }

    /// Whether the frame clock runs.
    pub fn is_playing(&self) -> bool {
        self.phase == AnimPhase::Playing && self.current.is_some()
    }

    /// Moves the clock on by `dt` seconds for an animation of `count` frames. Returns the
    /// new frame when it changed.
    pub fn advance(&mut self, dt: f64, count: usize) -> Option<usize> {
        if !self.is_playing() || count == 0 {
            return None;
        }
        if self.frame >= count {
            // The animation was redefined with fewer frames.
            self.frame = count - 1;
        }
        if self.speed.is_nan() || self.speed <= 0.0 || !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        let frame_time = 1.0 / self.speed;
        self.time += dt;
        // The slack keeps six frames of 1/60 s at 10 fps from landing just short of a frame.
        if self.time + TIME_EPSILON < frame_time {
            return None;
        }
        // Whole frames passed; computed in f64 so a huge speed or a long hitch never loops
        // or overflows a 32-bit usize.
        let steps = ((self.time + TIME_EPSILON) / frame_time).floor();
        self.time = (self.time - steps * frame_time).max(0.0);
        if !self.time.is_finite() {
            self.time = 0.0;
        }
        let before = self.frame;
        let n = count as f64;
        let target = before as f64 + steps;
        if target < n {
            self.frame = target as usize;
        } else if self.looped {
            self.frame = (target % n) as usize;
        } else {
            self.frame = count - 1;
            self.phase = AnimPhase::Finished;
            self.time = 0.0;
        }
        (self.frame != before).then_some(self.frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(speed: f64, looped: bool) -> AnimState {
        AnimState {
            current: Some("Run".into()),
            phase: AnimPhase::Playing,
            speed,
            looped,
            ..AnimState::default()
        }
    }

    #[test]
    fn frames_advance_at_the_speed() {
        let mut a = playing(10.0, true);
        assert_eq!(a.advance(0.05, 4), None);
        assert_eq!(a.advance(0.05, 4), Some(1));
        assert_eq!(a.advance(0.25, 4), Some(3));
        // 0.1 s more: frame 4 wraps to 0.
        assert_eq!(a.advance(0.1, 4), Some(0));
        assert_eq!(a.name(), Some("Run"));
    }

    #[test]
    fn a_non_looping_animation_stops_on_its_last_frame() {
        let mut a = playing(10.0, false);
        assert_eq!(a.advance(1.0, 3), Some(2));
        assert_eq!(a.phase, AnimPhase::Finished);
        assert_eq!(a.name(), None);
        assert_eq!(a.advance(1.0, 3), None);
    }

    #[test]
    fn paused_zero_speed_and_bad_times_do_nothing() {
        let mut a = playing(0.0, true);
        assert_eq!(a.advance(1.0, 3), None);
        a.speed = 10.0;
        a.phase = AnimPhase::Paused;
        assert_eq!(a.advance(1.0, 3), None);
        assert_eq!(a.name(), Some("Run"));
        a.phase = AnimPhase::Playing;
        assert_eq!(a.advance(f64::NAN, 3), None);
        assert_eq!(a.advance(-1.0, 3), None);
    }

    #[test]
    fn huge_speeds_and_hitches_wrap_without_looping() {
        let mut a = playing(1e12, true);
        let frame = a.advance(1e6, 7);
        assert!(a.frame < 7, "{frame:?}");
        let mut b = playing(f64::MAX, true);
        b.advance(f64::MAX, 3);
        assert!(b.frame < 3);
    }

    #[test]
    fn a_shorter_redefinition_clamps_the_frame() {
        let mut a = playing(10.0, true);
        a.frame = 5;
        a.advance(0.0, 2);
        assert_eq!(a.frame, 1);
    }

    #[test]
    fn library_names_are_sorted() {
        let mut lib = AnimationLibrary::new();
        let p = ResPath::new("a.png").unwrap();
        lib.define("Run", vec![p.clone()]);
        lib.define("Idle", vec![p.clone(), p]);
        assert_eq!(lib.names(), ["Idle", "Run"]);
        assert_eq!(lib.frames("Idle").map(<[_]>::len), Some(2));
        assert!(lib.frames("Jump").is_none());
    }
}
