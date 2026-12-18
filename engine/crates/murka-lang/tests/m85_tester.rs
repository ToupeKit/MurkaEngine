//! M8.5 tester: beginner mistakes in the language and the core library. The tests state what
//! a beginner needs to see; the ones that fail show a gap in the hints (see the report).

use murka_lang::{BufferSink, Vm, VmConfig};

fn error_of(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => panic!("expected an error for {src:?}"),
        Err(e) => e.render(vm.sources()),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

// ---- every documented example of the core library runs ---------------------------------

const CORE_PRELUDE: &str = "var score = 5\nvar lives = 3\nvar hp = 100\nvar items = [\"key\", \"Bat\"]\n\
    var enemies = [\"a\"]\nvar stats = {hp: 1}\nvar names = [\"a\", \"b\"]\nvar scores = [3, 1]\n\
    var file = \"a.png\"\nvar line = \"a:b\"\nvar name = \"Enemy_1\"\nvar answer = \" x \"\n\
    var dx = 3\nvar dy = 4\nvar a = 1\nvar b = 2\nvar x = 1\n";

#[test]
fn every_core_example_runs() {
    let vm: Vm<()> = Vm::new(VmConfig::default());
    let mut failures = Vec::new();
    let mut count = 0;
    for d in vm.docs().all() {
        if d.example.is_empty()
            || d.example.contains("input(")
            || d.name == "wait"
            || d.name == "every"
        {
            // wait() needs a fiber (an engine callback or handler) and every the engine's
            // timers; see the murka-core test
            continue;
        }
        let mut prelude = CORE_PRELUDE.to_owned();
        if let Some(rest) = d.example.strip_prefix("var ") {
            let n: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
            prelude = prelude
                .lines()
                .filter(|l| !l.starts_with(&format!("var {n} =")))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
        }
        let src = format!("{prelude}{}\n", d.example);
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        vm.set_output(Box::new(BufferSink::new()));
        count += 1;
        if let Err(e) = vm.run_source(&mut (), "main.murka", &src) {
            failures.push(format!(
                "[{}] {}\n{}",
                d.name,
                d.example,
                e.render(vm.sources())
            ));
        }
    }
    assert!(count > 50);
    assert!(failures.is_empty(), "\n{}", failures.join("\n---\n"));
}

#[test]
fn smooth_hint_example_is_valid_syntax_in_the_engine_only() {
    // The hint text of every wrong `.smooth` change: the example ends in a `#` comment.
    // It must at least parse.
    let src = "Button.alpha.smooth = 0, 0.5        # fade out in half a second\n";
    let toks = murka_lang::parse(murka_lang::SourceId(0), src);
    assert!(toks.is_ok(), "{:?}", toks.err());
}

// ---- hints exist for the typical beginner mistakes -----------------------------------------

#[test]
fn python_true_none_get_a_hint() {
    for (src, word) in [
        ("x = True\n", "true"),
        ("x = False\n", "false"),
        ("x = None\n", "nil"),
        ("x = null\n", "nil"),
    ] {
        let t = error_of(src);
        assert!(
            t.contains(word),
            "{src:?} gives no pointer to '{word}':\n{t}"
        );
    }
}

#[test]
fn other_languages_operators_get_a_hint() {
    for (src, word) in [
        ("if 1 ~= 2 then print(1) end\n", "!="),
        ("print(\"a\" .. \"b\")\n", "+"),
        ("var x = 1\nx++\n", "+= 1"),
        ("// comment\n", "#"),
        ("if 1 == 1 then print(1) end\nelse if x then end\n", "elif"),
    ] {
        let t = error_of(src);
        assert!(
            t.contains(word),
            "{src:?} gives no pointer to '{word}':\n{t}"
        );
    }
}

#[test]
fn def_function_local_let_get_a_hint() {
    for (src, word) in [
        ("def foo():\n    print(1)\n", "func"),
        ("fn foo()\n    print(1)\nend\n", "func"),
        ("local x = 5\n", "var"),
        ("let x = 5\n", "var"),
    ] {
        let t = error_of(src);
        assert!(t.contains(word), "{src:?}:\n{t}");
    }
}

#[test]
fn class_inheritance_syntax_mistakes_point_to_extends() {
    for src in [
        "class P(GameObject)\nend\n",
        "class P : GameObject\nend\n",
        "class P < GameObject\nend\n",
    ] {
        let t = error_of(src);
        assert!(t.contains("extends"), "{src:?}:\n{t}");
    }
}

#[test]
fn function_used_as_value_hints_missing_parentheses() {
    for src in [
        "var x = math.floor + 1\n",
        "for i in range do print(i) end\n",
        "var s = {a: 1}\nfor k in s.keys do print(k) end\n",
        "print(\"a\" + str)\n",
    ] {
        let t = error_of(src);
        assert!(t.contains("()") || t.contains("parenthes"), "{src:?}:\n{t}");
    }
}

#[test]
fn function_in_condition_is_not_silently_true() {
    // A built-in function without () in a condition is always true: a compile warning
    // (not an error: `if callback then` on a variable is fine).
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    vm.run_source(
        &mut (),
        "main.murka",
        "if random.float then print(\"always\") end\nwhile not math.floor do end\n\
         for i in range do end\n",
    )
    .ok();
    let warnings: Vec<String> = vm
        .take_warnings()
        .into_iter()
        .map(|d| d.render(vm.sources()))
        .collect();
    let text = warnings.join("");
    assert!(
        text.contains("warning: random.float is a function; did you mean random.float()?"),
        "{text}"
    );
    assert!(
        text.contains("math.floor is a function; did you mean math.floor(...)?"),
        "{text}"
    );
    assert!(text.contains("range is a function"), "{text}");
    // a variable that may hold a function is not warned about
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    vm.run_source(&mut (), "main.murka", "var f = nil\nif f then f() end\n")
        .unwrap();
    assert!(vm.take_warnings().is_empty());
}

#[test]
fn wrong_method_names_do_not_suggest_unrelated_things() {
    // `size` on a list is not `slice`; `pow` is not `cos`.
    let t = error_of("var x = [1]\nprint(x.size())\n");
    assert!(!t.contains("slice"), "{t}");
    let t = error_of("print(math.pow(2, 3))\n");
    assert!(!t.contains("did you mean 'cos'"), "{t}");
}

#[test]
fn length_and_to_string_get_a_pointer() {
    for (src, word) in [
        ("var x = [1]\nprint(x.length)\n", "len("),
        ("var x = \"a\"\nprint(x.len())\n", "len("),
        ("print(toString(5))\n", "str("),
        ("print(tostring(5))\n", "str("),
        ("var s = \"abc\"\nprint(s.contains(\"a\"))\n", "find"),
    ] {
        let t = error_of(src);
        assert!(t.contains(word), "{src:?}:\n{t}");
    }
}

#[test]
fn random_int_error_uses_the_parameter_names_of_the_usage() {
    let t = error_of("print(random.int(5, 1))\n");
    assert!(t.contains("min") && t.contains("max"), "{t}");
}

// ---- cascades -----------------------------------------------------------------------------

#[test]
fn else_if_reports_the_cause_first() {
    let t = error_of("if 1 == 2 then\n    print(1)\nelse if 1 == 3 then\n    print(2)\nend\n");
    assert!(
        first_line(&t).contains("elif"),
        "the first error should be the cause:\n{t}"
    );
}

#[test]
fn colon_after_if_reports_the_cause_first() {
    let t = error_of("if 1 == 2:\n    print(1)\n");
    assert!(
        first_line(&t).contains("then"),
        "the first error should be the cause:\n{t}"
    );
}

#[test]
fn unterminated_string_reports_one_error() {
    let t = error_of("print(\"abc)\n");
    assert_eq!(t.matches("error:").count(), 1, "{t}");
}

#[test]
fn unterminated_fstring_brace_reports_one_error() {
    let t = error_of("print(f\"hello {name\")\n");
    assert_eq!(t.matches("error:").count(), 1, "{t}");
}

#[test]
fn function_keyword_reports_one_error() {
    let t = error_of("fn foo()\n    print(1)\nend\n");
    assert_eq!(t.matches("error:").count(), 1, "{t}");
}
