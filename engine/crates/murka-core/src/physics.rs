//! Physics of the running scene (`docs/ARCHITECTURE.md` §8.3, `docs/engine-api.md` §10):
//! one Box2D world per scene, a body for every object with a `type`, kept in step with the
//! scene tree.
//!
//! - **Bodies follow the objects' settings.** Before every fixed step, [`ScenePhysics::sync`]
//!   walks the objects in tree order: an object with `type` gets a body (made on first
//!   use, so `create.Square(...).type = dynamic` works on the next line); `type`,
//!   `gravity`, `body.canRotate` and the shape (`size`, `scale`, `rounding`, `body.shape`,
//!   `body.rounding`) are compared with what the body was made from and updated when they
//!   changed; objects that were destroyed, left the tree or lost their `type` lose their
//!   body. A destroyed object stops colliding at once, not only at the end of the frame.
//!   A dynamic body whose shapes were rebuilt inside static or kinematic ground (a texture
//!   change rebuilt its traced outline) is pushed straight out at once (decision 101a).
//! - **Scripts teleport, physics moves.** The world pose of every body is remembered after
//!   each step; an object whose pose differs before the next step was moved by a script
//!   (`x = ...`, a smooth change) and is put there with `b2Body_SetTransform`. After the
//!   step, the bodies that Box2D moved write their pose back into their objects (into the
//!   parent's space for children of other objects).
//! - **`move(dx, dy)`** of a dynamic or kinematic object is a speed for one step
//!   ([`ScenePhysics::move_object`]): the speed along the moved axes is set so the body
//!   travels that far, and the previous speed of those axes is restored after the step.
//!   Before the step both cast their shape and go only up to the first solid surface
//!   ([`ScenePhysics::limit_move`]), so `move` never presses into anything (no sticking to
//!   walls, no crushed or launched objects): a kinematic object stops there, a dynamic one
//!   slides along it; both push loose dynamic objects. Objects without a body (and static
//!   ones) move at once.
//! - **Drawn between steps.** Physics moves objects only in fixed steps, while frames come
//!   at their own (and uneven) times: a frame may run no step or two. So every body keeps
//!   its object's local pose from before and after the last step, and the frame is drawn
//!   in between, `accumulator / fixed_dt` of the way ([`ScenePhysics::shown_poses`], render
//!   interpolation). Only drawing (and the camera following an object) uses that; scripts
//!   always see the real values. An object whose values changed since the step (a script
//!   put it somewhere, a smooth change runs) is drawn where it really is, so a teleport is
//!   never smeared; the next step starts from there.
//! - **Shapes** (`docs/collision-editor.md` §4.6): a box or circle, or the convex pieces of
//!   a `.mcol` file or of the traced outline of the object's picture ([`ShapePlan`]), fitted
//!   to the object's size and mirror. The pieces come from the world's
//!   [`CollisionStore`], which the world fills before the sync (physics never reads files).
//! - **Events.** Contact begin events of each step become pairs of objects
//!   ([`ScenePhysics::take_collisions`]) for the `collision` handlers. A body of several
//!   pieces starts touching once: touching shape pairs are counted per object pair, and only
//!   the first one reports a collision.
//! - **Sensors** (`body.sensor`, decision 74a): every shape of the body is a Box2D sensor, so
//!   it never pushes and is never pushed; its overlap begin events report collisions exactly
//!   like contacts (once per start of overlapping, older object first), and its overlaps count
//!   for `isTouching`. As for contacts, a pair reports only when one of the two bodies is
//!   dynamic. A sensor also senses other sensors. Contacts, `move` casts and `isGrounded`
//!   never see sensor shapes (Box2D makes no contacts for them, and the casts skip them).
//!
//! Units are the engine's (pixels, y up, clockwise degrees); `murka-physics` converts to
//! meters with the project's `physics.pixelsPerMeter`.

use murka_i18n::t;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The shapes of [`BodyOutline`] (re-exported for crates without `murka-physics`).
pub use murka_physics::Geometry;
use murka_physics::{
    Body, BodyKind, BodySettings, DebugLine, PhysicsWorld, ShapeSettings, WorldSettings,
};

use crate::collision::{CollisionStore, ConvexSet};
use crate::draw::{RenderPoses, Xform, global_xform};
use crate::node::{BodyShape, BodyType, ObjectData, Shape};
use crate::tree::{NodeId, SceneTree};

/// Gravity at `game.gravity = 100`, in game pixels per second² (`engine-api.md` §10.3).
pub const GRAVITY: f64 = 980.0;

/// Slack for comparing the hit normal with `groundCheck.angle` (a flat floor's normal is
/// not exactly (0, 1) after the float math of Box2D).
const ANGLE_EPSILON: f64 = 1e-4;

/// How many objects in a row a dynamic object's `move` looks through to tell whether they
/// can be pushed (a crate pushing a crate against a wall).
const PUSH_DEPTH: usize = 3;

/// How many surfaces one `move` of a dynamic object slides along (a corner has two).
const MOVE_SLIDES: usize = 3;

/// What stops an object's `move` (`ScenePhysics::limit_move`).
struct MoveRules {
    /// The axes the object was asked to move.
    axes: [bool; 2],
    /// Surfaces whose normal points up at least this much are ground (`groundCheck.angle`)
    /// that a sideways move walks up.
    min_up: f64,
}

/// A surface that stops a `move` (`ScenePhysics::blocker`).
struct Block {
    /// How much of the move can be done before touching it (0..1).
    fraction: f64,
    /// Its normal, toward the moving object.
    normal: [f64; 2],
}

/// Where an object is in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    x: f64,
    y: f64,
    /// Clockwise degrees, not wrapped (an object that turned twice is at 720).
    rotation: f64,
}

impl Pose {
    fn of(xf: Xform) -> Pose {
        Pose {
            x: xf.x,
            y: xf.y,
            rotation: xf.rotation,
        }
    }
}

/// An object's own `x`, `y` and `rotation` (in its parent's space).
type Local = [f64; 3];

fn local_of(tree: &SceneTree, id: NodeId) -> Option<Local> {
    let o = tree.get(id)?.kind.object()?;
    Some([o.x, o.y, o.rotation])
}

/// `a` to `b`, `t` of the way; the rotation turns the short way round (an object that
/// crossed 180° is not spun back through 0°).
fn lerp_local(a: Local, b: Local, t: f64) -> Local {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + wrap180(b[2] - a[2]) * t,
    ]
}

/// The collision shapes of a body.
#[derive(Clone, Debug)]
enum ShapePlan {
    /// No collision shape.
    None,
    /// A box or a circle.
    One(Geometry),
    /// Convex pieces (of a collision file or a traced picture) in file units, stretched by
    /// `scale` and mirrored; `fallback` is used when every piece is too small for Box2D.
    Set {
        set: Rc<ConvexSet>,
        scale: [f64; 2],
        flip_x: bool,
        fallback: Geometry,
    },
}

impl PartialEq for ShapePlan {
    /// Pieces compare by identity: a body is rebuilt only when the file, the traced
    /// picture, the object's size or scale, or the effective mirror change.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ShapePlan::None, ShapePlan::None) => true,
            (ShapePlan::One(a), ShapePlan::One(b)) => a == b,
            (
                ShapePlan::Set {
                    set: a,
                    scale: sa,
                    flip_x: fa,
                    fallback: ba,
                },
                ShapePlan::Set {
                    set: b,
                    scale: sb,
                    flip_x: fb,
                    fallback: bb,
                },
            ) => Rc::ptr_eq(a, b) && sa == sb && fa == fb && ba == bb,
            _ => false,
        }
    }
}

/// What a body is made from; a change rebuilds that part of the body.
#[derive(Clone, Debug, PartialEq)]
struct BodyConfig {
    kind: BodyKind,
    gravity_scale: f64,
    fixed_rotation: bool,
    shapes: ShapePlan,
    /// Box2D friction (`body.friction / 100`).
    friction: f64,
    /// Box2D restitution (`body.bounce / 100`).
    restitution: f64,
    /// `body.sensor`: Box2D cannot switch a shape to a sensor, so a change rebuilds them.
    sensor: bool,
}

impl BodyConfig {
    fn shape(&self, geometry: Geometry) -> ShapeSettings {
        ShapeSettings {
            friction: self.friction,
            restitution: self.restitution,
            sensor: self.sensor,
            ..ShapeSettings::new(geometry)
        }
    }

    /// Adds the planned shapes to a body without shapes.
    fn add_shapes(&self, w: &mut PhysicsWorld, body: Body) {
        match &self.shapes {
            ShapePlan::None => {}
            ShapePlan::One(g) => {
                w.add_shape(body, &self.shape(*g));
            }
            ShapePlan::Set {
                set,
                scale,
                flip_x,
                fallback,
            } => {
                let mut added = false;
                for g in set.place(*scale, *flip_x) {
                    added |= w.add_shape(body, &self.shape(g));
                }
                // Pieces too small for Box2D (a tiny scale): never a body without shapes.
                if !added {
                    w.add_shape(body, &self.shape(*fallback));
                }
            }
        }
    }
}

struct BodyEntry {
    body: Body,
    slot: u32,
    config: BodyConfig,
    /// The world pose after the last sync or step.
    pose: Pose,
    /// `move(dx, dy)` still to do in the next step (pixels).
    pending: [f64; 2],
    /// The object's local pose before and after the last step (`None` before the first
    /// step), for drawing between them.
    before_step: Option<Local>,
    after_step: Option<Local>,
}

/// The axes whose speed a `move` set for one step, and their speed before it.
struct Override {
    node: NodeId,
    previous: [Option<f64>; 2],
}

/// Why `jump` did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpError {
    /// The object has no body or is not `dynamic`.
    NotDynamic,
}

/// The physics state of the running scene. Ends with the scene (a new scene starts with a
/// new, empty one).
pub struct ScenePhysics {
    world: Option<PhysicsWorld>,
    pixels_per_meter: f64,
    /// World gravity in percent (`game.gravity`), as given to the last sync.
    gravity_percent: f64,
    bodies: HashMap<NodeId, BodyEntry>,
    /// User key of a body → its object.
    slots: Vec<Option<NodeId>>,
    free_slots: Vec<u32>,
    overrides: Vec<Override>,
    collisions: Vec<(NodeId, NodeId)>,
    /// Touching shape pairs per object pair (the older object first by id order), so a
    /// body of several pieces reports a collision once per start of touching.
    touching: HashMap<(NodeId, NodeId), u32>,
    /// The same count for overlapping shape pairs of which one is a sensor (they make no
    /// Box2D contacts, so `isTouching` reads them from here).
    sensing: HashMap<(NodeId, NodeId), u32>,
    /// Draw the outlines of the bodies over the game (`murka run --debug-physics`).
    pub debug_draw: bool,
    /// The world could not be made (reported once).
    failure: Option<String>,
    /// How far the frame is drawn from the last step's start to its end (0..=1).
    render_alpha: f64,
    /// Bodies that the last sync pushed out of the ground after their shapes were rebuilt
    /// (their objects take the new pose at the start of the step).
    pushed: Vec<NodeId>,
}

impl std::fmt::Debug for ScenePhysics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScenePhysics")
            .field("bodies", &self.bodies.len())
            .field("debug_draw", &self.debug_draw)
            .finish_non_exhaustive()
    }
}

/// The type of an object's body (`None`: no physics).
pub(crate) fn kind_of(o: &ObjectData) -> Option<BodyKind> {
    Some(match o.body_type? {
        BodyType::Dynamic => BodyKind::Dynamic,
        BodyType::Static => BodyKind::Static,
        BodyType::Kinematic => BodyKind::Kinematic,
    })
}

/// Where the pieces of an object come from (`docs/collision-editor.md` §4.6), without
/// placing them: the collision file, the picture to trace, or neither. The world uses it
/// to load and trace before the sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShapeSource<'a> {
    /// A box, a circle or nothing.
    Plain,
    /// The pieces of this collision file.
    File(&'a crate::vfs::ResPath),
    /// The traced outline of this picture.
    Outline(&'a crate::vfs::ResPath),
    /// `body.shape = "texture"` without a picture: a rectangle.
    NoPicture,
}

/// The table of §4.6: what an object's body is made of.
pub fn shape_source(o: &ObjectData, kind: BodyKind) -> ShapeSource<'_> {
    match o.body_shape {
        Some(BodyShape::Collision) => o
            .collision
            .as_ref()
            .map_or(ShapeSource::Plain, ShapeSource::File),
        Some(BodyShape::Auto) => {
            if kind == BodyKind::Kinematic || o.shape == Some(Shape::Circle) {
                return ShapeSource::Plain;
            }
            o.outline_picture()
                .map_or(ShapeSource::Plain, ShapeSource::Outline)
        }
        Some(BodyShape::Texture) => o
            .outline_picture()
            .map_or(ShapeSource::NoPicture, ShapeSource::Outline),
        Some(BodyShape::Box | BodyShape::Circle) | None => ShapeSource::Plain,
    }
}

/// The collision shapes of an object (`engine-api.md` §10.2, `docs/collision-editor.md`
/// §4.6) at world scale `scale`. Pieces that are not in `store` (not loaded, or broken) give
/// the rectangle.
fn plan_of(o: &ObjectData, kind: BodyKind, scale: f64, store: &CollisionStore) -> ShapePlan {
    let scale = if scale.is_finite() { scale.abs() } else { 0.0 };
    let [w, h] = o.effective_size();
    let half = [w * scale / 2.0, h * scale / 2.0];
    let rounding = o.rounding.max(o.body_rounding) * scale;
    let circle = Geometry::Circle {
        center: [0.0, 0.0],
        radius: half[0].min(half[1]),
    };
    let rect = Geometry::Box {
        half,
        radius: rounding,
    };
    let fit = |set: Rc<ConvexSet>, flip_x: bool| {
        let factor = |size: f64, of: f64| {
            if of > 0.0 && of.is_finite() {
                size * scale / of
            } else {
                0.0
            }
        };
        let scale = [factor(w, set.size[0]), factor(h, set.size[1])];
        ShapePlan::Set {
            set,
            scale,
            flip_x,
            fallback: rect,
        }
    };
    let Some(shape) = o.body_shape else {
        return ShapePlan::None;
    };
    match shape_source(o, kind) {
        ShapeSource::File(path) => match store.file(path) {
            Some(set) => fit(set, o.flip_x ^ o.collision_flip_x),
            None => ShapePlan::One(rect),
        },
        // The outline matches the drawn picture, so it follows texture.flipX too (§3.2).
        ShapeSource::Outline(picture) => match store.traced(picture) {
            Some(set) => fit(set, o.flip_x ^ o.texture_flip_x),
            None => ShapePlan::One(rect),
        },
        ShapeSource::NoPicture => ShapePlan::One(rect),
        ShapeSource::Plain => match shape {
            BodyShape::Auto if kind == BodyKind::Kinematic => ShapePlan::None,
            BodyShape::Circle => ShapePlan::One(circle),
            BodyShape::Auto if o.shape == Some(Shape::Circle) => ShapePlan::One(circle),
            _ => ShapePlan::One(rect),
        },
    }
}

/// What the editor shows of an object's body (`docs/collision-editor.md` §6).
#[derive(Clone, Debug, PartialEq)]
pub struct BodyOutline {
    /// `"file"` (a `.mcol` file), `"outline"` (the traced picture), `"box"` or `"circle"`.
    pub kind: &'static str,
    /// The shapes in the body's frame (game pixels, y up, before the object's rotation).
    pub shapes: Vec<Geometry>,
}

/// The collision shapes of a physics object as the game builds them at world scale `scale`
/// (pieces placed, mirrored and stretched; a body whose pieces are all too small gets its
/// rectangle). `None`: no physics, or no shape (a kinematic `"auto"` body). Files and
/// traces must be in `store` already ([`crate::engine::World::prepare_body`]).
pub fn body_outline(o: &ObjectData, scale: f64, store: &CollisionStore) -> Option<BodyOutline> {
    let kind = kind_of(o)?;
    let source = shape_source(o, kind);
    match plan_of(o, kind, scale, store) {
        ShapePlan::None => None,
        ShapePlan::One(g) => Some(BodyOutline {
            kind: if matches!(g, Geometry::Circle { .. }) {
                "circle"
            } else {
                "box"
            },
            shapes: vec![g],
        }),
        ShapePlan::Set {
            set,
            scale,
            flip_x,
            fallback,
        } => {
            let mut shapes = set.place(scale, flip_x);
            if shapes.is_empty() {
                shapes.push(fallback);
            }
            Some(BodyOutline {
                kind: if matches!(source, ShapeSource::File(_)) {
                    "file"
                } else {
                    "outline"
                },
                shapes,
            })
        }
    }
}

fn config_of(o: &ObjectData, kind: BodyKind, scale: f64, store: &CollisionStore) -> BodyConfig {
    BodyConfig {
        kind,
        gravity_scale: if o.gravity.is_finite() {
            o.gravity / 100.0
        } else {
            0.0
        },
        fixed_rotation: !o.body_can_rotate,
        shapes: plan_of(o, kind, scale, store),
        // Scripts and scene files already keep them in range; this guards the Box2D asserts.
        friction: percent_of(o.body_friction, BODY_FRICTION_MAX),
        restitution: percent_of(o.body_bounce, 100.0),
        sensor: o.body_sensor,
    }
}

/// The largest `body.friction` in percent (`classdb`): Box2D friction 2.
const BODY_FRICTION_MAX: f64 = 200.0;

/// A percent property as a Box2D factor, kept in 0..`max` percent.
fn percent_of(percent: f64, max: f64) -> f64 {
    if percent.is_finite() {
        percent.clamp(0.0, max) / 100.0
    } else {
        0.0
    }
}

/// `degrees` turned into −180..180.
fn wrap180(degrees: f64) -> f64 {
    let d = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    if d.is_finite() { d } else { 0.0 }
}

/// Writes the pose Box2D gave a body (world pixels, clockwise degrees) into its object, in
/// the parent's space, and remembers it, so the next sync sees no script move.
fn write_back(
    tree: &mut SceneTree,
    id: NodeId,
    entry: &mut BodyEntry,
    ppm: f64,
    position: [f64; 2],
    rotation: f64,
) {
    let Some(parent) = parent_xform(tree, id) else {
        return;
    };
    if parent.scale == 0.0 || !parent.scale.is_finite() {
        return;
    }
    // Box2D keeps positions in 32-bit meters: a body that did not really move comes back as
    // the rounded value of where it was put. Keep the object's exact value then, so resting
    // and teleported objects do not drift by float noise.
    let same = |px: f64, got: f64| ((px / ppm) as f32) as f64 * ppm == got;
    if same(entry.pose.x, position[0])
        && same(entry.pose.y, position[1])
        && wrap180(rotation - entry.pose.rotation).abs() < 1e-3
    {
        return;
    }
    let fixed = entry.config.fixed_rotation;
    // Continuous rotation: Box2D gives −180..180, the object keeps its turns.
    let world_rotation = if fixed {
        entry.pose.rotation
    } else {
        entry.pose.rotation + wrap180(rotation - entry.pose.rotation)
    };
    let (sin, cos) = crate::draw::sin_cos_degrees(parent.rotation);
    let (dx, dy) = (position[0] - parent.x, position[1] - parent.y);
    let lx = (dx * cos - dy * sin) / parent.scale;
    let ly = (dx * sin + dy * cos) / parent.scale;
    let Some(o) = tree.get_mut(id).and_then(|n| n.kind.object_mut()) else {
        return;
    };
    o.x = finite(lx);
    o.y = finite(ly);
    if !fixed {
        o.rotation = finite(world_rotation - parent.rotation);
    }
    if let Some(xf) = global_xform(tree, id) {
        entry.pose = Pose::of(xf);
    }
}

/// The transform of the objects above `id` (identity for objects of the scene root).
fn parent_xform(tree: &SceneTree, id: NodeId) -> Option<Xform> {
    let parent = tree.get(id)?.parent()?;
    match tree.get(parent)?.kind.object() {
        Some(_) => global_xform(tree, parent),
        None => Some(Xform::IDENTITY),
    }
}

impl ScenePhysics {
    /// An empty scene: the Box2D world is made when the first object gets a body.
    pub fn new(pixels_per_meter: f64) -> ScenePhysics {
        ScenePhysics {
            world: None,
            pixels_per_meter,
            gravity_percent: 100.0,
            bodies: HashMap::new(),
            slots: Vec::new(),
            free_slots: Vec::new(),
            overrides: Vec::new(),
            collisions: Vec::new(),
            touching: HashMap::new(),
            sensing: HashMap::new(),
            debug_draw: false,
            failure: None,
            render_alpha: 1.0,
            pushed: Vec::new(),
        }
    }

    /// The same settings with nothing in it (a new scene).
    pub fn reset(&mut self) {
        let debug = self.debug_draw;
        *self = ScenePhysics::new(self.pixels_per_meter);
        self.debug_draw = debug;
    }

    /// How many objects have a body.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    pub fn has_body(&self, id: NodeId) -> bool {
        self.bodies.contains_key(&id)
    }

    /// The error of making the Box2D world, once (for the log).
    pub fn take_failure(&mut self) -> Option<String> {
        self.failure.take()
    }

    fn gravity(&self) -> [f64; 2] {
        let g = if self.gravity_percent.is_finite() {
            self.gravity_percent
        } else {
            0.0
        };
        [0.0, -GRAVITY * g / 100.0]
    }

    fn world(&mut self) -> Option<&mut PhysicsWorld> {
        if self.world.is_none() && self.failure.is_none() {
            let settings = WorldSettings {
                pixels_per_meter: self.pixels_per_meter,
                gravity: self.gravity(),
            };
            match PhysicsWorld::new(settings) {
                Ok(w) => self.world = Some(w),
                Err(e) => self.failure = Some(t!(CorePhysicsOff, error = e.to_string())),
            }
        }
        self.world.as_mut()
    }

    fn slot_for(&mut self, id: NodeId) -> u32 {
        match self.free_slots.pop() {
            Some(s) => {
                self.slots[s as usize] = Some(id);
                s
            }
            None => {
                self.slots.push(Some(id));
                u32::try_from(self.slots.len() - 1).unwrap_or(u32::MAX)
            }
        }
    }

    fn node_of(&self, user: u32) -> Option<NodeId> {
        self.slots.get(user as usize).copied().flatten()
    }

    /// Forgets the touching pairs of an object whose shapes are gone (Box2D's end events of
    /// destroyed shapes cannot be read any more).
    fn forget_touching(&mut self, id: NodeId) {
        self.touching.retain(|&(a, b), _| a != id && b != id);
        self.sensing.retain(|&(a, b), _| a != id && b != id);
    }

    fn remove(&mut self, id: NodeId) {
        self.forget_touching(id);
        if let Some(entry) = self.bodies.remove(&id) {
            if let Some(w) = self.world.as_mut() {
                w.destroy_body(entry.body);
            }
            if let Some(slot) = self.slots.get_mut(entry.slot as usize) {
                *slot = None;
            }
            self.free_slots.push(entry.slot);
        }
    }

    /// Forgets the bodies of freed objects (end of the frame).
    pub fn forget(&mut self, freed: &[NodeId]) {
        for &id in freed {
            self.remove(id);
        }
    }

    /// Makes or updates the body of one object, or removes it when the object should have
    /// none. Returns whether it has a body now.
    fn sync_node(&mut self, tree: &SceneTree, store: &CollisionStore, id: NodeId) -> bool {
        let wanted = tree.get(id).filter(|n| n.is_in_tree()).and_then(|n| {
            let o = n.kind.object()?;
            let kind = kind_of(o)?;
            let xf = global_xform(tree, id)?;
            Some((config_of(o, kind, xf.scale, store), Pose::of(xf)))
        });
        let Some((config, pose)) = wanted else {
            self.remove(id);
            return false;
        };
        if let Some(entry) = self.bodies.get_mut(&id) {
            let Some(w) = self.world.as_mut() else {
                return false;
            };
            let body = entry.body;
            let mut rebuilt = false;
            if config != entry.config {
                let old = entry.config.clone();
                if config.kind != old.kind {
                    w.set_kind(body, config.kind);
                }
                if config.gravity_scale != old.gravity_scale {
                    w.set_gravity_scale(body, config.gravity_scale);
                }
                if config.fixed_rotation != old.fixed_rotation {
                    w.set_fixed_rotation(body, config.fixed_rotation);
                }
                rebuilt = config.shapes != old.shapes || config.sensor != old.sensor;
                if rebuilt {
                    w.clear_shapes(body);
                    config.add_shapes(w, body);
                    w.wake(body);
                } else if (config.friction, config.restitution) != (old.friction, old.restitution) {
                    w.set_material(body, config.friction, config.restitution);
                }
                entry.config = config;
                if rebuilt {
                    self.forget_touching(id);
                }
            }
            let Some(entry) = self.bodies.get_mut(&id) else {
                return false;
            };
            if pose != entry.pose {
                if let Some(w) = self.world.as_mut() {
                    w.set_transform(entry.body, [pose.x, pose.y], pose.rotation);
                }
                entry.pose = pose;
            }
            // New shapes that start inside the ground (a texture change rebuilt the traced
            // outline, a new collision file) are pushed out at once, not softly by Box2D
            // over many steps (`docs/m15.1.md` §15, 101a).
            let dynamic = entry.config.kind == BodyKind::Dynamic && !entry.config.sensor;
            let body = entry.body;
            if rebuilt && dynamic && self.world.as_mut().is_some_and(|w| w.push_out(body)) {
                self.pushed.push(id);
            }
            return true;
        }
        let slot = self.slot_for(id);
        let Some(w) = self.world() else {
            self.slots[slot as usize] = None;
            self.free_slots.push(slot);
            return false;
        };
        let body = w.create_body(&BodySettings {
            kind: config.kind,
            position: [pose.x, pose.y],
            rotation: pose.rotation,
            gravity_scale: config.gravity_scale,
            fixed_rotation: config.fixed_rotation,
            user: slot,
        });
        config.add_shapes(w, body);
        self.bodies.insert(
            id,
            BodyEntry {
                body,
                slot,
                config,
                pose,
                pending: [0.0, 0.0],
                before_step: None,
                after_step: None,
            },
        );
        true
    }

    /// Brings the bodies in line with the objects before a step (see the module docs).
    pub fn sync(&mut self, tree: &SceneTree, gravity_percent: f64, store: &CollisionStore) {
        let gravity_changed = gravity_percent != self.gravity_percent;
        self.gravity_percent = gravity_percent;
        let mut seen: HashSet<NodeId> = HashSet::new();
        for id in tree.tree_order() {
            let has_type = tree
                .get(id)
                .and_then(|n| n.kind.object())
                .is_some_and(|o| o.body_type.is_some());
            if (has_type || self.bodies.contains_key(&id)) && self.sync_node(tree, store, id) {
                seen.insert(id);
            }
        }
        // Objects that left the tree or were destroyed (they are not in the tree order).
        if seen.len() != self.bodies.len() {
            let mut gone: Vec<NodeId> = self
                .bodies
                .keys()
                .filter(|id| !seen.contains(id))
                .copied()
                .collect();
            gone.sort();
            for id in gone {
                self.remove(id);
            }
        }
        if gravity_changed || self.world.is_some() {
            let g = self.gravity();
            if let Some(w) = self.world.as_mut() {
                w.set_gravity(g);
                if gravity_changed {
                    for entry in self.bodies.values() {
                        w.wake(entry.body);
                    }
                }
            }
        }
    }

    /// One fixed step: the pending moves become speeds, Box2D steps, the speeds are
    /// restored, moved bodies write their poses back, and new contacts are collected.
    pub fn step(&mut self, tree: &mut SceneTree, dt: f64) {
        self.collisions.clear();
        let pushed = std::mem::take(&mut self.pushed);
        if self.world.is_none() || dt <= 0.0 || !dt.is_finite() {
            return;
        }
        // Bodies the sync pushed out of the ground: their objects are there at once (also
        // where this step is drawn from).
        if let Some(w) = self.world.as_ref() {
            let ppm = w.pixels_per_meter();
            for id in pushed {
                let Some(entry) = self.bodies.get_mut(&id) else {
                    continue;
                };
                if let Some((position, rotation)) = w.transform(entry.body) {
                    write_back(tree, id, entry, ppm, position, rotation);
                }
            }
        }
        // Pending moves, in tree order (deterministic). An object goes only as far as
        // nothing solid is in the way (`limit_move`).
        let mut moving: Vec<NodeId> = self
            .bodies
            .iter()
            .filter(|(_, e)| e.pending != [0.0, 0.0])
            .map(|(&id, _)| id)
            .collect();
        moving.sort();
        let mut planned = Vec::with_capacity(moving.len());
        for id in moving {
            let Some(entry) = self.bodies.get_mut(&id) else {
                continue;
            };
            let pending = std::mem::take(&mut entry.pending);
            let delta = self.limit_move(tree, id, pending);
            planned.push((id, pending, delta));
        }
        let Some(w) = self.world.as_mut() else {
            return;
        };
        self.overrides.clear();
        for (id, pending, delta) in planned {
            let Some(entry) = self.bodies.get(&id) else {
                continue;
            };
            let Some(mut v) = w.velocity(entry.body) else {
                continue;
            };
            // The axes that still move in the asked direction get the speed for this step.
            // An axis that something solid stopped keeps its own speed: Box2D is then free
            // to let the object slide down a wall or round a corner, or to let a lift that
            // comes toward it push it, and nothing presses it into the obstacle.
            let mut previous = [None, None];
            for axis in 0..2 {
                if pending[axis] != 0.0 && delta[axis] * pending[axis] > 0.0 {
                    previous[axis] = Some(v[axis]);
                    v[axis] = delta[axis] / dt;
                }
            }
            w.set_velocity(entry.body, v);
            self.overrides.push(Override { node: id, previous });
        }
        // Where every object starts this step from (after the sync, so a teleport in
        // `physicsUpdate` starts the drawn movement at the new place, not before it).
        for (&id, entry) in self.bodies.iter_mut() {
            entry.before_step = local_of(tree, id);
        }
        w.step(dt);
        for o in std::mem::take(&mut self.overrides) {
            let Some(entry) = self.bodies.get(&o.node) else {
                continue;
            };
            let Some(mut v) = w.velocity(entry.body) else {
                continue;
            };
            for axis in 0..2 {
                if let Some(p) = o.previous[axis] {
                    v[axis] = p;
                }
            }
            w.set_velocity(entry.body, v);
        }
        // Moved bodies → objects.
        let ppm = w.pixels_per_meter();
        let moves = w.moves().to_vec();
        for m in moves {
            let Some(id) = self.slots.get(m.user as usize).copied().flatten() else {
                continue;
            };
            if let Some(entry) = self.bodies.get_mut(&id) {
                write_back(tree, id, entry, ppm, m.position, m.rotation);
            }
        }
        for (&id, entry) in self.bodies.iter_mut() {
            entry.after_step = local_of(tree, id);
        }
        // New contacts → pairs of objects, the older object first. Begins are counted
        // before ends, so a body that rolls from one piece onto the next (one pair ends, one
        // begins in the same step) does not report a new collision. Sensor overlaps are
        // counted the same way in their own table.
        let begins = w.contact_begins().to_vec();
        let ends = w.contact_ends().to_vec();
        let sensor_begins = w.sensor_begins().to_vec();
        let sensor_ends = w.sensor_ends().to_vec();
        for pair in begins {
            self.begin_touch(tree, pair, false);
        }
        for pair in sensor_begins {
            self.begin_touch(tree, pair, true);
        }
        for pair in ends {
            self.end_touch(pair, false);
        }
        for pair in sensor_ends {
            self.end_touch(pair, true);
        }
    }

    /// Counts a touching shape pair; the first one of an object pair reports a collision.
    fn begin_touch(&mut self, tree: &SceneTree, pair: murka_physics::ContactPair, sensor: bool) {
        let (Some(a), Some(b)) = (self.node_of(pair.a), self.node_of(pair.b)) else {
            return;
        };
        if a == b {
            return;
        }
        let key = (a.min(b), a.max(b));
        let table = if sensor {
            &mut self.sensing
        } else {
            &mut self.touching
        };
        let count = table.entry(key).or_insert(0);
        *count += 1;
        if *count > 1 {
            return;
        }
        // Box2D makes contacts only when one body is dynamic; sensors overlap anything, so
        // the same rule is applied here (a static sensor on the static ground is silent).
        if sensor && !self.any_dynamic(a, b) {
            return;
        }
        let serial = |id: NodeId| tree.get(id).map_or(u64::MAX, |n| n.serial());
        let pair = if serial(a) <= serial(b) {
            (a, b)
        } else {
            (b, a)
        };
        self.collisions.push(pair);
    }

    fn end_touch(&mut self, pair: murka_physics::ContactPair, sensor: bool) {
        let (Some(a), Some(b)) = (self.node_of(pair.a), self.node_of(pair.b)) else {
            return;
        };
        let key = (a.min(b), a.max(b));
        let table = if sensor {
            &mut self.sensing
        } else {
            &mut self.touching
        };
        if let Some(count) = table.get_mut(&key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                table.remove(&key);
            }
        }
    }

    /// One of the two objects has a dynamic body.
    fn any_dynamic(&self, a: NodeId, b: NodeId) -> bool {
        [a, b].iter().any(|id| {
            self.bodies
                .get(id)
                .is_some_and(|e| e.config.kind == BodyKind::Dynamic)
        })
    }

    /// How far between the last step's start and end frames are drawn: the time left in the
    /// accumulator over the step time (the engine sets it after the fixed steps).
    pub fn set_render_alpha(&mut self, alpha: f64) {
        self.render_alpha = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
    }

    pub fn render_alpha(&self) -> f64 {
        self.render_alpha
    }

    /// Every object is drawn where it really is until it moves in the next step (pause).
    pub fn snap(&mut self) {
        for entry in self.bodies.values_mut() {
            entry.before_step = entry.after_step;
        }
    }

    /// Where an object with a body is drawn (local `x`, `y`, `rotation`), when that is not
    /// its own values: between its poses before and after the last step. `None` when it
    /// did not move in that step or its values changed since (a script moved it: it is
    /// drawn there, not smeared).
    pub fn shown_local(&self, tree: &SceneTree, id: NodeId) -> Option<[f64; 3]> {
        let entry = self.bodies.get(&id)?;
        let (before, after) = (entry.before_step?, entry.after_step?);
        if before == after || local_of(tree, id)? != after {
            return None;
        }
        Some(lerp_local(before, after, self.render_alpha))
    }

    /// [`ScenePhysics::shown_local`] of every object that has one (for the draw list).
    pub fn shown_poses(&self, tree: &SceneTree) -> RenderPoses {
        let mut poses = RenderPoses::none();
        for &id in self.bodies.keys() {
            if let Some(pose) = self.shown_local(tree, id) {
                poses.insert(id, pose);
            }
        }
        poses
    }

    /// The pairs of objects that started touching in the last step.
    pub fn take_collisions(&mut self) -> Vec<(NodeId, NodeId)> {
        std::mem::take(&mut self.collisions)
    }

    /// `move(dx, dy)` (`engine-api.md` §10.4). Objects without a body and static ones move
    /// at once; dynamic and kinematic ones in the next step (see the module docs).
    pub fn move_object(
        &mut self,
        tree: &mut SceneTree,
        store: &CollisionStore,
        id: NodeId,
        dx: f64,
        dy: f64,
    ) {
        let (dx, dy) = (finite(dx), finite(dy));
        let kind = tree
            .get(id)
            .filter(|n| n.is_in_tree())
            .and_then(|n| n.kind.object())
            .and_then(kind_of);
        let has_body = match kind {
            Some(BodyKind::Dynamic | BodyKind::Kinematic) => self.sync_node(tree, store, id),
            _ => false,
        };
        if !has_body {
            if let Some(o) = tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
                o.x = finite(o.x + dx);
                o.y = finite(o.y + dy);
            }
            return;
        }
        if let Some(entry) = self.bodies.get_mut(&id) {
            entry.pending[0] += dx;
            entry.pending[1] += dy;
        }
    }

    /// The part of `move(delta)` that a dynamic or kinematic object really does in the next
    /// step, so that `move` never presses into something solid (`engine-api.md` §22.6). A
    /// speed set into a wall every step would make Box2D push back with an unlimited force:
    /// friction would then hold a dynamic object up in the air, and a crate squeezed
    /// against a wall would launch it. So the object's shape is cast along the move, and
    /// it goes up to the first solid surface in the way: a static or kinematic object, or
    /// a dynamic one that is itself stuck behind something solid (a loose dynamic object is
    /// pushed). A kinematic object stops there. A dynamic one slides along the surface
    /// with the rest of the move (only on the axes it was asked to move). While a dynamic
    /// object moves only sideways, ground it could stand on (`groundCheck.angle`) does not
    /// stop it, so it still walks up slopes and small steps.
    fn limit_move(&self, tree: &SceneTree, id: NodeId, delta: [f64; 2]) -> [f64; 2] {
        let (Some(w), Some(entry)) = (self.world.as_ref(), self.bodies.get(&id)) else {
            return delta;
        };
        let dynamic = match entry.config.kind {
            BodyKind::Dynamic => true,
            BodyKind::Kinematic => false,
            BodyKind::Static => return delta,
        };
        if entry.config.shapes == ShapePlan::None {
            return delta;
        }
        let Some(o) = tree.get(id).and_then(|n| n.kind.object()) else {
            return delta;
        };
        let rules = MoveRules {
            axes: [delta[0] != 0.0, delta[1] != 0.0],
            min_up: if dynamic {
                min_up(o.ground_check_angle)
            } else {
                f64::INFINITY // nothing lifts a kinematic object
            },
        };
        // Stop where Box2D starts to treat the shapes as touching, not inside them.
        let slop = murka_physics::LINEAR_SLOP * w.pixels_per_meter();
        let mut done = [0.0, 0.0];
        let mut rest = delta;
        for _ in 0..MOVE_SLIDES {
            let len = rest[0].hypot(rest[1]);
            if len <= 1e-9 {
                return done;
            }
            let Some(block) = self.blocker(tree, id, rest, &rules, PUSH_DEPTH) else {
                return [done[0] + rest[0], done[1] + rest[1]];
            };
            let f = ((block.fraction * len - slop) / len).clamp(0.0, 1.0);
            done = [done[0] + rest[0] * f, done[1] + rest[1] * f];
            if !dynamic {
                return done;
            }
            rest = slide(
                [rest[0] * (1.0 - f), rest[1] * (1.0 - f)],
                block.normal,
                rules.axes,
            );
        }
        done
    }

    /// The first solid surface in the way of the body of `id` moving by `delta` (see
    /// `limit_move`).
    fn blocker(
        &self,
        tree: &SceneTree,
        id: NodeId,
        delta: [f64; 2],
        rules: &MoveRules,
        depth: usize,
    ) -> Option<Block> {
        let (w, entry) = (self.world.as_ref()?, self.bodies.get(&id)?);
        let len = delta[0].hypot(delta[1]);
        let mut contacts = None;
        for hit in w.cast_body(entry.body, delta) {
            let Some(other) = self
                .node_of(hit.other)
                .filter(|&n| n != id && tree.is_alive(n))
            else {
                continue;
            };
            let mut normal = hit.normal;
            if normal == [0.0, 0.0] {
                // Touching or overlapping already: Box2D's contact knows the side. Without
                // one (a kinematic object in a static one) it does not stop it, so it can
                // always get out.
                let found = contacts
                    .get_or_insert_with(|| w.contacts(entry.body))
                    .iter()
                    .find(|c| c.touching && c.other == hit.other)
                    .map(|c| c.normal);
                match found {
                    Some(n) => normal = n,
                    None => continue,
                }
            }
            let into = normal[0] * delta[0] + normal[1] * delta[1];
            if into >= -1e-6 * len {
                continue; // moves along it or away from it
            }
            if !rules.axes[1] && normal[1] >= rules.min_up {
                continue; // ground it can walk up (Box2D lifts it)
            }
            let fraction = hit.fraction.clamp(0.0, 1.0);
            let Some(other_entry) = self.bodies.get(&other) else {
                continue;
            };
            if other_entry.config.kind == BodyKind::Dynamic {
                // A loose object is pushed; one stuck behind something solid is solid too.
                if depth == 0 {
                    continue;
                }
                let rest = [delta[0] * (1.0 - fraction), delta[1] * (1.0 - fraction)];
                match self.blocker(tree, other, rest, rules, depth - 1) {
                    Some(b) => {
                        return Some(Block {
                            fraction: fraction + (1.0 - fraction) * b.fraction,
                            normal,
                        });
                    }
                    None => continue,
                }
            }
            return Some(Block { fraction, normal });
        }
        None
    }

    /// `jump(speed)`: sets the upward speed (pixels per second) of a dynamic object.
    pub fn jump(
        &mut self,
        tree: &SceneTree,
        store: &CollisionStore,
        id: NodeId,
        speed: f64,
    ) -> Result<(), JumpError> {
        if !self.sync_node(tree, store, id) {
            return Err(JumpError::NotDynamic);
        }
        let Some(entry) = self.bodies.get(&id) else {
            return Err(JumpError::NotDynamic);
        };
        if entry.config.kind != BodyKind::Dynamic {
            return Err(JumpError::NotDynamic);
        }
        let Some(w) = self.world.as_mut() else {
            return Err(JumpError::NotDynamic);
        };
        if let Some(v) = w.velocity(entry.body) {
            w.set_velocity(entry.body, [v[0], finite(speed)]);
        }
        Ok(())
    }

    /// The objects this one touches now (`isTouching`), in the order Box2D keeps them.
    pub fn touching(
        &mut self,
        tree: &SceneTree,
        store: &CollisionStore,
        id: NodeId,
    ) -> Vec<NodeId> {
        if !self.sync_node(tree, store, id) {
            return Vec::new();
        }
        let (Some(entry), Some(w)) = (self.bodies.get(&id), self.world.as_ref()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for c in w.contacts(entry.body) {
            if !c.touching {
                continue;
            }
            if let Some(other) = self.node_of(c.other) {
                if other != id && tree.is_alive(other) && !out.contains(&other) {
                    out.push(other);
                }
            }
        }
        // Sensor overlaps (sorted: the table is a hash map).
        let mut sensed: Vec<NodeId> = self
            .sensing
            .keys()
            .filter_map(|&(a, b)| match (a == id, b == id) {
                (true, _) => Some(b),
                (_, true) => Some(a),
                _ => None,
            })
            .filter(|&other| tree.is_alive(other) && self.any_dynamic(id, other))
            .collect();
        sensed.sort();
        for other in sensed {
            if !out.contains(&other) {
                out.push(other);
            }
        }
        out
    }

    /// `isGrounded`: the object stands on something no steeper than `groundCheck.angle`:
    /// it touches it from above, or its shape cast `groundCheck.distance` down hits it.
    pub fn is_grounded(&mut self, tree: &SceneTree, store: &CollisionStore, id: NodeId) -> bool {
        let Some(o) = tree.get(id).and_then(|n| n.kind.object()) else {
            return false;
        };
        let (distance, angle) = (o.ground_check_distance, o.ground_check_angle);
        if !self.sync_node(tree, store, id) {
            return false;
        }
        let (Some(entry), Some(w)) = (self.bodies.get(&id), self.world.as_ref()) else {
            return false;
        };
        let min_up = min_up(angle);
        let ground = |normal: [f64; 2]| normal[1] >= min_up && normal != [0.0, 0.0];
        let alive = |user: u32| {
            self.node_of(user)
                .is_some_and(|n| n != id && tree.is_alive(n))
        };
        if w.contacts(entry.body)
            .iter()
            .any(|c| c.touching && alive(c.other) && ground(c.normal))
        {
            return true;
        }
        let distance = if distance.is_finite() {
            distance.max(0.0)
        } else {
            0.0
        };
        if distance == 0.0 {
            return false;
        }
        w.cast_body(entry.body, [0.0, -distance])
            .iter()
            .any(|h| alive(h.other) && ground(h.normal))
    }

    /// The outlines of every body, in world pixels (for the debug overlay).
    pub fn debug_lines(&self) -> Vec<DebugLine> {
        self.world
            .as_ref()
            .map_or_else(Vec::new, PhysicsWorld::debug_lines)
    }

    /// The Box2D friction and restitution of an object's body (tests, debugging).
    pub fn material(&self, id: NodeId) -> Option<(f64, f64)> {
        let entry = self.bodies.get(&id)?;
        self.world.as_ref()?.material(entry.body)
    }

    /// How many Box2D shapes an object's body has (tests, debugging).
    pub fn shape_count(&self, id: NodeId) -> usize {
        match (self.bodies.get(&id), self.world.as_ref()) {
            (Some(entry), Some(w)) => w.shape_count(entry.body),
            _ => 0,
        }
    }

    /// The speed of an object's body in pixels per second (tests, debugging).
    pub fn velocity(&self, id: NodeId) -> Option<[f64; 2]> {
        let entry = self.bodies.get(&id)?;
        self.world.as_ref()?.velocity(entry.body)
    }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The smallest upward part of a surface normal that counts as ground for a
/// `groundCheck.angle` of `angle` degrees.
fn min_up(angle: f64) -> f64 {
    angle.clamp(0.0, 90.0).to_radians().cos() - ANGLE_EPSILON
}

/// `delta` without its part that goes into a surface with normal `normal`, changing only
/// the `axes` that move (`limit_move`). A wall stops `move(5, 0)` completely; `move(5, 5)`
/// slides along it.
fn slide(delta: [f64; 2], normal: [f64; 2], axes: [bool; 2]) -> [f64; 2] {
    let n = [
        if axes[0] { normal[0] } else { 0.0 },
        if axes[1] { normal[1] } else { 0.0 },
    ];
    let nn = n[0] * n[0] + n[1] * n[1];
    let into = delta[0] * n[0] + delta[1] * n[1];
    if into >= 0.0 || nn <= 1e-12 {
        return delta;
    }
    let k = into / nn;
    [delta[0] - k * n[0], delta[1] - k * n[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_keeps_angles_in_a_half_turn() {
        assert_eq!(wrap180(0.0), 0.0);
        assert_eq!(wrap180(190.0), -170.0);
        assert_eq!(wrap180(-190.0), 170.0);
        assert_eq!(wrap180(720.0), 0.0);
        assert_eq!(wrap180(f64::NAN), 0.0);
    }

    #[test]
    fn lerp_takes_the_short_way_round() {
        assert_eq!(
            lerp_local([0.0, 10.0, 0.0], [10.0, 20.0, 90.0], 0.25),
            [2.5, 12.5, 22.5]
        );
        // 170° → 190° (= -170°): through 180°, not back through 0°.
        let r = lerp_local([0.0, 0.0, 170.0], [0.0, 0.0, -170.0], 0.5)[2];
        assert!((r - 180.0).abs() < 1e-9);
        let r = lerp_local([0.0, 0.0, 350.0], [0.0, 0.0, 370.0], 0.5)[2];
        assert!((r - 360.0).abs() < 1e-9);
    }

    #[test]
    fn automatic_shapes() {
        let store = CollisionStore::new();
        let plan = |o: &ObjectData, kind, scale| plan_of(o, kind, scale, &store);
        let mut o = ObjectData {
            size: Some([100.0, 40.0]),
            ..ObjectData::default()
        };
        assert_eq!(
            plan(&o, BodyKind::Dynamic, 2.0),
            ShapePlan::One(Geometry::Box {
                half: [100.0, 40.0],
                radius: 0.0
            })
        );
        // Kinematic objects have no automatic shape.
        assert_eq!(plan(&o, BodyKind::Kinematic, 1.0), ShapePlan::None);
        o.body_shape = Some(BodyShape::Box);
        assert_ne!(plan(&o, BodyKind::Kinematic, 1.0), ShapePlan::None);
        o.body_shape = Some(BodyShape::Auto);
        o.rounding = 5.0;
        o.body_rounding = 8.0;
        assert_eq!(
            plan(&o, BodyKind::Static, 1.0),
            ShapePlan::One(Geometry::Box {
                half: [50.0, 20.0],
                radius: 8.0
            })
        );
        o.shape = Some(Shape::Circle);
        assert_eq!(
            plan(&o, BodyKind::Static, 1.0),
            ShapePlan::One(Geometry::Circle {
                center: [0.0, 0.0],
                radius: 20.0
            })
        );
        o.body_shape = None;
        assert_eq!(plan(&o, BodyKind::Dynamic, 1.0), ShapePlan::None);
    }

    #[test]
    fn shape_sources() {
        let pic = crate::vfs::ResPath::new("cat.png").unwrap();
        let file = crate::vfs::ResPath::new("cat.mcol").unwrap();
        let mut o = ObjectData {
            texture: Some(pic.clone()),
            ..ObjectData::default()
        };
        assert_eq!(
            shape_source(&o, BodyKind::Dynamic),
            ShapeSource::Outline(&pic)
        );
        assert_eq!(shape_source(&o, BodyKind::Kinematic), ShapeSource::Plain);
        o.body_shape = Some(BodyShape::Texture);
        assert_eq!(
            shape_source(&o, BodyKind::Kinematic),
            ShapeSource::Outline(&pic)
        );
        o.shape = Some(Shape::Circle);
        assert_eq!(
            shape_source(&o, BodyKind::Static),
            ShapeSource::Outline(&pic)
        );
        o.body_shape = Some(BodyShape::Auto);
        assert_eq!(shape_source(&o, BodyKind::Static), ShapeSource::Plain);
        o.body_shape = Some(BodyShape::Box);
        assert_eq!(shape_source(&o, BodyKind::Static), ShapeSource::Plain);
        o.set_collision(Some(file.clone()));
        assert_eq!(o.body_shape, Some(BodyShape::Collision));
        assert_eq!(
            shape_source(&o, BodyKind::Kinematic),
            ShapeSource::File(&file)
        );
        o.set_collision(None);
        assert_eq!(o.body_shape, Some(BodyShape::Auto));
        o.texture = None;
        o.body_shape = Some(BodyShape::Texture);
        assert_eq!(shape_source(&o, BodyKind::Static), ShapeSource::NoPicture);
        // A body that was built from a picture keeps it while animation frames change.
        o.texture = Some(crate::vfs::ResPath::new("frame2.png").unwrap());
        o.body_picture = Some(pic.clone());
        assert_eq!(
            shape_source(&o, BodyKind::Static),
            ShapeSource::Outline(&pic)
        );
    }
}
