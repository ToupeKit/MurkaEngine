//! Tester M3: script timeout in awkward places (inside finally, constructors, native
//! re-entry, deep recursion), and VM state after a timeout. Tiny deadlines only.

use std::time::{Duration, Instant};

use murka_lang::{BufferSink, GcConfig, MurkaError, Vm, VmConfig};

fn configs() -> Vec<VmConfig> {
    let mk = |stress| VmConfig {
        script_timeout: Some(Duration::from_millis(20)),
        timeout_check_interval: 64,
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    };
    vec![mk(false), mk(true)]
}

fn run_timeout(src: &str) -> (Vm<()>, BufferSink, murka_lang::ScriptError) {
    let mut result = None;
    for config in configs() {
        let mut vm: Vm<()> = Vm::new(config);
        let out = BufferSink::new();
        vm.set_output(Box::new(out.clone()));
        let start = Instant::now();
        let r = vm.run_source(&mut (), "t.murka", src);
        assert!(start.elapsed() < Duration::from_secs(10));
        match r {
            Err(MurkaError::Runtime(e)) => {
                assert!(!e.catchable, "{}", e.message);
                assert!(e.message.starts_with("script timeout"), "{}", e.message);
                assert_eq!(out.contents(), "", "no catch/finally may run");
                result = Some((vm, out, e));
            }
            other => panic!("expected timeout, got {other:?} for\n{src}"),
        }
    }
    result.unwrap()
}

fn follow_up_works(vm: &mut Vm<()>, out: &BufferSink) {
    // The VM must be reusable and its depth counters reset.
    let src = "func s(n)\n    if n == 0 then return 0 end\n    return 1 + s(n - 1)\nend\n\
               print(s(900))\ntry\n    s(5000)\ncatch e\n    print(\"overflow\")\nend\n\
               print([3, 1, 2].sort())\n";
    vm.run_source(&mut (), "after.murka", src).unwrap();
    assert!(
        out.contents().starts_with("900\noverflow\n"),
        "{}",
        out.contents()
    );
}

#[test]
fn timeout_inside_finally_while_unwinding_an_error() {
    let src = "try\n    try\n        throw \"x\"\n    finally\n        while true do end\n    end\n\
               catch e\n    print(\"c\")\nfinally\n    print(\"f\")\nend\n";
    let (mut vm, out, _) = run_timeout(src);
    follow_up_works(&mut vm, &out);
}

#[test]
fn timeout_inside_finally_while_returning() {
    let src = "func f()\n    try\n        return 1\n    finally\n        while true do end\n    end\nend\n\
               try\n    f()\ncatch e\n    print(\"c\")\nend\n";
    run_timeout(src);
}

#[test]
fn timeout_in_field_initializer_and_init() {
    let src = "func spin()\n    while true do end\nend\nclass A\n    x = spin()\nend\n\
               try\n    A()\ncatch e\n    print(\"c\")\nfinally\n    print(\"f\")\nend\n";
    let (mut vm, out, e) = run_timeout(src);
    assert!(e.trace.len() >= 2);
    follow_up_works(&mut vm, &out);
    let src = "class B\n    func init()\n        while true do end\n    end\nend\n\
               try\n    B()\ncatch e\n    print(\"c\")\nend\n";
    run_timeout(src);
    let src = "class B\n    func init()\n        while true do end\n    end\nend\n\
               class C extends B\n    func init()\n        super.init()\n    end\nend\n\
               try\n    C()\ncatch e\n    print(\"c\")\nend\n";
    run_timeout(src);
}

#[test]
fn timeout_in_to_string_called_from_native() {
    let src = "class S\n    func to_string()\n        while true do end\n    end\nend\n\
               try\n    print(S())\ncatch e\n    print(\"c\")\nfinally\n    print(\"f\")\nend\n";
    run_timeout(src);
    let src = "class S\n    func to_string()\n        while true do end\n    end\nend\n\
               try\n    x = f\"{S()}\"\ncatch e\n    print(\"c\")\nfinally\n    print(\"f\")\nend\n";
    run_timeout(src);
}

#[test]
fn timeout_in_deep_recursion_resets_depth() {
    let src = "func d(n)\n    if n == 0 then\n        while true do end\n    end\n    try\n        d(n - 1)\n    \
               finally\n        print(\"f\")\n    end\nend\nd(800)\n";
    let (mut vm, out, e) = run_timeout(src);
    assert!(
        e.trace.len() > 700,
        "trace keeps every frame: {}",
        e.trace.len()
    );
    follow_up_works(&mut vm, &out);
}

#[test]
fn timeout_in_sort_key_inside_nested_native_reentry() {
    let src = "func k(x)\n    return [2, 1].sort(func(y)\n        while true do end\n    end)\nend\n\
               try\n    [1, 2].sort(k)\ncatch e\n    print(\"c\")\nfinally\n    print(\"f\")\nend\n";
    let (mut vm, out, _) = run_timeout(src);
    follow_up_works(&mut vm, &out);
}

#[test]
fn timeout_in_catch_block_and_after_catching_overflow() {
    let src = "try\n    throw 1\ncatch e\n    while true do end\nfinally\n    print(\"f\")\nend\n";
    run_timeout(src);
    let src = "func f()\n    f()\nend\nwhile true do\n    try\n        f()\n    catch e\n    finally\n        x = 1\n    end\nend\n";
    run_timeout(src);
}

#[test]
fn timeout_from_host_call_then_host_calls_again() {
    let mut vm: Vm<()> = Vm::new(configs().remove(0));
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let m = vm
        .run_source(
            &mut (),
            "h.murka",
            "func spin()\n    try\n        while true do end\n    catch e\n        print(\"c\")\n    end\nend\n\
             func ok()\n    return 7\nend\n",
        )
        .unwrap();
    let spin = vm.module_var(m, "spin").unwrap();
    let ok = vm.module_var(m, "ok").unwrap();
    let e = vm.call(&mut (), spin, &[]).unwrap_err();
    assert!(!e.catchable);
    for _ in 0..3 {
        assert!(matches!(
            vm.call(&mut (), ok, &[]).unwrap(),
            murka_lang::Value::Int(7)
        ));
    }
    assert!(vm.call(&mut (), spin, &[]).is_err());
    assert_eq!(out.contents(), "");
}
