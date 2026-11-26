//! M4.5 (part A): the language forms of the engine API with a test host
//! (`docs/engine-api.md` §20): smooth changes through the tween hook, statement-level calls
//! on engine objects and modules, event handler tables, keywords as member names, and the
//! host API of global variables.
//!
//! Every scenario runs twice: with the normal collector and in GC stress mode.

use murka_lang::vm::NativeHooks;
use murka_lang::{
    BufferSink, EventHandler, GcConfig, HandlerEvent, HandlerFilter, LockType, MurkaError,
    NativeClassDesc, NativeClassId, NativeHandle, NativeRef, RuntimeError, Value, Vm, VmConfig,
};

#[derive(Default)]
struct Host {
    /// What the engine was asked to do, in order.
    log: Vec<String>,
    /// Alpha of each sprite (the handle is the index).
    sprites: Vec<f64>,
    zoom: f64,
    camera_smooth: f64,
    /// Names reached through `create.class.<Name>` (the handle of a maker is the index).
    makers: Vec<String>,
    sprite: Option<NativeClassId>,
    factory: Option<NativeClassId>,
    maker: Option<NativeClassId>,
}

fn err(message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(message)
}

fn number(v: Value) -> Result<f64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i as f64),
        Value::Float(f) => Ok(f),
        _ => Err(err("expected a number")),
    }
}

fn sprite_index(h: &Host, t: NativeRef) -> Result<usize, RuntimeError> {
    usize::try_from(t.handle.0)
        .ok()
        .filter(|&i| i < h.sprites.len())
        .ok_or_else(|| err("no such sprite"))
}

fn get_alpha(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(h.sprites[sprite_index(h, t)?]))
}

fn set_alpha(_: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    let i = sprite_index(h, t)?;
    h.sprites[i] = number(v)?;
    Ok(())
}

fn sprite_jump(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let extra: Vec<String> = args[1..].iter().map(|&a| vm.display(a)).collect();
    h.log.push(format!("jump({})", extra.join(", ")));
    Ok(Value::Nil)
}

fn sprite_stop(_: &mut Vm<Host>, h: &mut Host, _: &[Value]) -> Result<Value, RuntimeError> {
    h.log.push("stop".to_owned());
    Ok(Value::Nil)
}

fn camera_reset(_: &mut Vm<Host>, h: &mut Host, _: &[Value]) -> Result<Value, RuntimeError> {
    h.log.push("camera.reset".to_owned());
    h.zoom = 1.0;
    Ok(Value::Nil)
}

/// `create.class`: a factory object whose members are class names.
fn create_member(
    vm: &mut Vm<Host>,
    h: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    if vm.as_str(name) != Some("class") {
        return Ok(None);
    }
    let factory = h.factory.ok_or_else(|| err("no factory class"))?;
    vm.new_native_object(factory, NativeHandle(0)).map(Some)
}

/// `create.class.Player`: a callable maker for the class named `Player`.
fn factory_member(
    vm: &mut Vm<Host>,
    h: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let name = vm.as_str(name).unwrap_or("?").to_owned();
    h.makers.push(name);
    let maker = h.maker.ok_or_else(|| err("no maker class"))?;
    let handle = NativeHandle((h.makers.len() - 1) as u64);
    vm.new_native_object(maker, handle).map(Some)
}

fn maker_call(
    vm: &mut Vm<Host>,
    h: &mut Host,
    t: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let class = h
        .makers
        .get(t.handle.0 as usize)
        .cloned()
        .unwrap_or_default();
    let args: Vec<String> = args.iter().map(|&a| vm.display(a)).collect();
    h.log.push(format!("create {class}({})", args.join(", ")));
    Ok(Value::Nil)
}

/// The tween hook: `[object, "property", [targets], seconds]`.
fn tween(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let [object, property, targets, seconds] = args else {
        return Err(err("tween takes 4 values"));
    };
    let seconds = number(*seconds)?;
    if seconds < 0.0 {
        return Err(err("the time of a smooth change cannot be negative"));
    }
    let object = match vm.native_ref(*object) {
        Some(r) if Some(r.class) == h.sprite => format!("sprite{}", r.handle.0),
        _ => vm.display(*object),
    };
    h.log.push(format!(
        "tween {object}.{} -> {} in {seconds}",
        vm.as_str(*property).unwrap_or("?"),
        vm.display(*targets)
    ));
    Ok(Value::Nil)
}

fn host_name(vm: &mut Vm<Host>, h: &mut Host, name: Value) -> Result<Value, RuntimeError> {
    match vm.as_str(name) {
        Some("Hero") => {
            let class = h.sprite.ok_or_else(|| err("no sprite class"))?;
            vm.new_native_object(class, NativeHandle(0))
        }
        Some(other) => Err(err(format!("there is no object named '{other}'"))),
        None => Err(err("bad name")),
    }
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
    let mut host = Host {
        sprites: vec![100.0],
        zoom: 1.0,
        ..Host::default()
    };
    let sprite = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Sprite")
                .property("alpha", LockType::Float, get_alpha, Some(set_alpha))
                .method("jump", 0, Some(1), sprite_jump)
                .method("stop", 0, Some(0), sprite_stop),
        )
        .unwrap();
    let factory = vm
        .register_native_class(NativeClassDesc::<Host>::new("Factory").hooks(NativeHooks {
            get_member: Some(factory_member),
            ..NativeHooks::default()
        }))
        .unwrap();
    let maker = vm
        .register_native_class(NativeClassDesc::<Host>::new("Maker").hooks(NativeHooks {
            call: Some(maker_call),
            ..NativeHooks::default()
        }))
        .unwrap();
    host.sprite = Some(sprite);
    host.factory = Some(factory);
    host.maker = Some(maker);
    let class = vm.native_class(sprite).unwrap();
    vm.set_prelude("Sprite", class);
    vm.register_native_module(
        NativeClassDesc::<Host>::new("camera")
            .property(
                "zoom",
                LockType::Float,
                |_, h, _| Ok(Value::Float(h.zoom)),
                Some(|_, h, _, v| {
                    h.zoom = number(v)?;
                    Ok(())
                }),
            )
            .property(
                "smooth",
                LockType::Float,
                |_, h, _| Ok(Value::Float(h.camera_smooth)),
                Some(|_, h, _, v| {
                    h.camera_smooth = number(v)?;
                    Ok(())
                }),
            )
            .method("reset", 0, Some(0), camera_reset),
        NativeHandle(0),
    )
    .unwrap();
    vm.register_native_module(
        NativeClassDesc::<Host>::new("create").hooks(NativeHooks {
            get_member: Some(create_member),
            ..NativeHooks::default()
        }),
        NativeHandle(0),
    )
    .unwrap();
    vm.set_tween_hook(Some(tween));
    vm.set_host_name_hook(Some(host_name));
    let info = vm.host_info_mut();
    info.host_names.insert("Hero".to_owned());
    for (name, min, max, by_class) in [
        ("pressed", 1, 1, false),
        ("hold", 1, 1, false),
        ("collision", 1, 2, true),
    ] {
        info.handler_events.push(HandlerEvent {
            name: name.to_owned(),
            min_filters: min,
            max_filters: max,
            by_class,
        });
    }
    (vm, host, out)
}

/// Runs `f` with a normal collector and in GC stress mode.
fn both(f: impl Fn(bool)) {
    f(false);
    f(true);
}

fn run(vm: &mut Vm<Host>, host: &mut Host, src: &str) -> Value {
    match vm.run_source(host, "main.murka", src) {
        Ok(m) => m,
        Err(e) => panic!("{src}\n{}", describe(vm, e)),
    }
}

fn describe(vm: &Vm<Host>, e: MurkaError) -> String {
    match e {
        MurkaError::Compile(d) => murka_lang::render_diagnostics(&d, vm.sources()),
        MurkaError::Runtime(e) => e.message,
        MurkaError::Load { message, .. } => message,
    }
}

fn compile_errors(vm: &mut Vm<Host>, host: &mut Host, src: &str) -> Vec<String> {
    match vm.run_source(host, "main.murka", src) {
        Err(MurkaError::Compile(d)) => d.into_iter().map(|d| d.message).collect(),
        Ok(_) => panic!("expected compile errors: {src}"),
        Err(e) => panic!("expected compile errors: {src}\n{}", describe(vm, e)),
    }
}

fn runtime_error(vm: &mut Vm<Host>, host: &mut Host, src: &str) -> String {
    match vm.run_source(host, "main.murka", src) {
        Err(MurkaError::Runtime(e)) => e.message,
        Ok(_) => panic!("expected a runtime error: {src}"),
        Err(e) => panic!("expected a runtime error: {src}\n{}", describe(vm, e)),
    }
}

#[test]
fn smooth_changes_call_the_tween_hook() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            "\
Hero.alpha.smooth = 0, 0.5
Hero.size.smooth = 200, 100, 1
camera.zoom.smooth = 3.2, 1
camera.smooth = 0.25            # a normal property of the camera module
print(camera.smooth, camera.zoom)
class Bar
    var hp = 10
    var parts = {}
    func fade()
        self.hp.smooth = 0, 2
    end
end
b = Bar()
b.fade()
b.parts.width.smooth = 1, 0
t = 0.5
Hero.alpha.smooth = t * 2, t
",
        );
        assert_eq!(out.contents(), "0.25 1.0\n");
        assert_eq!(
            host.log,
            vec![
                "tween sprite0.alpha -> [0] in 0.5",
                "tween sprite0.size -> [200, 100] in 1",
                "tween <module camera>.zoom -> [3.2] in 1",
                "tween <Bar>.hp -> [0] in 2",
                "tween {}.width -> [1] in 0",
                "tween sprite0.alpha -> [1.0] in 0.5",
            ]
        );
        // The hook's errors are script errors at the line of the smooth change.
        let message = runtime_error(&mut vm, &mut host, "x = 1\nHero.alpha.smooth = 0, -1");
        assert_eq!(message, "the time of a smooth change cannot be negative");
        // The object and the values are evaluated in order, before the hook runs.
        host.log.clear();
        run(
            &mut vm,
            &mut host,
            "\
order = []
func at(v)
    order.push(v)
    return v
end
at(Hero).alpha.smooth = at(1), at(2), at(3)
print(order)
",
        );
        assert!(
            out.contents().ends_with("[<Sprite>, 1, 2, 3]\n"),
            "{}",
            out.contents()
        );
    });
}

#[test]
fn statement_calls_on_engine_objects() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            "\
camera.zoom = 2
camera.reset
Hero.jump
Hero.jump(5)
Hero.stop()
f = Hero.stop
print(type(f))
f
create.class.Player(\"P\", 300, 300)
create.class.Enemy
",
        );
        assert_eq!(out.contents(), "func\n");
        assert_eq!(
            host.log,
            vec![
                "camera.reset",
                "jump()",
                "jump(5)",
                "stop",
                "stop",
                "create Player(P, 300, 300)",
                "create Enemy()",
            ]
        );
        assert_eq!(host.zoom, 1.0);
        // A property of an engine module is known at compile time.
        assert_eq!(
            compile_errors(&mut vm, &mut host, "camera.zoom"),
            vec!["this line does nothing: 'camera.zoom' is a value, not an action"]
        );
        // An engine object's property is found at run time.
        assert_eq!(
            runtime_error(&mut vm, &mut host, "Hero.alpha"),
            "this line does nothing: 'Hero.alpha' is a value, not an action"
        );
        // A known object name alone, and a non-callable engine object.
        assert_eq!(
            runtime_error(&mut vm, &mut host, "Hero"),
            "this line does nothing: 'Hero' is a value, not an action"
        );
        assert_eq!(
            runtime_error(&mut vm, &mut host, "create.class"),
            "this line does nothing: 'create.class' is a value, not an action"
        );
        // An engine class alone is a compile error.
        assert_eq!(
            compile_errors(&mut vm, &mut host, "Sprite"),
            vec![
                "this line does nothing: 'Sprite' is a class, not an action (write \
                 create.class.Sprite(...) to make an object)"
            ]
        );
    });
}

fn names(handlers: &[EventHandler]) -> Vec<String> {
    handlers
        .iter()
        .map(|h| {
            let kind = match h.decl.filter {
                HandlerFilter::Name => "",
                HandlerFilter::Class => ".class",
            };
            format!("{}{kind}({})", h.decl.event, h.decl.filters.join(", "))
        })
        .collect()
}

#[test]
fn event_handlers_are_tables_the_host_calls() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let module = run(
            &mut vm,
            &mut host,
            "\
taps = 0
func pressed(\"PlayButton\")
    taps += 1
    print(f\"play {taps} {event}\")
end
func pressed(\"PlayButton\")      # several handlers for one event run in order
    print(\"second\")
end
func collision.class(\"Player\", \"Enemy\")
    print(\"hit\", event)
end
func hold(\"Left\") end

class Button
    var label = \"b\"
    func pressed()                 # a callback method with the hidden event
        print(\"pressed\", self.label, event)
    end
    func hold(\"Jump\")
        print(\"hold\", self.label, event)
    end
end
class BigButton extends Button
    func collision(\"Wall\")
        print(\"wall\", self.label)
    end
end
b = BigButton()
b.label = \"big\"
b.pressed()                        # scripts may call the callback without the event
",
        );
        assert_eq!(out.contents(), "pressed big nil\n");
        let handlers = vm.module_handlers(module);
        assert_eq!(
            names(&handlers),
            vec![
                "pressed(PlayButton)",
                "pressed(PlayButton)",
                "collision.class(Player, Enemy)",
                "hold(Left)"
            ]
        );
        assert_eq!(handlers[0].decl.line, 2);
        assert!(vm.values_equal(handlers[0].owner, module));
        // The host calls handlers with the event value; a collection may run in between.
        // The event value is the host's: it keeps it rooted while it uses it.
        let event = vm.intern("tap");
        let event_root = vm.root(event);
        for h in &handlers[..3] {
            vm.call_handler(&mut host, h, None, event).unwrap();
            vm.collect_garbage();
        }
        assert_eq!(
            out.contents(),
            "pressed big nil\nplay 1 tap\nsecond\nhit tap\n"
        );
        assert!(matches!(vm.module_var(module, "taps"), Some(Value::Int(1))));
        vm.unroot(event_root);

        // Class handlers: inherited first, then the class's own; they run for an object.
        let button = vm.module_var(module, "Button").unwrap();
        let big = vm.module_var(module, "BigButton").unwrap();
        let object = vm.module_var(module, "b").unwrap();
        assert_eq!(names(&vm.class_handlers(button)), vec!["hold(Jump)"]);
        let table = vm.class_handlers(big);
        assert_eq!(names(&table), vec!["hold(Jump)", "collision(Wall)"]);
        assert!(vm.values_equal(table[1].owner, big));
        let seven = Value::Int(7);
        vm.call_handler(&mut host, &table[0], Some(object), seven)
            .unwrap();
        vm.call_handler(&mut host, &table[1], Some(object), seven)
            .unwrap();
        assert!(out.contents().ends_with("hold big 7\nwall big\n"));
        // A class handler needs its object; a module handler takes none.
        assert!(vm.call_handler(&mut host, &table[0], None, seven).is_err());
        assert!(
            vm.call_handler(&mut host, &handlers[0], Some(object), seven)
                .is_err()
        );
        // `func pressed()` in a class is a callback method (callback_mask bit).
        let mask = vm.class_callback_mask(big).unwrap();
        let bit = murka_lang::CALLBACK_NAMES
            .iter()
            .position(|&n| n == "pressed")
            .unwrap();
        assert_eq!(mask, 1 << bit);
        vm.call_method(&mut host, object, "pressed", &[Value::Int(3)])
            .unwrap();
        assert!(out.contents().ends_with("pressed big 3\n"));
    });
}

#[test]
fn event_handler_errors() {
    let (mut vm, mut host, _) = setup(false);
    assert_eq!(
        compile_errors(
            &mut vm,
            &mut host,
            "\
func presed(\"A\") end
func pressed(\"A\", \"B\") end
func pressed.class(\"A\") end
func collision(\"A\", \"B\", \"C\") end
func jump.class() end
class C
    func hold(\"A\", \"B\") end
end
"
        ),
        vec![
            "unknown event 'presed' (did you mean 'pressed'?)",
            "the event 'pressed' takes 1 name(s) in quotes, found 2",
            "the event 'pressed' has no '.class' form",
            "the event 'collision' takes 1 to 2 name(s) in quotes, found 3",
            "unknown event 'jump'",
            "the event 'hold' takes 1 name(s) in quotes, found 2",
        ]
    );
    // A handler is not a name: it does not clash with a function of the same name, and it
    // cannot be called.
    let errors = compile_errors(
        &mut vm,
        &mut host,
        "func pressed(\"A\") end\nfunc pressed(x) end\npressed(1)\nfunc hold(\"A\") end\nhold(1)",
    );
    assert_eq!(errors, vec!["undefined name 'hold'"]);
}

#[test]
fn globals_host_api() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let src = "\
global score = 0
global lives: int = 3
global best: list = [1, 2]
global const NAME = \"murka\"
score += 1
print(score, lives, best, NAME)
";
        run(&mut vm, &mut host, src);
        // Running the declarations again keeps the values (a scene script that starts
        // again does not reset its globals).
        run(&mut vm, &mut host, src);
        vm.collect_garbage();
        assert_eq!(out.contents(), "1 3 [1, 2] murka\n2 3 [1, 2] murka\n");
        let globals = vm.globals();
        let listed: Vec<String> = globals
            .iter()
            .map(|(n, v)| format!("{n}={}", vm.display(*v)))
            .collect();
        assert_eq!(
            listed,
            vec!["score=2", "lives=3", "best=[1, 2]", "NAME=murka"]
        );
        assert!(matches!(vm.global("score"), Some(Value::Int(2))));
        assert!(vm.global("nothing").is_none());

        // The host stores values with the lock check (for example a loaded save).
        vm.set_global("lives", Value::Int(7)).unwrap();
        let text = vm.intern("many");
        assert_eq!(
            vm.set_global("lives", text).unwrap_err().message,
            "cannot assign string to 'lives' (locked to int)"
        );
        assert_eq!(
            vm.set_global("NAME", text).unwrap_err().message,
            "cannot assign to constant 'NAME'"
        );
        assert_eq!(
            vm.set_global("nothing", text).unwrap_err().message,
            "there is no global 'nothing'"
        );
        // Another file sees the globals that main.murka declares.
        if let Err(e) = vm.run_source(&mut host, "other.murka", "print(lives)") {
            panic!("{}", describe(&vm, e));
        }
        assert!(out.contents().ends_with("7\n"));

        // `game.restart()`: the initializers run again.
        vm.reset_globals();
        assert!(vm.globals().is_empty());
        run(&mut vm, &mut host, src);
        assert!(out.contents().ends_with("1 3 [1, 2] murka\n"));

        // The compile-time view of the declarations.
        let decls = vm.global_declarations();
        let lives = &decls["lives"][0];
        assert_eq!(lives.ty.as_deref(), Some("int"));
        assert!(!lives.is_const);
        assert!(decls["NAME"][0].is_const);
    });
}

#[test]
fn globals_outlive_their_module() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            "global keep = [\"a\", {k: [1]}]\nglobal obj: Sprite = Hero",
        );
        // The module is replaced by one whose declarations keep the values (their
        // initializers do not run): the old module object and its constants are garbage,
        // the values stay reachable through the globals table.
        run(&mut vm, &mut host, "global keep = 0\nglobal obj: Sprite");
        vm.collect_garbage();
        vm.collect_garbage();
        let other = "print(keep, type(obj))\nobj.jump";
        if let Err(e) = vm.run_source(&mut host, "other.murka", other) {
            panic!("{}", describe(&vm, e));
        }
        assert_eq!(out.contents(), "[\"a\", {\"k\": [1]}] Sprite\n");
        assert_eq!(host.log, vec!["jump()"]);
        // A class lock is checked against the declaring module's class.
        let message = match vm.run_source(&mut host, "other.murka", "obj = 5") {
            Err(MurkaError::Runtime(e)) => e.message,
            _ => panic!("expected a runtime error"),
        };
        assert_eq!(message, "cannot assign int to 'obj' (locked to Sprite)");
    });
}
