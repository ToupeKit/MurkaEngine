//! M15.1 part S (`docs/m15.1.md` §7, §11): Scroll and Joystick in the scene editor — the
//! scene document (`members`, `memberOf`, a member's `fixed`, the design orientation) and the
//! edit operations the editor sends for them.

use std::rc::Rc;

use murka_core::scenecode::{Op, Project, scene_json};
use murka_core::vfs::{MemoryVfs, Vfs};

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const AUTO_MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    display = {width: 720, height: 1280, orientation: \"auto\"}\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

fn vfs_with(manifest: &str, script: &str) -> Rc<dyn Vfs> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", manifest)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", script)
        .unwrap();
    Rc::new(vfs)
}

fn json(script: &str) -> String {
    scene_json(vfs_with(MANIFEST, script), "Main")
}

/// The JSON text of object `i` (from its `"i":` to the next object).
fn object(json: &str, i: usize) -> String {
    let start = json
        .find(&format!("{{\"i\":{i},"))
        .unwrap_or_else(|| panic!("no object {i} in {json}"));
    let rest = &json[start + 1..];
    let end = rest.find("{\"i\":").unwrap_or(rest.len());
    json[start..start + 1 + end].to_owned()
}

fn edit(script: &str, op: &str) -> Result<String, String> {
    let p = Project::open(vfs_with(MANIFEST, script)).unwrap();
    let op = Op::parse(op).unwrap();
    match p.edit("Main", &op) {
        Ok(result) => Ok(result
            .files
            .into_iter()
            .find(|(path, _)| path == "main.murka")
            .map(|(_, t)| t)
            .unwrap_or_else(|| script.to_owned())),
        Err(e) => Err(format!("{e:?}")),
    }
}

const SHOP: &str = "\
create.Scroll(\"Shop\", 0, 0, 400, 600)
Shop.objects = \"Skin\", \"Ball\", \"Move\", \"Other\", \"Later\"
create.Square(\"Skin\", 0, 100, 50, 50)
create.Square(\"Skin\", 0, -100, 50, 50)
create.Square(\"Ball\", 0, 0, 10, 10)
Ball.type = dynamic
create.Joystick(\"Move\", 0, 0, 100, 100, 40)
create.Scroll(\"Other\", 0, 0, 100, 100)
Other.objects = \"Skin\", \"Free\"
create.Square(\"Free\", 300, 0, 10, 10)
create.Square(\"Later\", 0, -400, 10, 10)
";

#[test]
fn a_scroll_lists_its_members_and_members_name_their_scroll() {
    let j = json(SHOP);
    // Both Skins join (a name is a rule for every object with it); a body, a joystick and
    // another scroll never do.
    assert!(
        object(&j, 0).contains("\"members\":[1,2,7]"),
        "{}",
        object(&j, 0)
    );
    assert!(object(&j, 1).contains("\"memberOf\":0"), "{j}");
    assert!(object(&j, 2).contains("\"memberOf\":0"), "{j}");
    for i in [3, 4, 5] {
        assert!(!object(&j, i).contains("memberOf"), "{}", object(&j, i));
    }
    // The first scroll that names an object keeps it; the second scroll gets the rest.
    assert!(
        object(&j, 5).contains("\"members\":[6]"),
        "{}",
        object(&j, 5)
    );
    assert!(object(&j, 6).contains("\"memberOf\":5"), "{j}");
    // Objects that are not scrolls have no member list.
    assert!(!object(&j, 1).contains("\"members\""), "{j}");
}

#[test]
fn a_scroll_whose_objects_are_code_has_no_members() {
    let j = json(
        "create.Scroll(\"Shop\", 0, 0, 400, 600)\nShop.objects = names\ncreate.Square(\"A\", 0, 0, 5, 5)\n",
    );
    assert!(object(&j, 0).contains("\"members\":[]"), "{j}");
    assert!(object(&j, 0).contains("\"objects\":{\"line\":2"), "{j}");
    assert!(!object(&j, 1).contains("memberOf"), "{j}");
}

#[test]
fn a_member_is_drawn_in_its_scrolls_space() {
    let j = json(
        "create.Scroll(\"Menu\", 0, 0, 400, 600)\nMenu.fixed = true\nMenu.objects = \"A\", \"B\"\n\
         create.Square(\"A\", 0, 0, 5, 5)\ncreate.Square(\"B\", 0, 0, 5, 5)\nB.fixed = false\n\
         create.Scroll(\"World\", 0, 0, 400, 600)\nWorld.objects = \"C\"\n\
         create.Square(\"C\", 0, 0, 5, 5)\nC.fixed = true\n",
    );
    // A member's own `fixed` does not count (its prop is still shown as written).
    assert!(object(&j, 1).contains("\"fixed\":true"), "{j}");
    assert!(object(&j, 2).contains("\"fixed\":true"), "{j}");
    assert!(object(&j, 4).contains("\"fixed\":false"), "{j}");
    let c = object(&j, 4);
    assert!(
        c.contains("\"props\":{") && c.contains("\"fixed\":true"),
        "{c}"
    );
}

#[test]
fn the_design_says_the_orientation() {
    let j = json("");
    assert!(j.contains("\"orientation\":\"portrait\""), "{j}");
    let j = scene_json(vfs_with(AUTO_MANIFEST, ""), "Main");
    assert!(
        j.contains(
            "\"design\":{\"w\":720,\"h\":1280,\"stretch\":\"expand\",\"orientation\":\"auto\"}"
        ),
        "{j}"
    );
}

#[test]
fn add_joystick_with_fixed_writes_the_fixed_line() {
    // Answer 98a: the editor's "+ Add → Joystick" sends `fixed: true`.
    let added = edit(
        "",
        "{op: \"add\", kind: \"Joystick\", props: {x: 0, y: -200, fixed: true}}",
    )
    .unwrap();
    assert_eq!(
        added,
        "create.Joystick(\"Joystick1\", 0, -200, 400, 400, 100)\nJoystick1.fixed = true\n"
    );
    let j = json(&added);
    assert!(object(&j, 0).contains("\"fixed\":true"), "{j}");
    // The switch turns it off: the line goes (false is the default).
    let off = edit(
        &added,
        "{op: \"set\", index: 0, name: \"Joystick1\", props: {fixed: false}}",
    )
    .unwrap();
    assert_eq!(
        off,
        "create.Joystick(\"Joystick1\", 0, -200, 400, 400, 100)\n"
    );
}

#[test]
fn add_scroll_writes_the_default_size() {
    let added = edit("", "{op: \"add\", kind: \"Scroll\", props: {x: 10, y: 20}}").unwrap();
    assert_eq!(added, "create.Scroll(\"Scroll1\", 10, 20, 400, 600)\n");
}

#[test]
fn the_objects_line_comes_right_after_the_create_line() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\nShop.color = RGB(10, 20, 30)\n\
        create.Square(\"A\", 0, 0, 5, 5)\ncreate.Square(\"B\", 0, 0, 5, 5)\n";
    let set = edit(
        script,
        "{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"A\", \"B\"]}}",
    )
    .unwrap();
    assert_eq!(
        set,
        "create.Scroll(\"Shop\", 0, 0, 400, 600)\nShop.objects = \"A\", \"B\"\n\
         Shop.color = RGB(10, 20, 30)\ncreate.Square(\"A\", 0, 0, 5, 5)\n\
         create.Square(\"B\", 0, 0, 5, 5)\n"
    );
    let j = json(&set);
    assert!(object(&j, 0).contains("\"members\":[1,2]"), "{j}");
    // Changing the list replaces the literal; an empty list removes the line.
    let one = edit(
        &set,
        "{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"B\"]}}",
    )
    .unwrap();
    assert!(one.contains("Shop.objects = \"B\"\n"), "{one}");
    let none = edit(
        &set,
        "{op: \"set\", index: 0, name: \"Shop\", props: {objects: nil}}",
    )
    .unwrap();
    assert!(!none.contains("objects"), "{none}");
}

#[test]
fn scroll_panel_values_are_written_bare_and_back_to_default_removes_them() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\n";
    let set = edit(
        script,
        "{op: \"set\", index: 0, name: \"Shop\", props: {direction: \"both\", deadzone: 25, \
         momentum: false, fixed: true}}",
    )
    .unwrap();
    for line in [
        "Shop.direction = both\n",
        "Shop.deadzone = 25\n",
        "Shop.momentum = false\n",
        "Shop.fixed = true\n",
    ] {
        assert!(set.contains(line), "{line} in {set}");
    }
    let back = edit(
        &set,
        "{op: \"set\", index: 0, name: \"Shop\", props: {direction: \"vertical\", deadzone: 10, \
         momentum: true, fixed: false}}",
    )
    .unwrap();
    assert_eq!(back, script);
}

#[test]
fn joystick_colors_keep_their_default_alpha() {
    // The color dialog has no alpha: the base (30 %) and the knob (70 %) stay translucent.
    let script = "create.Joystick(\"Move\", 0, 0, 400, 400, 100)\n";
    let set = edit(
        script,
        "{op: \"set\", index: 0, name: \"Move\", props: {color: [255, 0, 0], \"knob.color\": \
         [0, 0, 255], \"knob.picture\": \"pictures/knob.png\"}}",
    )
    .unwrap();
    assert!(set.contains("Move.color = RGBA(255, 0, 0, 30)\n"), "{set}");
    assert!(
        set.contains("Move.knob.color = RGBA(0, 0, 255, 70)\n"),
        "{set}"
    );
    assert!(
        set.contains("Move.knob.texture = load.texture(\"pictures/knob.png\")\n"),
        "{set}"
    );
}
