//! M12.1: `obj.flipX` and `obj.visible` (`docs/engine-api.md` §5.1, §22.9): the draw list,
//! taps, children, physics, `.mscn` round trip and the error hints.

use murka_core::format::{parse_scene, write_scene};
use murka_core::{ClassRegistry, Game, GameConfig, GameError, MemoryVfs};
use murka_lang::{BufferSink, SourceId};

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

/// A 2×1 PNG (red, blue), so `texture` has a real picture.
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
    run_scene(EMPTY_SCENE, main)
}

fn run_scene(scene: &str, main: &str) -> Run {
    match open(scene, main) {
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

    fn tap(&mut self, x: f64, y: f64) -> String {
        self.game.touch_at(murka_core::TouchPhase::Down, 0, x, y);
        let mut out = self.frames(1);
        self.game.touch_at(murka_core::TouchPhase::Up, 0, x, y);
        out += &self.frames(1);
        out
    }
}

/// The first error of a game (compile or run time), rendered.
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

// ---- flipX ----------------------------------------------------------------------------------

#[test]
fn flip_x_mirrors_textures_and_animation_frames() {
    let mut r = run("var c = create.Square(\"Cat\", 0, 0, 40, 20)\n\
         c.texture = load.texture(\"cat.png\")\n\
         print(c.flipX)\n\
         func update(dt)\n    Cat.flipX = true\nend\n");
    assert_eq!(r.frames(1), "false\n");
    let line = r.line("Cat").unwrap();
    assert!(
        line.contains("sprite \"cat.png\"") && line.ends_with(" flipX"),
        "{line}"
    );
    // Frame animations keep the flip while they change the texture.
    let mut r = run("create.Animation(\"Run\", \"cat.png\", \"cat.png\")\n\
         var c = create.Square(\"Cat\", 0, 0, 40, 20)\n\
         c.flipX = true\n\
         c.animation.play(\"Run\", 30, true)\n");
    r.frames(5);
    assert!(r.line("Cat").unwrap().ends_with(" flipX"));
    let mut r2 = run("var c = create.Square(\"Cat\", 0, 0, 40, 20)\n\
         c.texture = load.texture(\"cat.png\")\n\
         c.flipX = true\nc.flipX = false\n");
    r2.frames(1);
    assert!(!r2.line("Cat").unwrap().contains("flipX"));
}

#[test]
fn flip_x_leaves_children_and_texts_alone() {
    let scene = "mscn 1\n\nnode Main: Node\n    node Cat: GameObject\n        x = 10.0\n        \
                 texture = res(\"cat.png\")\n        flipX = true\n        \
                 node Hat: GameObject\n            x = 5.0\n            \
                 texture = res(\"cat.png\")\n        end\n    end\n    \
                 node Label: Text\n        text = \"Hi\"\n        flipX = true\n    end\nend\n";
    let mut r = run_scene(scene, "");
    r.frames(1);
    assert!(r.line("Cat").unwrap().ends_with(" flipX"));
    let hat = r.line("Hat").unwrap();
    // The child is neither mirrored nor moved to the other side.
    assert!(
        !hat.contains("flipX") && hat.contains("at (15, 0)"),
        "{hat}"
    );
    let label = r.line("Label").unwrap();
    assert!(
        label.contains("text \"Hi\"") && !label.contains("flipX"),
        "{label}"
    );
}

#[test]
fn flip_x_cannot_change_smoothly() {
    let t = rendered("var o = create.Square(\"O\", 0, 0, 5, 5)\no.flipX.smooth = true, 1\n");
    assert!(t.contains("cannot change smoothly"), "{t}");
}

// ---- visible --------------------------------------------------------------------------------

#[test]
fn hidden_objects_and_their_children_are_not_drawn() {
    let scene = "mscn 1\n\nnode Main: Node\n    node Box: GameObject\n        \
                 shape = \"Square\"\n        \
                 node Inner: GameObject\n            shape = \"Circle\"\n        end\n    end\n    \
                 node Other: GameObject\n        shape = \"Square\"\n    end\nend\n";
    let mut r = run_scene(scene, "print(Box.visible)\n");
    assert_eq!(r.frames(1), "true\n");
    assert!(r.line("Box").is_some() && r.line("Inner").is_some());
    let mut r = run_scene(
        scene,
        "Box.visible = false\nfunc update(dt)\n    print(Box.visible, Inner.visible)\nend\n",
    );
    assert_eq!(r.frames(1), "false true\n");
    assert!(
        r.line("Box").is_none() && r.line("Inner").is_none(),
        "{}",
        r.game.snapshot()
    );
    assert!(r.line("Other").is_some());
    // Shown again: drawn again, children too.
    let mut r = run_scene(
        scene,
        "Box.visible = false\nfunc update(dt)\n    Box.visible = true\nend\n",
    );
    r.frames(1);
    assert!(r.line("Box").is_some() && r.line("Inner").is_some());
}

#[test]
fn draw_of_a_hidden_object_is_not_called_but_update_is() {
    let main = "class Drawer\n    func update(dt)\n        print(\"update\")\n    end\n    \
         func draw()\n        print(\"draw\")\n        draw.rect(0, 0, 5, 5)\n    end\nend\n\
         var d = create.class.Drawer(\"D\", 0, 0)\n";
    let mut r = run(main);
    assert_eq!(r.frames(1), "update\ndraw\n");
    let mut r = run(&format!("{main}d.visible = false\n"));
    assert_eq!(r.frames(1), "update\n");
    assert!(r.line("D").is_none());
}

#[test]
fn hidden_objects_take_no_taps_and_let_them_through() {
    let main = "create.Square(\"Back\", 0, 0, 100, 100)\n\
         var front = create.Square(\"Front\", 0, 0, 100, 100)\n\
         func pressed(\"Back\")\n    print(\"back\")\nend\n\
         func pressed(\"Front\")\n    print(\"front\")\nend\n\
         func released(\"Front\")\n    print(\"front up\")\nend\n";
    let mut r = run(main);
    r.frames(1);
    assert_eq!(r.tap(0.0, 0.0), "front\nfront up\n");
    let mut r = run(&format!("{main}front.visible = false\n"));
    r.frames(1);
    assert_eq!(r.tap(0.0, 0.0), "back\n");
    // Shown again: it takes taps again.
    let mut r = run(&format!(
        "{main}front.visible = false\nfunc update(dt)\n    Front.visible = true\nend\n"
    ));
    r.frames(1);
    assert_eq!(r.tap(0.0, 0.0), "front\nfront up\n");
}

#[test]
fn children_of_a_hidden_parent_take_no_taps() {
    let scene = "mscn 1\n\nnode Main: Node\n    node P: GameObject\n        \
                 size = [50.0, 50.0]\n        shape = \"Square\"\n        \
                 node C: GameObject\n            x = 200.0\n            \
                 size = [50.0, 50.0]\n            shape = \"Square\"\n        end\n    end\nend\n";
    let handlers = "func pressed(\"P\")\n    print(\"P\")\nend\n\
                    func pressed(\"C\")\n    print(\"C\")\nend\n";
    let mut r = run_scene(scene, handlers);
    r.frames(1);
    assert_eq!(r.tap(200.0, 0.0), "C\n");
    let mut r = run_scene(scene, &format!("{handlers}P.visible = false\n"));
    r.frames(1);
    assert_eq!(r.tap(200.0, 0.0), "");
    assert_eq!(r.tap(0.0, 0.0), "");
}

#[test]
fn class_pressed_of_a_hidden_object_does_not_run() {
    let main = "class Btn\n    size = 50, 50\n    shape = \"Square\"\n    \
         func pressed()\n        print(\"pressed \" + name)\n    end\nend\n\
         class Gone extends Btn\n    func ready()\n        visible = false\n    end\nend\n\
         create.class.Btn(\"B\", 0, 0)\n\
         create.class.Gone(\"G\", 200, 0)\n";
    let mut r = run(main);
    r.frames(1);
    assert_eq!(r.tap(0.0, 0.0), "pressed B\n");
    // `visible = false` inside a class method (self. is optional).
    assert_eq!(r.tap(200.0, 0.0), "");
}

#[test]
fn hiding_a_held_object_releases_it() {
    let mut r = run("var b = create.Square(\"B\", 0, 0, 100, 100)\n\
         func hold(\"B\")\n    B.visible = false\nend\n\
         func released(\"B\")\n    print(\"released\")\nend\n");
    r.frames(1);
    r.game.touch_at(murka_core::TouchPhase::Down, 0, 0.0, 0.0);
    let out = r.frames(3);
    assert_eq!(out, "released\n");
}

#[test]
fn hidden_objects_keep_physics_collisions_and_scripts() {
    let main = "create.Square(\"Ground\", 0, -200, 800, 40).type = static\n\
         class Ball\n    type = dynamic\n    size = 20, 20\n    var ticks = 0\n    \
         func update(dt)\n        ticks += 1\n    end\nend\n\
         var b = create.class.Ball(\"Ball\", 0, 0)\n\
         b.visible = false\n\
         func collision(\"Ball\", \"Ground\")\n    print(\"hit\", Ball.ticks > 0)\nend\n";
    let mut r = run(main);
    let out = r.frames(90);
    assert!(out.starts_with("hit true\n"), "{out}");
    let w = r.game.world();
    let id = w.tree.find_by_name("Ball").unwrap();
    let o = w.tree.get(id).unwrap().kind.object().unwrap();
    assert!(o.y < -150.0, "fell to the ground: y = {}", o.y);
    assert!(r.line("Ball").is_none());
}

// ---- .mscn ----------------------------------------------------------------------------------

#[test]
fn mscn_stores_visible_and_flip_x() {
    let text = "mscn 1\n\nnode Main: Node\n    node Cat: GameObject\n        \
                texture = res(\"cat.png\")\n        visible = false\n        flipX = true\n    \
                end\nend\n";
    let desc = parse_scene(SourceId(0), text).unwrap();
    let written = write_scene(&desc, &ClassRegistry::builtin());
    assert_eq!(written, text);
    assert_eq!(parse_scene(SourceId(0), &written).unwrap(), desc);
    let mut r = run_scene(text, "print(Cat.visible, Cat.flipX)\n");
    assert_eq!(r.frames(1), "false true\n");
    assert!(r.line("Cat").is_none());
    // Defaults are not written.
    let plain = "mscn 1\n\nnode Main: Node\n    node Cat: GameObject\n        visible = true\n        \
                 flipX = false\n    end\nend\n";
    let written = write_scene(
        &parse_scene(SourceId(0), plain).unwrap(),
        &ClassRegistry::builtin(),
    );
    assert!(
        !written.contains("visible") && !written.contains("flipX"),
        "{written}"
    );
    // A wrong type in the file is an error of that line.
    let bad =
        "mscn 1\n\nnode Main: Node\n    node Cat: GameObject\n        visible = 0\n    end\nend\n";
    let e = open(bad, "").err().expect("a scene error");
    assert!(e.render().contains("visible"), "{}", e.render());
}

#[test]
fn class_body_lines_set_visible_and_flip_x() {
    let mut r = run("class Ghost\n    visible = false\n    flipX = true\nend\n\
         var g = create.class.Ghost(\"G\", 0, 0)\nprint(g.visible, g.flipX)\n");
    assert_eq!(r.frames(1), "false true\n");
}

// ---- hints ----------------------------------------------------------------------------------

#[test]
fn hints_for_visible_and_flip_x_mistakes() {
    let o = "var o = create.Square(\"O\", 0, 0, 5, 5)\n";
    for (src, want) in [
        ("o.hide()", "usage: obj.visible = false"),
        ("o.show()", "usage: obj.visible = true"),
        ("o.hide", "usage: obj.visible = false"),
        ("print(o.isVisible)", "usage: obj.visible = true / false"),
        ("o.setVisible(false)", "usage: obj.visible = true / false"),
        ("o.visible = 0", "usage: obj.visible = true / false"),
        ("o.visibility = false", "did you mean 'visible'"),
        ("o.flipY = true", "usage: obj.flipX = true"),
        ("o.flipped = true", "did you mean 'flipX'"),
        ("o.mirror = true", "did you mean 'flipX'"),
        ("o.flipX = \"yes\"", "usage: obj.flipX = true / false"),
        (
            "class A\n    func ready()\n        hide()\n    end\nend\ncreate.class.A(\"A\", 0, 0)",
            "visible = false",
        ),
    ] {
        let t = rendered(&format!("{o}{src}\n"));
        assert!(t.contains(want), "{src}:\n{t}");
    }
    // `visible` is no longer a wrong name for `alpha`.
    let t = rendered(&format!("{o}o.visibl = false\n"));
    assert!(t.contains("'visible'") && !t.contains("'alpha'"), "{t}");
}

#[test]
fn every_engine_name_stays_documented() {
    let mut r = run("");
    assert_eq!(r.game.vm().undocumented(), Vec::<String>::new());
}
