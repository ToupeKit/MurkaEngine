//! M16 parts 4 and 1 in the parser (`docs/m16.md` §4, §1): event headers without `func`
//! and calls without parentheses, checked on the syntax tree, plus the language-only cases
//! of `murka script` (no host events).

use murka_lang::ast::dump;
use murka_lang::{
    BufferSink, HandlerEvent, ParseOptions, SourceId, Vm, VmConfig, parse, parse_with_options,
};

fn events() -> ParseOptions {
    let event = |name: &str, min, max, by_class| HandlerEvent {
        name: name.to_owned(),
        min_filters: min,
        max_filters: max,
        by_class,
    };
    ParseOptions {
        events: vec![
            event("pressed", 1, 1, false),
            event("hold", 1, 1, false),
            event("released", 1, 1, false),
            event("collision", 1, 2, true),
            event("back", 0, 0, false),
        ],
        ..ParseOptions::default()
    }
}

fn tree(text: &str) -> String {
    match parse_with_options(SourceId(0), text, &events()) {
        Ok(m) => dump(&m),
        Err(d) => panic!("unexpected errors for {text:?}: {d:?}"),
    }
}

fn errors(text: &str) -> Vec<(u32, String)> {
    match parse_with_options(SourceId(0), text, &events()) {
        Ok(m) => panic!("expected errors for {text:?}, got {}", dump(&m)),
        Err(d) => d.into_iter().map(|d| (d.loc.line, d.message)).collect(),
    }
}

/// Output and the first error of running `src` with `murka script` (no events).
fn script(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => format!("OK {}", out.contents()),
        Err(e) => format!(
            "ERR {}",
            e.render(vm.sources()).lines().next().unwrap_or("")
        ),
    }
}

// ---- part 1: the table of docs/m16.md §1.2 --------------------------------------------

#[test]
fn every_row_of_the_argument_table() {
    for (text, expected) in [
        // A number, a text, an f-string, a name, true/false/nil, self, super, global, not,
        // a function literal and a map start the first argument.
        ("jump 500", "(cmd jump 500)\n"),
        ("jump 2.5", "(cmd jump 2.5)\n"),
        ("print \"hello\"", "(cmd print \"hello\")\n"),
        ("print f\"hp {hp}\"", "(cmd print (f \"hp \" hp))\n"),
        ("print hp", "(cmd print hp)\n"),
        ("show true", "(cmd show true)\n"),
        ("show false", "(cmd show false)\n"),
        ("show nil", "(cmd show nil)\n"),
        ("show self", "(cmd show self)\n"),
        ("show super.x", "(cmd show super.x)\n"),
        ("show global.score", "(cmd show global.score)\n"),
        ("show not done", "(cmd show (not done))\n"),
        ("run func() end", "(cmd run (func() 0 stmts))\n"),
        ("show {a: 1}", "(cmd show {\"a\":1})\n"),
        // `-` and `~` written like a sign.
        ("jump -5", "(cmd jump (- 5))\n"),
        ("flip ~mask", "(cmd flip (~ mask))\n"),
        // `(`: a normal call; `[`: an index; `.`: a member.
        ("jump (5)", "(call jump 5)\n"),
        ("Enemy[2].jump 5", "(cmd (. ([] Enemy 2) jump) 5)\n"),
        ("Player.jump 500", "(cmd (. Player jump) 500)\n"),
        ("super.jump 5", "(cmd super.jump 5)\n"),
        ("global.f 5", "(cmd global.f 5)\n"),
        // Assignments stay assignments.
        ("x = 5", "(= (x) (5))\n"),
        ("a, b = 1, 2", "(= (a b) (1 2))\n"),
        ("x += 1", "(+= x 1)\n"),
        (
            "Music.volume.smooth = 0, 2",
            "(smooth Music volume (0 2))\n",
        ),
        // Nothing after the callee: the old rule.
        ("Music.pause", "(call! (. Music pause))\n"),
        (
            "Music.pause; restart",
            "(call! (. Music pause))\n(call! restart)\n",
        ),
        ("if hit then jump 500 end", "if hit\n  (cmd jump 500)\n"),
        (
            "if hit then jump else stop end",
            "if hit\n  (call! jump)\nelse\n  (call! stop)\n",
        ),
        // Several values (answer 116a) and expressions as arguments.
        ("move 5, 0", "(cmd move 5 0)\n"),
        (
            "create.Square \"Кот\", 0, 0, 100, 100",
            "(cmd (. create Square) \"Кот\" 0 0 100 100)\n",
        ),
        ("jump height * 2", "(cmd jump (* height 2))\n"),
        ("move -5, 0", "(cmd move (- 5) 0)\n"),
    ] {
        assert_eq!(tree(text), expected, "{text:?}");
    }
}

#[test]
fn a_minus_with_spaces_on_both_sides_or_none_is_a_subtraction() {
    let message = "this expression does nothing: only a call can be used as a statement";
    assert_eq!(errors("jump - 5"), vec![(1, message.to_owned())]);
    assert_eq!(errors("jump-5"), vec![(1, message.to_owned())]);
    // Inside an expression a minus is always a subtraction.
    assert_eq!(tree("x = speed -1"), "(= (x) ((- speed 1)))\n");
    assert_eq!(tree("f(a -1)"), "(call f (- a 1))\n");
    // A binary operator after the callee: an expression, as before.
    assert_eq!(errors("jump * 2"), vec![(1, message.to_owned())]);
}

#[test]
fn wait_with_time_units() {
    assert_eq!(tree("wait 500 ms"), "(cmd wait 0.5)\n");
    assert_eq!(tree("wait 2 s"), "(cmd wait 2)\n");
    assert_eq!(tree("wait 1 m"), "(cmd wait 60.0)\n");
    assert_eq!(tree("wait 1 h"), "(cmd wait 3600.0)\n");
    assert_eq!(tree("wait 2"), "(cmd wait 2)\n");
    assert_eq!(tree("wait(2)"), "(call wait 2)\n");
    // A value that is not a number literal goes through the hidden checked native, so
    // `wait nil ms` is a `wait` error (not "cannot apply '/' to nil").
    assert_eq!(
        tree("wait t ms"),
        "(cmd wait (call <wait unit> t \"ms\"))\n"
    );
    assert_eq!(
        tree("wait delay * 2 m"),
        "(cmd wait (call <wait unit> (* delay 2) \"m\"))\n"
    );
    // Units are not reserved: `m` and `s` stay names.
    assert_eq!(tree("wait m"), "(cmd wait m)\n");
    assert_eq!(tree("wait m m"), "(cmd wait (call <wait unit> m \"m\"))\n");
    assert_eq!(tree("var s = 1\nprint s"), "(var s 1)\n(cmd print s)\n");
    // `every` is still a name too (examples/catgame).
    assert_eq!(
        tree("var every = 1.2\nwait(every)\nwait every"),
        "(var every 1.2)\n(call wait every)\n(cmd wait every)\n"
    );
    let unit = "time units work in every and after wait without parentheses: wait 500 ms";
    assert_eq!(errors("wait(500 ms)"), vec![(1, unit.to_owned())]);
    assert_eq!(errors("jump 5 s"), vec![(1, unit.to_owned())]);
    assert_eq!(errors("wait 1, 2 s"), vec![(1, unit.to_owned())]);
}

#[test]
fn errors_of_calls_without_parentheses() {
    assert_eq!(
        errors("wait 2 then\n    print(1)\nend\nx = 1"),
        vec![(
            1,
            "wait 2 then: a call does not start a block; write the lines that come after it \
             below it"
                .to_owned()
        )]
    );
    assert_eq!(
        errors("for i in xs do\n    jump 5 do\n    end\nend"),
        vec![(
            2,
            "jump 5 do: a call does not start a block; write the lines that come after it \
             below it"
                .to_owned()
        )]
    );
    assert_eq!(
        errors("if jump 5 then\n    print(1)\nend"),
        vec![(
            1,
            "missing parentheses: inside an expression write jump(5)".to_owned()
        )]
    );
    assert_eq!(
        errors("x = wait 2"),
        vec![(
            1,
            "missing parentheses: inside an expression write wait(2)".to_owned()
        )]
    );
    assert_eq!(
        errors("var t = Player.find \"A\""),
        vec![(
            1,
            "missing parentheses: inside an expression write Player.find(\"A\")".to_owned()
        )]
    );
    assert_eq!(
        errors("while wait 1 do\nend"),
        vec![(
            1,
            "missing parentheses: inside an expression write wait(1)".to_owned()
        )]
    );
}

#[test]
fn calls_without_parentheses_run_in_murka_script() {
    let src = "\
func move(dx, dy) print(\"move\", dx, dy) end
func jump(h) print(\"jump\", h) end
jump 500
jump -5
jump 2 * 3
move 5, 0
move -1, -2
print \"hello\", 1 + 1
var l = [1, 2]
print l[1]
print len(l)
";
    assert_eq!(
        script(src),
        "OK jump 500\njump -5\njump 6\nmove 5 0\nmove -1 -2\nhello 2\n2\n2\n"
    );
    // `Player.x 5`-like mistakes on values the compiler knows.
    assert_eq!(
        script("var x: int = 1\nx 5"),
        "ERR main.murka:2:1: error: 'x' is a value, not an action: to change it write x = 5"
    );
    // Only the running code knows that `x` holds a value (`docs/m16.md` §1.4).
    assert_eq!(
        script("var x = 1\nx 5"),
        "ERR main.murka:2:1: runtime error: 'x' is a value, not an action: to change it write x = 5"
    );
    // A class with values: a normal call (an instance).
    assert_eq!(
        script("class P\n    func init(a) print(\"new\", a) end\nend\nP 5"),
        "OK new 5\n"
    );
}

/// The whole rendered error of running `src` with `murka script`.
fn script_error(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => panic!("expected an error for {src:?}"),
        Err(e) => e.render(vm.sources()),
    }
}

#[test]
fn a_value_called_without_parentheses_at_run_time() {
    // `x = 5` then `x 3`: a dynamic variable, known to hold a value only at run time.
    let e = script_error("x = 5\nx 3\n");
    assert!(
        e.contains("runtime error: 'x' is a value, not an action: to change it write x = 3"),
        "{e}"
    );
    assert!(!e.contains("cannot call"), "{e}");
    // `x -1`: the note about subtracting.
    let e = script_error("x = 5\nx -1\n");
    assert!(e.contains("to change it write x = -1"), "{e}");
    assert!(e.contains("note: to subtract write x -= 1"), "{e}");
    // Several values and a field of a map-like object.
    let e = script_error("class P\n    var v = 1\nend\nvar p = P()\np.v 1, 2\n");
    assert!(
        e.contains("'p.v' is a value, not an action: to change it write p.v = 1, 2"),
        "{e}"
    );
    // Inside a function and a method, too.
    let e = script_error("func f()\n    var y = \"a\"\n    y 2\nend\nf()\n");
    assert!(
        e.contains("'y' is a value, not an action: to change it write y = 2"),
        "{e}"
    );
    // With parentheses the old message stays.
    let e = script_error("x = 5\nx(3)\n");
    assert!(e.contains("runtime error: cannot call int"), "{e}");
    assert!(
        e.contains("note: only functions, methods and classes can be called with (...)"),
        "{e}"
    );
    // A "cannot call" raised deeper down (a native calling the value it was given) keeps
    // its own text.
    let e = script_error("var l = [2, 1]\nl.sort 5\n");
    assert!(e.contains("runtime error: cannot call int"), "{e}");
    let e = script_error("func apply(f) return f(1) end\napply 5\n");
    assert!(e.contains("runtime error: cannot call int"), "{e}");
    // A function written without parentheses still runs.
    assert_eq!(script("var f = func(a) print(a) end\nf 3\n"), "OK 3\n");
}

// ---- part 4: event headers without `func` ---------------------------------------------

#[test]
fn all_events_in_both_forms_parse_the_same() {
    for (with_func, without) in [
        (
            "func pressed(\"Jump\")\n  go()\nend",
            "pressed(\"Jump\")\n  go()\nend",
        ),
        (
            "func hold(\"InRight\")\n  go()\nend",
            "hold(\"InRight\")\n  go()\nend",
        ),
        (
            "func released(\"Skin1\")\n  go()\nend",
            "released(\"Skin1\")\n  go()\nend",
        ),
        (
            "func collision(\"Player\", \"Enemy\")\n  go()\nend",
            "collision(\"Player\", \"Enemy\")\n  go()\nend",
        ),
        (
            "func collision.class(\"Player\", \"Coin\")\n  go()\nend",
            "collision.class(\"Player\", \"Coin\")\n  go()\nend",
        ),
        ("func back()\n  go()\nend", "back()\n  go()\nend"),
        (
            "class B\n  func pressed()\n    go()\n  end\n  func hold(\"Jump\")\n  end\nend",
            "class B\n  pressed()\n    go()\n  end\n  hold(\"Jump\")\n  end\nend",
        ),
    ] {
        assert_eq!(tree(with_func), tree(without), "{without:?}");
    }
    assert_eq!(
        tree("pressed(\"Jump\")\n  Player.jump(500)\nend"),
        "handler pressed(\"Jump\")\n  (call (. Player jump) 500)\n"
    );
}

#[test]
fn one_line_form_and_statements_after_the_header() {
    assert_eq!(
        tree("released(\"Skin1\") Player.texture = 1 end\nx = 1"),
        "handler released(\"Skin1\")\n  (= ((. Player texture)) (1))\n(= (x) (1))\n"
    );
    assert_eq!(
        tree("pressed(\"A\"); go() end"),
        "handler pressed(\"A\")\n  (call go)\n"
    );
    assert_eq!(
        tree("pressed(\n  \"A\"\n)\n  go()\nend"),
        "handler pressed(\"A\")\n  (call go)\n"
    );
}

#[test]
fn an_expression_after_the_parentheses_is_not_a_header() {
    for text in [
        "pressed(\"A\").x = 1",
        "x = pressed(\"A\")",
        "pressed(\"A\")[1] = 2",
        "print(pressed(\"A\"))",
    ] {
        let tree = tree(text);
        assert!(!tree.contains("handler"), "{text:?}: {tree}");
    }
    // `if x then back() end`: `back()` before `end` is a call.
    assert_eq!(tree("if x then back() end"), "if x\n  (call back)\n");
}

#[test]
fn a_file_with_its_own_event_name() {
    // Declared at the top level: `pressed("A")` is a call.
    for decl in [
        "func pressed(x) end",
        "var pressed = 1",
        "const pressed = 1",
        "global pressed = 1",
        "class pressed\nend",
        "pressed = 1",
        "import \"x\" as pressed",
        "from \"x\" import pressed",
        "from \"x\" import a as pressed",
        "func f(pressed) end",
    ] {
        let tree = tree(&format!("{decl}\npressed(\"A\")\n"));
        assert!(tree.ends_with("(call pressed \"A\")\n"), "{decl:?}: {tree}");
    }
    // Declared before or after, also when the first parse took the call for a header.
    assert!(tree("pressed(\"A\")\nfunc pressed(x)\n  print(x)\nend\n").starts_with("(call"));
    // A class method or field of that name does not count.
    let text = "class B\n  func pressed()\n  end\n  collision = 1\nend\npressed(\"A\")\nend\n\
                collision(\"A\")\nend";
    assert_eq!(tree(text).matches("handler").count(), 2, "{}", tree(text));
    // `back()` as the callback is not a declaration of `back`.
    assert_eq!(
        tree("back()\nend\npressed(\"A\")\nend"),
        "func back()\nhandler pressed(\"A\")\n"
    );
}

#[test]
fn a_header_inside_a_function_is_misplaced() {
    let misplaced = "event handlers are only allowed at the top level of a file or in a class";
    // The handler's `end` does not end the function: one error, nothing else.
    assert_eq!(
        errors("func f()\n  pressed(\"A\")\n    go()\n  end\nend\nx = 1"),
        vec![(2, misplaced.to_owned())]
    );
    assert_eq!(
        errors("while true do\n  hold(\"A\")\n  end\nend"),
        vec![(2, misplaced.to_owned())]
    );
    // `back()` and `pressed()` in a function are calls.
    assert_eq!(tree("func f()\n  back()\nend"), "func f()\n  (call back)\n");
}

#[test]
fn class_body_headers() {
    assert_eq!(
        tree("class B\n  released()\n    go()\n  end\nend"),
        "class B\n  method released()\n    (call go)\n"
    );
    assert_eq!(
        errors("class B\n  collision(other)\n    go()\n  end\nend\nx = 1"),
        vec![(
            2,
            "a handler without func takes names in quotes; for a parameter write \
             func collision(other) ... end"
                .to_owned()
        )]
    );
    // `func collision(other)` keeps working.
    assert_eq!(
        tree("class B\n  func collision(other)\n  end\nend"),
        "class B\n  method collision(other)\n"
    );
}

#[test]
fn header_errors_show_the_form_the_user_wrote() {
    assert_eq!(
        errors("pressed(\"A\", b)\nend"),
        vec![(
            1,
            "an event handler takes names in quotes: pressed(\"Name\"), found name 'b'".to_owned()
        )]
    );
    assert_eq!(
        errors("func pressed(\"A\", b)\nend"),
        vec![(
            1,
            "an event handler takes names in quotes: func pressed(\"Name\"), found name 'b'"
                .to_owned()
        )]
    );
    assert_eq!(
        errors("collision.other(\"A\")\nend"),
        vec![(
            1,
            "expected 'class' after 'collision.' (write collision.class(\"Name\"))".to_owned()
        )]
    );
    assert_eq!(
        errors("hold(\"A\")\n  go()\n"),
        vec![(
            1,
            "this 'hold' has no matching 'end' (found end of file instead)".to_owned()
        )]
    );
    // `pressed()` at the top level: the name in quotes is missing.
    let d = parse_with_options(SourceId(0), "pressed()\n  go()\nend", &events()).unwrap_err();
    assert_eq!(d[0].message, "undefined name 'pressed'");
    assert_eq!(
        d[0].hints,
        vec!["note: an event handler needs a name in quotes: pressed(\"Jump\") ... end"]
    );
}

#[test]
fn without_host_events_nothing_changes() {
    // `murka script` and `parse` know no events: `pressed("A")` is a call.
    assert_eq!(
        dump(&parse(SourceId(0), "pressed(\"A\")").unwrap()),
        "(call pressed \"A\")\n"
    );
    assert_eq!(
        script("func pressed(n) print(\"called\", n) end\npressed(\"A\")"),
        "OK called A\n"
    );
}
