//! Collision shapes of pictures (M14.1, `docs/collision-editor.md`): the `.mcol` file format
//! ([`mcol`]), the split of any outline into convex pieces that Box2D accepts ([`decompose`]),
//! the outline of a picture's opaque pixels ([`trace`]), the per-run cache of both
//! ([`store`]) and the editor's JSON ([`json`]).
//!
//! Units everywhere here are **file units**: pixels of the picture the shapes were made for,
//! (0, 0) = its center, y up, angles in clockwise degrees (the engine's own convention, E1).
//! [`ConvexSet::place`] stretches the pieces to an object's size and mirrors them.
//!
//! Pure geometry: no GL, no Box2D calls, so everything is tested on the desktop.

pub mod decompose;
pub mod json;
pub mod mcol;
pub mod store;
pub mod trace;

use murka_physics::Geometry;

use crate::value::DataValue;
use crate::vfs::ResPath;

pub use decompose::{OutlineError, convex_pieces};
pub use mcol::{parse_mcol, write_mcol};
pub use store::CollisionStore;

/// The format version this engine writes and reads (`mcol 1`).
pub const MCOL_VERSION: u32 = 1;
/// Most shapes in one file.
pub const MAX_SHAPES: usize = 256;
/// Most points of one polygon.
pub const MAX_POLYGON_POINTS: usize = 1000;
/// Most convex pieces of one file (a guard against broken files).
pub const MAX_PIECES: usize = 512;
/// Above this many pieces the editor warns that the collision is slow.
pub const MANY_PIECES: usize = 32;
/// Largest absolute coordinate or size in a file.
pub const MAX_COORD: f64 = 100_000.0;
/// Box2D's `B2_MAX_POLYGON_VERTICES`.
pub const MAX_PIECE_CORNERS: usize = 8;

/// One `.mcol` file.
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionDoc {
    pub version: u32,
    /// The picture the shapes were made for (only the editor uses it).
    pub picture: Option<ResPath>,
    /// The reference box `[width, height]` the coordinates are relative to (both > 0).
    pub size: [f64; 2],
    pub shapes: Vec<ShapeDesc>,
    /// Unknown top-level keys in read order, written back unchanged.
    pub extra: Vec<(String, DataValue)>,
}

impl CollisionDoc {
    /// An empty document for a picture of `size`.
    pub fn new(picture: Option<ResPath>, size: [f64; 2]) -> CollisionDoc {
        CollisionDoc {
            version: MCOL_VERSION,
            picture,
            size,
            shapes: Vec::new(),
            extra: Vec::new(),
        }
    }
}

/// The geometry of a shape, in file units.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeKind {
    /// Any simple outline (concave allowed), either winding.
    Polygon {
        points: Vec<[f64; 2]>,
    },
    /// Center, `[width, height]`, clockwise degrees.
    Rect {
        center: [f64; 2],
        size: [f64; 2],
        rotation: f64,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    /// A rectangle whose two shorter sides are half circles.
    Capsule {
        center: [f64; 2],
        size: [f64; 2],
        rotation: f64,
    },
}

impl ShapeKind {
    /// The word of the shape in files and messages.
    pub fn word(&self) -> &'static str {
        match self {
            ShapeKind::Polygon { .. } => "polygon",
            ShapeKind::Rect { .. } => "rect",
            ShapeKind::Circle { .. } => "circle",
            ShapeKind::Capsule { .. } => "capsule",
        }
    }
}

/// One shape of a file.
#[derive(Clone, Debug)]
pub struct ShapeDesc {
    pub kind: ShapeKind,
    /// Unknown keys of the shape's map, written back after the known ones.
    pub extra: Vec<(String, DataValue)>,
    /// The line the shape starts on (0 when it was not read from a file). Not part of
    /// equality, so `parse(write(doc)) == doc`.
    pub line: u32,
}

impl ShapeDesc {
    pub fn new(kind: ShapeKind) -> ShapeDesc {
        ShapeDesc {
            kind,
            extra: Vec::new(),
            line: 0,
        }
    }
}

impl PartialEq for ShapeDesc {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.extra == other.extra
    }
}

/// A convex piece in file units.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// 3..=8 corners, counter-clockwise (y up).
    Polygon(Vec<[f64; 2]>),
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    /// The segment between the two end centers `a`, `b`, widened by `radius`.
    Capsule {
        a: [f64; 2],
        b: [f64; 2],
        radius: f64,
    },
}

/// The convex pieces of a file (or of a traced picture), in file units. Shared by every
/// object that uses the file; [`ConvexSet::place`] fits them to one object.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexSet {
    /// The reference box of the coordinates (`CollisionDoc::size`, or the picture's size).
    pub size: [f64; 2],
    pub pieces: Vec<Piece>,
    /// For every piece, the index of the shape it comes from.
    pub shape_of_piece: Vec<usize>,
}

impl ConvexSet {
    /// The pieces as Box2D geometry in an object's frame (pixels): every point `(x, y)`
    /// becomes `(f * x * sx, y * sy)` with `f = -1` when mirrored. Circles and capsules
    /// cannot become ellipses, so their radius uses the smaller factor
    /// (`docs/collision-editor.md` §2.6).
    pub fn place(&self, scale: [f64; 2], flip_x: bool) -> Vec<Geometry> {
        let finite = |v: f64| if v.is_finite() { v.abs() } else { 0.0 };
        let (sx, sy) = (finite(scale[0]), finite(scale[1]));
        let f = if flip_x { -1.0 } else { 1.0 };
        let map = |p: [f64; 2]| [f * p[0] * sx, p[1] * sy];
        let r_scale = sx.min(sy);
        self.pieces
            .iter()
            .map(|piece| match piece {
                Piece::Polygon(corners) => {
                    let mut points = [[0.0; 2]; MAX_PIECE_CORNERS];
                    let count = corners.len().min(MAX_PIECE_CORNERS);
                    for (slot, &c) in points.iter_mut().zip(corners.iter()) {
                        *slot = map(c);
                    }
                    Geometry::Polygon {
                        points,
                        // At most 8.
                        count: count as u8,
                    }
                }
                Piece::Circle { center, radius } => Geometry::Circle {
                    center: map(*center),
                    radius: radius * r_scale,
                },
                Piece::Capsule { a, b, radius } => Geometry::Capsule {
                    a: map(*a),
                    b: map(*b),
                    radius: radius * r_scale,
                },
            })
            .collect()
    }

    /// The pieces of traced outlines (file units, any winding): every outline is split like
    /// a hand-drawn polygon; outlines that cannot be split are left out.
    pub fn from_outlines(size: [f64; 2], outlines: &[Vec<[f64; 2]>]) -> ConvexSet {
        let mut set = ConvexSet {
            size,
            pieces: Vec::new(),
            shape_of_piece: Vec::new(),
        };
        for (i, outline) in outlines.iter().enumerate() {
            if let Ok(pieces) = convex_pieces(outline) {
                for p in pieces {
                    if set.pieces.len() >= MAX_PIECES {
                        return set;
                    }
                    set.pieces.push(Piece::Polygon(p));
                    set.shape_of_piece.push(i);
                }
            }
        }
        set
    }
}

/// Something wrong with one shape of a document (shown by the editor at the shape, and an
/// error of `load.collision` when `error` is set).
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// Index of the shape in `CollisionDoc::shapes` (`usize::MAX`: the whole file).
    pub shape: usize,
    /// The point of a polygon, when the problem is at one.
    pub point: Option<usize>,
    /// Where to draw the mark, in file units.
    pub at: Option<[f64; 2]>,
    pub error: bool,
    pub message: String,
    pub hints: Vec<String>,
}

impl Problem {
    fn error(shape: usize, message: String, hints: &[&str]) -> Problem {
        Problem {
            shape,
            point: None,
            at: None,
            error: true,
            message,
            hints: hints.iter().map(|h| (*h).to_owned()).collect(),
        }
    }
}

/// `deg` clockwise: `(x, y)` turned about the origin (y up).
fn rotate_cw(p: [f64; 2], degrees: f64) -> [f64; 2] {
    if degrees == 0.0 {
        return p;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    [p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos]
}

/// The four corners of a rectangle, counter-clockwise.
pub fn rect_corners(center: [f64; 2], size: [f64; 2], rotation: f64) -> Vec<[f64; 2]> {
    let (hw, hh) = (size[0] / 2.0, size[1] / 2.0);
    [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
        .into_iter()
        .map(|c| {
            let r = rotate_cw(c, rotation);
            [center[0] + r[0], center[1] + r[1]]
        })
        .collect()
}

/// The end centers and radius of a capsule.
pub fn capsule_ends(center: [f64; 2], size: [f64; 2], rotation: f64) -> ([f64; 2], [f64; 2], f64) {
    let radius = size[0].min(size[1]) / 2.0;
    let (a, b) = if size[0] >= size[1] {
        let d = size[0] / 2.0 - radius;
        ([-d, 0.0], [d, 0.0])
    } else {
        let d = size[1] / 2.0 - radius;
        ([0.0, -d], [0.0, d])
    };
    let place = |p: [f64; 2]| {
        let r = rotate_cw(p, rotation);
        [center[0] + r[0], center[1] + r[1]]
    };
    (place(a), place(b), radius)
}

/// "shape 3 (polygon)" for messages (shapes count from 1, as people count).
pub fn shape_label(index: usize, kind: &ShapeKind) -> String {
    format!("shape {} ({})", index + 1, kind.word())
}

/// Splits every shape into convex pieces. Shapes that cannot be used (a polygon that
/// crosses itself, ...) are left out and reported; so are too many pieces.
pub fn build(doc: &CollisionDoc) -> (ConvexSet, Vec<Problem>) {
    let mut set = ConvexSet {
        size: doc.size,
        pieces: Vec::new(),
        shape_of_piece: Vec::new(),
    };
    let mut problems = Vec::new();
    for (i, shape) in doc.shapes.iter().enumerate() {
        let pieces = match &shape.kind {
            ShapeKind::Polygon { points } => match convex_pieces(points) {
                Ok(pieces) => pieces.into_iter().map(Piece::Polygon).collect(),
                Err(e) => {
                    problems.push(outline_problem(i, &shape.kind, points, e));
                    continue;
                }
            },
            ShapeKind::Rect {
                center,
                size,
                rotation,
            } => vec![Piece::Polygon(rect_corners(*center, *size, *rotation))],
            ShapeKind::Circle { center, radius } => vec![Piece::Circle {
                center: *center,
                radius: *radius,
            }],
            ShapeKind::Capsule {
                center,
                size,
                rotation,
            } => {
                let (a, b, radius) = capsule_ends(*center, *size, *rotation);
                vec![Piece::Capsule { a, b, radius }]
            }
        };
        for p in pieces {
            set.pieces.push(p);
            set.shape_of_piece.push(i);
        }
    }
    if set.pieces.len() > MAX_PIECES {
        problems.push(Problem::error(
            usize::MAX,
            format!(
                "the shapes make {} convex pieces; at most {MAX_PIECES} are allowed",
                set.pieces.len()
            ),
            &["note: use fewer points (Auto with less Detail) or fewer shapes"],
        ));
        set.pieces.truncate(MAX_PIECES);
        set.shape_of_piece.truncate(MAX_PIECES);
    } else if set.pieces.len() > MANY_PIECES {
        problems.push(Problem {
            error: false,
            ..Problem::error(
                usize::MAX,
                format!(
                    "this collision has {} pieces; fewer points make the game faster",
                    set.pieces.len()
                ),
                &[],
            )
        });
    }
    (set, problems)
}

fn outline_problem(
    shape: usize,
    kind: &ShapeKind,
    points: &[[f64; 2]],
    e: OutlineError,
) -> Problem {
    let label = shape_label(shape, kind);
    match e {
        OutlineError::TooFewPoints => Problem::error(
            shape,
            format!("{label} needs at least 3 different points"),
            &["note: points closer than 0.01 pixels or on a straight line count as one"],
        ),
        OutlineError::ZeroArea => Problem::error(
            shape,
            format!("{label} has no area: its points lie on one line"),
            &["note: drag a point away from the line"],
        ),
        OutlineError::Crosses { at, edges } => {
            // The point that starts the second crossing edge is the one to drag.
            let point = edges.1.min(points.len().saturating_sub(1));
            Problem {
                shape,
                point: Some(point),
                at: Some(at),
                error: true,
                message: format!(
                    "{label} crosses itself near ({}, {})",
                    mcol::format_number(at[0]),
                    mcol::format_number(at[1])
                ),
                hints: vec!["note: drag the points so the lines do not cross".to_owned()],
            }
        }
    }
}

/// The first error of a document as one line for `load.collision` and `murka check`:
/// `line 9: shape 2 (polygon) crosses itself near (12, -30)`.
pub fn first_error(doc: &CollisionDoc, problems: &[Problem]) -> Option<String> {
    let p = problems.iter().find(|p| p.error)?;
    Some(match doc.shapes.get(p.shape).map(|s| s.line) {
        Some(line) if line > 0 => format!("line {line}: {}", p.message),
        _ => p.message.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_turn_clockwise() {
        let c = rect_corners([0.0, 0.0], [4.0, 2.0], 90.0);
        // A 4×2 box turned a quarter clockwise is 2×4; the first corner (-2, -1) goes to
        // (-1, 2).
        assert!((c[0][0] + 1.0).abs() < 1e-12 && (c[0][1] - 2.0).abs() < 1e-12);
        let (a, b, r) = capsule_ends([10.0, 0.0], [60.0, 20.0], 0.0);
        assert_eq!((a, b, r), ([-10.0, 0.0], [30.0, 0.0], 10.0));
        let (a, b, _) = capsule_ends([0.0, 0.0], [20.0, 60.0], 0.0);
        assert_eq!((a, b), ([0.0, -20.0], [0.0, 20.0]));
    }

    #[test]
    fn place_scales_and_mirrors() {
        let set = ConvexSet {
            size: [10.0, 10.0],
            pieces: vec![
                Piece::Polygon(vec![[1.0, 1.0], [2.0, 1.0], [2.0, 2.0]]),
                Piece::Circle {
                    center: [1.0, 2.0],
                    radius: 3.0,
                },
                Piece::Capsule {
                    a: [-1.0, 0.0],
                    b: [1.0, 0.0],
                    radius: 1.0,
                },
            ],
            shape_of_piece: vec![0, 1, 2],
        };
        let g = set.place([2.0, 3.0], true);
        let Geometry::Polygon { points, count } = g[0] else {
            panic!("{g:?}");
        };
        assert_eq!(count, 3);
        assert_eq!(&points[..3], &[[-2.0, 3.0], [-4.0, 3.0], [-4.0, 6.0]]);
        assert_eq!(
            g[1],
            Geometry::Circle {
                center: [-2.0, 6.0],
                radius: 6.0
            }
        );
        assert_eq!(
            g[2],
            Geometry::Capsule {
                a: [2.0, 0.0],
                b: [-2.0, 0.0],
                radius: 2.0
            }
        );
    }

    #[test]
    fn build_reports_bad_polygons_with_their_line() {
        let mut doc = CollisionDoc::new(None, [100.0, 100.0]);
        doc.shapes.push(ShapeDesc::new(ShapeKind::Circle {
            center: [0.0, 0.0],
            radius: 5.0,
        }));
        let mut bow = ShapeDesc::new(ShapeKind::Polygon {
            points: vec![[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]],
        });
        bow.line = 9;
        doc.shapes.push(bow);
        let (set, problems) = build(&doc);
        assert_eq!(set.pieces.len(), 1);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].at, Some([5.0, 5.0]));
        assert_eq!(
            first_error(&doc, &problems).unwrap(),
            "line 9: shape 2 (polygon) crosses itself near (5, 5)"
        );
    }
}
