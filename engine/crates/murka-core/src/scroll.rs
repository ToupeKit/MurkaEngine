//! `Scroll` objects (`docs/m15.1.md` §6, `docs/engine-api.md` §22.13): live membership by
//! name, the scroll range, fling, and the fingers a scroll watches.
//!
//! - Members are children of the scroll node. A scroll is a pure translation for them: its
//!   own rotation and scale do not turn or scale them, and the scroll position shifts them
//!   (`scroll.y` up, `scroll.x` left). [`child_space`] is that rule; drawing, hit tests and
//!   [`crate::draw::global_xform`] all use it.
//! - Scripts see a member's `x`/`y` in the same coordinates as every other object: where it
//!   is when the scroll is at its start. The node stores them relative to the scroll's
//!   position; [`crate::tree::SceneTree::property`] converts (one rule for scripts, tweens
//!   and scenes).
//! - Membership is a live rule: a name means every object with that name, now or later.
//!   [`World::sync_scroll`] applies the rules; it runs when `objects` is set, when an object
//!   is added to the scene ([`World::add_object`]), when an object is renamed, when a scene
//!   starts and once per frame (so nothing is missed).
//! - A finger that goes down on a scroll (on a member or on its empty area) is watched: past
//!   `deadzone` it scrolls, and the bindings release the member it pressed
//!   (`event.scrolled`).

use crate::classdb::ClassRegistry;
use crate::draw::{Xform, global_xform};
use crate::engine::World;
use crate::input::{Finger, PointerId};
use crate::node::{NodeKind, ObjectData};
use crate::tree::{NodeId, SceneTree};
use murka_i18n::t;

/// `direction` of a scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Vertical,
    Horizontal,
    Both,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Vertical => "vertical",
            Direction::Horizontal => "horizontal",
            Direction::Both => "both",
        }
    }

    pub fn parse(text: &str) -> Option<Direction> {
        Some(match text {
            "vertical" => Direction::Vertical,
            "horizontal" => Direction::Horizontal,
            "both" => Direction::Both,
            _ => return None,
        })
    }

    /// Does it scroll along x, along y?
    pub fn axes(self) -> [bool; 2] {
        match self {
            Direction::Vertical => [false, true],
            Direction::Horizontal => [true, false],
            Direction::Both => [true, true],
        }
    }
}

/// One entry of `objects`: a name (a live rule) or one object.
#[derive(Clone, Debug, PartialEq)]
pub enum Member {
    Name(String),
    Object(NodeId),
}

/// Data of a `Scroll` on top of its [`ObjectData`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollData {
    /// `objects`, as written.
    pub members: Vec<Member>,
    pub deadzone: f64,
    pub direction: Direction,
    pub momentum: bool,
    /// `scroll.x`, `scroll.y`: pixels scrolled from the start (0 to `max`).
    pub offset: [f64; 2],
    /// `scroll.maxX`, `scroll.maxY` (computed from the members, [`World::update_scroll_range`]).
    pub max: [f64; 2],
    /// Fling speed in pixels per second of `offset` (not a property).
    pub velocity: [f64; 2],
}

/// `deadzone` when not set, in game pixels.
pub const DEFAULT_DEADZONE: f64 = 10.0;

impl Default for ScrollData {
    fn default() -> Self {
        ScrollData {
            members: Vec::new(),
            deadzone: DEFAULT_DEADZONE,
            direction: Direction::Vertical,
            momentum: true,
            offset: [0.0, 0.0],
            max: [0.0, 0.0],
            velocity: [0.0, 0.0],
        }
    }
}

impl ScrollData {
    /// The names of the name rules (what `.mscn` files store).
    pub fn names(&self) -> Vec<String> {
        self.members
            .iter()
            .filter_map(|m| match m {
                Member::Name(n) => Some(n.clone()),
                Member::Object(_) => None,
            })
            .collect()
    }
}

/// The space the members of a scroll drawn at `xf` live in: the scroll's position, moved by
/// the scroll position, without its rotation and scale.
pub(crate) fn child_space(xf: Xform, s: &ScrollData) -> Xform {
    Xform {
        x: xf.x - s.offset[0],
        y: xf.y + s.offset[1],
        rotation: 0.0,
        scale: 1.0,
    }
}

/// The scroll's area at `xf` (left, bottom, right, top) in its own space. Rotation is
/// ignored: the area is always upright.
pub(crate) fn area(o: &ObjectData, xf: Xform) -> [f64; 4] {
    let [w, h] = o.effective_size();
    let k = xf.scale.abs();
    let (hw, hh) = (w.abs() * k / 2.0, h.abs() * k / 2.0);
    [xf.x - hw, xf.y - hh, xf.x + hw, xf.y + hh]
}

/// `a` ∩ `b` of two areas (left, bottom, right, top); empty ones have left > right.
pub(crate) fn intersect(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

pub(crate) fn area_contains(a: [f64; 4], p: [f64; 2]) -> bool {
    p[0] >= a[0] && p[0] <= a[2] && p[1] >= a[1] && p[1] <= a[3]
}

/// The scroll a node is a member of (its parent, when that is a scroll).
pub fn scroll_of(tree: &SceneTree, id: NodeId) -> Option<NodeId> {
    let parent = tree.get(id)?.parent()?;
    matches!(tree.get(parent)?.kind, NodeKind::Scroll(..)).then_some(parent)
}

/// The nearest scroll above a node (for objects inside a member).
pub fn enclosing_scroll(tree: &SceneTree, id: NodeId) -> Option<NodeId> {
    let mut at = tree.get(id)?.parent();
    while let Some(p) = at {
        let node = tree.get(p)?;
        if matches!(node.kind, NodeKind::Scroll(..)) {
            return Some(p);
        }
        at = node.parent();
    }
    None
}

/// Why `id` cannot be a member of a scroll, or `None` when it can.
fn member_problem(tree: &SceneTree, scroll: NodeId, id: NodeId) -> Option<String> {
    let node = tree.get(id)?;
    let scroll_name = tree.name_any(scroll).unwrap_or("?");
    let name = node.name();
    let what = match &node.kind {
        NodeKind::Scroll(..) if id == scroll => {
            t!(CoreScrollHoldsItself, scroll = scroll_name, name = name)
        }
        NodeKind::Scroll(..) => t!(CoreScrollNoNesting, name = name, scroll = scroll_name),
        NodeKind::Joystick(..) => t!(CoreScrollJoystickInside, name = name, scroll = scroll_name),
        _ if node.kind.object().is_some_and(|o| o.body_type.is_some()) => {
            t!(CoreScrollBodyInside, name = name, scroll = scroll_name)
        }
        _ => return None,
    };
    Some(what)
}

/// A finger a scroll watches (it went down on the scroll or on one of its members).
#[derive(Clone, Debug, PartialEq)]
struct ScrollFinger {
    pointer: PointerId,
    scroll: NodeId,
    /// Screen coordinates where it went down, and where it was at the last move.
    start: [f64; 2],
    last: [f64; 2],
    /// Past `deadzone`: it scrolls and presses nothing.
    taken: bool,
    /// (time, `offset`) of the last ~0.15 s while taken, for the fling speed.
    samples: Vec<(f64, [f64; 2])>,
}

/// Scroll state of the world that is not in the nodes.
#[derive(Clone, Debug, Default)]
pub struct ScrollSystem {
    /// Scroll nodes seen so far (dead ones are dropped when found).
    known: Vec<NodeId>,
    fingers: Vec<ScrollFinger>,
    /// Real time (seconds) of the scroll steps, for the fling speed.
    clock: f64,
    /// Members that could not join, for the call that caused it (taken by the bindings).
    problems: Vec<String>,
}

/// The fling speed comes from the scrolling of the last this many seconds.
const FLING_WINDOW: f64 = 0.1;
/// A fling loses speed like `e^(-t / FLING_DECAY)`.
const FLING_DECAY: f64 = 0.35;
/// Slower flings stop (pixels per second).
const FLING_STOP: f64 = 8.0;
/// The fastest fling (pixels per second).
const FLING_MAX: f64 = 8000.0;

impl ScrollSystem {
    /// Forgets every finger (a new scene).
    pub fn clear_fingers(&mut self) {
        self.fingers.clear();
    }

    /// Fingers watched by scrolls now.
    pub fn finger_count(&self) -> usize {
        self.fingers.len()
    }

    /// Is this finger scrolling (past its scroll's `deadzone`)?
    pub fn is_scrolling(&self, pointer: PointerId) -> bool {
        self.fingers.iter().any(|f| f.pointer == pointer && f.taken)
    }

    pub(crate) fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }
}

fn scroll_data(tree: &SceneTree, id: NodeId) -> Option<(&ObjectData, &ScrollData)> {
    match &tree.get(id)?.kind {
        NodeKind::Scroll(o, s) => Some((o, s)),
        _ => None,
    }
}

fn scroll_data_mut(tree: &mut SceneTree, id: NodeId) -> Option<&mut ScrollData> {
    match &mut tree.get_mut(id)?.kind {
        NodeKind::Scroll(_, s) => Some(s),
        _ => None,
    }
}

impl World {
    /// Remembers a scroll node (made by a script or placed in a scene).
    pub(crate) fn note_scroll(&mut self, id: NodeId) {
        if !self.scroll.known.contains(&id) {
            self.scroll.known.push(id);
        }
    }

    /// The alive scrolls of the scene, oldest first.
    pub fn scrolls(&mut self) -> Vec<NodeId> {
        let tree = &self.tree;
        self.scroll.known.retain(|&id| {
            tree.get(id)
                .is_some_and(|n| matches!(n.kind, NodeKind::Scroll(..)))
        });
        self.scroll
            .known
            .iter()
            .copied()
            .filter(|&id| self.tree.get(id).is_some_and(|n| n.is_in_tree()))
            .collect()
    }

    /// `create.Scroll(name, x, y, width, height)`.
    pub fn create_scroll(
        &mut self,
        name: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> Result<NodeId, crate::engine::EngineError> {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let Some(NodeKind::Scroll(mut o, s)) = NodeKind::for_class(ClassRegistry::SCROLL) else {
            return Err(crate::engine::EngineError::NoScene);
        };
        o.x = finite(x);
        o.y = finite(y);
        o.size = Some([finite(w).max(0.0), finite(h).max(0.0)]);
        self.create_object(name, NodeKind::Scroll(o, s))
    }

    /// A scene started: its scrolls (`entered` are the nodes placed in it) take their
    /// objects. Objects written inside a scroll's block in a `.mscn` file stay in it.
    /// Returns the objects that could not join.
    pub(crate) fn start_scene_scrolls(&mut self, entered: &[NodeId]) -> Vec<String> {
        self.scroll.known.clear();
        self.scroll.fingers.clear();
        self.scroll.problems.clear();
        for &id in entered {
            if !matches!(
                self.tree.get(id).map(|n| &n.kind),
                Some(NodeKind::Scroll(..))
            ) {
                continue;
            }
            self.note_scroll(id);
            let children: Vec<NodeId> = self
                .tree
                .children(id)
                .filter(|&c| self.tree.get(c).is_some_and(|n| n.kind.object().is_some()))
                .collect();
            if let Some(s) = scroll_data_mut(&mut self.tree, id) {
                for c in children {
                    s.members.push(Member::Object(c));
                }
            }
        }
        self.sync_scrolls(true);
        for id in self.scrolls() {
            self.update_scroll_range(id);
        }
        self.scroll.take_problems()
    }

    /// Sets `objects` of scroll `id` (replacing the list) and applies it at once. Returns
    /// why some object could not join (it stays where it is).
    pub fn set_scroll_members(&mut self, id: NodeId, members: Vec<Member>) -> Result<(), String> {
        let Some(s) = scroll_data_mut(&mut self.tree, id) else {
            return Err(t!(CoreScrollOnlyScrollHasObjects));
        };
        s.members = members;
        self.note_scroll(id);
        self.scroll.problems.clear();
        self.sync_scroll(id, true);
        self.update_scroll_range(id);
        match self.scroll.take_problems().into_iter().next() {
            Some(p) => Err(p),
            None => Ok(()),
        }
    }

    /// Puts object `id` into the scroll whose rules name it (if any): used when an object
    /// joins the scene or is renamed. A problem (a body, another scroll) is kept for
    /// [`ScrollSystem::take_problems`].
    pub(crate) fn join_scrolls(&mut self, id: NodeId) {
        if let Some(NodeKind::Scroll(..)) = self.tree.get(id).map(|n| &n.kind) {
            self.note_scroll(id);
            // Its own rules may name objects that exist already.
            self.sync_scroll(id, true);
            self.update_scroll_range(id);
        }
        if self.scroll.known.is_empty() {
            return;
        }
        let Some(name) = self.tree.get(id).map(|n| n.name().to_owned()) else {
            return;
        };
        let current = scroll_of(&self.tree, id);
        for scroll in self.scrolls() {
            let named = scroll_data(&self.tree, scroll).is_some_and(|(_, s)| {
                s.members
                    .iter()
                    .any(|m| matches!(m, Member::Name(n) if *n == name))
            });
            if named || current == Some(scroll) {
                self.sync_scroll(scroll, true);
                self.update_scroll_range(scroll);
            }
        }
    }

    /// Applies the rules of every scroll (scene start and once per frame).
    pub(crate) fn sync_scrolls(&mut self, report: bool) {
        for scroll in self.scrolls() {
            self.sync_scroll(scroll, report);
        }
    }

    /// Makes the children of scroll `id` exactly the objects its rules name: new ones join
    /// (keeping where they are), objects no longer named go back to the scene root where
    /// they are drawn. With `report`, objects that cannot join are kept as problems.
    pub(crate) fn sync_scroll(&mut self, id: NodeId, report: bool) {
        let Some((_, s)) = scroll_data(&self.tree, id) else {
            return;
        };
        if !self.tree.get(id).is_some_and(|n| n.is_in_tree()) {
            return;
        }
        let rules = s.members.clone();
        let mut wanted: Vec<NodeId> = Vec::new();
        for rule in &rules {
            let ids: Vec<NodeId> = match rule {
                Member::Name(n) => self.tree.find_all_by_name(n).to_vec(),
                Member::Object(o) => vec![*o],
            };
            for m in ids {
                if wanted.contains(&m) || !self.tree.get(m).is_some_and(|n| n.is_in_tree()) {
                    continue;
                }
                let Some(node) = self.tree.get(m) else {
                    continue;
                };
                if node.kind.object().is_none() {
                    continue;
                }
                // Inside a member already (it moves with it), or a member of another scroll.
                let inside = enclosing_scroll(&self.tree, m);
                if inside.is_some() && inside != Some(id) {
                    continue;
                }
                if inside == Some(id) && node.parent() != Some(id) {
                    continue;
                }
                // The scroll itself, or an object the scroll is inside of.
                if m == id || self.is_ancestor(m, id) {
                    if report && m == id {
                        if let Some(p) = member_problem(&self.tree, id, m) {
                            self.scroll.problems.push(p);
                        }
                    }
                    continue;
                }
                if let Some(p) = member_problem(&self.tree, id, m) {
                    if report {
                        self.scroll.problems.push(p);
                    }
                    continue;
                }
                wanted.push(m);
            }
        }
        let current: Vec<NodeId> = self.tree.children(id).collect();
        let objects: Vec<NodeId> = current
            .iter()
            .copied()
            .filter(|&c| self.tree.get(c).is_some_and(|n| n.kind.object().is_some()))
            .collect();
        for c in objects.into_iter().filter(|c| !wanted.contains(c)) {
            self.leave_scroll(c);
        }
        for m in wanted.into_iter().filter(|m| !current.contains(m)) {
            self.enter_scroll(id, m);
        }
    }

    fn is_ancestor(&self, ancestor: NodeId, id: NodeId) -> bool {
        let mut at = self.tree.get(id).and_then(|n| n.parent());
        while let Some(p) = at {
            if p == ancestor {
                return true;
            }
            at = self.tree.get(p).and_then(|n| n.parent());
        }
        false
    }

    /// Moves `member` under `scroll`, keeping where it is (in creation order among the other
    /// members, which is also their drawing order).
    fn enter_scroll(&mut self, scroll: NodeId, member: NodeId) {
        let (Some(world), Some(origin)) = (
            global_xform(&self.tree, member),
            global_xform(&self.tree, scroll),
        ) else {
            return;
        };
        let serial = self.tree.get(member).map_or(0, |n| n.serial());
        let index = self
            .tree
            .children(scroll)
            .take_while(|&c| self.tree.get(c).is_some_and(|n| n.serial() < serial))
            .count();
        if self.tree.move_node(member, scroll, index).is_err() {
            return;
        }
        if let Some(o) = self.tree.get_mut(member).and_then(|n| n.kind.object_mut()) {
            // Relative to the scroll's position: scrolling moves only how it is drawn.
            o.x = world.x - origin.x;
            o.y = world.y - origin.y;
            o.rotation = world.rotation;
            o.scale = world.scale;
        }
    }

    /// Moves a member back to the scene root where it is drawn now.
    fn leave_scroll(&mut self, member: NodeId) {
        let Some(root) = self.tree.root() else {
            return;
        };
        let Some(drawn) = global_xform(&self.tree, member) else {
            return;
        };
        let end = self.tree.children(root).count();
        if self.tree.move_node(member, root, end).is_err() {
            return;
        }
        if let Some(o) = self.tree.get_mut(member).and_then(|n| n.kind.object_mut()) {
            o.x = drawn.x;
            o.y = drawn.y;
            o.rotation = drawn.rotation;
            o.scale = drawn.scale;
        }
    }

    /// Computes `scroll.maxX`/`maxY` of scroll `id` from its members and keeps the scroll
    /// position inside them.
    pub fn update_scroll_range(&mut self, id: NodeId) {
        let Some((o, s)) = scroll_data(&self.tree, id) else {
            return;
        };
        let [w, h] = o.effective_size();
        let k = o.scale.abs();
        let (hw, hh) = (w.abs() * k / 2.0, h.abs() * k / 2.0);
        let axes = s.direction.axes();
        let mut right = f64::NEG_INFINITY;
        let mut bottom = f64::INFINITY;
        for c in self.tree.children(id) {
            let Some(m) = self.tree.get(c).and_then(|n| n.kind.object()) else {
                continue;
            };
            if !m.visible {
                continue;
            }
            let [mw, mh] = m.effective_size();
            let mk = m.scale.abs();
            let (mhw, mhh) = (mw.abs() * mk / 2.0, mh.abs() * mk / 2.0);
            let (sin, cos) = crate::draw::sin_cos_degrees(m.rotation);
            let ex = (mhw * cos).abs() + (mhh * sin).abs();
            let ey = (mhw * sin).abs() + (mhh * cos).abs();
            right = right.max(m.x + ex);
            bottom = bottom.min(m.y - ey);
        }
        let max_x = if axes[0] && right.is_finite() {
            (right - hw).max(0.0)
        } else {
            0.0
        };
        let max_y = if axes[1] && bottom.is_finite() {
            (-hh - bottom).max(0.0)
        } else {
            0.0
        };
        let Some(s) = scroll_data_mut(&mut self.tree, id) else {
            return;
        };
        s.max = [max_x, max_y];
        for axis in 0..2 {
            let clamped = s.offset[axis].clamp(0.0, s.max[axis]);
            if clamped != s.offset[axis] {
                s.offset[axis] = clamped;
                s.velocity[axis] = 0.0;
            }
        }
    }

    /// Once per frame (real time, also while paused): membership, range and fling.
    pub(crate) fn step_scrolls(&mut self, dt: f64) {
        if self.scroll.known.is_empty() {
            return;
        }
        self.scroll.clock += dt;
        let now = self.scroll.clock;
        for id in self.scrolls() {
            self.sync_scroll(id, false);
            self.update_scroll_range(id);
            let held = self
                .scroll
                .fingers
                .iter()
                .any(|f| f.scroll == id && f.taken);
            let Some(s) = scroll_data_mut(&mut self.tree, id) else {
                continue;
            };
            if held {
                let offset = s.offset;
                for f in self
                    .scroll
                    .fingers
                    .iter_mut()
                    .filter(|f| f.scroll == id && f.taken)
                {
                    f.samples.push((now, offset));
                    f.samples.retain(|(t, _)| now - t <= FLING_WINDOW * 1.5);
                }
                continue;
            }
            for axis in 0..2 {
                let v = s.velocity[axis];
                if v == 0.0 {
                    continue;
                }
                let moved = s.offset[axis] + v * dt;
                let clamped = moved.clamp(0.0, s.max[axis]);
                s.offset[axis] = clamped;
                let slower = v * (-dt / FLING_DECAY).exp();
                s.velocity[axis] = if clamped != moved || slower.abs() < FLING_STOP {
                    0.0
                } else {
                    slower
                };
            }
        }
    }

    /// A finger went down on scroll `scroll` (on a member or on its empty area): the scroll
    /// watches it, and a running fling stops.
    pub fn scroll_finger_down(&mut self, f: &Finger, scroll: NodeId) {
        self.scroll.fingers.retain(|x| x.pointer != f.id);
        if let Some(s) = scroll_data_mut(&mut self.tree, scroll) {
            s.velocity = [0.0, 0.0];
        }
        self.scroll.fingers.push(ScrollFinger {
            pointer: f.id,
            scroll,
            start: f.screen,
            last: f.screen,
            taken: false,
            samples: Vec::new(),
        });
    }

    /// A finger moved. Returns true when its scroll takes it now (it passed `deadzone`):
    /// the object it pressed must be released.
    pub fn scroll_finger_move(&mut self, f: &Finger) -> bool {
        let Some(i) = self.scroll.fingers.iter().position(|x| x.pointer == f.id) else {
            return false;
        };
        let scroll = self.scroll.fingers[i].scroll;
        let Some((o, s)) = scroll_data(&self.tree, scroll) else {
            self.scroll.fingers.remove(i);
            return false;
        };
        // World scrolls move with the camera's zoom: the content stays under the finger.
        let zoom = if o.fixed {
            1.0
        } else {
            let z = f64::from(self.input.camera().zoom);
            if z.is_finite() && z > 0.0 { z } else { 1.0 }
        };
        let axes = s.direction.axes();
        let deadzone = s.deadzone;
        let other_scrolls = self
            .scroll
            .fingers
            .iter()
            .any(|x| x.scroll == scroll && x.taken && x.pointer != f.id);
        let finger = &mut self.scroll.fingers[i];
        let mut taken_now = false;
        if !finger.taken {
            let d = [
                (f.screen[0] - finger.start[0]) / zoom,
                (f.screen[1] - finger.start[1]) / zoom,
            ];
            let along = match axes {
                [true, false] => d[0].abs(),
                [false, true] => d[1].abs(),
                _ => d[0].hypot(d[1]),
            };
            if along <= deadzone || other_scrolls {
                return false;
            }
            finger.taken = true;
            finger.last = f.screen;
            finger.samples = vec![(self.scroll.clock, s.offset)];
            taken_now = true;
        }
        let d = [
            (f.screen[0] - finger.last[0]) / zoom,
            (f.screen[1] - finger.last[1]) / zoom,
        ];
        finger.last = f.screen;
        let clock = self.scroll.clock;
        let Some(s) = scroll_data_mut(&mut self.tree, scroll) else {
            return taken_now;
        };
        // The content follows the finger: a finger moving up scrolls down the list.
        if axes[0] {
            s.offset[0] = (s.offset[0] - d[0]).clamp(0.0, s.max[0]);
        }
        if axes[1] {
            s.offset[1] = (s.offset[1] + d[1]).clamp(0.0, s.max[1]);
        }
        s.velocity = [0.0, 0.0];
        let offset = s.offset;
        self.scroll.fingers[i].samples.push((clock, offset));
        taken_now
    }

    /// A finger lifted: a scrolling finger leaves the scroll flinging (with `momentum`).
    pub fn scroll_finger_up(&mut self, f: &Finger) {
        let Some(i) = self.scroll.fingers.iter().position(|x| x.pointer == f.id) else {
            return;
        };
        let finger = self.scroll.fingers.remove(i);
        if !finger.taken {
            return;
        }
        let Some(s) = scroll_data_mut(&mut self.tree, finger.scroll) else {
            return;
        };
        if !s.momentum {
            return;
        }
        let now = self.scroll.clock;
        let Some(&(t1, last)) = finger.samples.last() else {
            return;
        };
        let first = finger
            .samples
            .iter()
            .find(|(t, _)| now - t <= FLING_WINDOW + 1e-9)
            .copied();
        let Some((t0, from)) = first else {
            return;
        };
        let span = t1 - t0;
        if span <= 1e-6 {
            return;
        }
        for axis in 0..2 {
            let v = ((last[axis] - from[axis]) / span).clamp(-FLING_MAX, FLING_MAX);
            s.velocity[axis] = if v.abs() < FLING_STOP { 0.0 } else { v };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_round_trip_and_axes() {
        for d in [Direction::Vertical, Direction::Horizontal, Direction::Both] {
            assert_eq!(Direction::parse(d.as_str()), Some(d));
        }
        assert_eq!(Direction::parse("Vertical"), None);
        assert_eq!(Direction::Vertical.axes(), [false, true]);
        assert_eq!(Direction::Both.axes(), [true, true]);
    }

    #[test]
    fn child_space_is_a_translation_by_the_scroll_position() {
        let s = ScrollData {
            offset: [5.0, 30.0],
            ..ScrollData::default()
        };
        let xf = Xform {
            x: 100.0,
            y: 50.0,
            rotation: 45.0,
            scale: 2.0,
        };
        let c = child_space(xf, &s);
        assert_eq!((c.x, c.y, c.rotation, c.scale), (95.0, 80.0, 0.0, 1.0));
    }

    #[test]
    fn areas_ignore_rotation_and_intersect() {
        let o = ObjectData {
            size: Some([100.0, 40.0]),
            rotation: 30.0,
            ..ObjectData::default()
        };
        let a = area(&o, Xform::of(&o));
        assert_eq!(a, [-50.0, -20.0, 50.0, 20.0]);
        assert!(area_contains(a, [50.0, 0.0]) && !area_contains(a, [0.0, 21.0]));
        let b = intersect(a, [0.0, 0.0, 100.0, 100.0]);
        assert_eq!(b, [0.0, 0.0, 50.0, 20.0]);
    }
}
