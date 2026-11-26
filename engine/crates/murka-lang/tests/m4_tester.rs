//! M4 tester suite: native interface behavior beyond `m4_native.rs` (dead handles, identity,
//! construction order, finalizers under GC stress, re-entry, hooks that fail, locks, callbacks)
//! and module loading from Rust (import chains near the nesting limit, failure handling,
//! timeouts). Every scenario runs in normal and GC stress mode.

use std::collections::HashMap;

use murka_lang::vm::NativeHooks;
use murka_lang::{
    BufferSink, GcConfig, LockType, MurkaError, NativeClassDesc, NativeClassId, NativeHandle,
    NativeRef, RootHandle, RuntimeError, Value, Vm, VmConfig,
};

#[derive(Default)]
struct Host {
    /// handle -> (x, hp, name); `None` = freed by the host.
    things: Vec<Option<(f64, i64, String)>>,
    roots: HashMap<u64, RootHandle>,
    log: Vec<String>,
    finalized: Vec<u64>,
    thing: Option<NativeClassId>,
    part: Option<NativeClassId>,
    /// A script function the `fire` hook of Thing calls (native -> script re-entry).
    callback: Option<RootHandle>,
    /// `on_create` roots every new object (a host that keeps a scene).
    root_on_create: bool,
}

fn err(m: impl Into<String>) -> RuntimeError {
    RuntimeError::new(m)
}

impl Host {
    fn t(&mut self, h: NativeHandle) -> Result<&mut (f64, i64, String), RuntimeError> {
        self.things
            .get_mut(h.0 as usize)
            .and_then(Option::as_mut)
            .ok_or_else(|| err("no such thing"))
    }
}

fn construct(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeClassId,
    args: &[Value],
) -> Result<NativeHandle, RuntimeError> {
    let name = match args.first() {
        Some(&v) => vm
            .as_str(v)
            .ok_or_else(|| err("name must be a string"))?
            .to_owned(),
        None => String::new(),
    };
    host.log.push(format!("construct({name})"));
    host.things.push(Some((0.0, 0, name)));
    Ok(NativeHandle((host.things.len() - 1) as u64))
}

fn on_create(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<(), RuntimeError> {
    // Records what a script subclass instance looks like at this point (before fields).
    host.log
        .push(format!("on_create({})", vm.type_name(t.value)));
    if host.root_on_create {
        let r = vm.root(t.value);
        host.roots.insert(t.handle.0, r);
    }
    Ok(())
}

fn alive(host: &Host, h: NativeHandle) -> bool {
    host.things.get(h.0 as usize).is_some_and(Option::is_some)
}

fn finalize(host: &mut Host, _: NativeClassId, h: NativeHandle) {
    host.finalized.push(h.0);
    host.things[h.0 as usize] = None;
}

fn setup(stress: bool) -> (Vm<Host>, Host, BufferSink) {
    let mut vm: Vm<Host> = Vm::new(VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    });
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let mut host = Host::default();
    let thing = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Thing")
                .property(
                    "x",
                    LockType::Float,
                    |_, h, t| Ok(Value::Float(h.t(t.handle)?.0)),
                    Some(|_, h, t, v| {
                        let Value::Float(f) = v else {
                            return Err(err(format!("x got a non-float: {v:?}")));
                        };
                        h.t(t.handle)?.0 = f;
                        Ok(())
                    }),
                )
                .property(
                    "hp",
                    LockType::Int,
                    |_, h, t| Ok(Value::Int(h.t(t.handle)?.1)),
                    Some(|_, h, t, v| {
                        let Value::Int(i) = v else {
                            return Err(err("hp got a non-int"));
                        };
                        h.t(t.handle)?.1 = i;
                        Ok(())
                    }),
                )
                .property(
                    "id",
                    LockType::Int,
                    |_, _, t| Ok(Value::Int(t.handle.0 as i64)),
                    None,
                )
                .property(
                    "name",
                    LockType::Str,
                    |vm, h, t| {
                        let n = h.t(t.handle)?.2.clone();
                        vm.new_string(n)
                    },
                    None,
                )
                .property(
                    "part",
                    LockType::Any,
                    |vm, h, t| {
                        let c = h.part.unwrap();
                        vm.new_native_part(c, t, 7)
                    },
                    None,
                )
                .property(
                    "boom",
                    LockType::Any,
                    |_, _, _| Err(err("boom getter failed")),
                    Some(|_, _, _, _| Err(err("boom setter failed"))),
                )
                .method("bump", 1, Some(1), |vm, h, args| {
                    let t = vm.native_ref(args[0]).ok_or_else(|| err("no receiver"))?;
                    let Value::Int(n) = args[1] else {
                        return Err(err("bump needs an int"));
                    };
                    h.t(t.handle)?.1 += n;
                    Ok(Value::Int(h.t(t.handle)?.1))
                })
                .method("opt", 0, Some(2), |_, _, args| {
                    Ok(Value::Int(args.len() as i64))
                })
                .method("fail", 0, Some(0), |_, _, _| {
                    Err(err("native method failed"))
                })
                .method("free", 0, Some(0), |vm, h, args| {
                    let t = vm.native_ref(args[0]).unwrap();
                    h.things[t.handle.0 as usize] = None;
                    if let Some(r) = h.roots.remove(&t.handle.0) {
                        vm.unroot(r);
                    }
                    Ok(Value::Nil)
                })
                .method("fire", 0, Some(0), |vm, h, args| {
                    // Native -> script re-entry.
                    let t = vm.native_ref(args[0]).unwrap();
                    let cb = vm.rooted(h.callback.as_ref().ok_or_else(|| err("no callback"))?);
                    let r = vm.call(h, cb, &[t.value]);
                    r.map_err(|e| err(format!("callback failed: {}", e.message)))
                })
                .constant("LIMIT", Value::Int(9))
                .constructor(construct)
                .hooks(NativeHooks {
                    is_alive: Some(alive),
                    on_create: Some(on_create),
                    on_construct_failed: Some(|vm, host, t| {
                        host.log.push(format!(
                            "construct_failed({}, {})",
                            vm.type_name(t.value),
                            t.handle.0
                        ));
                        if let Some(r) = host.roots.remove(&t.handle.0) {
                            vm.unroot(r);
                        }
                    }),
                    finalize: Some(finalize),
                    get_member: Some(|vm, h, t, name| {
                        let Some(n) = vm.as_str(name) else {
                            return Ok(None);
                        };
                        match n {
                            "dyn_ok" => Ok(Some(Value::Int(t.handle.0 as i64 + 100))),
                            "dyn_err" => Err(err("dynamic member failed")),
                            "dyn_call" => {
                                let cb = vm
                                    .rooted(h.callback.as_ref().ok_or_else(|| err("no callback"))?);
                                vm.call(h, cb, &[t.value])
                                    .map_err(|e| err(format!("in hook: {}", e.message)))
                                    .map(Some)
                            }
                            _ => Ok(None),
                        }
                    }),
                    get_index: Some(|_, h, t, index| {
                        let Value::Int(i) = index else {
                            return Err(err("index must be an int"));
                        };
                        if !(0..3).contains(&i) {
                            return Err(err(format!("index {i} is out of range 0..3")));
                        }
                        let _ = h.t(t.handle)?;
                        Ok(Value::Int(i * 10))
                    }),
                    call: Some(|_, _, _, args| Ok(Value::Int(args.len() as i64))),
                    operator: Some(|vm, _, op, a, b| {
                        use murka_lang::NativeOp;
                        use murka_lang::ops::ArithOp;
                        let k = |v: Value| matches!(v, Value::Int(_));
                        match op {
                            NativeOp::Arith(ArithOp::Add) if k(a) || k(b) => {
                                Ok(Some(Value::Int(100)))
                            }
                            NativeOp::Arith(ArithOp::Add) => {
                                // Thing + Thing: the result is checked against both receivers.
                                let (x, y) = (vm.native_ref(a), vm.native_ref(b));
                                Ok(Some(Value::Int(x.is_some() as i64 + y.is_some() as i64)))
                            }
                            NativeOp::Arith(ArithOp::Sub) => Err(err("cannot subtract things")),
                            NativeOp::Neg => Ok(Some(Value::Int(-1))),
                            NativeOp::Eq => Ok(None),
                            _ => Ok(None),
                        }
                    }),
                    ..NativeHooks::default()
                }),
        )
        .unwrap();
    let part = vm
        .register_native_class(NativeClassDesc::<Host>::new("Part").property(
            "scale",
            LockType::Float,
            |_, h, t| Ok(Value::Float(h.t(t.handle)?.0 + 0.5)),
            Some(|_, h, t, v| {
                if let Value::Float(f) = v {
                    h.t(t.handle)?.0 = f - 0.5;
                }
                Ok(())
            }),
        ))
        .unwrap();
    let thing2 = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Thing2")
                .parent(thing)
                .property("extra", LockType::Int, |_, _, _| Ok(Value::Int(2)), None),
        )
        .unwrap();
    host.thing = Some(thing);
    host.part = Some(part);
    for (n, c) in [("Thing", thing), ("Thing2", thing2)] {
        let v = vm.native_class(c).unwrap();
        vm.set_prelude(n, v);
    }
    vm.register_native_module(
        NativeClassDesc::<Host>::new("world")
            .method("make", 1, Some(1), |vm, h, args| {
                // Always returns the SAME VM object for the same handle (identity).
                let n = vm.as_str(args[1]).unwrap().to_owned();
                h.things.push(Some((0.0, 0, n)));
                let handle = NativeHandle((h.things.len() - 1) as u64);
                let v = vm.new_native_object(h.thing.unwrap(), handle)?;
                h.roots.insert(handle.0, vm.root(v));
                Ok(v)
            })
            .method("get", 1, Some(1), |vm, h, args| {
                let Value::Int(i) = args[1] else {
                    return Err(err("int"));
                };
                Ok(h.roots
                    .get(&(i as u64))
                    .map_or(Value::Nil, |r| vm.rooted(r)))
            })
            .method("fresh", 1, Some(1), |vm, h, args| {
                // A NEW VM object for an existing handle each time (no identity kept).
                let Value::Int(i) = args[1] else {
                    return Err(err("int"));
                };
                vm.new_native_object(h.thing.unwrap(), NativeHandle(i as u64))
            })
            .method("set_callback", 1, Some(1), |vm, h, args| {
                h.callback = Some(vm.root(args[1]));
                Ok(Value::Nil)
            })
            .method("count", 0, Some(0), |_, h, _| {
                Ok(Value::Int(h.things.iter().flatten().count() as i64))
            }),
        NativeHandle(0),
    )
    .unwrap();
    (vm, host, out)
}

fn scenario(
    src: &str,
    check: impl Fn(&mut Vm<Host>, &mut Host, Result<Value, MurkaError>, String),
) {
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        let r = vm.run_source(&mut host, "t.murka", src);
        check(&mut vm, &mut host, r, out.contents());
    }
}

fn output(src: &str) -> String {
    let mut all = vec![];
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        if let Err(e) = vm.run_source(&mut host, "t.murka", src) {
            panic!("stress={stress}: {}", e.render(vm.sources()));
        }
        all.push(out.contents());
    }
    assert_eq!(all[0], all[1], "modes differ");
    all.remove(0)
}

fn rt_error(src: &str) -> String {
    let mut msgs = vec![];
    for stress in [false, true] {
        let (mut vm, mut host, _) = setup(stress);
        match vm.run_source(&mut host, "t.murka", src) {
            Err(MurkaError::Runtime(e)) => msgs.push(e.message),
            other => panic!("stress={stress}: expected a runtime error for {src:?}, got {other:?}"),
        }
    }
    assert_eq!(msgs[0], msgs[1]);
    msgs.remove(0)
}

// ---- properties, locks, methods ----------------------------------------------------------------

#[test]
fn property_locks_and_conversions() {
    let out = output(
        "\
t = Thing(\"a\")
t.x = 3
print(t.x, type(t.x))
t.hp = 4
t.hp += 1
print(t.hp)
print(t.bump(5), t.opt(), t.opt(1), t.opt(1, 2), t.LIMIT, Thing.LIMIT)
",
    );
    assert_eq!(out, "3.0 float\n5\n10 1 2 3 9 9\n");
    assert_eq!(
        rt_error("t = Thing()\nt.hp = 1.5"),
        "cannot assign float to 'hp' (locked to int)"
    );
    assert_eq!(
        rt_error("t = Thing()\nt.hp = nil"),
        "cannot assign nil to 'hp' (locked to int)"
    );
    assert_eq!(
        rt_error("t = Thing()\nt.x = \"s\""),
        "cannot assign string to 'x' (locked to float)"
    );
    assert_eq!(
        rt_error("t = Thing()\nt.x = true"),
        "cannot assign bool to 'x' (locked to float)"
    );
    assert_eq!(
        rt_error("t = Thing()\nt.id = 1"),
        "cannot assign to read-only property 'id' of Thing"
    );
    assert_eq!(
        rt_error("t = Thing()\nt.name += \"x\""),
        "cannot assign to read-only property 'name' of Thing"
    );
}

#[test]
fn method_argument_count_and_type_errors() {
    assert_eq!(
        rt_error("Thing().bump()"),
        "Thing.bump() takes 1 argument but 0 were given"
    );
    assert_eq!(
        rt_error("Thing().bump(1, 2)"),
        "Thing.bump() takes 1 argument but 2 were given"
    );
    assert_eq!(rt_error("Thing().bump(\"a\")"), "bump needs an int");
    assert_eq!(
        rt_error("Thing().opt(1, 2, 3)"),
        "Thing.opt() takes 0 to 2 arguments but 3 were given"
    );
    assert_eq!(rt_error("Thing().fail()"), "native method failed");
    assert_eq!(rt_error("Thing(5)"), "name must be a string");
    // Unbound method from a different object type.
    assert_eq!(
        rt_error("f = Thing().bump\nf(1)\nf(1, 2)"),
        "Thing.bump() takes 1 argument but 2 were given"
    );
}

#[test]
fn native_errors_are_catchable_and_state_stays_consistent() {
    let out = output(
        "\
t = Thing(\"a\")
try
    t.fail()
catch e
    print(type(e), e.message)
end
try
    t.boom = 1
catch e
    print(e.message)
end
try
    print(t.boom)
catch e
    print(e.message)
end
try
    print(t.dyn_err)
catch e
    print(e.message)
end
try
    print(t[7])
catch e
    print(e.message)
end
try
    print(t[-1])
catch e
    print(e.message)
end
print(t[0], t[2], t.dyn_ok, t(1, 2, 3))
",
    );
    assert_eq!(
        out,
        "Error native method failed\nboom setter failed\nboom getter failed\n\
         dynamic member failed\nindex 7 is out of range 0..3\nindex -1 is out of range 0..3\n0 20 100 3\n"
    );
}

// ---- dead handles ------------------------------------------------------------------------------

#[test]
fn dead_handles_fail_everywhere() {
    // One run per access, for precise messages.
    let accesses = [
        ("t.x", Some("the Thing object was freed")),
        ("t.x = 1.0", Some("the Thing object was freed")),
        ("t.bump(1)", Some("the Thing object was freed")),
        ("t.part", Some("the Thing object was freed")),
        ("p.scale", Some("the Thing object was freed")),
        ("p.scale = 2.0", Some("the Thing object was freed")),
        ("t[0]", Some("the Thing object was freed")),
        ("t()", Some("the Thing object was freed")),
        ("t.dyn_ok", Some("the Thing object was freed")),
        ("t.free()", Some("the Thing object was freed")),
    ];
    for (access, expected) in accesses {
        let src = format!("t = world.make(\"a\")\np = t.part\nt.free()\nx = {access}\n",);
        let src = if access.contains('=') && !access.contains("==") {
            format!("t = world.make(\"a\")\np = t.part\nt.free()\n{access}\n")
        } else {
            src
        };
        if let Some(msg) = expected {
            assert_eq!(rt_error(&src), msg, "{access}");
        } else {
            // A part of a freed object: the host getter sees the dead handle; any error is OK
            // as long as it is a clean runtime error naming the problem.
            let m = rt_error(&src);
            assert!(
                m.contains("freed") || m.contains("no such thing"),
                "{access}: {m}"
            );
        }
    }
}

#[test]
fn freed_objects_stay_usable_as_values() {
    // Identity-level operations must not touch the host: printing the type, comparing and
    // using as a map key after the host freed the object.
    let out = output(
        "\
t = world.make(\"a\")
u = world.make(\"b\")
m = {}
m[t] = \"tee\"
m[u] = \"you\"
t.free()
print(type(t), t == t, t == u, t != u, t is Thing, m[t], m[u], len(m))
l = [t, u]
print(l.contains(t), l.indexOf(u), t in m)
print(t)
",
    );
    assert!(
        out.starts_with("Thing true false true true tee you 2\n"),
        "{out}"
    );
}

// ---- identity ----------------------------------------------------------------------------------

#[test]
fn identity_and_map_keys() {
    let out = output(
        "\
a = world.make(\"a\")
b = world.get(a.id)
print(a == b, a != b)
m = {}
m[a] = 1
m[b] += 1
print(m[a], len(m), world.get(99))
f1 = world.fresh(a.id)
f2 = world.fresh(a.id)
print(f1 == a, f1 == f2)
m[f1] = 5
print(len(m))
l = [a]
print(l.contains(b), l.contains(f1))
",
    );
    // `fresh` makes a new VM object per call: no identity (the host's choice, documented).
    assert_eq!(out, "true false\n2 1 nil\nfalse false\n2\ntrue false\n");
}

// ---- script subclasses -------------------------------------------------------------------------

#[test]
fn script_subclass_construction_order_and_fields() {
    // construct (host object) -> on_create -> field initializers -> init.
    let src = "\
class P extends Thing
    hp2 = 1
    var lock: int = 3
    func init(n)
        print(\"init\", n, self.hp2, self.lock, self.name == \"\", self.x)
        self.x = 2
    end
end
p = P(\"zed\")
print(p.x, p.hp2, p is Thing, type(p))
class Q extends P
    q = 5
    func init() print(self.extra) end
end
";
    scenario(src, |_, host, r, out| {
        r.unwrap();
        assert_eq!(out, "init zed 1 3 true 0.0\n2.0 1 true P\n");
        // The constructor got no arguments (they go to init); on_create saw the instance.
        assert_eq!(host.log, vec!["construct()", "on_create(P)"]);
    });
    let out = output(
        "\
class P extends Thing2
    var s: int = 3
end
class Q extends P
    func init() print(self.extra, self.s) end
end
q = Q()
q.s = 4
print(q.s)
try
    q.s = \"a\"
catch e
    print(e.message)
end
",
    );
    assert_eq!(out, "2 3\n4\ncannot assign string to 's' (locked to int)\n");
}

#[test]
fn script_subclass_errors() {
    assert_eq!(
        rt_error("class P extends Thing\n  func init(n) end\nend\nP()"),
        "P.init() takes 1 argument but 0 were given"
    );
    assert_eq!(
        rt_error("class P extends Thing\n  func init() throw \"boom\" end\nend\nP()"),
        "boom"
    );
    // Engine classes act as if they had an empty `init()`.
    assert_eq!(
        output("class P extends Thing\n  func init() super.init(); print(1) end\nend\nP()"),
        "1\n"
    );
    assert_eq!(
        rt_error("class P extends Thing\n  func init() super.init(1) end\nend\nP()"),
        "Thing.init() takes 0 arguments but 1 was given"
    );
    assert_eq!(
        rt_error("class P extends Thing\n  func init() super.nope() end\nend\nP()"),
        "Thing has no method 'nope'"
    );
    // Properties cannot be redeclared as script fields, directly or through a parent
    // (`hp = 1` without `var` sets the inherited property instead, engine-api.md §3.2).
    scenario(
        "class P extends Thing\n  var hp = 1\nend",
        |_, _, r, _| match r {
            Err(MurkaError::Compile(d)) => assert_eq!(
                d[0].message,
                "field 'hp' in class P clashes with property 'hp' of engine class Thing"
            ),
            other => panic!("{other:?}"),
        },
    );
    assert_eq!(
        rt_error("class A extends Thing end\nclass B extends A\n  var hp = 1\nend"),
        "field 'hp' in class B clashes with property 'hp' of engine class Thing"
    );
    assert_eq!(
        rt_error("class A extends Thing2 end\nclass B extends A\n  var extra = 1\nend"),
        "field 'extra' in class B clashes with property 'extra' of engine class Thing2"
    );
}

#[test]
fn a_failing_init_still_leaves_a_consistent_vm() {
    let out = output(
        "\
class P extends Thing
    func init() throw \"init failed\" end
end
for i in range(0, 5) do
    try
        P()
    catch e
        print(e.message)
    end
end
print(Thing(\"ok\").name)
",
    );
    assert_eq!(out, "init failed\n".repeat(5) + "ok\n");
}

/// Runs `src` with a host that roots objects in `on_create`; returns the host log, the
/// number of objects still rooted and the error message, if any.
fn construction_run(src: &str) -> (Vec<String>, usize, Option<String>) {
    let mut runs = vec![];
    for stress in [false, true] {
        let (mut vm, mut host, _) = setup(stress);
        host.root_on_create = true;
        let r = vm.run_source(&mut host, "t.murka", src);
        let message = r.err().map(|e| match e {
            MurkaError::Runtime(e) => e.message,
            other => panic!("{other:?}"),
        });
        runs.push((host.log, host.roots.len(), message));
    }
    assert_eq!(runs[0], runs[1], "modes differ");
    runs.remove(0)
}

#[test]
fn failed_constructions_notify_the_host_once() {
    let classes = "\
class P extends Thing
    a = 1
    func init(fail)
        if fail then throw \"init failed\" end
    end
end
class F extends Thing
    v = [1][5]
end
class G extends F
    w = 2
    func init() end
end
";
    // init fails (caught): the engine object was created and on_create ran.
    let (log, rooted, err) = construction_run(&format!(
        "{classes}try\n  P(true)\ncatch e\n  print(e.message)\nend\nok = P(false)"
    ));
    assert_eq!(
        log,
        [
            "construct()",
            "on_create(P)",
            "construct_failed(P, 0)",
            "construct()",
            "on_create(P)"
        ]
    );
    assert_eq!((rooted, err), (1, None));
    // Uncaught.
    let (log, rooted, err) = construction_run(&format!("{classes}P(true)"));
    assert_eq!(
        log,
        ["construct()", "on_create(P)", "construct_failed(P, 0)"]
    );
    assert_eq!((rooted, err.as_deref()), (0, Some("init failed")));
    // A field initializer of a parent fails: one notification for the object.
    let (log, rooted, err) = construction_run(&format!("{classes}G()"));
    assert_eq!(
        log,
        ["construct()", "on_create(G)", "construct_failed(G, 0)"]
    );
    assert_eq!(rooted, 0);
    assert!(err.unwrap().contains("out of range"));
    // A wrong number of arguments for init: no engine object is created at all.
    let (log, _, err) = construction_run(&format!("{classes}P(1, 2)"));
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(
        err.as_deref(),
        Some("P.init() takes 1 argument but 2 were given")
    );
    // Nested: an inner object that was completed is not reported.
    let (log, rooted, _) = construction_run(
        "\
class In extends Thing end
class Out extends Thing
    func init()
        self.hp = In().id
        throw \"outer failed\"
    end
end
try
    Out()
catch e
end
",
    );
    assert_eq!(
        log,
        [
            "construct()",
            "on_create(Out)",
            "construct()",
            "on_create(In)",
            "construct_failed(Out, 0)"
        ]
    );
    assert_eq!(rooted, 1);
}

#[test]
fn failed_constructions_called_by_the_host_notify_too() {
    for stress in [false, true] {
        let (mut vm, mut host, _) = setup(stress);
        host.root_on_create = true;
        let src = "class P extends Thing\n  func init() throw \"no\" end\nend\n";
        let module = vm.run_source(&mut host, "t.murka", src).unwrap();
        let p = vm.module_var(module, "P").unwrap();
        let e = vm.call(&mut host, p, &[]).unwrap_err();
        assert_eq!(e.message, "no");
        assert_eq!(
            host.log,
            ["construct()", "on_create(P)", "construct_failed(P, 0)"]
        );
        assert!(host.roots.is_empty());
        vm.collect_garbage();
        vm.run_finalizers(&mut host);
        assert_eq!(host.finalized, [0]);
    }
}

// ---- parts -------------------------------------------------------------------------------------

#[test]
fn parts_read_and_write_through_the_owner() {
    let out = output(
        "\
t = Thing(\"a\")
t.part.scale = 2.5
print(t.x, t.part.scale)
t.part.scale += 1
print(t.x)
p = t.part
t.x = 10
print(p.scale, type(p), p == t.part, t.part == t.part)
class P extends Thing end
q = P()
q.part.scale = 4
print(q.x)
try
    t.part.scale = \"a\"
catch e
    print(e.message)
end
try
    t.part = 1
catch e
    print(e.message)
end
try
    x = t.part.nothing
catch e
    print(e.message)
end
",
    );
    assert_eq!(
        out,
        "2.0 2.5\n3.0\n10.5 Part false false\n3.5\ncannot assign string to 'scale' (locked to float)\n\
         cannot assign to read-only property 'part' of Thing\n"
            .to_owned()
            + "Part has no property or method 'nothing'\n"
    );
}

// ---- finalizers --------------------------------------------------------------------------------

#[test]
fn finalizers_run_exactly_once_and_never_for_live_objects() {
    let src = "\
keep = world.make(\"kept\")
class P extends Thing end
held = P()
list_ref = [Thing(\"in list\")]
for i in range(0, 20) do
    Thing(\"temp\")
    P()
end
m = {}
m[\"k\"] = Thing(\"in map\")
";
    for stress in [false, true] {
        let (mut vm, mut host, _) = setup(stress);
        vm.run_source(&mut host, "t.murka", src).unwrap();
        for _ in 0..3 {
            vm.collect_garbage();
            vm.run_finalizers(&mut host);
        }
        let mut seen = host.finalized.clone();
        seen.sort();
        let mut unique = seen.clone();
        unique.dedup();
        assert_eq!(seen, unique, "a finalizer ran twice (stress={stress})");
        assert_eq!(seen.len(), 40, "stress={stress}: {seen:?}");
        // The live ones: kept (0), held, list element, map element.
        for (h, thing) in host.things.iter().enumerate() {
            let live = thing.is_some();
            let freed = seen.contains(&(h as u64));
            assert!(live != freed, "handle {h} live={live} freed={freed}");
        }
        let live: Vec<&str> = host.things.iter().flatten().map(|t| t.2.as_str()).collect();
        assert_eq!(live.len(), 4, "{live:?}");
        // The objects stay usable after all those collections.
        let r = vm.run_source(&mut host, "t2.murka", "print(1)");
        assert!(r.is_ok());
    }
}

#[test]
fn host_rooted_objects_survive_collection_and_unrooting_releases_them() {
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        host.root_on_create = true;
        // Hosts that root (on_create does) keep objects alive until they unroot.
        vm.run_source(
            &mut host,
            "t.murka",
            "Thing(\"a\")\nThing(\"b\")\nclass P extends Thing end\nP()",
        )
        .unwrap();
        vm.collect_garbage();
        vm.run_finalizers(&mut host);
        assert!(
            host.finalized.is_empty(),
            "P is rooted via on_create: {:?}",
            host.finalized
        );
        // Only P went through on_create (Thing() constructed by a script also calls it).
        assert_eq!(host.roots.len(), 3);
        let roots: Vec<_> = host.roots.drain().collect();
        for (_, r) in roots {
            vm.unroot(r);
        }
        vm.collect_garbage();
        vm.run_finalizers(&mut host);
        let mut f = host.finalized.clone();
        f.sort();
        assert_eq!(f, vec![0, 1, 2], "stress={stress}");
        assert_eq!(out.contents(), "");
    }
}

// ---- re-entry ----------------------------------------------------------------------------------

#[test]
fn native_to_script_reentry_through_methods_and_hooks() {
    let out = output(
        "\
log = []
world.set_callback(func(t) 
    log.push(\"cb:\" + str(t.hp))
    return t.hp + 1
end)
t = Thing(\"a\")
t.hp = 4
print(t.fire(), t.dyn_call, log)
class P extends Thing
    func twice() return self.fire() + self.fire() end
end
p = P()
print(p.twice(), len(log))
",
    );
    assert_eq!(out, "5 5 [\"cb:4\", \"cb:4\"]\n2 4\n");
}

#[test]
fn callback_errors_are_catchable_and_reentry_depth_is_limited() {
    let out = output(
        "\
world.set_callback(func(t) throw \"cb err\" end)
try
    Thing().fire()
catch e
    print(e.message)
end
world.set_callback(func(t) return t.fire() end)
try
    Thing().fire()
catch e
    print(e.message.endsWith(\"stack overflow (more than 200 nested calls through native functions)\"))
end
world.set_callback(func(t) return 7 end)
print(Thing().fire())
",
    );
    assert_eq!(out, "callback failed: cb err\ntrue\n7\n");
}

#[test]
fn a_callback_that_frees_the_receiver_is_handled() {
    let out = output(
        "\
world.set_callback(func(t)
    t.free()
    return 1
end)
t = world.make(\"a\")
print(t.fire())
try
    t.fire()
catch e
    print(e.message)
end
",
    );
    assert_eq!(out, "1\nthe Thing object was freed\n");
}

// ---- callbacks from the host ---------------------------------------------------------------------

#[test]
fn callback_mask_and_call_method_on_subclasses() {
    let src = "\
class A extends Thing
    func update(dt) self.x += dt end
end
class B extends A
    func ready() print(\"ready\") end
end
class C extends Thing2
    func update(dt) self.x += dt * 10 end
    func draw() end
    func input(ev) print(\"input\", ev) end
end
a = A()
b = B()
c = C()
";
    scenario(src, |vm, host, r, _| {
        let module = r.unwrap();
        let mask = |n: &str| {
            let class = vm.module_var(module, n).unwrap();
            vm.class_callback_mask(class).unwrap()
        };
        let (ma, mb, mc) = (mask("A"), mask("B"), mask("C"));
        assert_eq!(ma, 0b10, "A: update only");
        assert_eq!(mb, 0b11, "B inherits update and adds ready");
        assert_eq!(mc & 0b10, 0b10);
        assert_ne!(mc, ma);
        let b = vm.module_var(module, "b").unwrap();
        vm.call_method(host, b, "update", &[Value::Float(2.0)])
            .unwrap();
        vm.call_method(host, b, "ready", &[]).unwrap();
        let c = vm.module_var(module, "c").unwrap();
        vm.call_method(host, c, "update", &[Value::Float(2.0)])
            .unwrap();
        let hb = vm.native_ref(b).unwrap().handle;
        let hc = vm.native_ref(c).unwrap().handle;
        assert_eq!(host.t(hb).unwrap().0, 2.0);
        assert_eq!(host.t(hc).unwrap().0, 20.0);
        // A freed object: the callback is refused by the liveness check.
        let _ = host.t(hc).map(|t| t.0 = 0.0);
        host.things[hc.0 as usize] = None;
        let e = vm
            .call_method(host, c, "update", &[Value::Float(1.0)])
            .unwrap_err();
        assert!(
            e.message.contains("freed") || e.message.contains("no such thing"),
            "{}",
            e.message
        );
    });
}

// ---- module loading from Rust ------------------------------------------------------------------

fn mvm(files: &[(String, String)], stress: bool) -> (Vm<()>, BufferSink) {
    let mut vm: Vm<()> = Vm::new(VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    });
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let mut loader = murka_lang::MemoryLoader::new();
    for (p, t) in files {
        loader.insert(p.as_str(), t.as_str());
    }
    vm.set_loader(Box::new(loader));
    (vm, out)
}

fn chain(n: usize) -> Vec<(String, String)> {
    let mut files = vec![(
        "main.murka".to_owned(),
        "import \"m0\"\nprint(m0.v)\n".to_owned(),
    )];
    for i in 0..n {
        let text = if i + 1 < n {
            format!("import \"m{}\"\nv = m{}.v + 1\n", i + 1, i + 1)
        } else {
            "v = 0\n".to_owned()
        };
        files.push((format!("m{i}.murka"), text));
    }
    files
}

#[test]
fn deep_import_chains_work_up_to_the_nesting_limit_in_a_small_stack() {
    // 1 MiB stack, like the engine's script thread budget (docs/murkapl.md section 25).
    let handle = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            {
                let stress = false;
                // main + 199 modules = 200 nested loads: the deepest allowed.
                let (mut vm, out) = mvm(&chain(199), stress);
                vm.load_module(&mut (), "main").unwrap();
                assert_eq!(out.contents(), "198\n");
                // One more level is a clean error, and the VM stays usable afterwards.
                let mut files = chain(200);
                files.push(("ok.murka".to_owned(), "print(\"still fine\")\n".to_owned()));
                let (mut vm, out) = mvm(&files, stress);
                let e = match vm.load_module(&mut (), "main") {
                    Err(MurkaError::Runtime(e)) => e,
                    other => panic!("{other:?}"),
                };
                assert!(e.message.starts_with("stack overflow"), "{}", e.message);
                vm.load_module(&mut (), "ok").unwrap();
                assert_eq!(out.contents(), "still fine\n");
                // The failed chain can be loaded again (the modules above the failure ran
                // nothing; the failing one is forgotten).
                let again = vm.load_module(&mut (), "main");
                assert!(matches!(again, Err(MurkaError::Runtime(_))));
            }
        })
        .unwrap();
    handle.join().unwrap();
}

#[test]
fn deep_import_chain_under_gc_stress() {
    let (mut vm, out) = mvm(&chain(60), true);
    vm.load_module(&mut (), "main").unwrap();
    assert_eq!(out.contents(), "59\n");
}

#[test]
fn script_timeout_covers_the_top_level_code_of_imported_modules() {
    let files = vec![
        (
            "main.murka".to_owned(),
            "import \"a\"\nprint(\"no\")\n".to_owned(),
        ),
        ("a.murka".to_owned(), "import \"b\"\n".to_owned()),
        (
            "b.murka".to_owned(),
            "i = 0\nwhile true do\n  i += 1\nend\n".to_owned(),
        ),
        ("fine.murka".to_owned(), "print(\"fine\")\n".to_owned()),
    ];
    let (mut vm, out) = mvm(&files, false);
    vm.set_script_timeout(Some(std::time::Duration::from_millis(30)));
    match vm.load_module(&mut (), "main") {
        Err(MurkaError::Runtime(e)) => {
            assert!(e.message.starts_with("script timeout"), "{}", e.message);
            assert!(!e.catchable);
            // The trace shows the import chain.
            assert_eq!(e.trace.len(), 3);
        }
        other => panic!("{other:?}"),
    }
    // The next call from the host gets a fresh deadline.
    vm.load_module(&mut (), "fine").unwrap();
    assert_eq!(out.contents(), "fine\n");
}

#[test]
fn failed_modules_rerun_when_imported_again_from_another_importer() {
    let files = vec![
        (
            "flaky.murka".to_owned(),
            "print(\"flaky\")\nthrow \"nope\"\n".to_owned(),
        ),
        ("one.murka".to_owned(), "import \"flaky\"\n".to_owned()),
        ("two.murka".to_owned(), "import \"flaky\"\n".to_owned()),
    ];
    for stress in [false, true] {
        let (mut vm, out) = mvm(&files, stress);
        for m in ["one", "two", "one", "two"] {
            let e = match vm.load_module(&mut (), m) {
                Err(MurkaError::Runtime(e)) => e,
                other => panic!("{other:?}"),
            };
            assert_eq!(e.message, "nope");
        }
        assert_eq!(out.contents(), "flaky\n".repeat(4));
    }
}

#[test]
fn loaded_modules_survive_collection_and_classes_stay_usable() {
    let files: Vec<(String, String)> = [
        ("main.murka", "import \"lib/a\"\nobj = a.Mk()\n"),
        ("lib/a.murka", "import \"b\"\nclass Mk extends b.Base\n  func hi() return \"hi \" + self.name end\nend\nfunc make() return Mk() end\n"),
        ("lib/b.murka", "class Base\n  name = \"base\"\nend\n"),
    ]
    .iter()
    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
    .collect();
    for stress in [false, true] {
        let (mut vm, _) = mvm(&files, stress);
        let m = vm.load_module(&mut (), "main").unwrap();
        for _ in 0..3 {
            vm.collect_garbage();
        }
        let obj = vm.module_var(m, "obj").unwrap();
        let r = vm.call_method(&mut (), obj, "hi", &[]).unwrap();
        assert_eq!(vm.as_str(r), Some("hi base"));
        // The module cache keeps modules alive with nothing else referring to them.
        let a = vm.load_module(&mut (), "lib/a").unwrap();
        let make = vm.module_var(a, "make").unwrap();
        let o2 = vm.call(&mut (), make, &[]).unwrap();
        assert_eq!(vm.type_name(o2), "Mk");
    }
}

#[test]
fn compile_errors_of_every_file_are_reported_with_notes_on_import_lines() {
    let files: Vec<(String, String)> = [
        ("main.murka", "import \"a\"\nimport \"b\"\n"),
        ("a.murka", "x = nope_a\n"),
        ("b.murka", "import \"a\"\ny = nope_b\n"),
    ]
    .iter()
    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
    .collect();
    let (mut vm, out) = mvm(&files, false);
    match vm.load_module(&mut (), "main") {
        Err(MurkaError::Compile(d)) => {
            let msgs: Vec<_> = d.iter().map(|d| d.message.as_str()).collect();
            assert_eq!(
                msgs,
                vec!["undefined name 'nope_a'", "undefined name 'nope_b'"]
            );
            let text = MurkaError::Compile(d).render(vm.sources());
            assert!(
                text.contains("main.murka:1:8: note: 'a.murka' is imported here"),
                "{text}"
            );
            assert!(
                text.contains("main.murka:2:8: note: 'b.murka' is imported here"),
                "{text}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(out.contents(), "");
}

#[test]
fn script_classes_extending_engine_classes_work_across_modules() {
    let files: [(&str, &str); 4] = [
        (
            "main.murka",
            "import \"actors/hero\"\nfrom \"actors/boss\" import Boss\nh = hero.Hero(\"h\")\nb = Boss(\"b\")\nh.hit(3)\nb.hit(2)\nprint(h.hp, b.hp, h.name, b.name, b is Thing, b is hero.Hero, b is Thing2)\nvar t: Thing = b\nvar u: hero.Hero = b\nprint(type(b), t == b)\n",
        ),
        (
            "actors/hero.murka",
            "class Hero extends Thing\n    func init(n)\n        self.hp = 10\n    end\n    func hit(d) self.hp -= d end\nend\n",
        ),
        (
            "actors/boss.murka",
            "import \"hero\"\nclass Boss extends hero.Hero\n    func hit(d) super.hit(d * 2) end\nend\n",
        ),
        (
            "fail.murka",
            "import \"actors/hero\"\nclass Bad extends hero.Hero\n    var hp = 3\nend\n",
        ),
    ];
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        let mut loader = murka_lang::MemoryLoader::new();
        for (p, t) in files {
            loader.insert(p, t);
        }
        vm.set_loader(Box::new(loader));
        let r = vm.load_module(&mut host, "main");
        match r {
            Err(MurkaError::Runtime(e)) => {
                // `var u: hero.Hero = b` is fine (Boss is a Hero); everything must pass.
                panic!("{}", e.render(vm.sources()));
            }
            Err(e) => panic!("{e:?}"),
            Ok(_) => {}
        }
        assert_eq!(out.contents(), "7 6   true true false\nBoss true\n");
        // A clash through a class from another module is found when the class is created.
        match vm.load_module(&mut host, "fail") {
            Err(MurkaError::Runtime(e)) => assert_eq!(
                e.message,
                "field 'hp' in class Bad clashes with property 'hp' of engine class Thing"
            ),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn operator_hooks_with_mixed_operands_errors_and_script_subclasses() {
    let out = output(
        "\
class P extends Thing end
t = Thing()
p = P()
print(t + 1, 1 + t, t + Thing(), -t)
print(t == t, t == 3, t != Thing(), t == nil)
print(p + 1, 1 + p, p + t, p + p, -p, p == p, p == t)
",
    );
    assert_eq!(
        out,
        "100 100 2 -1\ntrue false true false\n100 100 2 2 -1 true false\n"
    );
    assert_eq!(
        rt_error("class P extends Thing end\nx = P() - 1"),
        "cannot subtract things"
    );
    assert_eq!(rt_error("x = Thing() - 1"), "cannot subtract things");
    assert_eq!(rt_error("x = 1 - Thing()"), "cannot subtract things");
    let m = rt_error("x = Thing() * 2");
    assert_eq!(m, "cannot apply '*' to Thing and int");
    let m = rt_error("x = Thing() < Thing()");
    assert_eq!(m, "cannot compare Thing and Thing with '<'");
}
