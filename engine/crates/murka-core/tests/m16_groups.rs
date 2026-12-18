//! M16 part 6 (`docs/m16.md` §6): groups of objects in a running game — `create.Group`,
//! live name members, bare names given to a group, forwarded properties, `.smooth`,
//! `group.Shop`, `find.group`, `destroy.group`, events and `isTouching` by group name.

use murka_core::vfs::MemoryVfs;
use murka_core::{Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}, \
    Other: {file: res(\"other.mscn\"), script: res(\"other.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";
const OTHER_SCENE: &str = "mscn 1\n\nnode Other: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
}

fn open(main: &str, other: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("other.mscn", OTHER_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("other.murka", other)
        .unwrap();
    let config = GameConfig {
        random_seed: Some(1),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config)?;
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start()?;
    Ok(Run { game, out })
}

fn run(main: &str) -> Run {
    match open(main, "") {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

impl Run {
    fn frames(&mut self, n: usize) -> String {
        for _ in 0..n {
            if let Err(e) = self.game.frame(DT) {
                panic!("unexpected error: {}", e.render());
            }
        }
        self.out.take()
    }
}

/// The printed output of `main` after one frame.
fn output(main: &str) -> String {
    let mut r = run(main);
    let start = r.out.take();
    start + &r.frames(1)
}

/// The first error of a game (compile or run time), rendered.
fn rendered(main: &str) -> String {
    let mut r = match open(main, "") {
        Ok(r) => r,
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
        Err(e) => panic!("unexpected error {e}"),
    };
    for _ in 0..3 {
        match r.game.frame(DT) {
            Ok(_) => {}
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
            Err(e) => panic!("unexpected error {e}"),
        }
    }
    panic!("expected an error for {main:?}");
}

/// The compile warnings of a game that starts.
fn warnings(main: &str) -> String {
    let mut r = run(main);
    r.frames(1);
    r.game.take_log().join("\n")
}

const THREE: &str = "\
create.Square(\"A\", 0, 0, 50, 50)\n\
create.Square(\"B\", 100, 50, 50, 50)\n\
create.Text(\"T\", -100, 0, 1, RGB(255, 255, 255), \"hi\")\n";

// ---- §6.4 forwarding table ------------------------------------------------------------------

#[test]
fn visible_alpha_color_are_set_on_every_member() {
    let src = format!(
        "{THREE}create.Group(\"Menu\", A, B, T)\n\
         Menu.visible = false\nMenu.alpha = 40\nMenu.color = RGB(255, 0, 0)\n\
         print(A.visible, B.visible, T.visible)\n\
         print(A.alpha, B.alpha, T.alpha)\n\
         print(A.color, T.color)\n\
         print(Menu.visible, Menu.alpha, Menu.color)\n"
    );
    assert_eq!(
        output(&src),
        "false false false\n40.0 40.0 40.0\nRGB(255, 0, 0) RGB(255, 0, 0)\n\
         false 40.0 RGB(255, 0, 0)\n"
    );
}

#[test]
fn x_y_xy_move_every_member_by_the_same_amount() {
    let src = format!(
        "{THREE}create.Group(\"Menu\", A, B, T)\n\
         Menu.x += 300\nprint(A.x, B.x, T.x, Menu.x)\n\
         Menu.y = 10\nprint(A.y, B.y, T.y, Menu.y)\n\
         Menu.xy = 0, 0\nprint(A.xy, B.xy, T.xy, Menu.xy)\n"
    );
    assert_eq!(
        output(&src),
        "300.0 400.0 200.0 300.0\n10.0 60.0 10.0 10.0\n\
         [0.0, 0.0] [100.0, 50.0] [-100.0, 0.0] [0.0, 0.0]\n"
    );
}

#[test]
fn reading_gives_the_first_member_and_count_name_exists() {
    let src = format!(
        "{THREE}B.alpha = 10\nvar g = create.Group(\"Menu\", B, A)\n\
         print(Menu.alpha, Menu.count, Menu.name, Menu.exists, type(Menu), Menu is Group)\n\
         print(g == Menu, Menu)\n"
    );
    assert_eq!(
        output(&src),
        "10.0 2 Menu true Group true\ntrue <Group \"Menu\">\n"
    );
}

#[test]
fn smooth_changes_every_member() {
    let src = format!(
        "{THREE}create.Group(\"Menu\", A, B)\n\
         Menu.alpha.smooth = 0, 0.5\nMenu.x.smooth = 200, 0.5\nMenu.xy.smooth = 200, 100, 0.5\n"
    );
    let mut r = run(&src);
    r.frames(40);
    // `Menu.xy.smooth` replaced `Menu.x.smooth`: A ends at (200, 100), B keeps its offset.
    let world = r.game.world();
    let pos = |name: &str| {
        let id = world.tree.find_by_name(name).unwrap();
        (
            world.tree.property(id, "x"),
            world.tree.property(id, "y"),
            world.tree.property(id, "alpha"),
        )
    };
    use murka_core::PropValue::Float;
    assert_eq!(
        pos("A"),
        (Some(Float(200.0)), Some(Float(100.0)), Some(Float(0.0)))
    );
    assert_eq!(
        pos("B"),
        (Some(Float(300.0)), Some(Float(150.0)), Some(Float(0.0)))
    );
}

#[test]
fn smooth_of_visible_and_other_properties_is_an_error() {
    let text = rendered(&format!(
        "{THREE}create.Group(\"Menu\", A)\nMenu.visible.smooth = 0, 1\n"
    ));
    assert!(
        text.contains("a group cannot set 'visible.smooth'"),
        "{text}"
    );
    assert!(text.contains("note: a group sets visible"), "{text}");
}

#[test]
fn other_properties_and_actions_are_errors_with_a_loop_hint() {
    let text = rendered(&format!(
        "{THREE}create.Group(\"Menu\", A)\nMenu.rotation = 45\n"
    ));
    assert!(
        text.contains("a group cannot set 'rotation' for its objects"),
        "{text}"
    );
    assert!(
        text.contains("note: for each object use a loop: for o in Menu.objects do o.rotation"),
        "{text}"
    );
    let text = rendered(&format!("{THREE}create.Group(\"Menu\", A)\nMenu.jump(5)\n"));
    assert!(text.contains("a group has no action 'jump'"), "{text}");
    let text = rendered(&format!(
        "{THREE}create.Group(\"Menu\", A)\nprint(Menu.rotation)\n"
    ));
    assert!(text.contains("'rotation'"), "{text}");
    let text = rendered(&format!(
        "{THREE}create.Group(\"Menu\", A)\nMenu.count = 3\n"
    ));
    assert!(text.contains("count of a group cannot be set"), "{text}");
}

#[test]
fn empty_groups_ignore_writes_and_refuse_reads() {
    let out =
        output("create.Group(\"Menu\")\nMenu.visible = false\nMenu.x = 5\nprint(Menu.count)\n");
    assert_eq!(out, "0\n");
    let text = rendered("create.Group(\"Menu\")\nprint(Menu.alpha)\n");
    assert!(
        text.contains("group 'Menu' has no objects, so it has no alpha to read"),
        "{text}"
    );
}

// ---- §6.3 members ---------------------------------------------------------------------------

#[test]
fn name_members_are_live_and_bare_names_are_names() {
    // The group is made before its objects; a bare `Coin` means every coin, also later ones.
    let src = "\
create.Group(\"Coins\", Coin)
create.Square(\"Coin\", 0, 0, 10, 10)
create.Square(\"Coin\", 50, 0, 10, 10)
print(Coins.count)
Coins.visible = false
create.Square(\"Coin\", 100, 0, 10, 10)
print(Coins.count, Coin[2].visible)
for o in Coins.objects do print(o.x) end
";
    assert_eq!(output(src), "2\n3 true\n0.0\n50.0\n100.0\n");
}

#[test]
fn texts_objects_lists_add_remove_and_objects_setter() {
    let src = "\
create.Square(\"A\", 0, 0, 10, 10)
var b = create.Square(\"B\", 0, 0, 10, 10)
create.Square(\"C\", 0, 0, 10, 10)
create.Square(\"C\", 0, 0, 10, 10)
create.Group(\"G\", \"A\", [b])
print(G.count)
G.add(C)
print(G.count)
G.remove(C[0])
print(G.count)
G.remove(\"C\")
G.remove(A)
print(G.count)
G.objects = \"A\", \"C\"
print(G.count)
G.objects = nil
print(G.count, G.exists)
G.add A, B
print(G.count)
";
    assert_eq!(output(src), "2\n4\n3\n1\n3\n0 true\n2\n");
}

#[test]
fn an_object_may_be_in_several_groups_and_no_duplicates() {
    let src = "\
create.Square(\"A\", 0, 0, 10, 10)
create.Group(\"G1\", A, \"A\", A)
create.Group(\"G2\", A)
G1.x += 10
G2.x += 10
print(G1.count, A.x)
";
    assert_eq!(output(src), "1 20.0\n");
}

#[test]
fn bad_members_and_names() {
    let text = rendered("create.Group(Menu2)\n");
    assert!(
        text.contains("undefined") || text.contains("Menu2"),
        "{text}"
    );
    let text = rendered("create.Group(5)\n");
    assert!(
        text.contains("a group needs a name in quotes first"),
        "{text}"
    );
    assert!(
        text.contains("usage: create.Group(name, objects...)"),
        "{text}"
    );
    let text = rendered("create.Group(\"G\", 5)\n");
    assert!(
        text.contains("a group takes objects or object names, got int"),
        "{text}"
    );
    let text = rendered("var a = create.Group(\"A\")\ncreate.Group(\"G\", a)\n");
    assert!(
        text.contains("a group cannot contain another group ('A')"),
        "{text}"
    );
}

#[test]
fn destroyed_members_leave_at_once() {
    let src = "\
create.Square(\"A\", 0, 0, 10, 10)
create.Square(\"B\", 0, 0, 10, 10)
create.Group(\"G\", A, B)
destroy.object(\"A\")
print(G.count)
G.x = 5
print(B.x)
";
    assert_eq!(output(src), "1\n5.0\n");
}

#[test]
fn create_group_again_replaces_it() {
    let src = "\
create.Square(\"A\", 0, 0, 10, 10)
var old = create.Group(\"G\", A)
create.Group(\"G\")
print(old.exists, G.count, A.exists)
";
    assert_eq!(output(src), "false 0 true\n");
}

// ---- §6.5 names, group, find, destroy -------------------------------------------------------

#[test]
fn find_group_and_group_prefix() {
    let src = "\
create.Square(\"A\", 0, 0, 10, 10)
create.Group(\"Menu\", A)
print(find.group(\"Menu\").count, find.group(\"Nope\"))
group.Menu.alpha = 20
print(A.alpha)
";
    assert_eq!(output(src), "1 nil\n20.0\n");
}

#[test]
fn destroy_group_destroys_members_and_the_group() {
    let src = "\
var a = create.Square(\"A\", 0, 0, 10, 10)
create.Square(\"B\", 0, 0, 10, 10)
create.Square(\"Keep\", 0, 0, 10, 10)
var g = create.Group(\"Menu\", A, B)
destroy.group(\"Menu\")
print(a.exists, Keep.exists, g.exists, find.group(\"Menu\"))
destroy.group(g)
";
    let mut r = run(src);
    assert_eq!(r.out.take(), "false true false nil\n");
    r.frames(1);
    let world = r.game.world();
    assert!(world.tree.find_by_name("A").is_none());
    assert!(world.tree.find_by_name("B").is_none());
    assert!(world.tree.find_by_name("Keep").is_some());
}

#[test]
fn unknown_groups_are_errors() {
    // At run time, for a name made by code.
    let text = rendered("var n = \"Me\" + \"nu\"\nprint(find.group(n))\ndestroy.group(n)\n");
    assert!(
        text.contains("there is no group named 'Menu' in this scene"),
        "{text}"
    );
    // At compile time, when nothing in the project makes it.
    let text = rendered("create.Group(\"Menu\")\ngroup.Manu.visible = false\n");
    assert!(text.contains("there is no group named 'Manu'"), "{text}");
    assert!(text.contains("example: group.Menu"), "{text}");
    let text = rendered("destroy.group(\"Nope\")\n");
    assert!(
        text.contains("there is no group named 'Nope' in this scene"),
        "{text}"
    );
}

#[test]
fn groups_end_with_the_scene() {
    let main = "create.Group(\"Menu\")\nscene.switch(\"Other\")\n";
    let other = "print(find.group(\"Menu\"))\n";
    let mut r = match open(main, other) {
        Ok(r) => r,
        Err(e) => panic!("{}", e.render()),
    };
    let out = r.out.take() + &r.frames(2);
    assert_eq!(out, "nil\n");
}

#[test]
fn clash_warnings_name_the_prefix() {
    let src = "\
create.Square(\"Shop\", 0, 0, 10, 10)
create.Group(\"Shop\", Shop)
Shop.x = 5
create.Group(\"Music\")
var path = \"music.wav\"
load.audio(\"Music\", path)
";
    // `murka check` compiles without running, so the missing file does not matter.
    let vfs_warnings = {
        let vfs = MemoryVfs::new()
            .with_file("project.mproj", MANIFEST)
            .unwrap()
            .with_file("main.mscn", EMPTY_SCENE)
            .unwrap()
            .with_file("other.mscn", OTHER_SCENE)
            .unwrap()
            .with_file("main.murka", format!("{src}print(Music)\n").as_str())
            .unwrap()
            .with_file("other.murka", "")
            .unwrap();
        murka_core::check_project(Box::new(vfs)).text
    };
    assert!(
        vfs_warnings.contains(
            "'Shop' is both an object and a group; this means the object — write group.Shop for the group"
        ),
        "{vfs_warnings}"
    );
    assert!(
        vfs_warnings.contains(
            "'Music' is both a group and a sound; this means the group — write audio.Music for the sound"
        ),
        "{vfs_warnings}"
    );
    // The bare name inside `create.Group(...)` is a name, not a use: no warning there.
    let w = warnings("create.Square(\"A\", 0, 0, 1, 1)\ncreate.Group(\"G\", A)\n");
    assert!(!w.contains("both"), "{w}");
}

// ---- §6.6 events and touching ---------------------------------------------------------------

#[test]
fn pressed_by_group_name_runs_for_a_member() {
    let src = "\
create.Square(\"Play\", 0, 0, 50, 50)
create.Square(\"Quit\", 100, 0, 50, 50)
create.Group(\"Menu\", Play, Quit)
pressed(\"Menu\")
    print(\"menu\", event.object.name)
end
func released(\"Menu\")
    print(\"up\", event.object.name)
end
";
    let mut r = run(src);
    r.frames(1);
    r.game.tap("Quit");
    assert_eq!(r.frames(1), "menu Quit\nup Quit\n");
    // A handler for a name that is only a group gets no "nothing defines it" warning.
    let w = warnings(src);
    assert!(!w.contains("Menu"), "{w}");
}

#[test]
fn taps_on_a_member_reach_the_group_handler() {
    let src = "\
create.Square(\"Play\", 0, 0, 100, 100)
create.Group(\"Menu\", \"Play\")
pressed(\"Menu\") print(\"tap\") end
";
    let mut r = run(src);
    r.frames(1);
    r.game.touch_at(murka_core::TouchPhase::Down, 1, 0.0, 0.0);
    assert_eq!(r.frames(1), "tap\n");
}

#[test]
fn collision_and_is_touching_by_group_name() {
    let src = "\
create.Square(\"Floor\", 0, -100, 400, 20).type = static
create.Group(\"Walls\", Floor)
var b = create.Square(\"Box\", 0, -60, 40, 40)
b.type = dynamic
collision(\"Walls\")
    print(\"hit\", event.object.name)
end
var said = false
func update(dt)
    if not said and Box.isTouching(\"Walls\") then
        said = true
        print(\"touching\")
    end
end
";
    let mut r = run(src);
    let out = r.frames(60);
    assert!(out.contains("hit Floor"), "{out}");
    assert!(out.contains("touching"), "{out}");
}

// ---- the user's example and Cyrillic names --------------------------------------------------

#[test]
fn users_shop_example() {
    let src = "\
create.Square(\"Buy\", 0, 0, 100, 100)
create.Square(\"InShop\", 200, 0, 100, 100)
create.Group(\"Shop\", Buy)
create.Group(\"Menu\", InShop)
Shop.visible = false
pressed(\"InShop\")
    Shop.visible = true
    Menu.visible = false
end
";
    let mut r = run(src);
    r.frames(1);
    r.game.tap("InShop");
    r.frames(1);
    let world = r.game.world();
    let visible = |name: &str| {
        let id = world.tree.find_by_name(name).unwrap();
        world.tree.property(id, "visible")
    };
    use murka_core::PropValue::Bool;
    assert_eq!(visible("Buy"), Some(Bool(true)));
    assert_eq!(visible("InShop"), Some(Bool(false)));
}

#[test]
fn command_call_forms() {
    let src = "\
create.Square \"Play\", 0, 0, 10, 10
create.Square \"Title\", 0, 50, 10, 10
create.Group \"Menu\", Play, Title
Menu.x += 7
print(Play.x, Title.x)
";
    assert_eq!(output(src), "7.0 7.0\n");
}

#[test]
fn cyrillic_group_names() {
    let src = "\
create.Square(\"Кот\", 0, 0, 10, 10)
create.Square(\"Пёс\", 10, 0, 10, 10)
create.Group(\"Звери\", Кот, Пёс)
Звери.x += 100
print(Кот.x, Пёс.x, Звери.count, group.Звери.name)
pressed(\"Звери\") print(event.object.name) end
";
    let mut r = run(src);
    assert_eq!(r.out.take(), "100.0 110.0 2 Звери\n");
    r.frames(1);
    r.game.tap("Пёс");
    assert_eq!(r.frames(1), "Пёс\n");
}

#[test]
fn group_prefix_of_a_group_that_is_gone_is_a_runtime_error() {
    let text =
        rendered("create.Group(\"Menu\")\ndestroy.group(\"Menu\")\nprint(group.Menu.count)\n");
    assert!(
        text.contains("there is no group named 'Menu' in this scene"),
        "{text}"
    );
    assert!(
        text.contains("usage: create.Group(name, objects...)"),
        "{text}"
    );
}

// ---- §6.7 the scene editor (scenecode) ------------------------------------------------------

mod scene_editor {
    use std::rc::Rc;

    use murka_core::scenecode::{Op, Project, scene_json};
    use murka_core::vfs::{MemoryVfs, Vfs};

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

    const MENU: &str = "\
create.Square(\"Play\", 0, 0, 50, 50)
create.Square(\"Title\", 0, 100, 50, 50)
create.Group(\"Menu\", \"Play\", Title)
";

    #[test]
    fn create_group_lines_are_not_objects() {
        let j = scene_json(vfs_with(MENU), "Main");
        assert!(j.contains("\"Play\"") && j.contains("\"Title\""), "{j}");
        assert!(!j.contains("\"name\":\"Menu\""), "{j}");
    }

    #[test]
    fn renaming_a_member_follows_in_create_group() {
        for (index, old, new, want) in [
            (
                0,
                "Play",
                "Start",
                "create.Group(\"Menu\", \"Start\", Title)",
            ),
            (1, "Title", "Head", "create.Group(\"Menu\", \"Play\", Head)"),
        ] {
            let p = Project::open(vfs_with(MENU)).unwrap();
            let op = Op::parse(&format!(
                "{{op: \"rename\", index: {index}, name: \"{old}\", newName: \"{new}\"}}"
            ))
            .unwrap();
            let result = p.edit("Main", &op).unwrap();
            let after = result
                .files
                .into_iter()
                .find(|(path, _)| path == "main.murka")
                .map(|(_, t)| t)
                .unwrap();
            assert!(after.contains(want), "{after}");
        }
    }
}
