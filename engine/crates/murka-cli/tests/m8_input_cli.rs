//! `murka run --input FILE` (M8): scripted touches and keys in headless and offscreen runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .expect("run murka")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn temp_file(name: &str, content: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content).expect("write file");
    path
}

/// A project folder with `main.murka` and extra manifest lines.
fn temp_project(name: &str, main: &str, manifest_extra: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create project");
    std::fs::write(
        dir.join("project.mproj"),
        format!(
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {{Main: {{script: res(\"main.murka\")}}}}\n{manifest_extra}"
        ),
    )
    .expect("write manifest");
    std::fs::write(dir.join("main.murka"), main).expect("write script");
    dir
}

#[test]
fn headless_two_buttons_with_scripted_fingers() {
    // Finger 0 holds InLeft for frames 1-10; finger 1 taps InRight in frame 20.
    let input = temp_file(
        "two-buttons-input.txt",
        "# hold the left button\n1 down -300 -100\n11 up -300 -100\n20 tap -150 -100 1\n",
    );
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "25",
        "--snapshot",
        "--input",
        input.to_str().unwrap(),
        "tests/projects/two-buttons",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    // 10 holds left (-50), one hold right (+5). The player is dynamic, so since M10 it
    // also falls (y below 300).
    assert!(
        stdout.contains("world \"Player\" sprite \"sprites/player.jpg\" at (255, "),
        "{stdout}"
    );
}

#[test]
fn keys_from_the_input_file() {
    let dir = temp_project(
        "murka-input-keys",
        "func input(event)\n    print(event.type, event.key)\nend\nfunc update(dt)\n    print(\"frame\")\nend\n",
        "",
    );
    let input = temp_file("keys-input.txt", "2 key space\n3 key back\n");
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "10",
        "--input",
        input.to_str().unwrap(),
        dir.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    // Without func back(), Back does not end the game: all 10 frames run.
    let stdout = text(&out.stdout);
    assert!(
        stdout.starts_with("frame\nkey space\nframe\nkey back\nframe\n"),
        "{stdout}"
    );
    assert_eq!(stdout.matches("frame").count(), 10, "{stdout}");

    // `func back()` with game.exit ends the game after frame 3.
    let dir = temp_project(
        "murka-input-back",
        "func update(dt)\n    print(\"frame\")\nend\nfunc back()\n    game.exit\nend\n",
        "",
    );
    let input = temp_file("back-input.txt", "3 key back\n");
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        "10",
        "--input",
        input.to_str().unwrap(),
        dir.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "frame\nframe\nframe\n");
}

#[test]
fn bad_input_files_are_reported() {
    let bad = temp_file("bad-input.txt", "1 down 0 0\n2 jump 1 2\n");
    let out = murka(&[
        "run",
        "--headless",
        "--input",
        bad.to_str().unwrap(),
        "tests/projects/two-buttons",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("line 2: unknown action 'jump'"), "{stderr}");
    let out = murka(&[
        "run",
        "--headless",
        "--input",
        "no/such/file.txt",
        "tests/projects/two-buttons",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("no/such/file.txt"));
}

/// The pixel at the center of an RGBA PNG.
fn center_pixel(png_path: &Path) -> [u8; 4] {
    let bytes = std::fs::read(png_path).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let (w, h) = (info.width as usize, info.height as usize);
    let i = ((h / 2) * w + w / 2) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn screenshot_shows_a_tapped_button() {
    // A white button turns red when pressed; the picture is twice the design size, and the
    // input file still speaks game coordinates.
    let dir = temp_project(
        "murka-input-shot",
        "create.Square(\"B\", 0, 0, 40, 40)\nfunc pressed(\"B\")\n    B.color = 255, 0, 0\nend\n",
        "display = {width: 100, height: 100, stretch: \"keep\", orientation: \"portrait\"}\n\
         rendering = {clearColor: \"#000000\"}\n",
    );
    let input = temp_file("shot-input.txt", "2 tap 15 -15\n");
    let png = dir.join("shot.png");
    let run = |input: Option<&Path>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_murka"));
        cmd.args(["run", "--frames", "5", "--size", "200x200", "--screenshot"])
            .arg(&png);
        if let Some(input) = input {
            cmd.arg("--input").arg(input);
        }
        cmd.arg(&dir).output().unwrap()
    };
    let out = run(Some(&input));
    if out.status.code() == Some(3) {
        eprintln!(
            "SKIPPED: no OpenGL for offscreen rendering: {}",
            text(&out.stderr)
        );
        return;
    }
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let [r, g, b, a] = center_pixel(&png);
    assert!(r > 250 && g < 5 && b < 5 && a == 255, "{:?}", [r, g, b, a]);
    // Without the tap the button stays white.
    let out = run(None);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let [r, g, b, _] = center_pixel(&png);
    assert!(r > 250 && g > 250 && b > 250, "{:?}", [r, g, b]);
}
