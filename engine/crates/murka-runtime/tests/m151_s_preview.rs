//! M15.1 part S (`docs/m15.1.md` §11): the scene editor's preview of `Scroll` and `Joystick`
//! objects — members clipped in their scroll, boxes in the scroll's space, outlined areas and
//! ghost joysticks.

use std::rc::Rc;

use murka_core::scenecode::ObjectBox;
use murka_core::vfs::{MemoryVfs, Vfs};
use murka_runtime::{Override, ScenePreview};

const MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
    mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n";

fn preview(main: &str) -> (ScenePreview, String) {
    let v = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", "")
        .unwrap();
    let base: Rc<dyn Vfs> = Rc::new(v);
    let mut p = ScenePreview::new(base);
    let json = p.load(&[("main.murka".to_owned(), main.to_owned())], "Main");
    eprintln!("{:?}", p.take_log());
    (p, json)
}

fn items(p: &ScenePreview) -> Vec<String> {
    p.snapshot(0.0, 0.0)
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

fn find(items: &[String], what: &str) -> usize {
    items
        .iter()
        .position(|l| l.contains(what))
        .unwrap_or_else(|| panic!("no '{what}' in\n{}", items.join("\n")))
}

fn approx(b: &ObjectBox, x: f64, y: f64, w: f64, h: f64) -> bool {
    (b.x - x).abs() < 1e-6
        && (b.y - y).abs() < 1e-6
        && (b.w - w).abs() < 1e-6
        && (b.h - h).abs() < 1e-6
}

const SHOP: &str = "\
create.Scroll(\"Shop\", 100, 0, 400, 200)
Shop.objects = \"A\"
create.Square(\"A\", 150, -30, 50, 50)
create.Square(\"Far\", 150, -300, 50, 50)
Shop.objects = \"A\", \"Far\"
create.Square(\"After\", 0, 0, 10, 10)
";

#[test]
fn members_are_drawn_clipped_in_their_scroll() {
    let (p, json) = preview(SHOP);
    assert!(json.contains("\"members\":[1]"), "{json}");
    let it = items(&p);
    let clip = find(&it, "\"Shop\" clip (-100, -100) to (300, 100)");
    let a = find(&it, "\"A\" rect at (150, -30)");
    let end = find(&it, "\"Shop\" end clip");
    let after = find(&it, "\"After\" rect");
    assert!(clip < a && a < end && end < after, "{}", it.join("\n"));
    // The see-through scroll gets a dashed outline (after its clip, so it is not cut).
    let outline = find(&it, "\"Shop\" line (-100, -100)");
    assert!(outline > end, "{}", it.join("\n"));
    // Members keep the coordinates of the code (scroll at its start).
    let boxes = p.boxes();
    assert!(
        approx(&boxes[1], 150.0, -30.0, 50.0, 50.0),
        "{:?}",
        boxes[1]
    );
    assert!(
        approx(&boxes[0], 100.0, 0.0, 400.0, 200.0),
        "{:?}",
        boxes[0]
    );
}

#[test]
fn a_scroll_with_a_background_is_not_outlined() {
    let (p, _) = preview("create.Scroll(\"Shop\", 0, 0, 400, 200)\nShop.color = RGB(0, 0, 255)\n");
    let it = items(&p);
    find(&it, "\"Shop\" rect at (0, 0) size (400, 200)");
    assert!(
        !it.iter().any(|l| l.contains(" line ")),
        "{}",
        it.join("\n")
    );
}

#[test]
fn members_of_a_fixed_scroll_are_placed_by_the_start_camera() {
    let (p, json) = preview(
        "camera.x = 1000\ncamera.zoom = 2\ncreate.Scroll(\"Menu\", 0, 0, 400, 200)\n\
         Menu.fixed = true\nMenu.objects = \"B\"\ncreate.Square(\"B\", 100, 40, 20, 20)\n",
    );
    // The member is drawn in the scroll's (screen) space: its own fixed does not count.
    assert!(json.contains("\"memberOf\":0"), "{json}");
    let boxes = p.boxes();
    assert!(
        approx(&boxes[1], 1050.0, 20.0, 10.0, 10.0),
        "{:?}",
        boxes[1]
    );
    assert!(
        approx(&boxes[0], 1000.0, 0.0, 200.0, 100.0),
        "{:?}",
        boxes[0]
    );
}

#[test]
fn dragging_a_member_draws_it_where_the_finger_is() {
    let (mut p, _) = preview(SHOP);
    p.set_override(Override {
        index: 1,
        x: 120.0,
        y: 10.0,
        w: 60.0,
        h: 40.0,
        rotation: 0.0,
    });
    let it = items(&p);
    find(&it, "\"A\" rect at (120, 10) size (60, 40)");
    p.clear_override();
    let it = items(&p);
    find(&it, "\"A\" rect at (150, -30) size (50, 50)");
}

#[test]
fn joysticks_show_their_base_knob_and_outlined_area() {
    let (p, _) = preview(
        "create.Joystick(\"Move\", -300, 0, 200, 200, 50)\nMove.knob.size = 40\n\
         create.Joystick(\"Aim\", 300, 0, 200, 100, 50)\nAim.type = dynamic\n\
         create.Joystick(\"Look\", 0, 200, 100, 100, 30)\nLook.type = following\nLook.alpha = 50\n",
    );
    let it = items(&p);
    let base = find(&it, "\"Move\" circle at (-300, 0) r 50 #ffffff4d");
    let knob = find(&it, "\"Move\" circle at (-300, 0) r 20 #ffffffb3");
    let area = find(&it, "\"Move\" line (-400, -100)");
    assert!(base < knob && knob < area, "{}", it.join("\n"));
    // Hidden in the game until touched: a ghost at half the alpha, at rest in the center.
    find(&it, "\"Aim\" circle at (300, 0) r 50 #ffffff26");
    find(&it, "\"Aim\" circle at (300, 0) r 25 #ffffff59");
    find(&it, "\"Aim\" line (200, -50)");
    find(&it, "\"Look\" circle at (0, 200) r 30 #ffffff13");
    // The box is the touch area (upright).
    let boxes = p.boxes();
    assert!(
        approx(&boxes[1], 300.0, 0.0, 200.0, 100.0),
        "{:?}",
        boxes[1]
    );
    assert!(!boxes[1].circle && boxes[1].rotation == 0.0);
}

#[test]
fn a_missing_knob_picture_keeps_the_default_knob() {
    let (p, json) = preview(
        "create.Joystick(\"Move\", 0, 0, 200, 200, 50)\nMove.knob.texture = load.texture(\"pictures/no.png\")\n",
    );
    assert!(json.contains("picture not found"), "{json}");
    let it = items(&p);
    find(&it, "\"Move\" circle at (0, 0) r 50 #ffffff4d");
    find(&it, "\"Move\" circle at (0, 0) r 25 #ffffffb3");
}
