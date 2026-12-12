//! Safe Box2D v3 wrapper (`docs/ARCHITECTURE.md` §8): a physics world, body and shape
//! handles, unit conversion, the events of each step and debug-draw data as plain values.
//!
//! It knows nothing about scenes or scripts. Callers tag every body with a `u32` *user key*
//! (an index into their own table; Box2D's `void*` user data is only 32 bits on armv7, so a
//! 64-bit node id cannot be stored there directly) and get these keys back in events,
//! contacts and query results.
//!
//! Units at this boundary are the engine's: **pixels** (y up), **degrees with positive =
//! clockwise**, pixels per second. Box2D works in meters and counter-clockwise radians; the
//! conversion happens here, with [`WorldSettings::pixels_per_meter`].
//!
//! Every handle is checked with Box2D's `*_IsValid` before it is used, so a stale handle is
//! a no-op (or `None`) instead of a Box2D assertion.

use core::ffi::{CStr, c_char, c_int, c_void};
use std::f64::consts::PI;
use std::sync::{Mutex, Once};

use murka_box2d_sys as ffi;

/// Version of this crate (shared by the whole workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Box2D sub-steps per step (`ARCHITECTURE.md` §8.3).
pub const SUB_STEPS: i32 = 4;

/// The smallest half extent of a box or radius of a circle, in pixels. Box2D needs shapes
/// clearly larger than its linear slop (0.5 cm); a 0×0 object gets this size.
pub const MIN_HALF_EXTENT: f64 = 1.0;

/// Box2D's linear slop in meters (`B2_LINEAR_SLOP`): the distance at which it treats shapes
/// as touching (shape casts stop there).
pub const LINEAR_SLOP: f64 = 0.005;

/// Positions and speeds beyond this many pixels are clamped before they reach Box2D, whose
/// asserts reject non-finite and absurd values.
const MAX_COORD: f64 = 1.0e7;

/// The range of [`WorldSettings::pixels_per_meter`] that keeps every value Box2D computes
/// finite in `f32`. Release builds compile Box2D's asserts out, so a scale such as
/// `f64::MIN_POSITIVE` (which `project.mproj` accepts) would send infinite positions, and a
/// huge one zero-size shapes (NaN masses), silently into the solver. Box2D is tuned for
/// objects of 0.1–10 m, far inside this range.
const MIN_PIXELS_PER_METER: f64 = 0.1;
const MAX_PIXELS_PER_METER: f64 = 1.0e5;

/// The largest density, friction and restitution passed to Box2D: an `f32` of a huge `f64`
/// is infinite, and an infinite mass or friction turns contacts into NaN.
const MAX_MATERIAL: f64 = 1.0e4;

/// Box2D `safetyFactor` of dynamic bodies (the default is 0.5). Contacts start only within
/// the speculative distance and continuous collision only runs when a body moves further
/// than `safetyFactor` times its smallest extent in one step, so a landing body sank up to
/// 13 px into the ground (circle r = 40 px at 100 px/m, `docs/m15.1.md` §15, answer 97a).
/// With 0.1 no landing went deeper than 0.5 px over jumps of 300 to 1200.
pub const DYNAMIC_SAFETY_FACTOR: f32 = 0.1;

/// How many overlaps one [`PhysicsWorld::push_out`] resolves (deepest first): a body may
/// overlap the ground and a wall, or two pieces of the ground.
const PUSH_OUT_ROUNDS: usize = 4;

/// Why a world could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhysicsError {
    /// Box2D's world table is full (it holds 128 worlds).
    TooManyWorlds,
}

impl std::fmt::Display for PhysicsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PhysicsError::TooManyWorlds => f.write_str("too many physics worlds at once"),
        }
    }
}

impl std::error::Error for PhysicsError {}

/// Settings of a new world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldSettings {
    /// Pixels in one Box2D meter (Box2D is tuned for objects of 0.1–10 m).
    pub pixels_per_meter: f64,
    /// Gravity in pixels per second², y up (`[0, -980]` is Earth-like at 100 px/m).
    pub gravity: [f64; 2],
}

impl Default for WorldSettings {
    fn default() -> Self {
        WorldSettings {
            pixels_per_meter: 100.0,
            gravity: [0.0, -980.0],
        }
    }
}

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Never moves.
    Static,
    /// Moved by its velocity only (no gravity, no forces, not pushed).
    Kinematic,
    /// Gravity, forces and collisions move it.
    Dynamic,
}

impl BodyKind {
    fn raw(self) -> ffi::b2BodyType {
        match self {
            BodyKind::Static => ffi::b2_staticBody,
            BodyKind::Kinematic => ffi::b2_kinematicBody,
            BodyKind::Dynamic => ffi::b2_dynamicBody,
        }
    }
}

/// A new body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodySettings {
    pub kind: BodyKind,
    /// Pixels.
    pub position: [f64; 2],
    /// Degrees, positive = clockwise.
    pub rotation: f64,
    /// 1 = the world's gravity.
    pub gravity_scale: f64,
    /// Keeps the body upright (no rotation from collisions).
    pub fixed_rotation: bool,
    /// The caller's key, given back in events and queries.
    pub user: u32,
}

/// The outline of a shape, in the body's frame (pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Geometry {
    /// A box of `half` extents centered on the body, with corners rounded by `radius`
    /// (the outer size stays `2 * half`). A radius of the smaller half extent or more gives
    /// a capsule along the longer side, or a circle for a square.
    Box { half: [f64; 2], radius: f64 },
    /// A circle around `center` (the body's origin is `[0, 0]`).
    Circle { center: [f64; 2], radius: f64 },
    /// The segment `a`–`b` widened by `radius` (a "pill"). Ends closer than the linear
    /// slop give a circle.
    Capsule {
        a: [f64; 2],
        b: [f64; 2],
        radius: f64,
    },
    /// A convex polygon of `count` (3..=8) corners in any order: Box2D computes their hull
    /// (corners closer than the linear slop are welded). A hull of fewer than 3 corners is
    /// not added ([`PhysicsWorld::add_shape`] returns `false`).
    Polygon { points: [[f64; 2]; 8], count: u8 },
}

/// A new shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeSettings {
    pub geometry: Geometry,
    /// kg per m² (Box2D's default is 1).
    pub density: f64,
    pub friction: f64,
    /// Bounciness, 0 = none.
    pub restitution: f64,
    /// A sensor detects overlaps but does not collide.
    pub sensor: bool,
}

impl ShapeSettings {
    pub fn new(geometry: Geometry) -> Self {
        ShapeSettings {
            geometry,
            density: 1.0,
            friction: 0.6,
            restitution: 0.0,
            sensor: false,
        }
    }
}

/// A body of a [`PhysicsWorld`] (a copyable handle; stale handles are ignored).
#[derive(Clone, Copy, Debug)]
pub struct Body(ffi::b2BodyId);

impl PartialEq for Body {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0, other.0);
        a.index1 == b.index1 && a.world0 == b.world0 && a.generation == b.generation
    }
}

impl Eq for Body {}

/// A body moved during the last step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyMove {
    pub user: u32,
    /// Pixels.
    pub position: [f64; 2],
    /// Degrees, clockwise, in −180..180.
    pub rotation: f64,
}

/// Two bodies started or stopped touching during the last step (their user keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactPair {
    pub a: u32,
    pub b: u32,
}

/// A contact of a body right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The user key of the other body.
    pub other: u32,
    /// Unit normal pointing from the other body toward this one (up for ground below).
    pub normal: [f64; 2],
    /// The shapes touch (Box2D also keeps contacts of shapes that are only close).
    pub touching: bool,
}

/// A hit of a shape cast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CastHit {
    /// The user key of the body hit.
    pub other: u32,
    /// 0..1 of the translation.
    pub fraction: f64,
    /// Unit surface normal at the hit, pointing toward the cast shape. When the shapes
    /// already touched at the start (fraction 0), it is the direction from the other shape
    /// toward this one; `[0, 0]` when they really overlap.
    pub normal: [f64; 2],
}

/// One line of the debug drawing (pixels) and its color (`0xRRGGBB`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DebugLine {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub color: u32,
}

/// Box2D asserts abort with a message instead of unwinding through C (asserts are compiled
/// in only in debug builds).
unsafe extern "C" fn on_assert(
    condition: *const c_char,
    file: *const c_char,
    line: c_int,
) -> c_int {
    let text = |p: *const c_char| {
        if p.is_null() {
            "?".to_owned()
        } else {
            // SAFETY: Box2D passes NUL-terminated string literals (`#condition`, `__FILE__`).
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    };
    eprintln!(
        "Box2D assertion failed: {} at {}:{line}",
        text(condition),
        text(file)
    );
    std::process::abort();
}

/// Box2D keeps its worlds in one global table that `b2CreateWorld`/`b2DestroyWorld` change
/// without a lock. A game uses one thread, but tests (and an editor checking a scene while a
/// game runs) make worlds on several threads, so making and destroying worlds is serialized
/// here. Everything else touches only its own world.
static WORLD_TABLE: Mutex<()> = Mutex::new(());

fn install_assert_handler() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: sets a global function pointer; `on_assert` matches b2AssertCallbackFcn.
        unsafe { ffi::b2SetAssertCallback(Some(on_assert)) };
    });
}

fn finite(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-MAX_COORD, MAX_COORD)
    } else {
        0.0
    }
}

/// Clockwise degrees → Box2D's rotation (counter-clockwise radians).
fn rot_from_degrees(degrees: f64) -> ffi::b2Rot {
    // Box2D's cosine/sine expect −π..π.
    let wrapped = (finite(degrees) + 180.0).rem_euclid(360.0) - 180.0;
    let radians = (-wrapped * PI / 180.0) as f32;
    // SAFETY: a pure math function (Box2D's cross-platform deterministic cosine/sine).
    let cs = unsafe { ffi::b2ComputeCosSin(radians) };
    ffi::b2Rot {
        c: cs.cosine,
        s: cs.sine,
    }
}

/// Box2D's rotation → clockwise degrees in −180..180.
fn degrees_from_rot(q: ffi::b2Rot) -> f64 {
    // Box2D's own b2Atan2 is a fast approximation (about 1e-4 rad off); this value only
    // goes back into objects, never into the simulation, so the exact one is used.
    let radians = f64::from(q.s).atan2(f64::from(q.c));
    let degrees = -radians * 180.0 / PI;
    if degrees == 0.0 { 0.0 } else { degrees }
}

/// The user key stored in Box2D's `void*` user data (fits in 32 bits on every target).
fn user_ptr(user: u32) -> *mut c_void {
    user as usize as *mut c_void
}

fn user_of(ptr: *mut c_void) -> u32 {
    ptr as usize as u32
}

/// A Box2D world.
pub struct PhysicsWorld {
    id: ffi::b2WorldId,
    ppm: f64,
    moves: Vec<BodyMove>,
    begins: Vec<ContactPair>,
    ends: Vec<ContactPair>,
    sensor_begins: Vec<ContactPair>,
    sensor_ends: Vec<ContactPair>,
}

impl std::fmt::Debug for PhysicsWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsWorld")
            .field("pixels_per_meter", &self.ppm)
            .finish_non_exhaustive()
    }
}

impl PhysicsWorld {
    /// A new world: single-threaded (`workerCount = 1`), sleeping and continuous collision
    /// on.
    pub fn new(settings: WorldSettings) -> Result<PhysicsWorld, PhysicsError> {
        install_assert_handler();
        let ppm = if settings.pixels_per_meter.is_finite() && settings.pixels_per_meter > 0.0 {
            settings
                .pixels_per_meter
                .clamp(MIN_PIXELS_PER_METER, MAX_PIXELS_PER_METER)
        } else {
            100.0
        };
        // SAFETY: returns a plain struct of defaults.
        let mut def = unsafe { ffi::b2DefaultWorldDef() };
        def.gravity = ffi::b2Vec2 {
            x: (finite(settings.gravity[0]) / ppm) as f32,
            y: (finite(settings.gravity[1]) / ppm) as f32,
        };
        def.workerCount = 1;
        let guard = WORLD_TABLE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: `def` is a valid world definition made by b2DefaultWorldDef; the world
        // table is locked.
        let id = unsafe { ffi::b2CreateWorld(&def) };
        drop(guard);
        // SAFETY: checks an id by value.
        if id.index1 == 0 || !unsafe { ffi::b2World_IsValid(id) } {
            return Err(PhysicsError::TooManyWorlds);
        }
        Ok(PhysicsWorld {
            id,
            ppm,
            moves: Vec::new(),
            begins: Vec::new(),
            ends: Vec::new(),
            sensor_begins: Vec::new(),
            sensor_ends: Vec::new(),
        })
    }

    pub fn pixels_per_meter(&self) -> f64 {
        self.ppm
    }

    fn meters(&self, pixels: f64) -> f32 {
        (finite(pixels) / self.ppm) as f32
    }

    fn vec(&self, p: [f64; 2]) -> ffi::b2Vec2 {
        ffi::b2Vec2 {
            x: self.meters(p[0]),
            y: self.meters(p[1]),
        }
    }

    fn pixels(&self, v: ffi::b2Vec2) -> [f64; 2] {
        [f64::from(v.x) * self.ppm, f64::from(v.y) * self.ppm]
    }

    /// Gravity in pixels per second², y up.
    pub fn set_gravity(&mut self, gravity: [f64; 2]) {
        let g = self.vec(gravity);
        // SAFETY: `self.id` is the valid world owned by `self`.
        unsafe { ffi::b2World_SetGravity(self.id, g) };
    }

    /// Advances the world by `dt` seconds in [`SUB_STEPS`] sub-steps and collects its
    /// events ([`PhysicsWorld::moves`], [`PhysicsWorld::contact_begins`], ...).
    pub fn step(&mut self, dt: f64) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        // SAFETY: the world is valid and not locked (we never step from a callback).
        unsafe { ffi::b2World_Step(self.id, dt as f32, SUB_STEPS) };
        self.collect_events();
    }

    /// Copies the event arrays of the last step: Box2D's arrays are only valid until the
    /// world is changed, and callers change it while handling events.
    fn collect_events(&mut self) {
        self.moves.clear();
        self.begins.clear();
        self.ends.clear();
        self.sensor_begins.clear();
        self.sensor_ends.clear();
        // SAFETY: the world is valid; the returned arrays hold `count` elements and stay
        // valid until the world is changed, which does not happen in this function.
        unsafe {
            let bodies = ffi::b2World_GetBodyEvents(self.id);
            for e in raw_slice(bodies.moveEvents, bodies.moveCount) {
                let p = e.transform.p;
                self.moves.push(BodyMove {
                    user: user_of(e.userData),
                    position: [f64::from(p.x) * self.ppm, f64::from(p.y) * self.ppm],
                    rotation: degrees_from_rot(e.transform.q),
                });
            }
            let contacts = ffi::b2World_GetContactEvents(self.id);
            for e in raw_slice(contacts.beginEvents, contacts.beginCount) {
                if let Some(pair) = shape_pair(e.shapeIdA, e.shapeIdB) {
                    self.begins.push(pair);
                }
            }
            for e in raw_slice(contacts.endEvents, contacts.endCount) {
                if let Some(pair) = shape_pair(e.shapeIdA, e.shapeIdB) {
                    self.ends.push(pair);
                }
            }
            let sensors = ffi::b2World_GetSensorEvents(self.id);
            for e in raw_slice(sensors.beginEvents, sensors.beginCount) {
                if let Some(pair) = shape_pair(e.sensorShapeId, e.visitorShapeId) {
                    self.sensor_begins.push(pair);
                }
            }
            for e in raw_slice(sensors.endEvents, sensors.endCount) {
                if let Some(pair) = shape_pair(e.sensorShapeId, e.visitorShapeId) {
                    self.sensor_ends.push(pair);
                }
            }
        }
    }

    /// Bodies that moved in the last step (sleeping bodies do not move).
    pub fn moves(&self) -> &[BodyMove] {
        &self.moves
    }

    /// Pairs of bodies that started touching in the last step, in Box2D's order.
    pub fn contact_begins(&self) -> &[ContactPair] {
        &self.begins
    }

    /// Pairs of bodies that stopped touching in the last step.
    pub fn contact_ends(&self) -> &[ContactPair] {
        &self.ends
    }

    /// (sensor body, visitor body) pairs that started overlapping in the last step.
    pub fn sensor_begins(&self) -> &[ContactPair] {
        &self.sensor_begins
    }

    /// (sensor body, visitor body) pairs that stopped overlapping in the last step.
    pub fn sensor_ends(&self) -> &[ContactPair] {
        &self.sensor_ends
    }

    /// A new body (without shapes).
    pub fn create_body(&mut self, settings: &BodySettings) -> Body {
        // SAFETY: returns a plain struct of defaults.
        let mut def = unsafe { ffi::b2DefaultBodyDef() };
        def.type_ = settings.kind.raw();
        def.position = self.vec(settings.position);
        def.rotation = rot_from_degrees(settings.rotation);
        def.gravityScale = gravity_scale(settings.gravity_scale);
        def.motionLocks.angularZ = settings.fixed_rotation;
        def.userData = user_ptr(settings.user);
        if settings.kind == BodyKind::Dynamic {
            def.safetyFactor = DYNAMIC_SAFETY_FACTOR;
        }
        // SAFETY: the world is valid; `def` is a valid body definition (finite values).
        let body = Body(unsafe { ffi::b2CreateBody(self.id, &def) });
        self.fix_mass(body);
        body
    }

    /// A dynamic body without shapes has no mass, and Box2D then applies no gravity to it:
    /// give it 1 kg so it still falls (an object with `body.shape = nil` falls through
    /// everything). Shapes replace this mass when they are added.
    fn fix_mass(&mut self, body: Body) {
        if !self.is_valid(body) {
            return;
        }
        // SAFETY: the body id is valid; the mass data is finite and positive.
        unsafe {
            if ffi::b2Body_GetType(body.0) == ffi::b2_dynamicBody
                && ffi::b2Body_GetMass(body.0) <= 0.0
            {
                ffi::b2Body_SetMassData(
                    body.0,
                    ffi::b2MassData {
                        mass: 1.0,
                        center: ffi::b2Vec2 { x: 0.0, y: 0.0 },
                        rotationalInertia: 0.1,
                    },
                );
            }
        }
    }

    /// Destroys a body and its shapes (no events are sent for it).
    pub fn destroy_body(&mut self, body: Body) {
        if self.is_valid(body) {
            // SAFETY: the body id is valid.
            unsafe { ffi::b2DestroyBody(body.0) };
        }
    }

    pub fn is_valid(&self, body: Body) -> bool {
        // A body id does not name its world's generation, only the slot: a handle of another
        // (or an earlier, dropped) world must not reach a body of this one, nor a world that
        // another thread owns.
        body.0.index1 != 0
            && i32::from(body.0.world0) + 1 == i32::from(self.id.index1)
            // SAFETY: validity check of an id by value; never dereferences anything.
            && unsafe { ffi::b2Body_IsValid(body.0) }
    }

    pub fn set_kind(&mut self, body: Body, kind: BodyKind) {
        if self.is_valid(body) {
            // SAFETY: the body id is valid.
            unsafe { ffi::b2Body_SetType(body.0, kind.raw()) };
            if kind == BodyKind::Dynamic {
                // SAFETY: the body id is valid; the factor is finite and not negative.
                unsafe { ffi::b2Body_SetSafetyFactor(body.0, DYNAMIC_SAFETY_FACTOR) };
            }
            self.fix_mass(body);
        }
    }

    pub fn set_gravity_scale(&mut self, body: Body, scale: f64) {
        if self.is_valid(body) {
            // SAFETY: the body id is valid; the value is finite.
            unsafe {
                ffi::b2Body_SetGravityScale(body.0, gravity_scale(scale));
                ffi::b2Body_SetAwake(body.0, true);
            }
        }
    }

    pub fn set_fixed_rotation(&mut self, body: Body, fixed: bool) {
        if self.is_valid(body) {
            let locks = ffi::b2MotionLocks {
                linearX: false,
                linearY: false,
                angularZ: fixed,
            };
            // SAFETY: the body id is valid.
            unsafe {
                ffi::b2Body_SetMotionLocks(body.0, locks);
                if fixed {
                    ffi::b2Body_SetAngularVelocity(body.0, 0.0);
                }
            }
        }
    }

    /// Wakes every body (after a gravity change, sleeping bodies would not notice it).
    pub fn wake(&mut self, body: Body) {
        if self.is_valid(body) {
            // SAFETY: the body id is valid.
            unsafe { ffi::b2Body_SetAwake(body.0, true) };
        }
    }

    /// Puts a body there at once (pixels, clockwise degrees) and wakes it.
    pub fn set_transform(&mut self, body: Body, position: [f64; 2], rotation: f64) {
        if self.is_valid(body) {
            let p = self.vec(position);
            let q = rot_from_degrees(rotation);
            // SAFETY: the body id is valid; position and rotation are finite.
            unsafe {
                ffi::b2Body_SetTransform(body.0, p, q);
                ffi::b2Body_SetAwake(body.0, true);
            }
        }
    }

    /// Position in pixels and rotation in clockwise degrees.
    pub fn transform(&self, body: Body) -> Option<([f64; 2], f64)> {
        if !self.is_valid(body) {
            return None;
        }
        // SAFETY: the body id is valid.
        let t = unsafe { ffi::b2Body_GetTransform(body.0) };
        Some((self.pixels(t.p), degrees_from_rot(t.q)))
    }

    /// Pixels per second.
    pub fn velocity(&self, body: Body) -> Option<[f64; 2]> {
        if !self.is_valid(body) {
            return None;
        }
        // SAFETY: the body id is valid.
        let v = unsafe { ffi::b2Body_GetLinearVelocity(body.0) };
        Some(self.pixels(v))
    }

    /// Pixels per second; wakes the body.
    pub fn set_velocity(&mut self, body: Body, velocity: [f64; 2]) {
        if self.is_valid(body) {
            let v = self.vec(velocity);
            // SAFETY: the body id is valid; the velocity is finite.
            unsafe {
                ffi::b2Body_SetLinearVelocity(body.0, v);
                ffi::b2Body_SetAwake(body.0, true);
            }
        }
    }

    /// Adds a shape that sends contact events. Returns `false` (and adds nothing) when the
    /// body is gone or the shape is degenerate (a polygon whose hull has no area).
    pub fn add_shape(&mut self, body: Body, settings: &ShapeSettings) -> bool {
        if !self.is_valid(body) {
            return false;
        }
        let Some(raw) = self.geometry(settings.geometry) else {
            return false;
        };
        // SAFETY: returns a plain struct of defaults.
        let mut def = unsafe { ffi::b2DefaultShapeDef() };
        def.density = material(settings.density, 1.0);
        def.material.friction = material(settings.friction, 0.0);
        def.material.restitution = material(settings.restitution, 0.0);
        def.isSensor = settings.sensor;
        def.enableSensorEvents = true;
        def.enableContactEvents = true;
        match raw {
            Raw::Polygon(p) => {
                // SAFETY: the body id is valid; the polygon was made by Box2D's box helpers
                // from extents above the linear slop, or from a hull Box2D computed and
                // found valid (`b2ComputeHull` returned at least 3 corners).
                unsafe { ffi::b2CreatePolygonShape(body.0, &def, &p) };
            }
            Raw::Circle(c) => {
                // SAFETY: as above, with a positive radius.
                unsafe { ffi::b2CreateCircleShape(body.0, &def, &c) };
            }
            Raw::Capsule(c) => {
                // SAFETY: as above; the centers are apart and the radius is positive.
                unsafe { ffi::b2CreateCapsuleShape(body.0, &def, &c) };
            }
        }
        true
    }

    /// The Box2D geometry for a [`Geometry`] in pixels (`None`: degenerate).
    fn geometry(&self, g: Geometry) -> Option<Raw> {
        let min_half = MIN_HALF_EXTENT;
        Some(match g {
            Geometry::Circle { center, radius } => Raw::Circle(ffi::b2Circle {
                center: self.vec(center),
                radius: self.meters(positive_or(radius, 0.0).max(min_half)),
            }),
            Geometry::Capsule { a, b, radius } => {
                let radius = positive_or(radius, 0.0).max(min_half);
                let (ma, mb) = (self.vec(a), self.vec(b));
                let apart = f64::from(ma.x - mb.x).hypot(f64::from(ma.y - mb.y));
                if apart < LINEAR_SLOP {
                    let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                    return Some(Raw::Circle(ffi::b2Circle {
                        center: self.vec(c),
                        radius: self.meters(radius),
                    }));
                }
                Raw::Capsule(ffi::b2Capsule {
                    center1: ma,
                    center2: mb,
                    radius: self.meters(radius),
                })
            }
            Geometry::Polygon { points, count } => {
                let n = usize::from(count).min(points.len());
                if n < 3 {
                    return None;
                }
                let corners: Vec<ffi::b2Vec2> = points[..n].iter().map(|&p| self.vec(p)).collect();
                // SAFETY: `corners` holds `n` (3..=8) finite points; the hull is a plain
                // struct returned by value.
                let hull = unsafe { ffi::b2ComputeHull(corners.as_ptr(), n as c_int) };
                if hull.count < 3 {
                    return None;
                }
                // SAFETY: the hull is valid (Box2D computed it and kept at least 3 corners).
                Raw::Polygon(unsafe { ffi::b2MakePolygon(&hull, 0.0) })
            }
            Geometry::Box { half, radius } => {
                let hx = positive_or(half[0], 0.0).max(min_half);
                let hy = positive_or(half[1], 0.0).max(min_half);
                let r = positive_or(radius, 0.0).min(hx.min(hy));
                // Inner extents below 1 px make Box2D's polygon degenerate: use a capsule
                // (or a circle) of the full rounding instead.
                if hx.min(hy) - r < min_half {
                    if (hx - hy).abs() < min_half {
                        return Some(Raw::Circle(ffi::b2Circle {
                            center: ffi::b2Vec2 { x: 0.0, y: 0.0 },
                            radius: self.meters(hx.min(hy)),
                        }));
                    }
                    let (c1, c2, radius) = if hx > hy {
                        ([-(hx - hy), 0.0], [hx - hy, 0.0], hy)
                    } else {
                        ([0.0, -(hy - hx)], [0.0, hy - hx], hx)
                    };
                    return Some(Raw::Capsule(ffi::b2Capsule {
                        center1: self.vec(c1),
                        center2: self.vec(c2),
                        radius: self.meters(radius),
                    }));
                }
                let polygon = if r > 0.0 {
                    // SAFETY: pure geometry helpers; extents and radius are positive.
                    unsafe {
                        ffi::b2MakeRoundedBox(
                            self.meters(hx - r),
                            self.meters(hy - r),
                            self.meters(r),
                        )
                    }
                } else {
                    // SAFETY: pure geometry helper; extents are positive.
                    unsafe { ffi::b2MakeBox(self.meters(hx), self.meters(hy)) }
                };
                Raw::Polygon(polygon)
            }
        })
    }

    /// The shape ids of a body.
    fn shapes(&self, body: Body) -> Vec<ffi::b2ShapeId> {
        if !self.is_valid(body) {
            return Vec::new();
        }
        // SAFETY: the body id is valid; the array has room for `count` ids.
        unsafe {
            let count = ffi::b2Body_GetShapeCount(body.0).max(0);
            let mut ids = vec![null_shape(); count as usize];
            let n = ffi::b2Body_GetShapes(body.0, ids.as_mut_ptr(), count);
            ids.truncate(n.max(0) as usize);
            ids
        }
    }

    /// Removes every shape of a body.
    pub fn clear_shapes(&mut self, body: Body) {
        for shape in self.shapes(body) {
            // SAFETY: the shape id came from the valid body just now.
            unsafe { ffi::b2DestroyShape(shape, true) };
        }
        self.fix_mass(body);
    }

    pub fn shape_count(&self, body: Body) -> usize {
        self.shapes(body).len()
    }

    /// Changes the friction and bounciness (restitution) of every shape of a body; its
    /// contacts keep going (no new begin events).
    pub fn set_material(&mut self, body: Body, friction: f64, restitution: f64) {
        let friction = material(friction, 0.0);
        let restitution = material(restitution, 0.0);
        for shape in self.shapes(body) {
            // SAFETY: the shape id came from the valid body just now.
            unsafe {
                ffi::b2Shape_SetFriction(shape, friction);
                ffi::b2Shape_SetRestitution(shape, restitution);
            }
        }
        self.wake(body);
    }

    /// The friction and restitution of a body's first shape (tests, debugging).
    pub fn material(&self, body: Body) -> Option<(f64, f64)> {
        let shape = *self.shapes(body).first()?;
        // SAFETY: the shape id came from the valid body just now.
        unsafe {
            Some((
                f64::from(ffi::b2Shape_GetFriction(shape)),
                f64::from(ffi::b2Shape_GetRestitution(shape)),
            ))
        }
    }

    /// The contacts of a body (also of shapes that are only close: see
    /// [`Contact::touching`]).
    pub fn contacts(&self, body: Body) -> Vec<Contact> {
        if !self.is_valid(body) {
            return Vec::new();
        }
        // SAFETY: the body id is valid; the array has room for `capacity` entries; the
        // shape ids in the data are valid while the world is not changed.
        unsafe {
            let capacity = ffi::b2Body_GetContactCapacity(body.0).max(0);
            if capacity == 0 {
                return Vec::new();
            }
            let mut data: Vec<ffi::b2ContactData> = Vec::with_capacity(capacity as usize);
            let n = ffi::b2Body_GetContactData(body.0, data.as_mut_ptr(), capacity);
            data.set_len(n.clamp(0, capacity) as usize);
            let mut out = Vec::with_capacity(data.len());
            for d in &data {
                let body_a = ffi::b2Shape_GetBody(d.shapeIdA);
                let body_b = ffi::b2Shape_GetBody(d.shapeIdB);
                let n = d.manifold.normal;
                // Box2D's normal points from shape A to shape B.
                let (other, normal) = if Body(body_a) == body {
                    (body_b, [-f64::from(n.x), -f64::from(n.y)])
                } else {
                    (body_a, [f64::from(n.x), f64::from(n.y)])
                };
                out.push(Contact {
                    other: user_of(ffi::b2Body_GetUserData(other)),
                    normal,
                    touching: d.manifold.pointCount > 0,
                });
            }
            out
        }
    }

    /// Casts every non-sensor shape of `body` along `translation` (pixels) and returns the
    /// hits on other bodies' non-sensor shapes, closest first.
    pub fn cast_body(&self, body: Body, translation: [f64; 2]) -> Vec<CastHit> {
        let mut hits = Vec::new();
        if !self.is_valid(body) {
            return hits;
        }
        let shapes = self.shapes(body);
        // SAFETY: the body id is valid.
        let transform = unsafe { ffi::b2Body_GetTransform(body.0) };
        let t = self.vec(translation);
        let mut context = CastContext {
            body: body.0,
            hits: Vec::new(),
        };
        for shape in shapes {
            // SAFETY: shape ids of the valid body; the proxy is built from the shape's own
            // geometry; the callback only reads ids and pushes into `context`, which
            // outlives the call.
            unsafe {
                if ffi::b2Shape_IsSensor(shape) {
                    continue;
                }
                let Some(proxy) = world_proxy(shape, transform) else {
                    continue;
                };
                let origin = ffi::b2Vec2 { x: 0.0, y: 0.0 };
                ffi::b2World_CastShape(
                    self.id,
                    origin,
                    &proxy,
                    t,
                    ffi::b2DefaultQueryFilter(),
                    Some(cast_callback),
                    (&mut context as *mut CastContext).cast(),
                );
            }
        }
        for (shape, user, fraction, normal) in context.hits {
            let mut normal = [f64::from(normal.x), f64::from(normal.y)];
            if normal == [0.0, 0.0] {
                // Box2D reports shapes that touch at the start (closer than its slop) without
                // a normal; the closest points tell which side the other shape is on.
                // SAFETY: both shape ids are valid (no world change since the cast).
                normal = unsafe { self.separation_normal(body, shape) }.unwrap_or(normal);
            }
            hits.push(CastHit {
                other: user,
                fraction: f64::from(fraction),
                normal,
            });
        }
        hits.sort_by(|a, b| a.fraction.total_cmp(&b.fraction));
        hits
    }

    /// Moves a body straight out of the static and kinematic shapes that its non-sensor
    /// shapes overlap by more than Box2D's slop, deepest overlap first, and wakes it; its
    /// speed is kept. Returns whether it moved. Box2D itself resolves an overlap softly, over
    /// many steps: this is for a body whose shapes were just rebuilt inside the ground
    /// (`docs/m15.1.md` §15, 101a).
    pub fn push_out(&mut self, body: Body) -> bool {
        let mut moved = false;
        for _ in 0..PUSH_OUT_ROUNDS {
            let Some((normal, depth)) = self.deepest_overlap(body) else {
                break;
            };
            if f64::from(depth) <= LINEAR_SLOP {
                break;
            }
            // SAFETY: the body id is valid (`deepest_overlap` found shapes on it); the new
            // position is finite (a finite overlap along a unit normal).
            unsafe {
                let t = ffi::b2Body_GetTransform(body.0);
                let p = ffi::b2Vec2 {
                    x: t.p.x + normal.x * depth,
                    y: t.p.y + normal.y * depth,
                };
                ffi::b2Body_SetTransform(body.0, p, t.q);
            }
            moved = true;
        }
        if moved {
            // SAFETY: the body id is valid.
            unsafe { ffi::b2Body_SetAwake(body.0, true) };
        }
        moved
    }

    /// The deepest overlap of a body's non-sensor shapes with static and kinematic
    /// non-sensor shapes: the unit direction that takes the body out and how far (meters).
    fn deepest_overlap(&self, body: Body) -> Option<(ffi::b2Vec2, f32)> {
        if !self.is_valid(body) {
            return None;
        }
        let mut best: Option<(ffi::b2Vec2, f32)> = None;
        // SAFETY: the body id is valid; shape ids come from it or from the overlap query of
        // this world (no world change in between); the proxies are built from the shapes'
        // own geometry; the callback only reads ids and pushes into `context`, which
        // outlives the call.
        unsafe {
            let xf = ffi::b2Body_GetTransform(body.0);
            for shape in self.shapes(body) {
                if ffi::b2Shape_IsSensor(shape) {
                    continue;
                }
                let (Some(own), Some(proxy)) = (local_geometry(shape), world_proxy(shape, xf))
                else {
                    continue;
                };
                let mut context = OverlapContext {
                    body: body.0,
                    shapes: Vec::new(),
                };
                ffi::b2World_OverlapShape(
                    self.id,
                    ffi::b2Vec2 { x: 0.0, y: 0.0 },
                    &proxy,
                    ffi::b2DefaultQueryFilter(),
                    Some(overlap_callback),
                    (&mut context as *mut OverlapContext).cast(),
                );
                for other in context.shapes {
                    let Some(geometry) = local_geometry(other) else {
                        continue;
                    };
                    let other_xf = ffi::b2Body_GetTransform(ffi::b2Shape_GetBody(other));
                    let Some((normal, separation)) = manifold(geometry, other_xf, own, xf) else {
                        continue;
                    };
                    if best.is_none_or(|(_, depth)| -separation > depth) {
                        best = Some((normal, -separation));
                    }
                }
            }
        }
        best
    }

    /// The unit direction from `other` toward the nearest shape of `body`, or `None` when
    /// they overlap (no direction) or a shape is not a convex Box2D shape.
    ///
    /// # Safety
    /// `body` and `other` must be valid ids of this world.
    unsafe fn separation_normal(&self, body: Body, other: ffi::b2ShapeId) -> Option<[f64; 2]> {
        // SAFETY: valid ids (caller); the proxies are built from the shapes' own geometry and
        // the distance query only reads its input.
        unsafe {
            let other_body = ffi::b2Shape_GetBody(other);
            let proxy_b = world_proxy(other, ffi::b2Body_GetTransform(other_body))?;
            let xf = ffi::b2Body_GetTransform(body.0);
            let mut best: Option<(f32, ffi::b2Vec2)> = None;
            for shape in self.shapes(body) {
                if ffi::b2Shape_IsSensor(shape) {
                    continue;
                }
                let Some(proxy_a) = world_proxy(shape, xf) else {
                    continue;
                };
                let input = ffi::b2DistanceInput {
                    proxyA: proxy_a,
                    proxyB: proxy_b,
                    transform: ffi::b2Transform {
                        p: ffi::b2Vec2 { x: 0.0, y: 0.0 },
                        q: ffi::b2Rot { c: 1.0, s: 0.0 },
                    },
                    useRadii: true,
                };
                let mut cache = ffi::b2SimplexCache {
                    count: 0,
                    indexA: [0; 3],
                    indexB: [0; 3],
                };
                let out = ffi::b2ComputeShapeDistance(&input, &mut cache, std::ptr::null_mut(), 0);
                if out.distance > 0.0 && best.is_none_or(|(d, _)| out.distance < d) {
                    best = Some((out.distance, out.normal));
                }
            }
            // The normal points from A (this body) to B (the other shape): turn it around.
            best.map(|(_, n)| [-f64::from(n.x), -f64::from(n.y)])
        }
    }

    /// The outlines of every shape, as lines in pixels (Box2D's debug draw).
    pub fn debug_lines(&self) -> Vec<DebugLine> {
        let mut sink = DebugSink {
            ppm: self.ppm,
            lines: Vec::new(),
        };
        // SAFETY: returns a plain struct of defaults (with empty callbacks).
        let mut draw = unsafe { ffi::b2DefaultDebugDraw() };
        draw.DrawPolygonFcn = Some(draw_polygon);
        draw.DrawSolidPolygonFcn = Some(draw_solid_polygon);
        draw.DrawCircleFcn = Some(draw_circle);
        draw.DrawSolidCircleFcn = Some(draw_solid_circle);
        draw.DrawSolidCapsuleFcn = Some(draw_solid_capsule);
        draw.DrawLineFcn = Some(draw_line);
        draw.drawShapes = true;
        draw.context = (&mut sink as *mut DebugSink).cast();
        // SAFETY: the world is valid and not locked; the callbacks only push into `sink`,
        // which outlives the call.
        unsafe { ffi::b2World_Draw(self.id, &mut draw) };
        sink.lines
    }
}

impl Drop for PhysicsWorld {
    fn drop(&mut self) {
        let _guard = WORLD_TABLE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the world is valid until here and nothing uses it afterwards; the world
        // table is locked.
        unsafe {
            if ffi::b2World_IsValid(self.id) {
                ffi::b2DestroyWorld(self.id);
            }
        }
    }
}

enum Raw {
    Polygon(ffi::b2Polygon),
    Circle(ffi::b2Circle),
    Capsule(ffi::b2Capsule),
}

fn positive_or(v: f64, default: f64) -> f64 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        default
    }
}

/// A density, friction or restitution for Box2D: finite, not negative, at most
/// [`MAX_MATERIAL`].
fn material(v: f64, default: f64) -> f32 {
    positive_or(v, default).min(MAX_MATERIAL) as f32
}

fn gravity_scale(v: f64) -> f32 {
    if v.is_finite() {
        v.clamp(-1.0e4, 1.0e4) as f32
    } else {
        0.0
    }
}

fn null_shape() -> ffi::b2ShapeId {
    ffi::b2ShapeId {
        index1: 0,
        world0: 0,
        generation: 0,
    }
}

/// The elements of a Box2D event array.
///
/// # Safety
/// `ptr` must point to `count` initialized elements that stay valid while the slice is
/// used (or `count` must be 0).
unsafe fn raw_slice<'a, T>(ptr: *const T, count: c_int) -> &'a [T] {
    if ptr.is_null() || count <= 0 {
        &[]
    } else {
        // SAFETY: guaranteed by the caller.
        unsafe { std::slice::from_raw_parts(ptr, count as usize) }
    }
}

/// The user keys of the bodies of two shapes.
///
/// # Safety
/// Only calls Box2D validity checks and getters on the ids.
unsafe fn shape_pair(a: ffi::b2ShapeId, b: ffi::b2ShapeId) -> Option<ContactPair> {
    // SAFETY: ids are checked before they are used.
    unsafe {
        if !ffi::b2Shape_IsValid(a) || !ffi::b2Shape_IsValid(b) {
            return None;
        }
        let ua = user_of(ffi::b2Body_GetUserData(ffi::b2Shape_GetBody(a)));
        let ub = user_of(ffi::b2Body_GetUserData(ffi::b2Shape_GetBody(b)));
        Some(ContactPair { a: ua, b: ub })
    }
}

/// A shape in world coordinates as a cast proxy.
///
/// # Safety
/// `shape` must be a valid shape id.
unsafe fn world_proxy(shape: ffi::b2ShapeId, xf: ffi::b2Transform) -> Option<ffi::b2ShapeProxy> {
    let point = |p: ffi::b2Vec2| ffi::b2Vec2 {
        x: xf.q.c * p.x - xf.q.s * p.y + xf.p.x,
        y: xf.q.s * p.x + xf.q.c * p.y + xf.p.y,
    };
    // SAFETY: the shape id is valid (caller); the getters return plain structs.
    unsafe {
        match ffi::b2Shape_GetType(shape) {
            ffi::b2_polygonShape => {
                let p = ffi::b2Shape_GetPolygon(shape);
                let count = p.count.clamp(0, 8) as usize;
                let points: Vec<ffi::b2Vec2> =
                    p.vertices[..count].iter().map(|&v| point(v)).collect();
                Some(ffi::b2MakeProxy(points.as_ptr(), count as c_int, p.radius))
            }
            ffi::b2_circleShape => {
                let c = ffi::b2Shape_GetCircle(shape);
                let center = [point(c.center)];
                Some(ffi::b2MakeProxy(center.as_ptr(), 1, c.radius))
            }
            ffi::b2_capsuleShape => {
                let c = ffi::b2Shape_GetCapsule(shape);
                let centers = [point(c.center1), point(c.center2)];
                Some(ffi::b2MakeProxy(centers.as_ptr(), 2, c.radius))
            }
            _ => None,
        }
    }
}

/// A shape's geometry in its body's frame.
#[derive(Clone, Copy)]
enum LocalGeometry {
    Polygon(ffi::b2Polygon),
    Circle(ffi::b2Circle),
    Capsule(ffi::b2Capsule),
}

/// # Safety
/// `shape` must be a valid shape id.
unsafe fn local_geometry(shape: ffi::b2ShapeId) -> Option<LocalGeometry> {
    // SAFETY: the shape id is valid (caller); the getters return plain structs.
    unsafe {
        match ffi::b2Shape_GetType(shape) {
            ffi::b2_polygonShape => Some(LocalGeometry::Polygon(ffi::b2Shape_GetPolygon(shape))),
            ffi::b2_circleShape => Some(LocalGeometry::Circle(ffi::b2Shape_GetCircle(shape))),
            ffi::b2_capsuleShape => Some(LocalGeometry::Capsule(ffi::b2Shape_GetCapsule(shape))),
            _ => None,
        }
    }
}

/// Box2D's contact manifold of shape `a` (at `xa`) and shape `b` (at `xb`): the unit normal
/// from `a` toward `b` in world space and the smallest separation of its points (meters,
/// negative = overlap). `None`: the shapes are apart.
fn manifold(
    a: LocalGeometry,
    xa: ffi::b2Transform,
    b: LocalGeometry,
    xb: ffi::b2Transform,
) -> Option<(ffi::b2Vec2, f32)> {
    use LocalGeometry::{Capsule, Circle, Polygon};
    // `b` in `a`'s frame (Box2D's b2InvMulTransforms).
    let relative = |xa: ffi::b2Transform, xb: ffi::b2Transform| {
        let (qa, qb) = (xa.q, xb.q);
        let d = ffi::b2Vec2 {
            x: xb.p.x - xa.p.x,
            y: xb.p.y - xa.p.y,
        };
        ffi::b2Transform {
            p: ffi::b2Vec2 {
                x: qa.c * d.x + qa.s * d.y,
                y: -qa.s * d.x + qa.c * d.y,
            },
            q: ffi::b2Rot {
                c: qa.c * qb.c + qa.s * qb.s,
                s: qa.c * qb.s - qa.s * qb.c,
            },
        }
    };
    let xf = relative(xa, xb);
    // SAFETY: pure geometry functions on valid shapes (read from Box2D shapes).
    let (local, flipped) = unsafe {
        match (&a, &b) {
            (Circle(ca), Circle(cb)) => (ffi::b2CollideCircles(ca, cb, xf), false),
            (Capsule(ca), Circle(cb)) => (ffi::b2CollideCapsuleAndCircle(ca, cb, xf), false),
            (Polygon(pa), Circle(cb)) => (ffi::b2CollidePolygonAndCircle(pa, cb, xf), false),
            (Capsule(ca), Capsule(cb)) => (ffi::b2CollideCapsules(ca, cb, xf), false),
            (Polygon(pa), Capsule(cb)) => (ffi::b2CollidePolygonAndCapsule(pa, cb, xf), false),
            (Polygon(pa), Polygon(pb)) => (ffi::b2CollidePolygons(pa, pb, xf), false),
            // The other orders: collide `b` with `a` and turn the normal around.
            (Circle(ca), Capsule(cb)) => (
                ffi::b2CollideCapsuleAndCircle(cb, ca, relative(xb, xa)),
                true,
            ),
            (Circle(ca), Polygon(pb)) => (
                ffi::b2CollidePolygonAndCircle(pb, ca, relative(xb, xa)),
                true,
            ),
            (Capsule(ca), Polygon(pb)) => (
                ffi::b2CollidePolygonAndCapsule(pb, ca, relative(xb, xa)),
                true,
            ),
        }
    };
    let count = local.pointCount.clamp(0, 2) as usize;
    let separation = local.points[..count]
        .iter()
        .map(|p| p.separation)
        .reduce(f32::min)?;
    // The normal is in the frame of the first shape collided.
    let q = if flipped { xb.q } else { xa.q };
    let n = local.normal;
    let sign = if flipped { -1.0 } else { 1.0 };
    let normal = ffi::b2Vec2 {
        x: sign * (q.c * n.x - q.s * n.y),
        y: sign * (q.s * n.x + q.c * n.y),
    };
    Some((normal, separation))
}

struct OverlapContext {
    body: ffi::b2BodyId,
    shapes: Vec<ffi::b2ShapeId>,
}

/// Collects the non-sensor shapes of other static and kinematic bodies; returning `true`
/// keeps the query going.
unsafe extern "C" fn overlap_callback(shape: ffi::b2ShapeId, context: *mut c_void) -> bool {
    // SAFETY: `context` is the `OverlapContext` passed by `deepest_overlap`, alive for the
    // call; `shape` is a valid shape id given by Box2D during the query.
    unsafe {
        let ctx = &mut *context.cast::<OverlapContext>();
        let body = ffi::b2Shape_GetBody(shape);
        if Body(body) != Body(ctx.body)
            && !ffi::b2Shape_IsSensor(shape)
            && ffi::b2Body_GetType(body) != ffi::b2_dynamicBody
        {
            ctx.shapes.push(shape);
        }
    }
    true
}

struct CastContext {
    body: ffi::b2BodyId,
    hits: Vec<(ffi::b2ShapeId, u32, f32, ffi::b2Vec2)>,
}

/// Collects every hit on another body's non-sensor shape; returning 1 keeps the cast going
/// without clipping it.
unsafe extern "C" fn cast_callback(
    shape: ffi::b2ShapeId,
    _point: ffi::b2Vec2,
    normal: ffi::b2Vec2,
    fraction: f32,
    context: *mut c_void,
) -> f32 {
    // SAFETY: `context` is the `CastContext` passed by `cast_body`, alive for the call;
    // `shape` is a valid shape id given by Box2D during the query.
    unsafe {
        let ctx = &mut *context.cast::<CastContext>();
        let body = ffi::b2Shape_GetBody(shape);
        if Body(body) == Body(ctx.body) || ffi::b2Shape_IsSensor(shape) {
            return -1.0;
        }
        ctx.hits.push((
            shape,
            user_of(ffi::b2Body_GetUserData(body)),
            fraction,
            normal,
        ));
    }
    1.0
}

struct DebugSink {
    ppm: f64,
    lines: Vec<DebugLine>,
}

impl DebugSink {
    fn px(&self, v: ffi::b2Vec2) -> [f64; 2] {
        [f64::from(v.x) * self.ppm, f64::from(v.y) * self.ppm]
    }

    fn line(&mut self, a: [f64; 2], b: [f64; 2], color: u32) {
        self.lines.push(DebugLine {
            from: a,
            to: b,
            color: color & 0x00ff_ffff,
        });
    }

    /// A closed outline through `points` (pixels).
    fn loop_(&mut self, points: &[[f64; 2]], color: u32) {
        for i in 0..points.len() {
            let j = (i + 1) % points.len();
            self.line(points[i], points[j], color);
        }
    }

    fn arc(&mut self, center: [f64; 2], radius: f64, from: f64, to: f64, color: u32) {
        let segments = 12;
        let mut prev = [
            center[0] + radius * from.cos(),
            center[1] + radius * from.sin(),
        ];
        for i in 1..=segments {
            let a = from + (to - from) * f64::from(i) / f64::from(segments);
            let next = [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
            self.line(prev, next, color);
            prev = next;
        }
    }

    /// A polygon (body frame `xf`) whose outline is pushed out by `radius` (meters).
    fn polygon(&mut self, xf: ffi::b2Transform, vertices: &[ffi::b2Vec2], radius: f32, color: u32) {
        let world = |v: ffi::b2Vec2| ffi::b2Vec2 {
            x: xf.q.c * v.x - xf.q.s * v.y + xf.p.x,
            y: xf.q.s * v.x + xf.q.c * v.y + xf.p.y,
        };
        let points: Vec<[f64; 2]> = vertices.iter().map(|&v| self.px(world(v))).collect();
        if radius <= 0.0 || points.len() < 2 {
            self.loop_(&points, color);
            return;
        }
        // Rounded polygon: every edge moved out along its normal, joined by arcs. Box2D's
        // polygons are counter-clockwise, so the outward normal is the edge turned right.
        let r = f64::from(radius) * self.ppm;
        let n = points.len();
        let normal = |a: [f64; 2], b: [f64; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1e-9);
            [dy / len, -dx / len]
        };
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let nm = normal(a, b);
            self.line(
                [a[0] + nm[0] * r, a[1] + nm[1] * r],
                [b[0] + nm[0] * r, b[1] + nm[1] * r],
                color,
            );
            let next = normal(b, points[(i + 2) % n]);
            let from = nm[1].atan2(nm[0]);
            let mut to = next[1].atan2(next[0]);
            if to < from {
                to += 2.0 * PI;
            }
            self.arc(b, r, from, to, color);
        }
    }

    fn circle(&mut self, center: [f64; 2], radius: f64, color: u32) {
        self.arc(center, radius, 0.0, PI, color);
        self.arc(center, radius, PI, 2.0 * PI, color);
    }
}

/// # Safety
/// `context` must be the `DebugSink` given to `b2World_Draw`.
unsafe fn sink<'a>(context: *mut c_void) -> &'a mut DebugSink {
    // SAFETY: guaranteed by the caller.
    unsafe { &mut *context.cast::<DebugSink>() }
}

unsafe extern "C" fn draw_polygon(
    xf: ffi::b2Transform,
    vertices: *const ffi::b2Vec2,
    count: c_int,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: Box2D passes `count` vertices and our context during b2World_Draw.
    unsafe {
        let v = raw_slice(vertices, count);
        sink(context).polygon(xf, v, 0.0, color);
    }
}

unsafe extern "C" fn draw_solid_polygon(
    xf: ffi::b2Transform,
    vertices: *const ffi::b2Vec2,
    count: c_int,
    radius: f32,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: as in `draw_polygon`.
    unsafe {
        let v = raw_slice(vertices, count);
        sink(context).polygon(xf, v, radius, color);
    }
}

unsafe extern "C" fn draw_circle(
    center: ffi::b2Vec2,
    radius: f32,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: our context during b2World_Draw.
    let s = unsafe { sink(context) };
    let c = s.px(center);
    let r = f64::from(radius) * s.ppm;
    s.circle(c, r, color);
}

unsafe extern "C" fn draw_solid_circle(
    xf: ffi::b2Transform,
    center: ffi::b2Vec2,
    radius: f32,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: our context during b2World_Draw.
    let s = unsafe { sink(context) };
    let world = ffi::b2Vec2 {
        x: xf.q.c * center.x - xf.q.s * center.y + xf.p.x,
        y: xf.q.s * center.x + xf.q.c * center.y + xf.p.y,
    };
    let c = s.px(world);
    let r = f64::from(radius) * s.ppm;
    s.circle(c, r, color);
    // A spoke shows how the circle is turned.
    let spoke = [c[0] + f64::from(xf.q.c) * r, c[1] + f64::from(xf.q.s) * r];
    s.line(c, spoke, color);
}

unsafe extern "C" fn draw_solid_capsule(
    p1: ffi::b2Vec2,
    p2: ffi::b2Vec2,
    radius: f32,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: our context during b2World_Draw.
    let s = unsafe { sink(context) };
    let (a, b) = (s.px(p1), s.px(p2));
    let r = f64::from(radius) * s.ppm;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    let n = [dy / len, -dx / len];
    s.line(
        [a[0] + n[0] * r, a[1] + n[1] * r],
        [b[0] + n[0] * r, b[1] + n[1] * r],
        color,
    );
    s.line(
        [a[0] - n[0] * r, a[1] - n[1] * r],
        [b[0] - n[0] * r, b[1] - n[1] * r],
        color,
    );
    // The caps bulge away from the other center: at `b` the half turn from +n through the
    // direction a→b (n turned left) to −n, at `a` the other half.
    let angle = n[1].atan2(n[0]);
    s.arc(b, r, angle, angle + PI, color);
    s.arc(a, r, angle + PI, angle + 2.0 * PI, color);
}

unsafe extern "C" fn draw_line(
    p1: ffi::b2Vec2,
    p2: ffi::b2Vec2,
    color: ffi::b2HexColor,
    context: *mut c_void,
) {
    // SAFETY: our context during b2World_Draw.
    let s = unsafe { sink(context) };
    let (a, b) = (s.px(p1), s.px(p2));
    s.line(a, b, color);
}

#[cfg(test)]
mod tests;
