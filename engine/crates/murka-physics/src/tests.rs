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
