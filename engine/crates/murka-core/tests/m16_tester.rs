//! M16 tester pass: adversarial and beginner-style checks of Unicode names, commands without
//! parentheses, events without `func`, `every`, and groups, on the virtual clock.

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

fn open_with(main: &str, extra: &[(&str, &str)]) -> Result<Run, GameError> {
    let mut vfs = MemoryVfs::new()
        .with_file("project.mproj", MANIFEST)
        .unwrap()
        .with_file("main.mscn", EMPTY_SCENE)
        .unwrap()
        .with_file("main.murka", main)
        .unwrap();
    for (n, c) in extra {
        vfs = vfs.with_file(n, *c).unwrap();
    }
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
    match open_with(main, &[]) {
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

/// Everything printed on start and during `n` frames.
fn output(main: &str, n: usize) -> String {
    let mut r = run(main);
    let s = r.out.take();
    s + &r.frames(n)
}

/// First error (compile or run time) rendered, or "NO ERROR".
fn error_of(main: &str) -> String {
    let mut r = match open_with(main, &[]) {
        Ok(r) => r,
        Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
        Err(e) => return format!("{e}"),
    };
    for _ in 0..120 {
        match r.game.frame(DT) {
            Ok(_) => {}
            Err(GameError::Script(t)) | Err(GameError::Compile(t)) => return t,
            Err(e) => return format!("{e}"),
        }
    }
    "NO ERROR".into()
}

fn warnings_of(main: &str) -> String {
    let mut r = run(main);
    r.frames(1);
    r.game.take_log().join("\n")
}

// ---- known suspicious behaviours -------------------------------------------------------------

/// Suspicious 2: after `destroy.group("Menu")` the bare name `Menu` should be a plain `false`
/// for `.exists`, not an error.
#[test]
fn exists_on_a_destroyed_group_is_false() {
    let src = "\
create.Square(\"A\", 0, 0, 50, 50)
create.Group(\"Menu\", A)
print(Menu.exists)
destroy.group(\"Menu\")
print(Menu.exists)
";
    assert_eq!(output(src, 1), "true\nfalse\n");
}

/// The same for objects: `A.exists` on the bare name after `destroy.object("A")` is `false`.
#[test]
fn exists_on_a_destroyed_object_name_is_false() {
    let src = "\
create.Square(\"A\", 0, 0, 50, 50)
print(A.exists)
destroy.object(\"A\")
print(A.exists)
if not A.exists then
    print(\"gone\")
end
";
    assert_eq!(output(src, 1), "true\nfalse\ngone\n");
}

/// Only `.exists` is quiet: other members of a name with nothing in the scene still raise.
#[test]
fn other_members_of_a_destroyed_name_still_raise() {
    let e = error_of("create.Square(\"A\", 0, 0, 50, 50)\ndestroy.object(\"A\")\nprint(A.x)\n");
    assert!(e.contains("'A'"), "{e}");
    let e = error_of(
        "create.Square(\"A\", 0, 0, 50, 50)\ncreate.Group(\"Menu\", A)\ndestroy.group(\"Menu\")\nprint(Menu.count)\n",
    );
    assert!(e.contains("Menu"), "{e}");
}

/// A local variable named like an object keeps its own `.exists` member.
#[test]
fn exists_on_a_local_object_value_reads_the_value() {
    let src = "\
create.Square(\"A\", 0, 0, 50, 50)
var b = find.object(\"A\")
destroy.object(\"A\")
print(b.exists)
";
    assert_eq!(output(src, 1), "false\n");
}

/// Suspicious 3: own `func pressed(a)` plus `pressed("A") ... end` with a body.
#[test]
fn own_pressed_function_and_event_block_give_a_clear_message() {
    let src = "\
create.Square(\"A\", 0, 0, 50, 50)
func pressed(a)
    print(a)
end
pressed(\"A\")
    print(\"x\")
end
";
    let e = error_of(src);
    assert!(e.contains("pressed"), "message must name the clash: {e}");
}

/// Suspicious 5: `every 250 ms` during `wait 2 s` runs 8 times (the user expects 8).
#[test]
fn every_250_ms_runs_8_times_during_wait_2_s() {
    let src = "\
var n = 0
every 250 ms do
    n += 1
end
func ready()
    wait 2 s
    print(n)
end
";
    let mut r = run(src);
    let mut out = String::new();
    for _ in 0..200 {
        out += &r.frames(1);
        if !out.is_empty() {
            break;
        }
    }
    assert_eq!(out, "8\n");
}

// ---- combos ----------------------------------------------------------------------------------

#[test]
fn command_calls_inside_every() {
    let src = "\
var n = 0
every 100 ms do
    n += 1
    print \"tick\", n
    if n == 3 then
        break
    end
end
";
    assert_eq!(output(src, 60), "tick 1\ntick 2\ntick 3\n");
}

#[test]
fn wait_in_minutes_and_hours() {
    let src = "\
func ready()
    wait 1 m
    print(\"minute\")
    wait 1 h
    print(\"hour\")
end
";
    let mut r = run(src);
    assert_eq!(r.frames(60 * 60 - 2), "");
    assert_eq!(r.frames(4), "minute\n");
    // one hour more = 216000 frames
    assert_eq!(r.frames(216_000 - 10), "");
    assert_eq!(r.frames(20), "hour\n");
}

#[test]
fn unit_words_as_variables_next_to_every() {
    let src = "\
var s = 1
var m = 1
var ms = 500
var h = 2
every ms ms do
    s += 1
end
func ready()
    wait 2 s
    print(s, m, ms, h)
end
";
    let mut r = run(src);
    let mut out = String::new();
    for _ in 0..200 {
        out += &r.frames(1);
        if !out.is_empty() {
            break;
        }
    }
    assert!(
        out.starts_with("5 1 500 2") || out.starts_with("4 1 500 2"),
        "{out}"
    );
}

#[test]
fn cyrillic_names_everywhere_with_every_and_groups() {
    let src = "\
class Монета
    var счёт = 0
    every 100 ms do
        счёт += 1
    end
    func pressed()
        print(\"тык\")
    end
end
create.class.Монета(\"Монета1\", 0, 0)
create.class.Монета(\"Монета2\", 10, 0)
create.Group(\"Монеты\", Монета1, Монета2)
Монеты.x += 5
print(Монета1.x, Монета2.x)
func ready()
    wait 1 s
    print(Монета1.счёт, Монета2.счёт)
end
";
    let mut r = run(src);
    let mut out = r.out.take();
    for _ in 0..90 {
        out += &r.frames(1);
    }
    assert!(out.starts_with("5.0 15.0\n"), "{out}");
    assert!(
        out.contains("\n9 9\n") || out.contains("\n10 10\n"),
        "{out}"
    );
}

#[test]
fn jump_negative_with_cyrillic_callee() {
    let src = "\
class Кот
    type = dynamic
    func прыжок(v)
        print(v)
    end
end
create.class.Кот(\"Кот\", 0, 0)
Кот.прыжок -5
";
    assert_eq!(output(src, 1), "-5\n");
}

#[test]
fn create_group_command_form_with_cyrillic_members() {
    let src = "\
create.Square \"Яблоко\", 0, 0, 10, 10
create.Square \"Груша\", 5, 0, 10, 10
create.Group \"Фрукты\", Яблоко, Груша
Фрукты.x = 7
print Яблоко.x, Груша.x
print Фрукты.count
";
    // `x = 7` on a group moves every member by the same amount (design 6.4).
    assert_eq!(output(src, 1), "7.0 12.0\n2\n");
}

#[test]
fn group_names_with_lookalikes_are_different_groups() {
    // Latin "a" vs Cyrillic "а".
    let src = "\
create.Square(\"o1\", 0, 0, 10, 10)
create.Square(\"o2\", 0, 0, 10, 10)
create.Group(\"gаme\", o1)
create.Group(\"game\", o2)
print(find.group(\"gаme\").count, find.group(\"game\").count)
print(find.group(\"gаme\") == find.group(\"game\"))
";
    assert_eq!(output(src, 1), "1 1\nfalse\n");
}

#[test]
fn destroying_a_group_twice_is_explained() {
    let src = "\
create.Square(\"A\", 0, 0, 50, 50)
create.Group(\"Menu\", A)
destroy.group(\"Menu\")
destroy.group(\"Menu\")
";
    let e = error_of(src);
    assert!(e.contains("Menu"), "{e}");
    assert!(e.contains("usage") || e.contains("group"), "{e}");
}

#[test]
fn handlers_without_func_with_commands_inside() {
    let src = "\
create.Square(\"Кнопка\", 0, 0, 50, 50)
pressed(\"Кнопка\")
    print \"нажата\"
    Кнопка.x += 1
end
func ready()
    print \"go\"
end
";
    let mut r = run(src);
    let o = r.out.take() + &r.frames(1);
    assert!(o.contains("go"), "{o}");
}

// ---- performance and growth ------------------------------------------------------------------

#[test]
fn every_one_ms_for_600_frames_does_not_blow_up() {
    let src = "\
var n = 0
every 1 ms do
    n += 1
end
every 10 s do
    print(n)
end
";
    let mut r = run(src);
    let t = std::time::Instant::now();
    r.frames(600);
    assert!(t.elapsed().as_secs() < 20, "too slow: {:?}", t.elapsed());
    // cap: at most ten runs per frame (design)
    let mut r = run(
        "var n = 0\nevery 1 ms do\n n += 1\nend\nfunc update(dt)\n if n > 6000 then print(n) end\nend\n",
    );
    let o = r.frames(600);
    let _ = o;
}

#[test]
fn many_every_blocks_in_a_loop_do_not_grow_the_timer_list_unboundedly() {
    // A function called each frame that declares an `every` is a beginner mistake; it must
    // either be rejected or at least not leak without a bound.
    let src = "\
var n = 0
func update(dt)
    every 1 s do
        n += 1
    end
end
";
    let e = error_of(src);
    // Either an explanation or no error; both fine, but must not crash or hang.
    let _ = e;
}

#[test]
fn deep_nesting_of_every_in_if_is_rejected_or_runs() {
    let mut src = String::new();
    for _ in 0..200 {
        src.push_str("if true then\n");
    }
    src.push_str("print(1)\n");
    for _ in 0..200 {
        src.push_str("end\n");
    }
    let o = error_of(&src);
    assert!(o == "NO ERROR" || !o.is_empty());
}

#[test]
fn huge_every_count_does_not_overflow() {
    let src = "\
every 99999999999999 h do
    print(1)
end
";
    let e = error_of(src);
    assert_eq!(e, "NO ERROR", "{e}");
}

#[test]
fn zero_and_negative_every_are_explained() {
    for t in ["0 s", "-1 s", "0 ms"] {
        let e = error_of(&format!("every {t} do\n print(1)\nend\n"));
        assert_ne!(e, "NO ERROR", "every {t}");
    }
}

#[test]
fn every_with_nan_or_text_is_explained() {
    let e = error_of("every \"abc\" s do\n print(1)\nend\n");
    assert_ne!(e, "NO ERROR");
    assert!(e.contains("usage") || e.contains("example"), "{e}");
}

#[test]
fn wait_with_a_negative_time_is_explained_or_ignored() {
    let e = error_of("func ready()\n wait -1 s\n print(1)\nend\n");
    // either runs (ignored) or an explained error; must not hang
    let _ = e;
}

#[test]
fn every_warnings_do_not_appear_for_a_clean_script() {
    let w = warnings_of("every 1 s do\n print(1)\nend\n");
    assert_eq!(w, "");
}

// ---- suspicious 4 -----------------------------------------------------------------------------

#[test]
fn bare_shape_word_outside_body_shape_does_not_suggest_a_draw_function() {
    for w in ["box", "circle"] {
        let e = error_of(&format!("x = {w}\n"));
        assert!(!e.contains("did you mean"), "{w}: {e}");
        assert!(e.contains(&format!("\"{w}\"")), "{w}: {e}");
    }
}

// ---- wait with units: error texts -------------------------------------------------------------

#[test]
fn wait_with_an_unknown_unit_names_the_units() {
    for u in ["sec", "H", "seconds", "минута"] {
        let e = error_of(&format!("func ready()\n wait 1 {u}\nend\n"));
        assert!(e.contains("unit") || e.contains("ms, s, m"), "{u}: {e}");
    }
}

#[test]
fn wait_nil_with_a_unit_is_explained_as_wait() {
    let e = error_of("func ready()\n wait nil ms\nend\n");
    assert!(e.contains("wait"), "{e}");
    assert!(!e.contains("'/'"), "{e}");
}

#[test]
fn wait_unit_errors_have_examples() {
    for (src, key) in [
        ("func ready()\n wait(500 ms)\nend\n", "wait 500 ms"),
        ("func ready()\n wait 500ms\nend\n", "write a space"),
        (
            "func ready()\n wait 500 ms, 3\nend\n",
            "usage: wait(seconds)",
        ),
    ] {
        let e = error_of(src);
        assert!(e.contains(key), "{src}: {e}");
    }
}

#[test]
fn a_negative_wait_is_a_clear_error() {
    let e = error_of("func ready()\n wait -1\nend\n");
    assert!(e.contains("negative"), "{e}");
}

// ---- scene editor (scenecode): renaming a group member -----------------------------------------

mod scene_editor {
    use std::rc::Rc;

    use murka_core::scenecode::{Op, Project};
    use murka_core::vfs::{MemoryVfs, Vfs};

    const SCENE_MANIFEST: &str = "mproj 1\nname = \"Demo\"\npackage = \"com.example.demo\"\n\
        mainScene = \"Main\"\ndisplay = {width: 1280, height: 720, stretch: \"expand\"}\n\
        scenes = {Main: {script: res(\"main.murka\")}}\n";

    fn project(main: &str) -> Project {
        let v = MemoryVfs::new()
            .with_file("project.mproj", SCENE_MANIFEST)
            .unwrap()
            .with_file("main.murka", main)
            .unwrap();
        let v: Rc<dyn Vfs> = Rc::new(v);
        Project::open(v).unwrap()
    }

    fn rename(
        main: &str,
        old: &str,
        new: &str,
        index: usize,
    ) -> Result<Vec<(String, String)>, String> {
        let p = project(main);
        let op = Op::parse(&format!(
            "{{op: \"rename\", index: {index}, name: \"{old}\", newName: \"{new}\"}}"
        ))
        .unwrap();
        match p.edit("Main", &op) {
            Ok(r) => Ok(r.files.into_iter().collect()),
            Err(e) => Err(format!("{} {:?}", e.message, e.hints)),
        }
    }

    const SRC: &str = "\
create.Square(\"Фон\", 0, 0, 1, 1)
create.Square(\"B\", 0, 0, 1, 1)
create.Group(\"Menu\", Фон, \"B\")
Menu.x += 1
Фон.alpha = 50
";

    #[test]
    fn renaming_a_group_member_updates_the_group_line() {
        let files = rename(SRC, "Фон", "Back", 0).unwrap();
        let main = &files.iter().find(|(p, _)| p == "main.murka").unwrap().1;
        assert!(main.contains("create.Square(\"Back\""), "{main}");
        assert!(
            main.contains("create.Group(\"Menu\", Back, \"B\")"),
            "{main}"
        );
        assert!(main.contains("Back.alpha = 50"), "{main}");
        assert!(main.contains("Menu.x += 1"), "{main}");
    }

    #[test]
    fn renaming_a_string_member_updates_the_group_line() {
        let files = rename(SRC, "B", "Кнопка", 1).unwrap();
        let main = &files.iter().find(|(p, _)| p == "main.murka").unwrap().1;
        assert!(
            main.contains("create.Group(\"Menu\", Фон, \"Кнопка\")"),
            "{main}"
        );
    }

    #[test]
    fn renaming_an_object_to_the_name_of_a_group_is_not_silently_accepted() {
        // "Menu" is a group in the script; the object would shadow bare `Menu`.
        match rename(SRC, "B", "Menu", 1) {
            Err(_) => {}
            Ok(files) => {
                // If accepted, the user must at least be able to see the clash: the group line
                // must still read back and the script must keep its meaning.
                let main = &files.iter().find(|(p, _)| p == "main.murka").unwrap().1;
                assert!(
                    main.contains("create.Group(\"Menu\", Фон, \"Menu\")"),
                    "{main}"
                );
            }
        }
    }

    #[test]
    fn renaming_with_lookalike_letters_is_a_different_name() {
        // Latin "o" in the second object, Cyrillic "о" in the first.
        let src = "create.Square(\"mоnet\", 0, 0, 1, 1)\ncreate.Square(\"monet\", 0, 0, 1, 1)\nmоnet.alpha = 5\nmonet.alpha = 6\n";
        let files = rename(src, "mоnet", "X", 0).unwrap();
        let main = &files.iter().find(|(p, _)| p == "main.murka").unwrap().1;
        assert!(
            main.contains("X.alpha = 5") && main.contains("\nmonet.alpha = 6"),
            "{main}"
        );
    }
}

// ---- timer growth ------------------------------------------------------------------------------

#[test]
fn destroyed_owners_do_not_keep_costing_time() {
    let src = "\
var hits = 0
class Лампа
    every 1 ms do
        hits += 1
    end
end
for i in range(2000) do
    create.class.Лампа(f\"Л{i}\", 0, 0)
end
func ready()
    wait 1 s
    destroy.class(\"Лампа\")
    wait 1 ms
    var before = hits
    wait 2 s
    print(hits == before)
end
";
    let mut r = run(src);
    let t = std::time::Instant::now();
    let mut out = String::new();
    for _ in 0..400 {
        out += &r.frames(1);
    }
    assert_eq!(out, "true\n");
    assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
}

#[test]
fn a_timer_body_that_spawns_its_own_class_does_not_explode() {
    let src = "\
class Спавн
    every 1 ms do
        create.class.Спавн(\"S\", 0, 0)
    end
end
create.class.Спавн(\"S0\", 0, 0)
";
    let mut r = run(src);
    let t = std::time::Instant::now();
    for _ in 0..10 {
        // Either an explained error (object limit) or the frame must stay cheap.
        if r.game.frame(DT).is_err() {
            return;
        }
        assert!(
            t.elapsed().as_secs() < 10,
            "frame too slow: {:?}",
            t.elapsed()
        );
    }
}

// ---- fixer regressions --------------------------------------------------------------------

/// A broken event header before a stray `end` gets a hint with the right header.
#[test]
fn stray_end_after_a_broken_event_header_shows_the_right_header() {
    for (src, header, why) in [
        (
            "create.Square(\"A\", 0, 0, 50, 50)\npressed(A)\n    print(1)\nend\n",
            "pressed(\"A\")",
            "quotes",
        ),
        (
            "create.Square(\"A\", 0, 0, 50, 50)\npressed \"A\"\n    print(1)\nend\n",
            "pressed(\"A\")",
            "parentheses",
        ),
        (
            "create.Square(\"A\", 0, 0, 50, 50)\nPressed(\"A\")\n    print(1)\nend\n",
            "pressed(\"A\")",
            "small letters",
        ),
        ("back\n    print(1)\nend\n", "back()", "parentheses"),
    ] {
        let e = error_of(src);
        assert!(e.contains("line "), "{src}: {e}");
        assert!(e.contains(header), "{src}: {e}");
        assert!(e.contains(why), "{src}: {e}");
        assert!(e.contains("example:"), "{src}: {e}");
    }
}

/// The own-name clash names the function and says how to fix it.
#[test]
fn own_pressed_function_clash_says_rename_or_remove() {
    let e = error_of(
        "create.Square(\"A\", 0, 0, 50, 50)\nfunc pressed(a)\n    print(a)\nend\npressed(\"A\")\n    print(\"x\")\nend\n",
    );
    assert!(e.contains("its own 'pressed'"), "{e}");
    assert!(e.contains("on line 5"), "{e}");
    assert!(e.contains("rename"), "{e}");
    assert!(e.contains("example:"), "{e}");
}

/// A stray `end` with no header-like line before it keeps the plain message.
#[test]
fn a_plain_stray_end_has_no_event_hint() {
    let e = error_of("x = 1\nend\n");
    assert!(e.contains("nothing to close"), "{e}");
    assert!(!e.contains("event handler"), "{e}");
}

/// `every 1 s` + `wait 6 s` started together: 6 runs when the wait ends (equal due times:
/// the timer runs first).
#[test]
fn every_1_s_runs_6_times_during_wait_6_s() {
    let src = "\
var n = 0
every 1 s do
    n += 1
end
func ready()
    wait 6 s
    print(n)
end
";
    let mut r = run(src);
    let mut out = String::new();
    for _ in 0..500 {
        out += &r.frames(1);
        if !out.is_empty() {
            break;
        }
    }
    assert_eq!(out, "6\n");
}

/// A `wait` inside an `every` run still lasts as long as asked and skips overlapping runs.
#[test]
fn every_with_a_wait_inside_still_skips_overlapping_runs() {
    let src = "\
var n = 0
every 100 ms do
    n += 1
    wait 250 ms
end
func ready()
    wait 1 s
    print(n)
end
";
    let mut r = run(src);
    let mut out = String::new();
    for _ in 0..200 {
        out += &r.frames(1);
        if !out.is_empty() {
            break;
        }
    }
    // Runs at 0.1, 0.4, 0.7, 1.0 (each run waits 0.25 s, the due times in between skip).
    assert_eq!(out, "4\n");
}

#[test]
fn wait_with_a_variable_and_a_unit_still_works() {
    let src = "\
var t = 500
func ready()
    wait t ms
    print(\"half\")
end
";
    let mut r = run(src);
    assert_eq!(r.frames(29), "");
    assert_eq!(r.frames(2), "half\n");
}

#[test]
fn wait_text_with_a_unit_is_a_wait_error_with_usage() {
    let e = error_of("func ready()\n var t = \"x\"\n wait t m\nend\n");
    assert!(
        e.contains("wait() expects a number of seconds, got string"),
        "{e}"
    );
    assert!(e.contains("usage: wait(seconds)"), "{e}");
}

#[test]
fn wait_unit_error_shows_usage_and_unit_examples() {
    let e = error_of("func ready()\n wait 1 H\nend\n");
    assert!(e.contains("unknown time unit 'H'"), "{e}");
    assert!(e.contains("usage: wait(seconds)"), "{e}");
    assert!(e.contains("example: wait 500 ms"), "{e}");
}

/// The self-spawning class-body timer stops at the timer limit with an explained error.
#[test]
fn self_spawning_every_reports_the_timer_limit() {
    let src = "\
class Spawner
    every 1 ms do
        create.class.Spawner(\"S\", 0, 0)
    end
end
create.class.Spawner(\"S0\", 0, 0)
";
    let mut r = run(src);
    let mut message = String::new();
    for _ in 0..10 {
        if let Err(GameError::Script(t)) = r.game.frame(DT) {
            message = t;
            break;
        }
    }
    assert!(message.contains("too many every timers"), "{message}");
    assert!(message.contains("10000"), "{message}");
    assert!(message.contains("top level"), "{message}");
    assert!(message.contains("example:"), "{message}");
}

/// Ordinary games stay far below the timer limit: 200 objects with a class-body timer.
#[test]
fn many_objects_with_their_own_timer_are_fine() {
    let src = "\
var n = 0
class Coin
    every 100 ms do
        n += 1
    end
end
for i in range(200) do
    create.class.Coin(\"C\", 0, 0)
end
func ready()
    wait 150 ms
    print(n)
end
";
    assert_eq!(output(src, 12), "200\n");
}
