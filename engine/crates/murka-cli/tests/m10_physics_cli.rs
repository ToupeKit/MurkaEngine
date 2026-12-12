//! M10 through the `murka` binary: `--debug-physics` draws the outlines of the physics
//! bodies (in `--screenshot` pictures and in the `--headless --snapshot` DrawList), and the
//! platformer example runs headless.
//!
//! The picture is 100×100 game pixels at 1:1, so world (x, y) is pixel column `x + 50`,
//! row `50 - y`. Without OpenGL `murka` exits with code 3 and the screenshot test is
//! skipped with a message.

use std::path::{Path, PathBuf};
use std::process::Command;

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

/// Invisible objects (alpha 0) on a black screen: only the outlines can show.
const SCRIPT: &str = "\
var floor = create.Square(\"Floor\", 0, -30, 80, 10)
floor.type = static
floor.alpha = 0
var box = create.Square(\"Box\", 0, 20, 20, 20)
box.type = dynamic
box.alpha = 0
";

fn project(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m10_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.mproj"),
        "mproj 1\nname = \"Physics\"\npackage = \"com.example.physics\"\nmainScene = \"Main\"\n\
         scenes = {Main: {script: res(\"main.murka\")}}\n\
         display = {width: 100, height: 100, stretch: \"keep\", orientation: \"portrait\"}\n\
         rendering = {clearColor: \"#000000\"}\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), SCRIPT).unwrap();
    dir
}

/// RGBA rows from the top of a `--screenshot`, or `None` without OpenGL.
fn shot(dir: &Path, extra: &[&str]) -> Option<(u32, Vec<u8>)> {
    let png_path = dir.join("shot.png");
    let _ = std::fs::remove_file(&png_path);
    let out = murka()
        .arg("run")
        .args(extra)
        .args(["--frames", "1", "--screenshot"])
        .arg(&png_path)
        .arg(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(3) {
        eprintln!("SKIPPED: no OpenGL for offscreen rendering: {stderr}");
        return None;
    }
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    let bytes = std::fs::read(&png_path).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    Some((info.width, pixels))
}

fn at(width: u32, pixels: &[u8], x: i32, y: i32) -> [u8; 3] {
    let (col, row) = ((x + 50) as u32, (50 - y) as u32);
    let i = ((row * width + col) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

fn lit(p: [u8; 3]) -> bool {
    p.iter().any(|&c| c > 60)
}

#[test]
fn debug_physics_draws_the_body_outlines() {
    let dir = project("shot");
    let Some((width, plain)) = shot(&dir, &[]) else {
        return;
    };
    let Some((_, debug)) = shot(&dir, &["--debug-physics"]) else {
        return;
    };
    // The floor's top edge (y = -25) and the box's left edge (x = -10) light up in the
    // debug picture only; the insides stay black.
    for (x, y) in [(0, -25), (-30, -25), (-40, -30), (-10, 20)] {
        assert!(!lit(at(width, &plain, x, y)), "plain ({x}, {y})");
        let p = at(width, &debug, x, y);
        assert!(lit(p), "debug ({x}, {y}) = {p:?}");
    }
    assert!(!lit(at(width, &debug, 0, -30)), "inside the floor");
    assert!(!lit(at(width, &debug, 0, 20)), "inside the box");
    // The static floor is drawn in Box2D's pale green (0x98fb98).
    let p = at(width, &debug, 20, -25);
    assert!(p[1] > p[0] && p[1] > p[2], "floor color {p:?}");
}

#[test]
fn debug_physics_lines_are_in_the_snapshot() {
    let dir = project("snapshot");
    let run = |extra: &[&str]| {
        let out = murka()
            .args(["run", "--headless", "--frames", "1", "--snapshot"])
            .args(extra)
            .arg(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let plain = run(&[]);
    let debug = run(&["--debug-physics"]);
    assert_eq!(plain.matches("line ").count(), 0, "{plain}");
    assert_eq!(debug.matches("line ").count(), 8, "{debug}");
    // The floor's corners are at (±40, -25) and (±40, -35).
    assert!(
        debug.contains("(-40, -25)") && debug.contains("(40, -35)"),
        "{debug}"
    );
}

#[test]
fn the_platformer_example_runs_headless() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/platformer");
    let out = murka()
        .args(["run", "--headless", "--frames", "180"])
        .arg(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("error"), "{stderr}");
    let check = murka().arg("check").arg(&dir).output().unwrap();
    assert!(
        check.status.success(),
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}
