//! Tester M6: textures, shapes, camera, stretch modes, GL vs GLES, errors, all through
//! `murka run --screenshot`. Without OpenGL (exit 3) the tests skip themselves.
//!
//! Pictures are 100×100 by default: world (x, y) is column `x + 50`, row `50 - y`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/tester_m6_tex")
}

const HEAD: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";
const HEAD_NO_SCENES: &str =
    "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n";
const KEEP_100: &str =
    "display = {width: 100, height: 100, stretch: \"keep\", orientation: \"portrait\"}\n";

/// A project with `main.murka`, extra manifest lines and copies of the texture fixtures.
fn project(name: &str, script: &str, manifest_extra: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m6t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(fixtures()).unwrap() {
        let f = f.unwrap().path();
        std::fs::copy(&f, dir.join(f.file_name().unwrap())).unwrap();
    }
    let display = if manifest_extra.contains("display") {
        ""
    } else {
        KEEP_100
    };
    std::fs::write(
        dir.join("project.mproj"),
        format!(
            "{}{display}{manifest_extra}",
            if manifest_extra.contains("scenes =") {
                HEAD_NO_SCENES
            } else {
                HEAD
            }
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    dir
}

struct Shot {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Shot {
    fn at(&self, col: u32, row: u32) -> [u8; 4] {
        assert!(
            col < self.width && row < self.height,
            "({col}, {row}) is outside"
        );
        let i = ((row * self.width + col) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
    fn world(&self, x: i32, y: i32) -> [u8; 4] {
        self.at((x + 50) as u32, (50 - y) as u32)
    }
}

#[track_caller]
fn near_tol(got: [u8; 4], want: [u8; 4], tol: u8) {
    let close = got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= tol);
    assert!(close, "got {got:?}, want {want:?} (tolerance {tol})");
}

#[track_caller]
fn near(got: [u8; 4], want: [u8; 4]) {
    near_tol(got, want, 3);
}

fn run(dir: &Path, extra: &[&str]) -> Output {
    let out_png = dir.join("shot.png");
    let _ = std::fs::remove_file(&out_png);
    murka()
        .arg("run")
        .args(extra)
        .arg("--screenshot")
        .arg(&out_png)
        .arg(dir)
        .output()
        .unwrap()
}

fn read_png(path: &Path) -> Shot {
    let bytes = std::fs::read(path).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Shot {
        width: info.width,
        height: info.height,
        pixels,
    }
}

/// Renders; `None` when there is no OpenGL. Asserts exit code 0.
fn shot(dir: &Path, extra: &[&str]) -> Option<Shot> {
    let out = run(dir, extra);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(3) {
        eprintln!("SKIPPED: no OpenGL: {stderr}");
        return None;
    }
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    Some(read_png(&dir.join("shot.png")))
}

/// Renders a project that must fail; returns (exit code, stderr). `None` without OpenGL.
fn shot_fails(dir: &Path, extra: &[&str]) -> Option<(Option<i32>, String)> {
    let out = run(dir, extra);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.code() == Some(3) && stderr.contains("OpenGL") {
        eprintln!("SKIPPED: no OpenGL: {stderr}");
        return None;
    }
    Some((out.status.code(), stderr))
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: &str = "rendering = {clearColor: \"#000000\"}\n";

/// A picture of the 8×8 fixture on a 80×80 object: quadrant colors are
/// top-left (0,0,128), top-right (255,0,128), bottom-left (0,255,128), bottom-right (255,255,128).
fn quadrants(file: &str, tol: u8) {
    let script = format!(
        "var o = create.Square(\"A\", 0, 0, 80, 80)\no.texture = load.texture(\"{file}\")\no.size = 80, 80\n"
    );
    let dir = project(&format!("q_{file}"), &script, CLEAR);
    let Some(s) = shot(&dir, &[]) else { return };
    near_tol(s.world(-20, 20), [0, 0, 128, 255], tol);
    near_tol(s.world(20, 20), [255, 0, 128, 255], tol);
    near_tol(s.world(-20, -20), [0, 255, 128, 255], tol);
    near_tol(s.world(20, -20), [255, 255, 128, 255], tol);
    near(s.world(-45, 0), BLACK);
}

#[test]
fn texture_rgba_png() {
    quadrants("rgba.png", 3);
}
#[test]
fn texture_rgb_png() {
    quadrants("rgb.png", 3);
}
#[test]
fn texture_16bit_png() {
    quadrants("rgb16.png", 3);
}
#[test]
fn texture_palette_png() {
    // PIL's palette quantization moves the blue a little.
    quadrants("pal.png", 30);
}
#[test]
fn texture_baseline_jpeg() {
    quadrants("base.jpg", 12);
}
#[test]
fn texture_progressive_jpeg() {
    quadrants("prog.jpg", 12);
}
#[test]
fn texture_png_data_with_jpg_extension() {
    quadrants("png_data.jpg", 3);
}
#[test]
fn texture_jpeg_data_with_png_extension() {
    quadrants("jpg_data.png", 22);
}

#[test]
fn texture_grayscale_png_and_jpeg() {
    for (file, tol) in [("gray.png", 4), ("grayj.jpg", 8)] {
        let script = format!(
            "var o = create.Square(\"A\", 0, 0, 80, 80)\no.texture = load.texture(\"{file}\")\no.size = 80, 80\n"
        );
        let dir = project(&format!("g_{file}"), &script, CLEAR);
        let Some(s) = shot(&dir, &[]) else { return };
        // PIL's luma of the quadrants: 15, 91, 164, 241.
        for (p, v) in [
            ((-20, 20), 15),
            ((20, 20), 91),
            ((-20, -20), 164),
            ((20, -20), 241),
        ] {
            near_tol(s.world(p.0, p.1), [v, v, v, 255], tol);
        }
    }
}

#[test]
fn texture_interlaced_png() {
    // Adam7 grayscale 8×8: left half black, right half white.
    let dir = project(
        "adam7",
        "var o = create.Square(\"A\", 0, 0, 80, 80)\no.texture = load.texture(\"adam7.png\")\no.size = 80, 80\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(-20, 20), BLACK);
    near(s.world(-20, -20), BLACK);
    near(s.world(20, 20), [255, 255, 255, 255]);
    near(s.world(20, -20), [255, 255, 255, 255]);
}

#[test]
fn texture_cmyk_jpeg_is_converted_or_rejected() {
    // BUG candidate: a CMYK JPEG decodes to garbage with transparent areas. Either a clear
    // error or approximately the right colors (0,0,128), (254,0,128), (0,254,128) is fine.
    let dir = project(
        "cmyk",
        "var o = create.Square(\"A\", 0, 0, 80, 80)\no.texture = load.texture(\"cmyk.jpg\")\no.size = 80, 80\n",
        CLEAR,
    );
    let out = run(&dir, &[]);
    if out.status.code() == Some(3) {
        return;
    }
    if out.status.code() != Some(0) {
        assert!(String::from_utf8_lossy(&out.stderr).contains("cmyk.jpg"));
        return;
    }
    let s = read_png(&dir.join("shot.png"));
    near_tol(s.world(-20, 20), [0, 0, 128, 255], 25);
    near_tol(s.world(20, 20), [254, 0, 128, 255], 25);
    near_tol(s.world(-20, -20), [0, 254, 128, 255], 25);
    near_tol(s.world(20, -20), [254, 254, 128, 255], 25);
}

#[test]
fn texture_one_pixel_fills_the_object() {
    let dir = project(
        "one",
        "var o = create.Square(\"A\", 0, 0, 40, 40)\no.texture = load.texture(\"one.png\")\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(0, 0), RED);
    near(s.world(17, 17), RED);
    near(s.world(25, 0), BLACK);
}

#[test]
fn texture_2048_square_is_allowed() {
    let dir = project(
        "max",
        "var o = create.Square(\"A\", 0, 0, 40, 40)\no.texture = load.texture(\"max.png\")\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(0, 0), GREEN);
}

#[test]
fn texture_default_size_is_the_picture_size() {
    // `create.Square` fixes the size; a plain GameObject takes the picture's 8×8.
    let dir = project(
        "defsize",
        "class One\n  texture = load.texture(\"one.png\")\nend\nclass Rgba\n  texture = load.texture(\"rgba.png\")\nend\n\
         var o = create.class.One(\"A\", 0, 0)\nprint(o.size)\n\
         var p = create.class.Rgba(\"B\", 30, 0)\nprint(p.size)\n\
         p.size = 20, 20\nprint(p.size)\np.size = nil\nprint(p.size)\n",
        CLEAR,
    );
    let out = run(&dir, &[]);
    if out.status.code() == Some(3) {
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        ["[1.0, 1.0]", "[8.0, 8.0]", "[20.0, 20.0]", "[8.0, 8.0]"],
        "{stdout}"
    );
}

#[test]
fn texture_errors_name_the_file_and_fail_the_run() {
    for (file, needle) in [
        ("huge.png", "2048"),
        ("over.png", "2048"),
        ("corrupt.png", "corrupt.png"),
        ("trunc.png", "trunc.png"),
        ("empty.png", "empty.png"),
        ("missing.png", "missing.png"),
    ] {
        let dir = project(
            &format!("err_{file}"),
            &format!(
                "var o = create.Square(\"A\", 0, 0, 10, 10)\no.texture = load.texture(\"{file}\")\n"
            ),
            "",
        );
        let out = run(&dir, &[]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(3) && stderr.contains("OpenGL") {
            return;
        }
        assert_eq!(out.status.code(), Some(1), "{file}: {stderr}");
        assert!(stderr.contains(needle), "{file}: {stderr}");
        assert!(stderr.contains("main.murka:2"), "{file}: {stderr}");
    }
}

#[test]
fn texture_no_dark_fringe_on_transparent_edges() {
    // fringe.png: left half transparent black, right half opaque white. White on a white
    // background must stay white everywhere when the filter is linear (premultiplied alpha).
    for filter in ["linear", "nearest"] {
        let dir = project(
            &format!("fringe_{filter}"),
            "var o = create.Square(\"A\", 0, 0, 80, 80)\no.texture = load.texture(\"fringe.png\")\no.size = 80, 80\n",
            &format!("rendering = {{clearColor: \"#ffffff\", defaultFilter: \"{filter}\"}}\n"),
        );
        let Some(s) = shot(&dir, &[]) else { return };
        for x in (-40..40).step_by(2) {
            near_tol(s.world(x, 0), [255, 255, 255, 255], 2);
        }
    }
}

#[test]
fn texture_same_picture_on_many_objects_and_changed_every_frame() {
    let dir = project(
        "many",
        "var t = load.texture(\"one.png\")\nvar u = load.texture(\"max.png\")\n\
         for i in range(50) do\n  var o = create.Square(f\"O{i}\", -40.5 + i, 0, 1, 40)\n  o.texture = t\nend\n\
         create.Square(\"S\", 0, -30, 20, 20)\n\
         var n = 0\nfunc update(dt)\n  n += 1\n  if n % 2 == 0 then\n    S.texture = u\n  else\n    S.texture = t\n  end\nend\n",
        CLEAR,
    );
    // Update 1 sets S to `t` (red), update 2 to `u` (green), and so on.
    let Some(a) = shot(&dir, &["--frames", "1"]) else {
        return;
    };
    near(a.world(0, 0), RED);
    near(a.world(0, -30), RED);
    let b = shot(&dir, &["--frames", "2"]).unwrap();
    near(b.world(0, -30), GREEN);
    let c = shot(&dir, &["--frames", "3"]).unwrap();
    near(c.world(0, -30), RED);
}

#[test]
fn texture_scale_and_rounding() {
    // texture.scale 2: the 8×8 red picture on a 20×20 object is drawn 40×40, not clipped.
    let dir = project(
        "texscale",
        "var o = create.Square(\"A\", 0, 0, 20, 20)\no.texture = load.texture(\"one.png\")\no.texture.scale = 2\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(15, 0), RED);
    near(s.world(25, 0), BLACK);
    // rounding grows with scale: a 20×20 object, rounding 10, scale 2 is a 40×40 circle.
    let dir = project(
        "roundscale",
        "var o = create.Square(\"A\", 0, 0, 20, 20)\no.color = 255, 0, 0\no.rounding = 10\no.scale = 2\n",
        CLEAR,
    );
    let s = shot(&dir, &[]).unwrap();
    near(s.world(0, 0), RED);
    near(s.world(17, 0), RED);
    near(s.world(17, 17), BLACK);
}

#[test]
fn shapes_edge_cases() {
    let dir = project(
        "shapes",
        "var a = create.Square(\"Huge\", -30, 30, 40, 20)\na.rounding = 1000\na.color = 255, 0, 0\n\
         var b = create.Square(\"Tiny\", 30, 30, 1, 1)\nb.color = 0, 255, 0\n\
         var c = create.Square(\"Z\", 0, -30, 20, 20)\nc.scale = 0\nc.color = 0, 0, 255\n\
         var d = create.Circle(\"Inv\", -30, -30, 10)\nd.alpha = 0\nd.color = 255, 255, 255\n\
         var e = create.Square(\"Full\", 30, -30, 10, 10)\ne.alpha = 100\ne.color = 0, 0, 255\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    // Pill: the middle is red, the box corner is not.
    near(s.world(-30, 30), RED);
    near(s.world(-47, 30), RED);
    near(s.world(-49, 39), BLACK);
    // 1 px object: its pixel is lit.
    let lit = [
        s.world(30, 30),
        s.world(29, 30),
        s.world(30, 29),
        s.world(29, 29),
    ];
    assert!(
        lit.iter().any(|p| p[1] > 100),
        "1 px square vanished: {lit:?}"
    );
    // scale 0 draws nothing; alpha 0 draws nothing.
    near(s.world(0, -30), BLACK);
    near(s.world(-30, -30), BLACK);
    near(s.world(30, -30), BLUE);
}

#[test]
fn negative_scale_does_not_crash_and_mirrors_or_vanishes() {
    let dir = project(
        "negscale",
        "var g = create.Square(\"N\", 0, 0, 40, 20)\ng.scale = -1\ng.color = 255, 0, 0\ng.rounding = 5\n",
        CLEAR,
    );
    let out = run(&dir, &[]);
    if out.status.code() == Some(3) {
        return;
    }
    // Either an error about the range, or a picture; never a crash.
    assert!(
        matches!(out.status.code(), Some(0) | Some(1)),
        "{:?}",
        out.status
    );
}

#[test]
fn draw_order_tree_order_and_fixed() {
    // Later objects are above; fixed above world; draw() of scene above world objects.
    let dir = project(
        "order",
        "var a = create.Square(\"A\", 0, 0, 40, 40)\na.color = 255, 0, 0\n\
         var b = create.Square(\"B\", 10, 0, 40, 40)\nb.color = 0, 255, 0\n\
         var f = create.Square(\"F\", -40, 40, 10, 10)\nf.color = 0, 0, 255\nf.fixed = true\n\
         var g = create.Square(\"G\", -40, 40, 10, 10)\ng.color = 255, 255, 0\n\
         func draw()\n  draw.rect(-5, 5, 10, 10, RGB(255, 255, 255))\nend\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(-15, -10), RED);
    near(s.world(25, -10), GREEN);
    near(s.world(15, -15), GREEN);
    // The scene's drawing is above all world objects.
    near(s.world(0, 0), [255, 255, 255, 255]);
    // Fixed F is above world G although created before it.
    near(s.world(-40, 40), BLUE);
}

#[test]
fn draw_rect_inside_class_func_draw_has_no_warning() {
    // Known bug: engine-api §6.6 says the callback name `draw` never hides the module, but
    // the compiler warns "'draw' here is the built-in draw, not the method Bar.draw".
    let dir = project(
        "drawwarn",
        "class Bar\n  func draw()\n    draw.rect(0, 0, 50, 10, RGB(255, 0, 0))\n  end\nend\ncreate.class.Bar(\"B\", 0, 0)\n",
        "",
    );
    let out = murka().arg("check").arg(&dir).output().unwrap();
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{all}");
    // The summary line always says "N warning(s)".
    assert!(all.contains("0 warning(s)"), "unexpected warning: {all}");
    assert!(!all.contains("warning:"), "unexpected warning: {all}");
}

#[test]
fn draw_rect_in_class_draws_at_object_order() {
    let dir = project(
        "classdraw2",
        "class Bar\n  func draw()\n    draw.rect(-10, 10, 20, 20, RGB(255, 0, 0))\n  end\nend\n\
         create.class.Bar(\"B\", 0, 0)\n\
         var top = create.Square(\"Top\", 8, -8, 10, 10)\ntop.color = 0, 255, 0\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    near(s.world(-5, 5), RED);
    // The next object covers the previous object's drawing.
    near(s.world(8, -8), GREEN);
}

#[test]
fn draw_outside_draw_is_an_error() {
    let dir = project(
        "drawbad",
        "func update(dt)\n  draw.rect(0, 0, 10, 10, RGB(1, 2, 3))\nend\n",
        "",
    );
    let Some((code, stderr)) = shot_fails(&dir, &["--frames", "2"]) else {
        return;
    };
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("draw.rect can only be used inside func draw()"),
        "{stderr}"
    );
}

#[test]
fn camera_follow_offset_zoom_limits() {
    // Follow: the object sits in the middle; fixed objects do not move.
    let dir = project(
        "camfollow",
        "var p = create.Square(\"P\", 200, 100, 10, 10)\np.color = 255, 0, 0\n\
         var m = create.Square(\"M\", 220, 100, 10, 10)\nm.color = 0, 255, 0\n\
         var f = create.Square(\"F\", -40, 40, 10, 10)\nf.color = 0, 0, 255\nf.fixed = true\n\
         camera.follow(\"P\")\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "2"]) else {
        return;
    };
    near(s.world(0, 0), RED);
    near(s.world(20, 0), GREEN);
    near(s.world(-40, 40), BLUE);
    // Offset: the object is shifted opposite to the offset.
    let dir = project(
        "camoffset",
        "var p = create.Square(\"P\", 200, 100, 10, 10)\np.color = 255, 0, 0\n\
         camera.follow(\"P\")\ncamera.offset = 0, -20\n",
        CLEAR,
    );
    let s = shot(&dir, &["--frames", "2"]).unwrap();
    // offset means the camera looks 20 lower than P, so P is 20 above the middle.
    near(s.world(0, 20), RED);
    // Zoom 2 around the middle.
    let dir = project(
        "camzoom",
        "var p = create.Square(\"P\", 10, 0, 10, 10)\np.color = 255, 0, 0\ncamera.zoom = 2\n",
        CLEAR,
    );
    let s = shot(&dir, &[]).unwrap();
    near(s.world(20, 0), RED);
    near(s.world(27, 7), RED);
    near(s.world(31, 0), BLACK);
}

#[test]
fn camera_follow_destroyed_object_keeps_position_and_does_not_crash() {
    let dir = project(
        "camdestroy",
        "var p = create.Square(\"P\", 30, 0, 10, 10)\np.color = 255, 0, 0\n\
         var q = create.Square(\"Q\", 60, 0, 10, 10)\nq.color = 0, 255, 0\n\
         camera.follow(\"P\")\nvar n = 0\n\
         func update(dt)\n  n += 1\n  if n == 2 then\n    destroy.object(P)\n  end\nend\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "5"]) else {
        return;
    };
    // The camera stays at x = 30: Q (60) is 30 right of the middle.
    near(s.world(30, 0), GREEN);
}

#[test]
fn camera_stop_reset_and_xy() {
    let dir = project(
        "camreset",
        "var p = create.Square(\"P\", 30, 0, 10, 10)\np.color = 255, 0, 0\n\
         camera.follow(\"P\")\ncamera.zoom = 3\ncamera.offset = 5, 5\ncamera.reset\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "3"]) else {
        return;
    };
    near(s.world(30, 0), RED);
    let dir = project(
        "camstop",
        "var p = create.Square(\"P\", 30, 0, 10, 10)\np.color = 255, 0, 0\n\
         camera.follow(\"P\")\nvar n = 0\nfunc update(dt)\n  n += 1\n  if n == 2 then\n    camera.stop\n  end\n  if n >= 2 then\n    P.x = 60\n  end\nend\n",
        CLEAR,
    );
    let s = shot(&dir, &["--frames", "4"]).unwrap();
    // The camera stopped at x = 30; P went to 60 -> 30 px right of the middle.
    near(s.world(30, 0), RED);
}

#[test]
fn camera_limits_smaller_than_screen_center_the_view() {
    let dir = project(
        "camlimit",
        "var p = create.Square(\"P\", 0, 0, 10, 10)\np.color = 255, 0, 0\n\
         camera.limit.left = 100\ncamera.limit.right = 120\ncamera.limit.bottom = -10\ncamera.limit.top = 10\n\
         var q = create.Square(\"Q\", 110, 0, 10, 10)\nq.color = 0, 255, 0\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    // The view is centered between the limits: Q (110) is in the middle.
    near(s.world(0, 0), GREEN);
}

#[test]
fn camera_smooth_follow_is_gradual() {
    let dir = project(
        "camsmooth",
        "var p = create.Square(\"P\", 40, 0, 4, 4)\np.color = 255, 0, 0\n\
         camera.smooth = 1\ncamera.follow(\"P\")\n",
        CLEAR,
    );
    // After 1 s the camera is ~95% (38) of the way; P is ~2 px from the middle.
    let Some(s) = shot(&dir, &["--frames", "60", "--dt", "0.0166667"]) else {
        return;
    };
    assert!(
        (0..=4).any(|dx| s.world(dx, 0) == RED || s.world(dx, 1) == RED) || s.world(1, 0)[0] > 200,
        "P not near the middle after 1 s: {:?}",
        s.world(2, 0)
    );
}

#[test]
fn stretch_modes_on_other_aspect_ratios() {
    let script = "var a = create.Square(\"E\", 0, 0, 100, 200)\na.color = 255, 0, 0\n\
         var b = create.Circle(\"D\", 0, 0, 20)\nb.color = 0, 255, 0\n";
    for (mode, size, corner_left) in [
        ("keep", "400x200", BLACK),
        ("expand", "400x200", [29, 29, 38, 255]),
        ("stretch", "400x200", RED),
        ("keep", "200x400", RED),
    ] {
        let dir = project(
            &format!("st_{mode}_{size}"),
            script,
            &format!(
                "display = {{width: 100, height: 200, stretch: \"{mode}\", orientation: \"portrait\"}}\n"
            ),
        );
        let Some(s) = shot(&dir, &["--size", size]) else {
            return;
        };
        assert_eq!(
            (s.width, s.height),
            if size == "400x200" {
                (400, 200)
            } else {
                (200, 400)
            }
        );
        near(s.at(s.width / 2, s.height / 2), GREEN);
        // keep letterboxes with black; expand shows the clear color; stretch fills.
        near(s.at(2, s.height / 2), corner_left);
    }
}

#[test]
fn screen_size_in_each_stretch_mode() {
    for (mode, size, want) in [
        ("keep", "400x200", "100 200"),
        ("stretch", "400x200", "100 200"),
        ("expand", "400x200", "400 200"),
        ("expand", "200x400", "100 200"),
        ("expand", "100x400", "100 400"),
    ] {
        let dir = project(
            &format!("sc_{mode}_{size}"),
            "func update(dt)\n  print(screen.width, screen.height)\nend\n",
            &format!(
                "display = {{width: 100, height: 200, stretch: \"{mode}\", orientation: \"portrait\"}}\n"
            ),
        );
        let out = run(&dir, &["--size", size, "--frames", "2"]);
        if out.status.code() == Some(3) {
            return;
        }
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let last = stdout.lines().last().unwrap_or("").replace(".0", "");
        assert_eq!(last, want, "{mode} {size}: {stdout}");
    }
}

#[test]
fn screen_size_is_known_in_ready_and_scene_script() {
    // BUG: the scene script and ready() run before the surface size is set, so they see
    // the design size even with `expand` on another aspect ratio.
    let dir = project(
        "sc_ready",
        "print(\"top\", screen.width)\nfunc ready()\n  print(\"ready\", screen.width)\nend\n",
        "display = {width: 100, height: 200, stretch: \"expand\", orientation: \"portrait\"}\n",
    );
    let out = run(&dir, &["--size", "400x200", "--frames", "1"]);
    if out.status.code() == Some(3) {
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).replace(".0", "");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        ["top 400", "ready 400"],
        "{stdout}"
    );
}

#[test]
fn gles_and_gl_give_the_same_image() {
    let dir = project(
        "gles",
        "var a = create.Square(\"A\", -20, 20, 40, 30)\na.color = 255, 0, 0\na.rounding = 8\na.rotation = 20\n\
         var b = create.Circle(\"B\", 20, -20, 25)\nb.color = 0, 200, 255\nb.alpha = 60\n\
         var t = create.Square(\"T\", 0, 0, 60, 60)\nt.texture = load.texture(\"rgba.png\")\nt.alpha = 70\nt.rounding = 12\n",
        "",
    );
    let Some(gl) = shot(&dir, &[]) else { return };
    let Some(es) = shot(&dir, &["--gles"]) else {
        return;
    };
    let diff = gl
        .pixels
        .iter()
        .zip(&es.pixels)
        .filter(|(a, b)| a.abs_diff(**b) > 6)
        .count();
    assert!(diff < 40, "{diff} channels differ between GL and GLES");
}

#[test]
fn script_error_mid_run_with_screenshot() {
    let dir = project(
        "midrun",
        "var n = 0\nfunc update(dt)\n  n += 1\n  if n == 3 then\n    var x = nil\n    print(x.y.z)\n  end\nend\n",
        "",
    );
    let Some((code, stderr)) = shot_fails(&dir, &["--frames", "10"]) else {
        return;
    };
    assert_ne!(code, Some(0), "{stderr}");
    assert_ne!(code, Some(3), "{stderr}");
    assert!(stderr.contains("main.murka:6"), "{stderr}");
}

#[test]
fn broken_texture_in_scene_file_stops_the_scene() {
    let dir = project(
        "mscnbroken",
        "",
        "scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n",
    );
    std::fs::write(dir.join("main.mscn"), "mscn 1\n\nnode Main: Node\n    node A: GameObject\n        shape = \"Square\"\n        size = [10.0, 10.0]\n        texture = res(\"corrupt.png\")\n    end\nend\n").unwrap();
    let Some((code, stderr)) = shot_fails(&dir, &[]) else {
        return;
    };
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("corrupt.png"), "{stderr}");
}

#[test]
fn many_objects_render() {
    // 10 000 squares in one batch: correct picture, and finishes (timing is not asserted).
    let dir = project(
        "tenk",
        "for i in range(10000) do\n  var o = create.Square(f\"O{i}\", (i % 100) - 49.5, 49.5 - math.floor(i / 100), 1, 1)\n  o.color = 255, 0, 0\nend\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "3"]) else {
        return;
    };
    // Every 1 px square is a "corner" for the antialiasing: allow some loss.
    near_tol(s.world(0, 0), RED, 30);
    near_tol(s.world(-49, 49), RED, 30);
    near_tol(s.world(48, -48), RED, 30);
}

#[test]
fn rect_corners_are_crisp() {
    // An axis-aligned, pixel-aligned 40×40 rectangle without rounding must cover its corner
    // pixels fully and leave the pixels diagonally outside the corners untouched.
    // BUG: corner pixels get ~75% coverage and the pixel outside a corner is lit (fwidth of
    // the signed distance is wrong at the corners).
    let dir = project(
        "corners",
        "var o = create.Square(\"A\", 0, 0, 40, 40)\no.color = 255, 0, 0\n",
        CLEAR,
    );
    let Some(s) = shot(&dir, &[]) else { return };
    // `world(x, y)` is the pixel spanning x..x+1 and y-1..y, so the rectangle (-20..20 on both
    // axes) has its corner pixels at x -20 / 19 and y 20 / -19.
    for (x, y) in [(-20, 20), (19, 20), (-20, -19), (19, -19)] {
        near(s.world(x, y), RED);
    }
    for (x, y) in [(-21, 21), (20, 21), (-21, -20), (20, -20)] {
        near_tol(s.world(x, y), BLACK, 3);
    }
}

#[test]
fn texture_values_compare_equal() {
    // BUG: reading `obj.texture` gives a new value each time and `==` is false even for the
    // same cached picture (`t == t2` where both come from load.texture("one.png")).
    let dir = project(
        "texeq",
        "var t = load.texture(\"one.png\")\nvar o = create.Square(\"S\", 0, 0, 20, 20)\no.texture = t\n\
         print(o.texture == t)\nprint(t == load.texture(\"one.png\"))\nprint(t == load.texture(\"max.png\"))\n",
        "",
    );
    let out = run(&dir, &[]);
    if out.status.code() == Some(3) {
        return;
    }
    assert_eq!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .collect::<Vec<_>>(),
        ["true", "true", "false"]
    );
}
