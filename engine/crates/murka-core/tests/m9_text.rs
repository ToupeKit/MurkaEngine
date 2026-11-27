//! M9 in the headless engine: measured `Text` sizes (Latin, Cyrillic, lines, kerning),
//! `load.font` and its errors, `.mscn` texts, touches on texts, glyph quads in the
//! `DrawList` at the screen's real pixel size, and a missing default font.
//!
//! The default font is the real Noto Sans, found on disk like `murka run` finds it
//! (`engine/assets/fonts/`), never compiled in.

use murka_core::draw::{DrawCmd, GlyphQuad};
use murka_core::text::{BASE_FONT_SIZE, PAGE_SIZE, find_default_font_file};
use murka_core::{DefaultFont, Game, GameConfig, GameError, MemoryVfs, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}, Menu: {file: res(\"menu.mscn\")}, \
    Broken: {file: res(\"broken.mscn\")}}\n\
    display = {width: 400, height: 400, stretch: \"keep\", orientation: \"portrait\"}\n";

fn noto() -> Vec<u8> {
    let path = find_default_font_file().expect("engine/assets/fonts/NotoSans-Regular.ttf");
    std::fs::read(path).unwrap()
}

fn project(main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("fonts/Copy.ttf", noto())
        .unwrap()
        .with_file("fonts/Other.ttf", noto())
        .unwrap()
        .with_file("fonts/bad.ttf", "this is not a font")
        .unwrap()
        .with_file("fonts/web.otf", b"wOFF\0\x01\0\0rest".to_vec())
        .unwrap()
        .with_file(
            "menu.mscn",
            "mscn 1\nnode Menu: Node\n    node Title: Text\n        y = 100.0\n        \
             text = \"Меню\"\n        font = res(\"fonts/Copy.ttf\")\n        color = \"#ff0000\"\n    \
             end\nend\n",
        )
        .unwrap()
        .with_file(
            "broken.mscn",
            "mscn 1\nnode B: Node\n    node T: Text\n        text = \"x\"\n        \
             font = res(\"fonts/bad.ttf\")\n    end\nend\n",
        )
        .unwrap()
}

fn open_with(main: &str, config: GameConfig) -> (Game, BufferSink) {
    let mut game = Game::open(Box::new(project(main)), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    (game, out)
}

fn run(main: &str, frames: usize) -> (Game, String) {
    let (mut game, out) = open_with(main, GameConfig::default());
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    for _ in 0..frames {
        if let Err(e) = game.frame(DT) {
            panic!("{}", e.render());
        }
    }
    game.vm().flush_output();
    (game, out.contents())
}

/// The first error that stops the game, rendered.
fn error_of(main: &str) -> String {
    let (mut game, _) = open_with(main, GameConfig::default());
    let mut r = game.start();
    if r.is_ok() {
        r = game.frame(DT).map(|_| ());
    }
    match r {
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => t,
        Err(e) => e.render(),
        Ok(()) => panic!("expected an error for {main:?}"),
    }
}

fn numbers(line: &str) -> Vec<f64> {
    line.trim_matches(|c| c == '[' || c == ']')
        .split(", ")
        .map(|n| n.parse().unwrap())
        .collect()
}

/// The `Text` items of the last frame: (text, size, glyphs).
fn texts(game: &Game) -> Vec<(String, [f32; 2], Vec<GlyphQuad>)> {
    game.engine
        .draw_list()
        .items
        .iter()
        .filter_map(|item| match &item.cmd {
            DrawCmd::Text {
                text, size, glyphs, ..
            } => Some((text.clone(), *size, glyphs.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn texts_are_measured_with_the_default_font() {
    let (_, out) = run(
        "create.Text(\"A\", 0, 0, 1, RGB(255, 255, 255), \"Hello\")\n\
         print(A.size)\n\
         create.Text(\"B\", 0, 0, 1, RGB(255, 255, 255), \"Привет, мир!\")\n\
         print(B.size)\n\
         create.Text(\"C\", 0, 0, 3, RGB(255, 255, 255), \"Hello\\nHello\")\n\
         print(C.size)\n\
         A.text = \"Hello, world\"\n\
         print(A.size)\n\
         create.Text(\"E\", 0, 0, 1, RGB(255, 255, 255), \"\")\n\
         print(E.size)\n",
        0,
    );
    let lines: Vec<Vec<f64>> = out.lines().map(numbers).collect();
    let (hello, privet, two, longer, empty) =
        (&lines[0], &lines[1], &lines[2], &lines[3], &lines[4]);
    // Noto Sans: ascent 1069 + descent 293 per 1000 units, one line at 32 px.
    let line = BASE_FONT_SIZE * 1.362;
    assert!((hello[1] - line).abs() < 1e-6, "{hello:?}");
    assert!(hello[0] > 60.0 && hello[0] < 90.0, "{hello:?}");
    assert!(privet[0] > 150.0 && privet[0] < 220.0, "{privet:?}");
    assert!((privet[1] - line).abs() < 1e-6);
    // `size` is at scale 1 (scale multiplies it like for every object); two lines.
    assert!((two[0] - hello[0]).abs() < 1e-6, "{two:?}");
    assert!((two[1] - 2.0 * line).abs() < 1e-6, "{two:?}");
    // Changing the text measures it again at once.
    assert!(longer[0] > hello[0] * 2.0, "{longer:?}");
    assert_eq!(empty[0], 0.0);
}

#[test]
fn kerning_comes_from_the_fonts_gpos_table() {
    let (_, out) = run(
        "for t in [\"A\", \"V\", \"AV\", \"To\", \"T\", \"o\"] do\n\
         print(create.Text(t, 0, 0, 1, RGB(255, 255, 255), t).size[0])\n\
         end\n",
        0,
    );
    let w: Vec<f64> = out.lines().map(|l| l.parse().unwrap()).collect();
    assert!(w[2] < w[0] + w[1] - 0.5, "AV is kerned: {w:?}");
    assert!(w[3] < w[4] + w[5] - 0.5, "To is kerned: {w:?}");
}

#[test]
fn glyphs_are_rasterized_at_the_real_pixel_size() {
    let main = "create.Text(\"T\", 0, 0, 1, RGB(255, 255, 255), \"Привет, мир!\")\n\
                create.Text(\"S\", 0, -100, 2, RGB(255, 255, 255), \"Hi there\").fixed = true\n";
    let (mut game, _) = run(main, 1);
    let shown = texts(&game);
    assert_eq!(shown.len(), 2);
    let (_, size, glyphs) = &shown[0];
    // Every letter and the comma and the "!" have a glyph; spaces have none.
    assert_eq!(glyphs.len(), "Привет,мир!".chars().count());
    // At 1:1 a bitmap pixel is a game pixel, and every glyph lies inside the box (plus
    // the 1 px padding).
    for g in glyphs {
        let texels = (g.uv[2] - g.uv[0]) * PAGE_SIZE as f32;
        assert!((texels - g.size[0]).abs() < 1e-3, "{g:?}");
        assert!(
            g.offset[0].abs() - g.size[0] / 2.0 <= size[0] / 2.0 + 1.0,
            "{g:?}"
        );
        assert!(
            g.offset[1].abs() - g.size[1] / 2.0 <= size[1] / 2.0 + 1.0,
            "{g:?}"
        );
    }
    // Scale 2 doubles the box of the drawn text.
    let (_, s_size, _) = &shown[1];
    let (_, out) = run(
        "print(create.Text(\"S\", 0, 0, 1, RGB(0, 0, 0), \"Hi there\").size)",
        0,
    );
    let base = numbers(out.trim());
    assert!(
        (f64::from(s_size[0]) - 2.0 * base[0]).abs() < 1e-3,
        "{s_size:?} {base:?}"
    );
    assert!(game.engine.world.text.atlas_pages() >= 1);
    assert!(!game.engine.world.text.take_uploads().is_empty());

    // A screen with twice the pixels: bitmaps of twice the size, drawn as large as before.
    game.engine.world.set_surface_size(800, 800);
    game.frame(DT).unwrap();
    let (_, size2, glyphs2) = &texts(&game)[0];
    assert_eq!(size2, size);
    for (a, b) in glyphs.iter().zip(glyphs2) {
        let texels = (b.uv[2] - b.uv[0]) * PAGE_SIZE as f32;
        assert!((texels - 2.0 * b.size[0]).abs() < 1e-3, "{b:?}");
        // The 1-pixel padding is half as large in game pixels, plus rounding.
        assert!((a.size[0] - b.size[0]).abs() <= 2.0, "{a:?} {b:?}");
    }
    // Only the new rows are uploaded.
    let ups = game.engine.world.text.take_uploads();
    assert!(!ups.is_empty() && ups.iter().all(|u| u.rows < PAGE_SIZE));
}

#[test]
fn cyrillic_has_real_glyphs() {
    let mut text = murka_core::TextSystem::new();
    let font = text.default_font().unwrap();
    let f = text.font(font).unwrap();
    for c in "Привет, мир! Ёё Щщ Ъъ Αα".chars() {
        assert!(f.has_glyph(c), "{c}");
    }
}

#[test]
fn load_font_sets_the_font_of_a_text() {
    let (game, out) = run(
        "create.Text(\"T\", 0, 0, 1, RGB(255, 255, 255), \"Hello\")\n\
         print(T.font)\n\
         var before = T.size\n\
         T.font = load.font(\"fonts/Copy.ttf\")\n\
         print(T.font != nil, T.size[0] == before[0])\n\
         T.font = nil\n\
         print(T.font)\n\
         T.font = load.font(\"fonts/Copy.ttf\")\n",
        1,
    );
    assert_eq!(out, "nil\ntrue true\nnil\n");
    assert!(
        game.snapshot()
            .contains("text \"Hello\" font \"fonts/Copy.ttf\"")
    );
    assert!(!texts(&game)[0].2.is_empty());
}

#[test]
fn load_font_errors_show_the_usage() {
    let missing = error_of("load.font(\"fonts/Nope.ttf\")\n");
    assert_eq!(
        missing,
        "main.murka:1:1: runtime error: there is no file 'fonts/Nope.ttf' in the project\n    \
         1 | load.font(\"fonts/Nope.ttf\")\n      \
         | ^^^^^^^^^^^^^^^^^^^^^^^^^^^\n  \
         usage: load.font(path)\n  \
         example: Score.font = load.font(\"fonts/pixel.ttf\")\n  \
         note: the file is read at once: a missing or broken font is an error of this line\n  \
         note: without a font, texts use Noto Sans (Latin, Cyrillic and Greek letters)\n  \
         note: paths are relative to the project folder and case-sensitive: \"fonts/Pixel.ttf\" is not \"fonts/pixel.ttf\"\n  \
         at main.murka:1 in <module>\n",
        "{missing}"
    );
    let bad = error_of("load.font(\"fonts/bad.ttf\")\n");
    assert!(
        bad.starts_with(
            "main.murka:1:1: runtime error: cannot read the font 'fonts/bad.ttf': it is not a TTF or OTF font\n"
        ),
        "{bad}"
    );
    assert!(
        bad.contains("usage: load.font(path)")
            && bad.contains("note: a font is a .ttf or .otf file"),
        "{bad}"
    );
    let web = error_of("load.font(\"fonts/web.otf\")\n");
    assert!(
        web.contains("it is a WOFF web font; convert it to a TTF or OTF file first"),
        "{web}"
    );
    let png = error_of("load.font(\"pic.png\")\n");
    assert!(
        png.contains("load.font needs a ttf, otf file, got 'pic.png'"),
        "{png}"
    );
    let text =
        error_of("create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"x\")\nT.font = \"fonts/Copy.ttf\"\n");
    assert!(
        text.contains("font needs a loaded font, not a file name: write font = load.font(")
            && text.contains("usage: obj.font = load.font(path)"),
        "{text}"
    );
    let square =
        error_of("create.Square(\"S\", 0, 0, 1, 1)\nS.font = load.font(\"fonts/Copy.ttf\")\n");
    assert!(
        square.contains("GameObject has no property 'font'")
            && square.contains("only Text objects have a font")
            && square.contains("usage: create.Text(name, x, y, scale, color, text)"),
        "{square}"
    );
}

#[test]
fn texts_of_scene_files_are_measured_when_the_scene_starts() {
    let (game, out) = run("scene.switch(\"Menu\")\nfunc update(dt)\nend\n", 2);
    assert_eq!(out, "");
    let shown = texts(&game);
    assert_eq!(shown.len(), 1);
    let (text, size, glyphs) = &shown[0];
    assert_eq!(text, "Меню");
    assert!(size[0] > 40.0 && size[1] > 40.0, "{size:?}");
    assert_eq!(glyphs.len(), 4);
    let snap = game.snapshot();
    assert!(
        snap.contains("world \"Title\" text \"Меню\" font \"fonts/Copy.ttf\" at (0, 100) size ("),
        "{snap}"
    );
    assert!(snap.contains("#ff0000ff"), "{snap}");

    // A broken font in a scene file stops the scene.
    let (mut game, _) = open_with("scene.switch(\"Broken\")\n", GameConfig::default());
    game.start().unwrap();
    let e = game.frame(DT).unwrap_err().render();
    assert!(
        e.contains("cannot start scene 'Broken'")
            && e.contains("cannot read the font 'fonts/bad.ttf'"),
        "{e}"
    );
}

#[test]
fn touches_use_the_measured_box() {
    let main = "create.Text(\"T\", 0, 0, 2, RGB(255, 255, 255), \"Play\")\n\
                print(T.size)\n\
                func pressed(\"T\")\n    print(\"pressed\")\nend\n";
    let (mut game, out) = open_with(main, GameConfig::default());
    game.start().unwrap();
    game.vm().flush_output();
    let size = numbers(out.take().trim());
    // Drawn twice as large: half of 2 × width from the center.
    let half_w = size[0];
    let half_h = size[1];
    for (x, y, hit) in [
        (0.0, 0.0, true),
        (half_w - 2.0, half_h - 2.0, true),
        (half_w + 2.0, 0.0, false),
        (0.0, half_h + 2.0, false),
    ] {
        game.touch_at(TouchPhase::Down, 0, x, y);
        game.frame(DT).unwrap();
        game.touch_at(TouchPhase::Up, 0, x, y);
        game.frame(DT).unwrap();
        game.vm().flush_output();
        let got = out.take();
        assert_eq!(got == "pressed\n", hit, "({x}, {y}): {got:?}");
    }
}

#[test]
fn a_missing_default_font_is_a_warning_and_texts_are_not_drawn() {
    let config = GameConfig {
        default_font: DefaultFont::None,
        ..GameConfig::default()
    };
    let (mut game, out) = open_with(
        "create.Text(\"T\", 0, 0, 1, RGB(255, 255, 255), \"Hello\")\nprint(T.size)\n\
         create.Text(\"U\", 0, 0, 1, RGB(255, 255, 255), \"Hi\")\n",
        config,
    );
    game.start().unwrap();
    game.frame(DT).unwrap();
    game.frame(DT).unwrap();
    game.vm().flush_output();
    // A rough size: 0.55 em per letter, 1.36 em per line.
    assert_eq!(numbers(out.contents().trim()), vec![88.0, 43.52]);
    let log = game.take_log().concat();
    assert_eq!(log.matches("no default font was given").count(), 1, "{log}");
    assert!(log.contains("texts are not drawn"), "{log}");
    assert!(texts(&game).iter().all(|(_, _, g)| g.is_empty()));
}

#[test]
fn the_default_font_can_come_from_the_host() {
    let config = GameConfig {
        default_font: DefaultFont::Data(noto().into()),
        ..GameConfig::default()
    };
    let (mut game, out) = open_with(
        "print(create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"Hello\").size)\n",
        config,
    );
    game.start().unwrap();
    game.frame(DT).unwrap();
    game.vm().flush_output();
    let size = numbers(out.contents().trim());
    assert!((size[1] - BASE_FONT_SIZE * 1.362).abs() < 1e-6);
    assert_eq!(texts(&game)[0].2.len(), 5);
    assert!(game.take_log().is_empty());
}

#[test]
fn any_value_but_nil_is_shown_as_str_shows_it() {
    // `Score.text = score` (engine-api.md §5.2): the text `print`/`str()` makes of the value.
    let (game, out) = run(
        "class Hero\n    func toString()\n        return \"hero!\"\n    end\nend\n\
         create.class.Hero(\"H\", 0, 0)\n\
         create.Text(\"A\", 0, 0, 1, RGB(0, 0, 0), 2.5)\n\
         create.Text(\"B\", 0, 0, 1, RGB(0, 0, 0), [1, \"a\"])\n\
         create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"x\")\n\
         var score = 5\nT.text = score\nprint(T.text, type(T.text))\n\
         T.text = true\nprint(T.text)\nT.text = {hp: 1}\nprint(T.text)\n\
         T.text = H\nprint(T.text)\nT.text = A\nprint(T.text)\n\
         T.text = 1.0\nprint(T.text, A.text, B.text)\n",
        1,
    );
    assert_eq!(
        out,
        "5 string\ntrue\n{\"hp\": 1}\nhero!\n<Text \"A\">\n1.0 2.5 [1, \"a\"]\n"
    );
    let shown: Vec<String> = texts(&game).into_iter().map(|t| t.0).collect();
    assert!(shown.contains(&"1.0".to_owned()), "{shown:?}");
}

#[test]
fn nil_is_no_text() {
    assert_eq!(
        error_of("create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), nil)\n"),
        "main.murka:1:1: runtime error: argument 6 (text) of create.Text() must be a text, got nil\n    \
         1 | create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), nil)\n      \
         | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n  \
         usage: create.Text(name, x, y, scale, color, text)\n  \
         example: create.Text(\"Score\", 0, 300, 1, RGB(255, 255, 255), \"Score: 0\")\n  \
         note: nil is no text: write \"\" for an empty text\n  \
         at main.murka:1 in <module>\n"
    );
    assert_eq!(
        error_of("create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"x\")\nT.text = nil\n"),
        "main.murka:2:1: runtime error: 'text' cannot be nil\n    \
         2 | T.text = nil\n      \
         | ^^^^^^\n  \
         usage: obj.text = \"...\"\n  \
         example: Score.text = f\"Score: {score}\"\n  \
         note: nil is no text: write \"\" for an empty text\n  \
         at main.murka:2 in <module>\n"
    );
}

#[test]
fn letter_size_and_color_words_point_to_scale_and_color() {
    let make = "create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"x\")\n";
    for word in [
        "fontSize",
        "font_size",
        "fontsize",
        "textSize",
        "text_size",
        "textScale",
        "fontScale",
        "letterSize",
    ] {
        let e = error_of(&format!("{make}T.{word} = 20\n"));
        assert!(
            e.contains(&format!(
                "Text has no property '{word}' (the letter size of a text is its scale: 1 = 32 \
                 px letters, 2 = 64 px)"
            )),
            "{e}"
        );
        assert!(
            e.contains("usage: obj.scale = factor\n  example: Score.scale = 2\n"),
            "{e}"
        );
    }
    for word in ["textColor", "text_color", "fontColor", "font_color"] {
        let e = error_of(&format!("{make}T.{word} = 255, 0, 0\n"));
        assert!(
            e.contains(&format!(
                "Text has no property '{word}' (the letter color of a text is its color)"
            )),
            "{e}"
        );
        assert!(e.contains("usage: obj.color = r, g, b"), "{e}");
    }
    // `size` is the touch box: the error says where the letter size is.
    let e = error_of(&format!("{make}T.size = 20\n"));
    assert!(e.contains("'size' needs two numbers, got one int"), "{e}");
    assert!(e.contains("note: a text's size is its touch box"), "{e}");
    // An unknown word lists the members of Text, scale and color included.
    let e = error_of(&format!("{make}T.foo = 1\n"));
    assert!(
        e.contains(
            "  usage:\n    \
             obj.color = r, g, b         # the letter color\n    \
             obj.font = load.font(path)  # the font (nil = Noto Sans)\n    \
             obj.scale = factor          # letter size: 1 = 32 px letters\n    \
             obj.text = \"...\"            # the shown text (numbers too)\n  \
             example: Score.color = 255, 255, 0\n"
        ),
        "{e}"
    );
    // Square objects keep their own hints (no Text words there).
    let e = error_of("create.Square(\"S\", 0, 0, 10, 10)\nS.fontSize = 20\n");
    assert!(!e.contains("letter size"), "{e}");
}

#[test]
fn fonts_compare_by_file_like_textures() {
    let (_, out) = run(
        "var a = load.font(\"fonts/Copy.ttf\")\nprint(a == load.font(\"fonts/Copy.ttf\"))\n\
         print(a != load.font(\"fonts/Copy.ttf\"))\nprint(a == load.font(\"fonts/Other.ttf\"))\n\
         create.Text(\"T\", 0, 0, 1, RGB(0, 0, 0), \"x\")\nT.font = a\nprint(T.font == a)\n\
         print(a == 5, a == nil, a == \"fonts/Copy.ttf\")\n",
        0,
    );
    assert_eq!(out, "true\nfalse\nfalse\ntrue\nfalse false false\n");
}
