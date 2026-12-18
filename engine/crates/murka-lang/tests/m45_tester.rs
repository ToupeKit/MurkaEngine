//! M4.5 tester: adversarial probes of names, optional self, class-body lines, statement
//! calls, packing, handlers, globals and the project index, with the same fake host as
//! `m45_names.rs` (copied: test files cannot share code).
#![allow(dead_code)]

use murka_lang::vm::NativeHooks;
use murka_lang::{
    BufferSink, GcConfig, HandlerEvent, HandlerFilter, LockType, MemoryLoader, MurkaError,
    NameDefiningCall, NameKind, NativeClassDesc, NativeClassId, NativeHandle, NativeRef,
    RootHandle, RuntimeError, Value, Vm, VmConfig,
};

/// One object of the scene.
struct Obj {
    name: String,
    x: f64,
    y: f64,
    alpha: f64,
    size: (f64, f64),
    body: Option<String>,
    texture: Option<String>,
    texture_scale: f64,
    alive: bool,
    /// The object's VM value, rooted while it is in the scene.
    value: Option<RootHandle>,
}

impl Obj {
    fn new() -> Self {
        Obj {
            name: String::new(),
            x: 0.0,
            y: 0.0,
            alpha: 100.0,
            size: (100.0, 100.0),
            body: None,
            texture: None,
            texture_scale: 1.0,
            alive: true,
            value: None,
        }
    }
}

#[derive(Default)]
struct Ids {
    object: Option<NativeClassId>,
    texture: Option<NativeClassId>,
    texture_part: Option<NativeClassId>,
    shapes: Option<NativeClassId>,
    factory: Option<NativeClassId>,
    maker: Option<NativeClassId>,
    sound: Option<NativeClassId>,
}

#[derive(Default)]
struct Host {
    objects: Vec<Obj>,
    textures: Vec<String>,
    /// (name, file, volume)
    sounds: Vec<(String, String, f64)>,
    /// Class names reached through `create.class.<Name>` (a maker's handle is the index).
    makers: Vec<String>,
    draw_fixed: bool,
    log: Vec<String>,
    ids: Ids,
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

fn arg(args: &[Value], i: usize) -> Result<f64, RuntimeError> {
    number(args.get(i).copied().unwrap_or(Value::Nil))
}

fn text(vm: &Vm<Host>, v: Value) -> Result<String, RuntimeError> {
    vm.as_str(v)
        .map(str::to_owned)
        .ok_or_else(|| err("expected a text"))
}

fn obj(h: &mut Host, t: NativeRef) -> Result<&mut Obj, RuntimeError> {
    usize::try_from(t.handle.0)
        .ok()
        .and_then(|i| h.objects.get_mut(i))
        .filter(|o| o.alive)
        .ok_or_else(|| err("the object was destroyed"))
}

fn short(f: f64) -> String {
    murka_lang::value::format_float(f)
}

// ---- GameObject ------------------------------------------------------------------------------

fn construct_object(
    _: &mut Vm<Host>,
    h: &mut Host,
    _: NativeClassId,
    _: &[Value],
) -> Result<NativeHandle, RuntimeError> {
    h.objects.push(Obj::new());
    Ok(NativeHandle((h.objects.len() - 1) as u64))
}

fn get_name(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    let name = obj(h, t)?.name.clone();
    vm.new_string(name)
}

fn get_x(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(obj(h, t)?.x))
}

fn set_x(_: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    obj(h, t)?.x = number(v)?;
    Ok(())
}

fn get_y(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(obj(h, t)?.y))
}

fn set_y(_: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    obj(h, t)?.y = number(v)?;
    Ok(())
}

fn get_alpha(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(obj(h, t)?.alpha))
}

fn set_alpha(_: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    // Values are clamped while the game runs (engine-api.md §4.3).
    obj(h, t)?.alpha = number(v)?.clamp(0.0, 100.0);
    Ok(())
}

fn get_size(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    let (w, hh) = obj(h, t)?.size;
    Ok(vm.new_list(vec![Value::Float(w), Value::Float(hh)]))
}

fn set_size(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    let items = vm
        .list_items(v)
        .ok_or_else(|| err("size takes two values: width, height"))?
        .to_vec();
    let [w, hh] = items.as_slice() else {
        return Err(err("size takes two values: width, height"));
    };
    obj(h, t)?.size = (number(*w)?, number(*hh)?);
    Ok(())
}

fn get_type(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    match obj(h, t)?.body.clone() {
        Some(body) => Ok(vm.intern(&body)),
        None => Ok(Value::Nil),
    }
}

fn set_type(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    let body = match v {
        Value::Nil => None,
        v => match vm.as_str(v) {
            Some(b @ ("dynamic" | "static" | "kinematic")) => Some(b.to_owned()),
            _ => return Err(err("type is dynamic, static, kinematic or nil")),
        },
    };
    obj(h, t)?.body = body;
    Ok(())
}

fn get_texture(vm: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    obj(h, t)?;
    let part = h
        .ids
        .texture_part
        .ok_or_else(|| err("no texture part class"))?;
    vm.new_native_part(part, t, 0)
}

fn set_texture(
    vm: &mut Vm<Host>,
    h: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let file = match vm.native_ref(v) {
        Some(r) if Some(r.class) == h.ids.texture => h.textures[r.handle.0 as usize].clone(),
        _ => return Err(err("texture takes load.texture(...)")),
    };
    obj(h, t)?.texture = Some(file);
    Ok(())
}

fn get_grounded(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Bool(obj(h, t)?.y <= 0.0))
}

fn object_jump(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = vm.native_ref(args[0]).ok_or_else(|| err("not an object"))?;
    arg(args, 1)?;
    let o = obj(h, t)?;
    if o.body.as_deref() != Some("dynamic") {
        return Err(err("jump works only on dynamic objects"));
    }
    let line = format!("{}.jump({})", o.name, vm.display(args[1]));
    h.log.push(line);
    Ok(Value::Nil)
}

fn object_move(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = vm.native_ref(args[0]).ok_or_else(|| err("not an object"))?;
    let (dx, dy) = (arg(args, 1)?, arg(args, 2)?);
    let o = obj(h, t)?;
    o.x += dx;
    o.y += dy;
    Ok(Value::Nil)
}

fn get_texture_scale(_: &mut Vm<Host>, h: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(obj(h, t)?.texture_scale))
}

fn set_texture_scale(
    _: &mut Vm<Host>,
    h: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    obj(h, t)?.texture_scale = number(v)?;
    Ok(())
}

// ---- create, load, audio, destroy, draw ---------------------------------------------------

/// A new plain object in the scene (`create.Square`, `create.Circle`).
fn new_shape(
    vm: &mut Vm<Host>,
    h: &mut Host,
    args: &[Value],
    size: (f64, f64),
) -> Result<Value, RuntimeError> {
    let name = text(vm, args[1])?;
    let mut o = Obj::new();
    o.name = name;
    o.x = arg(args, 2)?;
    o.y = arg(args, 3)?;
    o.size = size;
    h.objects.push(o);
    let index = h.objects.len() - 1;
    let class = h.ids.object.ok_or_else(|| err("no object class"))?;
    let value = vm.new_native_object(class, NativeHandle(index as u64))?;
    h.objects[index].value = Some(vm.root(value));
    Ok(value)
}

fn create_square(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let size = (arg(args, 4)?, arg(args, 5)?);
    new_shape(vm, h, args, size)
}

fn create_circle(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let d = arg(args, 4)? * 2.0;
    new_shape(vm, h, args, (d, d))
}

/// `create.class` and `create.shape`.
fn create_member(
    vm: &mut Vm<Host>,
    h: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let class = match vm.as_str(name) {
        Some("class") => h.ids.factory,
        Some("shape") => h.ids.shapes,
        _ => return Ok(None),
    };
    let class = class.ok_or_else(|| err("no factory class"))?;
    vm.new_native_object(class, NativeHandle(0)).map(Some)
}

/// `create.class.Player`: a callable maker for the class named `Player`.
fn factory_member(
    vm: &mut Vm<Host>,
    h: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let name = text(vm, name)?;
    h.makers.push(name);
    let maker = h.ids.maker.ok_or_else(|| err("no maker class"))?;
    let handle = NativeHandle((h.makers.len() - 1) as u64);
    vm.new_native_object(maker, handle).map(Some)
}

/// `create.class.Player("Player", x, y, extra...)` (engine-api.md §3.4): the class is found
/// in the whole project through the project index (its file is loaded if needed), created
/// with the extra values for `init`, then named and placed, then `ready()` runs.
fn maker_call(
    vm: &mut Vm<Host>,
    h: &mut Host,
    t: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let class_name = h.makers[t.handle.0 as usize].clone();
    let index = vm.project_index();
    let path = index
        .classes()
        .into_iter()
        .find(|(c, _)| *c == class_name)
        .map(|(_, p)| p.to_owned())
        .ok_or_else(|| err(format!("there is no class {class_name} in the project")))?;
    let module = vm
        .load_module(h, &path)
        .map_err(|e| err(format!("cannot load {path}: {e:?}")))?;
    let class = vm
        .module_var(module, &class_name)
        .ok_or_else(|| err(format!("{path} has no class {class_name}")))?;
    if args.len() < 3 {
        return Err(err("create.class.X(name, x, y, ...)"));
    }
    let name = text(vm, args[0])?;
    let (x, y) = (arg(args, 1)?, arg(args, 2)?);
    let object = vm.call(h, class, &args[3..]).map_err(RuntimeError::from)?;
    let target = vm
        .native_ref(object)
        .ok_or_else(|| err("the class is not a game object class"))?;
    let root = vm.root(object);
    let o = obj(h, target)?;
    o.name = name;
    o.x = x;
    o.y = y;
    o.value = Some(root);
    let mask = vm.class_callback_mask(class).unwrap_or(0);
    if mask & 1 != 0 {
        vm.call_method(h, object, "ready", &[])
            .map_err(RuntimeError::from)?;
    }
    Ok(object)
}

fn load_texture(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let file = text(vm, args[1])?;
    h.textures.push(file);
    let class = h.ids.texture.ok_or_else(|| err("no texture class"))?;
    vm.new_native_object(class, NativeHandle((h.textures.len() - 1) as u64))
}

fn load_audio(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let (name, file) = (text(vm, args[1])?, text(vm, args[2])?);
    h.sounds.push((name, file, 100.0));
    let class = h.ids.sound.ok_or_else(|| err("no sound class"))?;
    vm.new_native_object(class, NativeHandle((h.sounds.len() - 1) as u64))
}

/// `audio.Music`: the sound named `Music` (engine-api.md §2.4).
fn audio_member(
    vm: &mut Vm<Host>,
    h: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let name = text(vm, name)?;
    let Some(i) = h.sounds.iter().position(|s| s.0 == name) else {
        return Err(err(format!("there is no sound named '{name}'")));
    };
    let class = h.ids.sound.ok_or_else(|| err("no sound class"))?;
    vm.new_native_object(class, NativeHandle(i as u64))
        .map(Some)
}

fn sound_action(h: &mut Host, args: &[Value], vm: &Vm<Host>, what: &str) -> Value {
    if let Some(r) = vm.native_ref(args[0]) {
        let name = h.sounds[r.handle.0 as usize].0.clone();
        h.log.push(format!("sound {name}.{what}"));
    }
    Value::Nil
}

fn sound_play(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    Ok(sound_action(h, args, vm, "play"))
}

fn sound_stop(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    Ok(sound_action(h, args, vm, "stop"))
}

fn destroy_object(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let target = vm.native_ref(args[1]).ok_or_else(|| err("not an object"))?;
    let o = obj(h, target)?;
    o.alive = false;
    let line = format!("destroy {}", o.name);
    if let Some(root) = o.value.take() {
        vm.unroot(root);
    }
    h.log.push(line);
    Ok(Value::Nil)
}

fn draw_rect(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let values: Vec<String> = args[1..].iter().map(|&a| vm.display(a)).collect();
    let fixed = if h.draw_fixed { " fixed" } else { "" };
    h.log
        .push(format!("draw.rect({}){fixed}", values.join(", ")));
    Ok(Value::Nil)
}

fn rgb(vm: &mut Vm<Host>, _: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    Ok(vm.new_list(args.to_vec()))
}

/// The tween hook: `[object, "property", [targets], seconds]`.
fn tween(vm: &mut Vm<Host>, h: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let [object, property, targets, seconds] = args else {
        return Err(err("tween takes 4 values"));
    };
    let name = match vm.native_ref(*object) {
        Some(r) if Some(r.class) == h.ids.object => obj(h, r)?.name.clone(),
        _ => vm.display(*object),
    };
    let line = format!(
        "tween {name}.{} -> {} in {}",
        vm.as_str(*property).unwrap_or("?"),
        vm.display(*targets),
        vm.display(*seconds)
    );
    h.log.push(line);
    Ok(Value::Nil)
}

/// Known object names at run time: the oldest object of that name (engine-api.md §2.2).
fn host_name(vm: &mut Vm<Host>, h: &mut Host, name: Value) -> Result<Value, RuntimeError> {
    let name = text(vm, name)?;
    let found = h
        .objects
        .iter()
        .find(|o| o.alive && o.name == name)
        .and_then(|o| o.value.as_ref())
        .map(|root| vm.rooted(root));
    found.ok_or_else(|| err(format!("there is no object named '{name}' in this scene")))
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
    let alive: fn(&Host, NativeHandle) -> bool = |h, handle| {
        usize::try_from(handle.0)
            .ok()
            .and_then(|i| h.objects.get(i))
            .is_some_and(|o| o.alive)
    };
    let object = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("GameObject")
                .property("name", LockType::Str, get_name, None)
                .property("x", LockType::Float, get_x, Some(set_x))
                .property("y", LockType::Float, get_y, Some(set_y))
                .property("alpha", LockType::Float, get_alpha, Some(set_alpha))
                .property("size", LockType::Any, get_size, Some(set_size))
                .property("type", LockType::Any, get_type, Some(set_type))
                .property("texture", LockType::Any, get_texture, Some(set_texture))
                .property("isGrounded", LockType::Bool, get_grounded, None)
                .method("jump", 1, Some(1), object_jump)
                .method("move", 2, Some(2), object_move)
                .constructor(construct_object)
                .hooks(NativeHooks {
                    is_alive: Some(alive),
                    ..NativeHooks::default()
                }),
        )
        .unwrap();
    let texture = vm
        .register_native_class(NativeClassDesc::<Host>::new("Texture"))
        .unwrap();
    let texture_part = vm
        .register_native_class(NativeClassDesc::<Host>::new("TexturePart").property(
            "scale",
            LockType::Float,
            get_texture_scale,
            Some(set_texture_scale),
        ))
        .unwrap();
    let shapes = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Shapes")
                .method("Square", 5, Some(5), create_square)
                .method("Circle", 4, Some(4), create_circle),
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
    let sound = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Sound")
                .property(
                    "volume",
                    LockType::Float,
                    |_, h, t| Ok(Value::Float(h.sounds[t.handle.0 as usize].2)),
                    Some(|_, h, t, v| {
                        h.sounds[t.handle.0 as usize].2 = number(v)?;
                        Ok(())
                    }),
                )
                .method("play", 0, Some(0), sound_play)
                .method("stop", 0, Some(0), sound_stop),
        )
        .unwrap();
    host.ids = Ids {
        object: Some(object),
        texture: Some(texture),
        texture_part: Some(texture_part),
        shapes: Some(shapes),
        factory: Some(factory),
        maker: Some(maker),
        sound: Some(sound),
    };
    let class = vm.native_class(object).unwrap();
    vm.set_prelude("GameObject", class);
    let modules = [
        NativeClassDesc::<Host>::new("create")
            .method("Square", 5, Some(5), create_square)
            .method("Circle", 4, Some(4), create_circle)
            .hooks(NativeHooks {
                get_member: Some(create_member),
                ..NativeHooks::default()
            }),
        NativeClassDesc::<Host>::new("load")
            .method("texture", 1, Some(1), load_texture)
            .method("audio", 2, Some(2), load_audio),
        NativeClassDesc::<Host>::new("audio").hooks(NativeHooks {
            get_member: Some(audio_member),
            ..NativeHooks::default()
        }),
        NativeClassDesc::<Host>::new("destroy").method("object", 1, Some(1), destroy_object),
        NativeClassDesc::<Host>::new("draw")
            .property(
                "fixed",
                LockType::Bool,
                |_, h, _| Ok(Value::Bool(h.draw_fixed)),
                Some(|_, h, _, v| {
                    h.draw_fixed = matches!(v, Value::Bool(true));
                    Ok(())
                }),
            )
            .method("rect", 5, Some(5), draw_rect),
    ];
    for module in modules {
        vm.register_native_module(module, NativeHandle(0)).unwrap();
    }
    vm.register_native("RGB", 3, Some(3), rgb);
    for body in ["dynamic", "static", "kinematic"] {
        let value = vm.intern(body);
        vm.set_prelude(body, value);
    }
    vm.set_tween_hook(Some(tween));
    vm.set_host_name_hook(Some(host_name));
    let info = vm.host_info_mut();
    info.default_base = Some("GameObject".to_owned());
    info.sound_module = Some("audio".to_owned());
    info.module_callbacks = ["ready", "update", "physicsUpdate", "draw", "input"]
        .map(String::from)
        .to_vec();
    for (path, kind) in [
        ("create.Square", NameKind::Object),
        ("create.Circle", NameKind::Object),
        ("create.shape.Square", NameKind::Object),
        ("create.shape.Circle", NameKind::Object),
        ("create.class.*", NameKind::Object),
        ("load.audio", NameKind::Sound),
    ] {
        info.name_defining_calls
            .push(NameDefiningCall::new(path, 0, kind));
    }
    for (name, min, max, by_class) in [
        ("pressed", 1, 1, false),
        ("hold", 1, 1, false),
        ("released", 1, 1, false),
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

fn describe(vm: &Vm<Host>, e: &MurkaError) -> String {
    e.render(vm.sources())
}

/// Loads `main.murka` of a project made of `files`.
fn load(vm: &mut Vm<Host>, host: &mut Host, files: &[(&str, &str)]) -> Result<Value, MurkaError> {
    let mut loader = MemoryLoader::new();
    for (path, text) in files {
        loader.insert(*path, *text);
    }
    vm.set_loader(Box::new(loader));
    vm.load_module(host, "main")
}

fn run(vm: &mut Vm<Host>, host: &mut Host, files: &[(&str, &str)]) -> Value {
    match load(vm, host, files) {
        Ok(m) => m,
        Err(e) => panic!("{}", describe(vm, &e)),
    }
}

fn compile_errors(files: &[(&str, &str)]) -> Vec<String> {
    let (mut vm, mut host, _) = setup(false);
    match load(&mut vm, &mut host, files) {
        Err(MurkaError::Compile(d)) => d.into_iter().map(|d| d.message).collect(),
        Ok(_) => panic!("expected compile errors"),
        Err(e) => panic!("expected compile errors, got {}", describe(&vm, &e)),
    }
}

fn runtime_error(files: &[(&str, &str)]) -> String {
    let (mut vm, mut host, _) = setup(false);
    match load(&mut vm, &mut host, files) {
        Err(MurkaError::Runtime(e)) => e.message,
        Ok(_) => panic!("expected a runtime error"),
        Err(e) => panic!("expected a runtime error, got {}", describe(&vm, &e)),
    }
}

/// Runs the module handlers of `event` whose filter is `name`, like the engine would.
fn fire(vm: &mut Vm<Host>, host: &mut Host, module: Value, event: &str, name: &str) {
    for handler in vm.module_handlers(module) {
        let matches = handler.decl.event == event
            && handler.decl.filter == HandlerFilter::Name
            && handler.decl.filters.first().map(String::as_str) == Some(name);
        if matches {
            if let Err(e) = vm.call_handler(host, &handler, None, Value::Nil) {
                panic!("{event}(\"{name}\"): {}", e.message);
            }
        }
    }
}

/// Taps the object named `name`: its `pressed()` callback method, like the engine would.
fn press(vm: &mut Vm<Host>, host: &mut Host, name: &str) {
    let object = host
        .objects
        .iter()
        .find(|o| o.alive && o.name == name)
        .and_then(|o| o.value.as_ref())
        .map(|r| vm.rooted(r))
        .unwrap_or_else(|| panic!("no object {name}"));
    if let Err(e) = vm.call_method(host, object, "pressed", &[]) {
        panic!("pressed {name}: {}", e.message);
    }
}

fn object<'a>(host: &'a Host, name: &str) -> &'a Obj {
    host.objects
        .iter()
        .find(|o| o.name == name)
        .unwrap_or_else(|| panic!("no object {name}"))
}

/// A summary line of an object for the expected outputs.
fn describe_object(host: &Host, name: &str) -> String {
    let o = object(host, name);
    format!(
        "{name}: x={} y={} alpha={} size={}x{} type={} texture={}",
        short(o.x),
        short(o.y),
        short(o.alpha),
        short(o.size.0),
        short(o.size.1),
        o.body.as_deref().unwrap_or("nil"),
        o.texture.as_deref().unwrap_or("nil"),
    )
}

/// Outcome of loading `main.murka` as one line: `OK <output>`, `CE <msgs>` or `RE <msg>`.
fn probe(files: &[(&str, &str)]) -> String {
    let (mut vm, mut host, out) = setup(false);
    let r = load(&mut vm, &mut host, files);
    let o = out.contents();
    match r {
        Ok(_) => format!("OK {}", o.replace('\n', "|")),
        Err(MurkaError::Compile(d)) => format!(
            "CE {}",
            d.into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join(" ## ")
        ),
        Err(MurkaError::Runtime(e)) => format!("RE {} (out {})", e.message, o.replace('\n', "|")),
        Err(e) => format!("ERR {}", describe(&vm, &e)),
    }
}

/// Probes a single-file program in both GC modes; panics when they differ.
fn p1(src: &str) -> String {
    let a = probe(&[("main.murka", src)]);
    let (mut vm, mut host, out) = setup(true);
    let r = load(&mut vm, &mut host, &[("main.murka", src)]);
    let b = match r {
        Ok(_) => format!("OK {}", out.contents().replace('\n', "|")),
        Err(MurkaError::Compile(d)) => format!(
            "CE {}",
            d.into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join(" ## ")
        ),
        Err(MurkaError::Runtime(e)) => {
            format!(
                "RE {} (out {})",
                e.message,
                out.contents().replace('\n', "|")
            )
        }
        Err(e) => format!("ERR {}", describe(&vm, &e)),
    };
    assert_eq!(a, b, "gc stress differs for {src}");
    a
}

fn split_files(case: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    for line in case.lines() {
        if let Some(name) = line.strip_prefix("@@ ") {
            files.push((name.trim().to_owned(), String::new()));
        } else if let Some(last) = files.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        } else {
            files.push(("main.murka".to_owned(), format!("{line}\n")));
        }
    }
    files
}

fn outcome(files: &[(&str, &str)], stress: bool) -> String {
    let (mut vm, mut host, out) = setup(stress);
    let r = load(&mut vm, &mut host, files);
    let o = out.contents().replace('\n', "|");
    match r {
        Ok(_) => format!("OK {o}"),
        Err(MurkaError::Compile(d)) => format!(
            "CE {}",
            d.into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join(" ## ")
        ),
        Err(MurkaError::Runtime(e)) => format!("RE {} (out {o})", e.message),
        Err(e) => format!("ERR {}", describe(&vm, &e)),
    }
}

/// Probes a project given as text with `@@ file` separators, in both GC modes.
fn pp(case: &str) -> String {
    let files = split_files(case);
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let a = outcome(&refs, false);
    let b = outcome(&refs, true);
    assert_eq!(a, b, "gc stress differs for {case}");
    a
}

#[test]
fn explore() {
    let path = std::env::var("EXPLORE").unwrap_or_default();
    if path.is_empty() {
        return;
    }
    let text = std::fs::read_to_string(path).unwrap();
    for (i, case) in text.split("\n----\n").enumerate() {
        println!("=== case {i}\n{}\n--> {}\n", case.trim(), pp(case));
    }
}

// ---- tests -------------------------------------------------------------------------------------

fn events(vm: &Vm<Host>, handlers: &[murka_lang::EventHandler]) -> Vec<String> {
    let _ = vm;
    handlers
        .iter()
        .map(|h| format!("{}{:?}{:?}", h.decl.event, h.decl.filter, h.decl.filters))
        .collect()
}

#[test]
fn handlers_module_order_event_and_errors() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let module = run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
count = 0
func pressed(\"A\")
    count += 1
    print(\"first\", event, count)
end
func pressed(\"A\")
    print(\"second\", event)
end
func hold(\"B\")
    throw \"boom \" + str(event)
end
func collision.class(\"P\", \"Q\")
    print(\"coll\", event)
end
",
            )],
        );
        let hs = vm.module_handlers(module);
        assert_eq!(hs.len(), 4);
        assert_eq!(
            events(&vm, &hs),
            vec![
                "pressedName[\"A\"]",
                "pressedName[\"A\"]",
                "holdName[\"B\"]",
                "collisionClass[\"P\", \"Q\"]"
            ]
        );
        vm.call_handler(&mut host, &hs[0], None, Value::Int(5))
            .unwrap();
        vm.call_handler(&mut host, &hs[1], None, Value::Int(6))
            .unwrap();
        let e = vm
            .call_handler(&mut host, &hs[2], None, Value::Int(7))
            .unwrap_err();
        assert_eq!(e.message, "boom 7");
        vm.call_handler(&mut host, &hs[3], None, Value::Nil)
            .unwrap();
        // the VM still works after the error
        vm.call_handler(&mut host, &hs[0], None, Value::Int(8))
            .unwrap();
        assert_eq!(out.contents(), "first 5 1\nsecond 6\ncoll nil\nfirst 8 2\n");
        // a module handler given a receiver is an error, not a panic
        let r = vm.call_handler(&mut host, &hs[0], Some(Value::Nil), Value::Nil);
        assert!(r.is_err());
    });
}

#[test]
fn handlers_class_tables_inherit_and_run_with_receiver() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let module = run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
class Base
    var taps = 0
    func pressed(\"Base\")
        taps += 1
        print(\"base\", taps, event)
    end
end
class Kid extends Base
    func pressed(\"Kid\")
        x = x + 1
        print(\"kid\", x, taps)
    end
    func hold(\"H\")
        alpha = 10
    end
end
create.class.Kid(\"K\", 5, 6)
",
            )],
        );
        let class = vm.module_var(module, "Kid").unwrap();
        let hs = vm.class_handlers(class);
        assert_eq!(
            events(&vm, &hs),
            vec![
                "pressedName[\"Base\"]",
                "pressedName[\"Kid\"]",
                "holdName[\"H\"]"
            ]
        );
        let base = vm.module_var(module, "Base").unwrap();
        assert_eq!(vm.class_handlers(base).len(), 1);
        let k = host.objects.iter().find(|o| o.name == "K").unwrap();
        let obj = vm.rooted(k.value.as_ref().unwrap());
        vm.call_handler(&mut host, &hs[0], Some(obj), Value::Int(1))
            .unwrap();
        vm.call_handler(&mut host, &hs[1], Some(obj), Value::Nil)
            .unwrap();
        vm.call_handler(&mut host, &hs[2], Some(obj), Value::Nil)
            .unwrap();
        assert_eq!(out.contents(), "base 1 1\nkid 6.0 1\n");
        assert_eq!(
            host.objects.iter().find(|o| o.name == "K").unwrap().alpha,
            10.0
        );
        // no receiver for a class handler: an error, not a panic
        assert!(
            vm.call_handler(&mut host, &hs[0], None, Value::Nil)
                .is_err()
        );
    });
}

fn names(vm: &Vm<Host>) -> Vec<String> {
    vm.globals()
        .into_iter()
        .map(|(n, v)| format!("{n}={}", vm.display(v)))
        .collect()
}

#[test]
fn globals_host_api() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[
                (
                    "main.murka",
                    "\
import \"other\"
global score = 10
global const MAX = 5
global lives: int = 3
global names: list
global later
print(score, MAX, lives, names)
",
                ),
                (
                    "other.murka",
                    "global score = 99\nglobal extra = score + 1\n",
                ),
            ],
        );
        assert_eq!(out.contents(), "99 5 3 nil\n");
        assert_eq!(
            names(&vm),
            vec![
                "score=99",
                "MAX=5",
                "lives=3",
                "names=nil",
                "later=nil",
                "extra=100"
            ]
        );
        // set_global: lock checked, constants and unknown names are errors
        assert!(vm.set_global("lives", Value::Int(7)).is_ok());
        let e = vm.set_global("lives", Value::Float(1.5)).unwrap_err();
        assert_eq!(e.message, "cannot assign float to 'lives' (locked to int)");
        let e = vm.set_global("MAX", Value::Int(1)).unwrap_err();
        assert_eq!(e.message, "cannot assign to constant 'MAX'");
        let e = vm.set_global("nope", Value::Int(1)).unwrap_err();
        assert_eq!(e.message, "there is no global 'nope'");
        assert!(matches!(vm.global("lives"), Some(Value::Int(7))));
        // reset: values gone, declarations kept; a run again uses the initializers again
        vm.reset_globals();
        assert!(vm.globals().is_empty());
        assert!(vm.global("score").is_none());
        let e = vm.set_global("lives", Value::Float(1.5)).unwrap_err();
        assert_eq!(e.message, "cannot assign float to 'lives' (locked to int)");
        vm.set_global("lives", Value::Int(2)).unwrap();
        out.contents();
    });
}

#[test]
fn globals_survive_a_rerun_and_reset_reinitializes() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let src = "global c = 0\nc += 1\nglobal d = c * 10\nprint(c, d)\n";
        vm.run_source(&mut host, "s1.murka", src).unwrap();
        vm.run_source(&mut host, "s2.murka", src).unwrap();
        assert_eq!(out.contents(), "1 10\n2 10\n");
        vm.reset_globals();
        vm.run_source(&mut host, "s3.murka", src).unwrap();
        assert_eq!(out.contents(), "1 10\n2 10\n1 10\n");
    });
}

/// (program, expected outcome of `pp`); `@@ file` separates files of a project.
const CASES: &[(&str, &str)] = &[
    // ---- name resolution order
    (
        "class A\n    var hp = 1\n    func f()\n        hp = 5\n        var hp = 7\n        hp = 8\n        return [hp, self.hp]\n    end\nend\nprint(A().f())",
        "OK [8, 5]|",
    ),
    (
        "class A\n    var hp = 1\n    func f(hp)\n        hp = 5\n        return [hp, self.hp]\n    end\nend\nprint(A().f(0))",
        "OK [5, 1]|",
    ),
    (
        "speed = 1\nclass A\n    var speed = 10\n    func f()\n        speed += 1\n        return [speed, self.speed]\n    end\nend\nprint(A().f(), speed)",
        "OK [11, 11] 1|",
    ),
    (
        "global score = 100\nclass A\n    var score = 10\n    func f()\n        score += 1\n        return [score, self.score, global.score]\n    end\nend\nprint(A().f())",
        "OK [11, 11, 100]|",
    ),
    (
        "class A\n    var print = 3\n    func f()\n        print(print)\n        return self.print\n    end\nend\nprint(A().f())",
        "OK <func print>|3|",
    ),
    (
        "class A\n    var input = 3\n    func f()\n        return [input, self.input]\n    end\nend\nprint(A().f())",
        "OK [<func input>, 3]|",
    ),
    (
        "global print = 3",
        "CE 'print' is a built-in name and cannot be a global",
    ),
    (
        "global dynamic = 1",
        "CE 'dynamic' is a built-in name and cannot be a global",
    ),
    (
        "global create = 1",
        "CE 'create' is a built-in name and cannot be a global",
    ),
    ("type = 5\nprint(type)", "OK 5|"),
    (
        "class A\n    var q = 100\n    func f()\n        for q in [1,2] do\n            print(q)\n        end\n        q = 7\n        return self.q\n    end\nend\nprint(A().f())",
        "OK 1|2|7|",
    ),
    (
        "class A\n    var e = 5\n    func f()\n        try\n            throw \"boom\"\n        catch e\n            print(e.message)\n        end\n        e = 6\n        return [e, self.e]\n    end\nend\nprint(A().f())",
        "OK boom|[6, 6]|",
    ),
    (
        "class A\n    var key = 2\n    var items = [3,1,2]\n    func f()\n        items.sort(func(a) return -a * key end)\n        return items\n    end\nend\nprint(A().f())",
        "OK [3, 2, 1]|",
    ),
    (
        "class A\n    var n = 0\n    func f()\n        g = func()\n            h = func()\n                n += 1\n                return n\n            end\n            return h()\n        end\n        return [g(), g(), n]\n    end\nend\nprint(A().f())",
        "OK [1, 2, 2]|",
    ),
    (
        "class A\n    var q = 0\n    func f()\n        g = func(q)\n            q = 9\n            return q\n        end\n        return [g(1), q]\n    end\nend\nprint(A().f())",
        "OK [9, 0]|",
    ),
    (
        "class A\n    var n = 0\n    func inc()\n        n += 1\n        return n\n    end\n    func f()\n        g = inc\n        return [g(), g()]\n    end\nend\nprint(A().f())",
        "OK [1, 2]|",
    ),
    (
        "class A\n    func twice() return 2 end\nend\ntwice()",
        "CE undefined name 'twice'",
    ),
    (
        "func twice() return \"module\" end\nclass A\n    func twice() return \"method\" end\n    func f() return twice() end\nend\nprint(A().f(), twice())",
        "OK method module|",
    ),
    (
        "class A\n    func fact(n)\n        if n <= 1 then return 1 end\n        return n * fact(n - 1)\n    end\nend\nprint(A().fact(5))",
        "OK 120|",
    ),
    (
        "class A\n    var n = 0\n    func inc() n += 1 end\n    func f()\n        inc\n        inc()\n        g = inc\n        g()\n        return n\n    end\nend\nprint(A().f())",
        "OK 3|",
    ),
    (
        "class B\n    var n = 1\n    func hi() return \"B\" end\nend\nclass A extends B\n    func hi()\n        n += 1\n        return super.hi() + str(n)\n    end\n    func g()\n        super.hi\n        return hi()\n    end\nend\na = A()\nprint(a.hi(), a.hi())",
        "OK B2 B3|",
    ),
    (
        "class A\n    var n = 2\n    var l = [1]\n    var s = \"a\"\n    func f()\n        n **= 3\n        n //= 3\n        n %= 2\n        s += \"b\"\n        l[0] += 4\n        return [n, s, l]\n    end\nend\nprint(A().f())",
        "OK [0, \"ab\", [5]]|",
    ),
    (
        "class A\n    var hp = 1\n    func f()\n        hp, q = 5, 6\n        return [hp, q]\n    end\nend\nprint(A().f())",
        "OK [5, 6]|",
    ),
    (
        "class A\n    var hp = 1\n    var l = [0]\n    func f()\n        l[0], hp = 5, 6\n        hp, l[0] = hp + 1, hp\n        return [hp, l]\n    end\nend\nprint(A().f())",
        "OK [7, [6]]|",
    ),
    (
        "class A\n    var hp: int = 1\n    func f()\n        hp = \"x\"\n    end\nend\nA().f()",
        "RE cannot assign string to 'hp' (locked to int) (out )",
    ),
    (
        "class A\n    var hp: int = 1\n    func f()\n        hp = 2, 3\n    end\nend\nA().f()",
        "RE cannot assign list to 'hp' (locked to int) (out )",
    ),
    (
        "class A\n    func g()\n        later = 5\n        return self.later\n    end\nend\nprint(A().g())",
        "RE A has no field or method 'later' (out )",
    ),
    (
        "class A\n    func g()\n        return z\n    end\n    var z = 4\nend\nprint(A().g())",
        "OK 4|",
    ),
    (
        "class A\n    func g()\n        self.p = 4\n        return p\n    end\nend",
        "CE undefined name 'p'",
    ),
    (
        "class A\n    var hp = 3\n    func g(a = hp, b = a + 1) return [a, b] end\nend\nprint(A().g())",
        "OK [3, 4]|",
    ),
    (
        "class A\n    var hp = 3\n    var f = func() return hp end\nend\nprint(A().f())",
        "OK 3|",
    ),
    (
        "class A\n    var hp = 3\n    const M = hp\nend",
        "CE undefined name 'hp'",
    ),
    (
        "class A\n    func init(hp)\n        hp = hp\n    end\n    var hp = 1\nend\nprint(A(7).hp)",
        "OK 1|",
    ),
    (
        "class A\n    func range() return 4 end\n    func f()\n        for i in range(2) do print(i) end\n    end\nend\nA().f()",
        "OK 0|1|",
    ),
    (
        "class A\n    var str = 3\n    func f() return str(5) end\nend\nprint(A().f())",
        "OK 5|",
    ),
    (
        "class A\n    func f()\n        print = 5\n    end\nend",
        "CE cannot assign to the built-in name 'print' inside a method: write var print = ... for a new variable",
    ),
    (
        "class A\n    var type = \"x\"\nend",
        "CE field 'type' in class A clashes with property 'type' of engine class GameObject",
    ),
    // ---- known names, class vs object
    (
        "class Player\n    var hp = 1\nend\ncreate.class.Player(\"Player\", 1, 2)\nprint(Player.hp, Player.x)",
        "OK 1 1.0|",
    ),
    (
        "class Player\n    var hp = 1\nend\ncreate.class.Player(\"Player\", 1, 2)\nclass Kid extends Player\nend\nprint(Kid().hp)",
        "OK 1|",
    ),
    (
        "class Player\n    var hp = 1\nend\ncreate.class.Player(\"Player\", 1, 2)\nvar p: Player = Player\nprint(p.hp, Player is Player, Player() is Player)",
        "OK 1 true true|",
    ),
    (
        "class Player\n    var hp = 2\n    func clone() return Player() end\nend\ncreate.class.Player(\"Player\", 1, 2)\nprint(Player.clone().hp)",
        "OK 2|",
    ),
    (
        "class Player\nend\nPlayer",
        "CE this line does nothing: 'Player' is a class, not an action (write create.class.Player(...) to make an object)",
    ),
    (
        "class Player\nend\ncreate.class.Player(\"Player\", 1, 2)\nPlayer",
        "RE this line does nothing: 'Player' is a value, not an action (out )",
    ),
    (
        "create.Square(\"Box\", 1, 1, 1, 1)\nBox = 5\nprint(Box)",
        "OK 5|",
    ),
    (
        "create.Square(\"Box\", 1, 1, 1, 1)\nfunc f(Box) return Box end\nprint(f(3), Box.x)",
        "OK 3 1.0|",
    ),
    (
        "create.Square(\"hp\", 1, 2, 3, 3)\nclass A\n    var hp = 9\n    func f() return hp end\nend\nprint(A().f(), hp.x)",
        "OK 9 1.0|",
    ),
    (
        "create.Square(\"gg\", 1, 2, 3, 3)\nglobal gg = 4\nprint(gg)",
        "OK 4|",
    ),
    (
        "n = \"Foo\"\ncreate.Square(n, 1, 2, 3, 3)\nprint(Foo.x)",
        "CE undefined name 'Foo'",
    ),
    (
        "s = \"create.Square(\\\"Ghost\\\", 1,1,1,1)\"\nprint(Ghost)",
        "CE undefined name 'Ghost'",
    ),
    (
        "if false then\n    create.Square(\"Ghost\", 1, 1, 1, 1)\nend\nprint(Ghost)",
        "RE there is no object named 'Ghost' in this scene (out )",
    ),
    (
        "load.audio(\"Music\", \"m.wav\")\nMusic.play()\nMusic.stop\nprint(Music.volume)",
        "OK 100.0|",
    ),
    // ---- statement calls
    (
        "func hi() print(\"hi\") end\nclass C\n    var f = hi\nend\nc = C()\nc.f\n(hi)\nhi",
        "OK hi|hi|hi|",
    ),
    (
        "func hi() print(\"hi\") end\nclass C\n    var k = [hi]\nend\nc = C()\nc.k[0]",
        "CE this expression does nothing: only a call can be used as a statement",
    ),
    (
        "global g = func() print(\"gcall\") end\nglobal.g\ng",
        "OK gcall|gcall|",
    ),
    (
        "global g = 5\nglobal.g",
        "RE this line does nothing: 'global.g' is a value, not an action (out )",
    ),
    (
        "class A\n    func f() print(\"ok\") end\nend\nclass B extends A\n    func g() f end\nend\nB().g()",
        "OK ok|",
    ),
    (
        "class A\n    func f()\n        super.nothing\n    end\nend",
        "OK ",
    ),
    (
        "func wait(n) end\nwait 2 then\n    print(1)\nend",
        "CE wait 2 then: a call does not start a block; write the lines that come after it below it",
    ),
    // `x 3` is a call without parentheses (docs/m16.md §1); a dynamic variable is found
    // to be a value only at run time.
    (
        "x = 5\nx 3",
        "RE 'x' is a value, not an action: to change it write x = 3 (out )",
    ),
    ("x = 5\nx(3)", "RE cannot call int (out )"),
    (
        "var x: int = 5\nx 3",
        "CE 'x' is a value, not an action: to change it write x = 3",
    ),
    ("l = [3]\nl.pop\nprint(l)", "OK []|"),
    (
        "1",
        "CE this expression does nothing: only a call can be used as a statement",
    ),
    (
        "func hi() print(\"hi\") end\nx = 1; hi\nhi; x = 2\nprint(x)",
        "OK hi|hi|2|",
    ),
    (
        "func hi() print(\"hi\") end\nif true then hi end\nwhile false do hi end\nfor i in [1] do hi end",
        "OK hi|hi|",
    ),
    (
        "class A\n    func g() isGrounded end\nend",
        "CE this line does nothing: 'isGrounded' is a value, not an action",
    ),
    (
        "create.Square(\"A\", 1, 2, 3, 3)\nA.isGrounded",
        "RE this line does nothing: 'A.isGrounded' is a value, not an action (out )",
    ),
    (
        "draw.fixed",
        "CE this line does nothing: 'draw.fixed' is a value, not an action",
    ),
    (
        "func f(a: int)\n    a\nend\nf(1)",
        "CE this line does nothing: 'a' is a value, not an action",
    ),
    (
        "@@ main.murka\nimport \"o\"\no\n@@ o.murka\nx = 1",
        "CE this line does nothing: 'o' is a value, not an action",
    ),
    // ---- packing
    ("var s: list = 1, 2\nprint(s)", "OK [1, 2]|"),
    (
        "var n: int = 1, 2",
        "CE cannot assign list to 'n' (locked to int)",
    ),
    ("var n: any = 1, 2\nprint(n)", "OK [1, 2]|"),
    ("x = [1, 2], [3, 4]\nprint(x)", "OK [[1, 2], [3, 4]]|"),
    ("x = 1, 2\nx = x, 3\nprint(x)", "OK [[1, 2], 3]|"),
    (
        "x = 1\nx += 1, 2",
        "CE '+=' takes exactly one value (to add a list, write [a, b])",
    ),
    ("x = [0]\nx[0] = 1, 2\nprint(x)", "OK [[1, 2]]|"),
    (
        "global n: int = 0, 0",
        "CE cannot assign list to 'n' (locked to int)",
    ),
    (
        "global lst: list = 0, 0\nglobal.lst = 4, 5\nprint(lst)",
        "OK [4, 5]|",
    ),
    (
        "a, b = 1, 2, 3",
        "CE assignment has 2 target(s) but 3 value(s)",
    ),
    (
        "const O = 0, 0\nO = 1, 1",
        "CE cannot assign to constant 'O'",
    ),
    (
        "x = 1, \"a\", nil, true\nprint(x)",
        "OK [1, \"a\", nil, true]|",
    ),
    ("x = 1, 2\ny = x\ny.push(3)\nprint(x)", "OK [1, 2, 3]|"),
    (
        "class P\n    var pos = 1, 2\n    size = 3, 4\n    var l: list = 5, 6\n    const O = 0, 0\n    func f()\n        pos = 7, 8\n        return pos\n    end\nend\np = P()\nprint(p.pos, p.size, p.l, P.O, p.f())\nq = P()\nq.pos.push(9)\nprint(P().pos)",
        "OK [1, 2] [3.0, 4.0] [5, 6] [0, 0] [7, 8]|[1, 2]|",
    ),
    (
        "class P\n    var pos: int = 1, 2\nend\nP()",
        "CE cannot assign list to 'pos' (locked to int)",
    ),
    (
        "create.Square(\"A\", 1, 2, 3, 3)\nA.size = 100, 500\nA.size = 100, 500, 7",
        "RE size takes two values: width, height (out )",
    ),
    // ---- handlers (compile level)
    (
        "func pressed(\"A\")\n    print(\"A\", event)\nend\nfunc pressed(\"A\")\nend\nprint(\"ok\")",
        "OK ok|",
    ),
    (
        "func pressed(\"A\", \"B\")\nend",
        "CE the event 'pressed' takes 1 name(s) in quotes, found 2",
    ),
    (
        "func presed(\"A\")\nend",
        "CE unknown event 'presed' (did you mean 'pressed'?)",
    ),
    (
        "func pressed.class(\"A\")\nend",
        "CE the event 'pressed' has no '.class' form",
    ),
    (
        "func collision.class(\"A\", \"B\", \"C\")\nend",
        "CE the event 'collision' takes 1 to 2 name(s) in quotes, found 3",
    ),
    (
        "func pressed(\"A\") end\nprint(pressed)",
        "CE undefined name 'pressed'",
    ),
    (
        "func pressed(\"A\")\n    var event = 5\nend",
        "CE 'event' is already declared in this function",
    ),
    (
        "func update()\n    print(event)\nend",
        "CE undefined name 'event'",
    ),
    (
        "func pressed(\"A\")\n    func inner(\"B\")\n    end\nend",
        "CE event handlers are only allowed at the top level of a file or in a class",
    ),
    (
        "if true then\n    func pressed(\"A\") end\nend",
        "CE event handlers are only allowed at the top level of a file or in a class",
    ),
    (
        "class K\n    func pressed(\"A\")\n        print(self.x, event)\n    end\n    func pressed()\n        print(\"method\", event)\n    end\nend\nprint(1)",
        "OK 1|",
    ),
    // ---- globals
    ("global c = 0\nc += 1\nprint(c)", "OK 1|"),
    (
        "func f()\n    global x = 1\nend",
        "CE 'global' is only allowed at the top level of a file",
    ),
    (
        "print(global.nothing)",
        "CE there is no global 'nothing': no file declares it with 'global nothing'",
    ),
    (
        "print(g)\nglobal g = 1",
        "RE global 'g' has no value yet (its 'global' declaration has not run) (out )",
    ),
    ("func f() return g end\nglobal g = 5\nprint(f())", "OK 5|"),
    ("global g: int\nprint(g)", "OK 0|"),
    ("global x: float = 1\nprint(x, type(x))", "OK 1.0 float|"),
    (
        "global x: int = 1.5",
        "CE cannot assign float to 'x' (locked to int)",
    ),
    (
        "global g = 1\nglobal g = 2",
        "CE global 'g' is already declared in this file",
    ),
    (
        "var g = 6\nglobal g = 1",
        "CE 'g' is already declared in this module",
    ),
    (
        "global const K = 1\nglobal.K = 2",
        "CE cannot assign to constant 'K'",
    ),
    (
        "global x = [1]\nglobal.x[0] += 5\nx[0] += 1\nprint(x)",
        "OK [7]|",
    ),
    (
        "global x = 1\nglobal.x += 1\nglobal.x **= 3\nprint(x)",
        "OK 8|",
    ),
    (
        "global score = 1\nfor score in [7, 8] do\n    print(score)\nend\nprint(score)",
        "OK 7|8|1|",
    ),
    (
        "global g = 1\nfunc f()\n    var g = 5\n    g += 1\n    return [g, global.g]\nend\nprint(f())",
        "OK [6, 1]|",
    ),
    (
        "global g = 1\nclass A\n    var g = 5\n    func f() return [g, global.g] end\nend\nprint(A().f())",
        "OK [5, 1]|",
    ),
    (
        "@@ main.murka\nimport \"a\"\na.touch()\n@@ a.murka\nglobal score: int = 1\nfunc touch()\n    score = \"x\"\nend",
        "CE cannot assign string to 'score' (locked to int)",
    ),
    (
        "@@ main.murka\nimport \"b\"\nb.touch()\n@@ b.murka\nfunc touch()\n    score = \"x\"\nend\n@@ a.murka\nglobal score: int = 1",
        "CE cannot assign string to 'score' (locked to int)",
    ),
    (
        "@@ main.murka\nprint(score)\n@@ other.murka\nglobal score = 5",
        "RE global 'score' has no value yet (its 'global' declaration has not run) (out )",
    ),
    (
        "@@ main.murka\nscore = 3\nprint(score)\n@@ other.murka\nglobal score = 5",
        "OK 3|",
    ),
    (
        "@@ main.murka\nimport \"o\"\nglobal score = 1\nprint(score)\n@@ o.murka\nglobal score = 5\nprint(score)",
        "OK 5|5|",
    ),
    (
        "@@ main.murka\nimport \"o\"\nglobal score = 1\nprint(score)\n@@ o.murka\nscore = 5\nprint(score)",
        "OK 5|5|",
    ),
    (
        "@@ main.murka\nimport \"o\"\nglobal score = 1\nprint(score)\n@@ o.murka\nvar score = 5\nprint(score)",
        "OK 5|1|",
    ),
    (
        "@@ main.murka\nimport \"o\"\nglobal const score = 1\n@@ o.murka\nglobal score = 5",
        "CE 'global const score' does not match the declaration of the same global in another file ('global score'): declarations of one global must agree ## 'global score' does not match the declaration of the same global in another file ('global const score'): declarations of one global must agree",
    ),
    (
        "@@ main.murka\nglobal score = 1\nfrom \"b\" import score\n@@ b.murka\nscore = 5",
        "CE 'score' is already declared in this module",
    ),
    // ---- project index
    (
        "@@ main.murka\nfrom \"mid\" import Mid\nclass K extends Mid\n    func f() return [a, b, c] end\nend\nprint(K().f())\n@@ mid.murka\nfrom \"base\" import Base\nclass Mid extends Base\n    var b = 2\nend\n@@ base.murka\nclass Base\n    var a = 1\n    var c = 3\nend",
        "OK [1, 2, 3]|",
    ),
    (
        "@@ main.murka\nfrom \"a\" import A\ncreate.class.A(\"A\", 3, 4)\nprint(A.x, A.extra)\n@@ a.murka\nfrom \"b\" import B\nclass A extends B\nend\n@@ b.murka\nclass B\n    var extra = 7\nend",
        "OK 3.0 7|",
    ),
    (
        "@@ main.murka\ncreate.class.Q(\"Q\", 1, 2)\nprint(Q.x)\n@@ q.murka\nclass Q\n    var a = \nend\n@@ ok.murka\nclass Q\n    var a = 1\nend",
        "OK 1.0|",
    ),
    (
        "@@ main.murka\ncreate.class.Q(\"Q\", 1, 2)\n@@ q.murka\nclass Q\n    var a = \nend",
        "RE there is no class Q in the project (out )",
    ),
    (
        "@@ main.murka\nprint(Foo.x)\n@@ other.murka\ncreate.Square(\"Foo\", 1, 2, 3, 3)",
        "RE there is no object named 'Foo' in this scene (out )",
    ),
    (
        "@@ main.murka\nclass A extends B\nend\nclass B extends A\nend",
        "CE class B must be declared before class A, which extends it",
    ),
    ("class A extends A\nend", "CE class A cannot extend itself"),
];

#[test]
fn table_of_engine_form_cases() {
    let mut bad = Vec::new();
    for (src, expected) in CASES {
        let got = pp(src);
        if got != *expected {
            bad.push(format!("{src}\n  expected: {expected}\n  actual:   {got}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} case(s) differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn project_index_refresh_and_many_files() {
    both(|stress| {
        let (mut vm, mut host, _) = setup(stress);
        let mut loader = MemoryLoader::new();
        loader.insert("main.murka", "print(1)\n");
        loader.insert("old.murka", "class Old\n    var a = 1\nend\n");
        for i in 0..200 {
            loader.insert(
                format!("gen/f{i}.murka"),
                format!("global g{i} = {i}\nclass C{i} extends Old\n    var f{i} = {i}\nend\n"),
            );
        }
        vm.set_loader(Box::new(loader));
        let index = vm.project_index();
        let classes: Vec<String> = index
            .classes()
            .into_iter()
            .map(|(c, _)| c.to_owned())
            .collect();
        assert!(classes.contains(&"Old".to_owned()));
        assert!(classes.contains(&"C199".to_owned()));
        assert_eq!(classes.len(), 201);
        // a class renamed between runs
        let mut loader = MemoryLoader::new();
        loader.insert("main.murka", "print(1)\n");
        loader.insert("old.murka", "class Renamed\n    var a = 1\nend\n");
        vm.set_loader(Box::new(loader));
        let classes: Vec<String> = vm
            .project_index()
            .classes()
            .into_iter()
            .map(|(c, _)| c.to_owned())
            .collect();
        assert_eq!(classes, vec!["Renamed".to_owned()]);
        vm.refresh_project_index();
        assert_eq!(vm.project_index().classes().len(), 1);
        vm.load_module(&mut host, "main").unwrap();
    });
}

#[test]
fn index_survives_syntax_errors_and_name_changes() {
    // a file edited from broken to fixed between runs is picked up after a refresh
    let (mut vm, mut host, _) = setup(false);
    let mut loader = MemoryLoader::new();
    loader.insert("main.murka", "create.class.Q(\"Q\", 1, 2)\nprint(Q.x)\n");
    loader.insert("q.murka", "class Q\n    var a = \nend\n");
    vm.set_loader(Box::new(loader));
    assert!(vm.project_index().classes().is_empty());
    let mut loader = MemoryLoader::new();
    loader.insert("main.murka", "create.class.Q(\"Q\", 1, 2)\nprint(Q.x)\n");
    loader.insert("q.murka", "class Q\n    var a = 1\nend\n");
    vm.set_loader(Box::new(loader));
    vm.refresh_project_index();
    vm.load_module(&mut host, "main").unwrap();
}

#[test]
fn object_and_sound_with_one_name_warns() {
    let (mut vm, mut host, _) = setup(false);
    run(
        &mut vm,
        &mut host,
        &[(
            "main.murka",
            "create.Square(\"Jump\", 1, 1, 1, 1)\nload.audio(\"Jump\", \"j.wav\")\nprint(Jump.x)\nprint(audio.Jump.volume)\n",
        )],
    );
    let w: Vec<String> = vm.take_warnings().into_iter().map(|d| d.message).collect();
    assert_eq!(
        w,
        vec![
            "'Jump' is both an object and a sound; this means the object \u{2014} write audio.Jump for the sound"
        ]
    );
}

#[test]
fn locked_field_statement_is_a_compile_error_with_an_engine_base() {
    for body in ["n", "self.n"] {
        let src =
            format!("class A\n    var n: int = 0\n    func f()\n        {body}\n    end\nend\n");
        assert_eq!(
            compile_errors(&[("main.murka", &src)]),
            vec![format!(
                "this line does nothing: '{body}' is a value, not an action"
            )],
        );
    }
}

#[test]
fn statement_names_known_not_callable_are_compile_errors() {
    let value = |n: &str| format!("this line does nothing: '{n}' is a value, not an action");
    let class = "this line does nothing: 'P' is a class, not an action (write \
                 create.class.P(...) to make an object)";
    let cases = [
        (
            "@@ main.murka\nfrom \"o\" import P\nP\n@@ o.murka\nclass P\nend\n",
            class.to_owned(),
        ),
        ("create\n", value("create")),
        ("var x: int = 5\nx\n", value("x")),
    ];
    for (src, message) in cases {
        let files: Vec<(String, String)> = if let Some(rest) = src.strip_prefix("@@ ") {
            rest.split("@@ ")
                .map(|part| {
                    let (name, body) = part.split_once('\n').unwrap();
                    (name.trim().to_owned(), body.to_owned())
                })
                .collect()
        } else {
            vec![("main.murka".to_owned(), src.to_owned())]
        };
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert_eq!(compile_errors(&files), vec![message], "{src}");
    }
}

#[test]
fn method_store_error_names_the_declaring_class() {
    let src = "class B\n    func g()\n    end\nend\nclass A extends B\n    func f()\n        g = 1\n    end\nend\n";
    assert_eq!(
        compile_errors(&[("main.murka", src)]),
        vec!["cannot assign to 'g': it is a method of B"],
    );
}

#[test]
fn trailing_comma_before_a_new_statement_warns() {
    let (mut vm, mut host, _) = setup(false);
    run(
        &mut vm,
        &mut host,
        &[(
            "main.murka",
            "x = 1, 2,\nprint(x)\ny = 1,\n    2\nprint(y)\n",
        )],
    );
    let w: Vec<String> = vm.take_warnings().into_iter().map(|d| d.message).collect();
    assert_eq!(
        w,
        vec![
            "the value list continues on the next line because this line ends with ','; \
             remove the trailing ',' if this is a new statement"
        ]
    );
}
