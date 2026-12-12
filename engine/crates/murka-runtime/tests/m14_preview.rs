//! The scene editor's preview (`docs/scene-editor.md` §5, test plan S4): DrawList snapshots
//! of fixture scenes, drawn without GL, and the measured boxes.

use std::rc::Rc;

use murka_core::vfs::{MemoryVfs, Vfs};
use murka_runtime::{Override, ScenePreview};

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const MSCN: &str = "mscn 1\nnode Root: Node\n    node Floor: GameObject\n        y = -300\n        \
    size = [1280, 40]\n        shape = \"Square\"\n    end\nend\n";

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut writer = e.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| [255u8, 0, 0, 255]).collect();
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn preview(main: &str, more: &[(&str, &str)]) -> (ScenePreview, String) {
    let mut v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", MSCN)
        .unwrap()
        .with_file("main.murka", "")
        .unwrap()
        .with_file("pictures/cat.png", png(32, 24))
        .unwrap();
    for (p, t) in more {
        v = v.with_file(p, *t).unwrap();
    }
    let base: Rc<dyn Vfs> = Rc::new(v);
    let mut p = ScenePreview::new(base);
    // The editor's unsaved text is laid over the file.
    let json = p.load(&[("main.murka".to_owned(), main.to_owned())], "Main");
    eprintln!("{:?}", p.take_log());
    (p, json)
}

/// Snapshot lines without the header.
fn items(p: &ScenePreview) -> Vec<String> {
    p.snapshot(0.0, 0.0)
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

const SCENE: &str = "\
camera.x = 100
camera.zoom = 2
create.Square(\"Box\", -100, 50, 40, 30)
Box.rotation = 30
Box.color = RGB(0, 0, 255)
create.Circle(\"Ball\", 0, 0, 10)
create.Picture(\"Cat\", 200, 0, \"pictures/cat.png\")
create.Picture(\"Big\", 0, 100, \"pictures/cat.png\", 64, 48)
create.Picture(\"Lost\", 0, -100, \"pictures/lost.png\")
create.Text(\"Score\", 0, 300, 2, RGB(255, 255, 255), \"Hi\")
Score.fixed = true
create.Square(\"Box\", 50, 50, 10, 10)
create.class.Hero(\"Hero\", 300, 300)
create.class.Ghost(\"Ghost\", -300, 300)
func ready()
    create.Square(\"Hidden\", 0, 0, 5, 5)
end
";

const CLASSES: &str = "class Hero\n    size = 20, 30\n    color = RGB(0, 255, 0)\n    shape = \"Circle\"\nend\nclass Ghost\nend\n";

#[test]
fn draw_list_of_a_scene() {
    let (p, json) = preview(SCENE, &[("hero.murka", CLASSES)]);
    let lines = items(&p);
    let names: Vec<&str> = lines
        .iter()
        .map(|l| l.split('"').nth(1).unwrap_or(""))
        .collect();
    // The `.mscn` objects first, then the code objects in file order, fixed ones last.
    let mut order: Vec<&str> = names.clone();
    order.dedup();
    assert_eq!(
        order,
        vec![
            "Floor", "Box", "Ball", "Cat", "Big", "Lost", "Box", "Hero", "Ghost", "Score"
        ]
    );
    assert_eq!(names.first(), Some(&"Floor"));
    assert_eq!(names.last(), Some(&"Score"));
    assert!(!names.contains(&"Hidden"));
    let find = |name: &str| {
        lines
            .iter()
            .find(|l| l.contains(&format!("\"{name}\"")))
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        find("Box").contains("rect") && find("Box").contains("#0000ffff"),
        "{}",
        find("Box")
    );
    assert!(find("Ball").contains("circle"), "{}", find("Ball"));
    assert!(
        find("Cat").contains("sprite \"pictures/cat.png\" at (200, 0) size (32, 24)"),
        "{}",
        find("Cat")
    );
    assert!(find("Big").contains("size (64, 48)"), "{}", find("Big"));
    // A missing picture: a grey placeholder box.
    assert!(
        find("Lost").contains("rect") && find("Lost").contains("size (100, 100)"),
        "{}",
        find("Lost")
    );
    // Class body values; a class without shape or picture: a faint box and a dashed outline.
    assert!(find("Hero").contains("circle"), "{}", find("Hero"));
    assert!(
        lines
            .iter()
            .filter(|l| l.contains("\"Ghost\"") && l.contains("line"))
            .count()
            > 4
    );
    // The fixed text is placed relative to the start camera (100, 0, zoom 2), in the world.
    let score = find("Score");
    assert!(
        score.starts_with("world") && score.contains("at (100, 150)"),
        "{score}"
    );
    // The document has the measured boxes.
    assert!(json.contains("\"name\":\"Cat\",\"ident\":true,\"line\":7,\"firstLine\":7,\"lastLine\":7,\"x\":200,\"y\":0,\"w\":32,\"h\":24"), "{json}");
    assert!(
        json.contains("\"name\":\"Lost\"") && json.contains("picture not found"),
        "{json}"
    );
    assert!(json.contains("\"name\":\"Score\",\"ident\":true,\"line\":10,\"firstLine\":10,\"lastLine\":11,\"x\":100,\"y\":150"), "{json}");
    assert!(json.contains("\"name\":\"Hero\",\"ident\":true,\"line\":13,\"firstLine\":13,\"lastLine\":13,\"x\":300,\"y\":300,\"w\":20,\"h\":30,\"rotation\":0,\"circle\":true"), "{json}");
}

#[test]
fn group_members_get_only_the_first_ones_lines() {
    let src = "create.Square(\"Coin\", 0, 0, 10, 10)\nCoin.alpha = 50\ncreate.Square(\"Coin\", 20, 0, 10, 10)\nCoin.rotation = 45\n";
    let (p, _) = preview(src, &[]);
    let lines = items(&p);
    let coins: Vec<&String> = lines.iter().filter(|l| l.contains("\"Coin\"")).collect();
    assert_eq!(coins.len(), 2);
    assert!(coins[0].contains("#ffffff80"), "{}", coins[0]);
    // The second Coin's line (it would change the first Coin at run time) is not applied.
    assert!(
        coins[1].contains("#ffffffff") && coins[1].contains("rot 0"),
        "{}",
        coins[1]
    );
}

#[test]
fn override_moves_one_object_until_cleared() {
    let src = "create.Square(\"A\", 0, 0, 10, 10)\ncreate.Text(\"T\", 0, 100, 1, RGB(1, 1, 1), \"Hello\")\n";
    let (mut p, _) = preview(src, &[]);
    let before = items(&p);
    let b = p.boxes();
    p.set_override(Override {
        index: 0,
        x: 50.0,
        y: 60.0,
        w: 20.0,
        h: 40.0,
        rotation: 10.0,
    });
    let moved = items(&p);
    let a = moved.iter().find(|l| l.contains("\"A\"")).unwrap();
    assert!(a.contains("at (50, 60) size (20, 40)"), "{a}");
    // A text gets the scale of the box's height.
    p.set_override(Override {
        index: 1,
        x: 0.0,
        y: 100.0,
        w: b[1].w * 2.0,
        h: b[1].h * 2.0,
        rotation: 0.0,
    });
    let t = p.boxes()[1];
    assert!((t.h - b[1].h * 2.0).abs() < 0.01, "{t:?} {:?}", b[1]);
    p.clear_override();
    assert_eq!(items(&p), before);
}

#[test]
fn a_scene_with_errors_draws_its_file_objects() {
    let (p, json) = preview("create.Square(\"A\", 0, 0\n", &[]);
    assert!(json.starts_with("{\"status\":\"parseError\""), "{json}");
    let lines = items(&p);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("\"Floor\""));
}
