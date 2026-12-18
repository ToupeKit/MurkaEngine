//! M16 part 3 (`docs/m16.md` §3): object names in the letters of any script, and hints for
//! look-alike letters at compile and run time.

use murka_core::vfs::MemoryVfs;
use murka_core::{Game, GameConfig, GameError};
use murka_lang::BufferSink;

const DT: f64 = 1.0 / 60.0;

const MANIFEST: &str = "mproj 1\nname = \"T\"\npackage = \"com.example.t\"\nmainScene = \"Main\"\n\
    scenes = {Main: {file: res(\"main.mscn\"), script: res(\"main.murka\")}}\n";

const EMPTY_SCENE: &str = "mscn 1\n\nnode Main: Node\nend\n";

struct Run {
    game: Game,
    out: BufferSink,
}

fn open_with(main: &str, scene: &str) -> Result<Run, GameError> {
    let vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", scene)
        .unwrap()
        .with_file("main.murka", main)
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

fn run_with(main: &str, scene: &str) -> Run {
    match open_with(main, scene) {
        Ok(r) => r,
        Err(e) => panic!("the game did not start: {}", e.render()),
    }
}

fn run(main: &str) -> Run {
    run_with(main, EMPTY_SCENE)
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

/// The first error of a game (compile or run time), rendered.
fn rendered(main: &str) -> String {
    let mut r = match open_with(main, EMPTY_SCENE) {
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

#[test]
fn a_cyrillic_object_name_is_a_known_bare_name() {
    // The user's example (docs/m16.md §3.1).
    let mut r = run("create.Square(\"Кот\", 0, 0, 100, 100)\nКот.x = 100\nprint(Кот.x)\n");
    assert_eq!(r.frames(1), "100.0\n");
}

#[test]
fn every_kind_of_name_may_use_cyrillic_and_ukrainian_letters() {
    let mut r = run("\
global рахунок = 0
var швидкість = 3
func крок(ґ)
    return ґ * швидкість
end
class Їжак
    var єнот = 2
    func ready()
        рахунок += єнот
        print(f\"{name} {рахунок}\")
    end
    func стрибок(і)
        x += і
    end
end
create.class.Їжак(\"Їжачок\", 0, 0)
Їжачок.стрибок(крок(5))
print(Їжачок.x)
");
    assert_eq!(r.frames(1), "Їжачок 2\n15.0\n");
}

#[test]
fn scene_objects_with_cyrillic_names_are_bare_names() {
    let scene = "mscn 1\n\nnode Main: Node\n    node \"Кот\": GameObject\n        x = 5.0\n    end\n    node Пёс: GameObject\n        x = 7.0\n    end\nend\n";
    let mut r = run_with("print(Кот.x + Пёс.x)\n", scene);
    assert_eq!(r.frames(1), "12.0\n");
}

#[test]
fn a_look_alike_object_name_gets_a_specific_error_at_compile_time() {
    // `Kот` with a Latin K for the object `Кот`.
    let text = rendered("create.Square(\"Кот\", 0, 0, 10, 10)\nKот.x = 5\n");
    assert!(
        text.contains("undefined name 'Kот': it looks like 'Кот', but the letter 'K' is Latin"),
        "{text}"
    );
}

#[test]
fn a_look_alike_member_of_an_object_gets_a_note() {
    // `Кот.х` with a Cyrillic х.
    let text = rendered("create.Square(\"Кот\", 0, 0, 10, 10)\nКот.\u{0445} = 5\n");
    assert!(
        text.contains("note: 'х' and 'x' look the same, but the letter 'х' in 'х' is Cyrillic"),
        "{text}"
    );
}

#[test]
fn a_missing_object_with_a_look_alike_name_gets_a_note_at_run_time() {
    let text = rendered("create.Square(\"Кот\", 0, 0, 10, 10)\ndestroy.object(\"Kот\")\n");
    assert!(
        text.contains("there is no object named 'Kот' in this scene"),
        "{text}"
    );
    assert!(
        text.contains("note: 'Kот' and 'Кот' look the same, but the letter 'K' in 'Kот' is Latin"),
        "{text}"
    );
}
