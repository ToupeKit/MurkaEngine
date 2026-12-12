//! The input model (`docs/ARCHITECTURE.md` §10, `docs/engine-api.md` §6.8, §7): a queue of
//! raw events from the host, turned once per frame (phase 1) into the events scripts see and
//! a polled snapshot of the fingers that are down; plus the mapping from surface pixels to
//! game coordinates and hit testing of objects.
//!
//! - Hosts push touches in **surface pixels** (origin top-left, y down: what Android's
//!   `MotionEvent` and winit report) or, for tests and `murka run --input`, in **screen
//!   coordinates** (game pixels, origin at the center, y up: where `fixed` objects live).
//! - A pointer id is the host's (Android's pointer id, 0 for the desktop mouse); it stays
//!   the same while the finger is down. Fingers are kept in the order they went down, so
//!   `touch[0]` is the oldest finger still down.
//! - `Cancel` (the system took the gesture) lifts every finger.
//! - With `game.multitouch = false` the game sees one finger: a finger that goes down while
//!   another is down is ignored until it lifts (and switching multitouch off lifts every
//!   finger but the first).
//! - Positions map through the stretch mode and the camera that was **drawn last** (what
//!   the player saw when touching).

use crate::draw::{CameraView, Xform, sin_cos_degrees};
use crate::manifest::Stretch;
use crate::node::{NodeKind, Shape};
use crate::tree::{NodeId, SceneTree};
use crate::view::{ViewFit, fit};

/// A finger's id (the host's pointer id).
pub type PointerId = i64;

/// The key name of Android's Back button (and of Backspace on desktop).
pub const KEY_BACK: &str = "back";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    /// Every finger is lifted (the position is ignored).
    Cancel,
}

/// Where a raw touch is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchPos {
    /// Surface pixels: origin at the top-left corner, y down.
    Surface([f64; 2]),
    /// Game pixels like `fixed` objects: origin at the screen center, y up.
    Screen([f64; 2]),
}

/// An event as a host reports it.
#[derive(Clone, Debug, PartialEq)]
pub enum RawInput {
    Touch {
        phase: TouchPhase,
        id: PointerId,
        pos: TouchPos,
    },
    /// A key went down (`"back"`, `"left"`, `"space"`, `"a"`, ...).
    Key(String),
}

/// A finger as scripts see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    pub id: PointerId,
    /// World coordinates (through the camera): `touch.x`, `touch.y`.
    pub x: f64,
    pub y: f64,
    /// Screen coordinates (an unmoved camera at zoom 1), used for `fixed` objects.
    pub screen: [f64; 2],
}

impl Finger {
    pub fn world(&self) -> [f64; 2] {
        [self.x, self.y]
    }
}

/// An event of this frame, after mapping and filtering.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Down(Finger),
    Move(Finger),
    /// The finger lifted (or was cancelled); its last position.
    Up(Finger),
    Key(String),
}

impl InputEvent {
    /// `event.type` of `input(event)`.
    pub fn kind(&self) -> &'static str {
        match self {
            InputEvent::Down(_) => "down",
            InputEvent::Move(_) => "move",
            InputEvent::Up(_) => "up",
            InputEvent::Key(_) => "key",
        }
    }

    pub fn finger(&self) -> Option<&Finger> {
        match self {
            InputEvent::Down(f) | InputEvent::Move(f) | InputEvent::Up(f) => Some(f),
            InputEvent::Key(_) => None,
        }
    }
}

/// Surface pixels ↔ screen coordinates ↔ world coordinates, exactly as the renderer draws
/// (`murka-render`'s projection: `ndc = (world - camera) * 2 * zoom / visible`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewMapping {
    fit: ViewFit,
    surface: [u32; 2],
    camera: CameraView,
}

impl ViewMapping {
    pub fn new(
        design: [u32; 2],
        surface: [u32; 2],
        stretch: Stretch,
        camera: CameraView,
    ) -> ViewMapping {
        ViewMapping {
            fit: fit(design, surface, stretch),
            surface,
            camera,
        }
    }

    fn zoom(&self) -> f64 {
        let z = f64::from(self.camera.zoom);
        if z.is_finite() && z > 0.0 { z } else { 1.0 }
    }

    /// Surface pixels (y down) → screen coordinates (center origin, y up).
    pub fn surface_to_screen(&self, p: [f64; 2]) -> [f64; 2] {
        let [vx, vy, vw, vh] = self.fit.viewport.map(f64::from);
        let (vw, vh) = (vw.max(1.0), vh.max(1.0));
        // The viewport's y is from the bottom (as glViewport takes it).
        let gl_y = f64::from(self.surface[1]) - p[1];
        // Offsets from the viewport's center first: exact for whole pixels at 1:1.
        let out = [
            (p[0] - vx - vw / 2.0) * self.fit.visible[0] / vw,
            (gl_y - vy - vh / 2.0) * self.fit.visible[1] / vh,
        ];
        out.map(|v| if v.is_finite() { v } else { 0.0 })
    }

    /// Screen coordinates → surface pixels (the inverse of [`Self::surface_to_screen`]).
    pub fn screen_to_surface(&self, p: [f64; 2]) -> [f64; 2] {
        let [vx, vy, vw, vh] = self.fit.viewport.map(f64::from);
        let visible = [self.fit.visible[0].max(1.0), self.fit.visible[1].max(1.0)];
        let gl_y = vy + vh / 2.0 + p[1] * vh / visible[1];
        [
            vx + vw / 2.0 + p[0] * vw / visible[0],
            f64::from(self.surface[1]) - gl_y,
        ]
    }

    /// Screen coordinates → world coordinates (through the camera).
    pub fn screen_to_world(&self, p: [f64; 2]) -> [f64; 2] {
        let z = self.zoom();
        [
            f64::from(self.camera.x) + p[0] / z,
            f64::from(self.camera.y) + p[1] / z,
        ]
    }

    /// Is a surface position inside the game viewport (not in a letterbox bar)? Screen
    /// positions always are.
    fn in_viewport(&self, pos: TouchPos) -> bool {
        let TouchPos::Surface(p) = pos else {
            return true;
        };
        let [vx, vy, vw, vh] = self.fit.viewport.map(f64::from);
        let gl_y = f64::from(self.surface[1]) - p[1];
        // Non-finite positions map to the center, so they count as inside.
        !p.iter().all(|v| v.is_finite())
            || (p[0] >= vx && p[0] <= vx + vw && gl_y >= vy && gl_y <= vy + vh)
    }

    fn finger(&self, id: PointerId, pos: TouchPos) -> Finger {
        let screen = match pos {
            TouchPos::Surface(p) => self.surface_to_screen(p),
            TouchPos::Screen(p) => p.map(|v| if v.is_finite() { v } else { 0.0 }),
        };
        let [x, y] = self.screen_to_world(screen);
        Finger { id, x, y, screen }
    }
}

/// Fingers and events (`World::input`).
#[derive(Clone, Debug, Default)]
pub struct InputState {
    queue: Vec<RawInput>,
    events: Vec<InputEvent>,
    /// Down, oldest first.
    fingers: Vec<Finger>,
    /// Fingers the game does not see (`game.multitouch = false`) until they lift.
    ignored: Vec<PointerId>,
    /// `touch.x`, `touch.y` when no finger is down: where the first finger was last.
    last: [f64; 2],
    /// The camera of the last drawn frame.
    camera: CameraView,
}

impl InputState {
    /// Queues an event for the next frame's input phase.
    pub fn push(&mut self, input: RawInput) {
        // A host that pushes events without running frames must not grow memory forever.
        const MAX_QUEUED: usize = 4096;
        if self.queue.len() < MAX_QUEUED {
            self.queue.push(input);
            return;
        }
        // Over the cap: Down, Up and Cancel are never dropped (a lost Up would hold a
        // finger down forever); a Move replaces the finger's queued Move (keeps the latest);
        // keys are dropped.
        match input {
            RawInput::Touch {
                phase: TouchPhase::Move,
                id,
                ..
            } => {
                // Only the finger's newest queued event, and only if it is a Move.
                let newest = self.queue.iter_mut().rev().find_map(|q| match q {
                    RawInput::Touch {
                        phase,
                        id: qid,
                        pos,
                    } if *qid == id => Some((*phase, pos)),
                    _ => None,
                });
                if let (Some((TouchPhase::Move, old)), RawInput::Touch { pos: new, .. }) =
                    (newest, input)
                {
                    *old = new;
                }
            }
            RawInput::Touch { .. } => self.queue.push(input),
            RawInput::Key(_) => {}
        }
    }

    pub fn touch(&mut self, phase: TouchPhase, id: PointerId, pos: TouchPos) {
        self.push(RawInput::Touch { phase, id, pos });
    }

    pub fn key(&mut self, name: &str) {
        self.push(RawInput::Key(name.to_owned()));
    }

    /// The camera that was just drawn (the engine sets it after each frame).
    pub fn set_camera(&mut self, camera: CameraView) {
        self.camera = camera;
    }

    pub fn camera(&self) -> CameraView {
        self.camera
    }

    /// Fingers that are down, oldest first (`touch[i]`).
    pub fn fingers(&self) -> &[Finger] {
        &self.fingers
    }

    pub fn finger(&self, id: PointerId) -> Option<&Finger> {
        self.fingers.iter().find(|f| f.id == id)
    }

    /// `touch.x`, `touch.y`: the first finger, or where it was last (0, 0 before any touch).
    pub fn position(&self) -> [f64; 2] {
        self.fingers.first().map_or(self.last, Finger::world)
    }

    /// This frame's events (after [`InputState::process`]).
    pub fn events(&self) -> &[InputEvent] {
        &self.events
    }

    pub fn take_events(&mut self) -> Vec<InputEvent> {
        std::mem::take(&mut self.events)
    }

    /// Phase 1: turns the queued raw events into this frame's events and updates the
    /// fingers. Fingers that stay down get their world position again (the camera may have
    /// moved under them).
    pub fn process(&mut self, mapping: &ViewMapping, multitouch: bool) {
        self.events.clear();
        for f in &mut self.fingers {
            [f.x, f.y] = mapping.screen_to_world(f.screen);
        }
        if !multitouch && self.fingers.len() > 1 {
            for f in self.fingers.split_off(1) {
                self.ignored.push(f.id);
                self.events.push(InputEvent::Up(f));
            }
        }
        for raw in std::mem::take(&mut self.queue) {
            match raw {
                RawInput::Key(name) => self.events.push(InputEvent::Key(name)),
                RawInput::Touch {
                    phase: TouchPhase::Cancel,
                    ..
                } => {
                    if let Some(first) = self.fingers.first() {
                        self.last = first.world();
                    }
                    for f in std::mem::take(&mut self.fingers) {
                        self.events.push(InputEvent::Up(f));
                    }
                    self.ignored.clear();
                }
                RawInput::Touch { phase, id, pos } => {
                    // A new touch in a letterbox bar is ignored entirely (fingers already
                    // down keep tracking when they slide onto a bar).
                    if phase == TouchPhase::Down && !mapping.in_viewport(pos) {
                        continue;
                    }
                    let finger = mapping.finger(id, pos);
                    self.touch_event(phase, finger, multitouch);
                }
            }
        }
        if let Some(first) = self.fingers.first() {
            self.last = first.world();
        }
    }

    fn touch_event(&mut self, phase: TouchPhase, finger: Finger, multitouch: bool) {
        let id = finger.id;
        let index = self.fingers.iter().position(|f| f.id == id);
        match phase {
            TouchPhase::Down => {
                // A Down for a finger we think is down means its Up was lost: lift it first.
                self.ignored.retain(|&i| i != id);
                if let Some(i) = index {
                    let old = self.fingers.remove(i);
                    self.events.push(InputEvent::Up(old));
                }
                if !multitouch && !self.fingers.is_empty() {
                    self.ignored.push(id);
                    return;
                }
                self.fingers.push(finger);
                self.events.push(InputEvent::Down(finger));
            }
            TouchPhase::Move => {
                if let Some(i) = index {
                    if self.fingers[i].screen != finger.screen {
                        self.fingers[i] = finger;
                        self.events.push(InputEvent::Move(finger));
                    }
                }
            }
            TouchPhase::Up => {
                if let Some(i) = self.ignored.iter().position(|&x| x == id) {
                    self.ignored.remove(i);
                    return;
                }
                if let Some(i) = index {
                    self.fingers.remove(i);
                    if i == 0 {
                        self.last = finger.world();
                    }
                    self.events.push(InputEvent::Up(finger));
                }
            }
            TouchPhase::Cancel => {}
        }
    }
}

// ---- hit testing ---------------------------------------------------------------------------

/// Is `finger` on object `id` (its shape, in its own rotated and scaled frame)? `fixed`
/// objects are tested in screen coordinates, the others in world coordinates. Objects
/// count by their geometry, not their `alpha` (an invisible button still works), but a
/// hidden object (`visible = false`, also through a hidden parent) takes no touches. A
/// member of a scroll counts only inside the scroll's area and lives in the scroll's space.
/// Not in the tree or not an object: `false`.
pub fn object_contains(tree: &SceneTree, id: NodeId, finger: &Finger) -> bool {
    let Some(node) = tree.get(id).filter(|n| n.is_in_tree()) else {
        return false;
    };
    if is_hidden(tree, id) {
        return false;
    }
    let Some(xf) = crate::draw::global_xform(tree, id) else {
        return false;
    };
    let Some(o) = node.kind.object() else {
        return false;
    };
    let mut fixed = o.fixed;
    if let Some(scroll) = crate::scroll::enclosing_scroll(tree, id) {
        let (Some(s), Some(sxf)) = (
            tree.get(scroll).and_then(|n| n.kind.object()),
            crate::draw::global_xform(tree, scroll),
        ) else {
            return false;
        };
        fixed = s.fixed;
        let area = crate::scroll::area(s, sxf);
        if !crate::scroll::area_contains(area, point(finger, fixed)) {
            return false;
        }
    }
    contains(&node.kind, xf, fixed, finger)
}

/// Where a finger is in the space of an object: screen coordinates for `fixed` ones.
fn point(finger: &Finger, fixed: bool) -> [f64; 2] {
    if fixed { finger.screen } else { finger.world() }
}

/// Objects under the finger, topmost first: the reverse of the drawing order (`fixed`
/// objects above all others, newer above older). Members of a scroll count only inside
/// its area.
pub fn objects_under(tree: &SceneTree, finger: &Finger) -> Vec<NodeId> {
    let Some(root) = tree.root() else {
        return Vec::new();
    };
    let mut world = Vec::new();
    let mut fixed_list = Vec::new();
    // The same walk as `draw::build_draw_list`, so the order is the drawing order. Inside a
    // scroll: its `fixed` and its area.
    type Scope = Option<(bool, [f64; 4])>;
    let mut stack: Vec<(NodeId, Xform, Scope)> = vec![(root, Xform::IDENTITY, None)];
    while let Some((id, parent_xf, scope)) = stack.pop() {
        let Some(node) = tree.get(id) else { continue };
        let mut xf = parent_xf;
        let mut child_scope = scope;
        if let Some(o) = node.kind.object() {
            if !o.visible {
                // Neither it nor its children take touches.
                continue;
            }
            xf = parent_xf.then(Xform::of(o));
            let fixed = scope.map_or(o.fixed, |(f, _)| f);
            let inside = scope
                .is_none_or(|(_, area)| crate::scroll::area_contains(area, point(finger, fixed)));
            if inside && contains(&node.kind, xf, fixed, finger) {
                if fixed { &mut fixed_list } else { &mut world }.push(id);
            }
            if let NodeKind::Scroll(_, s) = &node.kind {
                let mut area = crate::scroll::area(o, xf);
                if let Some((_, outer)) = scope {
                    area = crate::scroll::intersect(area, outer);
                }
                child_scope = Some((fixed, area));
                xf = crate::scroll::child_space(xf, s);
            }
        }
        let children: Vec<NodeId> = tree.children(id).collect();
        stack.extend(children.into_iter().rev().map(|c| (c, xf, child_scope)));
    }
    fixed_list.reverse();
    world.reverse();
    fixed_list.extend(world);
    fixed_list
}

/// `visible = false` on the object or on an object it is a child of.
pub fn is_hidden(tree: &SceneTree, id: NodeId) -> bool {
    let mut at = Some(id);
    while let Some(n) = at.and_then(|i| tree.get(i)) {
        if n.kind.object().is_some_and(|o| !o.visible) {
            return true;
        }
        at = n.parent();
    }
    false
}

fn contains(kind: &NodeKind, xf: Xform, fixed: bool, finger: &Finger) -> bool {
    let Some(o) = kind.object() else {
        return false;
    };
    let p = point(finger, fixed);
    if matches!(kind, NodeKind::Scroll(..) | NodeKind::Joystick(..)) {
        // The area, upright (like a scroll's clipping; a joystick's touch area).
        return xf.scale.abs() > 0.0 && crate::scroll::area_contains(crate::scroll::area(o, xf), p);
    }
    let k = xf.scale.abs();
    if !(k > 0.0 && k.is_finite()) {
        return false;
    }
    // Into the object's own frame: undo the clockwise rotation (draw::Xform::then).
    let (sin, cos) = sin_cos_degrees(xf.rotation);
    let (dx, dy) = (p[0] - xf.x, p[1] - xf.y);
    let lx = dx * cos - dy * sin;
    let ly = dx * sin + dy * cos;
    let [w, h] = o.effective_size();
    let (hw, hh) = (w.abs() * k / 2.0, h.abs() * k / 2.0);
    if hw <= 0.0 || hh <= 0.0 {
        return false;
    }
    let is_text = matches!(kind, NodeKind::Text(..));
    if !is_text && o.texture.is_none() && o.shape == Some(Shape::Circle) {
        let r = hw.min(hh);
        return lx * lx + ly * ly <= r * r;
    }
    if lx.abs() > hw || ly.abs() > hh {
        return false;
    }
    // Rounded corners, as drawn: a picture uses the larger of both roundings.
    let rounding = if !is_text && o.texture.is_some() {
        o.texture_rounding.max(o.rounding)
    } else if is_text {
        0.0
    } else {
        o.rounding
    };
    let r = (rounding * k).clamp(0.0, hw.min(hh));
    let qx = lx.abs() - (hw - r);
    let qy = ly.abs() - (hh - r);
    !(qx > 0.0 && qy > 0.0 && qx * qx + qy * qy > r * r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::ObjectData;

    fn mapping(surface: [u32; 2], stretch: Stretch, camera: CameraView) -> ViewMapping {
        ViewMapping::new([720, 1280], surface, stretch, camera)
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn surface_pixels_map_to_game_coordinates() {
        let m = mapping([720, 1280], Stretch::Expand, CameraView::default());
        assert!(close(m.surface_to_screen([360.0, 640.0]), [0.0, 0.0]));
        assert!(close(m.surface_to_screen([0.0, 0.0]), [-360.0, 640.0]));
        assert!(close(m.surface_to_screen([720.0, 1280.0]), [360.0, -640.0]));
        // Half the size: the same game point.
        let m = mapping([360, 640], Stretch::Expand, CameraView::default());
        assert!(close(m.surface_to_screen([90.0, 160.0]), [-180.0, 320.0]));
        // Letterbox (keep): a portrait design in a landscape window has bars at the sides.
        let m = mapping([1280, 720], Stretch::Keep, CameraView::default());
        let [x, y] = m.surface_to_screen([640.0, 360.0]);
        assert!(x.abs() < 1.0 && y.abs() < 1.0, "{x} {y}");
        assert!(m.surface_to_screen([0.0, 360.0])[0] < -360.0);
        // Stretch: uneven scale.
        let m = mapping([1440, 640], Stretch::Stretch, CameraView::default());
        assert!(close(m.surface_to_screen([1440.0, 0.0]), [360.0, 640.0]));
    }

    #[test]
    fn screen_and_surface_round_trip() {
        for stretch in [Stretch::Keep, Stretch::Expand, Stretch::Stretch] {
            let m = mapping([1000, 700], stretch, CameraView::default());
            for p in [[0.0, 0.0], [-300.0, 200.0], [123.5, -456.25]] {
                let back = m.surface_to_screen(m.screen_to_surface(p));
                assert!(close(back, p), "{stretch:?} {p:?} {back:?}");
            }
        }
    }

    #[test]
    fn the_camera_moves_and_zooms_world_positions() {
        let camera = CameraView {
            x: 100.0,
            y: -50.0,
            zoom: 2.0,
        };
        let m = mapping([720, 1280], Stretch::Expand, camera);
        assert!(close(m.screen_to_world([0.0, 0.0]), [100.0, -50.0]));
        assert!(close(m.screen_to_world([200.0, 100.0]), [200.0, 0.0]));
        let f = m.finger(3, TouchPos::Screen([200.0, 100.0]));
        assert_eq!((f.id, f.x, f.y, f.screen), (3, 200.0, 0.0, [200.0, 100.0]));
    }

    fn screen_mapping() -> ViewMapping {
        mapping([720, 1280], Stretch::Expand, CameraView::default())
    }

    fn at(s: &mut InputState, phase: TouchPhase, id: PointerId, x: f64, y: f64) {
        s.touch(phase, id, TouchPos::Screen([x, y]));
    }

    #[test]
    fn fingers_keep_their_order_and_ids() {
        let m = screen_mapping();
        let mut s = InputState::default();
        assert_eq!(s.position(), [0.0, 0.0]);
        at(&mut s, TouchPhase::Down, 7, 10.0, 20.0);
        at(&mut s, TouchPhase::Down, 2, -5.0, 5.0);
        s.process(&m, true);
        assert_eq!(s.events().len(), 2);
        let ids: Vec<_> = s.fingers().iter().map(|f| f.id).collect();
        assert_eq!(ids, [7, 2]);
        assert_eq!(s.position(), [10.0, 20.0]);
        // The first finger lifts: the second becomes touch[0].
        at(&mut s, TouchPhase::Move, 2, -6.0, 5.0);
        at(&mut s, TouchPhase::Move, 2, -6.0, 5.0); // no change: no event
        at(&mut s, TouchPhase::Up, 7, 11.0, 21.0);
        s.process(&m, true);
        let kinds: Vec<_> = s.events().iter().map(InputEvent::kind).collect();
        assert_eq!(kinds, ["move", "up"]);
        assert_eq!(s.fingers()[0].id, 2);
        assert_eq!(s.position(), [-6.0, 5.0]);
        at(&mut s, TouchPhase::Up, 2, -7.0, 4.0);
        s.process(&m, true);
        assert!(s.fingers().is_empty());
        // Where the first finger was last.
        assert_eq!(s.position(), [-7.0, 4.0]);
        // Moves and ups of unknown fingers do nothing.
        at(&mut s, TouchPhase::Move, 9, 0.0, 0.0);
        at(&mut s, TouchPhase::Up, 9, 0.0, 0.0);
        s.process(&m, true);
        assert!(s.events().is_empty());
    }

    #[test]
    fn cancel_and_lost_ups_lift_fingers() {
        let m = screen_mapping();
        let mut s = InputState::default();
        at(&mut s, TouchPhase::Down, 0, 1.0, 1.0);
        at(&mut s, TouchPhase::Down, 1, 2.0, 2.0);
        s.process(&m, true);
        s.touch(TouchPhase::Cancel, 0, TouchPos::Screen([0.0, 0.0]));
        s.process(&m, true);
        let kinds: Vec<_> = s.events().iter().map(InputEvent::kind).collect();
        assert_eq!(kinds, ["up", "up"]);
        assert!(s.fingers().is_empty());
        at(&mut s, TouchPhase::Down, 4, 1.0, 1.0);
        at(&mut s, TouchPhase::Down, 4, 3.0, 3.0);
        s.process(&m, true);
        let kinds: Vec<_> = s.events().iter().map(InputEvent::kind).collect();
        assert_eq!(kinds, ["down", "up", "down"]);
        assert_eq!(s.fingers().len(), 1);
    }

    #[test]
    fn without_multitouch_only_one_finger_counts() {
        let m = screen_mapping();
        let mut s = InputState::default();
        at(&mut s, TouchPhase::Down, 0, 1.0, 1.0);
        at(&mut s, TouchPhase::Down, 1, 2.0, 2.0);
        s.process(&m, false);
        assert_eq!(s.fingers().len(), 1);
        assert_eq!(s.events().len(), 1);
        // The ignored finger's moves and up stay invisible, even after the first lifts.
        at(&mut s, TouchPhase::Up, 0, 1.0, 1.0);
        at(&mut s, TouchPhase::Move, 1, 5.0, 5.0);
        s.process(&m, false);
        assert_eq!(s.events().len(), 1);
        assert!(s.fingers().is_empty());
        at(&mut s, TouchPhase::Up, 1, 5.0, 5.0);
        at(&mut s, TouchPhase::Down, 1, 6.0, 6.0);
        s.process(&m, false);
        assert_eq!(s.fingers()[0].id, 1);
        // Switching multitouch off lifts all fingers but the first.
        at(&mut s, TouchPhase::Down, 2, 1.0, 1.0);
        s.process(&m, true);
        assert_eq!(s.fingers().len(), 2);
        s.process(&m, false);
        assert_eq!(s.fingers().len(), 1);
        assert_eq!(s.events().len(), 1);
        assert_eq!(s.events()[0].kind(), "up");
        assert_eq!(s.events()[0].finger().unwrap().id, 2);
    }

    #[test]
    fn the_queue_is_bounded() {
        let mut s = InputState::default();
        for _ in 0..10_000 {
            s.key("a");
        }
        s.process(&screen_mapping(), true);
        assert_eq!(s.events().len(), 4096);
    }

    fn finger_at(x: f64, y: f64) -> Finger {
        Finger {
            id: 0,
            x,
            y,
            screen: [x, y],
        }
    }

    fn square(x: f64, y: f64, w: f64, h: f64) -> NodeKind {
        NodeKind::GameObject(ObjectData {
            x,
            y,
            size: Some([w, h]),
            shape: Some(Shape::Square),
            ..ObjectData::default()
        })
    }

    #[test]
    fn shapes_contain_points_in_their_own_frame() {
        let xf = |k: &NodeKind| Xform::of(k.object().unwrap());
        let s = square(0.0, 0.0, 100.0, 20.0);
        assert!(contains(
            &s,
            xf(&s),
            s.object().unwrap().fixed,
            &finger_at(50.0, 10.0)
        ));
        assert!(!contains(
            &s,
            xf(&s),
            s.object().unwrap().fixed,
            &finger_at(51.0, 0.0)
        ));
        assert!(!contains(
            &s,
            xf(&s),
            s.object().unwrap().fixed,
            &finger_at(0.0, 11.0)
        ));
        // Turned 90° clockwise: now 20 wide and 100 high.
        let mut r = square(0.0, 0.0, 100.0, 20.0);
        if let NodeKind::GameObject(o) = &mut r {
            o.rotation = 90.0;
        }
        assert!(contains(
            &r,
            xf(&r),
            r.object().unwrap().fixed,
            &finger_at(0.0, 45.0)
        ));
        assert!(!contains(
            &r,
            xf(&r),
            r.object().unwrap().fixed,
            &finger_at(45.0, 0.0)
        ));
        // 45°: the corner direction is outside, the long axis inside.
        if let NodeKind::GameObject(o) = &mut r {
            o.rotation = 45.0;
            o.scale = 2.0;
        }
        // Clockwise with y up: the long axis points to (+x, -y).
        assert!(contains(
            &r,
            xf(&r),
            r.object().unwrap().fixed,
            &finger_at(60.0, -60.0)
        ));
        assert!(!contains(
            &r,
            xf(&r),
            r.object().unwrap().fixed,
            &finger_at(60.0, 60.0)
        ));
        // A circle.
        let c = NodeKind::GameObject(ObjectData {
            size: Some([100.0, 100.0]),
            shape: Some(Shape::Circle),
            ..ObjectData::default()
        });
        assert!(contains(
            &c,
            xf(&c),
            c.object().unwrap().fixed,
            &finger_at(35.0, 35.0)
        ));
        assert!(!contains(
            &c,
            xf(&c),
            c.object().unwrap().fixed,
            &finger_at(40.0, 40.0)
        ));
        // Rounded corners: the corner itself is out, the edge middle is in.
        let mut round = square(0.0, 0.0, 100.0, 100.0);
        if let NodeKind::GameObject(o) = &mut round {
            o.rounding = 50.0;
        }
        assert!(!contains(
            &round,
            xf(&round),
            round.object().unwrap().fixed,
            &finger_at(48.0, 48.0)
        ));
        assert!(contains(
            &round,
            xf(&round),
            round.object().unwrap().fixed,
            &finger_at(49.0, 0.0)
        ));
        // Scale 0 contains nothing.
        let mut zero = square(0.0, 0.0, 100.0, 100.0);
        if let NodeKind::GameObject(o) = &mut zero {
            o.scale = 0.0;
        }
        assert!(!contains(
            &zero,
            xf(&zero),
            zero.object().unwrap().fixed,
            &finger_at(0.0, 0.0)
        ));
    }

    #[test]
    fn fixed_objects_use_screen_coordinates() {
        let mut b = square(0.0, 0.0, 10.0, 10.0);
        if let NodeKind::GameObject(o) = &mut b {
            o.fixed = true;
        }
        let f = Finger {
            id: 0,
            x: 500.0,
            y: 500.0,
            screen: [1.0, 1.0],
        };
        assert!(contains(
            &b,
            Xform::of(b.object().unwrap()),
            b.object().unwrap().fixed,
            &f
        ));
        let w = square(0.0, 0.0, 10.0, 10.0);
        assert!(!contains(
            &w,
            Xform::of(w.object().unwrap()),
            w.object().unwrap().fixed,
            &f
        ));
    }

    #[test]
    fn topmost_first_with_fixed_on_top() {
        let mut tree = SceneTree::new();
        let root = tree.create("Main", NodeKind::Node).unwrap();
        tree.set_root(root).unwrap();
        let mut ids = Vec::new();
        for (name, fixed) in [("Back", false), ("Hud", true), ("Front", false)] {
            let mut k = square(0.0, 0.0, 100.0, 100.0);
            if let NodeKind::GameObject(o) = &mut k {
                o.fixed = fixed;
            }
            let id = tree.create(name, k).unwrap();
            tree.add_child(root, id).unwrap();
            ids.push(id);
        }
        let under = objects_under(&tree, &finger_at(0.0, 0.0));
        assert_eq!(under, [ids[1], ids[2], ids[0]]);
        assert!(objects_under(&tree, &finger_at(300.0, 0.0)).is_empty());
        assert!(object_contains(&tree, ids[0], &finger_at(10.0, 10.0)));
        tree.destroy(ids[0]);
        assert!(!object_contains(&tree, ids[0], &finger_at(10.0, 10.0)));
    }
    #[test]
    fn hidden_objects_and_their_children_take_no_touches() {
        let mut tree = SceneTree::new();
        let root = tree.create("Main", NodeKind::Node).unwrap();
        tree.set_root(root).unwrap();
        let back = tree.create("Back", square(0.0, 0.0, 100.0, 100.0)).unwrap();
        tree.add_child(root, back).unwrap();
        let parent = tree
            .create("Parent", square(0.0, 0.0, 100.0, 100.0))
            .unwrap();
        tree.add_child(root, parent).unwrap();
        let child = tree.create("Child", square(0.0, 0.0, 50.0, 50.0)).unwrap();
        tree.add_child(parent, child).unwrap();
        let at = finger_at(0.0, 0.0);
        assert_eq!(objects_under(&tree, &at), [child, parent, back]);
        if let Some(o) = tree.get_mut(parent).unwrap().kind.object_mut() {
            o.visible = false;
        }
        // The touch goes through to what is below.
        assert_eq!(objects_under(&tree, &at), [back]);
        assert!(is_hidden(&tree, child) && is_hidden(&tree, parent) && !is_hidden(&tree, back));
        assert!(!object_contains(&tree, parent, &at));
        assert!(!object_contains(&tree, child, &at));
        assert!(object_contains(&tree, back, &at));
    }
}
