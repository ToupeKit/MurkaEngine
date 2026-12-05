//! M14.1 tester: `.mcol` round trips and hostile input, convex split properties, tracing.
//! (Physics and language tests of M14.1 are in `m141_tester_game.rs`.)

use murka_core::collision::decompose::{OutlineError, check_outline, convex_pieces, signed_area2};
use murka_core::collision::mcol::{format_number, parse_mcol, write_mcol};
use murka_core::collision::trace::{MAX_TRACE_SIDE, TraceError, trace_picture};
use murka_core::collision::{CollisionDoc, ShapeDesc, ShapeKind, build};
use murka_core::texture::Image;
use murka_lang::SourceId;

type P = [f64; 2];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    fn int(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

// ---------- geometry helpers ----------

fn area(p: &[P]) -> f64 {
    signed_area2(p) / 2.0
}

fn is_convex(p: &[P]) -> bool {
    let n = p.len();
    for i in 0..n {
        let (a, b, c) = (p[i], p[(i + 1) % n], p[(i + 2) % n]);
        let cr = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        // allow a tiny negative for huge coordinates
        let scale = ((b[0] - a[0]).hypot(b[1] - a[1])) * ((c[0] - b[0]).hypot(c[1] - b[1]));
        if cr < -1e-9 * scale {
            return false;
        }
    }
    true
}

/// Clip convex `subject` (ccw) by convex `clip` (ccw): area of the intersection.
fn overlap_area(subject: &[P], clip: &[P]) -> f64 {
    let mut out: Vec<P> = subject.to_vec();
    let n = clip.len();
    for i in 0..n {
        let (a, b) = (clip[i], clip[(i + 1) % n]);
        let inside = |p: P| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= 0.0;
        let inter = |p: P, q: P| {
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            let den = dx * ey - dy * ex;
            let t = ((a[0] - p[0]) * ey - (a[1] - p[1]) * ex) / den;
            [p[0] + t * dx, p[1] + t * dy]
        };
        let input = out;
        out = Vec::new();
        if input.is_empty() {
            break;
        }
        let m = input.len();
        for j in 0..m {
            let (p, q) = (input[j], input[(j + 1) % m]);
            match (inside(p), inside(q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(inter(p, q)),
                (false, true) => {
                    out.push(inter(p, q));
                    out.push(q);
                }
                _ => {}
            }
        }
    }
    if out.len() < 3 { 0.0 } else { area(&out).abs() }
}

fn star(r: &mut Rng, n: usize, rmin: f64, rmax: f64, scale: f64) -> Vec<P> {
    let mut angles: Vec<f64> = (0..n)
        .map(|_| r.range(0.0, std::f64::consts::TAU))
        .collect();
    angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    angles
        .iter()
        .map(|a| {
            let rad = r.range(rmin, rmax) * scale;
            [rad * a.cos(), rad * a.sin()]
        })
        .collect()
}

/// Checks all properties of a split; returns Err(text) on violation.
fn check_split(outline: &[P]) -> Result<(), String> {
    let r1 = convex_pieces(outline);
    let r2 = convex_pieces(outline);
    if r1 != r2 {
        return Err("not deterministic".into());
    }
    let pieces = match r1 {
        Ok(p) => p,
        Err(_) => return Ok(()),
    };
    let clean = check_outline(outline).map_err(|e| format!("pieces but check_outline {e:?}"))?;
    let total = area(&clean);
    if total <= 0.0 {
        return Err("outline not ccw after check".into());
    }
    let mut sum = 0.0;
    for p in &pieces {
        if p.len() < 3 || p.len() > 8 {
            return Err(format!("piece with {} corners", p.len()));
        }
        if !is_convex(p) {
            return Err(format!("piece not convex {p:?}"));
        }
        let a = area(p);
        if a <= 0.0 {
            return Err(format!("piece not ccw / zero area {a} {p:?}"));
        }
        sum += a;
    }
    if (sum - total).abs() > 1e-6 * total.max(1.0) {
        return Err(format!("area sum {sum} != {total}"));
    }
    for i in 0..pieces.len() {
        for j in i + 1..pieces.len() {
            let o = overlap_area(&pieces[i], &pieces[j]);
            if o > 1e-6 * total.max(1.0) {
                return Err(format!("pieces {i},{j} overlap by {o}"));
            }
        }
    }
    Ok(())
}

#[test]
fn split_random_star_polygons() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    for case in 0..400 {
        let n = 3 + r.int(60);
        let poly = star(&mut r, n, 0.1, 1.0, 100.0);
        if let Err(e) = check_split(&poly) {
            panic!("case {case} n={n}: {e}\n{poly:?}");
        }
    }
}

#[test]
fn split_clockwise_and_rotated_start() {
    let mut r = Rng(77);
    for case in 0..100 {
        let n = 4 + r.int(30);
        let mut poly = star(&mut r, n, 0.2, 1.0, 50.0);
        if case % 2 == 0 {
            poly.reverse();
        }
        let k = r.int(poly.len());
        poly.rotate_left(k);
        if let Err(e) = check_split(&poly) {
            panic!("case {case}: {e}\n{poly:?}");
        }
    }
}

#[test]
fn split_combs_and_spirals() {
    // comb with k teeth
    for k in 1..40 {
        let mut p: Vec<P> = vec![[0.0, 0.0]];
        for i in 0..k {
            let x = i as f64 * 20.0;
            p.push([x, 0.0]);
            p.push([x, 50.0]);
            p.push([x + 10.0, 50.0]);
            p.push([x + 10.0, 10.0]);
            p.push([x + 20.0, 10.0]);
        }
        let end = k as f64 * 20.0;
        p = vec![[0.0, 0.0], [end, 0.0]];
        for i in (0..k).rev() {
            let x = i as f64 * 20.0;
            p.push([x + 20.0, 50.0]);
            p.push([x + 10.0, 50.0]);
            p.push([x + 10.0, 10.0]);
            p.push([x, 10.0]);
        }
        // last point must close at (0,10)->(0,0)
        if let Err(e) = check_split(&p) {
            panic!("comb {k}: {e}");
        }
    }
    // spiral band (thick polyline spiral)
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for i in 0..60 {
        let t = i as f64 * 0.25;
        let rad = 10.0 + t * 8.0;
        outer.push([rad * t.cos(), rad * t.sin()]);
        let rad2 = rad + 5.0;
        inner.push([rad2 * t.cos(), rad2 * t.sin()]);
    }
    inner.reverse();
    outer.extend(inner);
    if let Err(e) = check_split(&outer) {
        panic!("spiral: {e}");
    }
}

#[test]
fn split_collinear_and_duplicate_points() {
    let mut r = Rng(5);
    for case in 0..200 {
        let n = 4 + r.int(12);
        let base = star(&mut r, n, 0.3, 1.0, 100.0);
        let mut poly = Vec::new();
        for i in 0..base.len() {
            let a = base[i];
            let b = base[(i + 1) % base.len()];
            poly.push(a);
            if r.int(3) == 0 {
                poly.push(a); // duplicate
            }
            if r.int(2) == 0 {
                let t = r.range(0.1, 0.9);
                poly.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        if let Err(e) = check_split(&poly) {
            panic!("case {case}: {e}\n{poly:?}");
        }
    }
}

#[test]
fn split_tiny_and_huge() {
    let mut r = Rng(99);
    for &scale in &[1e-3, 0.5, 1e3, 5e4, 1e5] {
        for _ in 0..30 {
            let n = 3 + r.int(20);
            let poly = star(&mut r, n, 0.2, 1.0, scale);
            // must not panic
            let _ = convex_pieces(&poly);
            if scale >= 1.0 {
                if let Err(e) = check_split(&poly) {
                    panic!("scale {scale}: {e}\n{poly:?}");
                }
            }
        }
    }
}

#[test]
fn split_degenerate_inputs() {
    assert_eq!(convex_pieces(&[]), Err(OutlineError::TooFewPoints));
    assert_eq!(
        convex_pieces(&[[0.0, 0.0]]),
        Err(OutlineError::TooFewPoints)
    );
    assert_eq!(
        convex_pieces(&[[0.0, 0.0], [1.0, 1.0]]),
        Err(OutlineError::TooFewPoints)
    );
    assert_eq!(
        convex_pieces(&[[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]),
        Err(OutlineError::TooFewPoints)
    );
    assert_eq!(
        convex_pieces(&[[0.0, 0.0], [5.0, 5.0], [10.0, 10.0]]),
        Err(OutlineError::ZeroArea)
    );
    // bow tie
    assert!(matches!(
        convex_pieces(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]),
        Err(OutlineError::Crosses { .. })
    ));
    // NaN / inf must not panic
    let _ = convex_pieces(&[[f64::NAN, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    let _ = convex_pieces(&[[f64::INFINITY, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    let _ = convex_pieces(&[[0.0, 0.0], [1e300, 0.0], [0.0, 1e300]]);
}

#[test]
fn split_near_self_crossing_never_panics() {
    let mut r = Rng(31337);
    for _ in 0..500 {
        // random polygon (not star-shaped): usually self-crossing, sometimes touching
        let n = 3 + r.int(10);
        let poly: Vec<P> = (0..n)
            .map(|_| [r.range(-50.0, 50.0).round(), r.range(-50.0, 50.0).round()])
            .collect();
        if let Err(e) = check_split(&poly) {
            panic!("{e}\n{poly:?}");
        }
    }
    // an edge that touches a vertex of another edge (T-junction)
    let t = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [5.0, 0.0],
        [0.0, 10.0],
    ];
    let _ = convex_pieces(&t);
    // nearly touching: gap 1e-9
    let near = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [5.0, 1e-9],
        [0.0, 10.0],
    ];
    let _ = check_split(&near);
}

#[test]
fn split_grid_aligned_random_polyominoes() {
    // outlines with many collinear/axis-aligned edges: boundary of random blob on a grid
    let mut r = Rng(2024);
    for case in 0..50 {
        // simple L / staircase shapes
        let steps = 2 + r.int(10);
        let mut p = vec![[0.0, 0.0]];
        let mut x = 0.0;
        let mut y = 0.0;
        for _ in 0..steps {
            x += 8.0 * (1 + r.int(3)) as f64;
            p.push([x, y]);
            y += 8.0 * (1 + r.int(3)) as f64;
            p.push([x, y]);
        }
        p.push([0.0, y]);
        if let Err(e) = check_split(&p) {
            panic!("case {case}: {e}\n{p:?}");
        }
    }
}

// ---------- .mcol ----------

fn parse(text: &str) -> Result<CollisionDoc, Vec<String>> {
    parse_mcol(SourceId(0), text)
        .map(|r| r.doc)
        .map_err(|e| e.into_iter().map(|d| d.message).collect())
}

fn sample_doc() -> CollisionDoc {
    let mut d = CollisionDoc::new(None, [64.0, 48.0]);
    d.shapes.push(ShapeDesc::new(ShapeKind::Polygon {
        points: vec![[-10.0, -10.0], [10.5, -10.0], [0.25, 12.13]],
    }));
    d.shapes.push(ShapeDesc::new(ShapeKind::Rect {
        center: [1.0, 2.0],
        size: [3.0, 4.0],
        rotation: 30.0,
    }));
    d.shapes.push(ShapeDesc::new(ShapeKind::Circle {
        center: [-1.5, 2.0],
        radius: 7.0,
    }));
    d.shapes.push(ShapeDesc::new(ShapeKind::Capsule {
        center: [0.0, 0.0],
        size: [10.0, 30.0],
        rotation: -45.0,
    }));
    d
}

#[test]
fn mcol_round_trip() {
    let d = sample_doc();
    let text = write_mcol(&d);
    let back = parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert_eq!(back, d, "{text}");
    // writing is canonical
    assert_eq!(write_mcol(&back), text);
}

#[test]
fn mcol_round_trip_with_picture_and_extra_keys() {
    let text = "mcol 1\npicture = res(\"pictures/cat.png\")\nsize = [10, 10]\nfoo = 5\nshapes = [{circle: [0, 0, 3], note: \"hi\"}]\n";
    let r = parse_mcol(SourceId(0), text).unwrap();
    assert!(!r.warnings.is_empty(), "unknown key should warn");
    let out = write_mcol(&r.doc);
    assert!(out.contains("foo"), "extra key lost: {out}");
    assert!(out.contains("note"), "extra shape key lost: {out}");
    let again = parse_mcol(SourceId(0), &out).unwrap();
    assert_eq!(again.doc, r.doc);
}

#[test]
fn mcol_numbers_round_trip() {
    for &v in &[
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        1.0 / 3.0,
        1e-7,
        12345.678,
        99999.9,
        -100000.0,
        0.5,
        2.5e-5,
    ] {
        let s = format_number(v);
        let doc_text = format!("mcol 1\nsize = [10, 10]\nshapes = [{{circle: [{s}, 0, 1]}}]\n");
        let d = parse(&doc_text).unwrap_or_else(|e| panic!("{v} -> {s}: {e:?}"));
        if let ShapeKind::Circle { center, .. } = &d.shapes[0].kind {
            assert!(
                (center[0] - v).abs() <= 0.005 + 1e-9 * v.abs(),
                "{v} -> {s} -> {}",
                center[0]
            );
        }
    }
    // never exponent notation / NaN in output
    for &v in &[1e-30, 1e20, 12345678.9, f64::MIN_POSITIVE] {
        let s = format_number(v);
        assert!(
            !s.contains("e") && !s.contains("NaN") && !s.contains("inf"),
            "{v} -> {s}"
        );
    }
}

#[test]
fn mcol_hostile_input_never_panics_and_has_messages() {
    let cases: Vec<String> = vec![
        "".into(),
        "mcol".into(),
        "mcol 1".into(),
        "mcol 99\n".into(),
        "mcol 0\n".into(),
        "mcol -1\n".into(),
        "mcol 1\nsize = 5\n".into(),
        "mcol 1\nsize = [0, 10]\nshapes = []\n".into(),
        "mcol 1\nsize = [-4, 10]\nshapes = []\n".into(),
        "mcol 1\nsize = [1e999, 10]\nshapes = []\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = 5\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [5]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: []}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [0, 0, -1]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [0, 0, 0]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [0, 0, 1e9]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [\"a\", 0, 1]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{polygon: [[0,0]]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{polygon: [[0,0],[1]]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{polygon: [[0,0],[1,1],[1,0]], circle: [0,0,1]}]\n"
            .into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{rect: [0, 0, 0, 0, 0]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{rect: [0, 0, 10, 10, 0, 0]}]\n".into(),
        "mcol 1\nsize = [10, 10]\nsize = [10, 10]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [0,0,1]\n".into(),
        "mcol 1\nsize = [10, 10]\nshapes = [{circle: [0,0,1]}}]\n".into(),
        "mcol 1\n\"\n".into(),
        "mcol 1\nsize = [10,10]\nshapes = [{circle: [0,0,1],}]\n".into(),
        "mcol 1\nsize = [10,10]\npicture = 5\n".into(),
        "mcol 1\nsize = [10,10]\npicture = res(\"../../etc/passwd\")\n".into(),
        "\u{feff}mcol 1\nsize = [10,10]\nshapes = []\n".into(),
        "mcol 1\r\nsize = [10,10]\r\nshapes = []\r\n".into(),
        "mcol 1\nsize = [10,10]\nshapes = [{circle: [0,0,1]}]".into(), // no final newline
        "\0\0\0".into(),
        "mcol 1\nsize = [10,10]\nshapes = [{circle: [0,0,1]}, ".repeat(2000),
        "mcol 1\nsize = ".to_string() + &"[".repeat(5000),
        "mcol 1\nsize = [10,10]\nshapes = [".to_string()
            + &"{circle: [0,0,1]},".repeat(300)
            + "]\n",
        "mcol 1\nsize = [10,10]\nшейпы = [{круг: [0,0,1]}]\n".into(),
    ];
    for (i, c) in cases.iter().enumerate() {
        let r = std::panic::catch_unwind(|| {
            let r = parse_mcol(SourceId(0), c);
            if let Ok(r) = &r {
                let _ = build(&r.doc);
                let _ = write_mcol(&r.doc);
            }
            r.map(|_| ()).map_err(|e| {
                e.into_iter()
                    .map(|d| (d.message, d.loc.line))
                    .collect::<Vec<_>>()
            })
        });
        let r = r.unwrap_or_else(|_| panic!("PANIC on case {i}: {:?}", &c[..c.len().min(80)]));
        if let Err(errs) = r {
            for (m, _) in errs {
                assert!(!m.trim().is_empty(), "empty message case {i}");
            }
        }
    }
}

#[test]
fn mcol_errors_name_the_line() {
    let text =
        "mcol 1\nsize = [10, 10]\nshapes = [\n  {circle: [0, 0, 1]},\n  {circle: [0, 0, -3]},\n]\n";
    let errs = parse_mcol(SourceId(0), text).err();
    let errs = match errs {
        Some(e) => e,
        None => {
            // negative radius may be a build problem instead
            let doc = parse(text).unwrap();
            let (_, problems) = build(&doc);
            assert!(
                problems.iter().any(|p| p.error && p.shape == 1),
                "{problems:?}"
            );
            return;
        }
    };
    assert!(errs.iter().any(|d| d.loc.line == 5), "{errs:?}");
}

#[test]
fn mcol_polygon_limits() {
    let pts: Vec<String> = (0..1001).map(|i| format!("[{}, {}]", i, i % 7)).collect();
    let text = format!(
        "mcol 1\nsize = [2000, 10]\nshapes = [{{polygon: [{}]}}]\n",
        pts.join(", ")
    );
    match parse(&text) {
        Err(e) => assert!(e.iter().any(|m| m.contains("1000")), "{e:?}"),
        Ok(d) => {
            let (_, p) = build(&d);
            assert!(p.iter().any(|p| p.error), "1001 points accepted");
        }
    }
    let shapes: Vec<String> = (0..257)
        .map(|_| "{circle: [0, 0, 1]}".to_string())
        .collect();
    let text = format!(
        "mcol 1\nsize = [10, 10]\nshapes = [{}]\n",
        shapes.join(", ")
    );
    match parse(&text) {
        Err(e) => assert!(e.iter().any(|m| m.contains("256")), "{e:?}"),
        Ok(_) => panic!("257 shapes accepted"),
    }
}

#[test]
fn mcol_many_pieces_guard() {
    // comb with 300 teeth would exceed 512 pieces? ensure build stays bounded and has no panic
    let mut p: Vec<P> = vec![[0.0, 0.0], [6000.0, 0.0]];
    for i in (0..300).rev() {
        let x = i as f64 * 20.0;
        p.push([x + 20.0, 50.0]);
        p.push([x + 10.0, 50.0]);
        p.push([x + 10.0, 10.0]);
        p.push([x, 10.0]);
    }
    let mut d = CollisionDoc::new(None, [6000.0, 100.0]);
    d.shapes
        .push(ShapeDesc::new(ShapeKind::Polygon { points: p }));
    let (set, problems) = build(&d);
    assert!(set.pieces.len() <= 512 + 8, "{}", set.pieces.len());
    let _ = problems;
}

// ---------- tracing ----------

fn image(w: u32, h: u32, mut f: impl FnMut(u32, u32) -> u8) -> Image {
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            pixels.extend_from_slice(&[255, 255, 255, f(x, y)]);
        }
    }
    Image {
        width: w,
        height: h,
        pixels,
    }
}

fn bbox(o: &[P]) -> (f64, f64, f64, f64) {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in o {
        b.0 = b.0.min(p[0]);
        b.1 = b.1.min(p[1]);
        b.2 = b.2.max(p[0]);
        b.3 = b.3.max(p[1]);
    }
    b
}

#[test]
fn trace_opaque_rect_is_the_picture_box() {
    for &(w, h) in &[
        (1u32, 1u32),
        (2, 2),
        (3, 5),
        (7, 1),
        (1, 9),
        (63, 31),
        (64, 48),
    ] {
        let img = image(w, h, |_, _| 255);
        let o = trace_picture(&img, 50).unwrap_or_else(|e| panic!("{w}x{h}: {e}"));
        assert_eq!(o.len(), 1, "{w}x{h}");
        let b = bbox(&o[0]);
        let (hw, hh) = (w as f64 / 2.0, h as f64 / 2.0);
        assert!(
            (b.0 + hw).abs() < 1e-6 && (b.2 - hw).abs() < 1e-6,
            "{w}x{h} {b:?}"
        );
        assert!(
            (b.1 + hh).abs() < 1e-6 && (b.3 - hh).abs() < 1e-6,
            "{w}x{h} {b:?}"
        );
        let a = area(&o[0]).abs();
        assert!((a - (w * h) as f64).abs() < 1e-6, "{w}x{h} area {a}");
    }
}

#[test]
fn trace_transparent_picture_errors() {
    let img = image(10, 10, |_, _| 0);
    assert_eq!(trace_picture(&img, 50), Err(TraceError::NoOpaquePixels));
    // alpha just below the threshold
    let img = image(10, 10, |_, _| 127);
    let r = trace_picture(&img, 50);
    assert!(r.is_err() || !r.unwrap().is_empty());
    let img = image(10, 10, |_, _| 128);
    assert!(trace_picture(&img, 50).is_ok());
}

#[test]
fn trace_holes_are_filled() {
    // ring: 20x20 with 8x8 hole
    let img = image(20, 20, |x, y| {
        if (6..14).contains(&x) && (6..14).contains(&y) {
            0
        } else {
            255
        }
    });
    let o = trace_picture(&img, 50).unwrap();
    assert_eq!(o.len(), 1, "hole should not become an outline: {o:?}");
    assert!((area(&o[0]).abs() - 400.0).abs() < 1.0);
}

#[test]
fn trace_stray_pixels_and_lines() {
    // big block plus a stray pixel far away
    let img = image(40, 40, |x, y| {
        if x < 20 && y < 20 || (x == 35 && y == 35) {
            255
        } else {
            0
        }
    });
    let o = trace_picture(&img, 50).unwrap();
    assert!(!o.is_empty());
    // main island present
    assert!(o.iter().any(|c| area(c).abs() > 300.0));
    // 1 px wide horizontal and vertical lines (zero-area outlines must not break)
    let img = image(30, 30, |x, y| if y == 10 || x == 5 { 255 } else { 0 });
    let r = trace_picture(&img, 50).unwrap();
    for c in &r {
        let _ = convex_pieces(c); // must not panic
    }
    let img = image(30, 1, |_, _| 255);
    let r = trace_picture(&img, 50).unwrap();
    assert_eq!(r.len(), 1);
    // diagonal line, 1 px
    let img = image(30, 30, |x, y| if x == y { 255 } else { 0 });
    let r = trace_picture(&img, 50).unwrap();
    for c in &r {
        let _ = convex_pieces(c);
    }
}

#[test]
fn trace_checkerboard_noise_is_bounded() {
    let img = image(200, 200, |x, y| if (x + y) % 2 == 0 { 255 } else { 0 });
    let r = trace_picture(&img, 50).unwrap();
    assert!(r.len() <= 16, "islands {}", r.len());
    for c in &r {
        assert!(c.len() <= 100, "points {}", c.len());
    }
    let mut rng = Rng(8);
    let img = image(128, 128, |_, _| if rng.int(2) == 0 { 255 } else { 0 });
    let r = trace_picture(&img, 100).unwrap();
    for c in &r {
        assert!(c.len() <= 100);
        let _ = convex_pieces(c);
    }
}

#[test]
fn trace_circle_blob_all_details() {
    let img = image(64, 64, |x, y| {
        let (dx, dy) = (x as f64 - 31.5, y as f64 - 31.5);
        if dx * dx + dy * dy < 28.0 * 28.0 {
            255
        } else {
            0
        }
    });
    for detail in [0u8, 1, 50, 99, 100, 255] {
        let r = trace_picture(&img, detail).unwrap_or_else(|e| panic!("detail {detail}: {e}"));
        assert_eq!(r.len(), 1);
        for c in &r {
            let pieces = convex_pieces(c).unwrap_or_else(|e| panic!("detail {detail}: {e:?}"));
            for p in pieces {
                assert!(p.len() <= 8);
            }
        }
    }
}

#[test]
fn trace_size_cap() {
    let img = Image {
        width: MAX_TRACE_SIDE + 1,
        height: 1,
        pixels: vec![255; (MAX_TRACE_SIDE as usize + 1) * 4],
    };
    assert!(matches!(
        trace_picture(&img, 50),
        Err(TraceError::TooBig { .. })
    ));
    let img = Image {
        width: 1,
        height: MAX_TRACE_SIDE + 1,
        pixels: vec![255; (MAX_TRACE_SIDE as usize + 1) * 4],
    };
    assert!(matches!(
        trace_picture(&img, 50),
        Err(TraceError::TooBig { .. })
    ));
    // exactly at the cap: 4096x1 opaque
    let img = image(MAX_TRACE_SIDE, 1, |_, _| 255);
    assert!(trace_picture(&img, 50).is_ok());
}

#[test]
fn trace_degenerate_images_do_not_panic() {
    let r = std::panic::catch_unwind(|| {
        let img = Image {
            width: 0,
            height: 0,
            pixels: vec![],
        };
        let _ = trace_picture(&img, 50);
        let img = Image {
            width: 5,
            height: 5,
            pixels: vec![255; 10],
        }; // too short buffer
        let _ = trace_picture(&img, 50);
    });
    assert!(r.is_ok(), "panic on degenerate image");
}

#[test]
fn trace_islands_with_big_picture_is_fast_enough() {
    // 2048x2048 with ring and noise: just must finish
    let img = image(2048, 2048, |x, y| {
        let (dx, dy) = (x as f64 - 1024.0, y as f64 - 1024.0);
        let d = (dx * dx + dy * dy).sqrt();
        if d < 900.0 && d > 300.0 { 255 } else { 0 }
    });
    let r = trace_picture(&img, 50).unwrap();
    assert_eq!(r.len(), 1);
}

#[test]
fn trace_big_noise_finishes_and_stays_bounded() {
    let mut rng = Rng(4242);
    let img = image(1024, 1024, |_, _| if rng.int(2) == 0 { 255 } else { 0 });
    let t = std::time::Instant::now();
    let r = trace_picture(&img, 50).unwrap();
    let el = t.elapsed();
    assert!(el.as_secs_f64() < 10.0, "took {el:?}");
    assert!(r.len() <= 16);
    for c in &r {
        assert!(c.len() <= 100);
        let _ = convex_pieces(c);
    }
}

#[test]
fn trace_max_size_ring_is_fast_enough() {
    let img = image(4096, 4096, |x, y| {
        let (dx, dy) = (x as f64 - 2048.0, y as f64 - 2048.0);
        let d = dx * dx + dy * dy;
        if d < 2000.0 * 2000.0 && d > 1000.0 * 1000.0 {
            255
        } else {
            0
        }
    });
    let t = std::time::Instant::now();
    let r = trace_picture(&img, 50).unwrap();
    assert!(t.elapsed().as_secs_f64() < 10.0, "took {:?}", t.elapsed());
    assert_eq!(r.len(), 1);
    let pieces = convex_pieces(&r[0]).unwrap();
    assert!(pieces.len() <= 512);
}

#[test]
fn trace_single_pixel_and_two_pixel_pictures() {
    for (w, h, f) in [(1u32, 1u32, 255u8), (2, 1, 255), (1, 2, 255)] {
        let img = image(w, h, |_, _| f);
        let r = trace_picture(&img, 50).unwrap();
        // 1-px area is 1 > MIN_AREA 0.5: a body must exist or the fallback applies cleanly
        for c in &r {
            let _ = convex_pieces(c);
        }
    }
    // an L of 3 pixels
    let img = image(2, 2, |x, y| if x == 0 || y == 1 { 255 } else { 0 });
    let r = trace_picture(&img, 50).unwrap();
    assert_eq!(r.len(), 1);
    assert!((area(&r[0]).abs() - 3.0).abs() < 1.5, "{:?}", r[0]);
}
