//! M2 tester: behavior that annotated scripts cannot express (host API, VM reuse after errors,
//! limits on small threads, GC bookkeeping, determinism of the seed).

use murka_lang::{BufferSink, GcConfig, LineInput, MurkaError, Value, Vm, VmConfig};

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

/// A closure that escaped (through a host-owned list) from a module that then failed with a
/// runtime error must still work: its upvalues have to be closed while unwinding.
#[test]
fn escaped_closure_survives_runtime_error_in_creator() {
    for config in [VmConfig::default(), stress_config()] {
        let (mut vm, out) = vm_with(config);
        let shared = vm.new_list(Vec::new());
        vm.set_prelude("shared", shared);
        let r = vm.run_source(
            &mut (),
            "a.murka",
            "func make()\n    n = 10\n    shared.push(func() n += 1; return n end)\n    \
             shared.push(func() return n end)\n    return nil + 1\nend\nmake()\n",
        );
        assert!(matches!(r, Err(MurkaError::Runtime(_))), "{r:?}");
        let items: Vec<Value> = vm.list_items(shared).unwrap().to_vec();
        assert_eq!(items.len(), 2);
        let a = vm.call(&mut (), items[0], &[]).unwrap();
        let b = vm.call(&mut (), items[0], &[]).unwrap();
        let c = vm.call(&mut (), items[1], &[]).unwrap();
        assert_eq!(
            (vm.display(a), vm.display(b), vm.display(c)),
            ("11".into(), "12".into(), "12".into())
        );
        // The VM stays usable and its stack is clean: a second module runs normally.
        let r = vm.run_source(&mut (), "b.murka", "print(\"ok\", len(shared))\n");
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(out.contents(), "ok 2\n");
    }
}

/// Same for an error that unwinds out of a `for` loop body holding a captured loop variable.
#[test]
fn escaped_loop_variable_closure_survives_error() {
    for config in [VmConfig::default(), stress_config()] {
        let (mut vm, _out) = vm_with(config);
        let shared = vm.new_list(Vec::new());
        vm.set_prelude("shared", shared);
        let r = vm.run_source(
            &mut (),
            "a.murka",
            "for i in range(5) do\n    shared.push(func() return i end)\n    if i == 2 then y = nil.x end\nend\n",
        );
        assert!(matches!(r, Err(MurkaError::Runtime(_))), "{r:?}");
        let items: Vec<Value> = vm.list_items(shared).unwrap().to_vec();
        assert_eq!(items.len(), 3);
        for (k, f) in items.iter().enumerate() {
            let v = vm.call(&mut (), *f, &[]).unwrap();
            assert_eq!(vm.display(v), k.to_string());
        }
    }
}

const NESTED_SORT: &str = "depth = 0\nfunc key(x)\n    depth += 1\n    return [x, 2, 1].sort(key)\nend\n\
                           [2, 1].sort(key)\n";

fn overflow_message(config: VmConfig) -> String {
    let (mut vm, _) = vm_with(config);
    match vm.run_source(&mut (), "t.murka", NESTED_SORT) {
        Err(MurkaError::Runtime(e)) => e.message,
        other => panic!("expected runtime error, got {other:?}"),
    }
}

#[test]
fn native_depth_limit_is_configurable() {
    let config = VmConfig {
        max_native_depth: 5,
        ..VmConfig::default()
    };
    assert_eq!(
        overflow_message(config),
        "stack overflow (more than 5 nested calls through native functions)"
    );
    assert_eq!(
        overflow_message(VmConfig::default()),
        "stack overflow (more than 200 nested calls through native functions)"
    );
}

/// §25: 200 nested native re-entries must fit a 1 MiB thread (also in an unoptimized-ish
/// test profile), including with GC stress and with recursion of script frames in between.
#[test]
fn native_depth_limit_fits_one_mebibyte_thread() {
    for config in [VmConfig::default(), stress_config()] {
        let handle = std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || overflow_message(config))
            .unwrap();
        let msg = handle.join().expect("thread overflowed its 1 MiB stack");
        assert!(msg.starts_with("stack overflow"), "{msg}");
    }
}

/// Re-entry through sort inside deep script recursion: both limits interplay without a
/// crash on a 1 MiB thread.
#[test]
fn mixed_script_and_native_recursion_on_small_stack() {
    let src = "func f(n)\n    if n == 0 then return 0 end\n    r = 0\n    [n].sort(func(x) \
               r = f(n - 1); return x end)\n    return r + 1\nend\nprint(f(150))\nprint(f(400))\n";
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let (mut vm, out) = vm_with(VmConfig::default());
            let r = vm.run_source(&mut (), "t.murka", src);
            (format!("{r:?}"), out.contents())
        })
        .unwrap();
    let (r, out) = handle.join().expect("thread overflowed its 1 MiB stack");
    assert!(r.contains("Runtime"), "{r}");
    assert_eq!(out, "150\n");
}

#[test]
fn seed_config_makes_random_deterministic() {
    let src = "print(random.int(0, 1000000), random.float(), random.choice([1, 2, 3, 4, 5]))\n";
    let run = |seed: Option<u64>| {
        let (mut vm, out) = vm_with(VmConfig {
            random_seed: seed,
            ..VmConfig::default()
        });
        vm.run_source(&mut (), "t.murka", src).unwrap();
        out.contents()
    };
    assert_eq!(run(Some(7)), run(Some(7)));
    assert_ne!(run(Some(7)), run(Some(8)));
}

/// `random.seed(n)` inside a script must override the config seed and be repeatable.
#[test]
fn script_seed_overrides_config_seed() {
    let src = "random.seed(99)\nprint(random.int(0, 1000000))\n";
    let run = |seed: Option<u64>| {
        let (mut vm, out) = vm_with(VmConfig {
            random_seed: seed,
            ..VmConfig::default()
        });
        vm.run_source(&mut (), "t.murka", src).unwrap();
        out.contents()
    };
    assert_eq!(run(Some(1)), run(Some(2)));
    assert_eq!(run(None), run(Some(3)));
}

/// Unseeded VMs started at the same moment still must not panic and must return in range.
#[test]
fn unseeded_random_stays_in_range() {
    let (mut vm, out) = vm_with(VmConfig::default());
    vm.run_source(
        &mut (),
        "t.murka",
        "ok = true\nfor i in range(2000) do\n    v = random.int(-3, 3)\n    f = random.float()\n    \
         if v < -3 or v > 3 or f < 0 or f >= 1 then ok = false end\nend\nprint(ok)\n",
    )
    .unwrap();
    assert_eq!(out.contents(), "true\n");
}

/// Strings built at run time and dropped must be reclaimed (the intern table is weak) and the
/// heap must not grow without bound in a long loop.
#[test]
fn garbage_is_reclaimed_and_heap_stays_bounded() {
    let (mut vm, _out) = vm_with(VmConfig::default());
    vm.run_source(
        &mut (),
        "t.murka",
        "keep = {}\nfor i in range(200000) do\n    s = \"tmp\" + str(i)\n    l = [s, {k: s}]\n    \
         if i % 50000 == 0 then keep[s] = l end\nend\n",
    )
    .unwrap();
    vm.collect_garbage();
    let stats = vm.heap_stats();
    assert!(stats.collections > 0);
    assert!(
        stats.live_objects < 2000,
        "heap kept {} objects alive",
        stats.live_objects
    );
}

/// Interned strings that were dropped and collected must still compare/lookup correctly when
/// recreated afterwards (weak table must not keep dangling entries).
#[test]
fn recreated_strings_after_collection_still_match() {
    let (mut vm, out) = vm_with(stress_config());
    vm.run_source(
        &mut (),
        "t.murka",
        "m = {}\nfor round in range(5) do\n    for i in range(40) do\n        k = \"key\" + str(i)\n        \
         if round == 0 then m[k] = i end\n        if m[k] != i then print(\"BAD\", round, i) end\n    end\n    \
         k = nil\nend\nprint(len(m))\n",
    )
    .unwrap();
    vm.collect_garbage();
    vm.collect_garbage();
    assert_eq!(out.contents(), "40\n");
}

#[test]
fn input_without_source_is_nil_and_with_source_strips_endings() {
    let (mut vm, out) = vm_with(VmConfig::default());
    vm.run_source(&mut (), "t.murka", "print(input(\"p\"))\n")
        .unwrap();
    assert_eq!(out.contents(), "pnil\n");

    let (mut vm, out) = vm_with(VmConfig::default());
    vm.set_input(Box::new(LineInput::new([
        "a\r\n", "b\n", "c\r\r\n", "d\r", "",
    ])));
    vm.run_source(
        &mut (),
        "t.murka",
        "for i in range(7) do\n    s = input()\n    print(s == nil, s == nil or len(s))\nend\n",
    )
    .unwrap();
    // "c\r\r\n" keeps one \r; "d\r" (no \n) keeps its \r; "" is an empty line; then EOF.
    assert_eq!(
        out.contents(),
        "false 1\nfalse 1\nfalse 2\nfalse 2\nfalse 0\ntrue true\ntrue true\n"
    );
}

/// 1e6 iterations of list push and map set: a sanity check on speed, not a benchmark. Only a
/// very generous bound so that it never flakes (timings are reported by the tester).
#[test]
fn million_pushes_and_sets_finish() {
    let (mut vm, out) = vm_with(VmConfig::default());
    let start = std::time::Instant::now();
    vm.run_source(
        &mut (),
        "t.murka",
        "l = []\nm = {}\nfor i in range(1000000) do\n    l.push(i)\n    m[i] = i\nend\n\
         print(len(l), len(m))\n",
    )
    .unwrap();
    assert_eq!(out.contents(), "1000000 1000000\n");
    eprintln!("1e6 push+set: {:?}", start.elapsed());
    assert!(start.elapsed().as_secs() < 60);
}
