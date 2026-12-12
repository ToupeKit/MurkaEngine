//! M15.1 part T: the catgame cat (a dynamic body with a traced outline) dipped about 5.5 px into
//! the ground on every landing.

use std::path::{Path, PathBuf};

use murka_core::{Game, GameConfig, MemoryVfs};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

fn read_dir(dir: &Path, base: &Path, mut vfs: MemoryVfs, skip: &[&str]) -> MemoryVfs {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            vfs = read_dir(&p, base, vfs, skip);
            continue;
        }
        let rel = p
            .strip_prefix(base)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        if rel == "game.murka" || skip.contains(&rel.as_str()) || rel.ends_with(".apk") {
            continue;
        }
        let mut data = std::fs::read(&p).unwrap();
        if rel == "project.mproj" {
            data = String::from_utf8(data)
                .unwrap()
                .replace("mainScene = \"Menu\"", "mainScene = \"Game\"")
                .into_bytes();
        }
        vfs = vfs.with_file(&rel, data).unwrap();
    }
    vfs
}

/// The catgame's Game scene with `extra` before its script and `files` added; the cat jumps at
/// tick 90. Returns (resting y before the jump, lowest y after it, y every tick from 60).
fn catgame_landing(extra: &str, files: &[(&str, Vec<u8>)]) -> (f64, f64, Vec<(u32, f64)>) {
    let base: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/catgame");
    let skip: Vec<&str> = files.iter().map(|f| f.0).collect();
    let mut vfs = read_dir(&base, &base, MemoryVfs::new(), &skip);
    for (name, data) in files {
        vfs = vfs.with_file(name, data.clone()).unwrap();
    }
    let old = std::fs::read_to_string(base.join("game.murka")).unwrap();
    let script = format!(
        "create.Animation(\"Run\", \"pictures/cat_run1.png\", \"pictures/cat_run2.png\", \
         \"pictures/cat_run3.png\", \"pictures/cat_run4.png\")\n\
         var tf = 0\n\
         func update(dt)\n\
             tf += 1\n\
             if tf == 90 then Cat.jump(650) end\n\
             if tf >= 60 then print(tf, Cat.y) end\n\
         end\n\
         {extra}\n{old}\n"
    );
    vfs = vfs.with_file("game.murka", script).unwrap();
    let config = GameConfig {
        random_seed: Some(3),
        ..GameConfig::default()
    };
    let mut game = Game::open(Box::new(vfs), config).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    game.start().unwrap_or_else(|e| panic!("{}", e.render()));
    for _ in 0..260 {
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
    let ground = ys.iter().find(|r| r.0 == 80).unwrap().1;
    let lowest = ys.iter().map(|r| r.1).fold(f64::MAX, f64::min);
    (ground, lowest, ys)
}

#[test]
fn catgame_cat_with_its_outline_does_not_sink_into_the_ground_on_landing() {
    // The cat collides by its traced outline (body.shape "auto") and switches its texture
    // from cat_jump.png to cat_sit.png when it lands, which rebuilds the outline. The jumping
    // picture had an empty bottom row (6 px at the cat's size), so the cat landed 6 px lower
    // on the jumping outline and the sitting outline then started 5.5 px inside the ground;
    // Box2D pushes such an overlap out softly, over about 20 frames.
    let (ground, lowest, ys) = catgame_landing("", &[]);
    let peak = ys.iter().map(|r| r.1).fold(f64::MIN, f64::max);
    assert!(peak > ground + 50.0, "the cat did not jump: {ys:?}");
    assert!(
        ground - lowest <= 1.0,
        "the cat sank {:.2} px into the ground on landing (ground {ground}, lowest {lowest})",
        ground - lowest
    );
    let end = ys.iter().find(|r| r.0 == 250).unwrap().1;
    assert!(
        (end - ground).abs() < 0.5,
        "rests at {end}, ground {ground}"
    );
}

#[test]
fn every_catgame_picture_of_the_cat_reaches_the_bottom_edge() {
    // The outline is rebuilt whenever the script changes the cat's texture: pictures whose
    // feet end at different heights make the body jump into (or above) the ground.
    let base: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/catgame");
    for name in [
        "cat_sit.png",
        "cat_jump.png",
        "cat_run1.png",
        "cat_run2.png",
        "cat_run3.png",
        "cat_run4.png",
    ] {
        let data = std::fs::read(base.join("pictures").join(name)).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(data));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba, "{name}");
        let (w, h) = (info.width as usize, info.height as usize);
        let bottom = &buf[(h - 1) * w * 4..h * w * 4];
        assert!(
            bottom.chunks(4).any(|p| p[3] > 0),
            "{name}: the bottom row is empty"
        );
    }
}

#[test]
fn a_cat_with_the_old_jump_picture_is_pushed_out_of_the_ground_at_once() {
    // The same landing with a jumping picture whose bottom row is empty: the outline swap at
    // the landing starts the sitting outline about 5.5 px inside the ground. Box2D alone
    // resolves such an overlap softly, over about 20 frames (the cat dipped 4–7 px); the
    // engine pushes a body whose shapes were rebuilt out at once (`docs/m15.1.md` §15, 101a).
    let jump = shifted_up(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/catgame/pictures/cat_jump.png"),
        )
        .unwrap(),
    );
    let (ground, lowest, ys) = catgame_landing("", &[("pictures/cat_jump.png", jump)]);
    let peak = ys.iter().map(|r| r.1).fold(f64::MIN, f64::max);
    assert!(peak > ground + 50.0, "the cat did not jump: {ys:?}");
    // The cat lands on the jumping outline, which ends one picture row (about 6 px) above
    // its box, so for that one tick it is lower while the jumping picture's feet stand on
    // the ground. Then the sitting outline replaces it and must be out of the ground in the
    // very next tick (before: about 20 ticks, up to 5.5 px inside).
    let low: Vec<&(u32, f64)> = ys.iter().filter(|r| r.1 < ground - 1.0).collect();
    assert!(
        low.len() <= 1,
        "{} ticks more than 1 px below the ground (lowest {:.2} px): {low:?}",
        low.len(),
        ground - lowest
    );
    let end = ys.iter().find(|r| r.0 == 250).unwrap().1;
    assert!(
        (end - ground).abs() < 0.5,
        "rests at {end}, ground {ground}"
    );
}

/// The RGBA picture moved up by one row (its bottom row becomes empty).
fn shifted_up(data: &[u8]) -> Vec<u8> {
    let decoder = png::Decoder::new(std::io::Cursor::new(data));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let row = info.width as usize * 4;
    let mut moved = buf[row..info.buffer_size()].to_vec();
    moved.resize(info.buffer_size(), 0);
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, info.width, info.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&moved).unwrap();
    }
    out
}
