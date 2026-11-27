//! M9 adversarial CLI tests (tester): text through the real `murka` binary.
//! Screenshot tests skip with a message when there is no OpenGL (exit code 3).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = "mproj 1\nname = \"Text\"\npackage = \"com.example.text\"\n\
    mainScene = \"Main\"\nscenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 200, height: 100, stretch: \"keep\", orientation: \"landscape\"}\n\
    rendering = {clearColor: \"#000000\"}\n";

fn project(name: &str, script: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m9t_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.mproj"), MANIFEST).unwrap();
    std::fs::write(dir.join("main.murka"), script).unwrap();
    dir
}

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .args(args)
        .output()
        .expect("run murka")
}

fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn headless(dir: &Path, extra: &[&str]) -> Output {
    let mut a = vec!["run", "--headless"];
    a.extend_from_slice(extra);
    a.push(dir.to_str().unwrap());
    murka(&a)
}

/// Decoded screenshot: (width, height, rgba pixels), or None without OpenGL.
fn shot(dir: &Path, extra: &[&str]) -> Option<(u32, u32, Vec<u8>)> {
    let png_path = dir.join("shot.png");
    let _ = std::fs::remove_file(&png_path);
    let mut a = vec![
        "run",
        "--frames",
        "3",
        "--screenshot",
        png_path.to_str().unwrap(),
    ];
    a.extend_from_slice(extra);
    a.push(dir.to_str().unwrap());
    let out = murka(&a);
    if out.status.code() == Some(3) {
        eprintln!("SKIPPED: no OpenGL: {}", s(&out.stderr));
        return None;
    }
    assert_eq!(out.status.code(), Some(0), "stderr: {}", s(&out.stderr));
    let mut r = png::Decoder::new(std::io::Cursor::new(std::fs::read(&png_path).unwrap()))
        .read_info()
        .unwrap();
    let mut px = vec![0; r.output_buffer_size().unwrap()];
    let i = r.next_frame(&mut px).unwrap();
    Some((i.width, i.height, px))
}

fn lit(px: &[u8]) -> usize {
    px.chunks(4)
        .filter(|p| p[..3].iter().any(|&c| c > 40))
        .count()
}

// ---------- check ----------

#[test]
fn check_accepts_valid_text_usage() {
    let d = project(
        "check_ok",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\nT.text = \"x\"\nT.color = 1, 2, 3\nT.scale = 2\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    assert!(o.status.success(), "{}{}", s(&o.stdout), s(&o.stderr));
}

#[test]
fn check_catches_create_text_with_wrong_argument_count() {
    // docs 22 (error hints): the arity of engine calls is checked when the script is compiled.
    let d = project("check_arity", "create.Text(\"T\", 0, 0, 1)\n");
    let o = murka(&["check", d.to_str().unwrap()]);
    let all = format!("{}{}", s(&o.stdout), s(&o.stderr));
    assert!(
        !o.status.success(),
        "murka check passed a wrong create.Text call:\n{all}"
    );
    assert!(
        all.contains("usage: create.Text(name, x, y, scale, color, text)"),
        "{all}"
    );
}

#[test]
fn check_catches_text_class_named_like_the_builtin() {
    let d = project(
        "check_class_text",
        "class Text\nend\ncreate.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"x\")\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    assert!(!o.status.success(), "{}{}", s(&o.stdout), s(&o.stderr));
}

#[test]
fn check_catches_a_missing_font_file_in_a_scene_or_script_literal() {
    // A literal path of load.font / load.texture that the project does not have is an error
    // of `murka check`, with the run-time message and hints at the call.
    let d = project(
        "check_font",
        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"x\").font = load.font(\"nofile.ttf\")\n",
    );
    let o = murka(&["check", d.to_str().unwrap()]);
    let all = format!("{}{}", s(&o.stdout), s(&o.stderr));
    assert!(!o.status.success(), "{all}");
    assert!(all.contains("main.murka:1:"), "no location:\n{all}");
    assert!(
        all.contains("error: there is no file 'nofile.ttf' in the project"),
        "{all}"
    );
    assert!(all.contains("usage: load.font(path)"), "{all}");
    assert!(
        all.contains("note: paths are relative to the project folder"),
        "{all}"
    );
    assert!(!all.contains("panicked"), "{all}");
}

// ---------- headless runs ----------

#[test]
fn headless_prints_text_in_snapshot() {
    let d = project(
        "snap",
        "create.Text(\"T\", 0, 0, 1, RGB(255,0,0), \"Привет\\nMir\")\n",
    );
    let o = headless(&d, &["--frames", "2", "--snapshot"]);
    assert!(o.status.success(), "{}", s(&o.stderr));
    let out = s(&o.stdout);
    assert!(
        out.contains("text \"Привет\\nMir\"") || out.contains("Привет"),
        "{out}"
    );
    assert!(s(&o.stderr).is_empty(), "{}", s(&o.stderr));
}

#[test]
fn tap_on_text_through_input_file() {
    let d = project(
        "tap",
        "create.Text(\"T\", 0, 0, 2, RGB(255,255,255), \"Play\")\ncreate.Text(\"Far\", 0, 0, 1, RGB(255,255,255), \"Far\")\nFar.y = -300\n\
         var n = 0\nfunc pressed(\"T\")\n n = n + 1\n T.text = \"Played \" + str(n)\n print(T.text, T.size)\nend\n\
         func pressed(\"Far\")\n print(\"far\")\nend\n",
    );
    let input = d.join("input.txt");
    // taps: center (hit), far to the right (miss), center again after it grew, far text
    std::fs::write(&input, "2 tap 0 0\n4 tap 150 0\n6 tap 0 0\n8 tap 0 -300\n").unwrap();
    let o = headless(&d, &["--frames", "12", "--input", input.to_str().unwrap()]);
    assert!(o.status.success(), "{}", s(&o.stderr));
    let out = s(&o.stdout);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out}");
    assert!(lines[0].starts_with("Played 1 ["), "{out}");
    assert!(lines[1].starts_with("Played 2 ["), "{out}");
    assert_eq!(lines[2], "far");
}

#[test]
fn text_class_pressed_via_input_file() {
    let d = project(
        "tap_class",
        "class Title extends Text\n  text = \"Tap me\"\n  func pressed()\n    print(\"tapped\", text)\n  end\nend\ncreate.class.Title(\"Ti\", 0, 0)\n",
    );
    let input = d.join("input.txt");
    std::fs::write(&input, "2 tap 0 0\n").unwrap();
    let o = headless(&d, &["--frames", "5", "--input", input.to_str().unwrap()]);
    assert!(o.status.success(), "{}", s(&o.stderr));
    assert_eq!(s(&o.stdout), "tapped Tap me\n");
}

#[test]
fn headless_text_errors_exit_nonzero_with_line() {
    let d = project(
        "err",
        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"x\")\nT.font = \"a.ttf\"\n",
    );
    let o = headless(&d, &["--frames", "2"]);
    assert!(!o.status.success());
    let e = s(&o.stderr);
    assert!(
        e.contains("main.murka:2") && e.contains("usage: obj.font = load.font(path)"),
        "{e}"
    );
}

#[test]
fn headless_one_thousand_texts_changing_every_frame() {
    let d = project(
        "thousand",
        "var ts = []\nfor i in range(0, 1000) do\n ts.push(create.Text(\"T\" + str(i), i % 40 * 5 - 100, i / 40 * 4 - 50, 1, RGB(255,255,255), str(i)))\nend\n\
         var k = 0\nfunc update(dt)\n k = k + 1\n for t in ts do\n  t.text = str(k) + t.name\n end\nend\n",
    );
    let o = headless(&d, &["--frames", "60"]);
    assert!(o.status.success(), "{}", s(&o.stderr));
}

// ---------- screenshots ----------

#[test]
fn weird_texts_render_without_crashing_and_draw_something() {
    let d = project(
        "weird",
        "create.Text(\"A\", 0, 20, 1, RGB(255,255,255), \"Hi 😀 世界 مرحبا\")\n\
         create.Text(\"B\", 0, -20, 0.5, RGB(255,255,255), \"\\t \\n \")\n\
         create.Text(\"C\", 0, 0, 0, RGB(255,255,255), \"zero scale\")\n\
         create.Text(\"D\", 0, 0, -1, RGB(255,255,255), \"negative\")\n",
    );
    if let Some((_, _, px)) = shot(&d, &[]) {
        assert!(lit(&px) > 20, "nothing was drawn");
    }
}

#[test]
fn alpha_zero_and_color_alpha_text_draw_dimmer() {
    let a = project(
        "alpha_full",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"HELLO\")\n",
    );
    let b = project(
        "alpha_half",
        "create.Text(\"T\", 0, 0, 1, RGBA(255,255,255,0), \"HELLO\")\n",
    );
    let (Some(full), Some(zero)) = (shot(&a, &[]), shot(&b, &[])) else {
        return;
    };
    assert!(lit(&full.2) > 50);
    assert_eq!(lit(&zero.2), 0, "RGBA alpha 0 text must be invisible");
}

#[test]
fn rotated_text_draws_the_same_amount_of_ink() {
    let a = project(
        "rot0",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"HELLO\")\n",
    );
    let b = project(
        "rot90",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"HELLO\")\nT.rotation = 90\n",
    );
    let (Some(x), Some(y)) = (shot(&a, &[]), shot(&b, &[])) else {
        return;
    };
    let (n0, n1) = (lit(&x.2) as f64, lit(&y.2) as f64);
    assert!(n1 > 0.0 && (n0 - n1).abs() / n0 < 0.35, "{n0} vs {n1}");
}

#[test]
fn camera_zoom_scales_world_text_but_not_fixed_text() {
    let w = project(
        "zoom_world",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\ncamera.zoom = 2\n",
    );
    let f = project(
        "zoom_fixed",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\").fixed = true\ncamera.zoom = 2\n",
    );
    let n = project(
        "zoom_none",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\n",
    );
    let (Some(a), Some(b), Some(c)) = (shot(&w, &[]), shot(&f, &[]), shot(&n, &[])) else {
        return;
    };
    let (lw, lf, ln) = (lit(&a.2) as f64, lit(&b.2) as f64, lit(&c.2) as f64);
    assert!(
        lw > 2.5 * ln,
        "zoom 2 should give ~4x the ink: {lw} vs {ln}"
    );
    assert!(
        (lf - ln).abs() / ln < 0.15,
        "fixed text ignores zoom: {lf} vs {ln}"
    );
}

#[test]
fn text_on_the_gles_path_with_weird_input() {
    let d = project(
        "gles_weird",
        "create.Text(\"A\", 0, 0, 1, RGB(255,255,255), \"Hi 😀 世界\")\n",
    );
    if let Some((_, _, px)) = shot(&d, &["--gles"]) {
        assert!(lit(&px) > 20);
    }
}

#[test]
fn big_size_screenshot_is_sharper_than_stretched() {
    let d = project(
        "big",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\n",
    );
    let (Some(a), Some(b)) = (shot(&d, &[]), shot(&d, &["--size", "800x400"])) else {
        return;
    };
    assert_eq!((b.0, b.1), (800, 400));
    let (la, lb) = (lit(&a.2) as f64, lit(&b.2) as f64);
    assert!(
        lb > 12.0 * la && lb < 20.0 * la,
        "{la} vs {lb}: ~16x pixels expected"
    );
}

#[test]
fn many_texts_scaled_over_time_in_screenshot_does_not_exhaust_the_atlas() {
    let d = project(
        "atlas_churn",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello World Привет 世界\")\nvar k = 0\n\
         func update(dt)\n k = k + 1\n T.scale = 0.2 + k * 0.03\n T.text = \"Hello \" + str(k)\nend\n",
    );
    if let Some((_, _, px)) = shot(&d, &[]) {
        assert!(lit(&px) > 0);
    }
}

#[test]
fn plain_text_draws_solid_ink() {
    let d = project(
        "plain",
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\n",
    );
    if let Some((_, _, px)) = shot(&d, &[]) {
        assert!(lit(&px) > 50);
    }
}
