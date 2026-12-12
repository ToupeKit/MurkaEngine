//! `murka run --simulate-context-loss FRAME` (`docs/ARCHITECTURE.md` §7.5): after frame
//! FRAME is drawn the renderer is rebuilt as on Android after a lost GL context, and the
//! picture of the last frame is the same as without the loss: the picture texture is decoded
//! and uploaded again and the glyph atlas goes up again from its CPU copy.
//! Without OpenGL (`murka` exits with code 3) the test is skipped with a message.

use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "mproj 1\nname = \"Loss\"\npackage = \"com.example.loss\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 200, height: 100, stretch: \"keep\", orientation: \"landscape\"}\n\
    rendering = {clearColor: \"#000000\"}\n";

/// A text on the right, a textured square on the left; the text changes after the loss, so
/// new glyphs are added to the re-uploaded atlas too.
const SCRIPT: &str = "var s = create.Square(\"S\", -60, 0, 40, 40)\n\
    s.texture = load.texture(\"pic.png\")\n\
    create.Text(\"T\", 30, 0, 1, RGB(255, 255, 255), \"Hi\")\n\
    var frames = 0\n\
    func update(dt)\n    frames += 1\n    if frames == 3 then\n        T.text = \"Hi Мир\"\n    end\nend\n";

/// A 2×2 picture: red, green / blue, white.
fn write_picture(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 255,
        ])
        .unwrap();
}

fn project(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("context_loss_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), SCRIPT).unwrap();
    write_picture(&dir.join("pic.png"));
    dir
}

/// The RGBA pixels of the last of 5 frames and stderr, or `None` without OpenGL.
fn shot(dir: &Path, extra: &[&str]) -> Option<(Vec<u8>, String)> {
    let png_path = dir.join("shot.png");
    let _ = std::fs::remove_file(&png_path);
    let out = Command::new(env!("CARGO_BIN_EXE_murka"))
        .arg("run")
        .args(extra)
        .args(["--frames", "5", "--screenshot"])
        .arg(&png_path)
        .arg(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.code() == Some(3) {
        eprintln!("SKIPPED: no OpenGL for offscreen rendering: {stderr}");
        return None;
    }
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert!(!stderr.contains("warning"), "stderr: {stderr}");
    let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(&png_path).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    Some((pixels, stderr))
}

/// Pixels with some color in columns `cols` of the 200-wide picture.
fn lit_in(pixels: &[u8], cols: std::ops::Range<usize>) -> usize {
    pixels
        .chunks(4)
        .enumerate()
        .filter(|(i, p)| cols.contains(&(i % 200)) && p[..3].iter().any(|&c| c > 40))
        .count()
}

#[test]
fn text_and_textures_still_draw_after_a_lost_context() {
    for api in [&[][..], &["--gles"][..]] {
        let dir = project(if api.is_empty() { "gl" } else { "gles" });
        let Some((plain, _)) = shot(&dir, api) else {
            return;
        };
        let mut args = api.to_vec();
        args.extend(["--simulate-context-loss", "2"]);
        let Some((lost, stderr)) = shot(&dir, &args) else {
            return;
        };
        assert!(
            stderr.contains("murka: simulated a lost GL context after frame 2"),
            "{api:?}: {stderr}"
        );
        // The picture (columns 20..60) and the text (right half) are there...
        assert!(
            lit_in(&lost, 20..60) > 1000,
            "{api:?}: no picture after the loss"
        );
        assert!(
            lit_in(&lost, 100..200) > 50,
            "{api:?}: no text after the loss"
        );
        // ...exactly as without the loss.
        assert!(
            plain == lost,
            "{api:?}: the picture changed after the context loss"
        );
    }
}
