//! Shake (`docs/m15.1.md` §5): a smooth pseudo-random offset that is added to what is
//! *drawn* (an object's image, or the camera's view). Positions, physics and hit tests never
//! see it.
//!
//! The offset is two independent 1D value-noise curves sampled at `elapsed * frequency`, so
//! it looks the same at any frame rate. The strength fades linearly to 0 over `seconds`.
//! `elapsed` is game time: it follows `game.timeScale` and stands still while paused.

/// Largest `magnitude` in pixels.
pub const MAX_MAGNITUDE: f64 = 10_000.0;
/// Smallest and largest `frequency` in shakes per second.
pub const MIN_FREQUENCY: f64 = 0.1;
pub const MAX_FREQUENCY: f64 = 60.0;

/// One running shake of an object or of the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShakeState {
    /// Pixels: the largest offset on each axis at the start.
    pub magnitude: f64,
    /// Shakes per second.
    pub frequency: f64,
    /// How long it lasts; the strength fades to 0 over this time.
    pub seconds: f64,
    /// Game seconds since it started.
    pub elapsed: f64,
    /// Makes two shakes look different (and the same game look the same every run).
    pub seed: u64,
}

impl ShakeState {
    pub fn new(magnitude: f64, frequency: f64, seconds: f64, seed: u64) -> ShakeState {
        ShakeState {
            magnitude,
            frequency,
            seconds,
            elapsed: 0.0,
            seed,
        }
    }

    /// Moves the shake on by `dt` game seconds. `false`: it is over and must be dropped.
    pub fn advance(&mut self, dt: f64) -> bool {
        self.elapsed += dt.max(0.0);
        self.elapsed < self.seconds
    }

    /// The current strength in pixels: `magnitude` fading linearly to 0.
    pub fn strength(&self) -> f64 {
        if self.seconds <= 0.0 {
            return 0.0;
        }
        self.magnitude * (1.0 - self.elapsed / self.seconds).clamp(0.0, 1.0)
    }

    /// The offset `[dx, dy]` in pixels (each axis stays within `strength()`).
    pub fn offset(&self) -> [f64; 2] {
        let t = self.elapsed * self.frequency;
        let strength = self.strength();
        [
            strength * noise(self.seed, t),
            strength * noise(self.seed ^ 0x9e37_79b9_7f4a_7c15, t),
        ]
    }
}

/// splitmix64: a good hash of one integer.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The value of the noise at lattice point `i`, in `[-1, 1]`.
fn lattice(seed: u64, i: i64) -> f64 {
    let h = mix(seed ^ mix(i as u64));
    // The top 53 bits make an exact fraction of 1.
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// 1D value noise in `[-1, 1]`: lattice values blended with a smoothstep.
fn noise(seed: u64, t: f64) -> f64 {
    let floor = t.floor();
    let f = t - floor;
    let i = floor as i64;
    let s = f * f * (3.0 - 2.0 * f);
    let a = lattice(seed, i);
    let b = lattice(seed, i.wrapping_add(1));
    a + (b - a) * s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_is_bounded_by_the_strength_and_fades_out() {
        let mut s = ShakeState::new(10.0, 8.0, 0.5, 7);
        let mut alive = true;
        let mut steps = 0;
        while alive {
            let [dx, dy] = s.offset();
            assert!(dx.abs() <= s.strength() + 1e-9 && dy.abs() <= s.strength() + 1e-9);
            assert!(s.strength() <= 10.0);
            alive = s.advance(1.0 / 60.0);
            steps += 1;
            assert!(steps < 100);
        }
        // 0.5 s at 60 fps.
        assert!((30..=31).contains(&steps), "{steps}");
        assert_eq!(s.strength(), 0.0);
    }

    #[test]
    fn noise_is_smooth_and_deterministic() {
        let a = noise(1, 3.2);
        assert_eq!(a, noise(1, 3.2));
        // A tiny step in time is a tiny step in value (no jumps at the lattice points).
        for i in 0..200 {
            let t = i as f64 * 0.05;
            assert!((noise(1, t) - noise(1, t + 0.001)).abs() < 0.02);
        }
        assert_ne!(noise(1, 3.2), noise(2, 3.2));
    }

    #[test]
    fn noise_stays_in_range_for_negative_and_huge_times() {
        for t in [-1e6, -3.7, 0.0, 12.5, 1e9] {
            assert!(noise(9, t).abs() <= 1.0);
        }
    }
}
