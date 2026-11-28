//! M12 through the `murka` binary: the cat example (every v1 runtime feature) passes
//! `murka check`, is played headless with scripted touches (menu → game → game over →
//! menu), and its best score is read back by a second process (saves survive a restart).

use std::path::{Path, PathBuf};
use std::process::Command;

fn murka() -> Command {
    Command::new(env!("CARGO_BIN_EXE_murka"))
}

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/catgame")
}

fn tmp(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("m12_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `murka run --headless --snapshot` of the example; returns stdout.
fn play(frames: u32, input: &str, saves: &Path) -> String {
    let dir = tmp(&format!("input_{frames}"));
    let input_file = dir.join("input.txt");
    std::fs::write(&input_file, input).unwrap();
    let out = murka()
        .args(["run", "--headless", "--snapshot", "--frames"])
        .arg(frames.to_string())
        .arg("--input")
        .arg(&input_file)
        .arg("--save-dir")
        .arg(saves)
        .arg(example())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    assert!(stderr.is_empty(), "stderr: {stderr}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_example_checks_clean() {
    let out = murka().arg("check").arg(example()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(
        format!("{stdout}{stderr}").contains("0 error(s), 0 warning(s)"),
        "{stdout}{stderr}"
    );
}

#[test]
fn menu_game_over_and_the_best_score_after_a_restart() {
    let saves = tmp("saves");
    // The menu: a running cat (frame animation) and the best score from no saves.
    let menu = play(5, "", &saves);
    assert!(menu.contains("\"Best\" text \"Рекорд: 0\""), "{menu}");
    assert!(
        menu.contains("\"MenuCat\" sprite \"pictures/cat_run1.png\""),
        "{menu}"
    );

    // Play: tap Play, run right (the run animation), jump, then wait for three rocks; tap
    // "Меню" after the game is over (taps there do nothing while the game runs).
    let mut input = String::from("10 tap 0 -20\n30 down -370 -280\n");
    let running = play(60, &input, &saves);
    assert!(
        running.contains("\"Cat\" sprite \"pictures/cat_run"),
        "{running}"
    );
    // Running right: the pictures as drawn; running left: mirrored (flipX).
    let cat_line = |snapshot: &str| {
        snapshot
            .lines()
            .find(|l| l.contains("\"Cat\" sprite"))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(!cat_line(&running).contains("flipX"), "{running}");
    let left = play(60, "10 tap 0 -20\n30 down -540 -280\n", &tmp("saves-left"));
    let cat = cat_line(&left);
    assert!(
        cat.contains("pictures/cat_run") && cat.ends_with(" flipX"),
        "{left}"
    );
    input.push_str("90 up -370 -280\n100 tap 500 -280\n");
    let jumping = play(110, &input, &saves);
    assert!(
        jumping.contains("\"Cat\" sprite \"pictures/cat_jump.png\""),
        "{jumping}"
    );
    for frame in (2000..=9000).step_by(500) {
        input.push_str(&format!("{frame} tap 0 -140\n"));
    }
    let back = play(9100, &input, &saves);
    assert!(back.contains("\"Title\" text \"Котик и рыбки\""), "{back}");
    let saved = std::fs::read_to_string(saves.join("save.msav")).unwrap();
    assert!(saved.contains("games = 1"), "{saved}");
    // The best score is saved only when it is more than 0 (fish are caught by chance).
    let best: i64 = saved
        .lines()
        .find_map(|l| l.strip_prefix("best = "))
        .map_or(0, |v| v.trim().parse().unwrap_or(-1));
    assert!(best >= 0, "{saved}");
    assert!(
        back.contains(&format!("\"Best\" text \"Рекорд: {best}\"")),
        "{back}"
    );
    assert!(back.contains("\"Last\" text \"Последняя игра: "), "{back}");
    assert!(back.contains("\"Games\" text \"Игр: 1\""), "{back}");

    // A new process reads the record back.
    let again = play(3, "", &saves);
    assert!(
        again.contains(&format!("\"Best\" text \"Рекорд: {best}\"")),
        "{again}"
    );
    assert!(again.contains("\"Games\" text \"Игр: 1\""), "{again}");
}
