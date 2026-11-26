//! Script subclasses may override engine (native) methods (user decision after M4);
//! `super.method()` reaches the engine version. Engine properties still cannot be redeclared
//! or shadowed by methods. Every scenario runs in normal and GC stress mode.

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
                // An engine callback implemented natively (scripts may override it).
                .method("update", 1, Some(1), |_, _, _| Ok(Value::Int(7)))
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

// ---- overriding engine methods (user decision) ---------------------------------------------------

#[test]
fn script_subclass_may_override_an_engine_method_and_call_super() {
    let out = output(
        "\
class P extends Thing
    func bump(n)
        print(\"override\", n)
        return super.bump(n * 2) + 1000
    end
end
p = P()
print(p.bump(3), p.hp)
class Q extends P
    func bump(n) return super.bump(n) + 1 end
end
print(Q().bump(1))
",
    );
    assert_eq!(out, "override 3\n1006 6\noverride 1\n1003\n");
}

#[test]
fn override_is_what_scripts_and_the_host_call() {
    let src = "\
class P extends Thing
    func bump(n) return -1 end
end
p = P()
f = p.bump
print(p.bump(5), f(5), p.hp)
";
    scenario(src, |vm, host, r, out| {
        let module = r.unwrap();
        assert_eq!(out, "-1 -1 0\n");
        // The host reaches the override through call_method too.
        let p = vm.module_var(module, "p").unwrap();
        let r = vm.call_method(host, p, "bump", &[Value::Int(5)]).unwrap();
        assert!(matches!(r, Value::Int(-1)));
    });
}

#[test]
fn override_without_super_leaves_the_engine_state_untouched_and_other_objects_use_native() {
    let out = output(
        "\
class P extends Thing
    func bump(n) return 0 end
end
t = Thing()
p = P()
t.bump(2)
p.bump(2)
print(t.hp, p.hp)
",
    );
    assert_eq!(out, "2 0\n");
}

#[test]
fn super_for_a_method_the_engine_class_lacks_is_still_an_error() {
    assert_eq!(
        rt_error("class P extends Thing\n  func init() super.nothing() end\nend\nP()"),
        "Thing has no method 'nothing'"
    );
}

#[test]
fn properties_still_cannot_be_redeclared_and_methods_cannot_shadow_properties() {
    assert_eq!(
        rt_error("class A extends Thing end\nclass B extends A\n  func hp() end\nend"),
        "method 'hp' in class B clashes with property 'hp' of engine class Thing"
    );
}

#[test]
fn overridden_engine_callbacks_are_what_the_host_calls() {
    let src = "\
class P extends Thing
    func update(dt) return super.update(dt) * 10 end
end
class Q extends Thing end
p = P()
q = Q()
t = Thing()
";
    scenario(src, |vm, host, r, _| {
        let module = r.unwrap();
        let bit = 1
            << murka_lang::vm::CALLBACK_NAMES
                .iter()
                .position(|&n| n == "update")
                .unwrap();
        let thing = vm.native_class(host.thing.unwrap()).unwrap();
        for name in ["P", "Q", "Thing"] {
            let class = vm.module_var(module, name).unwrap_or(thing);
            let mask = vm.class_callback_mask(class).unwrap();
            assert_eq!(mask & bit, bit, "{name}");
        }
        let call = |vm: &mut Vm<Host>, host: &mut Host, name: &str| {
            let obj = vm.module_var(module, name).unwrap();
            match vm.call_method(host, obj, "update", &[Value::Float(0.5)]) {
                Ok(Value::Int(i)) => i,
                other => panic!("{name}: {other:?}"),
            }
        };
        assert_eq!(call(vm, host, "p"), 70);
        assert_eq!(call(vm, host, "q"), 7);
        assert_eq!(call(vm, host, "t"), 7);
    });
}

#[test]
fn fields_and_constants_still_cannot_reuse_engine_method_names() {
    assert_eq!(
        rt_error("class A extends Thing end\nclass B extends A\n  var bump = 1\nend"),
        "field 'bump' in class B clashes with method 'bump' of engine class Thing"
    );
    assert_eq!(
        rt_error("class A extends Thing end\nclass B extends A\n  const bump = 1\nend"),
        "constant 'bump' in class B clashes with method 'bump' of engine class Thing"
    );
}
