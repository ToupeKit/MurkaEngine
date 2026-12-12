//! Tester's adversarial tests for M4.6 fibers (`docs/murkapl.md` §21.4).

use std::time::Duration;

use murka_lang::{
    BufferSink, FiberId, FiberOwner, FiberResult, GcConfig, MemoryLoader, RuntimeError, Value, Vm,
    VmConfig, WaitRequest,
};

#[derive(Default)]
struct Host {
    _unused: u8,
}

fn native_cancel_owner_self(
    vm: &mut Vm<Host>,
    _: &mut Host,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let Value::Int(o) = args[0] else {
        return Err(RuntimeError::new("int"));
    };
    Ok(Value::Int(vm.cancel_fibers_of(FiberOwner(o as u64)) as i64))
}

fn mk(stress: bool) -> (Vm<Host>, Host, BufferSink) {
    let mut vm: Vm<Host> = Vm::new(VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    });
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.register_native("cancelOwner", 1, Some(1), native_cancel_owner_self);
    (vm, Host::default(), out)
}

/// Resume until done; returns (finished fibers, failed messages).
fn run_all(vm: &mut Vm<Host>, host: &mut Host, ids: Vec<FiberId>) -> Vec<String> {
    let mut errs = Vec::new();
    let mut live = ids;
    while !live.is_empty() {
        let mut next = Vec::new();
        for id in live {
            if !vm.fiber_exists(id) {
                continue;
            }
            match vm.resume(host, id) {
                FiberResult::Suspended(_) => next.push(id),
                FiberResult::Failed(e) => errs.push(e.message),
                _ => {}
            }
        }
        vm.collect_garbage_if_needed();
        live = next;
    }
    errs
}

fn src_fiber(vm: &mut Vm<Host>, src: &str, owner: u64) -> FiberId {
    match vm.spawn_source("main.murka", src, FiberOwner(owner)) {
        Ok((_, id)) => id,
        Err(e) => panic!("{}", e.render(vm.sources())),
    }
}

#[test]
fn ten_thousand_fibers_with_gc() {
    for stress in [false, true] {
        let n = if stress { 300 } else { 10_000 };
        let (mut vm, mut host, out) = mk(stress);
        let m = vm
            .run_source(
                &mut host,
                "lib.murka",
                "func w(i)\n    var t = [i, \"s\" + str(i)]\n    wait\n    t.push(i)\n    wait(0.1)\n    return t\nend\n",
            )
            .unwrap();
        let f = vm.module_var(m, "w").unwrap();
        let ids: Vec<_> = (0..n)
            .map(|i| vm.spawn_call(f, &[Value::Int(i)], FiberOwner(i as u64 % 7)))
            .collect();
        assert_eq!(vm.fiber_count(), n as usize);
        // Interleave resumes with collections.
        let mut live = ids.clone();
        let mut rounds = 0;
        while !live.is_empty() {
            let mut next = vec![];
            for id in live {
                match vm.resume(&mut host, id) {
                    FiberResult::Suspended(_) => next.push(id),
                    FiberResult::Finished(_) => {}
                    other => panic!("{other:?}"),
                }
            }
            vm.collect_garbage();
            live = next;
            rounds += 1;
        }
        assert_eq!(rounds, 3);
        assert_eq!(vm.fiber_count(), 0);
        assert_eq!(out.contents(), "");
    }
}

#[test]
fn resume_dead_fibers_does_not_panic() {
    let (mut vm, mut host, _) = mk(false);
    let id = src_fiber(&mut vm, "wait\nthrow \"x\"\n", 0);
    assert!(matches!(
        vm.resume(&mut host, id),
        FiberResult::Suspended(_)
    ));
    assert!(matches!(vm.resume(&mut host, id), FiberResult::Failed(_)));
    assert!(matches!(vm.resume(&mut host, id), FiberResult::Failed(_)));
    assert!(!vm.cancel_fiber(id));
    let id = src_fiber(&mut vm, "x = 1\n", 0);
    assert!(matches!(vm.resume(&mut host, id), FiberResult::Finished(_)));
    assert!(matches!(vm.resume(&mut host, id), FiberResult::Failed(_)));
    // cancel a never-started fiber
    let id = src_fiber(&mut vm, "print(1)\n", 0);
    assert!(vm.cancel_fiber(id));
    assert!(!vm.fiber_exists(id));
    assert!(matches!(vm.resume(&mut host, id), FiberResult::Failed(_)));
    assert_eq!(vm.fiber_count(), 0);
}

#[test]
fn cancel_owner_from_inside_own_fiber() {
    for stress in [false, true] {
        let (mut vm, mut host, out) = mk(stress);
        let a = src_fiber(
            &mut vm,
            "try\n    wait\n    print(\"a1\")\n    print(cancelOwner(1))\n    print(\"a2\")\n    wait\n    print(\"a3\")\nfinally\n    print(\"fin\")\nend\n",
            1,
        );
        let b = src_fiber(&mut vm, "wait\nwait\nprint(\"b\")\n", 1);
        let c = src_fiber(&mut vm, "wait\nwait\nprint(\"c\")\n", 2);
        let errs = run_all(&mut vm, &mut host, vec![a, b, c]);
        assert!(errs.is_empty(), "{errs:?}");
        // a cancels itself and b; a stops at its next wait; no finally runs.
        assert_eq!(out.contents(), "a1\n2\na2\nc\n");
        assert_eq!(vm.fiber_count(), 0);
    }
}

#[test]
fn cancel_during_finally_and_shared_upvalue() {
    for stress in [false, true] {
        let (mut vm, mut host, out) = mk(stress);
        let m = vm
            .run_source(
                &mut host,
                "lib.murka",
                "var shared = nil\nfunc a()\n    var n = 10\n    shared = func()\n        n = n + 1\n        return n\n    end\n    while true do\n        wait\n        n = n + 100\n    end\nend\n",
            )
            .unwrap();
        let fa = vm.module_var(m, "a").unwrap();
        let id = vm.spawn_call(fa, &[], FiberOwner(1));
        assert!(matches!(
            vm.resume(&mut host, id),
            FiberResult::Suspended(_)
        ));
        let shared = vm.module_var(m, "shared").unwrap();
        let r = vm.call(&mut host, shared, &[]).unwrap();
        assert!(vm.values_equal(r, Value::Int(11)));
        assert!(matches!(
            vm.resume(&mut host, id),
            FiberResult::Suspended(_)
        ));
        let r = vm.call(&mut host, shared, &[]).unwrap();
        assert!(vm.values_equal(r, Value::Int(112)));
        assert!(vm.cancel_fiber(id));
        vm.collect_garbage();
        let r = vm.call(&mut host, shared, &[]).unwrap();
        assert!(vm.values_equal(r, Value::Int(113)));
        assert_eq!(out.contents(), "");
    }
}

#[test]
fn wait_in_plain_call_and_without_wait() {
    let (mut vm, mut host, _) = mk(false);
    let m = vm.run_source(&mut host, "lib.murka", "func f()\n    wait(1)\nend\nfunc g()\n    try\n        f()\n    catch e\n        return e.message\n    end\nend\n").unwrap();
    let f = vm.module_var(m, "f").unwrap();
    let e = vm.call(&mut host, f, &[]).unwrap_err();
    assert_eq!(
        e.message,
        "wait cannot be used here: this code was not started as a fiber"
    );
    let g = vm.module_var(m, "g").unwrap();
    let r = vm
        .without_wait("no wait in update(dt)", |vm| vm.call(&mut host, g, &[]))
        .unwrap();
    assert_eq!(vm.display(r), "no wait in update(dt)");
    // inside a fiber, without_wait still must not leak after returning
    let id = vm.spawn_call(f, &[], FiberOwner(0));
    assert!(matches!(
        vm.resume(&mut host, id),
        FiberResult::Suspended(WaitRequest { .. })
    ));
    assert!(vm.cancel_fiber(id));
}

#[test]
fn imports_and_cycles_with_wait() {
    for stress in [false, true] {
        let (mut vm, mut host, out) = mk(stress);
        let mut l = MemoryLoader::new();
        l.insert("a.murka", "import \"b\"\nx = 1\nprint(\"a\")\n");
        l.insert("b.murka", "import \"a\"\nprint(\"b\")\ny = 2\n");
        l.insert("w.murka", "wait\nz = 1\n");
        l.insert(
            "main.murka",
            "print(\"m\")\nwait\nimport \"a\"\nprint(a.x)\n",
        );
        vm.set_loader(Box::new(l));
        let (_, id) = vm.spawn_module("main.murka", FiberOwner(0)).unwrap();
        let errs = run_all(&mut vm, &mut host, vec![id]);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(out.contents(), "m\nb\na\n1\n");
    }
}

#[test]
fn import_of_waiting_file_errors_cleanly() {
    let (mut vm, mut host, _) = mk(false);
    let mut l = MemoryLoader::new();
    l.insert("w.murka", "wait\nz = 1\n");
    l.insert("main.murka", "import \"w\"\nprint(\"after\")\n");
    vm.set_loader(Box::new(l));
    let (_, id) = vm.spawn_module("main.murka", FiberOwner(0)).unwrap();
    let errs = run_all(&mut vm, &mut host, vec![id]);
    // import is a statement; compile error or runtime message, but never a panic
    assert_eq!(
        errs,
        vec!["wait does not work while a file is being imported".to_owned()]
    );
}

#[test]
fn busy_loop_between_waits_times_out_but_waiting_loop_does_not() {
    let (mut vm, mut host, _) = mk(false);
    vm.set_script_timeout(Some(Duration::from_millis(100)));
    let id = src_fiber(
        &mut vm,
        "wait\nvar i = 0\nwhile true do\n    i = i + 1\nend\n",
        0,
    );
    assert!(matches!(
        vm.resume(&mut host, id),
        FiberResult::Suspended(_)
    ));
    match vm.resume(&mut host, id) {
        FiberResult::Failed(e) => {
            assert!(!e.catchable);
            assert!(e.message.starts_with("script timeout"), "{}", e.message);
        }
        o => panic!("{o:?}"),
    }
    // the VM is usable afterwards
    let id = src_fiber(&mut vm, "wait\nprint(\"ok\")\n", 0);
    assert!(run_all(&mut vm, &mut host, vec![id]).is_empty());
}

#[test]
fn wait_nan_bits_and_huge_values() {
    let (mut vm, mut host, out) = mk(false);
    let id = src_fiber(&mut vm, "wait(1e300)\nprint(\"x\")\n", 0);
    match vm.resume(&mut host, id) {
        FiberResult::Suspended(w) => assert!(w.seconds.is_finite() && w.seconds > 0.0),
        o => panic!("{o:?}"),
    }
    let id = src_fiber(
        &mut vm,
        "wait(-0.0)\nwait(1e-320)\nwait(9223372036854775807)\nprint(\"y\")\n",
        0,
    );
    for _ in 0..3 {
        match vm.resume(&mut host, id) {
            FiberResult::Suspended(w) => assert!(w.seconds >= 0.0 && w.seconds.is_finite()),
            o => panic!("{o:?}"),
        }
    }
    let _ = out;
}
