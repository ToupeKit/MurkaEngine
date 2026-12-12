//! M14 tester: preview behaviours around pictures and the grid.

use std::rc::Rc;

use murka_core::vfs::{MemoryVfs, Vfs};
use murka_runtime::{EditorGrid, ScenePreview};

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        writer
            .write_image_data(&vec![128u8; (w * h) as usize])
            .unwrap();
    }
    out
}

fn preview(main: &str, files: Vec<(&str, Vec<u8>)>) -> (ScenePreview, String) {
    let mut v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", "")
        .unwrap();
    for (p, b) in files {
        v = v.with_file(p, b).unwrap();
    }
    let base: Rc<dyn Vfs> = Rc::new(v);
    let mut p = ScenePreview::new(base);
    let json = p.load(&[("main.murka".to_owned(), main.to_owned())], "Main");
    (p, json)
}

fn lines(p: &ScenePreview) -> Vec<String> {
    p.snapshot(0.0, 0.0)
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

/// A picture wider or higher than 2048 px (a normal 2340x1080 phone screenshot) is a
/// normal sprite of its own size.
#[test]
fn picture_wider_than_2048_is_a_sprite() {
    let (p, json) = preview(
        "create.Picture(\"Shot\", 0, 0, \"pictures/shot.png\")\n",
        vec![("pictures/shot.png", png(2340, 1080))],
    );
    let l = lines(&p);
    let shot = l.iter().find(|s| s.contains("\"Shot\"")).unwrap();
    assert!(shot.contains("sprite"), "{shot}");
    assert!(
        json.contains("\"w\":2340,\"h\":1080") && json.contains("\"warnings\":[]"),
        "{json}"
    );
}

/// A picture that cannot be read stays a placeholder, and the scene document says why.
#[test]
fn unreadable_picture_gets_a_reason_in_the_scene_document() {
    unreadable_missing_and_corrupt();
    let (mut p, json) = preview(
        "create.Picture(\"Bad\", 0, 0, \"pictures/bad.png\")\ncreate.Picture(\"Huge\", 0, 100, \"pictures/huge.png\")\n",
        vec![
            ("pictures/bad.png", b"nope".to_vec()),
            ("pictures/huge.png", png(16385, 1)),
        ],
    );
    assert!(
        json.contains("cannot read the picture 'pictures/bad.png'")
            && json.contains("not a PNG or JPEG"),
        "{json}"
    );
    assert!(
        json.contains("cannot read the picture 'pictures/huge.png'") && json.contains("16384"),
        "{json}"
    );
    let log = p.take_log().join("\n");
    assert!(log.contains("pictures/bad.png"), "{log}");
}

#[test]
fn hidden_objects_and_groups_in_the_preview() {
    let src = "create.Square(\"A\", 0, 0, 10, 10)\nA.visible = false\ncreate.Square(\"G\", 1, 1, 5, 5)\nG.visible = false\ncreate.Square(\"G\", 2, 2, 5, 5)\nif true then\n    create.Square(\"Hid\", 0, 0, 1, 1)\nend\n";
    let (p, _) = preview(src, vec![]);
    let l = lines(&p);
    // `visible = false` hides A; the first G is hidden by its line; the second G is drawn
    // (its line value is not applied to it) -- and "Hid" is not drawn at all.
    assert!(!l.iter().any(|s| s.contains("\"A\"")), "{l:?}");
    assert!(!l.iter().any(|s| s.contains("\"Hid\"")), "{l:?}");
    assert_eq!(l.iter().filter(|s| s.contains("\"G\"")).count(), 1, "{l:?}");
}

#[test]
fn hostile_view_numbers_do_not_panic() {
    let (mut p, _) = preview(
        "create.Square(\"A\", 0, 0, 10, 10)\ncreate.Text(\"T\", 0, 0, 1, \"#fff\", \"x\")\n",
        vec![],
    );
    p.set_grid(Some(EditorGrid {
        step: 0.0001,
        base: 0.0001,
        weak: 0,
        strong: 0,
        axis: 0,
        line_px: 1.0,
        axis_px: 1.0,
    }));
    for (x, y) in [
        (f64::NAN, 0.0),
        (1e300, -1e300),
        (f64::INFINITY, f64::NEG_INFINITY),
    ] {
        let _ = p.snapshot(x, y);
    }
    p.set_override(murka_runtime::Override {
        index: 99,
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
        rotation: 0.0,
    });
    p.set_override(murka_runtime::Override {
        index: 0,
        x: f64::NAN,
        y: 0.0,
        w: -5.0,
        h: 0.0,
        rotation: f64::INFINITY,
    });
    let _ = p.snapshot(0.0, 0.0);
    let _ = p.boxes();
    p.set_override(murka_runtime::Override {
        index: 1,
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
        rotation: 0.0,
    });
    let _ = p.boxes();
    p.clear_override();
}

#[test]
fn class_object_without_class_is_a_placeholder_and_not_a_panic() {
    let (p, json) = preview(
        "create.class.Nope(\"N\", 0, 0)\ncreate.Square(\"S\", 0, 0, 1, 1)\n",
        vec![],
    );
    let _ = lines(&p);
    assert!(json.contains("\"S\""), "{json}");
}

#[test]
fn big_scene_loads() {
    let mut src = String::new();
    for i in 0..1500 {
        src.push_str(&format!("create.Square(\"O{i}\", {i}, 0, 5, 5)\n"));
    }
    let t = std::time::Instant::now();
    let (p, _) = preview(&src, vec![]);
    eprintln!("1500 objects preview load: {} ms", t.elapsed().as_millis());
    assert_eq!(lines(&p).len(), 1500);
}

/// Missing and corrupt pictures: each object's own `warnings` carries the loader's reason.
fn unreadable_missing_and_corrupt() {
    let mut bad = png(4, 4);
    bad.truncate(30);
    let (_p, json) = preview(
        "create.Picture(\"Gone\", 0, 0, \"pictures/gone.png\")\ncreate.Picture(\"Corrupt\", 0, 100, \"pictures/corrupt.png\")\n",
        vec![("pictures/corrupt.png", bad)],
    );
    let object = |name: &str| {
        let at = json.find(&format!("\"name\":\"{name}\"")).unwrap();
        let rest = &json[at..];
        let w = rest.find("\"warnings\":").unwrap();
        rest[w..].split(']').next().unwrap().to_owned()
    };
    let gone = object("Gone");
    assert!(
        gone.contains("cannot read the picture 'pictures/gone.png'"),
        "{gone}"
    );
    let corrupt = object("Corrupt");
    assert!(
        corrupt.contains("cannot read the picture 'pictures/corrupt.png'"),
        "{corrupt}"
    );
}
