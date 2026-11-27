//! Fitting the design size to the screen (stretch modes) and the camera limits
//! (`docs/ARCHITECTURE.md` §7.3, `docs/engine-api.md` §6.5, §6.9).
//!
//! Plain math shared by the engine (`screen.width`, camera limits) and the renderer
//! (viewport and projection), so both always agree.

use crate::manifest::Stretch;

/// How the game's picture sits on a surface (a window or the phone's screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFit {
    /// The part of the surface the game draws into, in surface pixels: x, y of the
    /// bottom-left corner (as `glViewport` takes it), width, height.
    pub viewport: [i32; 4],
    /// The game area that is visible, in game pixels (`screen.width`, `screen.height`).
    pub visible: [f64; 2],
}

/// Fits a `design` size (game pixels) into a `surface` (real pixels).
///
/// - `keep`: the whole design area, scaled evenly; bars fill the rest (letterbox).
/// - `expand`: scaled evenly so the design area fits, and the extra room on the longer
///   axis shows more of the world (no bars).
/// - `stretch`: the design area fills the surface, scaled unevenly.
pub fn fit(design: [u32; 2], surface: [u32; 2], stretch: Stretch) -> ViewFit {
    let dw = f64::from(design[0].max(1));
    let dh = f64::from(design[1].max(1));
    let sw = f64::from(surface[0]);
    let sh = f64::from(surface[1]);
    let full = [0, 0, to_i32(sw), to_i32(sh)];
    if surface[0] == 0 || surface[1] == 0 {
        return ViewFit {
            viewport: full,
            visible: [dw, dh],
        };
    }
    let scale = (sw / dw).min(sh / dh);
    match stretch {
        Stretch::Keep => {
            let w = (dw * scale).round().min(sw);
            let h = (dh * scale).round().min(sh);
            let x = ((sw - w) / 2.0).floor();
            let y = ((sh - h) / 2.0).floor();
            ViewFit {
                viewport: [to_i32(x), to_i32(y), to_i32(w), to_i32(h)],
                visible: [dw, dh],
            }
        }
        Stretch::Expand => ViewFit {
            viewport: full,
            visible: [sw / scale, sh / scale],
        },
        Stretch::Stretch => ViewFit {
            viewport: full,
            visible: [dw, dh],
        },
    }
}

fn to_i32(v: f64) -> i32 {
    // Surface sizes are u32 pixel counts; anything beyond i32 is not a real surface.
    v.clamp(0.0, f64::from(i32::MAX)) as i32
}

/// `camera.limit`: lines the camera never shows beyond (`None` = no limit).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraLimits {
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
}

/// Moves a camera center so that the visible area (`visible` game pixels at `zoom`) stays
/// inside the limits. When the limits are closer than the visible area is wide, the camera
/// is centered between them. y grows up, so `bottom` is the lower line.
pub fn clamp_camera(
    center: [f64; 2],
    zoom: f64,
    visible: [f64; 2],
    limits: &CameraLimits,
) -> [f64; 2] {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let half = [visible[0] / (2.0 * zoom), visible[1] / (2.0 * zoom)];
    [
        clamp_axis(center[0], half[0], limits.left, limits.right),
        clamp_axis(center[1], half[1], limits.bottom, limits.top),
    ]
}

fn clamp_axis(v: f64, half: f64, low: Option<f64>, high: Option<f64>) -> f64 {
    match (low, high) {
        (Some(lo), Some(hi)) if hi - lo <= 2.0 * half => (lo + hi) / 2.0,
        (Some(lo), Some(hi)) => v.clamp(lo + half, hi - half),
        (Some(lo), None) => v.max(lo + half),
        (None, Some(hi)) => v.min(hi - half),
        (None, None) => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_letterboxes() {
        // A portrait design in a landscape window: bars left and right.
        let f = fit([720, 1280], [1280, 720], Stretch::Keep);
        assert_eq!(f.viewport, [437, 0, 405, 720]);
        assert_eq!(f.visible, [720.0, 1280.0]);
        let f = fit([100, 100], [100, 300], Stretch::Keep);
        assert_eq!(f.viewport, [0, 100, 100, 100]);
    }

    #[test]
    fn expand_shows_more_on_the_longer_axis() {
        let f = fit([720, 1280], [1440, 1280], Stretch::Expand);
        assert_eq!(f.viewport, [0, 0, 1440, 1280]);
        assert_eq!(f.visible, [1440.0, 1280.0]);
        let f = fit([1280, 720], [640, 720], Stretch::Expand);
        assert_eq!(f.visible, [1280.0, 1440.0]);
        // Same aspect: exactly the design size.
        let f = fit([720, 1280], [360, 640], Stretch::Expand);
        assert_eq!(f.visible, [720.0, 1280.0]);
    }

    #[test]
    fn stretch_fills() {
        let f = fit([720, 1280], [1000, 500], Stretch::Stretch);
        assert_eq!(f.viewport, [0, 0, 1000, 500]);
        assert_eq!(f.visible, [720.0, 1280.0]);
    }

    #[test]
    fn empty_surface_is_safe() {
        let f = fit([720, 1280], [0, 0], Stretch::Keep);
        assert_eq!(f.viewport, [0, 0, 0, 0]);
        assert_eq!(f.visible, [720.0, 1280.0]);
    }

    #[test]
    fn camera_limits() {
        let none = CameraLimits::default();
        assert_eq!(
            clamp_camera([5.0, 6.0], 1.0, [100.0, 50.0], &none),
            [5.0, 6.0]
        );
        let left = CameraLimits {
            left: Some(0.0),
            bottom: Some(-10.0),
            ..CameraLimits::default()
        };
        // Half the visible width is 50: the center may not go left of 50.
        assert_eq!(
            clamp_camera([10.0, 0.0], 1.0, [100.0, 50.0], &left),
            [50.0, 15.0]
        );
        // Zoom 2 halves what is visible.
        assert_eq!(
            clamp_camera([10.0, 0.0], 2.0, [100.0, 50.0], &left),
            [25.0, 2.5]
        );
        let both = CameraLimits {
            left: Some(0.0),
            right: Some(60.0),
            top: Some(1000.0),
            bottom: Some(0.0),
        };
        // Narrower than the view: centered.
        assert_eq!(
            clamp_camera([500.0, 2000.0], 1.0, [100.0, 50.0], &both),
            [30.0, 975.0]
        );
        // A broken zoom counts as 1.
        assert_eq!(
            clamp_camera([0.0, 0.0], 0.0, [100.0, 50.0], &left),
            [50.0, 15.0]
        );
    }
}
