//! Headless engine tests: fixture projects, scene switching, the frame loop with a virtual
//! clock, deferred destruction and `DrawList` snapshots (`docs/ARCHITECTURE.md` §16).

use std::path::PathBuf;

use murka_core::draw::DrawSink;
use murka_core::engine::{CurrentScene, MAX_FIXED_STEPS};
use murka_core::node::{BodyType, ObjectData};
use murka_core::tree::NodeStatus;
use murka_core::{
    ClassRegistry, Color, DirVfs, Engine, FrameHooks, Manifest, MemoryVfs, NoHooks, NodeId,
    NodeKind, PropValue, ResPath, SceneTree, World,
};
use murka_lang::SourceId;

const DT: f64 = 1.0 / 60.0;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name)
}

fn open_fixture(name: &str) -> Engine {
    let vfs = DirVfs::new(fixture(name)).unwrap();
    match Engine::open(Box::new(vfs)) {
        Ok((engine, warnings)) => {
            assert!(warnings.is_empty(), "{warnings:?}");
            engine
        }
        Err(e) => panic!("{}", e.render()),
    }
}

fn start(engine: &mut Engine, hooks: &mut dyn FrameHooks) {
    if let Err(e) = engine.start(hooks) {
        panic!("{}", e.render());
    }
}

fn snapshot(engine: &mut Engine, hooks: &mut dyn FrameHooks) -> String {
    match engine.frame(DT, hooks) {
        Ok(_) => engine.draw_list().snapshot(&engine.world.tree),
        Err(e) => panic!("{}", e.render()),
    }
}

/// A project in memory: a manifest with the given scenes plus files.
fn memory_engine(scenes: &str, files: &[(&str, &str)]) -> Engine {
    let manifest_text = format!("mproj 1\nname = \"T\"\nmainScene = \"Main\"\nscenes = {scenes}\n");
    let (manifest, _) = Manifest::parse(SourceId(0), &manifest_text).unwrap();
    let mut vfs = MemoryVfs::new();
    for (path, text) in files {
        vfs.insert(ResPath::new(path).unwrap(), *text);
    }
    Engine::new(manifest, Box::new(vfs))
}

fn names(tree: &SceneTree, ids: &[NodeId]) -> Vec<String> {
    ids.iter()
        .map(|&id| tree.get(id).unwrap().name().to_owned())
        .collect()
}

#[test]
fn menu_scene_from_fixture() {
    let mut engine = open_fixture("scenes");
    start(&mut engine, &mut NoHooks);
    let w = &engine.world;
    let scene = w.current_scene().unwrap();
    assert_eq!(scene.name, "Menu");
    assert_eq!(
        scene.script,
        Some(ResPath::new("scripts/menu.murka").unwrap())
    );
    assert_eq!(
        names(&w.tree, &w.tree.tree_order()),
        ["Menu", "Title", "PlayButton", "Cam"]
    );
    let snap = snapshot(&mut engine, &mut NoHooks);
    assert_eq!(
        snap,
        "clear #1d1d26ff design 1280x720 camera (0, 0) zoom 1\n\
         world \"Title\" text \"Cat Runner\" font default at (0, 200) size (337, 87) rot 0 scale 2 #ffcc00ff\n\
         world \"PlayButton\" rect at (0, -100) size (300, 120) rot 0 round 20 #32a836ff\n"
    );
}

#[test]
fn level_scene_instances_overrides_and_fixed_objects() {
    let mut engine = open_fixture("scenes");
    start(&mut engine, &mut NoHooks);
    let title = engine.world.tree.find_by_name("Title").unwrap();
    engine.world.switch_scene("Level").unwrap();
    // The switch happens at the end of the frame.
    assert!(engine.world.tree.is_alive(title));
    let snap = snapshot(&mut engine, &mut NoHooks);
    assert_eq!(engine.world.tree.status(title), NodeStatus::Destroyed);
    assert!(engine.world.tree.find_by_name("PlayButton").is_none());

    let w = &engine.world;
    assert_eq!(w.current_scene().unwrap().name, "Level");
    assert_eq!(
        names(&w.tree, &w.tree.tree_order()),
        ["Level", "Floor", "Hero", "Hat", "Coin", "Gem", "Score"]
    );
    let hero = w.tree.find_by_name("Hero").unwrap();
    assert!(
        w.tree.find_by_name("Player").is_none(),
        "the instance root takes the instance name"
    );
    let o = w.tree.get(hero).unwrap().kind.object().unwrap();
    assert_eq!(
        (o.x, o.rotation, o.body_type, o.body_can_rotate),
        (-200.0, 90.0, Some(BodyType::Dynamic), false)
    );
    let script = w.tree.get(hero).unwrap().script.clone().unwrap();
    assert_eq!(script.path, ResPath::new("scripts/player.murka").unwrap());
    assert_eq!(
        script.fields,
        vec![("speed".to_owned(), murka_core::DataValue::Float(250.0))]
    );
    let hat = w.tree.get_at_path(hero, "Hat").unwrap();
    assert_eq!(
        w.tree.property(hat, "color"),
        Some(PropValue::Color(Color::rgb(0.0, 0.0, 255.0)))
    );
    assert_eq!(w.tree.path_of(hat), "Level/Hero/Hat");

    assert_eq!(
        snap,
        "clear #1d1d26ff design 1280x720 camera (0, 0) zoom 1\n\
         world \"Floor\" rect at (0, -300) size (1280, 40) rot 0 round 0 #808080ff\n\
         world \"Hero\" sprite \"sprites/player.png\" at (-200, 0) size (2, 2) rot 90 round 0 tscale 1 #ffffffff\n\
         world \"Hat\" rect at (-140, 0) size (40, 20) rot 90 round 0 #0000ffff\n\
         world \"Coin\" circle at (100, 0) r 15 #ffd700ff\n\
         fixed \"Score\" text \"Score: 0\" font default at (-560, 320) size (118, 44) rot 0 scale 1 #ffffff80\n"
    );

    // Leaving and coming back starts the scene fresh.
    let old_hero = hero;
    engine.world.reload_scene().unwrap();
    snapshot(&mut engine, &mut NoHooks);
    let new_hero = engine.world.tree.find_by_name("Hero").unwrap();
    assert_ne!(new_hero, old_hero);
    assert!(!engine.world.tree.is_alive(old_hero));
    assert_eq!(engine.world.tree.len(), 7);
}

#[test]
fn scene_without_file_has_an_empty_root() {
    let mut engine = open_fixture("scenes");
    start(&mut engine, &mut NoHooks);
    engine.world.switch_scene("Empty").unwrap();
    snapshot(&mut engine, &mut NoHooks);
    let tree = &engine.world.tree;
    assert_eq!(names(tree, &tree.tree_order()), ["Empty"]);
    assert_eq!(tree.len(), 1);
    assert!(matches!(
        engine.world.switch_scene("Nope"),
        Err(murka_core::EngineError::UnknownScene(_))
    ));
}

#[test]
fn preload_and_unload() {
    let mut engine = open_fixture("scenes");
    start(&mut engine, &mut NoHooks);
    let level = ResPath::new("scenes/level.mscn").unwrap();
    assert!(!engine.world.library().is_cached(&level));
    engine.world.preload_scene("Level").unwrap();
    assert!(engine.world.library().is_cached(&level));
    engine.world.unload_scene("Level");
    assert!(!engine.world.library().is_cached(&level));
}

/// Stands in for the scene script of the two-button example until part B runs it, and
/// keeps a finger on one button.
struct TwoButtonsScript {
    finger_on: Option<&'static str>,
}

impl FrameHooks for TwoButtonsScript {
    fn scene_started(&mut self, world: &mut World, entered: &[NodeId]) {
        assert_eq!(names(&world.tree, entered), ["Main"]);
        // create.class.Player("Player", 300, 300) with the class body lines.
        let player = ObjectData {
            x: 300.0,
            y: 300.0,
            texture: Some(ResPath::new("sprites/player.jpg").unwrap()),
            body_type: Some(BodyType::Dynamic),
            // A dynamic body really falls since M10; without gravity it stays where the
            // buttons put it, which is what this test is about.
            gravity: 0.0,
            ..ObjectData::default()
        };
        world
            .create_object("Player", NodeKind::GameObject(player))
            .unwrap();
        world
            .create_square("InLeft", -300.0, -100.0, 100.0, 100.0)
            .unwrap();
        world
            .create_square("InRight", -150.0, -100.0, 100.0, 100.0)
            .unwrap();
    }

    fn hold(&mut self, world: &mut World, _dt: f64) {
        // func hold("InLeft") Player.move(-5, 0) end (without collisions until M10).
        let dx = match self.finger_on {
            Some("InLeft") => -5.0,
            Some("InRight") => 5.0,
            _ => return,
        };
        let player = world.tree.find_by_name("Player").unwrap();
        let o = world
            .tree
            .get_mut(player)
            .unwrap()
            .kind
            .object_mut()
            .unwrap();
        o.x += dx;
    }
}

#[test]
fn two_buttons_example() {
    let mut engine = open_fixture("two-buttons");
    let mut script = TwoButtonsScript { finger_on: None };
    start(&mut engine, &mut script);
    let scene = engine.world.current_scene().unwrap();
    assert_eq!(scene.script, Some(ResPath::new("main.murka").unwrap()));
    assert_eq!(
        snapshot(&mut engine, &mut script),
        "clear #1d1d26ff design 720x1280 camera (0, 0) zoom 1\n\
         world \"Player\" sprite \"sprites/player.jpg\" at (300, 300) size (8, 8) rot 0 round 0 tscale 1 #ffffffff\n\
         world \"InLeft\" rect at (-300, -100) size (100, 100) rot 0 round 0 #ffffffff\n\
         world \"InRight\" rect at (-150, -100) size (100, 100) rot 0 round 0 #ffffffff\n"
    );
    // Hold "InLeft" for one second: 60 fixed steps of -5 px.
    script.finger_on = Some("InLeft");
    for _ in 0..60 {
        engine.frame(DT, &mut script).unwrap();
    }
    let player = engine.world.tree.find_by_name("Player").unwrap();
    assert_eq!(
        engine.world.tree.property(player, "x"),
        Some(PropValue::Float(0.0))
    );
}

/// Test code run from inside a hook.
type WorldFn = Box<dyn FnMut(&mut World)>;

/// Records what the frame loop calls.
#[derive(Default)]
struct Recorder {
    log: Vec<&'static str>,
    holds: u32,
    physics: u32,
    updates: u32,
    update_time: f64,
    animate_time: f64,
    freed: Vec<NodeId>,
    /// Run during `update` in the next frame only.
    on_update: Option<WorldFn>,
    /// Run during `hold`.
    on_hold: Option<WorldFn>,
}

impl FrameHooks for Recorder {
    fn input(&mut self, _: &mut World) {
        self.log.push("input");
    }
    fn hold(&mut self, w: &mut World, dt: f64) {
        assert_eq!(dt, DT);
        self.holds += 1;
        self.log.push("hold");
        if let Some(f) = &mut self.on_hold {
            f(w);
        }
    }
    fn physics_update(&mut self, _: &mut World, dt: f64) {
        assert_eq!(dt, DT);
        self.physics += 1;
        self.log.push("physicsUpdate");
    }
    fn collisions(&mut self, _: &mut World) {
        self.log.push("collisions");
    }
    fn animate(&mut self, _: &mut World, dt: f64) {
        self.animate_time += dt;
        self.log.push("animate");
    }
    fn update(&mut self, w: &mut World, dt: f64) {
        self.updates += 1;
        self.update_time += dt;
        self.log.push("update");
        if let Some(mut f) = self.on_update.take() {
            f(w);
        }
    }
    fn nodes_freed(&mut self, _: &mut World, freed: &[NodeId]) {
        self.freed.extend_from_slice(freed);
        self.log.push("freed");
    }
    fn scene_ending(&mut self, _: &mut World, _: &CurrentScene) {
        self.log.push("sceneEnding");
    }
    fn scene_started(&mut self, _: &mut World, _: &[NodeId]) {
        self.log.push("sceneStarted");
    }
    fn game_restarting(&mut self, _: &mut World) {
        self.log.push("restarting");
    }
    fn end_of_frame(&mut self, _: &mut World) {
        self.log.push("endOfFrame");
    }
    fn collect_garbage(&mut self, _: &mut World) {
        self.log.push("gc");
    }
    fn draw_object(&mut self, _: &SceneTree, _: NodeId, _: &mut DrawSink<'_>) {
        self.log.push("drawObject");
    }
    fn draw_scene(&mut self, _: &SceneTree, _: &mut DrawSink<'_>) {
        self.log.push("drawScene");
    }
}

fn plain_engine() -> (Engine, Recorder) {
    let mut engine = memory_engine("{Main: {}, Other: {}}", &[]);
    let mut rec = Recorder::default();
    engine.start(&mut rec).unwrap();
    rec.log.clear();
    (engine, rec)
}

#[test]
fn phase_order_in_one_frame() {
    let (mut engine, mut rec) = plain_engine();
    engine
        .world
        .create_square("A", 0.0, 0.0, 10.0, 10.0)
        .unwrap();
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(
        rec.log,
        [
            "input",
            "hold",
            "physicsUpdate",
            "collisions",
            "animate",
            "update",
            "endOfFrame",
            "gc",
            "drawObject",
            "drawScene"
        ]
    );
}

#[test]
fn fixed_steps_follow_a_virtual_clock() {
    let (mut engine, mut rec) = plain_engine();
    for _ in 0..60 {
        engine.frame(DT, &mut rec).unwrap();
    }
    assert_eq!((rec.holds, rec.physics, rec.updates), (60, 60, 60));
    assert!((rec.update_time - 1.0).abs() < 1e-9);
    assert_eq!(engine.physics_steps(), 60);

    // 30 Hz frames: two fixed steps each.
    let mut rec = Recorder::default();
    for _ in 0..30 {
        engine.frame(2.0 * DT, &mut rec).unwrap();
    }
    assert_eq!(rec.physics, 60);
    assert_eq!(engine.last_frame().fixed_steps, 2);

    // Uneven frames still add up.
    let mut rec = Recorder::default();
    for i in 0..100 {
        engine
            .frame(if i % 2 == 0 { 0.004 } else { 0.026 }, &mut rec)
            .unwrap();
    }
    assert_eq!(rec.physics, 90);
}

#[test]
fn long_frames_are_clamped_and_the_step_limit_drops_time() {
    let (mut engine, mut rec) = plain_engine();
    engine.frame(5.0, &mut rec).unwrap();
    let stats = engine.last_frame().clone();
    assert_eq!(stats.dt, 0.1);
    // 0.1 s is 6 fixed steps at 60 Hz, but at most MAX_FIXED_STEPS run.
    assert_eq!(stats.fixed_steps, MAX_FIXED_STEPS);
    assert!(stats.dropped_time);
    assert_eq!(rec.physics, MAX_FIXED_STEPS);
    // The dropped time does not come back next frame.
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(engine.last_frame().fixed_steps, 1);
    // Bad clocks give a zero-length frame.
    engine.frame(f64::NAN, &mut rec).unwrap();
    engine.frame(-1.0, &mut rec).unwrap();
    assert_eq!(engine.last_frame().dt, 0.0);
}

#[test]
fn time_scale_scales_physics_and_update() {
    let (mut engine, mut rec) = plain_engine();
    engine.world.game.time_scale = 0.5;
    for _ in 0..60 {
        engine.frame(DT, &mut rec).unwrap();
    }
    assert_eq!(rec.physics, 30);
    assert_eq!(rec.updates, 60);
    assert!((rec.update_time - 0.5).abs() < 1e-9);
    assert!((rec.animate_time - 0.5).abs() < 1e-9);

    let mut rec = Recorder::default();
    engine.world.game.time_scale = 2.0;
    for _ in 0..60 {
        engine.frame(DT, &mut rec).unwrap();
    }
    assert_eq!(rec.physics, 120);
    assert!((rec.update_time - 2.0).abs() < 1e-9);

    let mut rec = Recorder::default();
    engine.world.game.time_scale = 0.0;
    for _ in 0..10 {
        engine.frame(DT, &mut rec).unwrap();
    }
    assert_eq!((rec.physics, rec.holds, rec.update_time), (0, 0, 0.0));
    assert_eq!(rec.updates, 10, "update still runs, with dt 0");
}

#[test]
fn paused_game_only_runs_input_and_hold() {
    let (mut engine, mut rec) = plain_engine();
    engine.world.game.paused = true;
    engine.world.game.time_scale = 0.25;
    for _ in 0..60 {
        engine.frame(DT, &mut rec).unwrap();
    }
    // `hold` keeps its real-time rate while paused, whatever the time scale.
    assert_eq!(rec.holds, 60);
    assert_eq!((rec.physics, rec.updates), (0, 0));
    assert_eq!(rec.animate_time, 0.0);
    assert!(engine.last_frame().paused);
    assert_eq!(engine.last_frame().scaled_dt, 0.0);
    assert_eq!(rec.log.iter().filter(|&&s| s == "input").count(), 60);

    // A "resume" button held down: the hold handler unpauses, update runs the same frame.
    let mut rec = Recorder {
        on_hold: Some(Box::new(|w: &mut World| w.game.paused = false)),
        ..Recorder::default()
    };
    engine.world.game.time_scale = 1.0;
    engine.frame(DT, &mut rec).unwrap();
    assert!(!engine.world.game.paused);
    assert_eq!(rec.updates, 1);
}

#[test]
fn destroy_is_deferred_to_the_end_of_the_frame() {
    let (mut engine, mut rec) = plain_engine();
    let a = engine
        .world
        .create_square("A", 0.0, 0.0, 10.0, 10.0)
        .unwrap();
    let b = engine
        .world
        .create_square("B", 20.0, 0.0, 10.0, 10.0)
        .unwrap();
    rec.on_update = Some(Box::new(move |w: &mut World| {
        // A snapshot of the tree taken before the destroy stays safe to iterate.
        let snapshot = w.tree.tree_order();
        assert!(w.tree.destroy(a));
        // The name stops working at once; the slot lives until the flush.
        assert!(w.tree.find_by_name("A").is_none());
        assert_eq!(w.tree.status(a), NodeStatus::Destroyed);
        let alive: Vec<NodeId> = snapshot
            .into_iter()
            .filter(|&n| w.tree.is_alive(n))
            .collect();
        assert_eq!(alive.len(), 2);
    }));
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(rec.freed, [a]);
    let pos = |s: &str| rec.log.iter().position(|&x| x == s).unwrap();
    assert!(pos("update") < pos("freed") && pos("freed") < pos("endOfFrame"));
    // Freed before drawing: only B is drawn.
    let items = &engine.draw_list().items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].node, Some(b));
}

#[test]
fn shared_names_find_the_oldest() {
    let (mut engine, mut rec) = plain_engine();
    let w = &mut engine.world;
    let first = w.create_square("Enemy", 0.0, 0.0, 10.0, 10.0).unwrap();
    let second = w.create_circle("Enemy", 50.0, 0.0, 5.0).unwrap();
    assert_eq!(w.tree.find_by_name("Enemy"), Some(first));
    assert_eq!(w.tree.find_all_by_name("Enemy"), &[first, second]);
    w.tree.destroy(first);
    assert_eq!(w.tree.find_by_name("Enemy"), Some(second));
    let objects = w
        .tree
        .find_by_class(&w.registry, ClassRegistry::GAME_OBJECT);
    assert_eq!(objects, [second]);
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(engine.world.tree.find_all_by_name("Enemy"), &[second]);
}

#[test]
fn switching_scenes_ends_the_old_one() {
    let (mut engine, mut rec) = plain_engine();
    let w = &mut engine.world;
    let obj = w.create_square("A", 0.0, 0.0, 10.0, 10.0).unwrap();
    // A detached object (made with Player() and never added) belongs to the scene too.
    let loose = w
        .tree
        .create("Loose", NodeKind::GameObject(ObjectData::default()))
        .unwrap();
    let old_root = w.current_scene().unwrap().root;
    rec.on_update = Some(Box::new(|w: &mut World| {
        w.switch_scene("Other").unwrap();
        // Still the old scene until the flush.
        assert_eq!(w.current_scene().unwrap().name, "Main");
    }));
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(engine.world.current_scene().unwrap().name, "Other");
    for id in [obj, loose, old_root] {
        assert_eq!(engine.world.tree.status(id), NodeStatus::Destroyed);
        assert!(rec.freed.contains(&id));
    }
    let pos = |s: &str| rec.log.iter().position(|&x| x == s).unwrap();
    assert!(pos("update") < pos("sceneEnding"));
    assert!(pos("sceneEnding") < pos("sceneStarted"));
    assert!(pos("sceneStarted") < pos("endOfFrame"));
    assert_eq!(engine.world.tree.len(), 1);
}

#[test]
fn restart_resets_settings_and_returns_to_the_main_scene() {
    let (mut engine, mut rec) = plain_engine();
    engine.world.switch_scene("Other").unwrap();
    engine.frame(DT, &mut rec).unwrap();
    engine.world.game.gravity = 300.0;
    engine.world.game.time_scale = 0.5;
    engine.world.restart();
    engine.frame(DT, &mut rec).unwrap();
    assert_eq!(engine.world.current_scene().unwrap().name, "Main");
    assert_eq!(engine.world.game.gravity, 100.0);
    assert_eq!(engine.world.game.time_scale, 1.0);
    assert!(rec.log.contains(&"restarting"));
    engine.world.exit();
    assert!(engine.world.exit_requested());
}

#[test]
fn objects_need_a_running_scene() {
    let mut engine = memory_engine("{Main: {}}", &[]);
    assert!(matches!(
        engine.world.create_square("A", 0.0, 0.0, 1.0, 1.0),
        Err(murka_core::EngineError::NoScene)
    ));
    // Frames without a scene draw nothing.
    engine.frame(DT, &mut NoHooks).unwrap();
    assert!(engine.draw_list().items.is_empty());
}

fn start_error(files: &[(&str, &str)]) -> String {
    let mut engine = memory_engine("{Main: {file: res(\"main.mscn\")}}", files);
    let err = engine.start(&mut NoHooks).unwrap_err();
    assert!(
        engine.world.tree.is_empty(),
        "nothing is left behind after an error"
    );
    err.render()
}

#[test]
fn scene_errors_have_file_positions() {
    let msg = start_error(&[(
        "main.mscn",
        "mscn 1\nnode Main: Node\n    node A: Sprite\n    end\nend\n",
    )]);
    assert!(
        msg.contains("main.mscn:3:5: error: unknown node type 'Sprite'"),
        "{msg}"
    );

    let msg = start_error(&[(
        "main.mscn",
        "mscn 1\nnode Main: Node\n    node A: GameObject\n        alpha = \"half\"\n    end\nend\n",
    )]);
    assert!(
        msg.contains("main.mscn:4:9: error: 'alpha' needs a number, found string"),
        "{msg}"
    );

    let msg = start_error(&[(
        "main.mscn",
        "mscn 1\nnode Main: Node\n    node A: GameObject\n        texture = res(\"missing.png\")\n    end\nend\n",
    )]);
    assert!(
        msg.contains("main.mscn:4:9: error: file 'missing.png' does not exist"),
        "{msg}"
    );

    let msg = start_error(&[("main.mscn", "mscn 1\nnode Main: GameObject\nend\n")]);
    assert!(
        msg.contains("the root of a scene file must be a 'Node'"),
        "{msg}"
    );

    let msg = start_error(&[]);
    assert!(msg.contains("cannot read 'main.mscn'"), "{msg}");

    let msg = start_error(&[(
        "main.mscn",
        "mscn 1\nnode Main: Node\n    node A: GameObject\n    end\n",
    )]);
    assert!(
        msg.contains("main.mscn:5:1: error: missing 'end' for 'Main'"),
        "{msg}"
    );
}

#[test]
fn instance_cycles_and_broken_sub_scenes() {
    let msg = start_error(&[
        (
            "main.mscn",
            "mscn 1\nnode Main: Node\n    instance A: res(\"a.mscn\")\n    end\nend\n",
        ),
        (
            "a.mscn",
            "mscn 1\nnode A: GameObject\n    instance B: res(\"b.mscn\")\n    end\nend\n",
        ),
        (
            "b.mscn",
            "mscn 1\nnode B: GameObject\n    instance A: res(\"a.mscn\")\n    end\nend\n",
        ),
    ]);
    assert!(
        msg.contains("b.mscn:3:5: error: instance cycle: main.mscn -> a.mscn -> b.mscn -> a.mscn"),
        "{msg}"
    );

    let msg = start_error(&[
        (
            "main.mscn",
            "mscn 1\nnode Main: Node\n    instance A: res(\"a.mscn\")\n    end\nend\n",
        ),
        ("a.mscn", "mscn 1\nnode A: GameObject\n    x = \nend\n"),
    ]);
    assert!(
        msg.contains("main.mscn:3:5: error: scene 'a.mscn' has errors"),
        "{msg}"
    );
    assert!(
        msg.contains("a.mscn:4:1: note: expected a value, found 'end'"),
        "{msg}"
    );
}

#[test]
fn warnings_do_not_stop_a_scene() {
    let mut engine = memory_engine(
        "{Main: {file: res(\"main.mscn\")}}",
        &[
            (
                "main.mscn",
                "mscn 1\nnode Main: Node\n    instance E: res(\"e.mscn\")\n        override \"Gone\"\n            x = 1\n        end\n    end\n    node A: GameObject\n        speed = 5\n        xy = [1, 2]\n    end\nend\n",
            ),
            ("e.mscn", "mscn 1\nnode E: GameObject\nend\n"),
        ],
    );
    engine.start(&mut NoHooks).unwrap();
    let warnings = engine.world.take_warnings();
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(
        warnings[0].contains("main.mscn:4:9: warning: override \"Gone\": no node at this path")
    );
    assert!(
        warnings[1].contains("main.mscn:9:9: warning: unknown property 'speed' for GameObject")
    );
    assert!(warnings[2].contains("'xy' for GameObject (it is not stored in scenes)"));
    assert!(engine.world.take_warnings().is_empty());
}
