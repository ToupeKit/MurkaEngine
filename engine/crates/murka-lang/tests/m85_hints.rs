//! M8.5: beginner-friendly error hints (`docs/murkapl.md` §22.1). Snapshot tests of the
//! full rendered messages (message, snippet, `usage:` / `example:` / `note:` lines) for the
//! language and the core library, and the check that every core native is documented.
//!
//! `MURKA_BLESS=1 cargo test -p murka-lang --test m85_hints -- --nocapture` prints the
//! actual texts.

use murka_lang::{BufferSink, Vm, VmConfig};

/// The rendered error of running `src` as `main.murka` (compile or runtime).
fn rendered(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => panic!("expected an error for {src:?}"),
        Err(e) => e.render(vm.sources()),
    }
}

fn check(cases: &[(&str, &str)]) {
    let bless = std::env::var_os("MURKA_BLESS").is_some();
    let mut failed = Vec::new();
    for (src, expected) in cases {
        let got = rendered(src);
        if bless {
            println!("---- {src:?}\n{got}");
        } else if got != *expected {
            failed.push(format!(
                "source {src:?}\nexpected:\n{expected}\ngot:\n{got}"
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn every_core_native_is_documented() {
    let vm: Vm<()> = Vm::new(VmConfig::default());
    assert_eq!(vm.undocumented(), Vec::<String>::new());
    // Every entry has a usage and an example (modules and parameter notes may not).
    for doc in vm.docs().all() {
        assert!(!doc.summary.is_empty(), "{}", doc.name);
        assert!(
            !doc.usage.is_empty() && !doc.example.is_empty(),
            "{}",
            doc.name
        );
    }
}

#[test]
fn hints_never_change_the_error_message_seen_by_scripts() {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let src = "var f = len\ntry\n    f(1, 2)\ncatch e\n    print(e.message)\nend\n";
    vm.run_source(&mut (), "main.murka", src).unwrap();
    assert_eq!(out.contents(), "len() takes 1 argument but 2 were given\n");
}

#[test]
fn hints_of_later_errors_are_dropped() {
    // Four calls of a module: only the first three errors of a file keep their hints.
    let text = rendered("random(1)\nmath(2)\nrandom(3)\nmath(4)\n");
    assert_eq!(text.matches("usage:").count(), 2, "{text}");
}

#[test]
fn calls_and_names() {
    check(&[
        (
            "print(random(100, 400))",
            "\
main.murka:1:7: error: 'random' is a module, not a function
    1 | print(random(100, 400))
      |       ^^^^^^
  usage:
    random.int(min, max)  # whole number from min to max
    random.float()        # number from 0 to 1
    random.choice(list)   # random item of a list
  example: var n = random.int(100, 400)
",
        ),
        (
            "x = round(2.5)",
            "\
main.murka:1:5: error: undefined name 'round' (did you mean math.round?)
    1 | x = round(2.5)
      |     ^^^^^
  usage: math.round(x)
  example: var n = math.round(2.5)
",
        ),
        (
            "x = randint(1, 6)",
            "\
main.murka:1:5: error: undefined name 'randint' (did you mean random.int?)
    1 | x = randint(1, 6)
      |     ^^^^^^^
  usage: random.int(min, max)
  example: var n = random.int(1, 6)
",
        ),
        (
            "x = math.rond(2.5)",
            "\
main.murka:1:10: error: module 'math' has no member 'rond' (did you mean 'round'?)
    1 | x = math.rond(2.5)
      |          ^^^^
  usage: math.round(x)
  example: var n = math.round(2.5)
",
        ),
        (
            "x = len()",
            "\
main.murka:1:5: error: len() takes 1 argument but 0 were given
    1 | x = len()
      |     ^^^^^
  usage: len(value)
  example: var count = len(enemies)
",
        ),
        (
            "x = random.int(1, 2, 3)",
            "\
main.murka:1:5: error: random.int() takes 2 arguments but 3 were given
    1 | x = random.int(1, 2, 3)
      |     ^^^^^^^^^^^^^^^^^^^
  usage: random.int(min, max)
  example: var n = random.int(1, 6)
",
        ),
        (
            "func f(a, b = 1)\nend\nf(1, 2, 3)",
            "\
main.murka:3:1: runtime error: f() takes 1 to 2 arguments but 3 were given
    3 | f(1, 2, 3)
      | ^^^^^^^^^^
  usage: f(a, b = ...)
  at main.murka:3 in <module>
",
        ),
        (
            "x = 5\nx()",
            "\
main.murka:2:1: runtime error: cannot call int
    2 | x()
      | ^^^
  note: only functions, methods and classes can be called with (...)
  at main.murka:2 in <module>
",
        ),
        (
            "var m = math\nm(1)",
            "\
main.murka:2:1: runtime error: 'math' is a module, not a function
    2 | m(1)
      | ^^^^
  usage:
    math.round(x)            # rounds to the nearest whole number
    math.abs(x)              # the value without its sign
    math.clamp(x, min, max)  # keeps x between min and max
  example: var d = math.sqrt(dx * dx + dy * dy)
  at main.murka:2 in <module>
",
        ),
    ]);
}

#[test]
fn methods_and_arguments() {
    check(&[
        (
            "xs = [1]\nxs.psuh(2)",
            "\
main.murka:2:1: runtime error: list has no method 'psuh' (did you mean 'push'?)
    2 | xs.psuh(2)
      | ^^^^^^^^^^
  usage: list.push(item)
  example: enemies.push(\"Bat\")
  at main.murka:2 in <module>
",
        ),
        (
            "s = \"a\"\nprint(s.starts_with(\"a\"))",
            "\
main.murka:2:7: runtime error: string has no method 'starts_with' (did you mean 'startsWith'?)
    2 | print(s.starts_with(\"a\"))
      |       ^^^^^^^^^^^^^^^^^^
  usage: string.startsWith(text)
  example: if name.startsWith(\"Enemy\") then print(\"!\") end
  at main.murka:2 in <module>
",
        ),
        (
            "x = math.sqrt(\"a\")",
            "\
main.murka:1:5: runtime error: math.sqrt() expects a number, got string
    1 | x = math.sqrt(\"a\")
      |     ^^^^^^^^^^^^^^
  usage: math.sqrt(x)
  example: var d = math.sqrt(16)
  at main.murka:1 in <module>
",
        ),
        (
            "var xs = [1]\nxs.insert(1)",
            "\
main.murka:2:1: runtime error: list.insert() takes 2 arguments but 1 was given
    2 | xs.insert(1)
      | ^^^^^^^^^^^^
  usage: list.insert(index, item)
  example: items.insert(0, \"first\")
  at main.murka:2 in <module>
",
        ),
    ]);
}

#[test]
fn syntax_mistakes() {
    check(&[
        (
            "if x = 5 then\nend",
            "\
main.murka:1:6: error: '=' stores a value; use '==' to compare in the 'if' condition
    1 | if x = 5 then
      |      ^
  example: if lives == 0 then
",
        ),
        (
            "while true\n  print(1)\nend",
            "\
main.murka:1:11: error: expected 'do' after the 'while' condition, found end of line
    1 | while true
      |           ^
  example: while lives > 0 do
",
        ),
        (
            "if true then\n  print(1)\n",
            "\
main.murka:1:1: error: this 'if' has no matching 'end' (found end of file instead)
    1 | if true then
      | ^^
  example:
    if score > 10 then
        print(\"win\")
    end
",
        ),
        (
            "class P\n  print(1)\nend",
            "\
main.murka:2:3: error: only fields, constants, methods and property settings are allowed in a class body: put this code into func ready()
    2 |   print(1)
      |   ^^^^^^^^
  example:
    func ready()
        print(\"I am ready\")    # code that runs once at the start
    end
",
        ),
        (
            "x = wait 2",
            "\
main.murka:1:10: error: missing parentheses: inside an expression write wait(2)
    1 | x = wait 2
      |          ^
  usage: wait(seconds)
  example: wait(2)
  note: on a line of its own also without parentheses: wait 2, wait 500 ms (ms, s, m, h)
",
        ),
        (
            "wait 2 then\n    print(1)\nend",
            "\
main.murka:1:1: error: wait 2 then: a call does not start a block; write the lines that come after it below it
    1 | wait 2 then
      | ^^^^^^^^^^^
  example:
    wait 2
    print(\"2 seconds passed\")
",
        ),
    ]);
}

#[test]
fn habits_from_other_languages() {
    check(&[
        (
            "x = True",
            "\
main.murka:1:5: error: undefined name 'True' (use true: true, false and nil are written in lowercase)
    1 | x = True
      |     ^^^^
  usage: true
  example: var alive = true
",
        ),
        (
            "if lives ~= 0 then print(1) end",
            "\
main.murka:1:10: error: use '!=' for 'not equal' in MurkaPL ('~=' is Lua)
    1 | if lives ~= 0 then print(1) end
      |          ^^
  example: if lives != 0 then
",
        ),
        (
            "var lives = 3\nlives++",
            "\
main.murka:2:6: error: MurkaPL has no '++': write x += 1
    2 | lives++
      |      ^^
  example: x += 1
",
        ),
        (
            "fn jump()\n    print(1)\nend",
            "\
main.murka:1:1: error: MurkaPL declares functions with 'func', not 'fn'
    1 | fn jump()
      | ^^
  example:
    func jump(height)
        y += height
    end
",
        ),
        (
            "class Boss(Enemy)\nend",
            "\
main.murka:1:11: error: a parent class is written with 'extends': class Boss extends Enemy
    1 | class Boss(Enemy)
      |           ^^^^^^
  example: class Boss extends Enemy
",
        ),
        (
            "if 1 == 2:\n    print(1)\n",
            "\
main.murka:1:10: error: use 'then' instead of ':' after the 'if' condition; the block ends with 'end'
    1 | if 1 == 2:
      |          ^
  example:
    if score > 10 then
        print(\"win\")
    end
main.murka:1:1: error: this 'if' has no matching 'end' (found end of file instead)
    1 | if 1 == 2:
      | ^^
",
        ),
        (
            "var items = [1]\nprint(items.length)",
            "\
main.murka:2:7: runtime error: list has no method 'length' (use len(list) for the number of items)
    2 | print(items.length)
      |       ^^^^^^^^^^^^
  usage: len(list)
  example: print(len(items))
  at main.murka:2 in <module>
",
        ),
        (
            "print(math.pow(2, 8))",
            "\
main.murka:1:12: error: module 'math' has no member 'pow' (use a ** b for powers)
    1 | print(math.pow(2, 8))
      |            ^^^
  usage: a ** b
  example: var area = 2 ** 3
  note: '^' is not a power in MurkaPL: it is the bitwise xor
",
        ),
        (
            "var x = math.floor + 1",
            "\
main.murka:1:9: runtime error: cannot add func and int
    1 | var x = math.floor + 1
      |         ^^^^^^^^^^^^^^
  note: a function is used as a value here: did you forget the () to call it, like random.float() or str(score)?
  at main.murka:1 in <module>
",
        ),
        (
            "for i in range do print(i) end",
            "\
main.murka:1:10: runtime error: cannot iterate over func (expected a list, map, range or string)
    1 | for i in range do print(i) end
      |          ^^^^^
  note: this is a function: did you forget the parentheses?
  example: for i in range(10) do print(i) end
  at main.murka:1 in <module>
",
        ),
    ]);
}

#[test]
fn a_text_joined_with_a_number_shows_str_and_fstrings() {
    let hints = "  usage: f\"Score: {score}\" or \"Score: \" + str(score)\n  \
                 example: print(f\"Lives: {lives}\")\n  \
                 note: + joins two texts only: put a number into an f-string or turn it into a \
                 text with str(...)\n";
    check(&[
        (
            "var score = 5\nprint(\"Score: \" + score)",
            &format!(
                "main.murka:2:7: runtime error: cannot add string and int\n    \
                 2 | print(\"Score: \" + score)\n      \
                 |       ^^^^^^^^^^^^^^^^^\n{hints}  at main.murka:2 in <module>\n"
            ),
        ),
        (
            "var x = 5 + \" lives\"",
            &format!(
                "main.murka:1:9: runtime error: cannot add int and string\n    \
                 1 | var x = 5 + \" lives\"\n      \
                 |         ^^^^^^^^^^^^\n{hints}  at main.murka:1 in <module>\n"
            ),
        ),
        (
            "var t = \"x\"\nt += 2.5",
            &format!(
                "main.murka:2:1: runtime error: cannot add string and float\n    \
                 2 | t += 2.5\n      \
                 | ^^^^^^^^\n{hints}  at main.murka:2 in <module>\n"
            ),
        ),
    ]);
    // The message of the `Error` object has no hints.
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let src = "try\n    var x = \"a\" + 1\ncatch e\n    print(e.message)\nend\n";
    vm.run_source(&mut (), "main.murka", src).unwrap();
    assert_eq!(out.contents(), "cannot add string and int\n");
    // Other operand kinds keep their message without the note.
    let text = rendered("var x = [1] + \"a\"");
    assert!(!text.contains("usage:"), "{text}");
}
