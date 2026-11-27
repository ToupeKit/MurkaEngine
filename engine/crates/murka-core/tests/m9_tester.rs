//! M9 adversarial tests (tester): text edge cases from a beginner's point of view.

use murka_core::draw::{DrawCmd, GlyphQuad};
use murka_core::{Game, GameConfig, GameError, MemoryVfs, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Menu: {file: res(\"menu.mscn\")}}\n\
    display = {width: 400, height: 400, stretch: \"keep\", orientation: \"portrait\"}\n";

fn noto() -> Vec<u8> {
    let path = murka_core::text::find_default_font_file().expect("default font");
    std::fs::read(path).unwrap()
}

fn project(main: &str) -> MemoryVfs {
    let font = noto();
    let truncated = font[..font.len() / 3].to_vec();
    let mut half_header = font[..12].to_vec();
    half_header.truncate(12);
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("fonts/Copy.ttf", font)
        .unwrap()
        .with_file("fonts/trunc.ttf", truncated)
        .unwrap()
        .with_file("fonts/header.ttf", half_header)
        .unwrap()
        .with_file("fonts/empty.ttf", Vec::<u8>::new())
        .unwrap()
        .with_file("fonts/pic.ttf", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec())
        .unwrap()
        .with_file("pic.png", b"\x89PNG\r\n\x1a\n".to_vec())
        .unwrap()
        .with_file(
            "menu.mscn",
            "mscn 1\nnode Menu: Node\n    node Title: Text\n        y = 100.0\n        \
             text = \"Menu\"\n        scale = 2.0\n        color = \"#00ff00\"\n    end\nend\n",
        )
        .unwrap()
}

fn open(main: &str) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(project(main)), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn try_run(main: &str, frames: usize) -> Result<(Game, String), String> {
    let (mut game, out) = open(main);
    game.start().map_err(|e| e.render())?;
    for _ in 0..frames {
        game.frame(DT).map_err(|e| e.render())?;
    }
    game.vm().flush_output();
    Ok((game, out.contents()))
}

#[track_caller]
fn run(main: &str, frames: usize) -> (Game, String) {
    match try_run(main, frames) {
        Ok(v) => v,
        Err(e) => panic!("unexpected error for {main:?}:\n{e}"),
    }
}

#[track_caller]
fn err(main: &str) -> String {
    match try_run(main, 2) {
        Err(e) => e,
        Ok(_) => panic!("expected an error for {main:?}"),
    }
}

fn nums(line: &str) -> Vec<f64> {
    line.trim_matches(|c| c == '[' || c == ']')
        .split(", ")
        .map(|n| n.parse().unwrap_or(f64::NAN))
        .collect()
}

type Shown = (String, [f32; 2], Vec<GlyphQuad>, [f32; 2], f32, f32, String);

fn texts(game: &Game) -> Vec<Shown> {
    game.engine
        .draw_list()
        .items
        .iter()
        .filter_map(|i| match &i.cmd {
            DrawCmd::Text {
                text,
                size,
                glyphs,
                center,
                rotation,
                scale,
                color,
                ..
            } => Some((
                text.clone(),
                *size,
                glyphs.clone(),
                *center,
                *rotation,
                *scale,
                color.hex(),
            )),
            _ => None,
        })
        .collect()
}

// ---------- text contents ----------

#[test]
fn empty_and_blank_texts_do_not_crash() {
    let (game, out) = run(
        "create.Text(\"E\", 0, 0, 1, RGB(255,255,255), \"\")\n\
         create.Text(\"S\", 0, 0, 1, RGB(255,255,255), \"     \")\n\
         create.Text(\"N\", 0, 0, 1, RGB(255,255,255), \"\\n\\n\\n\")\n\
         create.Text(\"X\", 0, 0, 1, RGB(255,255,255), \"\\t\")\n\
         print(E.size)\nprint(S.size)\nprint(N.size)\nprint(X.size)\n",
        2,
    );
    let l: Vec<Vec<f64>> = out.lines().map(nums).collect();
    assert_eq!(l[0][0], 0.0);
    assert!(l[1][0] > 0.0, "spaces have a width: {:?}", l[1]);
    assert!(
        l[2][1] > 0.0,
        "three newlines are four (empty) lines tall: {:?}",
        l[2]
    );
    assert!(l[3][0] > 0.0, "a tab is 4 spaces: {:?}", l[3]);
    for t in texts(&game) {
        assert!(t.2.is_empty(), "blank text {:?} draws glyphs", t.0);
    }
}

#[test]
fn tab_is_four_spaces_wide() {
    let (_, out) = run(
        "create.Text(\"A\", 0, 0, 1, RGB(0,0,0), \"\\t\")\n\
         create.Text(\"B\", 0, 0, 1, RGB(0,0,0), \"    \")\n\
         print(A.size[0] == B.size[0])\n",
        0,
    );
    assert_eq!(out, "true\n");
}

#[test]
fn crlf_does_not_draw_a_box_or_widen_the_line() {
    let (game, out) = run(
        "create.Text(\"A\", 0, 0, 1, RGB(0,0,0), \"ab\\r\\ncd\")\n\
         create.Text(\"B\", 0, 0, 1, RGB(0,0,0), \"ab\\ncd\")\n\
         print(A.size)\nprint(B.size)\n",
        1,
    );
    let l: Vec<Vec<f64>> = out.lines().map(nums).collect();
    assert_eq!(l[0], l[1], "\\r\\n must measure like \\n");
    let t = texts(&game);
    assert_eq!(t[0].2.len(), t[1].2.len());
}

#[test]
fn long_text_of_10k_chars_works() {
    let (game, out) = run(
        "var s = \"\"\nfor i in range(0, 10000) do\n s = s + \"a\"\nend\n\
         create.Text(\"L\", 0, 0, 1, RGB(255,255,255), s)\nprint(L.size[0] > 1000)\n",
        2,
    );
    assert_eq!(out, "true\n");
    assert!(game.engine.world.text.atlas_pages() >= 1);
}

#[test]
fn many_lines_text_works() {
    let (_, out) = run(
        "var s = \"\"\nfor i in range(0, 2000) do\n s = s + \"line\\n\"\nend\n\
         create.Text(\"L\", 0, 0, 1, RGB(255,255,255), s)\nprint(L.size[1] > 2000)\n",
        2,
    );
    assert_eq!(out, "true\n");
}

#[test]
fn emoji_cjk_arabic_do_not_crash_and_have_a_box() {
    let (game, out) = run(
        "create.Text(\"A\", 0, 0, 1, RGB(255,255,255), \"Hi 😀🎮 世界 こんにちは مرحبا\")\n\
         create.Text(\"B\", 0, 50, 1, RGB(255,255,255), \"😀\")\n\
         print(A.size)\nprint(B.size)\n",
        2,
    );
    let l: Vec<Vec<f64>> = out.lines().map(nums).collect();
    assert!(
        l[1][0] > 5.0,
        "a missing glyph still takes room: {:?}",
        l[1]
    );
    let t = texts(&game);
    // missing glyphs are shown as a box (notdef) -> one quad per non-space char
    assert!(
        t[1].2.len() == 1,
        "emoji draws a notdef box, got {} quads",
        t[1].2.len()
    );
}

#[test]
fn combining_marks_zero_width_and_control_chars_do_not_crash() {
    run(
        "create.Text(\"A\", 0, 0, 1, RGB(255,255,255), \"e\\u{301} a\\u{200b}b \\u{1}\\u{7} \\u{202e} rtl\")\n\
         print(A.size)\n",
        2,
    );
}

#[test]
fn numbers_and_nil_assigned_to_text() {
    // Beginner: T.text = 5 and T.text = score. Either a clear error with usage or shown "5".
    match try_run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"x\")\nT.text = 5\nprint(T.text)\n",
        1,
    ) {
        Ok((_, out)) => assert_eq!(out, "5\n"),
        Err(e) => assert!(
            e.contains("usage") || e.contains("text"),
            "unhelpful error for T.text = 5:\n{e}"
        ),
    }
    let e = try_run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"x\")\nT.text = nil\n",
        1,
    );
    if let Err(e) = e {
        assert!(e.contains("text"), "unhelpful error for nil:\n{e}");
    }
}

#[test]
fn number_assigned_to_text_is_shown_as_the_number() {
    // Wishlist-ish but common beginner mistake: Score.text = 5
    let (g, _) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"x\")\nT.text = 5\n",
        1,
    );
    assert_eq!(texts(&g)[0].0, "5");
}

#[test]
fn fstring_and_concat_texts() {
    let (g, _) = run(
        "var score = 42\ncreate.Text(\"T\", 0, 0, 1, RGB(255,255,255), f\"Score: {score}\")\n\
         create.Text(\"U\", 0, 0, 1, RGB(255,255,255), \"Score: \" + str(score))\n",
        1,
    );
    let t = texts(&g);
    assert_eq!(t[0].0, "Score: 42");
    assert_eq!(t[1].0, "Score: 42", "string + number");
}

#[test]
fn create_text_with_number_as_text_argument() {
    let (g, _) = run("create.Text(\"T\", 0, 0, 1, RGB(255,255,255), 100)\n", 1);
    assert_eq!(texts(&g)[0].0, "100");
}

#[test]
fn text_changes_every_frame_updates_box_and_glyphs() {
    let (g, out) = run(
        "var n = 0\ncreate.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"0\")\n\
         func update(dt)\n n = n + 1\n T.text = str(n)\n print(T.size[0])\nend\n",
        30,
    );
    let w: Vec<f64> = out.lines().map(|l| l.parse().unwrap()).collect();
    assert!(w.last().unwrap() > w.first().unwrap(), "{w:?}");
    assert_eq!(texts(&g)[0].0, "30");
}

// ---------- scale ----------

#[test]
fn scale_zero_does_not_crash() {
    let (g, out) = run(
        "create.Text(\"T\", 0, 0, 0, RGB(255,255,255), \"Hello\")\nprint(T.size)\n",
        2,
    );
    assert!(!out.contains("NaN") && !out.contains("inf"), "{out}");
    for t in texts(&g) {
        assert!(t.1[0].is_finite() && t.1[1].is_finite());
        for q in &t.2 {
            assert!(q.size[0].is_finite() && q.offset[0].is_finite());
        }
    }
}

#[test]
fn negative_scale_does_not_crash() {
    let (g, out) = run(
        "create.Text(\"T\", 0, 0, -2, RGB(255,255,255), \"Hello\")\nprint(T.size)\nT.scale = -1\n",
        2,
    );
    assert!(!out.contains("NaN"), "{out}");
    for t in texts(&g) {
        assert!(t.1[0].is_finite());
    }
}

#[test]
fn huge_scale_is_capped_and_does_not_eat_memory() {
    let (g, _) = run(
        "create.Text(\"T\", 0, 0, 100000, RGB(255,255,255), \"Hello\")\n\
         create.Text(\"U\", 0, 0, 1e30, RGB(255,255,255), \"Hello\")\n",
        3,
    );
    assert!(
        g.engine.world.text.atlas_pages() <= 8,
        "pages: {}",
        g.engine.world.text.atlas_pages()
    );
    for t in texts(&g) {
        for q in &t.2 {
            assert!(q.size[0].is_finite() && q.size[1].is_finite());
        }
    }
}

#[test]
fn nan_and_inf_scale() {
    let r = try_run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nT.scale = 1 / 0\n\
         create.Text(\"U\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nU.scale = 0 / 0\n",
        3,
    );
    // an error is fine, a panic or an endless loop is not
    let _ = r;
}

#[test]
fn scale_smooth_works() {
    let (g, out) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nT.scale.smooth = 3, 0.5\n\
         func update(dt)\n print(T.scale)\nend\n",
        40,
    );
    let last: f64 = out.lines().last().unwrap().parse().unwrap();
    assert!((last - 3.0).abs() < 1e-6, "scale ended at {last}");
    let t = &texts(&g)[0];
    assert!((t.5 - 3.0).abs() < 1e-3, "{}", t.5);
}

#[test]
fn scale_property_changes_drawn_size_but_size_stays_at_scale_one() {
    let (g, out) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nvar a = T.size\nT.scale = 2\n\
         print(a)\nprint(T.size)\n",
        1,
    );
    let l: Vec<Vec<f64>> = out.lines().map(nums).collect();
    assert_eq!(l[0], l[1], "size is at scale 1 (docs 5.2)");
    let t = &texts(&g)[0];
    assert!((f64::from(t.1[0]) - 2.0 * l[0][0]).abs() < 1e-3);
}

// ---------- color ----------

#[test]
fn color_forms() {
    let (g, _) = run(
        "create.Text(\"A\", 0, 0, 1, RGB(255,0,0), \"a\")\n\
         create.Text(\"B\", 0, 0, 1, \"#00ff00\", \"b\")\n\
         create.Text(\"C\", 0, 0, 1, [0, 0, 255], \"c\")\n\
         create.Text(\"D\", 0, 0, 1, RGBA(255,255,255,50), \"d\")\n\
         create.Text(\"E\", 0, 0, 1, [255, 255, 0, 50], \"e\")\n\
         create.Text(\"F\", 0, 0, 1, RGB(0,0,0), \"f\")\nF.color = 10, 20, 30\n\
         create.Text(\"G\", 0, 0, 1, RGB(0,0,0), \"g\")\nG.color = \"#aabbcc\"\n\
         create.Text(\"H\", 0, 0, 1, RGB(0,0,0), \"h\")\nH.color = 255, 0, 0, 50\n\
         create.Text(\"I\", 0, 0, 1, RGB(0,0,0), \"i\")\nI.color.r = 255\n\
         create.Text(\"J\", 0, 0, 1, RGB(0,0,0), \"j\")\nJ.alpha = 50\n",
        1,
    );
    let hex: Vec<String> = texts(&g).iter().map(|t| t.6.clone()).collect();
    assert_eq!(hex[0], "#ff0000ff");
    assert_eq!(hex[1], "#00ff00ff");
    assert_eq!(hex[2], "#0000ffff");
    assert!(
        hex[3].starts_with("#ffffff") && hex[3] != "#ffffffff",
        "{}",
        hex[3]
    );
    assert!(
        hex[4].starts_with("#ffff00") && hex[4] != "#ffff00ff",
        "{}",
        hex[4]
    );
    assert_eq!(hex[5], "#0a141eff");
    assert_eq!(hex[6], "#aabbccff");
    assert!(
        hex[7].starts_with("#ff0000") && hex[7] != "#ff0000ff",
        "{}",
        hex[7]
    );
    assert_eq!(hex[8], "#ff0000ff");
    assert!(
        hex[9].starts_with("#000000") && hex[9] != "#000000ff",
        "{}",
        hex[9]
    );
}

#[test]
fn color_smooth() {
    let (g, _) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"a\")\nT.color.smooth = 255, 0, 0, 0.2\n",
        20,
    );
    assert_eq!(texts(&g)[0].6, "#ff0000ff");
}

#[test]
fn bad_color_has_helpful_error() {
    let e = err("create.Text(\"T\", 0, 0, 1, \"red\", \"a\")\n");
    assert!(e.contains("color"), "{e}");
    let e = err("create.Text(\"T\", 0, 0, 1, \"#xyz\", \"a\")\n");
    assert!(e.contains("color") || e.contains("hex"), "{e}");
    let e = err("create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"a\")\nT.color = \"blue\"\n");
    assert!(e.contains("color"), "{e}");
}

#[test]
fn alpha_and_rotation_apply_to_text() {
    let (g, _) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nT.alpha = 40\nT.rotation = 90\n",
        1,
    );
    let t = &texts(&g)[0];
    assert!((t.4 - 90.0).abs() < 1e-3, "rotation {}", t.4);
    assert!(!t.6.ends_with("ff"), "alpha 40 is translucent: {}", t.6);
}

// ---------- fonts ----------

#[test]
fn load_font_twice_is_cached() {
    let (g, out) = run(
        "var a = load.font(\"fonts/Copy.ttf\")\nvar b = load.font(\"fonts/Copy.ttf\")\n\
         create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"Hello\")\ncreate.Text(\"U\", 0, 0, 1, RGB(0,0,0), \"Hello\")\n\
         T.font = a\nU.font = b\nprint(T.size[0] == U.size[0])\n",
        1,
    );
    assert_eq!(out, "true\n");
    let _ = g;
}

#[test]
fn same_font_loaded_twice_compares_equal() {
    let (_, out) = run(
        "print(load.font(\"fonts/Copy.ttf\") == load.font(\"fonts/Copy.ttf\"))\n",
        0,
    );
    assert_eq!(out, "true\n");
}

#[test]
fn font_from_a_variable_in_a_class() {
    let (g, _) = run(
        "var f = load.font(\"fonts/Copy.ttf\")\nclass Title extends Text\n    font = f\n    text = \"Hi\"\nend\n\
         create.class.Title(\"Ti\", 0, 0)\n",
        2,
    );
    assert_eq!(texts(&g)[0].0, "Hi");
}

#[test]
fn broken_fonts_give_hints_not_panics() {
    for f in [
        "fonts/trunc.ttf",
        "fonts/header.ttf",
        "fonts/empty.ttf",
        "fonts/pic.ttf",
    ] {
        let e = match try_run(&format!("load.font(\"{f}\")\n"), 1) {
            Err(e) => e,
            // a truncated font that still parses is acceptable, but then drawing must not panic
            Ok(_) => {
                let r = try_run(
                    &format!(
                        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"Hello Привет\")\nT.font = load.font(\"{f}\")\n"
                    ),
                    3,
                );
                let _ = r;
                continue;
            }
        };
        assert!(
            e.contains("usage: load.font(path)"),
            "{f}: no usage in\n{e}"
        );
        assert!(e.contains(f), "{f}: error does not name the file\n{e}");
    }
}

#[test]
fn truncated_font_never_panics_when_drawing() {
    let r = try_run(
        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"Hello Привет 世界\")\nT.font = load.font(\"fonts/trunc.ttf\")\n",
        3,
    );
    if let Err(e) = r {
        assert!(e.contains("font"), "{e}");
    }
}

#[test]
fn load_font_wrong_argument_kinds() {
    for call in [
        "load.font()",
        "load.font(5)",
        "load.font(nil)",
        "load.font(\"a\", \"b\")",
        "load.font([1])",
    ] {
        let e = err(&format!("{call}\n"));
        assert!(e.contains("usage: load.font(path)"), "{call}:\n{e}");
    }
}

#[test]
fn font_wrong_value_kinds_have_a_hint() {
    for v in ["5", "true", "load.texture(\"pic.png\")"] {
        let r = try_run(
            &format!("create.Text(\"T\", 0, 0, 1, RGB(0,0,0), \"x\")\nT.font = {v}\n"),
            1,
        );
        match r {
            Err(e) => assert!(e.contains("font"), "{v}:\n{e}"),
            Ok(_) => panic!("T.font = {v} was accepted"),
        }
    }
}

#[test]
fn text_property_on_a_game_object_has_a_hint() {
    let e = err("create.Square(\"S\", 0, 0, 10, 10)\nS.text = \"hi\"\n");
    assert!(
        e.contains("text") && (e.contains("create.Text") || e.contains("Text")),
        "{e}"
    );
}

#[test]
fn create_text_with_nil_text_is_an_error() {
    let e = err("create.Text(\"T\", 0, 0, 1, RGB(0,0,0), nil)\n");
    assert!(e.contains("create.Text"), "{e}");
    assert!(e.contains("argument 6 (text)"), "{e}");
    assert!(
        e.contains("usage: create.Text(name, x, y, scale, color, text)"),
        "{e}"
    );
}

#[test]
fn create_text_wrong_arguments() {
    for call in [
        "create.Text(\"T\")",
        "create.Text(\"T\", 0, 0, \"big\", RGB(0,0,0), \"x\")",
        "create.Text(5, 0, 0, 1, RGB(0,0,0), \"x\")",
        "create.Text(\"T\", 0, 0, 1, RGB(0,0,0))",
    ] {
        let e = err(&format!("{call}\n"));
        assert!(e.contains("create.Text"), "{call}:\n{e}");
    }
}

// ---------- touches ----------

#[test]
fn text_class_pressed_handler_and_box_change() {
    let main = "class Btn extends Text\n    text = \"Go\"\n    func pressed()\n        text = \"A much longer caption now\"\n        print(\"pressed\")\n    end\nend\n\
                create.class.Btn(\"B\", 0, 0)\nprint(B.size[0])\n";
    let (mut game, out) = open(main);
    game.start().unwrap();
    game.vm().flush_output();
    let w0 = nums(out.take().trim())[0];
    game.touch_at(TouchPhase::Down, 0, 0.0, 0.0);
    game.frame(DT).unwrap();
    game.touch_at(TouchPhase::Up, 0, 0.0, 0.0);
    game.frame(DT).unwrap();
    game.vm().flush_output();
    assert_eq!(out.take(), "pressed\n");
    // the new box is wider: a touch at w0 (old half width is w0/2) now hits
    let x = w0 / 2.0 + 20.0;
    game.touch_at(TouchPhase::Down, 0, x, 0.0);
    game.frame(DT).unwrap();
    game.touch_at(TouchPhase::Up, 0, x, 0.0);
    game.frame(DT).unwrap();
    game.vm().flush_output();
    assert_eq!(out.take(), "pressed\n", "box did not grow with the text");
}

#[test]
fn rotated_text_hit_test() {
    let main = "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"WWWWWWWWWW\")\nT.rotation = 90\n\
                func pressed(\"T\")\n print(\"hit\")\nend\n";
    let (mut game, out) = open(main);
    game.start().unwrap();
    // rotated 90 degrees: wide box is now tall; a point far above center hits, far to the side does not
    for (x, y, hit) in [(0.0, 60.0, true), (60.0, 0.0, false)] {
        game.touch_at(TouchPhase::Down, 0, x, y);
        game.frame(DT).unwrap();
        game.touch_at(TouchPhase::Up, 0, x, y);
        game.frame(DT).unwrap();
        game.vm().flush_output();
        assert_eq!(out.take() == "hit\n", hit, "({x},{y}) after rotating 90");
    }
}

#[test]
fn size_smooth_on_text_does_not_crash() {
    run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nT.size.smooth = 200, 50, 0.3\n",
        30,
    );
}

// ---------- camera, fixed ----------

#[test]
fn world_text_follows_camera_zoom_fixed_text_does_not() {
    let (g, _) = run(
        "create.Text(\"W\", 0, 0, 1, RGB(255,255,255), \"Hello\")\n\
         create.Text(\"F\", 0, 0, 1, RGB(255,255,255), \"Hello\").fixed = true\n\
         camera.zoom = 2\n",
        2,
    );
    let items = &g.engine.draw_list().items;
    let spaces: Vec<_> = items
        .iter()
        .filter(|i| matches!(i.cmd, DrawCmd::Text { .. }))
        .map(|i| format!("{:?}", i.space))
        .collect();
    assert_eq!(spaces.len(), 2);
    assert_ne!(
        spaces[0], spaces[1],
        "fixed and world texts must be in different spaces"
    );
}

#[test]
fn zoom_changes_glyph_bitmap_size() {
    let (mut g, _) = run(
        "create.Text(\"W\", 0, 0, 1, RGB(255,255,255), \"Hello\")\nvar k = 0\n\
         func update(dt)\n k = k + 1\n if k == 3 then\n camera.zoom = 2\n end\nend\n",
        1,
    );
    let before = texts(&g)[0].2.clone();
    for _ in 0..5 {
        g.frame(DT).unwrap();
    }
    let after = texts(&g)[0].2.clone();
    let tex = |q: &GlyphQuad| (q.uv[2] - q.uv[0]) * murka_core::text::PAGE_SIZE as f32;
    assert!(
        (tex(&after[0]) - 2.0 * tex(&before[0])).abs() < 3.0,
        "{} vs {}",
        tex(&before[0]),
        tex(&after[0])
    );
}

// ---------- scenes ----------

#[test]
fn mscn_text_node_color_scale() {
    let (g, _) = run("scene.switch(\"Menu\")\nfunc update(dt)\nend\n", 2);
    let t = &texts(&g)[0];
    assert_eq!(t.0, "Menu");
    assert_eq!(t.6, "#00ff00ff");
    assert!((t.5 - 2.0).abs() < 1e-6);
}

// ---------- stress ----------

#[test]
fn thousand_texts_changing_every_frame() {
    let (g, _) = run(
        "var ts = []\nfor i in range(0, 1000) do\n ts.push(create.Text(\"T\" + str(i), i % 40 * 10 - 200, i / 40 * 10 - 125, 1, RGB(255,255,255), \"n\" + str(i)))\nend\n\
         var k = 0\nfunc update(dt)\n k = k + 1\n for t in ts do\n  t.text = \"v\" + str(k) + t.name\n end\nend\n",
        20,
    );
    assert!(
        g.engine.world.text.atlas_pages() <= 8,
        "pages: {}",
        g.engine.world.text.atlas_pages()
    );
}

#[test]
fn many_different_scales_do_not_blow_the_atlas() {
    let (g, _) = run(
        "var t = create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hello World Привет\")\nvar k = 0\n\
         func update(dt)\n k = k + 1\n T.scale = 0.5 + k * 0.05\nend\n",
        200,
    );
    assert!(
        g.engine.world.text.atlas_pages() <= 8,
        "pages: {}",
        g.engine.world.text.atlas_pages()
    );
}

#[test]
fn unique_glyph_flood_cjk_like_does_not_panic() {
    // all printable BMP-ish chars, many pages worth of glyphs at a big scale
    let s: String = (0..600u32)
        .map(|i| char::from_u32(0x4e00 + i).unwrap())
        .collect();
    run(
        &format!("create.Text(\"T\", 0, 0, 4, RGB(255,255,255), \"{s}\")\n"),
        3,
    );
}

#[test]
fn text_destroyed_and_recreated() {
    run(
        "func update(dt)\n create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"x\")\n destroy.object(\"T\")\nend\n",
        30,
    );
}

#[allow(dead_code)]
fn _unused(_: GameError) {}

// ---------- documented behaviour of size (docs 22.5) ----------

#[test]
fn explicit_size_changes_only_the_touch_box_and_nil_restores_the_measure() {
    let (mut game, out) = open(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\nprint(T.size)\nT.size = 300, 60\n\
         print(T.size)\nfunc pressed(\"T\")\n print(\"hit\")\nend\n\
         func ready()\nend\n",
    );
    game.start().unwrap();
    game.frame(DT).unwrap();
    let glyphs_before = texts(&game)[0].2.clone();
    game.touch_at(TouchPhase::Down, 0, 140.0, 0.0);
    game.frame(DT).unwrap();
    game.touch_at(TouchPhase::Up, 0, 140.0, 0.0);
    game.frame(DT).unwrap();
    game.vm().flush_output();
    let o = out.take();
    assert!(
        o.ends_with("hit\n"),
        "a touch inside the explicit box must hit: {o:?}"
    );
    assert_eq!(
        texts(&game)[0].2,
        glyphs_before,
        "the drawing must not change"
    );
}

#[test]
fn size_nil_goes_back_to_the_measured_box() {
    let (_, out) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255,255,255), \"Hi\")\nvar m = T.size\nT.size = 300, 60\nT.size = nil\n\
         print(T.size[0] == m[0], T.size[1] == m[1])\n",
        1,
    );
    assert_eq!(out, "true true\n");
}

#[test]
fn text_is_a_text_object_in_print_and_find() {
    let (_, out) = run(
        "create.Text(\"Score\", 0, 0, 1, RGB(255,255,255), \"0\")\nprint(Score)\nprint(find.object(\"Score\").text)\n",
        1,
    );
    assert_eq!(out, "<Text \"Score\">\n0\n");
}
