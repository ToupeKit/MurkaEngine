//! M4.6: fibers and `wait` (`docs/murkapl.md` §21.4): the host API (spawn, resume, cancel,
//! owners), suspension rules, the per-resume timeout and GC with suspended fibers. A tiny
//! scheduler with a virtual clock drives the fibers.

use std::time::Duration;

use murka_lang::{
    BufferSink, FiberId, FiberOwner, FiberResult, GcConfig, HandlerEvent, MemoryLoader, MurkaError,
    RuntimeError, ScriptError, Value, Vm, VmConfig, WaitRequest,
};

#[derive(Default)]
struct Host {
    /// Virtual time in seconds.
    now: f64,
    /// (wake-up time, order, fiber).
    queue: Vec<(f64, u64, FiberId)>,
    order: u64,
    /// A fiber for the test natives to act on.
    target: Option<FiberId>,
    /// What the test natives saw.
    seen: Vec<String>,
}

impl Host {
    fn schedule(&mut self, fiber: FiberId, at: f64) {
        self.order += 1;
        self.queue.push((at, self.order, fiber));
    }

    fn next(&mut self) -> Option<FiberId> {
        let i = (0..self.queue.len()).min_by(|&a, &b| {
            let (x, y) = (&self.queue[a], &self.queue[b]);
            x.0.total_cmp(&y.0).then(x.1.cmp(&y.1))
        })?;
        let (at, _, fiber) = self.queue.swap_remove(i);
        self.now = self.now.max(at);
        Some(fiber)
    }
}

/// Resumes every scheduled fiber in wake-up order until none is left; a wait of 0 waits one
/// virtual frame (1/60 s). Returns the errors of failed fibers.
fn drive(vm: &mut Vm<Host>, host: &mut Host) -> Vec<ScriptError> {
    let mut errors = Vec::new();
    while let Some(fiber) = host.next() {
        if !vm.fiber_exists(fiber) {
            continue;
        }
        match vm.resume(host, fiber) {
            FiberResult::Suspended(WaitRequest { seconds }) => {
                let at = host.now + seconds.max(1.0 / 60.0);
                host.schedule(fiber, at);
            }
            FiberResult::Failed(e) => errors.push(e),
            FiberResult::Finished(_) | FiberResult::Cancelled => {}
        }
        vm.collect_garbage_if_needed();
    }
    errors
}

fn native_now(_: &mut Vm<Host>, host: &mut Host, _: &[Value]) -> Result<Value, RuntimeError> {
    Ok(Value::Float(host.now))
}

/// `cancelTarget()`: cancels `host.target` (the fiber that calls it, in the tests).
fn native_cancel_target(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: &[Value],
) -> Result<Value, RuntimeError> {
    let target = host.target.ok_or_else(|| RuntimeError::new("no target"))?;
    let me = vm.current_fiber();
    host.seen
        .push(format!("current is target: {}", me == Some(target)));
    Ok(Value::Bool(vm.cancel_fiber(target)))
}

/// `resumeTarget()`: tries to resume `host.target` from inside a script.
fn native_resume_target(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: &[Value],
) -> Result<Value, RuntimeError> {
    let target = host.target.ok_or_else(|| RuntimeError::new("no target"))?;
    match vm.resume(host, target) {
        FiberResult::Failed(e) => host.seen.push(e.message),
        other => host.seen.push(format!("{other:?}")),
    }
    Ok(Value::Nil)
}

/// `startNested(f, arg)`: spawns `f(arg)` and runs it at once with `Vm::resume_nested` (as
/// the engine runs `ready()` inside `create.class`); a fiber that waits is scheduled.
fn native_start_nested(
    vm: &mut Vm<Host>,
    host: &mut Host,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let id = vm.spawn_call(args[0], &args[1..], FiberOwner(7));
    match vm.resume_nested(host, id) {
        FiberResult::Suspended(WaitRequest { seconds }) => {
            host.seen.push("suspended".to_owned());
            let at = host.now + seconds.max(1.0 / 60.0);
            host.schedule(id, at);
        }
        FiberResult::Failed(e) => return Err(RuntimeError::new(e.message)),
        other => host.seen.push(format!("{other:?}")),
    }
    Ok(Value::Nil)
}

/// `resumeNestedTarget()`: `Vm::resume_nested` of `host.target` (the caller itself).
fn native_resume_nested_target(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: &[Value],
) -> Result<Value, RuntimeError> {
    let target = host.target.ok_or_else(|| RuntimeError::new("no target"))?;
    match vm.resume_nested(host, target) {
        FiberResult::Failed(e) => host.seen.push(e.message),
        other => host.seen.push(format!("{other:?}")),
    }
    Ok(Value::Nil)
}

/// `sleepMs(n)`: really sleeps, for the timeout tests.
fn native_sleep_ms(_: &mut Vm<Host>, _: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    if let Value::Int(ms) = args[0] {
        std::thread::sleep(Duration::from_millis(ms.max(0) as u64));
    }
    Ok(Value::Nil)
}

/// A host name hook that tries to suspend (only a function call may).
fn suspending_host_name(vm: &mut Vm<Host>, _: &mut Host, _: Value) -> Result<Value, RuntimeError> {
    vm.suspend(WaitRequest { seconds: 1.0 })
}

fn config(stress: bool) -> VmConfig {
    VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    }
}

fn vm_with(config: VmConfig) -> (Vm<Host>, Host, BufferSink) {
    let mut vm: Vm<Host> = Vm::new(config);
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.register_native("now", 0, Some(0), native_now);
    vm.register_native("cancelTarget", 0, Some(0), native_cancel_target);
    vm.register_native("resumeTarget", 0, Some(0), native_resume_target);
    vm.register_native("sleepMs", 1, Some(1), native_sleep_ms);
    vm.register_native("startNested", 2, Some(2), native_start_nested);
    vm.register_native(
        "resumeNestedTarget",
        0,
        Some(0),
        native_resume_nested_target,
    );
    (vm, Host::default(), out)
}

fn both(f: impl Fn(bool)) {
    f(false);
    f(true);
}

/// Loads `src` as module `main.murka` with a plain host call (no fiber).
fn load(vm: &mut Vm<Host>, host: &mut Host, src: &str) -> Value {
    match vm.run_source(host, "main.murka", src) {
        Ok(m) => m,
        Err(e) => panic!("{}", e.render(vm.sources())),
    }
}

fn var(vm: &Vm<Host>, module: Value, name: &str) -> Value {
    vm.module_var(module, name)
        .unwrap_or_else(|| panic!("no variable {name}"))
}

fn finished(r: FiberResult) -> Value {
    match r {
        FiberResult::Finished(v) => v,
        other => panic!("expected Finished, got {other:?}"),
    }
}

fn suspended(r: FiberResult) -> f64 {
    match r {
        FiberResult::Suspended(w) => w.seconds,
        other => panic!("expected Suspended, got {other:?}"),
    }
}

fn failed(r: FiberResult) -> ScriptError {
    match r {
        FiberResult::Failed(e) => e,
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn spawn_resume_until_finished() {
    both(|stress| {
        let (mut vm, mut host, out) = vm_with(config(stress));
        let m = load(
            &mut vm,
            &mut host,
            "func f(a, b)\n    print(\"start\")\n    wait(a)\n    wait\n    wait(0)\n    \
             print(\"end\")\n    return a + b\nend\n",
        );
        let f = var(&vm, m, "f");
        let id = vm.spawn_call(f, &[Value::Float(1.5), Value::Int(2)], FiberOwner(9));
        assert!(vm.fiber_exists(id));
        assert_eq!(vm.fiber_owner(id), Some(FiberOwner(9)));
        assert_eq!(vm.fiber_count(), 1);
        // Nothing runs before the first resume; the arguments are kept by the fiber.
        vm.collect_garbage();
        assert_eq!(out.contents(), "");
        assert_eq!(suspended(vm.resume(&mut host, id)), 1.5);
        assert_eq!(out.contents(), "start\n");
        vm.collect_garbage();
        assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
        assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
        let v = finished(vm.resume(&mut host, id));
        assert!(vm.values_equal(v, Value::Float(3.5)));
        assert_eq!(out.contents(), "start\nend\n");
        assert!(!vm.fiber_exists(id));
        assert_eq!(vm.fiber_owner(id), None);
        assert_eq!(vm.fiber_count(), 0);
        let e = failed(vm.resume(&mut host, id));
        assert!(e.message.contains("does not exist"), "{}", e.message);
        assert!(!vm.cancel_fiber(id));
    });
}

#[test]
fn stale_ids_do_not_reach_a_reused_slot() {
    let (mut vm, mut host, _) = vm_with(config(false));
    let m = load(
        &mut vm,
        &mut host,
        "func f()\n    wait(1)\n    return 1\nend\n",
    );
    let f = var(&vm, m, "f");
    let old = vm.spawn_call(f, &[], FiberOwner(1));
    assert!(vm.cancel_fiber(old));
    let new = vm.spawn_call(f, &[], FiberOwner(2));
    assert_ne!(old, new);
    assert!(!vm.fiber_exists(old));
    assert!(!vm.cancel_fiber(old));
    assert!(vm.fiber_exists(new));
    assert_eq!(suspended(vm.resume(&mut host, new)), 1.0);
    let v = finished(vm.resume(&mut host, new));
    assert!(vm.values_equal(v, Value::Int(1)));
}

#[test]
fn methods_handlers_and_natives_as_fiber_entries() {
    both(|stress| {
        let (mut vm, mut host, out) = vm_with(config(stress));
        vm.host_info_mut().handler_events.push(HandlerEvent {
            name: "pressed".to_owned(),
            min_filters: 1,
            max_filters: 1,
            by_class: false,
        });
        let m = load(
            &mut vm,
            &mut host,
            "class Door\n    var state = \"closed\"\n    func open(seconds)\n        \
             state = \"opening\"\n        wait(seconds)\n        state = \"open\"\n        \
             return state\n    end\n    func pressed(\"Knob\")\n        wait(2)\n        \
             print(\"door pressed\", event, state)\n    end\nend\nd = Door()\n\
             func pressed(\"Play\")\n    print(\"play\", event)\n    wait(1)\n    \
             print(\"play again\", event)\nend\n",
        );
        let door = var(&vm, m, "d");
        let id = vm.spawn_method(door, "open", &[Value::Int(3)], FiberOwner(1));
        assert_eq!(suspended(vm.resume(&mut host, id)), 3.0);
        assert_eq!(
            vm.as_str(vm.instance_field(door, "state").unwrap()),
            Some("opening")
        );
        let v = finished(vm.resume(&mut host, id));
        assert_eq!(vm.as_str(v), Some("open"));

        // A module handler, started twice: each run waits on its own.
        let handlers = vm.module_handlers(m);
        assert_eq!(handlers.len(), 1);
        let first = vm.intern("tap1");
        let second = vm.intern("tap2");
        let a = vm
            .spawn_handler(&handlers[0], None, first, FiberOwner(0))
            .unwrap();
        let b = vm
            .spawn_handler(&handlers[0], None, second, FiberOwner(0))
            .unwrap();
        host.schedule(a, 0.0);
        host.schedule(b, 0.5);
        // A class handler needs its object.
        let class = vm.module_var(m, "Door").unwrap();
        let table = vm.class_handlers(class);
        assert!(
            vm.spawn_handler(&table[0], None, Value::Nil, FiberOwner(0))
                .is_err()
        );
        let c = vm
            .spawn_handler(&table[0], Some(door), Value::Int(7), FiberOwner(0))
            .unwrap();
        host.schedule(c, 0.25);
        assert!(drive(&mut vm, &mut host).is_empty());
        assert_eq!(
            out.contents(),
            "play tap1\nplay tap2\nplay again tap1\nplay again tap2\ndoor pressed 7 open\n"
        );

        // A native as the fiber's function: `wait` itself.
        let wait = load(&mut vm, &mut host, "w = wait\n");
        let w = var(&vm, wait, "w");
        let id = vm.spawn_call(w, &[Value::Int(4)], FiberOwner(0));
        assert_eq!(suspended(vm.resume(&mut host, id)), 4.0);
        assert!(finished(vm.resume(&mut host, id)).is_nil());
        let len = load(&mut vm, &mut host, "l = len\n");
        let l = var(&vm, len, "l");
        let list = vm.new_list(vec![Value::Nil; 3]);
        let id = vm.spawn_call(l, &[list], FiberOwner(0));
        let v = finished(vm.resume(&mut host, id));
        assert!(vm.values_equal(v, Value::Int(3)));
    });
}

#[test]
fn wait_outside_a_fiber_is_an_error() {
    let (mut vm, mut host, out) = vm_with(config(false));
    let m = load(
        &mut vm,
        &mut host,
        "func update(dt)\n    wait(1)\nend\nfunc sorted()\n    \
         return [2, 1].sort(func(x)\n        wait(1)\n        return x\n    end)\nend\n",
    );
    let update = var(&vm, m, "update");
    // A plain host call is not a fiber.
    let e = vm
        .call(&mut host, update, &[Value::Float(0.1)])
        .unwrap_err();
    assert_eq!(
        e.message,
        "wait cannot be used here: this code was not started as a fiber"
    );
    assert_eq!(e.trace[0].loc.line, 2);
    // The host marks engine callbacks; the reason wins over the nested-call rule.
    let message = "wait does not work in update(dt); use a timer or call a function from ready()";
    let e = vm
        .without_wait(message, |vm| {
            vm.call(&mut host, update, &[Value::Float(0.1)])
        })
        .unwrap_err();
    assert_eq!(e.message, message);
    let sorted = var(&vm, m, "sorted");
    let e = vm
        .without_wait(message, |vm| vm.call(&mut host, sorted, &[]))
        .unwrap_err();
    assert_eq!(e.message, message);
    // After the marked call, fibers wait again.
    let id = vm.spawn_call(update, &[Value::Float(0.1)], FiberOwner(0));
    assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
    vm.cancel_fiber(id);
    // A sort key function on a fiber runs in a nested loop.
    let id = vm.spawn_call(sorted, &[], FiberOwner(0));
    let e = failed(vm.resume(&mut host, id));
    assert!(
        e.message
            .starts_with("wait cannot be used in a function that is called by a built-in function")
    );
    assert_eq!(e.trace[0].loc.line, 6);
    assert_eq!(e.trace[0].function, "<anonymous>");
    // Loading a file is not a fiber either.
    let e = match vm.run_source(&mut host, "load.murka", "print(1)\nwait(1)\n") {
        Err(MurkaError::Runtime(e)) => e,
        other => panic!("expected a runtime error, got {other:?}"),
    };
    assert_eq!(
        e.message,
        "wait does not work while a file is being imported"
    );
    assert_eq!(out.contents(), "1\n");
    // An engine hook that is not a function call cannot suspend.
    vm.host_info_mut().host_names.insert("Hero".to_owned());
    vm.set_host_name_hook(Some(suspending_host_name));
    let (_, id) = vm
        .spawn_source("hook.murka", "x = Hero\n", FiberOwner(0))
        .unwrap_or_else(|e| panic!("{}", e.render(vm.sources())));
    let e = failed(vm.resume(&mut host, id));
    assert_eq!(e.message, "cannot wait here: only a function call can wait");
}

#[test]
fn resume_from_a_native_is_refused() {
    let (mut vm, mut host, _) = vm_with(config(false));
    let m = load(
        &mut vm,
        &mut host,
        "func other() wait(1) end\nfunc f()\n    resumeTarget()\n    return 5\nend\n",
    );
    let other = var(&vm, m, "other");
    let f = var(&vm, m, "f");
    let target = vm.spawn_call(other, &[], FiberOwner(0));
    host.target = Some(target);
    let id = vm.spawn_call(f, &[], FiberOwner(0));
    let v = finished(vm.resume(&mut host, id));
    assert!(vm.values_equal(v, Value::Int(5)));
    assert_eq!(
        host.seen,
        vec!["a fiber can only be resumed by the host, not while a script runs"]
    );
    // The target was not touched.
    assert_eq!(suspended(vm.resume(&mut host, target)), 1.0);
}

#[test]
fn resume_nested_runs_a_fiber_inside_a_native_until_it_waits() {
    // The calling code (the root fiber for a host call, or a fiber) is parked while the
    // nested fiber runs: its open upvalues stay reachable from closures.
    const SRC: &str = "func child(bump)\n    bump()\n    wait(1)\n    bump()\nend\n\
        func parent()\n    var n = 0\n    startNested(child, func()\n        n += 1\n        \
        print(\"n\", n)\n    end)\n    print(\"after\", n)\n    wait(0)\n    print(\"parent\", n)\n    \
        return func()\n        return n\n    end\nend\n";
    both(|stress| {
        // From a plain host call (root fiber); `wait` in the parent itself is an error there.
        let (mut vm, mut host, out) = vm_with(config(stress));
        let m = load(&mut vm, &mut host, SRC);
        let parent = var(&vm, m, "parent");
        let e = vm.call(&mut host, parent, &[]).unwrap_err();
        assert!(
            e.message.contains("not started as a fiber"),
            "{}",
            e.message
        );
        assert_eq!(out.take(), "n 1\nafter 1\n");
        assert_eq!(host.seen, vec!["suspended"]);
        assert!(drive(&mut vm, &mut host).is_empty());
        assert_eq!(out.take(), "n 2\n");

        // From a fiber: the parent waits too; both go on independently.
        let (mut vm, mut host, out) = vm_with(config(stress));
        let m = load(&mut vm, &mut host, SRC);
        let parent = var(&vm, m, "parent");
        let id = vm.spawn_call(parent, &[], FiberOwner(1));
        assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
        assert_eq!(out.take(), "n 1\nafter 1\n");
        vm.collect_garbage();
        let getter = finished(vm.resume(&mut host, id));
        let keep = vm.root(getter);
        assert_eq!(out.take(), "parent 1\n");
        assert!(drive(&mut vm, &mut host).is_empty());
        assert_eq!(out.take(), "n 2\n");
        let n = vm.call(&mut host, vm.rooted(&keep), &[]).unwrap();
        assert!(vm.values_equal(n, Value::Int(2)));
    });
}

#[test]
fn resume_nested_of_the_running_fiber_fails() {
    let (mut vm, mut host, _) = vm_with(config(false));
    let m = load(
        &mut vm,
        &mut host,
        "func f()\n    resumeNestedTarget()\n    return 5\nend\n",
    );
    let f = var(&vm, m, "f");
    let id = vm.spawn_call(f, &[], FiberOwner(0));
    host.target = Some(id);
    let v = finished(vm.resume(&mut host, id));
    assert!(vm.values_equal(v, Value::Int(5)));
    assert_eq!(host.seen, vec!["this fiber is running already"]);
}

#[test]
fn cancelling_the_running_fiber_stops_it_at_its_next_wait() {
    both(|stress| {
        let (mut vm, mut host, out) = vm_with(config(stress));
        let m = load(
            &mut vm,
            &mut host,
            "func f()\n    print(\"cancelled:\", cancelTarget())\n    print(\"goes on\")\n    \
             try\n        wait(1)\n    finally\n        print(\"finally: not run\")\n    \
             end\nend\nfunc g()\n    cancelTarget()\n    return \"done anyway\"\nend\n",
        );
        let f = var(&vm, m, "f");
        let id = vm.spawn_call(f, &[], FiberOwner(0));
        host.target = Some(id);
        assert!(matches!(vm.resume(&mut host, id), FiberResult::Cancelled));
        assert!(!vm.fiber_exists(id));
        assert_eq!(out.contents(), "cancelled: true\ngoes on\n");
        assert_eq!(host.seen, vec!["current is target: true"]);
        // A cancelled fiber that finishes without waiting still finishes.
        let g = var(&vm, m, "g");
        let id = vm.spawn_call(g, &[], FiberOwner(0));
        host.target = Some(id);
        let v = finished(vm.resume(&mut host, id));
        assert_eq!(vm.as_str(v), Some("done anyway"));
        assert!(!vm.fiber_exists(id));
        // Outside fibers there is no current fiber.
        assert_eq!(vm.current_fiber(), None);
    });
}

#[test]
fn cancel_by_owner() {
    let (mut vm, mut host, out) = vm_with(config(false));
    let m = load(
        &mut vm,
        &mut host,
        "func tick(name)\n    while true do\n        wait(1)\n        print(name)\n    \
         end\nend\n",
    );
    let tick = var(&vm, m, "tick");
    let mut ids = Vec::new();
    for (name, owner) in [("a", 1), ("b", 2), ("c", 1), ("d", 3)] {
        let name = vm.intern(name);
        let id = vm.spawn_call(tick, &[name], FiberOwner(owner));
        // Started (suspended) and not started fibers are both cancelled.
        if owner != 3 {
            assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
        }
        ids.push(id);
    }
    assert_eq!(vm.fiber_count(), 4);
    assert_eq!(vm.cancel_fibers_of(FiberOwner(1)), 2);
    assert_eq!(vm.cancel_fibers_of(FiberOwner(1)), 0);
    assert_eq!(vm.cancel_fibers_of(FiberOwner(3)), 1);
    assert_eq!(vm.fiber_count(), 1);
    assert!(!vm.fiber_exists(ids[0]) && vm.fiber_exists(ids[1]));
    assert_eq!(suspended(vm.resume(&mut host, ids[1])), 1.0);
    assert_eq!(out.contents(), "b\n");
}

#[test]
fn timeout_counts_per_resume() {
    let (mut vm, mut host, _) = vm_with(VmConfig {
        script_timeout: Some(Duration::from_millis(250)),
        timeout_check_interval: 1,
        ..VmConfig::default()
    });
    let m = load(
        &mut vm,
        &mut host,
        "func slowButWaits()\n    for i in range(6) do\n        sleepMs(60)\n        \
         wait\n    end\n    return \"survived\"\nend\nfunc spins()\n    try\n        \
         wait\n        while true do end\n    catch\n        print(\"not caught\")\n    \
         end\nend\n",
    );
    // About 360 ms in total, but never 250 ms in one resume.
    let f = var(&vm, m, "slowButWaits");
    let id = vm.spawn_call(f, &[], FiberOwner(0));
    host.schedule(id, 0.0);
    assert!(drive(&mut vm, &mut host).is_empty());
    // A loop without wait times out in its resume, uncatchably.
    let f = var(&vm, m, "spins");
    let id = vm.spawn_call(f, &[], FiberOwner(0));
    assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
    let e = failed(vm.resume(&mut host, id));
    assert!(!e.catchable);
    assert!(e.message.starts_with("script timeout"), "{}", e.message);
    assert_eq!(e.trace[0].loc.line, 11);
    assert!(!vm.fiber_exists(id));
}

#[test]
fn errors_after_resume_carry_lines_and_traces() {
    both(|stress| {
        let (mut vm, mut host, _) = vm_with(config(stress));
        let m = load(
            &mut vm,
            &mut host,
            "func inner(n)\n    wait(n)\n    if n > 1 then\n        throw Error(\"late\")\n    \
             end\n    return n\nend\nfunc outer()\n    inner(1)\n    wait\n    return inner(2)\n\
             end\n",
        );
        let outer = var(&vm, m, "outer");
        let id = vm.spawn_call(outer, &[], FiberOwner(0));
        assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
        vm.collect_garbage();
        assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
        assert_eq!(suspended(vm.resume(&mut host, id)), 2.0);
        let e = failed(vm.resume(&mut host, id));
        assert_eq!(e.message, "late");
        let trace: Vec<(String, u32)> = e
            .trace
            .iter()
            .map(|t| (t.function.clone(), t.loc.line))
            .collect();
        assert_eq!(
            trace,
            vec![("inner".to_owned(), 4), ("outer".to_owned(), 11)]
        );
        // The `Error` object is the host's to root; no collection ran since.
        assert!(!e.error_value.is_nil());
        assert_eq!(vm.error_message(e.error_value), "late");
        assert_eq!(vm.fiber_count(), 0);
    });
}

#[test]
fn module_fibers() {
    both(|stress| {
        let (mut vm, mut host, out) = vm_with(config(stress));
        // The loader lets other files import the spawned modules by name.
        let mut loader = MemoryLoader::new();
        loader.insert("scene.murka", "");
        loader.insert("bad.murka", "");
        vm.set_loader(Box::new(loader));
        let (module, id) = vm
            .spawn_source(
                "scene.murka",
                "score = 1\nwait(2)\nscore = 2\nfunc late() return \"late\" end\n",
                FiberOwner(5),
            )
            .unwrap_or_else(|e| panic!("{}", e.render(vm.sources())));
        let root = vm.root(module);
        assert_eq!(vm.fiber_owner(id), Some(FiberOwner(5)));
        assert_eq!(suspended(vm.resume(&mut host, id)), 2.0);
        assert!(vm.values_equal(var(&vm, module, "score"), Value::Int(1)));
        // Another file imports it while its top-level code waits.
        let other = load(
            &mut vm,
            &mut host,
            "import \"scene\"\ns = scene.score\nfunc tryLate()\n    try\n        \
             return scene.late\n    catch e\n        return e.message\n    end\nend\n",
        );
        assert!(vm.values_equal(var(&vm, other, "s"), Value::Int(1)));
        let try_late = var(&vm, other, "tryLate");
        let r = vm.call(&mut host, try_late, &[]).unwrap();
        assert!(
            vm.as_str(r)
                .unwrap()
                .starts_with("'late' is not defined yet"),
            "{}",
            vm.as_str(r).unwrap()
        );
        vm.collect_garbage();
        assert!(finished(vm.resume(&mut host, id)).is_nil());
        assert!(vm.values_equal(var(&vm, module, "score"), Value::Int(2)));
        let r = vm.call(&mut host, try_late, &[]).unwrap();
        assert!(vm.as_str(r).is_none(), "a function now");
        vm.unroot(root);

        // A failing module fiber forgets its module.
        let (_, id) = vm
            .spawn_source(
                "bad.murka",
                "print(\"bad starts\")\nwait\nx = nil + 1\n",
                FiberOwner(0),
            )
            .unwrap();
        assert_eq!(suspended(vm.resume(&mut host, id)), 0.0);
        let e = failed(vm.resume(&mut host, id));
        assert_eq!(e.trace[0].loc.line, 3);
        // Importing it runs it again (as for any failed module), now as an import.
        match vm.run_source(&mut host, "user.murka", "import \"bad\"\n") {
            Err(MurkaError::Runtime(e)) => {
                assert_eq!(
                    e.message,
                    "wait does not work while a file is being imported"
                )
            }
            other => panic!("expected a runtime error, got {other:?}"),
        }
        assert_eq!(out.contents(), "bad starts\nbad starts\n");
        // Compile errors come back before any fiber exists.
        let count = vm.fiber_count();
        assert!(matches!(
            vm.spawn_source("broken.murka", "x = (", FiberOwner(0)),
            Err(MurkaError::Compile(_))
        ));
        assert_eq!(vm.fiber_count(), count);
    });
}

#[test]
fn closures_across_fibers_and_after_cancel() {
    both(|stress| {
        let (mut vm, mut host, _) = vm_with(config(stress));
        let m = load(
            &mut vm,
            &mut host,
            "box = []\nfunc holder()\n    var n = 1\n    box.push(func()\n        n += 1\n        \
             return n\n    end)\n    while true do\n        wait(1)\n        n *= 10\n    \
             end\nend\nfunc call()\n    return box[0]()\nend\n",
        );
        let holder = var(&vm, m, "holder");
        let call = var(&vm, m, "call");
        let id = vm.spawn_call(holder, &[], FiberOwner(0));
        assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
        // The host calls the closure on the root fiber; the variable is on the holder's.
        let r = vm.call(&mut host, call, &[]).unwrap();
        assert!(vm.values_equal(r, Value::Int(2)));
        assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
        // Another fiber calls it.
        let other = vm.spawn_call(call, &[], FiberOwner(0));
        let r = finished(vm.resume(&mut host, other));
        assert!(vm.values_equal(r, Value::Int(21)));
        vm.cancel_fiber(id);
        vm.collect_garbage();
        let r = vm.call(&mut host, call, &[]).unwrap();
        assert!(vm.values_equal(r, Value::Int(22)));
    });
}

#[test]
fn gc_keeps_suspended_and_unstarted_fibers_alive() {
    let (mut vm, mut host, out) = vm_with(config(true));
    let m = load(
        &mut vm,
        &mut host,
        "func keep(label, n)\n    var items = []\n    for i in range(n) do\n        \
         items.push({\"i\": i, \"s\": str(i) * 2})\n    end\n    var f = func() return \
         label + \"!\" end\n    wait(n * 0.01)\n    for j in range(20) do\n        \
         junk = [str(j)]\n    end\n    wait\n    print(f(), len(items), items[n - 1][\"s\"])\n\
         end\n",
    );
    let keep = var(&vm, m, "keep");
    for n in 1..=30 {
        // The label exists only as the fiber's argument until it starts.
        let label = vm.alloc_string(format!("fiber{n}"));
        let id = vm.spawn_call(keep, &[label, Value::Int(n)], FiberOwner(0));
        host.schedule(id, 0.0);
        vm.collect_garbage();
    }
    let before = vm.heap_stats().collections;
    assert!(drive(&mut vm, &mut host).is_empty());
    assert!(vm.heap_stats().collections > before);
    let text = out.contents();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 30);
    assert_eq!(lines[0], "fiber1! 1 00");
    assert_eq!(lines[29], "fiber30! 30 2929");
    assert_eq!(vm.fiber_count(), 0);
}

#[test]
fn spawned_handlers_and_methods_cancelled_mid_wait_under_gc_stress() {
    let (mut vm, mut host, out) = vm_with(config(true));
    vm.host_info_mut().handler_events.push(HandlerEvent {
        name: "pressed".to_owned(),
        min_filters: 1,
        max_filters: 1,
        by_class: false,
    });
    let m = load(
        &mut vm,
        &mut host,
        "class Door\n    var log = []\n    func open(label)\n        var tmp = [label, str(1)]\n        \
         wait(1)\n        log.push(tmp)\n        wait(1)\n    end\n    func pressed(\"Knob\")\n        \
         var keep = {\"k\": [1, 2, 3]}\n        wait(1)\n        print(\"not reached\", keep)\n    \
         end\nend\nd = Door()\nfunc pressed(\"Play\")\n    var s = [event, str(2)]\n    wait(1)\n    \
         print(\"not reached\", s)\nend\nfunc after()\n    return \"alive \" + str(len([1, 2, 3]))\n\
         end\n",
    );
    let door = var(&vm, m, "d");
    let label = vm.alloc_string("label".to_owned());
    let method = vm.spawn_method(door, "open", &[label], FiberOwner(1));
    let handlers = vm.module_handlers(m);
    let ev = vm.alloc_string("tap".to_owned());
    let module_handler = vm
        .spawn_handler(&handlers[0], None, ev, FiberOwner(2))
        .unwrap();
    let class = vm.module_var(m, "Door").unwrap();
    let table = vm.class_handlers(class);
    let class_handler = vm
        .spawn_handler(&table[0], Some(door), Value::Int(5), FiberOwner(3))
        .unwrap();
    for id in [method, module_handler, class_handler] {
        assert_eq!(suspended(vm.resume(&mut host, id)), 1.0);
        vm.collect_garbage();
    }
    assert_eq!(vm.fiber_count(), 3);
    for id in [method, module_handler, class_handler] {
        assert!(vm.cancel_fiber(id));
        vm.collect_garbage();
    }
    assert_eq!(vm.fiber_count(), 0);
    for id in [method, module_handler, class_handler] {
        assert!(!vm.fiber_exists(id));
    }
    // The VM is still usable: plain calls, a new fiber and a collection.
    let after = var(&vm, m, "after");
    let v = vm.call(&mut host, after, &[]).unwrap();
    assert_eq!(vm.as_str(v), Some("alive 3"));
    let again = vm.spawn_method(door, "open", &[Value::Nil], FiberOwner(1));
    assert_eq!(suspended(vm.resume(&mut host, again)), 1.0);
    assert_eq!(suspended(vm.resume(&mut host, again)), 1.0);
    assert!(finished(vm.resume(&mut host, again)).is_nil());
    vm.collect_garbage();
    assert_eq!(out.contents(), "");
    assert_eq!(vm.fiber_count(), 0);
}
