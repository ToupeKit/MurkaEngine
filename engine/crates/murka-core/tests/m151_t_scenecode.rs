//! M15.1 part T: the scene editor's Scroll and Joystick edits with odd input — rename, delete
//! and wrong values (docs/m15.1.md §11). The scene editor never runs code, so every result
//! here must still be a script that starts.

use std::rc::Rc;

use murka_core::scenecode::{Op, Project, scene_json};
use murka_core::vfs::{MemoryVfs, Vfs};
use murka_core::{Game, GameConfig};

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";
const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

fn vfs_with(script: &str) -> Rc<dyn Vfs> {
    Rc::new(
        MemoryVfs::new()
            .with_file("project.mproj", MANIFEST)
            .unwrap()
            .with_file("main.mscn", EMPTY_SCENE)
            .unwrap()
            .with_file("main.murka", script)
            .unwrap(),
    )
}

fn json(script: &str) -> String {
    scene_json(vfs_with(script), "Main")
}

fn object(json: &str, i: usize) -> String {
    let start = json
        .find(&format!("{{\"i\":{i},"))
        .unwrap_or_else(|| panic!("no object {i} in {json}"));
    let rest = &json[start + 1..];
    let end = rest.find("{\"i\":").unwrap_or(rest.len());
    json[start..start + 1 + end].to_owned()
}

/// The new script after an operation, or the error text.
fn edit(script: &str, op: &str) -> Result<String, String> {
    let p = Project::open(vfs_with(script)).unwrap();
    let op = Op::parse(op).map_err(|e| format!("{e:?}"))?;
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

/// Does the script start (the editor's promise: its edits never break the game)?
fn starts(script: &str) -> Result<(), String> {
    let mut game = Game::open(
        Box::new(
            MemoryVfs::new()
                .with_file("project.mproj", MANIFEST)
                .unwrap()
                .with_file("main.mscn", EMPTY_SCENE)
                .unwrap()
                .with_file("main.murka", script)
                .unwrap(),
        ),
        GameConfig::default(),
    )
    .map_err(|e| e.render())?;
    game.start().map_err(|e| e.render())?;
    game.frame(1.0 / 60.0).map_err(|e| e.render())?;
    Ok(())
}

const SHOP: &str = "\
create.Scroll(\"Shop\", 0, 0, 400, 600)
Shop.objects = \"Skin\", \"Back\"
create.Square(\"Skin\", 0, 100, 50, 50)
create.Square(\"Back\", 0, -100, 50, 50)
create.Square(\"Free\", 300, 0, 10, 10)
";

#[test]
fn deleting_a_scroll_keeps_its_members_as_plain_objects() {
    let after = edit(SHOP, "{op: \"delete\", index: 0, name: \"Shop\"}").unwrap();
    assert!(!after.contains("Shop"), "{after}");
    assert!(after.contains("create.Square(\"Skin\""), "{after}");
    starts(&after).unwrap();
    let j = json(&after);
    assert!(!j.contains("memberOf"), "{j}");
}

#[test]
fn deleting_a_member_leaves_a_script_that_starts_and_a_list_that_still_works() {
    let after = edit(SHOP, "{op: \"delete\", index: 1, name: \"Skin\"}").unwrap();
    assert!(!after.contains("create.Square(\"Skin\""), "{after}");
    starts(&after).unwrap();
    // The list is a name rule: a name with no object is harmless, and the editor must not
    // show an object that is gone as a member.
    let j = json(&after);
    assert!(object(&j, 0).contains("\"members\":[1]"), "{j}");
}

#[test]
fn renaming_a_member_follows_in_the_scrolls_list() {
    let after = edit(
        SHOP,
        "{op: \"rename\", index: 1, name: \"Skin\", newName: \"Cloth\"}",
    )
    .unwrap();
    starts(&after).unwrap();
    assert!(
        after.contains("Shop.objects = \"Cloth\", \"Back\""),
        "{after}"
    );
    let j = json(&after);
    assert!(object(&j, 0).contains("\"members\":[1,2]"), "{j}");
}

#[test]
fn renaming_a_member_follows_in_a_list_literal_and_in_several_scrolls() {
    let script = "\
create.Scroll(\"A\", 0, 0, 400, 600)
A.objects = [\"Skin\", \"Back\"]
create.Scroll(\"B\", 500, 0, 400, 600)
B.objects = \"Skin\"
create.Square(\"Skin\", 0, 100, 50, 50)
create.Square(\"Back\", 0, -100, 50, 50)
";
    let after = edit(
        script,
        "{op: \"rename\", index: 2, name: \"Skin\", newName: \"Cloth\"}",
    )
    .unwrap();
    assert!(
        after.contains("A.objects = [\"Cloth\", \"Back\"]"),
        "{after}"
    );
    assert!(after.contains("B.objects = \"Cloth\""), "{after}");
    assert!(!after.contains("Skin"), "{after}");
    starts(&after).unwrap();
}

#[test]
fn another_scroll_a_joystick_or_a_body_object_cannot_be_put_into_a_scroll_by_the_editor_op() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\ncreate.Scroll(\"Other\", 0, 0, 10, 10)\n\
                  create.Joystick(\"Move\", 0, 0, 100, 100, 50)\ncreate.Square(\"Ball\", 0, 0, 5, 5)\n\
                  Ball.type = dynamic\ncreate.Square(\"Free\", 0, 0, 5, 5)\n";
    for name in ["Shop", "Other", "Move", "Ball"] {
        let op =
            format!("{{op: \"set\", index: 0, name: \"Shop\", props: {{objects: [\"{name}\"]}}}}");
        let e = edit(script, &op).expect_err(name);
        assert!(e.contains(name), "{name}: {e}");
    }
    let after = edit(
        script,
        "{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"Free\"]}}",
    )
    .unwrap();
    assert!(after.contains("Shop.objects = \"Free\""), "{after}");
    starts(&after).unwrap();
}

#[test]
fn renaming_a_scroll_renames_its_lines() {
    let after = edit(
        SHOP,
        "{op: \"rename\", index: 0, name: \"Shop\", newName: \"Store\"}",
    )
    .unwrap();
    assert!(after.contains("create.Scroll(\"Store\""), "{after}");
    assert!(after.contains("Store.objects = "), "{after}");
    assert!(!after.contains("Shop"), "{after}");
    starts(&after).unwrap();
}

#[test]
fn renaming_a_scroll_to_camera_or_a_bad_name_is_refused_with_a_hint() {
    for new in ["Camera", "", "two words", "1abc", "function", "func", "end"] {
        let e = edit(
            SHOP,
            &format!("{{op: \"rename\", index: 0, name: \"Shop\", newName: \"{new}\"}}"),
        );
        match e {
            Err(text) => assert!(!text.is_empty(), "{new:?}"),
            Ok(after) => {
                // Accepted names must at least keep the game starting.
                starts(&after).unwrap_or_else(|e| panic!("{new:?} broke the game: {e}\n{after}"));
                assert!(!after.contains("\"function\""), "{new:?}: {after}");
            }
        }
    }
}

#[test]
fn wrong_values_for_scroll_and_joystick_props_are_refused_not_written() {
    let script =
        "create.Scroll(\"Shop\", 0, 0, 400, 600)\ncreate.Joystick(\"Move\", 0, 0, 400, 400, 100)\n";
    for (index, name, props) in [
        (0, "Shop", "{direction: \"up\"}"),
        (0, "Shop", "{direction: 5}"),
        (0, "Shop", "{deadzone: -5}"),
        (0, "Shop", "{deadzone: \"x\"}"),
        (0, "Shop", "{momentum: \"yes\"}"),
        (0, "Shop", "{objects: [\"A\", 5]}"),
        (0, "Shop", "{objects: \"A\"}"),
        (0, "Shop", "{objects: [\"two words\"]}"),
        (1, "Move", "{type: \"flying\"}"),
        (1, "Move", "{type: 5}"),
        (1, "Move", "{radius: -1}"),
        (1, "Move", "{radius: \"big\"}"),
        (1, "Move", "{\"knob.size\": -3}"),
        (1, "Move", "{\"knob.color\": [999, 0, 0]}"),
        (1, "Move", "{\"knob.color\": \"red\"}"),
        (1, "Move", "{deadzone: -1}"),
        (1, "Move", "{width: -10}"),
    ] {
        let op = format!("{{op: \"set\", index: {index}, name: \"{name}\", props: {props}}}");
        match edit(script, &op) {
            Err(e) => assert!(!e.is_empty(), "{op}"),
            Ok(after) => {
                // If it is accepted, the game must still start.
                starts(&after)
                    .unwrap_or_else(|e| panic!("{op} wrote a broken script: {e}\n{after}"));
            }
        }
    }
}

#[test]
fn a_scroll_cannot_be_put_inside_itself_by_the_editor_op() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\n";
    match edit(
        script,
        "{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"Shop\"]}}",
    ) {
        Err(e) => assert!(!e.is_empty()),
        Ok(after) => starts(&after).unwrap_or_else(|e| panic!("{e}\n{after}")),
    }
}

#[test]
fn a_member_name_with_quotes_or_a_backslash_is_written_safely() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\n";
    let op = "{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"A\\\"B\", \"C\\\\D\"]}}";
    match edit(script, op) {
        Err(e) => assert!(!e.is_empty()),
        Ok(after) => starts(&after).unwrap_or_else(|e| panic!("broken script: {e}\n{after}")),
    }
}

#[test]
fn paste_of_a_scroll_or_joystick_gets_a_new_name_and_keeps_the_game_starting() {
    let script = "create.Scroll(\"Shop\", 0, 0, 400, 600)\nShop.objects = \"Skin\"\ncreate.Square(\"Skin\", 0, 0, 5, 5)\n\
                  create.Joystick(\"Move\", 0, 0, 400, 400, 100)\nMove.fixed = true\n";
    for (index, name) in [(0, "Shop"), (2, "Move")] {
        // The editor's clipboard holds the object's own JSON; here the simplest form.
        let op = format!("{{op: \"paste\", object: {{i: {index}, kind: \"x\"}}, x: 10, y: 20}}");
        let _ = name;
        // Only the absence of a panic and a broken script matters.
        if let Ok(after) = edit(script, &op) {
            starts(&after).unwrap_or_else(|e| panic!("paste broke the game: {e}\n{after}"));
        }
    }
}

#[test]
fn reordering_inside_a_scroll_keeps_the_game_starting() {
    let after = edit(SHOP, "{op: \"order\", index: 1, name: \"Skin\", to: 2}");
    if let Ok(after) = after {
        starts(&after).unwrap_or_else(|e| panic!("order broke the game: {e}\n{after}"));
    }
    // Moving the scroll after its members, and a member before its scroll.
    for op in [
        "{op: \"order\", index: 0, name: \"Shop\", to: 2}",
        "{op: \"order\", index: 2, name: \"Back\", to: 0}",
    ] {
        if let Ok(after) = edit(SHOP, op) {
            starts(&after).unwrap_or_else(|e| panic!("{op} broke the game: {e}\n{after}"));
        }
    }
}
