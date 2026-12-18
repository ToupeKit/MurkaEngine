//! M16 part 5 in the language (`docs/m16.md` §5.3–§5.5): `every N unit do ... end` parsed
//! into an `Every` node, `every` and the unit words staying names elsewhere, and what
//! `murka script` (no timer hook) says.

use murka_lang::ast::dump;
use murka_lang::{BufferSink, SourceId, Vm, VmConfig, parse};

fn tree(text: &str) -> String {
    match parse(SourceId(0), text) {
        Ok(m) => dump(&m),
        Err(d) => panic!("unexpected errors for {text:?}: {d:?}"),
    }
}

fn errors(text: &str) -> Vec<String> {
    match parse(SourceId(0), text) {
        Ok(m) => panic!("expected errors for {text:?}, got {}", dump(&m)),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

/// Output, or the whole rendered error, of running `src` with `murka script`.
fn script(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => format!("OK {}", out.contents()),
        Err(e) => format!("ERR {}", e.render(vm.sources())),
    }
}

#[test]
fn every_blocks_and_their_units() {
    assert_eq!(
        tree("every 1 s do\n    timer += 1\nend\n"),
        "every 1 s\n  (+= timer 1)\n"
    );
    assert_eq!(tree("every 30 ms do f() end"), "every 30 ms\n  (call f)\n");
    assert_eq!(tree("every 5 m do f() end"), "every 5 m\n  (call f)\n");
    assert_eq!(tree("every 1 h do f() end"), "every 1 h\n  (call f)\n");
    // No unit: seconds.
    assert_eq!(tree("every 2 do f() end"), "every 2 s\n  (call f)\n");
    // Any expression; the unit is the word after it.
    assert_eq!(
        tree("every delay * 2 m do f() end"),
        "every (* delay 2) m\n  (call f)\n"
    );
    assert_eq!(tree("every m m do f() end"), "every m m\n  (call f)\n");
    assert_eq!(tree("every s do f() end"), "every s s\n  (call f)\n");
    assert_eq!(
        tree("every (a + b) ms do f() end"),
        "every (+ a b) ms\n  (call f)\n"
    );
    // break and continue are statements of the block.
    assert_eq!(
        tree("every 1 s do\n    if x then break end\n    continue\nend\n"),
        "every 1 s\n  if x\n    (break)\n  (continue)\n"
    );
}

#[test]
fn every_in_a_class_body() {
    let t =
        tree("class Enemy\n    var hp = 3\n    every 500 ms do\n        hp -= 1\n    end\nend\n");
    assert!(t.contains("every 500 ms\n"), "{t}");
    assert!(t.contains("(-= hp 1)"), "{t}");
}

#[test]
fn every_stays_a_name_without_do() {
    // The example game: `var every = 1.2` and `wait(every)`.
    assert_eq!(
        script("var every = 1.2\nprint(every)\nprint(every * 2)\n"),
        "OK 1.2\n2.4\n"
    );
    assert_eq!(
        script("func every(n)\n    print(\"every\", n)\nend\nevery(3)\nevery 4\n"),
        "OK every 3\nevery 4\n"
    );
    // The unit words are ordinary names.
    assert_eq!(
        script("var ms = 1\nvar s = 2\nvar m = 3\nvar h = 4\nprint(ms + s + m + h)\n"),
        "OK 10\n"
    );
    // A `do` inside brackets does not make an every block.
    assert_eq!(
        script("func every(f) f() end\nevery(func() for i in range(1) do print(i) end end)\n"),
        "OK 0\n"
    );
}

#[test]
fn parse_errors_of_every() {
    let e = errors("every 1 s\n    print(1)\nend\n");
    assert_eq!(e[0], "every needs a time and do: every 1 s do ... end");
    let e = errors("every do print(1) end\n");
    assert_eq!(e, vec!["every needs a time and do: every 1 s do ... end"]);
    let e = errors("every 2 sec do print(1) end\n");
    assert_eq!(
        e,
        vec!["unknown time unit 'sec': use ms, s, m or h (no unit means seconds)"]
    );
    let e = errors("every 2 s print(1) do end\n");
    assert_eq!(e, vec!["every needs a time and do: every 1 s do ... end"]);
    // A forgotten `end`.
    let e = errors("every 1 s do\n    print(1)\n");
    assert!(e[0].contains("every"), "{e:?}");
    // `1s`: one bad number with the hint.
    match parse(SourceId(0), "every 1s do print(1) end\n") {
        Ok(_) => panic!("expected an error"),
        Err(d) => {
            assert_eq!(d[0].message, "invalid number literal");
            assert!(
                d[0].hints
                    .iter()
                    .any(|h| h == "note: write a space between the number and the unit: 1 s"),
                "{:?}",
                d[0].hints
            );
        }
    }
    // A word that is not a unit glued to a number keeps the plain error.
    match parse(SourceId(0), "x = 12abc\n") {
        Ok(_) => panic!("expected an error"),
        Err(d) => assert!(d[0].hints.is_empty(), "{:?}", d[0].hints),
    }
}

#[test]
fn compile_errors_of_every() {
    let r = script("every 1 s do\n    return\nend\n");
    assert!(
        r.contains("error: return cannot be used inside every: write break to stop the timer, or continue to skip to its next run"),
        "{r}"
    );
    let r = script("every 0 ms do print(1) end\n");
    assert!(
        r.contains("the time of every must be more than 0, found 0"),
        "{r}"
    );
    let r = script("every -1 do print(1) end\n");
    assert!(
        r.contains("the time of every must be more than 0, found -1"),
        "{r}"
    );
    let r = script("func update(dt)\n    every 1 s do end\nend\n");
    assert!(
        r.contains("every cannot be used in update(dt): it would start a new timer every frame; put it at the top level of the file or in ready()"),
        "{r}"
    );
    for (src, callback) in [
        (
            "func physicsUpdate(dt)\n    every 1 s do end\nend\n",
            "physicsUpdate(dt)",
        ),
        ("func draw()\n    every 1 s do end\nend\n", "draw()"),
        (
            "func input(event)\n    every 1 s do end\nend\n",
            "input(event)",
        ),
    ] {
        let r = script(src);
        assert!(
            r.contains(&format!("every cannot be used in {callback}")),
            "{r}"
        );
    }
    let place =
        "every can be written only at the top level of a file, in a class body or in ready()";
    for src in [
        "func spawn()\n    every 1 s do end\nend\n",
        "while true do\n    every 1 s do end\nend\n",
        "var f = func()\n    every 1 s do end\nend\n",
        "func outer()\n    func ready()\n        every 1 s do end\n    end\nend\n",
        "every 1 s do\n    every 1 s do end\nend\n",
        "class P\n    func jump()\n        every 1 s do end\n    end\nend\n",
    ] {
        let r = script(src);
        assert!(r.contains(place), "{src}\n{r}");
        assert!(r.contains("usage: every time unit do ... end"), "{r}");
    }
    // break and continue outside a loop elsewhere keep their messages.
    let r = script("break\n");
    assert!(!r.contains("every"), "{r}");
}

#[test]
fn murka_script_has_no_timers() {
    let r = script("print(\"before\")\nevery 1 s do\n    print(\"tick\")\nend\n");
    assert!(
        r.contains("runtime error: every cannot run here: timers need the game engine (run the game with murka run)"),
        "{r}"
    );
    // The time is checked first.
    let r = script("var t = \"soon\"\nevery t do end\n");
    assert!(
        r.contains("every needs a number for its time, got string"),
        "{r}"
    );
    let r = script("var t = 0.0\nevery t do end\n");
    assert!(
        r.contains("every needs a time greater than 0, got 0.0"),
        "{r}"
    );
    let r = script("var t = 1 / 0.0\nevery t ms do end\n");
    assert!(r.contains("every needs a finite time"), "{r}");
    // The hidden native is not a name scripts can reach or that errors suggest.
    let r = script("print(evry)\n");
    assert!(!r.contains("<every>"), "{r}");
}
