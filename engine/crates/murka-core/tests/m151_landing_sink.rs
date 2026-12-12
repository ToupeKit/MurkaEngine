//! M15.1: a dynamic box sank about 10 px into the ground one step after landing from a jump
//! (`create.Square` 100x100 on a static ground, `jump(600)`), then was pushed out softly over
//! many frames. Circles were fine.

use murka_core::{Game, GameConfig, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {script: res(\"main.murka\")}}\n\
    display = {width: 800, height: 600, stretch: \"keep\", orientation: \"landscape\"}\n";

const JUMP_TICK: u32 = 120;

/// Runs `create` (which makes the object `B`) on the ground of the user's report, lets it rest,
/// jumps at `speed` and returns (resting y, y every tick after the jump).
fn landing(create: &str, speed: f64) -> (f64, Vec<f64>) {
    let main = format!(
        "create.Square(\"Ground\", 0, -160, 1600, 128)\n\
         Ground.type = static\n\
         {create}\n\
         B.type = dynamic\n\
         var t = 0\n\
         func update(dt)\n\
             t += 1\n\
             if t == {JUMP_TICK} then B.jump({speed}) end\n\
             print(t, B.y)\n\
         end\n"
    );
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..(JUMP_TICK + 300) {
        game.frame(DT).unwrap_or_else(|e| panic!("{}", e.render()));
    }
    game.vm().flush_output();
    let ys: Vec<(u32, f64)> = out
        .contents()
        .lines()
        .filter_map(|l| {
            let (a, b) = l.split_once(' ')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect();
    let rest = ys.iter().find(|r| r.0 == JUMP_TICK - 1).unwrap().1;
    let after = ys
        .iter()
        .filter(|r| r.0 >= JUMP_TICK)
        .map(|r| r.1)
        .collect();
    (rest, after)
}

/// Checks that the object jumped and never went more than 1 px below its resting height.
fn check(what: &str, create: &str, speed: f64, failures: &mut Vec<String>) {
    let (rest, ys) = landing(create, speed);
    let peak = ys.iter().copied().fold(f64::MIN, f64::max);
    assert!(
        peak > rest + 20.0,
        "{what} jump {speed}: did not jump ({ys:?})"
    );
    let lowest = ys.iter().copied().fold(f64::MAX, f64::min);
    if rest - lowest > 1.0 {
        failures.push(format!(
            "{what} jump {speed}: sank {:.2} px (rest {rest}, lowest {lowest})",
            rest - lowest
        ));
    }
    let end = *ys.last().unwrap();
    assert!(
        (end - rest).abs() < 0.5,
        "{what} jump {speed}: rests at {end}, was {rest}"
    );
}

#[test]
fn the_reported_box_does_not_sink_into_the_ground_after_jump_600() {
    let mut failures = Vec::new();
    check(
        "box 100x100",
        "create.Square(\"B\", 0, 192, 100, 100)",
        600.0,
        &mut failures,
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn landing_boxes_and_circles_never_sink_into_the_ground() {
    let shapes = [
        ("box 100x100", "create.Square(\"B\", 0, 192, 100, 100)"),
        ("box 50x50", "create.Square(\"B\", 0, 192, 50, 50)"),
        ("box 200x60", "create.Square(\"B\", 0, 192, 200, 60)"),
        ("box 40x120", "create.Square(\"B\", 0, 192, 40, 120)"),
        ("circle r50", "create.Circle(\"B\", 0, 192, 50)"),
        ("circle r20", "create.Circle(\"B\", 0, 192, 20)"),
    ];
    let mut failures = Vec::new();
    for (what, create) in shapes {
        let mut speed = 300.0;
        while speed <= 1500.0 {
            check(what, create, speed, &mut failures);
            speed += 50.0;
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
}
