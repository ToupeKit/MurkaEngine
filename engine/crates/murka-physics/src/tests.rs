//! Wrapper behavior (`docs/ARCHITECTURE.md` §16): units, falling and resting, events,
//! contacts, casts, debug lines, stale handles and determinism.

use super::*;

const DT: f64 = 1.0 / 60.0;

fn world() -> PhysicsWorld {
    PhysicsWorld::new(WorldSettings::default()).unwrap()
}

fn body(w: &mut PhysicsWorld, kind: BodyKind, pos: [f64; 2], user: u32) -> Body {
    w.create_body(&BodySettings {
        kind,
        position: pos,
        rotation: 0.0,
        gravity_scale: 1.0,
        fixed_rotation: false,
        user,
    })
}

fn boxed(half: [f64; 2]) -> ShapeSettings {
    ShapeSettings::new(Geometry::Box { half, radius: 0.0 })
}

/// A 1000×40 px floor at y = 0 (user 1) and a 50×50 px box above it (user 2).
fn floor_and_box(w: &mut PhysicsWorld, box_y: f64) -> (Body, Body) {
    let floor = body(w, BodyKind::Static, [0.0, 0.0], 1);
    w.add_shape(floor, &boxed([500.0, 20.0]));
    let b = body(w, BodyKind::Dynamic, [0.0, box_y], 2);
    w.add_shape(b, &boxed([25.0, 25.0]));
    (floor, b)
}

#[test]
fn version_matches_box2d_sys() {
    assert_eq!(murka_box2d_sys::VERSION, VERSION);
}

#[test]
fn free_fall_uses_pixels_per_second_squared() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 0.0], 7);
    w.add_shape(b, &boxed([10.0, 10.0]));
    for _ in 0..60 {
        w.step(DT);
    }
    let v = w.velocity(b).unwrap();
    assert!((v[1] + 980.0).abs() < 1.0, "{v:?}");
    let (p, _) = w.transform(b).unwrap();
    // y = -g t² / 2 = -490 px (semi-implicit Euler falls a little further).
    assert!((p[1] + 490.0).abs() < 15.0, "{p:?}");
    assert_eq!(p[0], 0.0);
}

#[test]
fn a_falling_box_comes_to_rest_on_the_floor() {
    let mut w = world();
    let (_, b) = floor_and_box(&mut w, 300.0);
    let mut began = Vec::new();
    for _ in 0..180 {
        w.step(DT);
        began.extend_from_slice(w.contact_begins());
    }
    let (p, rot) = w.transform(b).unwrap();
    // Floor top at 20, half the box 25: the center rests at 45 (within Box2D's slop).
    assert!((p[1] - 45.0).abs() < 1.0, "{p:?}");
    assert!(rot.abs() < 0.01);
    assert_eq!(began.len(), 1, "{began:?}");
    let pair = began[0];
    assert!(
        (pair.a, pair.b) == (1, 2) || (pair.a, pair.b) == (2, 1),
        "{pair:?}"
    );
    // At rest it touches the floor, and the normal points up (from the floor to the box).
    let contacts = w.contacts(b);
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].other, 1);
    assert!(contacts[0].touching);
    assert!(contacts[0].normal[1] > 0.99, "{contacts:?}");
}

#[test]
fn move_events_report_moved_bodies_only() {
    let mut w = world();
    let (_, b) = floor_and_box(&mut w, 100.0);
    w.step(DT);
    let moves = w.moves().to_vec();
    assert_eq!(moves.len(), 1, "the static floor does not move: {moves:?}");
    assert_eq!(moves[0].user, 2);
    let (p, _) = w.transform(b).unwrap();
    assert!((moves[0].position[1] - p[1]).abs() < 1e-3);
}

#[test]
fn a_dynamic_body_without_shapes_still_falls() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 0.0], 1);
    w.add_shape(b, &boxed([5.0, 5.0]));
    w.clear_shapes(b);
    for _ in 0..30 {
        w.step(DT);
    }
    assert!(w.transform(b).unwrap().0[1] < -100.0);
}

#[test]
fn rotation_is_clockwise_degrees() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Kinematic, [10.0, 20.0], 3);
    w.set_transform(b, [30.0, 40.0], 90.0);
    let (p, rot) = w.transform(b).unwrap();
    assert!((p[0] - 30.0).abs() < 1e-3 && (p[1] - 40.0).abs() < 1e-3);
    assert!((rot - 90.0).abs() < 1e-3, "{rot}");
    w.set_transform(b, [0.0, 0.0], -45.0);
    assert!((w.transform(b).unwrap().1 + 45.0).abs() < 1e-3);
    w.set_transform(b, [0.0, 0.0], 270.0);
    assert!((w.transform(b).unwrap().1 + 90.0).abs() < 1e-3);
}

#[test]
fn kinematic_bodies_move_by_velocity_only() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Kinematic, [0.0, 0.0], 4);
    w.add_shape(b, &boxed([10.0, 10.0]));
    w.set_velocity(b, [60.0, 0.0]);
    for _ in 0..60 {
        w.step(DT);
    }
    let (p, _) = w.transform(b).unwrap();
    assert!((p[0] - 60.0).abs() < 0.01 && p[1].abs() < 1e-6, "{p:?}");
}

#[test]
fn a_downward_cast_finds_the_floor() {
    let mut w = world();
    let (_, b) = floor_and_box(&mut w, 50.0);
    // Bottom of the box at 25, floor top at 20: 5 px gap.
    let hits = w.cast_body(b, [0.0, -10.0]);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].other, 1);
    assert!(hits[0].fraction > 0.3 && hits[0].fraction < 0.6, "{hits:?}");
    assert!(hits[0].normal[1] > 0.99);
    assert!(w.cast_body(b, [0.0, -2.0]).is_empty());
    assert!(w.cast_body(b, [0.0, 10.0]).is_empty());
}

// Shapes that already touch (as after a cast stopped at the floor) still give a normal.
#[test]
fn a_cast_from_touching_gives_the_side_of_the_obstacle() {
    let mut w = world();
    let (_, b) = floor_and_box(&mut w, 45.2);
    let hits = w.cast_body(b, [0.0, -5.0]);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].fraction, 0.0);
    assert!(hits[0].normal[1] > 0.99, "{hits:?}");
    // Sideways along the floor it touches the floor too, with the same normal.
    let side = w.cast_body(b, [10.0, 0.0]);
    assert!(side.iter().all(|h| h.normal[1] > 0.99), "{side:?}");
}

#[test]
fn rounded_boxes_capsules_and_circles() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Static, [0.0, 0.0], 5);
    w.add_shape(
        b,
        &ShapeSettings::new(Geometry::Box {
            half: [50.0, 20.0],
            radius: 5.0,
        }),
    );
    // Rounding of the smaller half or more: a capsule.
    w.add_shape(
        b,
        &ShapeSettings::new(Geometry::Box {
            half: [50.0, 20.0],
            radius: 100.0,
        }),
    );
    // A square rounded fully: a circle.
    w.add_shape(
        b,
        &ShapeSettings::new(Geometry::Box {
            half: [20.0, 20.0],
            radius: 20.0,
        }),
    );
    w.add_shape(
        b,
        &ShapeSettings::new(Geometry::Circle {
            center: [0.0, 0.0],
            radius: 0.0,
        }),
    );
    assert_eq!(w.shape_count(b), 4);
    w.clear_shapes(b);
    assert_eq!(w.shape_count(b), 0);
}

fn polygon(corners: &[[f64; 2]]) -> Geometry {
    let mut points = [[0.0; 2]; 8];
    points[..corners.len()].copy_from_slice(corners);
    Geometry::Polygon {
        points,
        count: corners.len() as u8,
    }
}

#[test]
fn polygons_capsules_and_offset_circles() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Static, [0.0, 0.0], 5);
    // Any order of the corners (a mirrored piece is clockwise).
    let tri = polygon(&[[0.0, 0.0], [0.0, 30.0], [40.0, 0.0]]);
    assert!(w.add_shape(b, &ShapeSettings::new(tri)));
    // Degenerate: all corners within Box2D's slop, or on one line.
    let tiny = polygon(&[[0.0, 0.0], [0.1, 0.0], [0.0, 0.1]]);
    assert!(!w.add_shape(b, &ShapeSettings::new(tiny)));
    let line = polygon(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]]);
    assert!(!w.add_shape(b, &ShapeSettings::new(line)));
    assert!(!w.add_shape(b, &ShapeSettings::new(polygon(&[[0.0, 0.0], [5.0, 5.0]]))));
    let pill = Geometry::Capsule {
        a: [-20.0, 0.0],
        b: [20.0, 0.0],
        radius: 5.0,
    };
    assert!(w.add_shape(b, &ShapeSettings::new(pill)));
    // A capsule without length is a circle.
    let dot = Geometry::Capsule {
        a: [3.0, 3.0],
        b: [3.0, 3.0],
        radius: 5.0,
    };
    assert!(w.add_shape(b, &ShapeSettings::new(dot)));
    let offset = Geometry::Circle {
        center: [100.0, 0.0],
        radius: 10.0,
    };
    assert!(w.add_shape(b, &ShapeSettings::new(offset)));
    assert_eq!(w.shape_count(b), 4);
    // The offset circle is where it was put: a ball dropped above it lands on it.
    let ball = body(&mut w, BodyKind::Dynamic, [100.0, 60.0], 6);
    assert!(w.add_shape(
        ball,
        &ShapeSettings::new(Geometry::Circle {
            center: [0.0, 0.0],
            radius: 5.0
        })
    ));
    for _ in 0..120 {
        w.step(1.0 / 60.0);
    }
    let (p, _) = w.transform(ball).unwrap();
    assert!(p[1] > 10.0 && p[1] < 20.0, "{p:?}");
}

#[test]
fn debug_lines_outline_the_shapes() {
    let mut w = world();
    let floor = body(&mut w, BodyKind::Static, [0.0, 0.0], 1);
    w.add_shape(floor, &boxed([100.0, 10.0]));
    let lines = w.debug_lines();
    assert_eq!(lines.len(), 4, "{lines:?}");
    let xs: Vec<f64> = lines.iter().flat_map(|l| [l.from[0], l.to[0]]).collect();
    let max = xs.iter().cloned().fold(f64::MIN, f64::max);
    assert!((max - 100.0).abs() < 1e-3, "{max}");
    let ball = body(&mut w, BodyKind::Dynamic, [0.0, 100.0], 2);
    w.add_shape(
        ball,
        &ShapeSettings::new(Geometry::Circle {
            center: [0.0, 0.0],
            radius: 20.0,
        }),
    );
    assert!(w.debug_lines().len() > 20);
}

#[test]
fn stale_handles_are_ignored() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 0.0], 1);
    w.destroy_body(b);
    assert!(!w.is_valid(b));
    assert_eq!(w.transform(b), None);
    assert_eq!(w.velocity(b), None);
    w.set_velocity(b, [1.0, 1.0]);
    w.set_transform(b, [1.0, 1.0], 1.0);
    w.add_shape(b, &boxed([1.0, 1.0]));
    w.destroy_body(b);
    assert!(w.contacts(b).is_empty());
    assert!(w.cast_body(b, [0.0, -1.0]).is_empty());
}

#[test]
fn non_finite_values_do_not_reach_box2d() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Dynamic, [f64::NAN, f64::INFINITY], 1);
    w.add_shape(
        b,
        &ShapeSettings::new(Geometry::Box {
            half: [f64::NAN, -5.0],
            radius: f64::INFINITY,
        }),
    );
    w.set_velocity(b, [f64::NAN, 1.0e30]);
    w.set_gravity_scale(b, f64::NAN);
    w.set_gravity([f64::NAN, -980.0]);
    w.step(f64::NAN);
    w.step(DT);
    let (p, _) = w.transform(b).unwrap();
    assert!(p[0].is_finite() && p[1].is_finite());
}

#[test]
fn the_same_input_gives_the_same_positions() {
    let run = || {
        let mut w = world();
        let floor = body(&mut w, BodyKind::Static, [0.0, -200.0], 0);
        w.add_shape(floor, &boxed([600.0, 20.0]));
        let mut boxes = Vec::new();
        for i in 0..20u32 {
            let x = f64::from(i % 5) * 37.0 - 80.0;
            let y = f64::from(i / 5) * 60.0;
            let b = body(&mut w, BodyKind::Dynamic, [x, y], i + 1);
            w.add_shape(b, &boxed([15.0, 15.0]));
            boxes.push(b);
        }
        for _ in 0..240 {
            w.step(DT);
        }
        boxes
            .iter()
            .map(|&b| w.transform(b).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn worlds_are_independent_and_dropped() {
    let mut a = world();
    let b = world();
    let x = body(&mut a, BodyKind::Dynamic, [0.0, 0.0], 1);
    assert!(a.is_valid(x));
    drop(b);
    a.step(DT);
    assert!(a.is_valid(x));
    // Many worlds one after the other: Box2D reuses the slots.
    for _ in 0..300 {
        let w = world();
        drop(w);
    }
}

/// Deepest the circle's bottom sank below the floor's top (y = 0) while it jumped at `speed`
/// px/s and landed again, in px. Landing from a high jump must not sink in: contacts start
/// within the speculative distance only, so the body's `safetyFactor` decides how soon
/// continuous collision stops it (`docs/m15.1.md` §15, 97a).
fn deepest_landing(speed: f64) -> f64 {
    let mut w = world();
    let floor = body(&mut w, BodyKind::Static, [0.0, -20.0], 1);
    w.add_shape(floor, &boxed([500.0, 20.0]));
    let radius = 40.0;
    let ball = body(&mut w, BodyKind::Dynamic, [0.0, radius], 2);
    w.add_shape(
        ball,
        &ShapeSettings::new(Geometry::Circle {
            center: [0.0, 0.0],
            radius,
        }),
    );
    for _ in 0..30 {
        w.step(DT);
    }
    w.set_velocity(ball, [0.0, speed]);
    let mut deepest = 0.0f64;
    for _ in 0..360 {
        w.step(DT);
        let (p, _) = w.transform(ball).unwrap();
        deepest = deepest.max(radius - p[1]);
    }
    deepest
}

#[test]
fn a_landing_circle_does_not_sink_into_the_floor() {
    for speed in [300.0, 600.0, 800.0, 1000.0, 1200.0] {
        let deepest = deepest_landing(speed);
        assert!(
            deepest <= 1.0,
            "jump {speed}: sank {deepest:.2} px into the floor"
        );
    }
}

#[test]
fn dynamic_bodies_get_a_small_safety_factor_also_after_a_kind_change() {
    let mut w = world();
    let b = body(&mut w, BodyKind::Static, [0.0, 0.0], 1);
    w.set_kind(b, BodyKind::Dynamic);
    // SAFETY: the body id is valid.
    let factor = unsafe { ffi::b2Body_GetSafetyFactor(b.0) };
    assert_eq!(factor, DYNAMIC_SAFETY_FACTOR);
    let d = body(&mut w, BodyKind::Dynamic, [0.0, 0.0], 2);
    // SAFETY: the body id is valid.
    let factor = unsafe { ffi::b2Body_GetSafetyFactor(d.0) };
    assert_eq!(factor, DYNAMIC_SAFETY_FACTOR);
}

/// Deepest a 100×100 px box sank below its resting height after jumping at `speed` px/s from
/// a floor, in px.
fn deepest_box_landing(speed: f64) -> f64 {
    let mut w = world();
    let floor = body(&mut w, BodyKind::Static, [0.0, -160.0], 1);
    w.add_shape(floor, &boxed([800.0, 64.0]));
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 192.0], 2);
    w.add_shape(b, &boxed([50.0, 50.0]));
    for _ in 0..119 {
        w.step(DT);
    }
    let rest = w.transform(b).unwrap().0[1];
    w.set_velocity(b, [0.0, speed]);
    let mut deepest = 0.0f64;
    for _ in 0..300 {
        w.step(DT);
        deepest = deepest.max(rest - w.transform(b).unwrap().0[1]);
    }
    deepest
}

#[test]
fn a_landing_box_does_not_pass_into_the_floor_after_a_time_of_impact() {
    // Jump 600 lands so that continuous collision stops the box 0.5 px above the floor with
    // its full speed. Box2D v3.2.0 then recycled the empty manifold of the not yet touching
    // contact, so the next step had no contact and the box went ~10 px into the floor
    // (vendored patch in physics_world.c, backport of upstream #1129). Recycling itself
    // stays on.
    let w = world();
    // SAFETY: the world is valid.
    assert!(unsafe { ffi::b2World_GetContactRecycleDistance(w.id) } > 0.0);
    for speed in [300.0, 600.0, 650.0, 900.0, 1200.0] {
        let deepest = deepest_box_landing(speed);
        assert!(
            deepest <= 1.0,
            "jump {speed}: sank {deepest:.2} px into the floor"
        );
    }
}

/// A 100×100 px box resting on a floor whose top is at y = 0, given a taller box that starts
/// `overlap` px inside the floor: returns the world and the body.
fn box_rebuilt_inside_the_floor(overlap: f64) -> (PhysicsWorld, Body) {
    let mut w = world();
    let floor = body(&mut w, BodyKind::Static, [0.0, -20.0], 1);
    w.add_shape(floor, &boxed([500.0, 20.0]));
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 50.0], 2);
    w.add_shape(b, &boxed([50.0, 50.0]));
    for _ in 0..60 {
        w.step(DT);
    }
    w.clear_shapes(b);
    // The same box, `overlap` px longer at the bottom.
    let mut s = ShapeSettings::new(Geometry::Polygon {
        points: [[0.0, 0.0]; 8],
        count: 4,
    });
    let bottom = -50.0 - overlap;
    if let Geometry::Polygon { points, .. } = &mut s.geometry {
        points[..4].copy_from_slice(&[
            [-50.0, bottom],
            [50.0, bottom],
            [50.0, 50.0],
            [-50.0, 50.0],
        ]);
    }
    w.add_shape(b, &s);
    (w, b)
}

#[test]
fn push_out_moves_a_rebuilt_body_out_of_the_floor_at_once() {
    let (mut w, b) = box_rebuilt_inside_the_floor(6.0);
    let y0 = w.transform(b).unwrap().0[1];
    assert!(w.push_out(b));
    let y1 = w.transform(b).unwrap().0[1];
    assert!((y1 - y0 - 6.0).abs() < 0.1, "{y0} → {y1}");
    // No further dip: it rests there from the first step on.
    for _ in 0..30 {
        w.step(DT);
        let y = w.transform(b).unwrap().0[1];
        assert!((y - y1).abs() < 0.5, "{y1} → {y}");
    }
}

#[test]
fn push_out_leaves_small_overlaps_dynamic_bodies_and_sensors_alone() {
    // Within Box2D's slop: nothing to do.
    let (mut w, b) = box_rebuilt_inside_the_floor(0.3);
    assert!(!w.push_out(b));
    // A dynamic body is not ground to push out of.
    let mut w = world();
    let under = body(&mut w, BodyKind::Dynamic, [0.0, 0.0], 1);
    w.add_shape(under, &boxed([50.0, 50.0]));
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 90.0], 2);
    w.add_shape(b, &boxed([50.0, 50.0]));
    assert!(!w.push_out(b));
    // Nor is a static sensor.
    let mut w = world();
    let zone = body(&mut w, BodyKind::Static, [0.0, 0.0], 1);
    let mut s = boxed([50.0, 50.0]);
    s.sensor = true;
    w.add_shape(zone, &s);
    let b = body(&mut w, BodyKind::Dynamic, [0.0, 90.0], 2);
    w.add_shape(b, &boxed([50.0, 50.0]));
    assert!(!w.push_out(b));
}

#[test]
fn push_out_works_for_circles_and_capsules_both_ways() {
    // A circle inside a static box, and a box inside a static circle and capsule: every
    // order of the manifold functions takes the body out the right way.
    let cases: [(Geometry, Geometry); 3] = [
        (
            Geometry::Box {
                half: [100.0, 20.0],
                radius: 0.0,
            },
            Geometry::Circle {
                center: [0.0, 0.0],
                radius: 30.0,
            },
        ),
        (
            Geometry::Circle {
                center: [0.0, 0.0],
                radius: 40.0,
            },
            Geometry::Box {
                half: [20.0, 20.0],
                radius: 0.0,
            },
        ),
        (
            Geometry::Capsule {
                a: [-60.0, 0.0],
                b: [60.0, 0.0],
                radius: 20.0,
            },
            Geometry::Circle {
                center: [0.0, 0.0],
                radius: 20.0,
            },
        ),
    ];
    for (ground, shape) in cases {
        let mut w = world();
        let g = body(&mut w, BodyKind::Static, [0.0, 0.0], 1);
        w.add_shape(g, &ShapeSettings::new(ground));
        let top = match ground {
            Geometry::Box { half, .. } => half[1],
            Geometry::Circle { radius, .. } | Geometry::Capsule { radius, .. } => radius,
            Geometry::Polygon { .. } => unreachable!(),
        };
        let half = match shape {
            Geometry::Box { half, .. } => half[1],
            Geometry::Circle { radius, .. } => radius,
            _ => unreachable!(),
        };
        // 8 px lower than resting on top of the ground.
        let b = body(&mut w, BodyKind::Dynamic, [0.0, top + half - 8.0], 2);
        w.add_shape(b, &ShapeSettings::new(shape));
        assert!(w.push_out(b), "{ground:?} / {shape:?}");
        let (p, _) = w.transform(b).unwrap();
        assert!(
            (p[1] - (top + half)).abs() < 0.1 && p[0].abs() < 0.1,
            "{ground:?} / {shape:?}: {p:?}"
        );
    }
}

// Audit A4: a body handle of another world is not valid in this one (Box2D's body ids name
// only the world's slot, so they must not reach another world's bodies).
#[test]
fn a_handle_of_another_world_is_not_valid() {
    let mut a = world();
    let mut b = world();
    let in_a = body(&mut a, BodyKind::Dynamic, [0.0, 0.0], 1);
    let in_b = body(&mut b, BodyKind::Dynamic, [0.0, 0.0], 2);
    assert!(a.is_valid(in_a) && b.is_valid(in_b));
    assert!(!b.is_valid(in_a));
    assert!(!a.is_valid(in_b));
    assert_eq!(b.transform(in_a), None);
    b.set_velocity(in_a, [100.0, 0.0]);
    b.destroy_body(in_a);
    assert!(a.is_valid(in_a));
    assert_eq!(a.velocity(in_a), Some([0.0, 0.0]));
    // A dropped world's slot is reused by the next one: its old handles stay invalid.
    drop(a);
    let mut c = world();
    let in_c = body(&mut c, BodyKind::Dynamic, [0.0, 0.0], 3);
    if in_c.0.world0 == in_a.0.world0 {
        // Same slot and the same body index and generation: only the world check differs.
        assert!(c.is_valid(in_c));
    }
    assert!(!b.is_valid(in_c));
}

// Audit A4: extreme `pixelsPerMeter` and materials stay finite inside Box2D (release builds
// have no Box2D asserts to stop NaN or infinity).
#[test]
fn extreme_scales_and_materials_stay_finite() {
    for ppm in [f64::MIN_POSITIVE, 1.0e-300, 1.0e300, f64::MAX] {
        let mut w = PhysicsWorld::new(WorldSettings {
            pixels_per_meter: ppm,
            gravity: [0.0, -1.0e7],
        })
        .unwrap();
        let floor = body(&mut w, BodyKind::Static, [0.0, -1.0e7], 1);
        w.add_shape(floor, &boxed([1.0e7, 1.0e7]));
        let b = body(&mut w, BodyKind::Dynamic, [1.0e7, 1.0e7], 2);
        let mut s = boxed([1.0e7, 1.0]);
        s.density = 1.0e300;
        s.friction = 1.0e300;
        s.restitution = f64::MAX;
        assert!(w.add_shape(b, &s));
        w.set_material(b, 1.0e300, 1.0e300);
        w.set_velocity(b, [1.0e300, -1.0e300]);
        for _ in 0..30 {
            w.step(DT);
        }
        let (p, r) = w.transform(b).unwrap();
        let v = w.velocity(b).unwrap();
        assert!(
            p.iter().chain(&v).all(|x| x.is_finite()) && r.is_finite(),
            "ppm {ppm}: {p:?} {r} {v:?}"
        );
        let (f, e) = w.material(b).unwrap();
        assert!(f.is_finite() && e.is_finite());
    }
}
