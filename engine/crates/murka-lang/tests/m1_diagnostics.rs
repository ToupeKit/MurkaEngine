//! M1 tester: diagnostics positions (columns count characters), rendering and VM limits that
//! cannot be expressed as annotated scripts.

use murka_lang::{BufferSink, MurkaError, Vm, VmConfig};

fn run(src: &str) -> (Result<(), MurkaError>, String, Vm<()>) {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let r = vm.run_source(&mut (), "t.murka", src).map(|_| ());
    let text = out.contents();
    (r, text, vm)
}

fn first_compile_error(src: &str) -> (u32, u32, String, String) {
    let (r, _, vm) = run(src);
    match r {
        Err(MurkaError::Compile(d)) => {
            let rendered = MurkaError::Compile(d.clone()).render(vm.sources());
            (d[0].loc.line, d[0].loc.col, d[0].message.clone(), rendered)
        }
        other => panic!("expected compile error, got {other:?}"),
    }
}

#[test]
fn column_after_cyrillic_counts_chars() {
    // `print(` is 6 chars, the string literal 12 chars, `, ` 2 more: the name starts at col 21.
    let (line, col, msg, rendered) = first_compile_error("print(\"кот привет\", undefined_x)");
    assert_eq!((line, col), (1, 21));
    assert_eq!(msg, "undefined name 'undefined_x'");
    // The caret line must be aligned under the name in characters, not bytes.
    let caret = rendered.lines().find(|l| l.contains('^')).unwrap();
    let src_line = rendered
        .lines()
        .find(|l| l.contains("undefined_x)"))
        .unwrap();
    let caret_col = caret.chars().position(|c| c == '^').unwrap();
    let name_col = src_line
        .char_indices()
        .find(|(i, _)| src_line[*i..].starts_with("undefined_x)"))
        .map(|(i, _)| src_line[..i].chars().count())
        .unwrap();
    assert_eq!(caret_col, name_col, "caret misaligned:\n{rendered}");
}

#[test]
fn column_after_emoji_and_cjk() {
    let (line, col, _, _) =
        first_compile_error("# \u{65e5}\u{672c}\nx = \"\u{65e5}\u{672c}\u{1F600}\" + zzz");
    assert_eq!((line, col), (2, 13));
}

#[test]
fn runtime_error_column_after_cyrillic() {
    let (r, _, _) = run("s = \"привет мир\"; t = s + 1");
    match r {
        Err(MurkaError::Runtime(e)) => {
            assert_eq!(e.message, "cannot add string and int");
            assert_eq!((e.trace[0].loc.line, e.trace[0].loc.col), (1, 23));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn bom_is_ignored_and_does_not_shift_columns() {
    let (line, col, _, _) = first_compile_error("\u{feff}x = nope");
    assert_eq!((line, col), (1, 5));
}

#[test]
fn crlf_lines_and_columns() {
    let (line, col, _, _) = first_compile_error("x = 1\r\ny = 2\r\nz = nope\r\n");
    assert_eq!((line, col), (3, 5));
}

#[test]
fn trace_has_one_frame_per_call_and_module_last() {
    let (r, _, _) = run("func a() return 1 + nil end\nfunc b() return a() end\nb()");
    match r {
        Err(MurkaError::Runtime(e)) => {
            let names: Vec<_> = e.trace.iter().map(|t| t.function.as_str()).collect();
            assert_eq!(names, ["a", "b", "<module>"]);
            let lines: Vec<_> = e.trace.iter().map(|t| t.loc.line).collect();
            assert_eq!(lines, [1, 2, 3]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn stack_overflow_trace_is_bounded_by_limit() {
    let (r, _, _) = run("func f() return f() end\nf()");
    match r {
        Err(MurkaError::Runtime(e)) => {
            assert!(e.message.starts_with("stack overflow"));
            assert!(e.trace.len() <= 1001, "trace has {} frames", e.trace.len());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn vm_is_reusable_after_a_runtime_error() {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    assert!(
        vm.run_source(&mut (), "a.murka", "func f() return f() end\nf()")
            .is_err()
    );
    assert!(vm.run_source(&mut (), "b.murka", "print(40 + 2)").is_ok());
    assert_eq!(out.contents(), "42\n");
    assert!(vm.run_source(&mut (), "c.murka", "x = 1 +").is_err());
    assert!(
        vm.run_source(&mut (), "d.murka", "print(\"again\")")
            .is_ok()
    );
    assert_eq!(out.contents(), "42\nagain\n");
}

#[test]
fn big_int_arithmetic_is_not_platform_dependent() {
    let (r, out, _) = run("print(4611686018427387904 + 4611686018427387903)");
    assert!(r.is_ok());
    assert_eq!(out, "9223372036854775807\n");
}

#[test]
fn moderate_nesting_in_a_small_thread_stack() {
    // 2 MiB (secondary threads, Android) must handle realistic nesting.
    let h = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let src = format!("x = {}1{}\nprint(x)", "(".repeat(100), ")".repeat(100));
            let (r, out, _) = run(&src);
            assert!(r.is_ok());
            assert_eq!(out, "1\n");
        })
        .unwrap();
    h.join().unwrap();
}

/// Secondary threads on Android may have as little as 1 MiB of stack.
const SMALL_STACK: usize = 1024 * 1024;

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

const TOO_DEEP: &str = "expression or block is nested too deeply (limit 128)";

/// Source generators for one nesting shape, each parameterized by the nesting count.
type Shape = (&'static str, fn(usize) -> String);

fn nesting_shapes() -> Vec<Shape> {
    vec![
        ("parens", |n| {
            format!("x = {}1{}", "(".repeat(n), ")".repeat(n))
        }),
        ("unary minus", |n| format!("x = {}1", "-".repeat(n))),
        ("bit not", |n| format!("x = {}1", "~".repeat(n))),
        ("not", |n| format!("x = {}true", "not ".repeat(n))),
        ("power", |n| format!("x = {}2", "2 ** ".repeat(n))),
        ("calls", |n| {
            format!(
                "func f(a) return a end\nx = {}1{}",
                "f(".repeat(n),
                ")".repeat(n)
            )
        }),
        ("lists", |n| {
            format!("x = {}1{}", "[".repeat(n), "]".repeat(n))
        }),
        ("index", |n| {
            format!("a = [0]\nx = a{}", "[a".repeat(n) + &"]".repeat(n))
        }),
        ("maps", |n| {
            format!("x = {}1{}", "{a: ".repeat(n), "}".repeat(n))
        }),
        ("fstrings", |n| {
            format!("x = {}1{}", "f\"{".repeat(n), "}\"".repeat(n))
        }),
        ("if", |n| {
            format!("{}x = 1\n{}", "if true then\n".repeat(n), "end\n".repeat(n))
        }),
        ("while", |n| {
            format!(
                "{}x = 1\n{}",
                "while false do\n".repeat(n),
                "end\n".repeat(n)
            )
        }),
        ("for", |n| {
            format!(
                "{}x = 1\n{}",
                "for i in 1 do\n".repeat(n),
                "end\n".repeat(n)
            )
        }),
        ("try", |n| {
            format!("{}x = 1\n{}", "try\n".repeat(n), "catch e\nend\n".repeat(n))
        }),
        ("func declarations", |n| {
            format!("{}x = 1\n{}", "func f()\n".repeat(n), "end\n".repeat(n))
        }),
        ("function literals", |n| {
            format!("x = {}1{}", "func() return ".repeat(n), " end".repeat(n))
        }),
        ("classes", |n| {
            format!(
                "{}x = 1\n{}",
                "class A\nfunc m()\n".repeat(n),
                "end\nend\n".repeat(n)
            )
        }),
    ]
}

/// Parses and compiles every shape at every nesting count up to 300: the outcome must be
/// either success or the "nested too deeply" error (or, for constructs that are not compiled
/// yet, some other ordinary error) and never a stack overflow or a panic.
#[test]
fn nesting_up_to_the_limit_on_a_1_mib_stack() {
    on_small_stack(|| {
        for (name, make) in nesting_shapes() {
            let mut deepest_ok = 0;
            let mut too_deep_at = None;
            for n in (1..=300).chain([1000, 100_000]) {
                let (r, _, _) = run(&make(n));
                match r {
                    // A runtime error (`2 ** 2 ** ...` overflows) still means it compiled.
                    Ok(()) | Err(MurkaError::Runtime(_)) => deepest_ok = n,
                    Err(MurkaError::Compile(d)) => {
                        if d.iter().any(|d| d.message == TOO_DEEP) {
                            too_deep_at.get_or_insert(n);
                        }
                    }
                    Err(other) => panic!("{name} {n}: {other:?}"),
                }
            }
            if name == "classes" {
                // A class inside a method is an error, but the parser must still stop
                // cleanly.
                assert!(too_deep_at.is_some_and(|n| n <= 300), "{name}");
                continue;
            }
            assert!(deepest_ok >= 60, "{name}: only {deepest_ok} levels work");
            assert!(too_deep_at.is_some_and(|n| n <= 300), "{name}: no limit");
        }
    });
}

/// Long flat chains: built iteratively by the parser, so they must be compiled and dropped
/// without recursion, or rejected cleanly.
#[test]
fn long_chains_on_a_1_mib_stack() {
    on_small_stack(|| {
        let n = 100_000;
        let (r, out, _) = run(&format!("x = 1{}\nprint(x)", " + 1".repeat(n)));
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(out, "100001\n");
        let chains = [
            format!("x = true{}", " and true".repeat(n)),
            format!("x = true{}", " or false".repeat(n)),
            format!("func f() return f end\nx = f{}", "()".repeat(n)),
            format!("x = a{}", ".b".repeat(n)),
            format!("x = a{}", "[0]".repeat(n)),
            format!("x = 1{}", " == 1".repeat(2)),
            format!("x = 1{}", " | 1".repeat(n)),
            format!("x = 1{}", " * 1 + 1".repeat(n)),
        ];
        for src in chains {
            match run(&src).0 {
                Ok(()) | Err(MurkaError::Compile(_)) | Err(MurkaError::Runtime(_)) => {}
                Err(other) => panic!("{other:?}"),
            }
        }
    });
}

/// Script-to-script calls use no Rust stack (the VM keeps its own frames), so the call-depth
/// limit is safe on any thread.
#[test]
fn call_depth_limit_on_a_1_mib_stack() {
    on_small_stack(|| {
        let (r, _, _) = run("func h(n) return h(n + 1) end\nh(0)");
        match r {
            Err(MurkaError::Runtime(e)) => {
                assert!(e.message.contains("stack overflow"), "{}", e.message)
            }
            other => panic!("{other:?}"),
        }
    });
}

/// A script function that calls a native that calls the function again: every level costs
/// Rust stack (`run` -> native -> `Vm::call` -> `run`, about 1.2 KB). The separate native
/// re-entry limit (`VmConfig::max_native_depth`, default 200) stops it with a normal runtime
/// error long before a 1 MiB thread stack runs out.
#[test]
fn native_reentry_limit_on_a_1_mib_stack() {
    use murka_lang::{RuntimeError, Value};

    fn apply(vm: &mut Vm<()>, host: &mut (), args: &[Value]) -> Result<Value, RuntimeError> {
        Ok(vm.call(host, args[0], &[])?)
    }

    on_small_stack(|| {
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        vm.set_output(Box::new(BufferSink::new()));
        vm.register_native("apply", 1, Some(1), apply);
        let src = "func g() return apply(g) end\ng()";
        match vm.run_source(&mut (), "t.murka", src) {
            Err(MurkaError::Runtime(e)) => {
                assert_eq!(
                    e.message,
                    "stack overflow (more than 200 nested calls through native functions)"
                );
                // Every script frame of the nested calls is kept: 200 `g` frames plus `<module>`.
                assert_eq!(e.trace.len(), 201, "{:?}", &e.trace[..3]);
                assert_eq!(
                    e.trace.last().map(|t| t.function.as_str()),
                    Some("<module>")
                );
            }
            other => panic!("{other:?}"),
        }
        // The VM is usable afterwards.
        let (r, out, _) = run("print(1)");
        assert!(r.is_ok());
        assert_eq!(out, "1\n");
    });
}

/// The same limit through the core library: `sort(key)` whose key function sorts again.
#[test]
fn sort_key_reentry_on_a_1_mib_stack() {
    on_small_stack(|| {
        let src = "func k(x)\n  [3, 1, 2].sort(k)\n  return x\nend\n[2, 1].sort(k)";
        match run(src).0 {
            Err(MurkaError::Runtime(e)) => {
                assert!(e.message.starts_with("stack overflow"), "{}", e.message);
                // The innermost frame is the key function, not the outer `sort` call.
                assert_eq!(e.trace[0].loc.line, 2);
            }
            other => panic!("{other:?}"),
        }
    });
}

/// The margin: a 1 MiB stack holds twice the default limit (about 600 levels of `apply` were
/// measured in the test profile). Guards against the dispatch loop growing a large frame.
#[test]
fn native_reentry_margin_on_a_1_mib_stack() {
    use murka_lang::{RuntimeError, Value};

    fn apply(vm: &mut Vm<()>, host: &mut (), args: &[Value]) -> Result<Value, RuntimeError> {
        Ok(vm.call(host, args[0], &[])?)
    }

    on_small_stack(|| {
        let mut vm: Vm<()> = Vm::new(VmConfig {
            max_native_depth: 400,
            ..VmConfig::default()
        });
        vm.set_output(Box::new(BufferSink::new()));
        vm.register_native("apply", 1, Some(1), apply);
        match vm.run_source(&mut (), "t.murka", "func g() return apply(g) end\ng()") {
            Err(MurkaError::Runtime(e)) => assert!(e.message.starts_with("stack overflow")),
            other => panic!("{other:?}"),
        }
        // `sort(key)` re-enters through more Rust frames per level than `apply`.
        let src = "func k(x)\n  [3, 1, 2].sort(k)\n  return x\nend\n[2, 1].sort(k)";
        match vm.run_source(&mut (), "s.murka", src) {
            Err(MurkaError::Runtime(e)) => assert!(e.message.starts_with("stack overflow")),
            other => panic!("{other:?}"),
        }
    });
}

/// `examples/calculator.murka` with scripted input: every operator, bad input, division by
/// zero and quitting on an empty line.
#[test]
fn calculator_example_runs() {
    use murka_lang::LineInput;

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/calculator.murka"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.set_input(Box::new(LineInput::new([
        "12", "+", "30", "7", "//", "2", "2", "**", "100", "1", "/", "0", "abc", "5", "%", "3",
        "10", "?", "-", "2.5", "",
    ])));
    vm.run_source(&mut (), "calculator.murka", &text).unwrap();
    let printed = out.contents();
    for line in [
        "12 + 30 = 42",
        "7 // 2 = 3",
        "2 ** 100 = 1.2676506002282294e30",
        "error: cannot divide by zero",
        "'abc' is not a number, try again",
        "5 % 3 = 2",
        "unknown operator '?'",
        "10 - 2.5 = 7.5",
        "bye (5 results)",
    ] {
        assert!(printed.contains(line), "missing {line:?} in:\n{printed}");
    }
}
