//! M14 S1: `create.Picture(name, x, y, path [, width, height])` (`docs/engine-api.md` §6.1,
//! §22.10): the object it makes, and every error with its usage and variants, at run time
//! and in `murka check`.
//!
//! `MURKA_BLESS=1 cargo test -p murka-core --test m14_picture -- --nocapture` prints the
//! actual texts.

use murka_core::{Game, GameConfig, GameError, MemoryVfs, check_project};

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn vfs(main: &str) -> MemoryVfs {
    MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("pictures/cat.png", png(32, 24, [255, 0, 0, 255]))
        .unwrap()
        .with_file("broken.png", b"not a png".to_vec())
        .unwrap()
}

fn game(main: &str) -> Game {
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    Game::open(Box::new(vfs(main)), config).unwrap()
}

/// The first error that stops the game (compile or runtime), rendered.
fn rendered(main: &str) -> String {
    let mut game = game(main);
    let mut result = game.start();
    for _ in 0..2 {
        if result.is_err() {
            break;
        }
        result = game.frame(DT).map(|_| ());
    }
    match result {
        Err(GameError::Script(text)) | Err(GameError::Compile(text)) => text,
        Err(e) => panic!("unexpected error {e}"),
        Ok(()) => panic!("expected an error for {main:?}"),
    }
}

/// `murka check` of a project with this main script: the rendered diagnostics.
fn checked(main: &str) -> String {
    check_project(Box::new(vfs(main))).text
}

/// The arity mistake, rendered (the same at run time and in `murka check`).
const SNAPSHOT: &str = "\
main.murka:1:1: error: create.Picture() takes 4 or 6 arguments but 5 were given
    1 | create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 10)
      | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  usage: create.Picture(name, x, y, path)
         create.Picture(name, x, y, path, width, height)
  example: create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")
  note: give both width and height, or neither (then the picture's own size is used)
";

fn compare(cases: &[(&str, &str)], render: fn(&str) -> String) {
    let bless = std::env::var_os("MURKA_BLESS").is_some();
    let mut failed = Vec::new();
    for (src, expected) in cases {
        let got = render(src);
        if bless {
            println!("---- {src:?}\n{got}");
        } else if got != *expected {
            failed.push(format!(
                "source {src:?}\nexpected:\n{expected}\ngot:\n{got}"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_picture_has_the_pictures_size_or_the_given_one() {
    let mut g = game(
        "a = create.Picture(\"Cat\", 10, -20, \"pictures/cat.png\")\n\
         b = create.Picture(\"Big\", 0, 0, \"pictures/cat.png\", 128, 96)\n\
         c = create.Picture(\"Same\", 0, 0, load.texture(\"pictures/cat.png\"))\n\
         print(a.size, a.x, a.y, a.shape, b.size, c.size)\n\
         print(Cat.texture == load.texture(\"pictures/cat.png\"))\n\
         destroy.shape(\"Square\")\n\
         print(find.object(\"Cat\") != nil)\n",
    );
    let out = murka_lang::BufferSink::new();
    g.set_output(Box::new(out.clone()));
    g.start().unwrap();
    g.frame(DT).unwrap();
    assert_eq!(
        out.contents(),
        "[32.0, 24.0] 10.0 -20.0 nil [128.0, 96.0] [32.0, 24.0]\ntrue\ntrue\n"
    );
    let snapshot = g.engine.draw_list().snapshot(&g.engine.world.tree);
    assert!(
        snapshot.contains("world \"Cat\" sprite \"pictures/cat.png\" at (10, -20) size (32, 24)"),
        "{snapshot}"
    );
}

#[test]
fn run_time_errors_show_the_usage_and_both_forms() {
    compare(
        &[(
            "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 10)\n",
            SNAPSHOT,
        )],
        rendered,
    );
}

/// Every message names the problem and shows the usage with both forms (the exact texts of
/// the run-time errors, which the game stops at).
#[test]
fn run_time_messages() {
    let cases = [
        (
            "p = \"pictures/cat.png\"\nn = 3\nx = [1]\ncreate.Picture(\"Cat\", 0, 0, p, n)\n",
            "create.Picture() takes 4 or 6 arguments but 5 were given",
        ),
        (
            "n = 5\ncreate.Picture(\"Cat\", 0, 0, n)\n",
            "argument 4 (path) of create.Picture() must be the picture's file in quotes, got int",
        ),
        (
            "p = \"cat.png\"\ncreate.Picture(\"Cat\", 0, 0, p)\n",
            "there is no picture 'cat.png' in the project",
        ),
        (
            "p = \"broken.png\"\ncreate.Picture(\"Cat\", 0, 0, p)\n",
            "cannot read the picture 'broken.png'",
        ),
        (
            "p = \"cat.gif\"\ncreate.Picture(\"Cat\", 0, 0, p)\n",
            "create.Picture needs a png, jpg, jpeg file, got 'cat.gif'",
        ),
        (
            "w = -10\ncreate.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", w, 5)\n",
            "argument 5 (width) of create.Picture() must be a number above 0, got -10",
        ),
        (
            "h = \"big\"\ncreate.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 5, h)\n",
            "argument 6 (height) of create.Picture() must be a number above 0, got string",
        ),
    ];
    for (src, message) in cases {
        let got = rendered(src);
        assert!(got.contains(message), "{src:?}:\n{got}");
        assert!(
            got.contains("usage: create.Picture(name, x, y, path)\n")
                && got.contains("       create.Picture(name, x, y, path, width, height)\n"),
            "{src:?}:\n{got}"
        );
        assert!(got.contains("example: create.Picture("), "{src:?}:\n{got}");
    }
    let missing = rendered("p = \"cat.png\"\ncreate.Picture(\"Cat\", 0, 0, p)\n");
    assert!(
        missing.contains("did you mean 'pictures/cat.png'?"),
        "{missing}"
    );
    assert!(
        missing.contains("note: paths start at the project folder"),
        "{missing}"
    );
    let case = rendered("p = \"Pictures/Cat.PNG\"\ncreate.Picture(\"Cat\", 0, 0, p)\n");
    assert!(case.contains("did you mean 'pictures/cat.png'?"), "{case}");
}

#[test]
fn murka_check_finds_literal_mistakes() {
    let cases = [
        (
            "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 10)\n",
            "create.Picture() takes 4 or 6 arguments but 5 were given",
        ),
        (
            "create.Picture(\"Cat\", 0, 0)\n",
            "create.Picture() takes 4 or 6 arguments but 3 were given",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"p.png\", 1, 2, 3)\n",
            "create.Picture() takes 4 or 6 arguments but 7 were given",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, 5)\n",
            "argument 4 (path) of create.Picture() must be the picture's file in quotes, got int",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"cat.png\")\n",
            "there is no picture 'cat.png' in the project",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"cat.gif\")\n",
            "create.Picture needs a png, jpg, jpeg file, got 'cat.gif'",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", -10, 5)\n",
            "argument 5 (width) of create.Picture() must be a number above 0, got -10",
        ),
        (
            "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 5, 0)\n",
            "argument 6 (height) of create.Picture() must be a number above 0, got 0",
        ),
        (
            "create.Image(\"Cat\", 0, 0, \"pictures/cat.png\")\n",
            "did you mean create.Picture?",
        ),
        (
            "create.Sprite(\"Cat\", 0, 0, \"pictures/cat.png\")\n",
            "did you mean create.Picture?",
        ),
        (
            "create.Texture(\"Cat\", 0, 0, \"pictures/cat.png\")\n",
            "did you mean create.Picture?",
        ),
        (
            "class Picture\nend\ncreate.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")\n",
            "'Picture' is both an engine object kind and your class",
        ),
    ];
    for (src, message) in cases {
        let got = checked(src);
        assert!(got.contains(message), "{src:?}:\n{got}");
        // The class clash says what to write in its message, like for `create.Square`.
        if !src.starts_with("class") {
            assert!(got.contains("usage:"), "{src:?}:\n{got}");
        }
    }
    // The lowercase spelling is a picture call too: its path is checked.
    let lower = checked("create.picture(\"Cat\", 0, 0, \"cat.png\")\n");
    assert!(
        lower.contains("did you mean 'pictures/cat.png'?"),
        "{lower}"
    );
    let missing = checked("create.Picture(\"Cat\", 0, 0, \"cat.png\")\n");
    assert!(
        missing.contains("did you mean 'pictures/cat.png'?"),
        "{missing}"
    );
    // A picture that exists, a known name and a class named otherwise: no errors.
    let ok = check_project(Box::new(vfs(
        "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\")\nCat.x = 5\n\
         create.class.Picture(\"P\", 0, 0)\n",
    )));
    assert_eq!(ok.errors, 0, "{}", ok.text);
    let ok = check_project(Box::new(vfs(
        "create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 64, 48.5)\nCat.alpha = 50\n",
    )));
    assert_eq!(ok.errors, 0, "{}", ok.text);
}

#[test]
fn every_message_is_snapshotted() {
    // The full text of the most common mistake in `murka check`, so the layout of the two
    // usage lines is pinned.
    let got = checked("create.Picture(\"Cat\", 0, 0, \"pictures/cat.png\", 10)\n");
    let expected = SNAPSHOT;
    if std::env::var_os("MURKA_BLESS").is_some() {
        println!("{got}");
    } else {
        assert_eq!(got, expected);
    }
}
