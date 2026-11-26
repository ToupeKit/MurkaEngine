//! M3: behavior that annotated scripts cannot express: the script timeout, host access to
//! classes and errors, warnings, and deep class/try use on small threads.

use std::time::{Duration, Instant};

use murka_lang::vm::CALLBACK_NAMES;
use murka_lang::{BufferSink, GcConfig, MurkaError, Severity, Value, Vm, VmConfig};

fn vm_with(config: VmConfig) -> (Vm<()>, BufferSink) {
    let mut vm: Vm<()> = Vm::new(config);
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    (vm, out)
}

fn stress_config() -> VmConfig {
    VmConfig {
        gc: GcConfig {
            stress: true,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    }
}

/// A tiny deadline and a short check interval, so the tests never wait long.
fn timeout_config(ms: u64) -> VmConfig {
    VmConfig {
        script_timeout: Some(Duration::from_millis(ms)),
        timeout_check_interval: 64,
        ..VmConfig::default()
    }
}

fn runtime_error(r: Result<Value, MurkaError>) -> murka_lang::ScriptError {
    match r {
        Err(MurkaError::Runtime(e)) => e,
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

#[test]
fn timeout_stops_an_endless_loop_and_skips_catch_and_finally() {
    let (mut vm, out) = vm_with(timeout_config(20));
    let start = Instant::now();
    let src = "try\n    while true do\n        try\n            x = 1\n        catch e\n            \
               print(\"inner catch\")\n        end\n    end\ncatch e\n    print(\"caught\")\n\
               finally\n    print(\"finally\")\nend\n";
    let e = runtime_error(vm.run_source(&mut (), "loop.murka", src));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!e.catchable);
    assert!(e.error_value.is_nil());
    assert_eq!(
        e.message,
        "script timeout (a script call ran longer than 20 ms)"
    );
    assert_eq!(e.trace[0].function, "<module>");
    assert_eq!(out.contents(), "", "no catch or finally block ran");
    // The deadline belongs to one top-level call: the VM keeps working.
    vm.run_source(&mut (), "ok.murka", "print(\"next call\")")
        .unwrap();
    assert_eq!(out.contents(), "next call\n");
}

#[test]
fn timeout_passes_through_native_reentry_and_recursion() {
    let (mut vm, out) = vm_with(timeout_config(20));
    // The endless loop runs inside a sort key function, inside a try of the outer script.
    let src = "func spin(x)\n    while true do end\nend\ntry\n    [2, 1].sort(spin)\ncatch e\n    \
               print(\"caught\")\nend\n";
    let e = runtime_error(vm.run_source(&mut (), "sort.murka", src));
    assert!(!e.catchable);
    let functions: Vec<&str> = e.trace.iter().map(|t| t.function.as_str()).collect();
    assert_eq!(functions, vec!["spin", "<module>"]);
    // Endless recursion that keeps catching its stack overflow is stopped too.
    let src = "func f()\n    try\n        f()\n    catch e\n    end\n    f()\nend\nf()\n";
    let e = runtime_error(vm.run_source(&mut (), "rec.murka", src));
    assert!(!e.catchable, "{}", e.message);
    assert_eq!(out.contents(), "");
}

#[test]
fn timeout_can_be_changed_by_the_host() {
    let busy = "n = 0\nwhile n < 200000 do n += 1 end\nprint(n)\n";
    let (mut vm, out) = vm_with(VmConfig {
        timeout_check_interval: 1,
        ..VmConfig::default()
    });
    // No timeout configured: the check costs nothing and never fires.
    vm.run_source(&mut (), "a.murka", busy).unwrap();
    vm.set_script_timeout(Some(Duration::ZERO));
    let e = runtime_error(vm.run_source(&mut (), "b.murka", busy));
    assert!(!e.catchable);
    vm.set_script_timeout(None);
    vm.run_source(&mut (), "c.murka", busy).unwrap();
    assert_eq!(out.contents(), "200000\n200000\n");
}

#[test]
fn host_calls_methods_and_reads_errors() {
    for config in [VmConfig::default(), stress_config()] {
        let (mut vm, out) = vm_with(config);
        let m = vm
            .run_source(
                &mut (),
                "game.murka",
                "class Base\n    func ready() end\n    func update(dt) end\nend\n\
                 class Player extends Base\n    hp = 3\n    func draw() print(\"draw\", self.hp) end\n    \
                 func hurt(n)\n        self.hp -= n\n        if self.hp < 0 then throw Error(\"dead\", self.hp) end\n        \
                 return self.hp\n    end\nend\np = Player()\n",
            )
            .unwrap();
        let player_class = vm.module_var(m, "Player").unwrap();
        let base_class = vm.module_var(m, "Base").unwrap();
        let bit = |name: &str| 1u32 << CALLBACK_NAMES.iter().position(|n| *n == name).unwrap();
        assert_eq!(
            vm.class_callback_mask(player_class),
            Some(bit("ready") | bit("update") | bit("draw"))
        );
        assert_eq!(
            vm.class_callback_mask(base_class),
            Some(bit("ready") | bit("update"))
        );
        assert_eq!(vm.class_callback_mask(Value::Int(1)), None);

        let p = vm.module_var(m, "p").unwrap();
        let h = vm.root(p);
        vm.call_method(&mut (), p, "draw", &[]).unwrap();
        let r = vm
            .call_method(&mut (), p, "hurt", &[Value::Int(2)])
            .unwrap();
        assert!(matches!(r, Value::Int(1)));
        vm.collect_garbage();
        assert!(matches!(vm.instance_field(p, "hp"), Some(Value::Int(1))));
        let e = vm
            .call_method(&mut (), p, "hurt", &[Value::Int(5)])
            .unwrap_err();
        assert!(e.catchable);
        assert_eq!(e.message, "dead");
        assert_eq!(vm.error_message(e.error_value), "dead");
        assert!(matches!(
            vm.instance_field(e.error_value, "value"),
            Some(Value::Int(-4))
        ));
        assert_eq!(vm.type_name(e.error_value), "Error");
        assert_eq!(e.trace[0].function, "Player.hurt");
        let e = vm.call_method(&mut (), p, "jump", &[]).unwrap_err();
        assert_eq!(e.message, "Player has no method 'jump'");
        // A class is called like a function to construct an instance.
        let q = vm.call(&mut (), player_class, &[]).unwrap();
        assert_eq!(vm.type_name(q), "Player");
        assert!(matches!(vm.instance_field(q, "hp"), Some(Value::Int(3))));
        vm.unroot(h);
        assert_eq!(out.contents(), "draw 3\n");
    }
}

#[test]
fn warnings_are_collected_and_do_not_stop_the_module() {
    let (mut vm, out) = vm_with(VmConfig::default());
    vm.run_source(
        &mut (),
        "w.murka",
        "class Player\n    health = 1\n    func hurt()\n        self.helth -= 1\n        self.health = 0\n    \
         end\nend\nprint(\"ran\")\n",
    )
    .unwrap();
    assert_eq!(out.contents(), "ran\n");
    let warnings = vm.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].severity, Severity::Warning);
    assert_eq!(warnings[0].loc.line, 4);
    assert_eq!(
        warnings[0].message,
        "Player has no field 'helth' (did you mean 'health'?)"
    );
    assert!(vm.take_warnings().is_empty());
    // A parent from elsewhere (here: Error) makes the field set unknown: no warning.
    vm.run_source(
        &mut (),
        "x.murka",
        "class E extends Error\n    func f() self.anything = 1 end\nend\n",
    )
    .unwrap();
    assert!(vm.take_warnings().is_empty());
}

/// Deep recursion through constructors, methods and active `try` blocks, with an error at
/// the bottom, must fit a 1 MiB thread (no Rust recursion per script frame).
#[test]
fn deep_constructors_and_handlers_on_a_small_stack() {
    for config in [VmConfig::default(), stress_config()] {
        let handle = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                let (mut vm, out) = vm_with(config);
                let src = "class Chain\n    next = nil\n    depth = 0\n    func init(d)\n        self.depth = d\n        \
                           if d > 0 then self.next = Chain(d - 1) end\n    end\nend\nc = Chain(300)\n\
                           print(c.next.next.depth)\nfunc dive(n)\n    try\n        if n == 0 then throw \"bottom\" end\n        \
                           return dive(n - 1)\n    finally\n        n = n\n    end\nend\ntry\n    dive(300)\ncatch e\n    \
                           print(e.message, len(e.trace))\nend\n";
                let r = vm.run_source(&mut (), "deep.murka", src);
                (format!("{r:?}"), out.contents())
            })
            .unwrap();
        let (r, out) = handle.join().expect("thread overflowed its 1 MiB stack");
        assert!(r.starts_with("Ok"), "{r}");
        assert_eq!(out, "298\nbottom 302\n");
    }
}

/// A script error stays an `Error` object while it travels through a native and back: the
/// host sees the original class and message.
#[test]
fn error_objects_survive_native_reentry_from_the_host() {
    let (mut vm, _) = vm_with(stress_config());
    let m = vm
        .run_source(
            &mut (),
            "t.murka",
            "class KeyError extends Error end\nfunc bad(x) throw KeyError(\"nope\") end\n\
             func run() [1, 2].sort(bad) end\n",
        )
        .unwrap();
    let run = vm.module_var(m, "run").unwrap();
    let e = vm.call(&mut (), run, &[]).unwrap_err();
    assert_eq!(e.message, "KeyError: nope");
    assert_eq!(vm.type_name(e.error_value), "KeyError");
    let functions: Vec<&str> = e.trace.iter().map(|t| t.function.as_str()).collect();
    assert_eq!(functions, vec!["bad", "run"]);
}

#[test]
fn builtin_hiding_a_script_member_warns_at_the_use_site() {
    let (mut vm, out) = vm_with(VmConfig::default());
    vm.run_source(
        &mut (),
        "q.murka",
        "class Q\n    func wait(x) return x end\n    func go()\n        print(type(1), self.wait(2))\n    end\nend\n\
         class R\n    func wait(x) return x end\n    func go() print(wait(3)) end\nend\nQ().go()\n",
    )
    .unwrap();
    assert_eq!(out.contents(), "int 2\n");
    let warnings = vm.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].loc.line, 9);
    assert_eq!(
        warnings[0].message,
        "'wait' here is the built-in wait, not the method R.wait: write self.wait to use the method"
    );
}

#[test]
fn math_function_without_math_prefix_hints_at_math() {
    // A beginner writes `round(x)`: the hint names the module (M5 part B, item 7).
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    for (src, hint) in [
        (
            "print(round(2.5))",
            "undefined name 'round' (did you mean math.round?)",
        ),
        (
            "var r = sqrt(4)",
            "undefined name 'sqrt' (did you mean math.sqrt?)",
        ),
        ("var p = pi", "undefined name 'pi' (did you mean math.pi?)"),
    ] {
        match vm.run_source(&mut (), "t", src) {
            Err(murka_lang::MurkaError::Compile(d)) => assert_eq!(d[0].message, hint, "{src}"),
            other => panic!("{src}: expected a compile error, got {other:?}"),
        }
    }
    // A name of the program wins, and `math.round` itself works.
    let out = murka_lang::BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.run_source(
        &mut (),
        "u",
        "func round(x)\n    return 7\nend\nprint(round(1), math.round(2.6))",
    )
    .unwrap();
    assert_eq!(out.contents(), "7 3\n");
}
