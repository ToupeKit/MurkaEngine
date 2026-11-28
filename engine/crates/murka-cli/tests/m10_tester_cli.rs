//! M10 tester: the platformer example driven by scripted fingers, `--debug-physics` in
//! snapshots, `murka check` on physics mistakes, and determinism of a whole headless run.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn murka(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_murka"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args(args)
        .output()
        .expect("run murka")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m10t_{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn project(name: &str, main: &str, manifest_extra: &str) -> PathBuf {
    let dir = tmp(name);
    std::fs::write(
        dir.join("project.mproj"),
        format!(
            "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
             scenes = {{Main: {{script: res(\"main.murka\")}}}}\n{manifest_extra}"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.murka"), main).unwrap();
    dir
}

/// A copy of the platformer example with a probe appended that prints the player's pose and
/// the coin counter every 10 physics steps.
fn platformer_probe(name: &str, extra: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/platformer");
    let dir = tmp(name);
    std::fs::copy(src.join("project.mproj"), dir.join("project.mproj")).unwrap();
    // The example's sounds (M11).
    std::fs::create_dir_all(dir.join("sounds")).unwrap();
    for entry in std::fs::read_dir(src.join("sounds")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, dir.join("sounds").join(path.file_name().unwrap())).unwrap();
    }
    let mut main = std::fs::read_to_string(src.join("main.murka")).unwrap();
    main.push_str(
        "\nvar probeSteps = 0\nfunc physicsUpdate(dt)\n    probeSteps += 1\n    \
         if probeSteps % 10 == 0 then\n        \
         print(f\"P {probeSteps} {math.round(Player.x)} {math.round(Player.y)} {coins} {Player.isGrounded}\")\n    end\nend\n",
    );
    main.push_str(extra);
    std::fs::write(dir.join("main.murka"), main).unwrap();
    dir
}

#[derive(Debug, Clone)]
struct Probe {
    step: i64,
    x: f64,
    y: f64,
    coins: i64,
    grounded: bool,
}

fn probes(stdout: &str) -> Vec<Probe> {
    stdout
        .lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() == 6 && t[0] == "P" {
                Some(Probe {
                    step: t[1].parse().ok()?,
                    x: t[2].parse().ok()?,
                    y: t[3].parse().ok()?,
                    coins: t[4].parse().ok()?,
                    grounded: t[5] == "true",
                })
            } else {
                None
            }
        })
        .collect()
}

fn run_platformer(name: &str, input: &str, frames: &str) -> (Vec<Probe>, String) {
    run_platformer_with(name, input, frames, "")
}

fn run_platformer_with(name: &str, input: &str, frames: &str, extra: &str) -> (Vec<Probe>, String) {
    let dir = platformer_probe(name, extra);
    let f = dir.join("input.txt");
    std::fs::write(&f, input).unwrap();
    let out = murka(&[
        "run",
        "--headless",
        "--frames",
        frames,
        "--input",
        f.to_str().unwrap(),
        dir.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    (probes(&stdout), stdout + &text(&out.stderr))
}

// Screen coordinates (1280x720, y up): LeftBtn (-540,-270), RightBtn (-380,-270),
// JumpBtn (500,-270).

#[test]
fn platformer_holding_right_walks_and_collects_the_ground_coin() {
    // Hold the right button from frame 30 to 150 (120 steps * 6 px = 720 px of walking).
    let (p, log) = run_platformer("walk", "30 down -380 -270\n150 up -380 -270\n", "200");
    assert!(!p.is_empty(), "no probes: {log}");
    let first = &p[0];
    assert!((first.x + 520.0).abs() < 5.0, "start x {first:?}");
    let last = p.last().unwrap();
    assert!(
        last.x > -200.0,
        "player did not walk right: {last:?}\n{log}"
    );
    // The coin at (-100, -260) is on the ground path: it must be collected.
    assert!(last.coins >= 1, "no coin collected: {last:?}\n{log}");
}

#[test]
fn platformer_tap_jump_leaves_the_ground_and_lands() {
    let (p, log) = run_platformer("jump", "60 tap 500 -270\n", "200");
    let ground = p.iter().find(|q| q.step == 50).expect("probe 50");
    let peak = p.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    assert!(ground.grounded, "{ground:?}");
    assert!(
        peak > ground.y + 100.0,
        "jump too low: ground {} peak {peak}\n{log}",
        ground.y
    );
    let end = p.last().unwrap();
    assert!(
        end.grounded && (end.y - ground.y).abs() < 2.0,
        "did not land: {end:?}"
    );
}

#[test]
fn platformer_double_tap_in_the_air_does_not_double_jump() {
    // Second tap 10 frames later, in the air: isGrounded guards it.
    let (p, _) = run_platformer("nodouble", "60 tap 500 -270\n75 tap 500 -270\n", "200");
    let ground = p.iter().find(|q| q.step == 50).unwrap().y;
    let peak = p.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    // 650 px/s up with g 980: peak 215. A double jump would exceed 300.
    assert!(
        peak - ground < 260.0,
        "double jump? peak {peak} ground {ground}"
    );
}

#[test]
fn platformer_left_wall_stops_the_player() {
    let (p, _) = run_platformer("leftwall", "10 down -540 -270\n150 up -540 -270\n", "180");
    let last = p.last().unwrap();
    // Wall at -730 +- 20 => player (half width 24) stops at about -686.
    assert!(last.x > -700.0, "went through the wall: {last:?}");
}

#[test]
fn platformer_keys_move_and_jump() {
    let (p, log) = run_platformer("keys", "30 key right\n60 key space\n", "150");
    let a = p.iter().find(|q| q.step == 20).unwrap();
    let last = p.last().unwrap();
    assert!(
        last.x > a.x + 20.0,
        "key right did not move: {a:?} -> {last:?}\n{log}"
    );
    let peak = p.iter().map(|q| q.y).fold(f64::MIN, f64::max);
    assert!(peak > a.y + 100.0, "key space did not jump");
}

#[test]
fn platformer_whole_run_is_deterministic() {
    let input = "30 down -380 -270\n100 tap 500 -270\n150 up -380 -270\n";
    let (a, _) = run_platformer("det1", input, "300");
    let (b, _) = run_platformer("det2", input, "300");
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

#[test]
fn platformer_spikes_respawn_the_player() {
    // The ball and crate are removed so that they cannot jam the player (see the next test).
    let (p, log) = run_platformer_with(
        "spikes",
        "20 down -380 -270\n300 up -380 -270\n",
        "340",
        "\ndestroy.object(Ball)\ndestroy.object(Crate)\n",
    );
    let respawned = p.windows(2).any(|w| w[1].x < w[0].x - 300.0);
    assert!(
        respawned,
        "no respawn seen; xs = {:?}\n{log}",
        p.iter().map(|q| q.x).collect::<Vec<_>>()
    );
}

#[test]
fn bug_platformer_pushing_the_crate_into_the_spikes_block_launches_the_player() {
    // Walking right on the ground (no jump) pushes the Crate into the Spikes block; the
    // player is then thrown up by ~130 px and flies over the spikes. Expected: the player stays near the ground.
    let (p, log) = run_platformer("ball", "20 down -380 -270\n300 up -380 -270\n", "300");
    let ground = p.iter().find(|q| q.step == 50).unwrap().y;
    // From step 50 on: before it the player is still falling from its spawn point.
    let peak = p
        .iter()
        .filter(|q| q.step >= 50)
        .map(|q| q.y)
        .fold(f64::MIN, f64::max);
    assert!(
        peak - ground < 30.0,
        "launched {} px up by the crate jam\n{log}",
        peak - ground
    );
}

#[test]
fn platformer_can_be_played_to_the_goal_with_the_buttons() {
    // Fixer: start to finish with the on-screen buttons only: walk right (the crate is
    // pushed to the first spikes and stays there), jump over the crate and the spikes,
    // jump onto the lift, jump from the lift to the platforms and walk into the flag.
    let input = "20 down -380 -270\n135 tap 500 -270 1\n200 up -380 -270\n\
                 282 down -380 -270\n283 tap 500 -270 1\n322 up -380 -270\n\
                 342 down -380 -270\n343 tap 500 -270 1\n";
    let (p, log) = run_platformer_with(
        "goal",
        input,
        "520",
        "\nfunc update(dt)\n    if won then print(\"WON\") end\nend\n",
    );
    assert!(
        log.contains("WON"),
        "the goal was not reached: {p:?}\n{log}"
    );
    assert!(!log.contains("Ой"), "{log}");
    // On the way: never thrown up higher than a jump (650 px/s: 215 px) above where it stood.
    let mut stood = p[0].y;
    for q in &p {
        assert!(
            q.y - stood < 230.0,
            "thrown up at {q:?} (stood at {stood})\n{log}"
        );
        if q.grounded {
            stood = q.y;
        }
    }
}

// ---------------------------------------------------------------- headless / check

#[test]
fn debug_physics_snapshot_of_the_platformer_has_lines_and_is_stable() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/platformer");
    let go = |extra: &[&str]| {
        let mut a = vec!["run", "--headless", "--frames", "60", "--snapshot"];
        a.extend_from_slice(extra);
        let d = dir.to_str().unwrap();
        a.push(d);
        let o = murka(&a);
        assert!(o.status.success(), "{}", text(&o.stderr));
        text(&o.stdout)
    };
    let plain = go(&[]);
    let d1 = go(&["--debug-physics"]);
    let d2 = go(&["--debug-physics"]);
    assert_eq!(plain.matches("\nline ").count(), 0);
    assert!(
        d1.matches("line ").count() > 40,
        "{}",
        d1.matches("line ").count()
    );
    assert_eq!(d1, d2, "debug snapshot not deterministic");
}

#[test]
fn check_catches_other_engine_callbacks_as_warnings() {
    let dir = project(
        "chk",
        "class P\n    func onCollisionEnter(other)\n    end\nend\nfunc FixedUpdate()\nend\n",
        "",
    );
    let o = murka(&["check", dir.to_str().unwrap()]);
    let all = text(&o.stdout) + &text(&o.stderr);
    assert!(
        all.contains("onCollisionEnter") && all.contains("FixedUpdate"),
        "{all}"
    );
}

#[test]
fn check_catches_unknown_physics_event_names() {
    let dir = project("chk2", "func onCollisionEnter(\"A\")\nend\n", "");
    let o = murka(&["check", dir.to_str().unwrap()]);
    let all = text(&o.stdout) + &text(&o.stderr);
    assert!(!o.status.success(), "{all}");
    assert!(all.contains("unknown event 'onCollisionEnter'"), "{all}");
}

#[test]
fn check_catches_wrong_collision_arity() {
    for src in [
        "func collision(\"A\", \"B\", \"C\")\nend\n",
        "func collision(1, 2)\nend\n",
        "func collision.class()\nend\n",
    ] {
        let dir = project("chk3", src, "");
        let o = murka(&["check", dir.to_str().unwrap()]);
        let all = text(&o.stdout) + &text(&o.stderr);
        assert!(!o.status.success(), "[{src}] accepted:\n{all}");
        assert!(all.contains("collision"), "[{src}] {all}");
    }
}

#[test]
fn check_catches_body_property_typos() {
    // Typos a beginner would make.
    for line in [
        "A.body.canrotate = false",
        "A.body.shape = 5",
        "A.boddy.shape = \"box\"",
        "A.groundcheck.distance = 3",
    ] {
        let dir = project(
            "chk4",
            &format!("var A = create.Square(\"A\", 0, 0, 10, 10)\n{line}\n"),
            "",
        );
        let o = murka(&["check", dir.to_str().unwrap()]);
        let all = text(&o.stdout) + &text(&o.stderr);
        let run = murka(&["run", "--headless", "--frames", "2", dir.to_str().unwrap()]);
        let rall = text(&run.stdout) + &text(&run.stderr);
        assert!(
            !run.status.success() && !rall.is_empty(),
            "[{line}] run accepted a typo:\n{rall}\ncheck: {all}"
        );
    }
}

#[test]
fn a_physics_runtime_error_shows_a_line_in_the_cli() {
    let dir = project(
        "rt",
        "var a = create.Square(\"A\", 0, 0, 10, 10)\na.type = static\na.jump(5)\n",
        "",
    );
    let o = murka(&["run", "--headless", "--frames", "2", dir.to_str().unwrap()]);
    assert!(!o.status.success());
    let e = text(&o.stderr);
    assert!(
        e.contains("main.murka:3") && e.contains("jump works only on dynamic"),
        "{e}"
    );
}

#[test]
fn many_bodies_headless_run_finishes_fast() {
    let dir = project(
        "many",
        "create.Square(\"Floor\", 0, -300, 800, 20).type = static\n\
         for i in range(300) do\n var b = create.Circle(\"C\", (i % 20) * 30 - 300, (i / 20) * 40, 12)\n b.type = dynamic\nend\n",
        "",
    );
    let t = std::time::Instant::now();
    let o = murka(&[
        "run",
        "--headless",
        "--frames",
        "600",
        dir.to_str().unwrap(),
    ]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}
