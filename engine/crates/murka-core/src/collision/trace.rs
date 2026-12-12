//! The outline of a picture's opaque pixels (`docs/collision-editor.md` §4.3), used by the
//! editor's **Auto** and by `body.shape` `"auto"` / `"texture"` in games:
//!
//! 1. **Mask**: a pixel is solid when its alpha is at least 50 %.
//! 2. **Contours**: walk the border between solid and empty pixels along pixel edges; two
//!    solid pixels that touch only at a corner are separate (4-connected), so every outline
//!    is simple. Straight runs become one edge while walking.
//! 3. **Outer outlines only** (66a): holes are filled; tiny islands (stray pixels) are
//!    dropped; at most the 16 largest islands are kept.
//! 4. **Simplify** with closed-ring Douglas–Peucker; the "Detail" value (0–100) sets how
//!    closely; at most 100 points per outline; never crossing itself.
//!
//! Results are in file units: `(px - w/2, h/2 - py)`, y up, `size = [w, h]`.

use super::decompose::{check_outline, signed_area2};
use crate::texture::Image;

/// The alpha (0–255) from which a pixel is solid.
pub const SOLID_ALPHA: u8 = 128;
/// Pictures with a longer side are not traced (decoding and the mask would cost too much
/// memory on 32-bit phones).
pub const MAX_TRACE_SIDE: u32 = 4096;
/// The default "Detail" of the editor and of `body.shape` `"auto"`.
pub const DEFAULT_DETAIL: u8 = 50;
/// Most islands kept.
const MAX_ISLANDS: usize = 16;
/// Most points of one simplified outline.
const MAX_OUTLINE_POINTS: usize = 100;

/// Why a picture has no outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceError {
    /// No pixel is at least half opaque.
    NoOpaquePixels,
    /// A side is longer than [`MAX_TRACE_SIDE`].
    TooBig { width: u32, height: u32 },
}

/// The English fragment for debugging only: people read the messages of `store::trace_file`
/// (catalogue keys `core.trace.*`).
impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TraceError::NoOpaquePixels => f.write_str("has no opaque pixels"),
            TraceError::TooBig { .. } => write!(
                f,
                "is too big to trace (max {MAX_TRACE_SIDE}×{MAX_TRACE_SIDE})"
            ),
        }
    }
}

/// Which pixels are solid, one bit each (2 MB for 4096×4096).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlphaMask {
    width: u32,
    height: u32,
    bits: Vec<u64>,
}

impl AlphaMask {
    /// The solid pixels of a decoded picture (RGBA8; alpha is the 4th byte, which
    /// premultiplication does not change).
    pub fn from_image(img: &Image, threshold: u8) -> AlphaMask {
        let (w, h) = (img.width as usize, img.height as usize);
        let mut mask = AlphaMask::empty(img.width, img.height);
        for y in 0..h {
            for x in 0..w {
                let alpha = img.pixels.get((y * w + x) * 4 + 3).copied().unwrap_or(0);
                if alpha >= threshold {
                    let i = y * w + x;
                    mask.bits[i / 64] |= 1 << (i % 64);
                }
            }
        }
        mask
    }

    fn empty(width: u32, height: u32) -> AlphaMask {
        let n = width as usize * height as usize;
        AlphaMask {
            width,
            height,
            bits: vec![0; n.div_ceil(64)],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixel `(x, y)` (rows from the top); outside the picture is empty.
    pub fn solid(&self, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return false;
        }
        let i = y as usize * self.width as usize + x as usize;
        self.bits[i / 64] & (1 << (i % 64)) != 0
    }

    pub fn is_empty(&self) -> bool {
        self.bits.iter().all(|&b| b == 0)
    }
}

/// The raw outer outlines of a mask: pixel corners (top-left origin, y down), each a simple
/// polygon; cached per picture so that a new Detail only simplifies again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contours {
    pub outlines: Vec<Vec<[i32; 2]>>,
    pub size: [u32; 2],
}

/// Walks every border between solid and empty pixels and keeps the outer outlines of the
/// largest islands (holes filled).
pub fn contours(mask: &AlphaMask) -> Contours {
    let (w, h) = (i64::from(mask.width), i64::from(mask.height));
    // Top edges already walked: the edge above pixel (x, y).
    let mut visited = vec![0u64; (mask.width as usize * mask.height as usize).div_ceil(64)];
    let index = |x: i64, y: i64| y as usize * mask.width as usize + x as usize;
    let mut loops: Vec<(Vec<[i32; 2]>, f64)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !mask.solid(x, y) || mask.solid(x, y - 1) {
                continue;
            }
            let i = index(x, y);
            if visited[i / 64] & (1 << (i % 64)) != 0 {
                continue;
            }
            let ring = walk(mask, x, y, &mut |ex, ey| {
                let j = index(ex, ey);
                visited[j / 64] |= 1 << (j % 64);
            });
            let pts: Vec<[f64; 2]> = ring
                .iter()
                .map(|p| [f64::from(p[0]), -f64::from(p[1])])
                .collect();
            // With the solid side on the right, outer outlines go clockwise (y up) and
            // holes counter-clockwise.
            let area = -signed_area2(&pts) / 2.0;
            if area > 0.0 {
                loops.push((ring, area));
            }
        }
    }
    // The largest first; islands inside a kept outline (in a hole of it) add nothing.
    loops.sort_by(|a, b| b.1.total_cmp(&a.1));
    let min_area = (16.0f64).max(0.002 * (w * h) as f64);
    let mut kept: Vec<Vec<[i32; 2]>> = Vec::new();
    for (ring, area) in loops {
        if kept.len() >= MAX_ISLANDS || (area < min_area && !kept.is_empty()) {
            break;
        }
        let mid = edge_middle(&ring);
        if kept.iter().any(|k| inside(mid, k)) {
            continue;
        }
        kept.push(ring);
    }
    Contours {
        outlines: kept,
        size: [mask.width, mask.height],
    }
}

/// The middle of the first edge of a ring (never on another ring: rings share no edges).
fn edge_middle(ring: &[[i32; 2]]) -> [f64; 2] {
    let (a, b) = (ring[0], ring[1 % ring.len()]);
    [
        (f64::from(a[0]) + f64::from(b[0])) / 2.0,
        (f64::from(a[1]) + f64::from(b[1])) / 2.0,
    ]
}

fn inside(p: [f64; 2], ring: &[[i32; 2]]) -> bool {
    let n = ring.len();
    let mut result = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let (ax, ay, bx, by) = (
            f64::from(a[0]),
            f64::from(a[1]),
            f64::from(b[0]),
            f64::from(b[1]),
        );
        if (ay > p[1]) != (by > p[1]) {
            let x = ax + (p[1] - ay) / (by - ay) * (bx - ax);
            if p[0] < x {
                result = !result;
            }
        }
    }
    result
}

/// One border loop, starting on the top edge of pixel `(x0, y0)` going right, with the
/// solid side on the right. At a corner where two solid pixels touch diagonally the walk
/// turns toward the current pixel, so solid pixels are 4-connected. Only corners where the
/// direction changes are kept. `mark` gets every top edge walked over.
fn walk(mask: &AlphaMask, x0: i64, y0: i64, mark: &mut dyn FnMut(i64, i64)) -> Vec<[i32; 2]> {
    let solid = |x: i64, y: i64| mask.solid(x, y);
    let (mut x, mut y) = (x0, y0);
    let (mut dx, mut dy) = (1i64, 0i64);
    let mut ring: Vec<[i32; 2]> = vec![[x0 as i32, y0 as i32]];
    // A loop has at most 4 edges per pixel.
    let limit = 4 * (mask.width as usize * mask.height as usize) + 8;
    for _ in 0..limit {
        if dx == 1 {
            mark(x, y);
        }
        x += dx;
        y += dy;
        // The two pixels ahead of the corner (x, y): on the right and on the left.
        let (right, left) = match (dx, dy) {
            (1, 0) => (solid(x, y), solid(x, y - 1)),
            (0, 1) => (solid(x - 1, y), solid(x, y)),
            (-1, 0) => (solid(x - 1, y - 1), solid(x - 1, y)),
            _ => (solid(x, y - 1), solid(x - 1, y - 1)),
        };
        let (ndx, ndy) = if !right {
            (-dy, dx) // turn right
        } else if !left {
            (dx, dy) // straight on
        } else {
            (dy, -dx) // turn left
        };
        if x == x0 && y == y0 && (ndx, ndy) == (1, 0) {
            // Back on the first edge. The start is a corner unless the walk arrives
            // there going right (a hole's border can start in a straight run).
            if (dx, dy) == (1, 0) && ring.len() > 1 {
                ring.remove(0);
            }
            break;
        }
        if (ndx, ndy) != (dx, dy) {
            ring.push([x as i32, y as i32]);
        }
        dx = ndx;
        dy = ndy;
    }
    ring
}

/// Pixel corners → file units (y up, center origin).
fn to_file_units(ring: &[[i32; 2]], size: [u32; 2]) -> Vec<[f64; 2]> {
    let (hw, hh) = (f64::from(size[0]) / 2.0, f64::from(size[1]) / 2.0);
    ring.iter()
        .map(|p| [f64::from(p[0]) - hw, hh - f64::from(p[1])])
        .collect()
}

/// Douglas–Peucker of the open chain `pts[from..=to]`; marks the kept points.
fn dp(pts: &[[f64; 2]], from: usize, to: usize, eps: f64, keep: &mut [bool]) {
    if to <= from + 1 {
        return;
    }
    let (a, b) = (pts[from], pts[to]);
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let l = ex.hypot(ey);
    let mut best = (0.0, from);
    for (i, p) in pts.iter().enumerate().take(to).skip(from + 1) {
        let d = if l == 0.0 {
            (p[0] - a[0]).hypot(p[1] - a[1])
        } else {
            ((p[0] - a[0]) * ey - (p[1] - a[1]) * ex).abs() / l
        };
        if d > best.0 {
            best = (d, i);
        }
    }
    if best.0 > eps {
        keep[best.1] = true;
        dp(pts, from, best.1, eps, keep);
        dp(pts, best.1, to, eps, keep);
    }
}

/// Closed-ring Douglas–Peucker: the ring is cut at its two farthest points, both halves are
/// simplified.
fn simplify_ring(pts: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let n = pts.len();
    if n <= 3 {
        return pts.to_vec();
    }
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let far = |from: usize| {
        (0..n)
            .max_by(|&i, &j| {
                dist(pts[from], pts[i])
                    .total_cmp(&dist(pts[from], pts[j]))
                    .then(j.cmp(&i))
            })
            .unwrap_or(0)
    };
    let a = far(0);
    let b = far(a);
    let (a, b) = (a.min(b), a.max(b));
    // Rotated so the ring starts at `a`; `b` is at `b - a`, the end of the ring wraps to `a`.
    let mut ring: Vec<[f64; 2]> = (0..n).map(|k| pts[(a + k) % n]).collect();
    ring.push(pts[a]);
    let mid = b - a;
    let mut keep = vec![false; n + 1];
    keep[0] = true;
    keep[mid] = true;
    dp(&ring, 0, mid, eps, &mut keep);
    dp(&ring, mid, n, eps, &mut keep);
    (0..n).filter(|&i| keep[i]).map(|i| ring[i]).collect()
}

/// The convex hull (counter-clockwise), the last resort for an outline that crosses itself
/// after simplification.
fn convex_hull(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f64; 2]> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &[f64; 2]>> = if pass == 0 {
            Box::new(p.iter())
        } else {
            Box::new(p.iter().rev())
        };
        for &q in iter {
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], q) <= 0.0
            {
                hull.pop();
            }
            hull.push(q);
        }
        hull.pop();
    }
    hull
}

/// The simplification tolerance for a Detail (0 = rough, 100 = exact) and the larger picture
/// side `d`: `max(0.75, d * 0.05 * (1 - detail/100)²)` picture pixels.
pub fn epsilon(detail: u8, d: f64) -> f64 {
    let t = 1.0 - f64::from(detail.min(100)) / 100.0;
    (d * 0.05 * t * t).max(0.75)
}

/// The simplified outlines (file units) of raw contours, every one simple and of at most
/// 100 points.
pub fn simplify(contours: &Contours, detail: u8) -> Vec<Vec<[f64; 2]>> {
    let d = f64::from(contours.size[0].max(contours.size[1]));
    let base = epsilon(detail, d);
    let mut out = Vec::new();
    for ring in &contours.outlines {
        let pts = to_file_units(ring, contours.size);
        let mut eps = base;
        let mut simple = simplify_ring(&pts, eps);
        while simple.len() > MAX_OUTLINE_POINTS {
            eps *= 1.25;
            simple = simplify_ring(&pts, eps);
        }
        let mut tries = 0;
        let result = loop {
            if simple.len() <= MAX_OUTLINE_POINTS && check_outline(&simple).is_ok() {
                break simple;
            }
            if tries == 5 {
                break convex_hull(&pts);
            }
            tries += 1;
            eps *= 0.7;
            simple = simplify_ring(&pts, eps);
        };
        if result.len() >= 3 {
            out.push(result);
        }
    }
    out
}

/// Traces a decoded picture: its simplified outer outlines in file units.
pub fn trace_picture(img: &Image, detail: u8) -> Result<Vec<Vec<[f64; 2]>>, TraceError> {
    let c = trace_contours(img)?;
    Ok(simplify(&c, detail))
}

/// The raw contours of a picture (the cached part of a trace).
pub fn trace_contours(img: &Image) -> Result<Contours, TraceError> {
    if img.width > MAX_TRACE_SIDE || img.height > MAX_TRACE_SIDE {
        return Err(TraceError::TooBig {
            width: img.width,
            height: img.height,
        });
    }
    let mask = AlphaMask::from_image(img, SOLID_ALPHA);
    if mask.is_empty() {
        return Err(TraceError::NoOpaquePixels);
    }
    let c = contours(&mask);
    if c.outlines.is_empty() {
        return Err(TraceError::NoOpaquePixels);
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture from rows of `#` (solid) and `.` (clear).
    fn picture(rows: &[&str]) -> Image {
        let h = rows.len() as u32;
        let w = rows[0].len() as u32;
        let mut pixels = Vec::new();
        for r in rows {
            for c in r.chars() {
                let a = if c == '#' { 255 } else { 0 };
                pixels.extend_from_slice(&[a, a, a, a]);
            }
        }
        Image {
            width: w,
            height: h,
            pixels,
        }
    }

    fn filled(w: u32, h: u32, f: impl Fn(u32, u32) -> bool) -> Image {
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let a = if f(x, y) { 255 } else { 0 };
                pixels.extend_from_slice(&[a, a, a, a]);
            }
        }
        Image {
            width: w,
            height: h,
            pixels,
        }
    }

    fn raw(img: &Image) -> Vec<Vec<[i32; 2]>> {
        contours(&AlphaMask::from_image(img, SOLID_ALPHA)).outlines
    }

    #[test]
    fn opaque_square_is_four_points() {
        let img = filled(10, 6, |_, _| true);
        let r = raw(&img);
        assert_eq!(r, vec![vec![[0, 0], [10, 0], [10, 6], [0, 6]]]);
        let t = trace_picture(&img, 50).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].len(), 4);
        // Center origin, y up: the top-left corner is (-5, 3).
        assert!(
            t[0].contains(&[-5.0, 3.0]) && t[0].contains(&[5.0, -3.0]),
            "{t:?}"
        );
        // Odd sizes put the center at .5.
        let t = trace_picture(&filled(5, 3, |_, _| true), 50).unwrap();
        assert!(t[0].contains(&[-2.5, 1.5]), "{t:?}");
    }

    #[test]
    fn y_is_flipped() {
        // Only the top row is solid: it is at +y.
        let img = filled(20, 20, |_, y| y < 5);
        let t = trace_picture(&img, 50).unwrap();
        assert!(t[0].iter().all(|p| p[1] >= 5.0), "{t:?}");
    }

    #[test]
    fn l_shape_and_ring_and_islands() {
        let l = picture(&["#...", "#...", "####"]);
        assert_eq!(raw(&l)[0].len(), 6);
        // A ring: the hole is filled, one outline of 4 points.
        let ring = filled(20, 20, |x, y| {
            !(5..15).contains(&x) || !(5..15).contains(&y)
        });
        assert_eq!(raw(&ring), vec![vec![[0, 0], [20, 0], [20, 20], [0, 20]]]);
        // Two islands.
        let two = filled(40, 10, |x, _| !(10..30).contains(&x));
        assert_eq!(raw(&two).len(), 2);
        // Stray pixels are dropped.
        let stray = filled(40, 40, |x, y| (x < 30 && y < 30) || (x == 38 && y == 38));
        assert_eq!(raw(&stray).len(), 1);
        // A dot inside a ring's hole adds nothing.
        let dot = filled(30, 30, |x, y| {
            !(5..25).contains(&x)
                || !(5..25).contains(&y)
                || ((12..18).contains(&x) && (12..18).contains(&y))
        });
        assert_eq!(raw(&dot).len(), 1);
    }

    #[test]
    fn diagonal_pixels_are_separate() {
        let img = filled(20, 20, |x, y| (x < 10) == (y < 10));
        let r = raw(&img);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(r.iter().all(|o| o.len() == 4));
    }

    #[test]
    fn tiny_and_empty_pictures() {
        let one = picture(&["#"]);
        assert_eq!(trace_picture(&one, 50).unwrap()[0].len(), 4);
        let clear = picture(&["..", ".."]);
        assert_eq!(trace_picture(&clear, 50), Err(TraceError::NoOpaquePixels));
        let big = Image {
            width: 5000,
            height: 1,
            pixels: Vec::new(),
        };
        assert_eq!(
            trace_picture(&big, 50),
            Err(TraceError::TooBig {
                width: 5000,
                height: 1
            })
        );
        // Half transparent is clear (alpha < 50 %).
        let mut half = picture(&["#"]);
        half.pixels[3] = 100;
        assert_eq!(trace_picture(&half, 50), Err(TraceError::NoOpaquePixels));
    }

    #[test]
    fn disc_is_close_to_a_circle_and_detail_is_monotonic() {
        let r = 60.0;
        let img = filled(128, 128, |x, y| {
            let (dx, dy) = (f64::from(x) + 0.5 - 64.0, f64::from(y) + 0.5 - 64.0);
            dx.hypot(dy) <= r
        });
        let c = trace_contours(&img).unwrap();
        let mut last = 0;
        for detail in [0u8, 25, 50, 75, 90, 100] {
            let t = simplify(&c, detail);
            assert_eq!(t.len(), 1);
            let pts = &t[0];
            assert!(pts.len() <= 100);
            assert!(check_outline(pts).is_ok());
            let eps = epsilon(detail, 128.0);
            for p in pts {
                let d = p[0].hypot(p[1]);
                assert!((d - r).abs() <= eps + 1.5, "detail {detail}: {d}");
            }
            assert!(pts.len() >= last, "detail {detail}: {} < {last}", pts.len());
            last = pts.len();
        }
    }

    #[test]
    fn noisy_outlines_are_capped_and_simple() {
        // A comb with 60 teeth: far more than 100 corners raw.
        let img = filled(240, 60, |x, y| y >= 30 || (x / 2) % 2 == 0);
        let c = trace_contours(&img).unwrap();
        assert!(c.outlines[0].len() > 100);
        let t = simplify(&c, 100);
        assert!(t[0].len() <= 100);
        assert!(check_outline(&t[0]).is_ok());
    }

    #[test]
    fn random_blobs_trace_to_simple_outlines() {
        let mut seed = 99u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20 {
            let w = 20 + (next() % 60) as u32;
            let h = 20 + (next() % 60) as u32;
            let bits: Vec<bool> = (0..w * h).map(|_| next() % 3 != 0).collect();
            let img = filled(w, h, |x, y| bits[(y * w + x) as usize]);
            if let Ok(c) = trace_contours(&img) {
                for detail in [0, 50, 100] {
                    for o in simplify(&c, detail) {
                        assert!(check_outline(&o).is_ok(), "{o:?}");
                    }
                }
            }
        }
    }
}
