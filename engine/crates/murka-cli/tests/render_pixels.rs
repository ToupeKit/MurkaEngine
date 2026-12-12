//! Renderer tests through `murka run --screenshot`: small projects draw known scenes
//! offscreen and the PNG's pixels are compared with a tolerance.
//!
//! The pictures are 100×100 (or as given) game pixels at 1:1, so world (x, y) is pixel
//! column `x + 50`, row `50 - y` (rows from the top). Without OpenGL (no EGL device, e.g. a
//! CI machine without Mesa) `murka` exits with code 3 and the tests are skipped with a
//! message.

use std::path::{Path, PathBuf};
use std::process::Command;

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

const MANIFEST: &str = "mproj 1\nname = \"Pixels\"\npackage = \"com.example.pixels\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n";

const KEEP_100: &str =
    "display = {width: 100, height: 100, stretch: \"keep\", orientation: \"portrait\"}\n";

/// A project with `main.murka` and extra manifest lines (a 100×100 `keep` display unless
/// they set one).
fn project(name: &str, script: &str, manifest_extra: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("render_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let display = if manifest_extra.contains("display") {
        ""
    } else {
        KEEP_100
    };
    std::fs::write(
        dir.join("project.mproj"),
        format!("{MANIFEST}{display}{manifest_extra}"),
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    dir
}

/// A picture: width, height, RGBA8 rows from the top.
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

    /// The pixel at world (x, y) of a 100×100 picture with an unmoved camera.
    fn world(&self, x: i32, y: i32) -> [u8; 4] {
        self.at((x + 50) as u32, (50 - y) as u32)
    }
}

#[track_caller]
fn near(got: [u8; 4], want: [u8; 4]) {
    let close = got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 3);
    assert!(close, "got {got:?}, want {want:?}");
}

/// Renders a project; `None` (after printing why) when there is no OpenGL.
fn shot(dir: &Path, extra: &[&str]) -> Option<Shot> {
    let out_png = dir.join("shot.png");
    let _ = std::fs::remove_file(&out_png);
    let out = murka()
        .arg("run")
        .args(extra)
        .arg("--screenshot")
        .arg(&out_png)
        .arg(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(3) {
        eprintln!("SKIPPED: no OpenGL for offscreen rendering: {stderr}");
        return None;
    }
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    let bytes = std::fs::read(&out_png).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Some(Shot {
        width: info.width,
        height: info.height,
        pixels,
    })
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

const BLACK_CLEAR: &str = "rendering = {clearColor: \"#000000\"}\n";

const SHAPES: &str = "\
create.Square(\"R\", -25, 25, 40, 20).color = 255, 0, 0
create.Circle(\"C\", 25, -25, 15).color = 0, 255, 0
var half = create.Square(\"H\", 25, 25, 20, 20)
half.alpha = 50
var round = create.Square(\"Round\", -25, -25, 30, 30)
round.color = 0, 0, 255
round.rounding = 15
";

fn check_shapes(s: &Shot) {
    assert_eq!((s.width, s.height), (100, 100));
    // The red rectangle is 40×20 around (-25, 25).
    near(s.world(-25, 25), RED);
    near(s.world(-44, 25), RED);
    near(s.world(-25, 33), RED);
    near(s.world(-25, 38), BLACK);
    near(s.world(-48, 25), BLACK);
    // The green circle: its middle, and not the corners of its box.
    near(s.world(25, -25), GREEN);
    near(s.world(25, -12), GREEN);
    near(s.world(13, -13), BLACK);
    // Half transparent white over black is middle gray.
    near(s.world(25, 25), [128, 128, 128, 255]);
    // A square rounded by half its size is a circle.
    near(s.world(-25, -25), BLUE);
    near(s.world(-38, -12), BLACK);
    // Outside everything: the clear color.
    near(s.world(0, 0), BLACK);
}

#[test]
fn shapes_colors_alpha_and_rounding() {
    let dir = project("shapes", SHAPES, BLACK_CLEAR);
    if let Some(s) = shot(&dir, &["--frames", "1"]) {
        check_shapes(&s);
    }
}

#[test]
fn shapes_on_the_gles_path() {
    let dir = project("shapes_gles", SHAPES, BLACK_CLEAR);
    if let Some(s) = shot(&dir, &["--gles", "--frames", "1"]) {
        check_shapes(&s);
    }
}

/// A 2×2 PNG: red, green / blue, white.
fn write_quad_png(path: &Path) {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ])
        .unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn textures_keep_their_orientation_and_size() {
    let dir = project(
        "texture",
        "var a = create.Square(\"A\", 0, 0, 40, 40)\na.texture = load.texture(\"q.png\")\n\
         var b = create.Square(\"B\", 0, 0, 1, 1)\nb.size = nil\nb.texture = load.texture(\"q.png\")\n\
         b.scale = 5\nb.x = 35\nb.y = 35\nprint(b.size)\n",
        "rendering = {defaultFilter: \"nearest\", clearColor: \"#000000\"}\n",
    );
    write_quad_png(&dir.join("q.png"));
    let Some(s) = shot(&dir, &["--frames", "1"]) else {
        return;
    };
    // The picture's first row is at the top.
    near(s.world(-10, 10), RED);
    near(s.world(10, 10), GREEN);
    near(s.world(-10, -10), BLUE);
    near(s.world(10, -10), WHITE);
    near(s.world(-25, 0), BLACK);
    // Without a size the object takes the picture's 2×2, here scaled by 5 to 10×10.
    near(s.world(33, 37), RED);
    near(s.world(37, 33), WHITE);
    near(s.world(35, 42), BLACK);
}

#[test]
fn texture_rounding_and_scale() {
    let dir = project(
        "texture_round",
        "var a = create.Square(\"A\", -25, 0, 40, 40)\na.texture = load.texture(\"q.png\")\n\
         a.texture.rounding = 20\n\
         var b = create.Square(\"B\", 25, 0, 20, 20)\nb.texture = load.texture(\"q.png\")\n\
         b.texture.scale = 2\n",
        "rendering = {defaultFilter: \"nearest\", clearColor: \"#000000\"}\n",
    );
    write_quad_png(&dir.join("q.png"));
    let Some(s) = shot(&dir, &["--frames", "1"]) else {
        return;
    };
    // Rounded by half its size: the corners are gone, the middle of each quarter stays.
    near(s.world(-43, 18), BLACK);
    near(s.world(-35, 10), RED);
    // texture.scale 2 draws the picture 40×40 although the object is 20×20.
    near(s.world(10, 15), RED);
    near(s.world(40, -15), WHITE);
}

#[test]
fn camera_moves_the_world_but_not_fixed_objects() {
    let dir = project(
        "camera",
        "create.Square(\"W\", 0, 0, 10, 10).color = 255, 0, 0\n\
         var f = create.Square(\"F\", 0, 0, 10, 10)\nf.color = 0, 255, 0\nf.fixed = true\n\
         f.y = -30\ncamera.x = 20\n",
        BLACK_CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "1"]) else {
        return;
    };
    // The camera looks 20 pixels to the right, so the world moves left.
    near(s.world(-20, 0), RED);
    near(s.world(0, 0), BLACK);
    // The fixed object stays where it is.
    near(s.world(0, -30), GREEN);
}

#[test]
fn camera_follows_with_zoom_and_draw_fixed() {
    let dir = project(
        "follow",
        "create.Square(\"P\", 30, 0, 10, 10).color = 255, 0, 0\ncamera.follow(\"P\")\n\
         camera.zoom = 2\n\
         func draw()\n    draw.fixed = true\n    draw.rect(-50, 50, 30, 10, RGB(0, 0, 255))\nend\n",
        BLACK_CLEAR,
    );
    let Some(s) = shot(&dir, &["--frames", "2"]) else {
        return;
    };
    // The followed object is in the middle, twice as big (20×20).
    near(s.world(0, 0), RED);
    near(s.world(8, 8), RED);
    near(s.world(13, 0), BLACK);
    // draw.rect's x, y is the top-left corner; fixed drawings ignore the camera.
    near(s.world(-35, 45), BLUE);
    near(s.world(-35, 35), BLACK);
}

#[test]
fn keep_stretch_letterboxes() {
    let dir = project(
        "keep",
        "create.Square(\"S\", 0, 0, 100, 100).color = 255, 0, 0\n",
        "rendering = {clearColor: \"#00ff00\"}\n",
    );
    let Some(s) = shot(&dir, &["--size", "200x100", "--frames", "1"]) else {
        return;
    };
    assert_eq!((s.width, s.height), (200, 100));
    near(s.at(10, 50), BLACK);
    near(s.at(190, 50), BLACK);
    near(s.at(100, 50), RED);
}

#[test]
fn expand_stretch_shows_more_world() {
    let dir = project(
        "expand",
        "create.Square(\"S\", 90, 0, 10, 10).color = 255, 0, 0\nprint(screen.width, screen.height)\n",
        "rendering = {clearColor: \"#000000\"}\ndisplay = {width: 100, height: 100, stretch: \"expand\", orientation: \"portrait\"}\n",
    );
    let Some(s) = shot(&dir, &["--size", "200x100", "--frames", "1"]) else {
        return;
    };
    // 200 game pixels are visible, centered: world x 90 is column 190.
    near(s.at(190, 50), RED);
}

#[test]
fn screenshot_of_a_script_error_still_writes_and_fails() {
    let dir = project(
        "error",
        "create.Square(\"S\", 0, 0, 10, 10)\nx = nil + 1\n",
        "",
    );
    let out_png = dir.join("shot.png");
    let out = murka()
        .args(["run", "--screenshot"])
        .arg(&out_png)
        .arg(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    // The error stops the game before any frame; nothing is rendered then.
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("main.murka:2"), "{stderr}");
}

// ---- Scroll clipping (M15.1 part D) ---------------------------------------------------------

/// A 40×40 scroll at (10, 0) with a big red member, a green member scrolled into view, and a
/// blue square drawn after the scroll (not clipped).
const SCROLL: &str = "\
create.Scroll(\"S\", 10, 0, 40, 40)
S.objects = \"Red\", \"Green\"
create.Square(\"Red\", 10, 0, 90, 90).color = 255, 0, 0
create.Square(\"Green\", 10, -40, 40, 20).color = 0, 255, 0
S.scroll.y = 25
create.Square(\"Blue\", -40, 40, 10, 10).color = 0, 0, 255
";

fn check_scroll(s: &Shot, origin: (i32, i32)) {
    let px = |x: i32, y: i32| s.at((x + 50 + origin.0) as u32, (50 - y + origin.1) as u32);
    // Inside the area (x -10..30, y -20..20): the members.
    near(px(10, 15), RED);
    near(px(-8, -2), RED);
    // Green: drawn at y -40 + 25 = -15, cut at the area's bottom edge (-20).
    near(px(10, -15), GREEN);
    // Just outside the area: nothing of the red member.
    near(px(-13, 0), BLACK);
    near(px(33, 0), BLACK);
    near(px(10, 23), BLACK);
    near(px(10, -23), BLACK);
    // Drawn after the scroll and outside it.
    near(px(-40, 40), BLUE);
}

#[test]
fn scroll_members_are_clipped_to_the_area() {
    let dir = project("scroll", SCROLL, BLACK_CLEAR);
    if let Some(s) = shot(&dir, &["--frames", "2"]) {
        check_scroll(&s, (0, 0));
    }
}

#[test]
fn scroll_clipping_on_the_gles_path() {
    let dir = project("scroll_gles", SCROLL, BLACK_CLEAR);
    if let Some(s) = shot(&dir, &["--gles", "--frames", "2"]) {
        check_scroll(&s, (0, 0));
    }
}

#[test]
fn scroll_clipping_in_a_letterboxed_window() {
    let dir = project("scroll_keep", SCROLL, BLACK_CLEAR);
    // 100×100 game pixels centered in 200×100: the game starts at column 50.
    if let Some(s) = shot(&dir, &["--size", "200x100", "--frames", "2"]) {
        check_scroll(&s, (50, 0));
        // The letterbox stays clear.
        near(s.at(10, 50), BLACK);
    }
}
