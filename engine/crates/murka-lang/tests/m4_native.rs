//! M4: the native interface with a test host (`docs/murkapl.md` §24, `docs/engine-api.md`
//! §19). The host has a tiny "scene" of sprites and exercises every hook: engine modules with
//! settable properties and constants, engine classes with properties, methods, constructors
//! and inheritance, script classes that extend an engine class, identity, dead handles,
//! parts, dynamic member / call / index hooks, the host-name hook, finalizers, compile-time
//! host information, an engine value type with operator hooks, and callbacks.
//!
//! Every scenario runs twice: with the normal collector and in GC stress mode.

use std::collections::HashMap;

use murka_lang::ops::ArithOp;
use murka_lang::vm::{NativeGetter, NativeHooks};
use murka_lang::{
    BufferSink, GcConfig, HandlerEvent, LockType, MurkaError, NameDefiningCall, NameKind,
    NativeClassDesc, NativeClassId, NativeHandle, NativeOp, NativeRef, RootHandle, RuntimeError,
    Value, Vm, VmConfig,
};

#[derive(Debug, Clone)]
struct Sprite {
    x: f64,
    y: f64,
    name: String,
    scale: f64,
    color: [i64; 3],
    text: String,
    touching: String,
}

impl Sprite {
    fn new(name: &str) -> Self {
        Sprite {
            x: 0.0,
            y: 0.0,
            name: name.to_owned(),
            scale: 1.0,
            color: [255, 255, 255],
            text: String::new(),
            touching: "wall".to_owned(),
        }
    }
}

#[derive(Default)]
struct Ids {
    sprite: Option<NativeClassId>,
    text: Option<NativeClassId>,
    texture: Option<NativeClassId>,
    color: Option<NativeClassId>,
    query: Option<NativeClassId>,
    sound: Option<NativeClassId>,
    touch_point: Option<NativeClassId>,
    v2: Option<NativeClassId>,
}

#[derive(Default)]
struct Host {
    /// Slots are never reused, so a handle is just the index (a real engine adds a
    /// generation).
    sprites: Vec<Option<Sprite>>,
    /// The scene: sprites whose VM object is rooted (identity).
    roots: HashMap<u64, RootHandle>,
    finalized: Vec<(NativeClassId, u64)>,
    created: u32,
    paused: bool,
    score: i64,
    restarts: u32,
    sounds: Vec<String>,
    played: Vec<String>,
    store: HashMap<String, i64>,
    touches: Vec<(f64, f64)>,
    ids: Ids,
}

fn err(message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(message)
}

fn id(class: Option<NativeClassId>) -> Result<NativeClassId, RuntimeError> {
    class.ok_or_else(|| err("class not registered"))
}

impl Host {
    fn sprite(&mut self, handle: NativeHandle) -> Result<&mut Sprite, RuntimeError> {
        usize::try_from(handle.0)
            .ok()
            .and_then(|i| self.sprites.get_mut(i))
            .and_then(Option::as_mut)
            .ok_or_else(|| err("no such sprite"))
    }

    fn add_sprite(&mut self, sprite: Sprite) -> NativeHandle {
        self.sprites.push(Some(sprite));
        NativeHandle((self.sprites.len() - 1) as u64)
    }

    fn by_name(&self, name: &str) -> Option<u64> {
        self.roots.keys().copied().find(|&h| {
            self.sprites
                .get(h as usize)
                .and_then(Option::as_ref)
                .is_some_and(|s| s.name == name)
        })
    }
}

fn number(vm: &Vm<Host>, v: Value) -> Result<f64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i as f64),
        Value::Float(f) => Ok(f),
        _ => Err(err(format!("expected a number, got {}", vm.type_name(v)))),
    }
}

fn text(vm: &Vm<Host>, v: Value) -> Result<String, RuntimeError> {
    vm.as_str(v)
        .map(str::to_owned)
        .ok_or_else(|| err(format!("expected a string, got {}", vm.type_name(v))))
}

fn this(vm: &Vm<Host>, v: Value) -> Result<NativeRef, RuntimeError> {
    vm.native_ref(v).ok_or_else(|| err("not an engine object"))
}

// ---- Sprite ------------------------------------------------------------------------------------

fn sprite_new(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeClassId,
    args: &[Value],
) -> Result<NativeHandle, RuntimeError> {
    let name = match args.first() {
        Some(&v) => text(vm, v)?,
        None => String::new(),
    };
    Ok(host.add_sprite(Sprite::new(&name)))
}

fn get_x(_: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(host.sprite(t.handle)?.x))
}

fn set_x(_: &mut Vm<Host>, host: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    // The lock type (float) already converted ints.
    let Value::Float(f) = v else {
        return Err(err("x must be a float"));
    };
    host.sprite(t.handle)?.x = f;
    Ok(())
}

fn get_y(_: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(host.sprite(t.handle)?.y))
}

fn set_y(_: &mut Vm<Host>, host: &mut Host, t: NativeRef, v: Value) -> Result<(), RuntimeError> {
    let Value::Float(f) = v else {
        return Err(err("y must be a float"));
    };
    host.sprite(t.handle)?.y = f;
    Ok(())
}

fn get_name(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    let name = host.sprite(t.handle)?.name.clone();
    vm.new_string(name)
}

fn set_name(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let name = text(vm, v)?;
    host.sprite(t.handle)?.name = name;
    Ok(())
}

fn get_id(_: &mut Vm<Host>, _: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Int(t.handle.0 as i64))
}

fn get_texture(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    vm.new_native_part(id(host.ids.texture)?, t, 1)
}

fn get_color(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    vm.new_native_part(id(host.ids.color)?, t, 2)
}

fn set_color(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let items = vm
        .list_items(v)
        .ok_or_else(|| err("color must be a list"))?
        .to_vec();
    let [r, g, b] = items.as_slice() else {
        return Err(err("color needs 3 values"));
    };
    let mut rgb = [0; 3];
    for (slot, &c) in rgb.iter_mut().zip([r, g, b].iter()) {
        *slot = (number(vm, *c)? as i64).clamp(0, 255);
    }
    host.sprite(t.handle)?.color = rgb;
    Ok(())
}

fn get_touching(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    vm.new_native_part(id(host.ids.query)?, t, 0)
}

fn sprite_move(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = this(vm, args[0])?;
    let (dx, dy) = (number(vm, args[1])?, number(vm, args[2])?);
    let s = host.sprite(t.handle)?;
    s.x += dx;
    s.y += dy;
    Ok(Value::Nil)
}

/// Frees the engine object now (like `destroy.object`): later uses are "freed" errors.
fn sprite_destroy(
    vm: &mut Vm<Host>,
    host: &mut Host,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let t = this(vm, args[0])?;
    if let Some(slot) = host.sprites.get_mut(t.handle.0 as usize) {
        *slot = None;
    }
    if let Some(root) = host.roots.remove(&t.handle.0) {
        vm.unroot(root);
    }
    Ok(Value::Nil)
}

fn sprite_alive(host: &Host, handle: NativeHandle) -> bool {
    host.sprites
        .get(handle.0 as usize)
        .is_some_and(Option::is_some)
}

fn sprite_finalize(host: &mut Host, class: NativeClassId, handle: NativeHandle) {
    host.finalized.push((class, handle.0));
    if let Some(slot) = host.sprites.get_mut(handle.0 as usize) {
        *slot = None;
    }
}

fn sprite_created(_: &mut Vm<Host>, host: &mut Host, _: NativeRef) -> Result<(), RuntimeError> {
    host.created += 1;
    Ok(())
}

fn get_text(vm: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    let s = host.sprite(t.handle)?.text.clone();
    vm.new_string(s)
}

fn set_text(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let s = text(vm, v)?;
    host.sprite(t.handle)?.text = s;
    Ok(())
}

// ---- parts -------------------------------------------------------------------------------------

fn get_scale(_: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Float(host.sprite(t.handle)?.scale))
}

fn set_scale(
    _: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let Value::Float(f) = v else {
        return Err(err("scale must be a float"));
    };
    host.sprite(t.handle)?.scale = f;
    Ok(())
}

fn channel(name: &str) -> usize {
    match name {
        "r" => 0,
        "g" => 1,
        _ => 2,
    }
}

fn color_getter(i: usize) -> NativeGetter<Host> {
    match i {
        0 => |_, host, t| Ok(Value::Int(host.sprite(t.handle)?.color[0])),
        1 => |_, host, t| Ok(Value::Int(host.sprite(t.handle)?.color[1])),
        _ => |_, host, t| Ok(Value::Int(host.sprite(t.handle)?.color[2])),
    }
}

fn set_channel(host: &mut Host, t: NativeRef, i: usize, v: Value) -> Result<(), RuntimeError> {
    let Value::Int(c) = v else {
        return Err(err("color channels are ints"));
    };
    // Out-of-range values are clamped (engine-api.md §4.3).
    host.sprite(t.handle)?.color[i] = c.clamp(0, 255);
    Ok(())
}

/// `obj.touching("wall")` and `obj.touching.by_name("wall")`: a callable part with a member.
fn query_call(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let [what] = args else {
        return Err(err("touching() takes 1 argument"));
    };
    let what = text(vm, *what)?;
    let touching = host.sprite(t.handle)?.touching.clone();
    let hit = match t.part {
        Some(0) => touching == what,
        _ => touching.eq_ignore_ascii_case(&what),
    };
    Ok(Value::Bool(hit))
}

fn query_member(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    if vm.as_str(name) == Some("ignore_case") {
        return Ok(Some(vm.new_native_part(id(host.ids.query)?, t, 1)?));
    }
    Ok(None)
}

// ---- value type V2 -----------------------------------------------------------------------------

fn pack(x: f32, y: f32) -> NativeHandle {
    NativeHandle(u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32))
}

fn unpack(h: NativeHandle) -> (f32, f32) {
    (
        f32::from_bits(h.0 as u32),
        f32::from_bits((h.0 >> 32) as u32),
    )
}

fn v2_new(
    vm: &mut Vm<Host>,
    _: &mut Host,
    _: NativeClassId,
    args: &[Value],
) -> Result<NativeHandle, RuntimeError> {
    let [x, y] = args else {
        return Err(err("V2() takes 2 arguments"));
    };
    Ok(pack(number(vm, *x)? as f32, number(vm, *y)? as f32))
}

fn v2_of(vm: &Vm<Host>, host: &Host, v: Value) -> Option<(f32, f32)> {
    vm.native_ref(v)
        .filter(|t| Some(t.class) == host.ids.v2)
        .map(|t| unpack(t.handle))
}

fn v2_value(vm: &mut Vm<Host>, host: &Host, x: f32, y: f32) -> Result<Value, RuntimeError> {
    vm.new_native_object(id(host.ids.v2)?, pack(x, y))
}

fn v2_op(
    vm: &mut Vm<Host>,
    host: &mut Host,
    op: NativeOp,
    a: Value,
    b: Value,
) -> Result<Option<Value>, RuntimeError> {
    let (p, q) = (v2_of(vm, host, a), v2_of(vm, host, b));
    let scalar = |v: Value| match v {
        Value::Int(i) => Some(i as f32),
        Value::Float(f) => Some(f as f32),
        _ => None,
    };
    let r = match (op, p, q) {
        (NativeOp::Arith(ArithOp::Add), Some(p), Some(q)) => (p.0 + q.0, p.1 + q.1),
        (NativeOp::Arith(ArithOp::Sub), Some(p), Some(q)) => (p.0 - q.0, p.1 - q.1),
        (NativeOp::Arith(ArithOp::Mul), Some(p), None) => match scalar(b) {
            Some(k) => (p.0 * k, p.1 * k),
            None => return Ok(None),
        },
        (NativeOp::Arith(ArithOp::Mul), None, Some(q)) => match scalar(a) {
            Some(k) => (q.0 * k, q.1 * k),
            None => return Ok(None),
        },
        (NativeOp::Neg, Some(p), _) => (-p.0, -p.1),
        (NativeOp::Eq, p, q) => return Ok(Some(Value::Bool(p.is_some() && p == q))),
        _ => return Ok(None),
    };
    v2_value(vm, host, r.0, r.1).map(Some)
}

// ---- modules -----------------------------------------------------------------------------------

fn game_restart(_: &mut Vm<Host>, host: &mut Host, _: &[Value]) -> Result<Value, RuntimeError> {
    host.restarts += 1;
    Ok(Value::Nil)
}

fn audio_member(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name) else {
        return Ok(None);
    };
    match host.sounds.iter().position(|s| s == name) {
        Some(i) => Ok(Some(
            vm.new_native_object(id(host.ids.sound)?, NativeHandle(i as u64))?,
        )),
        None => Ok(None),
    }
}

fn sound_play(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = this(vm, args[0])?;
    let name = host
        .sounds
        .get(t.handle.0 as usize)
        .cloned()
        .ok_or_else(|| err("no such sound"))?;
    host.played.push(name);
    Ok(Value::Nil)
}

fn store_get(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    Ok(vm
        .as_str(name)
        .and_then(|n| host.store.get(n))
        .map(|&i| Value::Int(i)))
}

fn store_set(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeRef,
    name: Value,
    value: Value,
) -> Result<bool, RuntimeError> {
    let (Some(name), Value::Int(i)) = (vm.as_str(name), value) else {
        return Ok(false);
    };
    host.store.insert(name.to_owned(), i);
    Ok(true)
}

fn touch_index(
    vm: &mut Vm<Host>,
    host: &mut Host,
    t: NativeRef,
    index: Value,
) -> Result<Value, RuntimeError> {
    let Value::Int(i) = index else {
        return Err(err("touch index must be an int"));
    };
    if i < 0 || i as usize >= host.touches.len() {
        return Err(err(format!("there is no finger {i}")));
    }
    vm.new_native_part(id(host.ids.touch_point)?, t, i as u32)
}

fn touch_set_index(
    vm: &mut Vm<Host>,
    host: &mut Host,
    _: NativeRef,
    index: Value,
    value: Value,
) -> Result<(), RuntimeError> {
    let Value::Int(i) = index else {
        return Err(err("touch index must be an int"));
    };
    let x = number(vm, value)?;
    let finger = host
        .touches
        .get_mut(i as usize)
        .ok_or_else(|| err(format!("there is no finger {i}")))?;
    finger.0 = x;
    Ok(())
}

fn touch_x(_: &mut Vm<Host>, host: &mut Host, t: NativeRef) -> Result<Value, RuntimeError> {
    let i = t.part.unwrap_or(0) as usize;
    Ok(Value::Float(host.touches.get(i).map_or(0.0, |f| f.0)))
}

fn touch_count(_: &mut Vm<Host>, host: &mut Host, _: NativeRef) -> Result<Value, RuntimeError> {
    Ok(Value::Int(host.touches.len() as i64))
}

fn scene_spawn(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let name = text(vm, args[1])?;
    let handle = host.add_sprite(Sprite::new(&name));
    let object = vm.new_native_object(id(host.ids.sprite)?, handle)?;
    let root = vm.root(object);
    host.roots.insert(handle.0, root);
    Ok(object)
}

fn scene_find(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let name = text(vm, args[1])?;
    Ok(host
        .by_name(&name)
        .and_then(|h| host.roots.get(&h))
        .map_or(Value::Nil, |r| vm.rooted(r)))
}

fn scene_add(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = this(vm, args[1])?;
    host.roots
        .entry(t.handle.0)
        .or_insert_with(|| vm.root(args[1]));
    Ok(Value::Nil)
}

fn scene_remove(vm: &mut Vm<Host>, host: &mut Host, args: &[Value]) -> Result<Value, RuntimeError> {
    let t = this(vm, args[1])?;
    if let Some(root) = host.roots.remove(&t.handle.0) {
        vm.unroot(root);
    }
    Ok(Value::Nil)
}

fn host_name(vm: &mut Vm<Host>, host: &mut Host, name: Value) -> Result<Value, RuntimeError> {
    let name = text(vm, name)?;
    host.by_name(&name)
        .and_then(|h| host.roots.get(&h))
        .map(|r| vm.rooted(r))
        .ok_or_else(|| err(format!("there is no object named '{name}' in this scene")))
}

// ---- setup -------------------------------------------------------------------------------------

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
        sounds: vec!["Jump".to_owned(), "Music".to_owned()],
        touches: vec![(10.0, 20.0), (30.0, 40.0)],
        ..Host::default()
    };

    let sprite_hooks = NativeHooks {
        is_alive: Some(sprite_alive),
        finalize: Some(sprite_finalize),
        on_create: Some(sprite_created),
        ..NativeHooks::default()
    };
    let max_size = vm.intern("huge");
    let sprite = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Sprite")
                .property("x", LockType::Float, get_x, Some(set_x))
                .property("y", LockType::Float, get_y, Some(set_y))
                .property("name", LockType::Str, get_name, Some(set_name))
                .property("id", LockType::Int, get_id, None)
                .property("texture", LockType::Any, get_texture, None)
                .property("color", LockType::List, get_color, Some(set_color))
                .property("touching", LockType::Any, get_touching, None)
                .method("move", 2, Some(2), sprite_move)
                .method("destroy", 0, Some(0), sprite_destroy)
                .constant("MAX_SIZE", max_size)
                .constructor(sprite_new)
                .hooks(sprite_hooks),
        )
        .unwrap();
    let text_class = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("Text")
                .parent(sprite)
                .property("text", LockType::Str, get_text, Some(set_text)),
        )
        .unwrap();
    let texture = vm
        .register_native_class(NativeClassDesc::<Host>::new("TexturePart").property(
            "scale",
            LockType::Float,
            get_scale,
            Some(set_scale),
        ))
        .unwrap();
    let color = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("ColorPart")
                .property(
                    "r",
                    LockType::Int,
                    color_getter(channel("r")),
                    Some(|_, h, t, v| set_channel(h, t, 0, v)),
                )
                .property(
                    "g",
                    LockType::Int,
                    color_getter(channel("g")),
                    Some(|_, h, t, v| set_channel(h, t, 1, v)),
                )
                .property(
                    "b",
                    LockType::Int,
                    color_getter(channel("b")),
                    Some(|_, h, t, v| set_channel(h, t, 2, v)),
                ),
        )
        .unwrap();
    let query = vm
        .register_native_class(NativeClassDesc::<Host>::new("Query").hooks(NativeHooks {
            call: Some(query_call),
            get_member: Some(query_member),
            ..NativeHooks::default()
        }))
        .unwrap();
    let sound = vm
        .register_native_class(NativeClassDesc::<Host>::new("Sound").method(
            "play",
            0,
            Some(0),
            sound_play,
        ))
        .unwrap();
    let touch_point = vm
        .register_native_class(NativeClassDesc::<Host>::new("TouchPoint").property(
            "x",
            LockType::Float,
            touch_x,
            None,
        ))
        .unwrap();
    let v2 = vm
        .register_native_class(
            NativeClassDesc::<Host>::new("V2")
                .property(
                    "x",
                    LockType::Float,
                    |_, _, t| Ok(Value::Float(f64::from(unpack(t.handle).0))),
                    None,
                )
                .property(
                    "y",
                    LockType::Float,
                    |_, _, t| Ok(Value::Float(f64::from(unpack(t.handle).1))),
                    None,
                )
                .constructor(v2_new)
                .hooks(NativeHooks {
                    operator: Some(v2_op),
                    ..NativeHooks::default()
                }),
        )
        .unwrap();
    host.ids = Ids {
        sprite: Some(sprite),
        text: Some(text_class),
        texture: Some(texture),
        color: Some(color),
        query: Some(query),
        sound: Some(sound),
        touch_point: Some(touch_point),
        v2: Some(v2),
    };
    for (name, class) in [("Sprite", sprite), ("Text", text_class), ("V2", v2)] {
        let value = vm.native_class(class).unwrap();
        vm.set_prelude(name, value);
    }

    let version = vm.intern("1.2");
    vm.register_native_module(
        NativeClassDesc::<Host>::new("game")
            .property(
                "paused",
                LockType::Bool,
                |_, h, _| Ok(Value::Bool(h.paused)),
                Some(|_, h, _, v| {
                    h.paused = v.is_truthy();
                    Ok(())
                }),
            )
            .property(
                "score",
                LockType::Int,
                |_, h, _| Ok(Value::Int(h.score)),
                Some(|_, h, _, v| {
                    if let Value::Int(i) = v {
                        h.score = i;
                    }
                    Ok(())
                }),
            )
            .property(
                "version",
                LockType::Str,
                |vm, _, _| Ok(vm.intern("1.2")),
                None,
            )
            .constant("MAX_LEVEL", Value::Int(10))
            .constant("VERSION_TEXT", version)
            .method("restart", 0, Some(0), game_restart),
        NativeHandle(0),
    )
    .unwrap();
    vm.register_native_module(
        NativeClassDesc::<Host>::new("audio").hooks(NativeHooks {
            get_member: Some(audio_member),
            ..NativeHooks::default()
        }),
        NativeHandle(0),
    )
    .unwrap();
    vm.register_native_module(
        NativeClassDesc::<Host>::new("store").hooks(NativeHooks {
            get_member: Some(store_get),
            set_member: Some(store_set),
            ..NativeHooks::default()
        }),
        NativeHandle(0),
    )
    .unwrap();
    vm.register_native_module(
        NativeClassDesc::<Host>::new("touch")
            .property("count", LockType::Int, touch_count, None)
            .hooks(NativeHooks {
                get_index: Some(touch_index),
                set_index: Some(touch_set_index),
                ..NativeHooks::default()
            }),
        NativeHandle(0),
    )
    .unwrap();
    vm.register_native_module(
        NativeClassDesc::<Host>::new("scene")
            .method("spawn", 1, Some(1), scene_spawn)
            .method("find", 1, Some(1), scene_find)
            .method("add", 1, Some(1), scene_add)
            .method("remove", 1, Some(1), scene_remove),
        NativeHandle(0),
    )
    .unwrap();
    vm.host_info_mut().host_names.insert("Hero".to_owned());
    vm.set_host_name_hook(Some(host_name));
    (vm, host, out)
}

/// Runs `src` in both collector modes; `check` sees the VM, the host and the output.
fn scenario(
    src: &str,
    check: impl Fn(&mut Vm<Host>, &mut Host, Result<Value, MurkaError>, String),
) {
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        let result = vm.run_source(&mut host, "test.murka", src);
        check(&mut vm, &mut host, result, out.contents());
    }
}

fn ok_output(src: &str) -> String {
    let mut outputs = Vec::new();
    for stress in [false, true] {
        let (mut vm, mut host, out) = setup(stress);
        if let Err(e) = vm.run_source(&mut host, "test.murka", src) {
            panic!("stress={stress}: {}", e.render(vm.sources()));
        }
        outputs.push(out.contents());
    }
    assert_eq!(outputs[0], outputs[1], "the modes differ");
    outputs.remove(0)
}

fn runtime_message(r: Result<Value, MurkaError>) -> String {
    match r {
        Err(MurkaError::Runtime(e)) => e.message,
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

/// The message of a runtime error, or of the first compile error (M8.5: the compiler finds
/// unknown members of engine modules and calls of modules).
fn error_message(r: Result<Value, MurkaError>) -> String {
    match r {
        Err(MurkaError::Compile(d)) => d[0].message.clone(),
        other => runtime_message(other),
    }
}

fn compile_messages(r: Result<Value, MurkaError>) -> Vec<String> {
    match r {
        Err(MurkaError::Compile(d)) => d.into_iter().map(|d| d.message).collect(),
        other => panic!("expected compile errors, got {other:?}"),
    }
}

// ---- tests -------------------------------------------------------------------------------------

#[test]
fn engine_modules_have_settable_properties_methods_and_constants() {
    let src = "\
print(game.paused, game.score, game.version, game.MAX_LEVEL, game.VERSION_TEXT)
game.paused = true
game.score += 5
game.score = game.score * 2
game.restart()
r = game.restart
r()
print(game.paused, game.score, type(game), game)
";
    scenario(src, |_, host, r, out| {
        r.unwrap();
        assert_eq!(out, "false 0 1.2 10 1.2\ntrue 10 module <module game>\n");
        assert!(host.paused);
        assert_eq!((host.score, host.restarts), (10, 2));
    });
    let errors = [
        (
            "game.paused = 1",
            "cannot assign int to 'paused' (locked to bool)",
        ),
        (
            "game.version = \"2\"",
            "cannot assign to read-only property 'version' of module 'game'",
        ),
        (
            "game.MAX_LEVEL = 3",
            "cannot assign to constant 'MAX_LEVEL' of module 'game'",
        ),
        (
            "game.restart = 3",
            "cannot assign to method 'restart' of module 'game'",
        ),
        (
            "x = game.pasued",
            "module 'game' has no member 'pasued' (did you mean 'paused'?)",
        ),
        ("game.nope = 1", "module 'game' has no member 'nope'"),
        ("game()", "'game' is a module, not a function"),
    ];
    for (src, message) in errors {
        scenario(src, |_, _, r, _| {
            assert_eq!(error_message(r), message, "{src}")
        });
    }
}

#[test]
fn engine_classes_have_properties_methods_constructors_and_inheritance() {
    let out = ok_output(
        "\
s = Sprite(\"cat\")
s.x = 5
s.y += 2.5
s.move(1, 1)
print(s.x, s.y, s.name, s.id, Sprite.MAX_SIZE, s.MAX_SIZE)
print(type(s), s, s is Sprite, s is Text, type(Sprite))
t = Text(\"label\")
t.text = \"hi\"
t.x = 3
print(t.text, t.x, t is Sprite, t is Text, type(t))
var locked: Sprite = t
f = t.move
f(2, 0)
print(locked.x)
",
    );
    assert_eq!(
        out,
        "6.0 3.5 cat 0 huge huge\nSprite <Sprite> true false class\nhi 3.0 true true Text\n5.0\n"
    );
    let errors = [
        (
            "s = Sprite()\ns.id = 3",
            "cannot assign to read-only property 'id' of Sprite",
        ),
        (
            "s = Sprite()\ns.x = \"a\"",
            "cannot assign string to 'x' (locked to float)",
        ),
        (
            "s = Sprite()\ns.move(1)",
            "Sprite.move() takes 2 arguments but 1 was given",
        ),
        ("s = Sprite()\ns.jump()", "Sprite has no method 'jump'"),
        (
            "s = Sprite()\nx = s.nmae",
            "Sprite has no property or method 'nmae' (did you mean 'name'?)",
        ),
        ("s = Sprite()\ns.zzz = 1", "Sprite has no property 'zzz'"),
        (
            "var t: Text = Sprite()",
            "cannot assign Sprite to 't' (locked to Text)",
        ),
        ("Sprite(1)", "expected a string, got int"),
    ];
    for (src, message) in errors {
        scenario(src, |_, _, r, _| {
            assert_eq!(runtime_message(r), message, "{src}")
        });
    }
    // Classes without a constructor cannot be created by scripts.
    let (mut vm, mut host, _) = setup(false);
    let sound = vm.native_class(host.ids.sound.unwrap()).unwrap();
    vm.set_prelude("Sound", sound);
    let r = vm.run_source(&mut host, "t", "Sound()");
    assert_eq!(
        runtime_message(r),
        "engine class Sound cannot be created by scripts"
    );
}

#[test]
fn script_classes_extend_engine_classes() {
    let src = "\
class Player extends Sprite
    hp = 3
    var speed: float = 10

    func init(name)
        self.name = name
    end

    func update(dt)
        self.x += self.speed * dt
        move(0, 1)              # self.move: optional self (engine-api.md §3.3)
    end

    func toString()
        return f\"<Player {self.name} at {self.x}>\"
    end
end
func move(dx, dy) end
p = Player(\"hero\")
p.update(0.5)
p.move(1, 0)
print(p, p.hp, p.y, p is Sprite, p is Player, type(p), Player.MAX_SIZE)
class Boss extends Player
    func update(dt)
        super.update(dt * 2)
    end
end
b = Boss(\"boss\")
b.update(1)
print(b.x, b is Player)
";
    scenario(src, |vm, host, r, out| {
        let module = r.unwrap();
        assert_eq!(
            out,
            "<Player hero at 6.0> 3 1.0 true true Player huge\n20.0 true\n"
        );
        // Two engine objects were created (one per instance), each reported to the host.
        assert_eq!(host.created, 2);
        // Callbacks from the host: call_method, guarded by the callback mask.
        let player = vm.module_var(module, "p").unwrap();
        let class = vm.module_var(module, "Player").unwrap();
        let mask = vm.class_callback_mask(class).unwrap();
        assert_eq!(mask, 0b10, "update only");
        let target = vm.native_ref(player).unwrap();
        assert_eq!(Some(target.class), host.ids.sprite);
        vm.call_method(host, player, "update", &[Value::Float(1.0)])
            .unwrap();
        assert_eq!(
            host.sprites[target.handle.0 as usize].as_ref().unwrap().x,
            16.0
        );
        let err = vm.call_method(host, player, "fly", &[]).unwrap_err();
        // `y` is too far from `fly` to be a useful guess (M8.5).
        assert_eq!(err.message, "Player has no method 'fly'");
        // A native method called through `call_method` on an engine object.
        vm.call_method(host, player, "move", &[Value::Int(1), Value::Int(1)])
            .unwrap();
        assert_eq!(
            host.sprites[target.handle.0 as usize].as_ref().unwrap().x,
            17.0
        );
    });
}

#[test]
fn member_clashes_with_engine_classes_are_errors() {
    // Methods may override engine methods (`func move()`, tests/m4_override.rs); fields,
    // constants and methods may not reuse property names. (`x = 1` without `var` would set
    // the inherited property, engine-api.md §3.2.)
    scenario(
        "class Bad extends Sprite\n    var x = 1\n    func move() end\n    const name = 2\n    const MAX_SIZE = 3\nend",
        |_, _, r, _| {
            assert_eq!(
                compile_messages(r),
                vec![
                    "field 'x' in class Bad clashes with property 'x' of engine class Sprite",
                    "constant 'name' in class Bad clashes with property 'name' of engine class Sprite",
                ]
            );
        },
    );
    // Through a parent the compiler cannot see: checked when the class is created.
    let cases = [
        (
            "class A extends Sprite end\nclass B extends A\n    func x() end\nend",
            "method 'x' in class B clashes with property 'x' of engine class Sprite",
        ),
        (
            "class A extends Sprite end\nclass B extends A\n    var destroy = 1\nend",
            "field 'destroy' in class B clashes with method 'destroy' of engine class Sprite",
        ),
        (
            "class A extends Text end\nclass B extends A\n    var text = 1\nend",
            "field 'text' in class B clashes with property 'text' of engine class Text",
        ),
    ];
    for (src, message) in cases {
        scenario(src, |_, _, r, _| {
            assert_eq!(runtime_message(r), message, "{src}")
        });
    }
}

#[test]
fn identity_is_kept_by_the_host_and_freed_objects_raise_errors() {
    let src = "\
a = scene.spawn(\"hero\")
b = scene.find(\"hero\")
print(a == b, scene.find(\"nobody\"))
p = Sprite(\"made\")
scene.add(p)
print(scene.find(\"made\") == p)
a.destroy()
print(scene.find(\"hero\"))
try
    print(a.x)
catch e
    print(e.message)
end
try
    a.move(1, 1)
catch e
    print(e.message)
end
try
    a.texture.scale = 2
catch e
    print(e.message)
end
# Parts (and parts of parts) taken before the owner was freed report the owner.
p.color.r = 1
tex = p.texture
check = p.touching.ignore_case
p.destroy()
for f in [func() return tex.scale end, func() tex.scale = 1 end, func() return check(\"x\") end] do
    try
        f()
    catch e
        print(e.message)
    end
end
";
    scenario(src, |_, _, r, out| {
        r.unwrap();
        assert_eq!(
            out,
            "true nil\ntrue\nnil\nthe Sprite object was freed\nthe Sprite object was freed\n\
             the Sprite object was freed\n"
                .to_owned()
                + &"the Sprite object was freed\n".repeat(3)
        );
    });
}

#[test]
fn parts_refer_to_their_owner() {
    let src = "\
s = Sprite(\"a\")
t = Sprite(\"b\")
s.texture.scale = 2
s.color.r -= 300
s.color.g += 100
t.color = [1, 2, 3]
print(s.texture.scale, t.texture.scale, s.color.r, s.color.g, s.color.b, t.color.b)
c = s.color
c.b = 7
print(s.color.b, type(c), c == s.color)
";
    scenario(src, |_, host, r, out| {
        r.unwrap();
        // Parts compare by identity: each read makes a new part object.
        assert_eq!(out, "2.0 1.0 0 255 255 3\n7 ColorPart false\n");
        assert_eq!(host.sprites[0].as_ref().unwrap().color, [0, 255, 7]);
    });
}

#[test]
fn dynamic_member_call_and_index_hooks() {
    let src = "\
audio.Jump.play()
m = audio.Music
m.play()
store.best = 42
store.best += 1
print(store.best)
s = Sprite(\"x\")
print(s.touching(\"wall\"), s.touching(\"WALL\"), s.touching.ignore_case(\"WALL\"))
print(touch.count, touch[0].x, touch[1].x)
touch[1] = 99
print(touch[1].x)
";
    scenario(src, |_, host, r, out| {
        r.unwrap();
        assert_eq!(out, "43\ntrue false true\n2 10.0 30.0\n99.0\n");
        assert_eq!(host.played, vec!["Jump", "Music"]);
        assert_eq!(host.store.get("best"), Some(&43));
    });
    let errors = [
        ("audio.Boom.play()", "module 'audio' has no member 'Boom'"),
        ("x = audio.Boom", "module 'audio' has no member 'Boom'"),
        ("store.name = \"x\"", "module 'store' has no member 'name'"),
        ("x = touch[5]", "there is no finger 5"),
        ("touch[\"a\"] = 1", "touch index must be an int"),
        ("s = Sprite()\nx = s[0]", "cannot index Sprite"),
        (
            "s = Sprite()\ns[0] = 1",
            "cannot assign to an index of Sprite",
        ),
        ("s = Sprite()\ns()", "cannot call Sprite"),
        (
            "s = Sprite()\nx = s.touching.other",
            "Query has no property or method 'other'",
        ),
    ];
    for (src, message) in errors {
        scenario(src, |_, _, r, _| {
            assert_eq!(runtime_message(r), message, "{src}")
        });
    }
}

#[test]
fn host_names_are_looked_up_through_the_host() {
    let src = "\
scene.spawn(\"Hero\")
Hero.x = 4
func f()
    return Hero.x
end
print(f(), Hero == scene.find(\"Hero\"))
Hero.destroy()
try
    print(Hero.x)
catch e
    print(e.message)
end
";
    scenario(src, |_, _, r, out| {
        r.unwrap();
        assert_eq!(
            out,
            "4.0 true\nthere is no object named 'Hero' in this scene\n"
        );
    });
    // Other undefined names stay compile errors; without the hook a host name is an error
    // at run time.
    scenario("x = Heroo", |_, _, r, _| {
        assert_eq!(
            compile_messages(r),
            vec!["undefined name 'Heroo' (did you mean 'Hero'?)"]
        );
    });
    let (mut vm, mut host, _) = setup(false);
    vm.set_host_name_hook(None);
    let r = vm.run_source(&mut host, "t", "x = Hero");
    assert_eq!(runtime_message(r), "unknown name 'Hero'");
    // Without host names in the compile environment, nothing changes for normal code.
    let mut plain: Vm<()> = Vm::new(VmConfig::default());
    let r = plain.run_source(&mut (), "t", "x = Hero");
    assert_eq!(compile_messages(r), vec!["undefined name 'Hero'"]);
}

#[test]
fn finalizers_tell_the_host_about_collected_engine_objects() {
    let src = "\
func make()
    Sprite(\"temp\")
    kept = Sprite(\"kept\")
    scene.add(kept)
end
make()
class Ghost extends Sprite end
Ghost()
s = Sprite(\"still referenced\")
v = V2(1, 2)
";
    scenario(src, |vm, host, r, _| {
        let module = r.unwrap();
        vm.collect_garbage();
        assert!(vm.pending_finalizers() > 0 || !host.finalized.is_empty());
        vm.run_finalizers(host);
        let mut freed: Vec<u64> = host.finalized.iter().map(|f| f.1).collect();
        freed.sort();
        // "temp" (0) and the Ghost instance (2); "kept" (1) is in the scene, "still
        // referenced" (3) is a module variable. V2 has no finalizer; parts never have one.
        assert_eq!(freed, vec![0, 2]);
        assert!(host.finalized.iter().all(|f| Some(f.0) == host.ids.sprite));
        assert!(host.sprites[0].is_none() && host.sprites[1].is_some());
        assert_eq!(vm.pending_finalizers(), 0);
        let s = vm.module_var(module, "s").unwrap();
        assert!(vm.native_ref(s).is_some());
    });
}

#[test]
fn engine_value_types_have_operator_hooks() {
    let out = ok_output(
        "\
a = V2(1, 2)
b = V2(3, 4)
c = a + b
d = 2 * c - a
e = -d
print(c.x, c.y, d.x, d.y, e.x, e.y)
print(a == V2(1, 2), a != b, a == 1, 1 == a, a == a)
print(type(a), [a] == [a])
",
    );
    assert_eq!(
        out,
        "4.0 6.0 7.0 10.0 -7.0 -10.0\ntrue true false false true\nV2 false\n"
    );
    let errors = [
        ("x = V2(1, 2) + 1", "cannot add V2 and int"),
        ("x = V2(1, 2) / V2(1, 1)", "cannot divide V2 by V2"),
        ("x = V2(1, 2) < V2(1, 1)", "cannot compare V2 and V2"),
    ];
    for (src, message) in errors {
        scenario(src, |_, _, r, _| {
            let got = runtime_message(r);
            assert!(
                got.starts_with(message.split(' ').next().unwrap()),
                "{src}: {got}"
            );
        });
    }
}

#[test]
fn compile_env_carries_host_information() {
    let (mut vm, host, _) = setup(false);
    assert!(vm.native_class(host.ids.text.unwrap()).is_some());
    assert!(vm.native_class(NativeClassId(999)).is_none());
    {
        let info = vm.host_info_mut();
        info.default_base = Some("Sprite".to_owned());
        info.handler_events.push(HandlerEvent {
            name: "pressed".to_owned(),
            min_filters: 0,
            max_filters: 1,
            by_class: false,
        });
        info.name_defining_calls
            .push(NameDefiningCall::new("scene.spawn", 0, NameKind::Object));
    }
    let env = vm.compile_env();
    let host = env.host();
    let text = &host.native_classes["Text"];
    assert_eq!(text.parent.as_deref(), Some("Sprite"));
    assert!(!text.module);
    assert!(text.properties.contains(&("x".to_owned(), true)));
    assert!(text.properties.contains(&("id".to_owned(), false)));
    assert_eq!(text.properties.last(), Some(&("text".to_owned(), true)));
    assert_eq!(text.methods, vec!["move", "destroy"]);
    assert_eq!(text.constants, vec!["MAX_SIZE"]);
    assert_eq!(text.member_kind("move"), Some("method"));
    let game = &host.native_classes["game"];
    assert!(game.module);
    assert_eq!(game.constants, vec!["MAX_LEVEL", "VERSION_TEXT"]);
    assert_eq!(host.default_base.as_deref(), Some("Sprite"));
    assert_eq!(host.handler_events[0].name, "pressed");
    assert_eq!(host.name_defining_calls[0].path, vec!["scene", "spawn"]);
    assert!(env.is_host_name("Hero"));
    assert!(env.is_prelude_class("Sprite") && env.is_prelude_class("V2"));
    assert!(!env.is_prelude_class("game"));
}

#[test]
fn bad_descriptors_are_rejected() {
    let (mut vm, host, _) = setup(false);
    let dup = NativeClassDesc::<Host>::new("Dup")
        .property("a", LockType::Any, get_x, None)
        .method("a", 0, None, game_restart);
    assert_eq!(
        vm.register_native_class(dup).unwrap_err(),
        "engine class Dup: 'a' is declared twice"
    );
    let kind_change = NativeClassDesc::<Host>::new("Child")
        .parent(host.ids.sprite.unwrap())
        .property("move", LockType::Any, get_x, None);
    assert_eq!(
        vm.register_native_class(kind_change).unwrap_err(),
        "engine class Child: 'move' is a different kind of member in engine class Sprite"
    );
    let unknown = NativeClassDesc::<Host>::new("Orphan").parent(NativeClassId(999));
    assert!(vm.register_native_class(unknown).is_err());
}
