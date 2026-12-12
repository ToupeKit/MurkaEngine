//! M15.1 part F: `display.orientation = "auto"` (docs/m15.1.md §7, answers 89a, 90b).
//! The design size turns with the phone (720×1280 ↔ 1280×720), `screen.width`/`height`/
//! `orientation` follow the surface, nothing else changes by itself.

use murka_core::manifest::{DisplaySettings, Manifest, Orientation, ScriptExtension, Stretch};
use murka_core::{Game, GameConfig, MemoryVfs};
use murka_lang::{BufferSink, SourceId};

const DT: f64 = 1.0 / 60.0;

fn manifest(display: &str) -> String {
    format!(
        "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
         scenes = {{Main: {{script: res(\"main.murka\")}}}}\ndisplay = {display}\n"
    )
}

fn start(display: &str, main: &str) -> (Game, BufferSink) {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", manifest(display))
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    let mut game = Game::open(Box::new(vfs), GameConfig::default()).unwrap();
    let out = BufferSink::new();
    game.set_output(Box::new(out.clone()));
    if let Err(e) = game.start() {
        panic!("{}", e.render());
    }
    (game, out)
}

fn frame(game: &mut Game) {
    if let Err(e) = game.frame(DT) {
        panic!("{}", e.render());
    }
}

const AUTO: &str = "{width: 720, height: 1280, stretch: \"expand\", orientation: \"auto\"}";
const PRINT_SCREEN: &str =
    "func update(dt)\n    print(screen.orientation, screen.width, screen.height)\nend\n";

#[test]
fn manifest_reads_and_writes_auto() {
    let (m, warnings) = Manifest::parse(SourceId(0), &manifest(AUTO)).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(m.display.orientation, Orientation::Auto);
    assert!(
        m.to_text().contains("orientation: \"auto\"}"),
        "{}",
        m.to_text()
    );
    // Without a size, an auto project gets portrait numbers.
    let (m, _) = Manifest::parse(SourceId(0), &manifest("{orientation: \"auto\"}")).unwrap();
    assert_eq!((m.display.width, m.display.height), (720, 1280));
    let new = Manifest::new_project("G", "a.b", ScriptExtension::Murka, Orientation::Auto);
    assert_eq!(
        new.display,
        DisplaySettings {
            width: 720,
            height: 1280,
            stretch: Stretch::Expand,
            orientation: Orientation::Auto,
        }
    );
    let (back, _) = Manifest::parse(SourceId(0), &new.to_text()).unwrap();
    assert_eq!(back, new);
    // A wrong value lists the three choices.
    let errors =
        Manifest::parse(SourceId(0), &manifest("{orientation: \"sideways\"}")).unwrap_err();
    assert!(
        errors[0]
            .message
            .contains("\"portrait\", \"landscape\", \"auto\""),
        "{}",
        errors[0].message
    );
}

#[test]
fn design_size_turns_only_for_auto() {
    let auto = DisplaySettings::for_orientation(Orientation::Auto);
    assert_eq!(auto.design_size([1080, 1920]), [720, 1280]);
    assert_eq!(
        auto.current_orientation([1080, 1920]),
        Orientation::Portrait
    );
    assert_eq!(auto.design_size([1920, 1080]), [1280, 720]);
    assert_eq!(
        auto.current_orientation([1920, 1080]),
        Orientation::Landscape
    );
    // A square surface (and no surface at all) counts as portrait.
    assert_eq!(
        auto.current_orientation([1000, 1000]),
        Orientation::Portrait
    );
    assert_eq!(auto.design_size([0, 0]), [720, 1280]);
    // Landscape numbers in an auto manifest turn the same way.
    let wide = DisplaySettings {
        width: 1280,
        height: 720,
        ..auto.clone()
    };
    assert_eq!(wide.design_size([1080, 1920]), [720, 1280]);
    assert_eq!(wide.design_size([1920, 1080]), [1280, 720]);
    // Fixed orientations never turn (a resized desktop window keeps them).
    for o in [Orientation::Portrait, Orientation::Landscape] {
        let d = DisplaySettings::for_orientation(o);
        let size = [d.width, d.height];
        assert_eq!(d.design_size([1920, 1080]), size);
        assert_eq!(d.design_size([1080, 1920]), size);
        assert_eq!(d.current_orientation([1920, 1080]), o);
        assert_eq!(d.current_orientation([1080, 1920]), o);
    }
}

#[test]
fn screen_values_follow_the_rotation() {
    let (mut game, out) = start(AUTO, PRINT_SCREEN);
    // Before the host reports a surface: the stored (portrait) design.
    frame(&mut game);
    game.engine.set_surface_size(1080, 1920);
    frame(&mut game);
    game.engine.set_surface_size(1920, 1080);
    frame(&mut game);
    // A long phone in landscape: `expand` shows more on the longer axis.
    game.engine.set_surface_size(2400, 1080);
    frame(&mut game);
    game.engine.set_surface_size(1080, 2400);
    frame(&mut game);
    assert_eq!(
        out.contents(),
        "portrait 720.0 1280.0\nportrait 720.0 1280.0\nlandscape 1280.0 720.0\n\
         landscape 1600.0 720.0\nportrait 720.0 1600.0\n"
    );
}

#[test]
fn keep_and_stretch_turn_the_design_too() {
    for (stretch, landscape) in [
        ("keep", "landscape 1280.0 720.0"),
        ("stretch", "landscape 1280.0 720.0"),
    ] {
        let display =
            format!("{{width: 720, height: 1280, stretch: \"{stretch}\", orientation: \"auto\"}}");
        let (mut game, out) = start(&display, PRINT_SCREEN);
        game.engine.set_surface_size(2400, 1080);
        frame(&mut game);
        assert_eq!(out.contents(), format!("{landscape}\n"), "{stretch}");
        // `keep`: the turned design fills the height, bars only left and right.
        if stretch == "keep" {
            let ppu = game.engine.world.pixels_per_unit();
            assert!((ppu - 1.5).abs() < 1e-9, "{ppu}");
        }
    }
}

#[test]
fn fixed_orientation_stays_on_a_turned_surface() {
    let display = "{width: 720, height: 1280, stretch: \"expand\", orientation: \"portrait\"}";
    let (mut game, out) = start(display, PRINT_SCREEN);
    // A desktop window made wider than tall: still a portrait game, more world shown.
    game.engine.set_surface_size(1920, 1080);
    frame(&mut game);
    assert_eq!(out.contents(), "portrait 2275.5555555555557 1280.0\n");
    assert_eq!(game.engine.draw_list().design_size, [720, 1280]);
}

#[test]
fn draw_list_and_touches_use_the_turned_design() {
    let (mut game, _) = start(AUTO, "");
    game.engine.set_surface_size(1080, 1920);
    frame(&mut game);
    assert_eq!(game.engine.draw_list().design_size, [720, 1280]);
    assert!(game.snapshot().starts_with("clear"), "{}", game.snapshot());
    assert!(
        game.snapshot().contains(" design 720x1280 "),
        "{}",
        game.snapshot()
    );
    // The surface turns: the last list fits the new surface at once (a stopped game is
    // drawn again without an update), and the next frame keeps it.
    game.engine.set_surface_size(1920, 1080);
    assert_eq!(game.engine.draw_list().design_size, [1280, 720]);
    frame(&mut game);
    assert_eq!(game.engine.draw_list().design_size, [1280, 720]);
    // Objects keep their pixel size: 1.5 real pixels per game pixel either way.
    let ppu = game.engine.world.pixels_per_unit();
    assert!((ppu - 1.5).abs() < 1e-9, "{ppu}");
    // The right edge of the turned screen is x = 640, the top edge y = 360.
    let m = game.engine.world.view_mapping();
    assert_eq!(m.surface_to_screen([1920.0, 540.0]), [640.0, 0.0]);
    assert_eq!(m.surface_to_screen([960.0, 0.0]), [0.0, 360.0]);
    // Back to portrait.
    game.engine.set_surface_size(1080, 1920);
    let ppu = game.engine.world.pixels_per_unit();
    assert!((ppu - 1.5).abs() < 1e-9, "{ppu}");
    let m = game.engine.world.view_mapping();
    assert_eq!(m.surface_to_screen([1080.0, 960.0]), [360.0, 0.0]);
}

#[test]
fn objects_do_not_move_by_themselves() {
    // Nothing is re-placed on a rotation: the origin stays at the center, positions keep
    // their values; a game re-places what it wants from `screen.width` (answer 90b).
    let (mut game, out) = start(
        AUTO,
        "var b = create.Square(\"Button\", 0, 0, 10, 10)\n\
         func update(dt)\n    print(find.object(\"Button\").x)\n    \
         find.object(\"Button\").x = screen.width / 2 - 50\nend\n",
    );
    game.engine.set_surface_size(1080, 1920);
    frame(&mut game);
    frame(&mut game);
    game.engine.set_surface_size(1920, 1080);
    frame(&mut game);
    frame(&mut game);
    assert_eq!(out.contents(), "0.0\n310.0\n310.0\n590.0\n");
}

#[test]
fn screen_orientation_is_never_auto() {
    let (mut game, out) = start(AUTO, "print(screen.orientation)\n");
    frame(&mut game);
    assert_eq!(out.contents(), "portrait\n");
}
