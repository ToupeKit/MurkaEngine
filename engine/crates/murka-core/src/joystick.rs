//! `Joystick` objects (`docs/m15.1.md` §8, `docs/engine-api.md` §22.14): the finger a
//! joystick holds, its base and knob, and the values scripts read.
//!
//! - The object's rectangle (`x`, `y`, `size`) is where a finger can start the joystick;
//!   it is upright like a scroll's area (its rotation is ignored) and invisible.
//! - A joystick takes the first finger that goes down in its area and keeps it until the
//!   finger lifts, wherever it moves ([`World::joystick_finger_down`]); the bindings make
//!   sure that finger presses nothing else. Each joystick holds at most one finger, so two
//!   joysticks work at once with two fingers.
//! - Positions are in the joystick's space: screen coordinates for a `fixed` joystick,
//!   world coordinates for the others (it moves with the camera, answer 83b). The base and
//!   the knob are kept relative to the object's position, in its own (unscaled) pixels;
//!   the object's `scale` makes the whole joystick bigger.
//! - The values (`strength`, `direction`, `angle`, `active`) are computed in the input
//!   phase: when a finger goes down, moves or lifts, and once more after the frame's events
//!   (the camera may have moved under a world joystick, [`World::update_joysticks`]).

use crate::draw::{DrawCmd, DrawColor, Xform, global_xform};
use crate::engine::World;
use crate::input::{Finger, PointerId, is_hidden};
use crate::node::{NodeKind, ObjectData};
use crate::texture::TextureId;
use crate::tree::NodeId;
use crate::value::Color;
use crate::vfs::ResPath;

/// `radius` of a new joystick, in pixels.
pub const DEFAULT_RADIUS: f64 = 100.0;
/// `deadzone` when not set, in pixels (the same as a scroll's).
pub const DEFAULT_DEADZONE: f64 = 10.0;
/// Alpha (percent) of the default base circle.
pub const BASE_ALPHA: f64 = 30.0;
/// Alpha (percent) of the default knob circle.
pub const KNOB_ALPHA: f64 = 70.0;

/// `type` of a joystick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The base is always shown at the center of the area.
    Fixed,
    /// Hidden while untouched; the base appears where the finger lands.
    Dynamic,
    /// Like `Dynamic`, and the base follows a finger that goes further than `radius`.
    Following,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Fixed => "fixed",
            Mode::Dynamic => "dynamic",
            Mode::Following => "following",
        }
    }

    pub fn parse(text: &str) -> Option<Mode> {
        Some(match text {
            "fixed" => Mode::Fixed,
            "dynamic" => Mode::Dynamic,
            "following" => Mode::Following,
            _ => return None,
        })
    }
}

/// Data of a `Joystick` on top of its [`ObjectData`] (which styles the base).
#[derive(Clone, Debug, PartialEq)]
pub struct JoystickData {
    pub mode: Mode,
    pub radius: f64,
    pub deadzone: f64,
    pub knob_color: Color,
    pub knob_texture: Option<ResPath>,
    /// The decoded `knob.texture` (not a property, like `ObjectData::texture_id`).
    pub knob_texture_id: Option<TextureId>,
    /// `knob.size` (diameter); `None` = the radius.
    pub knob_size: Option<f64>,
    /// The finger it holds (not a property; `active` is `pointer.is_some()`).
    pub pointer: Option<PointerId>,
    /// The base center, relative to the object's position (own pixels).
    pub base: [f64; 2],
    /// The knob center, relative to the base (own pixels, at most `radius` long).
    pub knob: [f64; 2],
    pub strength: i64,
    pub direction: [f64; 2],
    pub angle: Option<f64>,
}

impl Default for JoystickData {
    fn default() -> Self {
        JoystickData {
            mode: Mode::Fixed,
            radius: DEFAULT_RADIUS,
            deadzone: DEFAULT_DEADZONE,
            knob_color: Color {
                a: KNOB_ALPHA,
                ..Color::WHITE
            },
            knob_texture: None,
            knob_texture_id: None,
            knob_size: None,
            pointer: None,
            base: [0.0, 0.0],
            knob: [0.0, 0.0],
            strength: 0,
            direction: [0.0, 0.0],
            angle: None,
        }
    }
}

/// What a joystick reports for a finger `d` away from its base (own pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    /// The knob offset (`d` cut to `radius`).
    pub knob: [f64; 2],
    pub strength: i64,
    pub direction: [f64; 2],
    pub angle: Option<f64>,
}

/// The values for a finger `d` away from the base: inside `deadzone` all zero (and no
/// angle); else `strength` = percent of `radius` (at least 1, 100 at or past the edge),
/// `direction` = the unit direction times the unrounded strength, `angle` = degrees
/// clockwise from up.
pub(crate) fn reading(d: [f64; 2], radius: f64, deadzone: f64) -> Reading {
    let dist = d[0].hypot(d[1]);
    let knob = if dist > radius && dist > 0.0 {
        let k = radius.max(0.0) / dist;
        [d[0] * k, d[1] * k]
    } else {
        d
    };
    if !dist.is_finite() || dist <= deadzone || dist <= 0.0 {
        return Reading {
            knob: if dist.is_finite() { knob } else { [0.0, 0.0] },
            strength: 0,
            direction: [0.0, 0.0],
            angle: None,
        };
    }
    let fraction = if radius > 0.0 {
        (dist / radius).min(1.0)
    } else {
        1.0
    };
    // 0..=100, so the cast cannot overflow; at least 1 outside the deadzone, so
    // `strength == 0` means exactly "inside the deadzone".
    let strength = ((fraction * 100.0).round() as i64).max(1);
    let direction = [d[0] / dist * fraction, d[1] / dist * fraction];
    // Clockwise from up (y up): atan2(x, y). `+ 0.0` turns -0 into 0.
    let angle = d[0].atan2(d[1]).to_degrees().rem_euclid(360.0) + 0.0;
    let angle = if angle >= 360.0 { 0.0 } else { angle };
    Reading {
        knob,
        strength,
        direction,
        angle: Some(angle),
    }
}

/// The base and knob of a joystick drawn at `xf` (nothing while a `dynamic` or `following`
/// joystick is untouched). The object's `color`, `alpha` and `texture` style the base.
/// `ghost` (the scene editor's preview): an untouched `dynamic`/`following` joystick is
/// drawn at rest in the area's center at half its alpha instead of not at all.
pub(crate) fn draw_commands(
    o: &ObjectData,
    j: &JoystickData,
    xf: Xform,
    ghost: bool,
) -> Vec<DrawCmd> {
    let mut out = Vec::new();
    let hidden = j.mode != Mode::Fixed && j.pointer.is_none();
    if o.alpha <= 0.0 || (hidden && !ghost) {
        return out;
    }
    let alpha = if hidden {
        o.alpha / 200.0
    } else {
        o.alpha / 100.0
    };
    let k = xf.scale.abs();
    let base = [xf.x + j.base[0] * k, xf.y + j.base[1] * k];
    let knob = [base[0] + j.knob[0] * k, base[1] + j.knob[1] * k];
    let radius = j.radius.max(0.0) * k;
    let knob_d = j.knob_size.unwrap_or(j.radius).max(0.0) * k;
    let at = |p: [f64; 2]| [p[0] as f32, p[1] as f32];
    let mut part = |center: [f64; 2],
                    diameter: f64,
                    color: Color,
                    texture: &Option<ResPath>,
                    texture_id: Option<TextureId>| {
        let color = DrawColor::from_color(color, alpha);
        match texture {
            Some(texture) => out.push(DrawCmd::Sprite {
                texture: texture.clone(),
                texture_id,
                center: at(center),
                size: [diameter as f32, diameter as f32],
                rotation: 0.0,
                rounding: 0.0,
                texture_scale: 1.0,
                tint: color,
                flip_x: false,
            }),
            None if color.a > 0.0 => out.push(DrawCmd::Circle {
                center: at(center),
                radius: (diameter / 2.0) as f32,
                color,
            }),
            None => {}
        }
    };
    part(base, radius * 2.0, o.color, &o.texture, o.texture_id);
    part(
        knob,
        knob_d,
        j.knob_color,
        &j.knob_texture,
        j.knob_texture_id,
    );
    out
}

/// Joysticks that hold a finger now (`World::joysticks`).
#[derive(Clone, Debug, Default)]
pub struct JoystickSystem {
    held: Vec<NodeId>,
}

impl JoystickSystem {
    /// Forgets every held finger (a new scene: its joysticks are new nodes).
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// The joysticks that hold a finger.
    pub fn held(&self) -> &[NodeId] {
        &self.held
    }
}

fn data(w: &World, id: NodeId) -> Option<(&ObjectData, &JoystickData)> {
    match &w.tree.get(id)?.kind {
        NodeKind::Joystick(o, j) => Some((o, j)),
        _ => None,
    }
}

fn data_mut(w: &mut World, id: NodeId) -> Option<&mut JoystickData> {
    match &mut w.tree.get_mut(id)?.kind {
        NodeKind::Joystick(_, j) => Some(j),
        _ => None,
    }
}

impl World {
    /// `create.Joystick(name, x, y, width, height, radius)`.
    pub fn create_joystick(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        size: [f64; 2],
        radius: f64,
    ) -> Result<NodeId, crate::engine::EngineError> {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let Some(NodeKind::Joystick(mut o, mut j)) =
            NodeKind::for_class(crate::classdb::ClassRegistry::JOYSTICK)
        else {
            return Err(crate::engine::EngineError::NoScene);
        };
        o.x = finite(x);
        o.y = finite(y);
        o.size = Some([finite(size[0]).max(0.0), finite(size[1]).max(0.0)]);
        j.radius = finite(radius).max(0.0);
        self.create_object(name, NodeKind::Joystick(o, j))
    }

    /// Decodes the knob's picture of a joystick (if it has one that is not decoded yet).
    pub fn resolve_knob_texture(&mut self, id: NodeId) -> Result<(), String> {
        let path = match data(self, id) {
            Some((_, j)) if j.knob_texture_id.is_none() => j.knob_texture.clone(),
            _ => None,
        };
        let Some(path) = path else {
            return Ok(());
        };
        let vfs = self.vfs_rc();
        let info = self.textures.load(vfs.as_ref(), &path)?;
        if let Some(j) = data_mut(self, id) {
            j.knob_texture_id = Some(info.id);
        }
        Ok(())
    }

    /// The joystick that holds finger `pointer`.
    pub fn joystick_of(&self, pointer: PointerId) -> Option<NodeId> {
        self.joysticks
            .held
            .iter()
            .copied()
            .find(|&id| data(self, id).is_some_and(|(_, j)| j.pointer == Some(pointer)))
    }

    /// Does joystick `id` hold finger `pointer`?
    pub fn joystick_holds(&self, id: NodeId, pointer: PointerId) -> bool {
        data(self, id).is_some_and(|(_, j)| j.pointer == Some(pointer))
    }

    /// Is `id` a joystick that holds no finger (so a new finger can take it)?
    pub fn joystick_is_free(&self, id: NodeId) -> bool {
        data(self, id).is_some_and(|(_, j)| j.pointer.is_none())
    }

    /// Where finger `f` is in the space of joystick `id`, relative to the object's
    /// position in its own pixels, or `None` when it cannot be placed (scale 0).
    fn finger_in(&self, id: NodeId, f: &Finger) -> Option<[f64; 2]> {
        let (o, _) = data(self, id)?;
        let xf = global_xform(&self.tree, id)?;
        let k = xf.scale.abs();
        if !(k > 0.0 && k.is_finite()) {
            return None;
        }
        let p = if o.fixed { f.screen } else { f.world() };
        Some([(p[0] - xf.x) / k, (p[1] - xf.y) / k])
    }

    /// A finger went down in the area of joystick `id`: it holds the finger now (unless it
    /// holds one already). Returns whether it took the finger.
    pub fn joystick_finger_down(&mut self, f: &Finger, id: NodeId) -> bool {
        if !self.joystick_is_free(id) {
            return false;
        }
        let Some(p) = self.finger_in(id, f) else {
            return false;
        };
        let Some(j) = data_mut(self, id) else {
            return false;
        };
        j.pointer = Some(f.id);
        j.base = match j.mode {
            Mode::Fixed => [0.0, 0.0],
            Mode::Dynamic | Mode::Following => p,
        };
        if !self.joysticks.held.contains(&id) {
            self.joysticks.held.push(id);
        }
        self.joystick_follow(id, f);
        true
    }

    /// A finger moved: the joystick that holds it follows.
    pub fn joystick_finger_move(&mut self, f: &Finger) {
        if let Some(id) = self.joystick_of(f.id) {
            self.joystick_follow(id, f);
        }
    }

    /// A finger lifted: the joystick that held it lets go and reads 0 again. Returns it.
    pub fn joystick_finger_up(&mut self, f: &Finger) -> Option<NodeId> {
        let id = self.joystick_of(f.id)?;
        self.release_joystick(id);
        Some(id)
    }

    /// Lets go of the finger of joystick `id`: every value back to 0.
    fn release_joystick(&mut self, id: NodeId) {
        self.joysticks.held.retain(|&h| h != id);
        if let Some(j) = data_mut(self, id) {
            j.pointer = None;
            j.base = [0.0, 0.0];
            j.knob = [0.0, 0.0];
            j.strength = 0;
            j.direction = [0.0, 0.0];
            j.angle = None;
        }
    }

    /// The knob and the values of joystick `id` for its finger at `f`.
    fn joystick_follow(&mut self, id: NodeId, f: &Finger) {
        let Some(p) = self.finger_in(id, f) else {
            return;
        };
        let Some(j) = data_mut(self, id) else {
            return;
        };
        if j.mode == Mode::Fixed {
            j.base = [0.0, 0.0];
        }
        let mut d = [p[0] - j.base[0], p[1] - j.base[1]];
        let dist = d[0].hypot(d[1]);
        if j.mode == Mode::Following && dist > j.radius && dist.is_finite() {
            // The base is dragged after the finger, so it stays at the edge.
            let pull = (dist - j.radius.max(0.0)) / dist;
            j.base[0] += d[0] * pull;
            j.base[1] += d[1] * pull;
            d = [p[0] - j.base[0], p[1] - j.base[1]];
        }
        let r = reading(d, j.radius.max(0.0), j.deadzone.max(0.0));
        j.knob = r.knob;
        j.strength = r.strength;
        j.direction = r.direction;
        j.angle = r.angle;
    }

    /// After the frame's touch events: the held joysticks follow their fingers again (a
    /// world joystick moves under a finger when the camera moves), and joysticks that were
    /// hidden, destroyed or left the scene let go.
    pub fn update_joysticks(&mut self) {
        for id in self.joysticks.held.clone() {
            let usable = self
                .tree
                .get(id)
                .is_some_and(|n| n.is_in_tree() && matches!(n.kind, NodeKind::Joystick(..)))
                && !is_hidden(&self.tree, id);
            let finger = data(self, id)
                .and_then(|(_, j)| j.pointer)
                .and_then(|p| self.input.finger(p).copied());
            match finger {
                Some(f) if usable => self.joystick_follow(id, &f),
                _ => self.release_joystick(id),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip() {
        for m in [Mode::Fixed, Mode::Dynamic, Mode::Following] {
            assert_eq!(Mode::parse(m.as_str()), Some(m));
        }
        assert_eq!(Mode::parse("Fixed"), None);
    }

    #[test]
    fn readings() {
        // Inside the deadzone: nothing.
        let r = reading([3.0, 4.0], 100.0, 5.0);
        assert_eq!((r.strength, r.direction, r.angle), (0, [0.0, 0.0], None));
        assert_eq!(r.knob, [3.0, 4.0]);
        // Half way right: 50, (0.5, 0), 90°.
        let r = reading([50.0, 0.0], 100.0, 5.0);
        assert_eq!(
            (r.strength, r.direction, r.angle),
            (50, [0.5, 0.0], Some(90.0))
        );
        // Past the edge, straight up: 100, (0, 1), 0°, knob cut to the radius.
        let r = reading([0.0, 300.0], 100.0, 5.0);
        assert_eq!(
            (r.strength, r.direction, r.angle),
            (100, [0.0, 1.0], Some(0.0))
        );
        assert_eq!(r.knob, [0.0, 100.0]);
        // Down and left: 225°.
        let r = reading([-100.0, -100.0], 100.0, 0.0);
        assert_eq!(r.strength, 100);
        assert!((r.angle.unwrap() - 225.0).abs() < 1e-9);
        assert!((r.direction[0] + std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        // Just outside the deadzone: at least 1.
        assert_eq!(reading([0.2, 0.0], 100.0, 0.0).strength, 1);
        // A radius of 0: any push is full.
        assert_eq!(reading([0.0, -1.0], 0.0, 0.0).direction, [0.0, -1.0]);
        assert_eq!(reading([f64::NAN, 0.0], 100.0, 0.0).strength, 0);
    }
}
