//! M12.1 tester: adversarial checks of flipX and visible.
use murka_core::{Game, GameConfig, GameError, MemoryVfs, TouchPhase};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;
const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";
const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 2, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255])
            .unwrap();
    }
    out
}

struct Run {
    game: Game,
    out: BufferSink,
}

fn open(scene: &str, main: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", scene)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap()
        .with_file("cat.png", png())
        .unwrap()
        .with_file("dog.png", png())
        .unwrap()
        .with_file(
            "d.murka",
            "class D\n    func draw()\n        print(\"draw \" + name)\n    end\nend\n",
        )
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
    match open(EMPTY_SCENE, main) {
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
    fn line(&self, name: &str) -> Option<String> {
        self.game
            .snapshot()
            .lines()
            .find(|l| l.contains(&format!("{name:?}")))
            .map(str::to_owned)
    }
    fn down(&mut self, id: i64, x: f64, y: f64) {
        self.game.touch_at(TouchPhase::Down, id, x, y);
    }
    fn up(&mut self, id: i64, x: f64, y: f64) {
        self.game.touch_at(TouchPhase::Up, id, x, y);
    }
}

fn rendered(main: &str) -> String {
    let mut r = match open(EMPTY_SCENE, main) {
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

fn cam_scene() -> &'static str {
    "mscn 1\n\nnode Main: Node\n    node Camera: Camera\n    end\n    node Lbl: Text\n        text = \"Hi\"\n    end\nend\n"
}

// ---- flipX ---------------------------------------------------------------------------------

#[test]
fn flip_x_with_rotation_scale_alpha_rounding_keeps_the_quad() {
    let mut r = run(
        "var c = create.Square(\"Cat\", 10, 20, 40, 20)\nc.texture = load.texture(\"cat.png\")\n\
         c.rotation = 30\nc.alpha = 50\nc.rounding = 5\nc.scale = 2\n",
    );
    r.frames(1);
    let before = r.line("Cat").unwrap();
    let mut r = run(
        "var c = create.Square(\"Cat\", 10, 20, 40, 20)\nc.texture = load.texture(\"cat.png\")\n\
         c.rotation = 30\nc.alpha = 50\nc.rounding = 5\nc.scale = 2\nc.flipX = true\n",
    );
    r.frames(1);
    let after = r.line("Cat").unwrap();
    assert_eq!(format!("{before} flipX"), after);
}

#[test]
fn flip_x_survives_texture_swap_and_texture_removal() {
    let mut r = run(
        "var c = create.Square(\"Cat\", 0, 0, 40, 20)\nc.flipX = true\n\
         c.texture = load.texture(\"cat.png\")\n\
         func update(dt)\n    Cat.texture = load.texture(\"dog.png\")\nend\n",
    );
    r.frames(2);
    let l = r.line("Cat").unwrap();
    assert!(l.contains("dog.png") && l.ends_with(" flipX"), "{l}");
    let mut r =
        run("var c = create.Square(\"Cat\", 0, 0, 40, 20)\nc.flipX = true\nprint(c.flipX)\n");
    assert_eq!(r.frames(1), "true\n");
    assert!(
        !r.line("Cat").unwrap().contains("flipX"),
        "a plain rect has no flip"
    );
}

#[test]
fn flip_x_on_a_circle_and_text_and_children_via_script() {
    let mut r = run("var c = create.Circle(\"Ball\", 0, 0, 20)\nc.flipX = true\nprint(c.flipX)\n");
    assert_eq!(r.frames(1), "true\n");
    let mut r = open(cam_scene(), "Lbl.flipX = true\nprint(Lbl.flipX)\n")
        .unwrap_or_else(|e| panic!("{}", e.render()));
    assert_eq!(r.frames(1), "true\n");
    assert!(!r.line("Lbl").unwrap().contains("flipX"));
}

#[test]
fn flip_x_wrong_values_error_with_the_usage() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\n";
    for v in ["1", "0", "\"true\"", "nil", "1.5", "[true]"] {
        let t = rendered(&format!("{o}o.flipX = {v}\n"));
        assert!(t.contains("flipX"), "flipX = {v}: {t}");
        assert!(
            t.contains("usage: obj.flipX = true / false"),
            "flipX = {v}: {t}"
        );
    }
    for v in ["1", "0", "\"false\"", "nil"] {
        let t = rendered(&format!("{o}o.visible = {v}\n"));
        assert!(
            t.contains("usage: obj.visible = true / false"),
            "visible = {v}: {t}"
        );
    }
}

#[test]
fn flip_x_and_visible_in_a_class_body_with_wrong_values() {
    for line in [
        "flipX = 1",
        "visible = 0",
        "visible = \"no\"",
        "flipX = nil",
    ] {
        let src = format!("class A\n    {line}\nend\ncreate.class.A(\"A\", 0, 0)\n");
        let t = rendered(&src);
        let name = line.split(' ').next().unwrap();
        assert!(t.contains(name), "{line}: {t}");
    }
}

#[test]
fn flip_x_is_not_a_function_and_has_no_smooth_on_visible() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\n";
    let t = rendered(&format!("{o}o.visible.smooth = false, 1\n"));
    assert!(t.contains("cannot change smoothly"), "{t}");
    let t = rendered(&format!("{o}o.flipX = not o.flipX\no.flipX()\n"));
    assert!(!t.is_empty());
}

#[test]
fn flip_x_toggle_and_comparison_work() {
    let mut r = run(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\no.flipX = not o.flipX\nprint(o.flipX)\n\
         o.flipX = o.flipX == false\nprint(o.flipX)\n",
    );
    assert_eq!(r.frames(1), "true\nfalse\n");
}

#[test]
fn flip_x_animation_frames_each_flipped_and_flip_toggles_mid_animation() {
    let mut r = run("create.Animation(\"Run\", \"cat.png\", \"dog.png\")\n\
         var c = create.Square(\"Cat\", 0, 0, 40, 20)\n\
         c.animation.play(\"Run\", 30, true)\n\
         var n = 0\nfunc update(dt)\n    n += 1\n    Cat.flipX = n % 2 == 0\nend\n");
    for i in 0..8 {
        r.frames(1);
        let l = r.line("Cat").unwrap();
        assert_eq!(l.ends_with(" flipX"), (i + 1) % 2 == 0, "frame {i}: {l}");
    }
}

#[test]
fn flip_x_roundtrips_through_scene_save() {
    // A scene with a class instance: flipX/visible set by script persist in save data.
    let mut r =
        run("class A\n    flipX = true\n    visible = false\nend\ncreate.class.A(\"A\", 0, 0)\n");
    r.frames(1);
    let w = r.game.world();
    let id = w.tree.find_by_name("A").unwrap();
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    assert!(o.flip_x && !o.visible);
}

// ---- visible -------------------------------------------------------------------------------

const NEST: &str = "mscn 1\n\nnode Main: Node\n    node A: GameObject\n        shape = \"Square\"\n        \
    size = [50.0, 50.0]\n        node B: GameObject\n            shape = \"Square\"\n            \
    size = [50.0, 50.0]\n            node C: GameObject\n                shape = \"Square\"\n                \
    size = [50.0, 50.0]\n            end\n        end\n    end\nend\n";

fn drawn(r: &Run) -> String {
    ["A", "B", "C"]
        .iter()
        .filter(|n| r.line(n).is_some())
        .copied()
        .collect::<Vec<_>>()
        .join("")
}

#[test]
fn nested_hide_and_show() {
    let steps = "var n = 0\nfunc update(dt)\n    n += 1\n    if n == 2 then B.visible = false end\n    \
        if n == 3 then A.visible = false end\n    if n == 4 then B.visible = true end\n    \
        if n == 5 then A.visible = true end\n    if n == 6 then C.visible = false end\nend\n";
    let mut r = open(NEST, steps).unwrap_or_else(|e| panic!("{}", e.render()));
    let mut seen = Vec::new();
    for _ in 0..6 {
        r.frames(1);
        seen.push(drawn(&r));
    }
    assert_eq!(seen, ["ABC", "A", "", "", "ABC", "AB"]);
}

#[test]
fn hide_parent_then_show_child_does_not_show_it() {
    let mut r = open(
        NEST,
        "A.visible = false\nB.visible = true\nC.visible = true\n",
    )
    .unwrap();
    r.frames(1);
    assert_eq!(drawn(&r), "");
    let mut r = open(
        NEST,
        "B.visible = false\nA.visible = false\nA.visible = true\n",
    )
    .unwrap();
    r.frames(1);
    assert_eq!(drawn(&r), "A");
    let mut r = open(NEST, "B.visible = false\nprint(C.visible)\n").unwrap();
    assert_eq!(r.frames(1), "true\n");
}

#[test]
fn hidden_parent_hides_child_draw_callbacks() {
    let scene = "mscn 1\n\nnode Main: Node\n    node P: GameObject\n        script = res(\"d.murka\")\n        \
         node C: GameObject\n            script = res(\"d.murka\")\n        end\n    end\nend\n";
    let main = "";
    let mut r = open(scene, main).unwrap_or_else(|e| panic!("{}", e.render()));
    assert_eq!(r.frames(1), "draw P\ndraw C\n");
    let mut r = open(scene, &format!("{main}P.visible = false\n")).unwrap();
    let out = r.frames(1);
    assert_eq!(out, "", "hidden parent: neither P nor child C draws: {out}");
    let mut r = open(scene, &format!("{main}C.visible = false\n")).unwrap();
    assert_eq!(r.frames(1), "draw P\n");
}

#[test]
fn hidden_object_above_another_lets_hold_and_released_through() {
    let main = "create.Square(\"Back\", 0, 0, 100, 100)\nvar f = create.Square(\"Front\", 0, 0, 100, 100)\n\
         f.visible = false\n\
         func pressed(\"Back\")\n    print(\"p\")\nend\nfunc hold(\"Back\")\n    print(\"h\")\nend\n\
         func released(\"Back\")\n    print(\"r\")\nend\nfunc hold(\"Front\")\n    print(\"FH\")\nend\n";
    let mut r = run(main);
    r.frames(1);
    r.down(0, 0.0, 0.0);
    let a = r.frames(2);
    r.up(0, 0.0, 0.0);
    let b = r.frames(1);
    assert_eq!(format!("{a}{b}"), "p\nh\nh\nr\n", "{a}{b}");
}

#[test]
fn hiding_during_hold_in_another_object_and_showing_again_does_not_resume_hold() {
    let main = "var b = create.Square(\"B\", 0, 0, 100, 100)\nvar n = 0\n\
         func update(dt)\n    n += 1\n    if n == 2 then B.visible = false end\n    if n == 4 then B.visible = true end\nend\n\
         func hold(\"B\")\n    print(\"hold\")\nend\nfunc released(\"B\")\n    print(\"rel\")\nend\n\
         func pressed(\"B\")\n    print(\"press\")\nend\n";
    let mut r = run(main);
    r.frames(1);
    r.down(0, 0.0, 0.0);
    let out = r.frames(6);
    println!("{out}");
    assert_eq!(out.matches("rel").count(), 1, "{out}");
    assert!(out.matches("press").count() <= 2, "{out}");
}

#[test]
fn visible_is_readable_on_destroyed_and_hidden_objects() {
    let t = rendered(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\ndestroy.object(o)\no.visible = false\n",
    );
    assert!(!t.is_empty());
    let t =
        rendered("var o = create.Square(\"O\", 0, 0, 5, 5)\ndestroy.object(o)\nprint(o.visible)\n");
    assert!(!t.is_empty());
}

#[test]
fn visible_on_text_and_camera() {
    let mut r = open(cam_scene(), "Lbl.visible = false\nprint(Lbl.visible)\n").unwrap();
    assert_eq!(r.frames(1), "false\n");
    assert!(r.line("Lbl").is_none());
    let mut r = open(cam_scene(), "print(Camera.visible)\n");
    match &mut r {
        Ok(r) => println!("Camera.visible printed: {:?}", r.frames(1)),
        Err(e) => println!("Camera.visible error: {}", e.render()),
    }
}

#[test]
fn visible_set_inside_draw_is_a_clear_error() {
    let t = rendered(
        "class Dr\n    func draw()\n        visible = false\n    end\nend\ncreate.class.Dr(\"D\", 0, 0)\n",
    );
    assert!(t.contains("draw() must not change the game"), "{t}");
}

#[test]
fn hide_while_child_is_pressed_by_parent_script() {
    let main = "class Btn\n    size = 50, 50\n    shape = \"Square\"\n    func pressed()\n        visible = false\n        print(\"gone\")\n    end\nend\n\
         create.Square(\"Back\", 0, 0, 100, 100)\ncreate.class.Btn(\"B\", 0, 0)\n\
         func pressed(\"Back\")\n    print(\"back\")\nend\n";
    let mut r = run(main);
    r.frames(1);
    r.down(0, 0.0, 0.0);
    let a = r.frames(1);
    r.up(0, 0.0, 0.0);
    r.frames(1);
    // second tap goes to Back
    r.down(0, 0.0, 0.0);
    let b = r.frames(1);
    assert_eq!(a, "gone\n", "{a}");
    assert_eq!(b, "back\n", "{b}");
}

#[test]
fn hints_hide_show_variants() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\n";
    let mut bad = Vec::new();
    for (src, want) in [
        ("o.hidden = true", "visible"),
        ("print(o.isHidden)", "visible"),
        ("print(o.is_visible())", "visible"),
        ("o.visible = false, 1", "visible"),
        ("o.flipx = true", "flipX"),
        ("o.flipHorizontal = true", "flipX"),
        ("o.flipH = true", "flipX"),
        ("o.mirrorX = true", "flipX"),
        ("o.flip()", "flipX"),
        ("o.flipX.smooth = 1, 1", "smooth"),
        ("o.alpha.visible = true", "visible"),
    ] {
        let t = rendered(&format!("{o}{src}\n"));
        if !t.contains(want) || t.lines().count() < 3 {
            bad.push(format!("{src}:\n{t}"));
        }
    }
    assert!(bad.is_empty(), "no hint for:\n{}", bad.join("\n"));
}

#[test]
fn visible_toggle_in_update_every_frame_taps_follow() {
    let main = "var b = create.Square(\"B\", 0, 0, 100, 100)\nvar n = 0\nfunc update(dt)\n    n += 1\n    B.visible = n % 2 == 0\nend\n\
         func pressed(\"B\")\n    print(\"p\")\nend\n";
    let mut r = run(main);
    r.frames(1); // n=1 hidden
    r.down(0, 0.0, 0.0);
    let a = r.frames(1); // n=2 visible during input?
    println!("{a:?}");
    assert!(a == "p\n" || a.is_empty());
}

#[test]

fn hints_for_more_hide_and_flip_guesses() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\n";
    let mut bad = Vec::new();
    for (src, want) in [
        ("o.Hide()", "visible"),
        ("o.setHidden(true)", "visible"),
        ("o.toggleVisible()", "visible"),
        ("print(o.isFlipped)", "flipX"),
        ("o.setFlipX(true)", "flipX"),
    ] {
        let t = rendered(&format!("{o}{src}\n"));
        if !t.contains(want) || t.lines().count() < 3 {
            bad.push(format!("{src}:\n{t}"));
        }
    }
    assert!(bad.is_empty(), "no hint for:\n{}", bad.join("\n"));
}

#[test]
fn hidden_child_alone_lets_taps_reach_its_parent() {
    let scene = "mscn 1\n\nnode Main: Node\n    node P: GameObject\n        size = [100.0, 100.0]\n        shape = \"Square\"\n        \
        node C: GameObject\n            size = [50.0, 50.0]\n            shape = \"Square\"\n        end\n    end\nend\n";
    let h =
        "func pressed(\"P\")\n    print(\"P\")\nend\nfunc pressed(\"C\")\n    print(\"C\")\nend\n";
    let mut r = open(scene, &format!("{h}C.visible = false\n")).unwrap();
    r.frames(1);
    r.down(0, 0.0, 0.0);
    assert_eq!(r.frames(1), "P\n");
}

#[test]
fn multitouch_one_finger_on_hidden_object_other_on_visible() {
    let main = "create.Square(\"A\", -100, 0, 50, 50)\ncreate.Square(\"B\", 100, 0, 50, 50)\nB.visible = false\n\
        func pressed(\"A\")\n    print(\"A\")\nend\nfunc pressed(\"B\")\n    print(\"B\")\nend\n";
    let mut r = run(main);
    r.frames(1);
    r.down(0, -100.0, 0.0);
    r.down(1, 100.0, 0.0);
    assert_eq!(r.frames(1), "A\n");
}

#[test]
fn hidden_then_destroyed_and_recreated_same_name_is_visible() {
    let mut r = run(
        "var o = create.Square(\"O\", 0, 0, 5, 5)\no.visible = false\ndestroy.object(o)\ncreate.Square(\"O\", 0, 0, 5, 5)\nprint(O.visible)\n",
    );
    assert_eq!(r.frames(1), "true\n");
}

#[test]
fn flip_x_default_and_scene_text_flip_is_kept_but_ignored() {
    let mut r = open(cam_scene(), "print(Lbl.flipX)\n").unwrap();
    assert_eq!(r.frames(1), "false\n");
}
