//! M4.5 (part B): names and classes of the engine API with a test host
//! (`docs/engine-api.md` §2, §3, §20 L1–L5, L16): the project index over every file of a
//! project, known object and sound names, the class-vs-object rule, optional `self`, the
//! host's default base class, class-body property lines and callbacks that never hide
//! built-ins.
//!
//! The host is a tiny fake engine: `GameObject` objects with `x`, `y`, `alpha`, `size`,
//! `type`, a `texture` part, `isGrounded`, `jump()` and `move()`; the modules `create`
//! (with `create.class.<Name>` and `create.shape`), `load`, `audio` (sound names through a
//! dynamic member hook), `destroy` and `draw`; and the constants `dynamic`, `static` and
//! `kinematic`. The projects are the user's examples from `docs/примеры + ответы.txt` as
//! rewritten in engine-api.md §16. Every scenario runs twice: with the normal collector and
//! in GC stress mode.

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

// ---- the user's examples -------------------------------------------------------------------

/// engine-api.md §16, the two-button game, exactly as written (one file).
const TWO_BUTTONS: &str = "\
class Player
    self.texture = load.texture(\"sprites/player.jpg\")
    self.type = dynamic
end

create.class.Player(\"Player\", 300, 300)
create.shape.Square(\"InLeft\", -300, -100, 100, 100)
create.Square(\"InRight\", -150, -100, 100, 100)

func hold(\"InLeft\")
    Player.move(-5, 0)             # your: move.Player.x -= 5 (stops at walls)
end

func hold(\"InRight\")
    Player.move(5, 0)
end
";

#[test]
fn the_two_button_game_works_as_written() {
    both(|stress| {
        let (mut vm, mut host, _) = setup(stress);
        let module = run(&mut vm, &mut host, &[("main.murka", TWO_BUTTONS)]);
        for _ in 0..3 {
            fire(&mut vm, &mut host, module, "hold", "InLeft");
        }
        fire(&mut vm, &mut host, module, "hold", "InRight");
        assert_eq!(
            describe_object(&host, "Player"),
            "Player: x=290.0 y=300.0 alpha=100.0 size=100.0x100.0 type=dynamic \
             texture=sprites/player.jpg"
        );
        assert_eq!(
            describe_object(&host, "InLeft"),
            "InLeft: x=-300.0 y=-100.0 alpha=100.0 size=100.0x100.0 type=nil texture=nil"
        );
        // `class Player` without `extends` is a game object (engine-api.md §3.1).
        let class = vm.module_var(module, "Player").unwrap();
        assert!(vm.class_callback_mask(class).is_some());
        assert!(vm.take_warnings().is_empty());
    });
}

#[test]
fn the_two_button_game_with_the_class_in_its_own_file() {
    // The class file is not imported: `create.class.Player` finds it in the project, and
    // `Player` in main.murka is the object (a known name from the create call).
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let module = run(
            &mut vm,
            &mut host,
            &[
                (
                    "main.murka",
                    "\
create.class.Player(\"Player\", 300, 300)
create.Square(\"InLeft\", -300, -100, 100, 100)

func hold(\"InLeft\")
    Player.move(-5, 0)
    if Player.x < 290 then
        Player.texture.scale = 2
    end
end
print(Player.name, Player.x, Player is GameObject, Player.speed)
",
                ),
                (
                    "actors/player.murka",
                    "\
class Player
    var speed = 5
    texture = load.texture(\"sprites/player.jpg\")
    self.type = dynamic
    size = 64, 128

    func ready()
        print(\"ready\", name, x, y, speed)
    end
end
",
                ),
            ],
        );
        for _ in 0..3 {
            fire(&mut vm, &mut host, module, "hold", "InLeft");
        }
        assert_eq!(
            out.contents(),
            "ready Player 300.0 300.0 5\nPlayer 300.0 true 5\n"
        );
        assert_eq!(
            describe_object(&host, "Player"),
            "Player: x=285.0 y=300.0 alpha=100.0 size=64.0x128.0 type=dynamic \
             texture=sprites/player.jpg"
        );
        assert_eq!(object(&host, "Player").texture_scale, 2.0);
    });
}

/// engine-api.md §16, the tapping cube (without the `wait` loop, which is M4.6).
const TAPPING_CUBE: &str = "\
class Cube
    var taps = 0
    texture = load.texture(\"cube.png\")
    size = 200, 200
    self.type = dynamic

    func pressed()
        taps += 1
        alpha.smooth = 50, 0.3
        if isGrounded then
            jump(500)
        end
    end

    func collision(\"Spikes\")
        destroy.object(self)
    end
end

create.class.Cube(\"Cube\", 0, 0)
create.Square(\"Floor\", 0, -500, 720, 40).type = static

func draw()
    draw.fixed = true
    draw.rect(-340, 620, Cube.taps * 10, 20, RGB(0, 255, 0))
end
";

#[test]
fn the_tapping_cube_works_as_written() {
    both(|stress| {
        let (mut vm, mut host, _) = setup(stress);
        let module = run(&mut vm, &mut host, &[("main.murka", TAPPING_CUBE)]);
        for _ in 0..2 {
            press(&mut vm, &mut host, "Cube");
        }
        // `func draw()` is the scene's draw callback; inside, `draw` is still the module.
        let draw = vm.module_var(module, "draw").unwrap();
        vm.call(&mut host, draw, &[]).unwrap();
        // The class handler `collision("Spikes")` is in the class's handler table.
        let class = vm.module_var(module, "Cube").unwrap();
        let handlers = vm.class_handlers(class);
        assert_eq!(handlers.len(), 1);
        let cube = vm.rooted(object(&host, "Cube").value.as_ref().unwrap());
        vm.call_handler(&mut host, &handlers[0], Some(cube), Value::Nil)
            .unwrap();
        assert_eq!(
            host.log,
            vec![
                "tween Cube.alpha -> [50] in 0.3",
                "Cube.jump(500)",
                "tween Cube.alpha -> [50] in 0.3",
                "Cube.jump(500)",
                "draw.rect(-340, 620, 20, 20, [0, 255, 0]) fixed",
                "destroy Cube",
            ]
        );
        assert_eq!(object(&host, "Floor").body.as_deref(), Some("static"));
        assert_eq!(object(&host, "Cube").size, (200.0, 200.0));
    });
}

#[test]
fn the_users_class_examples_work_as_written() {
    // From docs/примеры + ответы.txt: the textured cube with taps, and the jumping player.
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[
                (
                    "main.murka",
                    "\
class Object
    var taps = 0
    self.texture = load.texture(\"path/to/file.png\")
    self.size = 200, 200
    func pressed()
        taps += 1
    end
end

class Player
    self.type = dynamic
    func pressed()
        self.jump(500)
    end
end

create.class.Object(\"Box\", 0, 0)
create.class.Player(\"Player\", 100, 0)
",
                ),
                (
                    "hud.murka",
                    "func show()\n    print(Box.taps, Player.type)\nend\n",
                ),
            ],
        );
        press(&mut vm, &mut host, "Box");
        press(&mut vm, &mut host, "Box");
        press(&mut vm, &mut host, "Player");
        let hud = vm.load_module(&mut host, "hud").unwrap();
        let show = vm.module_var(hud, "show").unwrap();
        vm.call(&mut host, show, &[]).unwrap();
        assert_eq!(out.contents(), "2 dynamic\n");
        assert_eq!(host.log, vec!["Player.jump(500)"]);
        assert_eq!(
            describe_object(&host, "Box"),
            "Box: x=0.0 y=0.0 alpha=100.0 size=200.0x200.0 type=nil texture=path/to/file.png"
        );
    });
}

// ---- L1: the project index -----------------------------------------------------------------

#[test]
fn the_project_index_covers_files_that_are_not_imported() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let files = [
            (
                "main.murka",
                "\
score = 5                       # the global of scores.murka (not imported)
func add(n)
    score += n
end
add(2)
print(score, global.score)
",
            ),
            ("scores.murka", "global score = 0\nglobal const MAX = 10\n"),
            ("broken.murka", "this does not parse ((("),
            (
                "levels/one.mpl",
                "create.Circle(\"Coin\", 0, 0, 5)\nclass Level end\n",
            ),
        ];
        run(&mut vm, &mut host, &files);
        assert_eq!(out.contents(), "7 7\n");
        let index = vm.project_index();
        assert_eq!(
            index.classes(),
            vec![("Level", "levels/one.mpl")],
            "files that do not parse are left out"
        );
        assert!(index.object_names().contains("Coin"));
        assert_eq!(
            index.paths(),
            vec!["<core>", "levels/one.mpl", "main.murka", "scores.murka"]
        );
        // A module loaded later keeps the global's value (its initializer does not run).
        vm.load_module(&mut host, "scores").unwrap();
        assert!(matches!(vm.global("score"), Some(Value::Int(7))));
    });
    // A global of another file is a global here too: a constant cannot be assigned.
    assert_eq!(
        compile_errors(&[
            ("main.murka", "MAX = 1"),
            ("scores.murka", "global const MAX = 10"),
        ]),
        vec!["cannot assign to constant 'MAX'"]
    );
    // Reading it before its declaration ran is a run-time error.
    assert_eq!(
        runtime_error(&[
            ("main.murka", "print(MAX)"),
            ("scores.murka", "global const MAX = 10"),
        ]),
        "global 'MAX' has no value yet (its 'global' declaration has not run)"
    );
}

#[test]
fn members_of_parents_in_other_files_are_known() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[
                (
                    "main.murka",
                    "\
import \"actors/base\"
from \"actors/base\" import Walker
class Hero extends base.Actor
    hp = 50                      # sets the inherited field: no new field
    func hit(n)
        hp -= n                  # self.hp
        log.push(n)              # self.log, declared in actors/base.murka
        return label()           # self.label()
    end
end
class Ghost extends Walker
    func ready()
        steps = 3                # self.steps (Walker's field)
        x = 7                    # self.x (GameObject, the default base)
    end
end
h = Hero()
print(h.hit(5), h.hp, h.log)
create.class.Ghost(\"Ghost\", 1, 2)
print(Ghost.steps, Ghost.x)
",
                ),
                (
                    "actors/base.murka",
                    "\
class Actor
    var hp = 100
    var log = []
    func label()
        return f\"hp {hp}\"
    end
end
class Walker
    var steps = 0
end
",
                ),
            ],
        );
        assert_eq!(out.contents(), "hp 45 45 [5]\n3 7.0\n");
    });
}

// ---- L2: known names -----------------------------------------------------------------------

#[test]
fn class_and_object_with_the_same_name() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
class Player
    const MAX_HP = 3
    var hp = 1
end
class Boss extends Player end     # after extends: the class
create.class.Player(\"Player\", 0, 0)
p = Player()                      # a direct call: the class
var q: Player = p                 # a lock type: the class
print(p is Player, Player is Player, Player == p, Player.MAX_HP, Player.hp)
print(type(Player), Player.name, Boss() is Player)
",
            )],
        );
        assert_eq!(out.contents(), "true true false 3 1\nPlayer Player true\n");
    });
}

#[test]
fn sounds_and_objects_by_name() {
    // The sounds are loaded by an imported file first (a sound name is known from any file,
    // but the sound exists only once load.audio ran).
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[
                (
                    "main.murka",
                    "\
import \"sounds\"
create.Square(\"Jump\", 0, 0, 10, 10)
Music.volume = 80               # a sound: no object is named Music
Music.stop
audio.Jump.play                 # always the sound
Jump.x = 4                      # the object (with a warning)
print(Music.volume, Jump.x)
",
                ),
                (
                    "sounds.murka",
                    "load.audio(\"Music\", \"music.mp3\")\nload.audio(\"Jump\", \"jump.wav\")\n",
                ),
            ],
        );
        assert_eq!(out.contents(), "80.0 4.0\n");
        assert_eq!(host.log, vec!["sound Music.stop", "sound Jump.play"]);
        let warnings: Vec<(u32, String)> = vm
            .take_warnings()
            .into_iter()
            .map(|d| (d.loc.line, d.message))
            .collect();
        let message = "'Jump' is both an object and a sound; this means the object — write \
                       audio.Jump for the sound";
        assert_eq!(
            warnings,
            vec![(6, message.to_owned()), (7, message.to_owned())]
        );
    });
}

#[test]
fn unknown_names_stay_errors_with_hints() {
    assert_eq!(
        compile_errors(&[
            ("main.murka", "Plyaer.x = 1\nprint(Musik)"),
            (
                "scene.murka",
                "create.class.Player(\"Player\", 0, 0)\nload.audio(\"Music\", \"m.mp3\")",
            ),
        ]),
        vec![
            "undefined name 'Plyaer' (did you mean 'Player'?)",
            "undefined name 'Musik' (did you mean 'Music'?)",
        ]
    );
    // A name made at run time is not known: find.object(...) is the way (engine-api.md §2.1).
    assert_eq!(
        compile_errors(&[(
            "main.murka",
            "create.Square(f\"E{1}\", 0, 0, 1, 1)\nE1.x = 1"
        )]),
        vec!["undefined name 'E1'"]
    );
    // A known name of a destroyed object is a run-time error.
    assert_eq!(
        runtime_error(&[(
            "main.murka",
            "b = create.Square(\"B\", 0, 0, 1, 1)\ndestroy.object(b)\nB.x = 1"
        )]),
        "there is no object named 'B' in this scene"
    );
}

// ---- L3: optional self ---------------------------------------------------------------------

#[test]
fn optional_self_rules() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
speed = 1                          # a module variable with a member's name
class Ball
    var speed = 10
    var bounces = 0
    const LIMIT = 3

    func hit(x)                    # the parameter hides the property
        var y = x * 2              # a new local named like a property
        speed += x                 # self.speed (members come before module names)
        alpha = 40                 # self.alpha
        bounces += 1
        return [x, y, self.y, speed, LIMIT]
    end

    func kinds()
        var x = 5                  # var makes a local named like a property
        return [type(\"t\"), self.type, x, self.x]    # type(...) is the built-in
    end

    func later()
        return func()
            bounces += 1           # members work in functions inside methods
            return bounces
        end
    end

    func bump()
        move(1, 2)                 # self.move(1, 2)
        bounce                     # self.bounce()
    end

    func bounce()
        bounces += 10
    end
end
create.class.Ball(\"Ball\", 0, 0)
print(Ball.hit(4), Ball.alpha, speed)
print(Ball.kinds())
f = Ball.later()
print(f(), f())
Ball.bump()
print(Ball.x, Ball.y, Ball.bounces)
",
            )],
        );
        assert_eq!(
            out.contents(),
            "[4, 8, 0.0, 14, 3] 40.0 1\n[\"string\", nil, 5, 0.0]\n2 3\n1.0 2.0 13\n"
        );
    });
}

#[test]
fn optional_self_errors() {
    let cases = [
        (
            "class A\n    func f()\n        type = kinematic\n    end\nend",
            "'type' is a built-in name, so it does not mean self.type here: write \
             self.type = ... to set the property, or var type = ... for a new variable",
        ),
        (
            "class A\n    func f()\n        print = 1\n    end\nend",
            "cannot assign to the built-in name 'print' inside a method: write var print = \
             ... for a new variable",
        ),
        (
            "class A\n    func f()\n        jump = 1\n    end\nend",
            "cannot assign to 'jump': it is a method of A",
        ),
        (
            "class A\n    const K = 1\n    func f()\n        K = 2\n    end\nend",
            "cannot assign to constant 'K'",
        ),
        (
            "class A\n    func f()\n        isGrounded = true\n    end\nend",
            "cannot assign to 'isGrounded': it is a read-only property of A",
        ),
        (
            "class A\n    func f()\n        isGrounded\n    end\nend",
            "this line does nothing: 'isGrounded' is a value, not an action",
        ),
        (
            "class A\n    func f()\n        alpha.smooth += 1\n    end\nend",
            "a smooth change is written with '=': object.property.smooth = value, seconds",
        ),
        (
            "class A\n    func f()\n        alpha.smooth = 1\n    end\nend",
            "a smooth change needs the new value and the time in seconds: \
             object.property.smooth = value, seconds",
        ),
        (
            "class A\n    var health = 1\n    func f()\n        return helth\n    end\nend",
            "undefined name 'helth' (did you mean 'health'?)",
        ),
    ];
    for (src, message) in cases {
        assert_eq!(
            compile_errors(&[("main.murka", src)]),
            vec![message],
            "{src}"
        );
    }
    // `jump` alone calls self.jump() with no value: the engine method wants one.
    assert_eq!(
        runtime_error(&[(
            "main.murka",
            "class A\n    func f()\n        jump\n    end\nend\nA().f()"
        )]),
        "GameObject.jump() takes 1 argument but 0 were given"
    );
}

#[test]
fn optional_self_without_a_host() {
    // `murka script`: plain classes, and the same rule for their fields and methods.
    for stress in [false, true] {
        let mut vm: Vm<()> = Vm::new(VmConfig {
            gc: GcConfig {
                stress,
                ..GcConfig::default()
            },
            ..VmConfig::default()
        });
        let out = BufferSink::new();
        vm.set_output(Box::new(out.clone()));
        let r = vm.run_source(
            &mut (),
            "main.murka",
            "\
class Counter
    var n = 0
    func add(k)
        n += k
        total = n * 2
        return total
    end
    func twice()
        add(1)
        return add(1)
    end
end
c = Counter()
print(c.twice(), c.n, type(c))
",
        );
        r.unwrap();
        assert_eq!(out.contents(), "4 2 Counter\n");
    }
}

// ---- L4, L5: default base and class-body lines -------------------------------------------------

#[test]
fn class_bodies_set_properties_and_reject_code() {
    assert_eq!(
        compile_errors(&[(
            "main.murka",
            "\
class A
    print(1)
    if true then
        x = 1
    end
    x += 1
    self.x.smooth = 1, 2
end
"
        )]),
        vec![
            "only fields, constants, methods and property settings are allowed in a class \
             body: put this code into func ready()";
            4
        ]
    );
    assert_eq!(
        compile_errors(&[(
            "main.murka",
            "class A\n    jump = 5\n    texture = load.texture(\"a.png\")\nend"
        )]),
        vec!["cannot set 'jump' in the class body: it is a method of the class"]
    );
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
class Base
    var hp = 1
    alpha = 50                     # GameObject's alpha for every Base
end
class Kid extends Base
    hp = 2                         # the inherited field's default
    type = dynamic                 # the property, although type is a built-in name
    self.hp = hp + 1               # a member: set after hp = 2
    var mood = \"ok\"
    self.extra = 1                 # not a member: a new field
    func init(n)
        print(\"init\", hp, alpha, self.type, n)    # bare type is the built-in
    end
end
k = Kid(9)
print(k.hp, k.extra, k.mood, k is GameObject, Base().hp)
",
            )],
        );
        assert_eq!(out.contents(), "init 3 50.0 dynamic 9\n3 1 ok true 1\n");
    });
}

#[test]
fn callbacks_do_not_hide_built_ins() {
    both(|stress| {
        let (mut vm, mut host, out) = setup(stress);
        let module = run(
            &mut vm,
            &mut host,
            &[(
                "main.murka",
                "\
func draw()
    draw.rect(1, 2, 3, 4, nil)
end
func input(event)
    print(\"input\", event, input())
end
func update(dt)
    print(\"update\", dt)
end
update(1)                        # not a built-in: a normal function
",
            )],
        );
        for name in ["draw", "input"] {
            let f = vm.module_var(module, name).unwrap();
            vm.call(
                &mut host,
                f,
                &[Value::Int(7)][..usize::from(name == "input")],
            )
            .unwrap();
        }
        assert_eq!(out.contents(), "update 1\ninput 7 nil\n");
        assert_eq!(host.log, vec!["draw.rect(1, 2, 3, 4, nil)"]);
    });
    assert_eq!(
        compile_errors(&[("main.murka", "func draw() end\ndraw = 1")]),
        vec!["cannot assign to 'draw': top-level functions are constant"]
    );
    // Without a host nothing changes: the function hides the built-in.
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.run_source(&mut (), "t", "func input() return 5 end\nprint(input())")
        .unwrap();
    assert_eq!(out.contents(), "5\n");
}
