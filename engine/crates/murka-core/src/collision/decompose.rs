//! Splitting a simple polygon (concave allowed, any number of points) into convex pieces of
//! at most 8 corners, the only polygons Box2D accepts (`docs/collision-editor.md` §4.4):
//!
//! 1. clean (drop repeated and collinear points);
//! 2. orient counter-clockwise;
//! 3. check that no two edges cross or touch;
//! 4. ear clipping into triangles (the best-shaped ear first, deterministic);
//! 5. Hertel–Mehlhorn merge (remove diagonals, longest first, while the two sides stay
//!    convex);
//! 6. split pieces with more than 8 corners.
//!
//! Everything is f64 and deterministic: the same outline always gives the same pieces.

use std::collections::HashMap;

use super::MAX_PIECE_CORNERS;

/// Points closer than this (file units) count as one.
const SAME_POINT: f64 = 0.01;
/// Polygons with a smaller area (file units²) have no area.
const MIN_AREA: f64 = 0.5;
/// Relative tolerance of "on one line" (sine of the angle between two edges).
const COLLINEAR: f64 = 1e-9;

/// Why an outline cannot be split.
#[derive(Clone, Debug, PartialEq)]
pub enum OutlineError {
    /// Fewer than 3 different points.
    TooFewPoints,
    /// All points (nearly) on one line.
    ZeroArea,
    /// Two edges cross or touch at `at`; `edges` are the indices of the points that start
    /// them (in the outline as given).
    Crosses { at: [f64; 2], edges: (usize, usize) },
}

type P = [f64; 2];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn len(a: P) -> f64 {
    a[0].hypot(a[1])
}

/// Twice the signed area (positive = counter-clockwise, y up).
pub fn signed_area2(points: &[P]) -> f64 {
    let n = points.len();
    (0..n).map(|i| cross(points[i], points[(i + 1) % n])).sum()
}

/// Is `b` a straight-through point between `a` and `c` (or a spike back along the line)?
fn on_line(a: P, b: P, c: P) -> bool {
    let (e1, e2) = (sub(b, a), sub(c, b));
    cross(e1, e2).abs() <= COLLINEAR * len(e1) * len(e2)
}

/// The outline without repeated and collinear points, with the original index of each
/// point kept.
fn clean(outline: &[P]) -> Result<Vec<(P, usize)>, OutlineError> {
    if outline
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return Err(OutlineError::TooFewPoints);
    }
    let mut pts: Vec<(P, usize)> = outline.iter().copied().zip(0..).collect();
    loop {
        let before = pts.len();
        // Repeated points: a point equal to the one before it goes.
        let mut kept: Vec<(P, usize)> = Vec::with_capacity(pts.len());
        for &(p, i) in &pts {
            if kept
                .last()
                .is_none_or(|&(q, _)| len(sub(p, q)) >= SAME_POINT)
            {
                kept.push((p, i));
            }
        }
        while kept.len() > 1 && len(sub(kept[0].0, kept[kept.len() - 1].0)) < SAME_POINT {
            kept.pop();
        }
        if kept.len() < 3 {
            return Err(OutlineError::TooFewPoints);
        }
        // Collinear points (judged against their neighbors before this pass).
        let m = kept.len();
        let pass: Vec<(P, usize)> = (0..m)
            .filter(|&k| !on_line(kept[(k + m - 1) % m].0, kept[k].0, kept[(k + 1) % m].0))
            .map(|k| kept[k])
            .collect();
        if pass.len() < 3 {
            return Err(OutlineError::ZeroArea);
        }
        pts = pass;
        if pts.len() == before {
            return Ok(pts);
        }
    }
}

/// Where segments `a-b` and `c-d` cross or touch, if they do.
fn segments_meet(a: P, b: P, c: P, d: P) -> Option<P> {
    let lo = |u: f64, v: f64| u.min(v);
    let hi = |u: f64, v: f64| u.max(v);
    if hi(a[0], b[0]) < lo(c[0], d[0])
        || hi(c[0], d[0]) < lo(a[0], b[0])
        || hi(a[1], b[1]) < lo(c[1], d[1])
        || hi(c[1], d[1]) < lo(a[1], b[1])
    {
        return None;
    }
    let r = sub(b, a);
    let s = sub(d, c);
    let tol = |u: P, v: P| COLLINEAR * len(u) * len(v);
    let o1 = cross(r, sub(c, a));
    let o2 = cross(r, sub(d, a));
    let o3 = cross(s, sub(a, c));
    let o4 = cross(s, sub(b, c));
    let zero = |o: f64, u: P, v: P| o.abs() <= tol(u, v);
    let denom = cross(r, s);
    if (o1 > 0.0) != (o2 > 0.0)
        && (o3 > 0.0) != (o4 > 0.0)
        && !zero(o1, r, sub(c, a))
        && !zero(o2, r, sub(d, a))
        && !zero(o3, s, sub(a, c))
        && !zero(o4, s, sub(b, c))
        && denom != 0.0
    {
        let t = cross(sub(c, a), s) / denom;
        return Some([a[0] + r[0] * t, a[1] + r[1] * t]);
    }
    // Touching: an end point on the other segment.
    let on = |p: P, u: P, v: P| {
        let e = sub(v, u);
        let w = sub(p, u);
        cross(e, w).abs() <= tol(e, w) + 1e-12 && dot(w, e) >= 0.0 && dot(w, e) <= dot(e, e)
    };
    [(c, a, b), (d, a, b), (a, c, d), (b, c, d)]
        .into_iter()
        .find(|&(p, u, v)| on(p, u, v))
        .map(|(p, _, _)| p)
}

/// The first pair of non-neighboring edges that cross or touch.
fn first_crossing(pts: &[(P, usize)]) -> Option<(P, (usize, usize))> {
    let m = pts.len();
    for i in 0..m {
        let (a, b) = (pts[i].0, pts[(i + 1) % m].0);
        for j in i + 2..m {
            if i == 0 && j == m - 1 {
                continue; // neighbors through the closing edge
            }
            let (c, d) = (pts[j].0, pts[(j + 1) % m].0);
            if let Some(at) = segments_meet(a, b, c, d) {
                return Some((at, (pts[i].1, pts[j].1)));
            }
        }
    }
    None
}

/// The outline cleaned, checked and counter-clockwise, or why it cannot be used.
pub fn check_outline(outline: &[P]) -> Result<Vec<P>, OutlineError> {
    let pts = clean(outline)?;
    let mut points: Vec<P> = pts.iter().map(|&(p, _)| p).collect();
    // Crossing first: the area of a crossing outline (a bow) means nothing.
    if let Some((at, edges)) = first_crossing(&pts) {
        return Err(OutlineError::Crosses { at, edges });
    }
    let area2 = signed_area2(&points);
    if area2.abs() / 2.0 < MIN_AREA {
        return Err(OutlineError::ZeroArea);
    }
    if area2 < 0.0 {
        points.reverse();
    }
    Ok(points)
}

/// The convex pieces (3..=8 corners, counter-clockwise) of a simple outline.
pub fn convex_pieces(outline: &[P]) -> Result<Vec<Vec<P>>, OutlineError> {
    let points = check_outline(outline)?;
    let triangles = ear_clip(&points);
    let pieces = merge(&points, triangles);
    let mut out = Vec::new();
    for piece in pieces {
        let corners = drop_collinear(piece.iter().map(|&i| points[i]).collect());
        if corners.len() >= 3 {
            split_large(corners, &mut out);
        }
    }
    Ok(out)
}

// ---- ear clipping ------------------------------------------------------------------------

/// Is the corner `prev → cur → next` strictly convex (a left turn)?
fn convex_at(prev: P, cur: P, next: P) -> bool {
    let (e1, e2) = (sub(cur, prev), sub(next, cur));
    cross(e1, e2) > COLLINEAR * len(e1) * len(e2)
}

/// The smallest angle of a triangle (radians), the quality of an ear.
fn min_angle(a: P, b: P, c: P) -> f64 {
    let angle = |p: P, q: P, r: P| {
        let (u, v) = (sub(q, p), sub(r, p));
        cross(u, v).abs().atan2(dot(u, v))
    };
    angle(a, b, c).min(angle(b, c, a)).min(angle(c, a, b))
}

/// Inside or on the border of the counter-clockwise triangle `a, b, c`.
fn in_triangle(p: P, a: P, b: P, c: P) -> bool {
    cross(sub(b, a), sub(p, a)) >= 0.0
        && cross(sub(c, b), sub(p, b)) >= 0.0
        && cross(sub(a, c), sub(p, c)) >= 0.0
}

struct Ring<'a> {
    pts: &'a [P],
    prev: Vec<usize>,
    next: Vec<usize>,
    alive: Vec<bool>,
    reflex: Vec<bool>,
    /// Ear quality (`None`: not an ear) and the reflex point that blocks a convex corner.
    quality: Vec<Option<f64>>,
    blocked_by: Vec<Option<usize>>,
}

impl Ring<'_> {
    fn corner(&self, i: usize) -> (P, P, P) {
        (self.pts[self.prev[i]], self.pts[i], self.pts[self.next[i]])
    }

    fn update_reflex(&mut self, i: usize) {
        let (a, b, c) = self.corner(i);
        self.reflex[i] = !convex_at(a, b, c);
    }

    fn update_ear(&mut self, i: usize) {
        self.quality[i] = None;
        self.blocked_by[i] = None;
        if self.reflex[i] {
            return;
        }
        let (a, b, c) = self.corner(i);
        let (pi, ni) = (self.prev[i], self.next[i]);
        for k in 0..self.pts.len() {
            if !self.alive[k] || !self.reflex[k] || k == i || k == pi || k == ni {
                continue;
            }
            if in_triangle(self.pts[k], a, b, c) {
                self.blocked_by[i] = Some(k);
                return;
            }
        }
        self.quality[i] = Some(min_angle(a, b, c));
    }
}

/// Triangles (indices into `points`, counter-clockwise) covering a simple counter-clockwise
/// polygon.
fn ear_clip(points: &[P]) -> Vec<[usize; 3]> {
    let m = points.len();
    let mut ring = Ring {
        pts: points,
        prev: (0..m).map(|i| (i + m - 1) % m).collect(),
        next: (0..m).map(|i| (i + 1) % m).collect(),
        alive: vec![true; m],
        reflex: vec![false; m],
        quality: vec![None; m],
        blocked_by: vec![None; m],
    };
    for i in 0..m {
        ring.update_reflex(i);
    }
    for i in 0..m {
        ring.update_ear(i);
    }
    let mut triangles = Vec::with_capacity(m.saturating_sub(2));
    let mut remaining = m;
    while remaining > 3 {
        // The best-shaped ear (the smallest index on ties).
        let mut best: Option<(usize, f64)> = None;
        for i in 0..m {
            if let (true, Some(q)) = (ring.alive[i], ring.quality[i]) {
                if best.is_none_or(|(_, b)| q > b) {
                    best = Some((i, q));
                }
            }
        }
        let ear = match best {
            Some((i, _)) => Some(i),
            // Float trouble: take the best convex corner anyway (never happens with the
            // checked outlines of the tests, but must not loop forever).
            None => (0..m)
                .filter(|&i| ring.alive[i] && !ring.reflex[i])
                .max_by(|&x, &y| {
                    let (a, b, c) = ring.corner(x);
                    let (d, e, f) = ring.corner(y);
                    min_angle(a, b, c)
                        .total_cmp(&min_angle(d, e, f))
                        .then(y.cmp(&x))
                }),
        };
        let Some(i) = ear else {
            break;
        };
        let (pi, ni) = (ring.prev[i], ring.next[i]);
        triangles.push([pi, i, ni]);
        ring.alive[i] = false;
        ring.next[pi] = ni;
        ring.prev[ni] = pi;
        remaining -= 1;
        let mut flipped = Vec::new();
        for v in [pi, ni] {
            let was = ring.reflex[v];
            ring.update_reflex(v);
            if was && !ring.reflex[v] {
                flipped.push(v);
            }
        }
        // Straight-through corners left by the cut add no area: drop them.
        for v in [pi, ni] {
            if remaining > 3 && ring.alive[v] && ring.reflex[v] {
                let (a, b, c) = ring.corner(v);
                if on_line(a, b, c) && dot(sub(b, a), sub(c, b)) > 0.0 {
                    let (p, n) = (ring.prev[v], ring.next[v]);
                    ring.alive[v] = false;
                    ring.next[p] = n;
                    ring.prev[n] = p;
                    remaining -= 1;
                    flipped.push(v);
                    for w in [p, n] {
                        let was = ring.reflex[w];
                        ring.update_reflex(w);
                        if was && !ring.reflex[w] {
                            flipped.push(w);
                        }
                        ring.update_ear(w);
                    }
                }
            }
        }
        for v in [pi, ni] {
            if ring.alive[v] {
                ring.update_ear(v);
            }
        }
        // Corners that a now convex (or removed) point blocked may be ears now.
        if !flipped.is_empty() {
            for k in 0..m {
                if ring.alive[k] && ring.blocked_by[k].is_some_and(|b| flipped.contains(&b)) {
                    ring.update_ear(k);
                }
            }
        }
    }
    if remaining == 3 {
        if let Some(i) = (0..m).find(|&i| ring.alive[i]) {
            let (pi, ni) = (ring.prev[i], ring.next[i]);
            let (a, b, c) = ring.corner(i);
            if cross(sub(b, a), sub(c, b)) > 0.0 {
                triangles.push([pi, i, ni]);
            }
        }
    }
    triangles
}

// ---- Hertel–Mehlhorn ---------------------------------------------------------------------

/// Removes inner diagonals, longest first, while the two pieces they separate merge into a
/// convex polygon.
fn merge(points: &[P], triangles: Vec<[usize; 3]>) -> Vec<Vec<usize>> {
    let mut pieces: Vec<Option<Vec<usize>>> = triangles.iter().map(|t| Some(t.to_vec())).collect();
    let mut owner: HashMap<(usize, usize), usize> = HashMap::new();
    for (k, t) in triangles.iter().enumerate() {
        for e in 0..3 {
            owner.insert((t[e], t[(e + 1) % 3]), k);
        }
    }
    let mut diagonals: Vec<(usize, usize)> = owner
        .keys()
        .filter(|&&(u, v)| u < v && owner.contains_key(&(v, u)))
        .copied()
        .collect();
    let length = |(u, v): (usize, usize)| len(sub(points[u], points[v]));
    diagonals.sort_by(|&x, &y| length(y).total_cmp(&length(x)).then(x.cmp(&y)));
    for (u, v) in diagonals {
        let (Some(&p), Some(&q)) = (owner.get(&(u, v)), owner.get(&(v, u))) else {
            continue;
        };
        if p == q {
            continue;
        }
        let (Some(pc), Some(qc)) = (pieces[p].as_ref(), pieces[q].as_ref()) else {
            continue;
        };
        let Some(merged) = merge_two(pc, qc, u, v) else {
            continue;
        };
        let n = merged.len();
        let at = |i: usize| points[merged[i % n]];
        let convex = (0..n).all(|i| {
            let (a, b, c) = (at(i + n - 1), at(i), at(i + 1));
            let (e1, e2) = (sub(b, a), sub(c, b));
            cross(e1, e2) >= -COLLINEAR * len(e1) * len(e2)
        });
        if !convex {
            continue;
        }
        owner.remove(&(u, v));
        owner.remove(&(v, u));
        for i in 0..n {
            owner.insert((merged[i], merged[(i + 1) % n]), p);
        }
        pieces[p] = Some(merged);
        pieces[q] = None;
    }
    pieces.into_iter().flatten().collect()
}

/// Joins piece `p` (with the edge `u → v`) and piece `q` (with `v → u`) along that edge.
fn merge_two(p: &[usize], q: &[usize], u: usize, v: usize) -> Option<Vec<usize>> {
    let pv = p.iter().position(|&x| x == v)?;
    let qu = q.iter().position(|&x| x == u)?;
    // p from v round to u, then q from after u up to before v.
    let mut out: Vec<usize> = (0..p.len()).map(|k| p[(pv + k) % p.len()]).collect();
    if out.last() != Some(&u) {
        return None;
    }
    let q_rot: Vec<usize> = (0..q.len()).map(|k| q[(qu + k) % q.len()]).collect();
    if q_rot.last() != Some(&v) {
        return None;
    }
    out.extend_from_slice(&q_rot[1..q_rot.len() - 1]);
    Some(out)
}

/// A convex piece without its straight-through corners.
fn drop_collinear(mut corners: Vec<P>) -> Vec<P> {
    loop {
        let n = corners.len();
        if n <= 3 {
            return corners;
        }
        let Some(k) =
            (0..n).find(|&k| on_line(corners[(k + n - 1) % n], corners[k], corners[(k + 1) % n]))
        else {
            return corners;
        };
        corners.remove(k);
    }
}

/// Splits a convex piece into pieces of at most 8 corners by the shortest diagonal that
/// halves its corners.
fn split_large(corners: Vec<P>, out: &mut Vec<Vec<P>>) {
    let n = corners.len();
    if n <= MAX_PIECE_CORNERS {
        out.push(corners);
        return;
    }
    let k = n / 2;
    let start = (0..n)
        .min_by(|&a, &b| {
            let da = len(sub(corners[a], corners[(a + k) % n]));
            let db = len(sub(corners[b], corners[(b + k) % n]));
            da.total_cmp(&db).then(a.cmp(&b))
        })
        .unwrap_or(0);
    let first: Vec<P> = (0..=k).map(|j| corners[(start + j) % n]).collect();
    let second: Vec<P> = (k..=n).map(|j| corners[(start + j) % n]).collect();
    split_large(first, out);
    split_large(second, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (no new dependency): xorshift64*.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn area(points: &[P]) -> f64 {
        signed_area2(points) / 2.0
    }

    fn is_convex_ccw(piece: &[P]) -> bool {
        let n = piece.len();
        area(piece) > 0.0
            && (0..n).all(|i| {
                let (a, b, c) = (piece[(i + n - 1) % n], piece[i], piece[(i + 1) % n]);
                cross(sub(b, a), sub(c, b)) >= -1e-9 * len(sub(b, a)) * len(sub(c, b))
            })
    }

    /// Do two convex pieces overlap with area (separating axis test)?
    fn overlap(a: &[P], b: &[P]) -> bool {
        for poly in [a, b] {
            let n = poly.len();
            for i in 0..n {
                let e = sub(poly[(i + 1) % n], poly[i]);
                let axis = [-e[1], e[0]];
                let proj = |q: &[P]| {
                    q.iter()
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &p| {
                            let d = dot(p, axis);
                            (lo.min(d), hi.max(d))
                        })
                };
                let ((a0, a1), (b0, b1)) = (proj(a), proj(b));
                let slack = 1e-7 * len(axis) * 100.0;
                if a1 <= b0 + slack || b1 <= a0 + slack {
                    return false;
                }
            }
        }
        true
    }

    fn point_in_polygon(p: P, poly: &[P]) -> bool {
        let n = poly.len();
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a[1] > p[1]) != (b[1] > p[1]) {
                let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                if p[0] < x {
                    inside = !inside;
                }
            }
        }
        inside
    }

    fn check_pieces(outline: &[P]) -> Vec<Vec<P>> {
        let pieces = convex_pieces(outline).unwrap();
        let total: f64 = pieces.iter().map(|p| area(p)).sum();
        let expected = area(outline).abs();
        assert!(
            (total - expected).abs() <= 1e-9 * expected.max(1.0),
            "area {total} != {expected}"
        );
        for p in &pieces {
            assert!((3..=8).contains(&p.len()), "{} corners", p.len());
            assert!(is_convex_ccw(p), "not convex: {p:?}");
            let c = p.iter().fold([0.0, 0.0], |s, q| [s[0] + q[0], s[1] + q[1]]);
            let c = [c[0] / p.len() as f64, c[1] / p.len() as f64];
            assert!(point_in_polygon(c, outline), "piece outside: {p:?}");
        }
        for i in 0..pieces.len() {
            for j in i + 1..pieces.len() {
                assert!(
                    !overlap(&pieces[i], &pieces[j]),
                    "{:?} / {:?}",
                    pieces[i],
                    pieces[j]
                );
            }
        }
        assert_eq!(convex_pieces(outline).unwrap(), pieces, "not deterministic");
        pieces
    }

    fn regular(n: usize, r: f64) -> Vec<P> {
        (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                [r * a.cos(), r * a.sin()]
            })
            .collect()
    }

    #[test]
    fn simple_shapes() {
        assert_eq!(check_pieces(&regular(8, 10.0)).len(), 1);
        assert_eq!(check_pieces(&regular(9, 10.0)).len(), 2);
        let l = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 30.0],
            [0.0, 30.0],
        ];
        assert_eq!(check_pieces(&l).len(), 2);
        let mut cw = l.to_vec();
        cw.reverse();
        assert_eq!(check_pieces(&cw).len(), 2);
        // A cup: a U made of 8 points needs 3 pieces.
        let cup = [
            [-30.0, -20.0],
            [30.0, -20.0],
            [30.0, 20.0],
            [20.0, 20.0],
            [20.0, -10.0],
            [-20.0, -10.0],
            [-20.0, 20.0],
            [-30.0, 20.0],
        ];
        assert_eq!(check_pieces(&cup).len(), 3);
        // Collinear and repeated points are dropped.
        let square = [
            [0.0, 0.0],
            [5.0, 0.0],
            [10.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
        ];
        let pieces = check_pieces(&square);
        assert_eq!((pieces.len(), pieces[0].len()), (1, 4));
    }

    #[test]
    fn errors() {
        assert_eq!(
            convex_pieces(&[[0.0, 0.0], [1.0, 1.0]]),
            Err(OutlineError::TooFewPoints)
        );
        assert_eq!(
            convex_pieces(&[[0.0, 0.0], [0.001, 0.0], [0.0, 0.001]]),
            Err(OutlineError::TooFewPoints)
        );
        assert_eq!(
            convex_pieces(&[[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]]),
            Err(OutlineError::ZeroArea)
        );
        assert_eq!(
            convex_pieces(&[[0.0, 0.0], [10.0, 0.0], [10.0, 0.05]]),
            Err(OutlineError::ZeroArea)
        );
        let bow = [[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]];
        assert_eq!(
            convex_pieces(&bow),
            Err(OutlineError::Crosses {
                at: [5.0, 5.0],
                edges: (0, 2)
            })
        );
        // A point touching another edge counts as crossing.
        let touch = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [5.0, 0.0],
            [0.0, 10.0],
        ];
        assert!(matches!(
            convex_pieces(&touch),
            Err(OutlineError::Crosses { .. })
        ));
    }

    #[test]
    fn random_star_polygons() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for case in 0..60 {
            let n = 5 + (rng.next() * if case % 10 == 0 { 995.0 } else { 60.0 }) as usize;
            let outline: Vec<P> = (0..n)
                .map(|i| {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    let r = 20.0 + rng.next() * 80.0;
                    [r * a.cos(), r * a.sin()]
                })
                .collect();
            let outline: Vec<P> = if case % 2 == 0 {
                outline
            } else {
                outline.into_iter().rev().collect()
            };
            check_pieces(&outline);
        }
    }

    /// A random "pixel staircase": the outline of a random height field of columns.
    #[test]
    fn random_staircases_and_combs() {
        let mut rng = Rng(12345);
        for case in 0..40 {
            let cols = 3 + (rng.next() * if case % 8 == 0 { 240.0 } else { 30.0 }) as usize;
            let mut outline = vec![[cols as f64, 0.0], [0.0, 0.0]];
            let mut last = None;
            for c in 0..cols {
                let h = if case % 3 == 0 {
                    // a comb: every other column is high
                    if c % 2 == 0 { 40.0 } else { 2.0 }
                } else {
                    (1.0 + rng.next() * 30.0).floor()
                };
                if last != Some(h) {
                    outline.push([c as f64, h]);
                    outline.push([c as f64 + 1.0, h]);
                } else if let Some(p) = outline.last_mut() {
                    p[0] = c as f64 + 1.0;
                }
                last = Some(h);
            }
            check_pieces(&outline);
        }
    }

    #[test]
    fn spiral() {
        // A thick spiral of 400 points: many reflex corners.
        let mut outer = Vec::new();
        let mut inner = Vec::new();
        let turns = 3.0;
        let n = 200;
        for i in 0..n {
            let t = i as f64 / n as f64;
            let a = t * turns * std::f64::consts::TAU;
            let r = 10.0 + t * 60.0;
            outer.push([(r + 6.0) * a.cos(), (r + 6.0) * a.sin()]);
            inner.push([r * a.cos(), r * a.sin()]);
        }
        inner.reverse();
        outer.extend(inner);
        check_pieces(&outer);
    }

    #[test]
    fn thousand_points_are_fast() {
        let mut rng = Rng(7);
        let outline: Vec<P> = (0..1000)
            .map(|i| {
                let a = i as f64 / 1000.0 * std::f64::consts::TAU;
                let r = 50.0 + rng.next() * 50.0;
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let start = std::time::Instant::now();
        let pieces = convex_pieces(&outline).unwrap();
        let took = start.elapsed();
        assert!(!pieces.is_empty());
        // Generous for debug builds; release is far below 50 ms.
        assert!(took.as_secs_f64() < 5.0, "{took:?}");
    }
}
