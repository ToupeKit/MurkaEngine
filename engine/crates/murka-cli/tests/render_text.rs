//! Text rendering through `murka run --screenshot` (M9): Latin and Cyrillic texts draw their
//! color inside their measured box and nothing outside it, on GL 3.3 and GL ES 3.0, and
//! stay sharp on a denser screen.
//!
//! The scripts print the text's `size`; the picture is a 200×100 `keep` design, so world
//! (x, y) is pixel column `x + 100`, row `50 - y` at 1:1. Without OpenGL (`murka` exits with
//! code 3) the tests are skipped with a message, like `render_pixels.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "mproj 1\nname = \"Text\"\npackage = \"com.example.text\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 200, height: 100, stretch: \"keep\", orientation: \"landscape\"}\n\
    rendering = {clearColor: \"#000000\"}\n";

fn project(name: &str, script: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("render_text_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    dir
}

struct Shot {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    /// What the script printed.
    stdout: String,
}

impl Shot {
    fn at(&self, col: u32, row: u32) -> [u8; 4] {
        let i = ((row * self.width + col) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// The printed `[w, h]` of the text.
    fn printed_size(&self) -> [f64; 2] {
        let line = self.stdout.lines().next().unwrap_or_default();
        let v: Vec<f64> = line
            .trim_matches(|c| c == '[' || c == ']')
            .split(", ")
            .map(|n| n.parse().unwrap())
            .collect();
        [v[0], v[1]]
    }
}

fn shot(dir: &Path, extra: &[&str]) -> Option<Shot> {
    let out_png = dir.join("shot.png");
    let _ = std::fs::remove_file(&out_png);
    let out = Command::new(env!("CARGO_BIN_EXE_murka"))
        .arg("run")
        .args(extra)
        .arg("--frames")
        .arg("2")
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
    assert!(!stderr.contains("warning"), "stderr: {stderr}");
    let bytes = std::fs::read(&out_png).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    Some(Shot {
        width: info.width,
        height: info.height,
        pixels,
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
    })
}

/// What a text drew: lit pixels inside and outside its box (grown by `margin` real
/// pixels), the brightest channel values, and whether every lit pixel has the text's hue.
struct Ink {
    inside: usize,
    outside: usize,
    solid: usize,
    wrong_hue: usize,
}

/// `color` is 0/1 per channel (pure colors only); the box is centered on the picture.
fn ink(s: &Shot, size_px: [f64; 2], color: [u8; 3], margin: f64) -> Ink {
    let (cx, cy) = (f64::from(s.width) / 2.0, f64::from(s.height) / 2.0);
    let mut ink = Ink {
        inside: 0,
        outside: 0,
        solid: 0,
        wrong_hue: 0,
    };
    for row in 0..s.height {
        for col in 0..s.width {
            let p = s.at(col, row);
            let lit = p[..3].iter().copied().max().unwrap_or(0);
            if lit < 16 {
                continue;
            }
            let (x, y) = (f64::from(col) + 0.5 - cx, f64::from(row) + 0.5 - cy);
            let inside =
                x.abs() <= size_px[0] / 2.0 + margin && y.abs() <= size_px[1] / 2.0 + margin;
            if inside {
                ink.inside += 1;
            } else {
                ink.outside += 1;
            }
            if lit >= 240 {
                ink.solid += 1;
            }
            // Coverage scales every channel of the color alike: off channels stay dark.
            for c in 0..3 {
                if color[c] == 0 && p[c] > 8 {
                    ink.wrong_hue += 1;
                }
            }
        }
    }
    ink
}

#[track_caller]
fn check_text(s: &Shot, scale_px: f64, color: [u8; 3], min_solid: usize) {
    let [w, h] = s.printed_size();
    let size_px = [w * scale_px, h * scale_px];
    let ink = ink(s, size_px, color, 1.0);
    assert!(ink.inside > 50, "the text drew too little: {}", ink.inside);
    assert_eq!(
        ink.outside, 0,
        "lit pixels outside the text's box {size_px:?}"
    );
    assert_eq!(ink.wrong_hue, 0, "pixels of another color");
    // Sharp text has pixels fully inside the strokes.
    assert!(ink.solid >= min_solid, "only {} solid pixels", ink.solid);
}

const LATIN: &str = "create.Text(\"T\", 0, 0, 1, RGB(255, 0, 0), \"Hello, World!\")\n\
                     print(T.size)\n";
const CYRILLIC: &str = "create.Text(\"T\", 0, 0, 1, RGB(0, 255, 0), \"Привет, мир!\")\n\
                        print(T.size)\n";

#[test]
fn latin_text_draws_inside_its_box() {
    let dir = project("latin", LATIN);
    if let Some(s) = shot(&dir, &[]) {
        check_text(&s, 1.0, [1, 0, 0], 20);
    }
}

#[test]
fn cyrillic_text_draws_inside_its_box() {
    let dir = project("cyrillic", CYRILLIC);
    if let Some(s) = shot(&dir, &[]) {
        check_text(&s, 1.0, [0, 1, 0], 20);
    }
}

#[test]
fn cyrillic_text_on_the_gles_path() {
    let dir = project("cyrillic_gles", CYRILLIC);
    if let Some(s) = shot(&dir, &["--gles"]) {
        check_text(&s, 1.0, [0, 1, 0], 20);
    }
}

#[test]
fn text_is_sharp_on_a_denser_screen() {
    // Twice the pixels: the glyphs are rasterized at 64 px per em, not stretched from 32.
    let dir = project("dense", CYRILLIC);
    let Some(s1) = shot(&dir, &[]) else { return };
    let Some(s2) = shot(&dir, &["--size", "400x200"]) else {
        return;
    };
    assert_eq!((s2.width, s2.height), (400, 200));
    check_text(&s2, 2.0, [0, 1, 0], 80);
    let one = ink(&s1, [1e9, 1e9], [0, 1, 0], 0.0);
    let two = ink(&s2, [1e9, 1e9], [0, 1, 0], 0.0);
    // Four times the area; a stretched bitmap would have about 4× the solid pixels too, but
    // its edges would be twice as wide: sharp text has relatively more solid pixels.
    let ratio = |i: &Ink| i.solid as f64 / i.inside as f64;
    assert!(
        ratio(&two) > ratio(&one),
        "{} vs {}",
        ratio(&two),
        ratio(&one)
    );
}

#[test]
fn rotated_and_faded_text() {
    let script = "var t = create.Text(\"T\", 0, 0, 1, RGB(0, 0, 255), \"MMMM\")\n\
                  print(t.size)\nt.rotation = 90\nt.alpha = 50\n";
    let dir = project("rotated", script);
    let Some(s) = shot(&dir, &[]) else { return };
    let [w, h] = s.printed_size();
    // Turned a quarter: the box is h wide and w high.
    let i = ink(&s, [h, w], [0, 0, 1], 1.5);
    assert!(i.inside > 50 && i.outside == 0 && i.wrong_hue == 0);
    // Alpha 50 over black: nothing brighter than half blue.
    let brightest = (0..s.height)
        .flat_map(|r| (0..s.width).map(move |c| (c, r)))
        .map(|(c, r)| s.at(c, r)[2])
        .max()
        .unwrap();
    assert!((120..=135).contains(&brightest), "{brightest}");
}
