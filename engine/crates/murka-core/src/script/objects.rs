//! Engine classes for scripts (`docs/engine-api.md` §4, §5, §18): `GameObject`, `Text` and
//! `Camera` (node classes), their parts (`obj.texture`, `obj.color`, `obj.body`,
//! `obj.groundCheck`, `camera.limit`) and the value types `Texture`, `Font`, `Color`,
//! `Event` and `Touch`, plus the callable helpers behind `create.class.Player(...)`.
//!
//! A node's VM object has the node id as its handle. Getters and setters look the node up
//! on every access, so a destroyed object gives "object 'X' was destroyed". Properties are
//! stored and clamped by the class registry ([`crate::classdb`]); this file only converts
//! between script values and registry values.

use murka_i18n::{Msg, t};
use murka_lang::{
    LockType, NativeClassDesc, NativeClassId, NativeHandle, NativeHooks, NativeOp, NativeRef,
    RuntimeError, Value, Vm,
};

use super::values::{
    arg_number, arg_text, check_color_range, check_not_drawing, check_not_drawing_changing,
    check_not_drawing_with, check_range, destroyed, err, finite, number, out_of_range,
    to_property_data,
};
use super::{EventData, NativeIds, ObjEntry, TweenTarget, modules};
use crate::classdb::{ClassRegistry, PropValue};
use crate::engine::World;
use crate::input::Finger;
use crate::node::NodeKind;
use crate::physics::JumpError;
use crate::tree::{NodeId, PropertyError};
use crate::value::{Color, DataValue};
use crate::vfs::ResPath;

pub(crate) const PART_TEXTURE: u32 = 1;
pub(crate) const PART_COLOR: u32 = 2;
pub(crate) const PART_BODY: u32 = 3;
pub(crate) const PART_GROUND: u32 = 4;
/// `limit` of a `Camera` node.
pub(crate) const PART_LIMIT: u32 = 5;
/// `camera.limit` of the `camera` module (the scene's camera node is looked up on use).
pub(crate) const PART_MODULE_LIMIT: u32 = 6;
/// `obj.isTouching`: callable (`isTouching("Name")`) with a `class` method.
pub(crate) const PART_TOUCHING: u32 = 7;
/// `obj.animation` (M12).
pub(crate) const PART_ANIMATION: u32 = 8;
/// `obj.collision` (M14.1): the object's own collision, with its own `flipX`.
pub(crate) const PART_COLLISION: u32 = 9;

pub(crate) fn ids(w: &World) -> Result<NativeIds, RuntimeError> {
    w.script
        .ids
        .ok_or_else(|| err(t!(CoreInternalClassesNotRegistered)))
}

pub(crate) fn handle(id: NodeId) -> NativeHandle {
    NativeHandle(id.to_bits())
}

/// The node of an object (or the owner of a part).
pub(crate) fn node_of(w: &World, r: NativeRef) -> Result<NodeId, RuntimeError> {
    let id = NodeId::from_bits(r.handle.0);
    if w.tree.is_alive(id) {
        Ok(id)
    } else {
        Err(destroyed(w, id))
    }
}

/// The node behind a script value (an object made by the engine or a script class).
pub(crate) fn node_of_value(vm: &Vm<World>, w: &World, v: Value) -> Option<NodeId> {
    let ids = w.script.ids?;
    let r = vm.native_ref(v)?;
    let is_node = r.part.is_none()
        && (r.class == ids.game_object
            || r.class == ids.text
            || r.class == ids.camera
            || r.class == ids.scroll
            || r.class == ids.joystick);
    is_node.then(|| NodeId::from_bits(r.handle.0))
}

/// The registry class name of a node (for messages).
fn class_name(w: &World, id: NodeId) -> &'static str {
    w.tree
        .get(id)
        .map_or("object", |n| w.registry.class(n.class()).name)
}

/// The native class for a node's kind; `None` for plain `Node`s (scene roots).
pub(crate) fn native_class_of(w: &World, id: NodeId) -> Option<NativeClassId> {
    let ids = w.script.ids?;
    match w.tree.get(id)?.class() {
        ClassRegistry::GAME_OBJECT => Some(ids.game_object),
        ClassRegistry::TEXT => Some(ids.text),
        ClassRegistry::CAMERA => Some(ids.camera),
        ClassRegistry::SCROLL => Some(ids.scroll),
        ClassRegistry::JOYSTICK => Some(ids.joystick),
        _ => None,
    }
}

/// Is this node an object scripts can see (not a scene root)?
pub(crate) fn is_object(w: &World, id: NodeId) -> bool {
    native_class_of(w, id).is_some()
}

/// The VM object of a node, made (and rooted) on first use: one VM object per node.
pub(crate) fn object_value(
    vm: &mut Vm<World>,
    w: &mut World,
    id: NodeId,
) -> Result<Value, RuntimeError> {
    if let Some(e) = w.script.objects.get(&id) {
        return Ok(vm.rooted(&e.root));
    }
    if !w.tree.is_alive(id) {
        return Err(destroyed(w, id));
    }
    let class = native_class_of(w, id).ok_or_else(|| err(t!(CoreObjectNotAnObject)))?;
    let value = vm.new_native_object(class, handle(id))?;
    register_object(vm, w, id, value);
    Ok(value)
}

/// Records `value` as the VM object of `id` and roots it while the node lives.
pub(crate) fn register_object(vm: &mut Vm<World>, w: &mut World, id: NodeId, value: Value) {
    let class = vm.class_of(value);
    let mask = class.and_then(|c| vm.class_callback_mask(c)).unwrap_or(0);
    let root = vm.root(value);
    if let Some(old) = w.script.objects.insert(id, ObjEntry { root, class, mask }) {
        vm.unroot(old.root);
    }
}

/// Script values for registry values. Colors and resources are handled by the callers.
fn prop_value(vm: &mut Vm<World>, value: PropValue) -> Result<Value, RuntimeError> {
    Ok(match value {
        PropValue::Nil => Value::Nil,
        PropValue::Bool(b) => Value::Bool(b),
        PropValue::Int(i) => Value::Int(i),
        PropValue::Float(f) => Value::Float(f),
        PropValue::Str(s) => vm.new_string(s)?,
        PropValue::Pair([x, y]) => vm.new_list(vec![Value::Float(x), Value::Float(y)]),
        PropValue::Color(c) => vm.new_list(vec![
            Value::Float(c.r),
            Value::Float(c.g),
            Value::Float(c.b),
            Value::Float(c.a),
        ]),
        PropValue::Res(p) => vm.new_string(p.as_str().to_owned())?,
        PropValue::Names(names) => {
            let mut items = Vec::with_capacity(names.len());
            for n in names {
                items.push(vm.new_string(n)?);
            }
            vm.new_list(items)
        }
    })
}

fn property_error(w: &World, id: NodeId, name: &str, e: PropertyError) -> RuntimeError {
    match e {
        PropertyError::NotAlive => destroyed(w, id),
        PropertyError::Unknown(_) => err(t!(
            CoreObjectNoProperty,
            class = class_name(w, id),
            name = name
        )),
        PropertyError::ReadOnly(_) => err(t!(CoreObjectReadOnly, name = name)),
        PropertyError::Type(m) => {
            err(m).with_hints(super::docs::property_hints(class_name(w, id), name))
        }
    }
}

// ---- smooth changes that a direct change stops -------------------------------------------

/// Properties whose smooth changes stop together (`x` stops an `xy` change and the other way
/// around; `color` and its channels).
fn tween_group(name: &str) -> &str {
    match name {
        "x" | "y" | "xy" => "xy",
        n if n == "color" || n.starts_with("color.") => "color",
        n => n,
    }
}

/// Stops the smooth changes of `name` on a node (setting a property directly stops them,
/// `engine-api.md` §8).
pub(crate) fn cancel_tweens(vm: &mut Vm<World>, w: &mut World, id: NodeId, name: &str) {
    let group = tween_group(name);
    let mut i = 0;
    while i < w.script.tweens.len() {
        let t = &w.script.tweens[i];
        let hit = matches!(t.target, TweenTarget::Node(n) if n == id)
            && tween_group(&t.property) == group;
        if hit {
            let t = w.script.tweens.remove(i);
            if let TweenTarget::Field(root, _) = t.target {
                vm.unroot(root);
            }
        } else {
            i += 1;
        }
    }
}

// ---- GameObject / Text / Camera properties -------------------------------------------------

fn get_node_prop(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
) -> Result<Value, RuntimeError> {
    let id = node_of(w, r)?;
    let ids = ids(w)?;
    let kind = &w.tree.get(id).ok_or_else(|| destroyed(w, id))?.kind;
    match name {
        "color" => return vm.new_native_part(ids.color, r, PART_COLOR),
        "texture" => {
            let has_texture = kind.object().is_some_and(|o| o.texture.is_some());
            return if has_texture {
                vm.new_native_part(ids.texture, r, PART_TEXTURE)
            } else {
                Ok(Value::Nil)
            };
        }
        "collision" => {
            let has_collision = kind.object().is_some_and(|o| o.collision.is_some());
            return if has_collision {
                vm.new_native_part(ids.collision, r, PART_COLLISION)
            } else {
                Ok(Value::Nil)
            };
        }
        "font" => {
            let font = match kind {
                NodeKind::Text(_, t) => t.font.clone(),
                _ => None,
            };
            return match font {
                Some(path) => font_value(vm, w, path),
                None => Ok(Value::Nil),
            };
        }
        "body" => return vm.new_native_part(ids.body, r, PART_BODY),
        "groundCheck" => return vm.new_native_part(ids.ground_check, r, PART_GROUND),
        "limit" => return vm.new_native_part(ids.camera_limit, r, PART_LIMIT),
        "size" => {
            // Without an explicit size: the texture's size, or 100×100.
            if let Some(o) = kind.object() {
                let [w, h] = o.effective_size();
                return Ok(vm.new_list(vec![Value::Float(w), Value::Float(h)]));
            }
        }
        "animation" => return super::anim::part(vm, w, r),
        "isGrounded" => {
            w.prepare_body(id);
            return Ok(Value::Bool(w.physics.is_grounded(
                &w.tree,
                &w.collisions,
                id,
            )));
        }
        "isTouching" => return vm.new_native_part(ids.is_touching, r, PART_TOUCHING),
        "objects" => return super::scroll::get_objects(vm, w, id),
        "knob" => return super::joystick::part(vm, w, r, "knob"),
        "direction" if super::joystick::is_joystick(w, id) => {
            return super::joystick::part(vm, w, r, "direction");
        }
        "scroll" => return vm.new_native_part(ids.scroll_position, r, super::scroll::PART_SCROLL),
        _ => {}
    }
    let value = w.tree.property(id, name).ok_or_else(|| {
        err(t!(
            CoreObjectNoProperty,
            class = class_name(w, id),
            name = name
        ))
    })?;
    prop_value(vm, value)
}

fn set_node_prop(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    check_not_drawing_changing(w, &format!("'{name}'"))?;
    let id = node_of(w, r)?;
    match name {
        "color" => {
            let color = to_color(vm, w, v)
                .map_err(|e| e.with_hints(super::docs::color_hints(class_name(w, id))))?;
            check_color_range(w, "color", &color)?;
            let info = color_info(w, id)?;
            w.tree
                .set_converted(id, &info, PropValue::Color(color))
                .map_err(|e| property_error(w, id, name, e))?;
        }
        "texture" => {
            let path = texture_arg(vm, w, v)?;
            let object = w
                .tree
                .get_mut(id)
                .and_then(|n| n.kind.object_mut())
                .ok_or_else(|| err(t!(CoreObjectOnlyTexture)))?;
            if object.texture != path {
                object.texture_id = None;
                object.texture_size = None;
            }
            // A script's picture is the one an outline body follows (68a).
            object.body_picture = path.clone();
            object.texture = path;
            super::anim::texture_set(w, id);
            w.resolve_texture(id).map_err(err)?;
        }
        "collision" => {
            if let Some(e) = super::joystick::body_problem(w, id, "collision") {
                return Err(e);
            }
            let path = collision_arg(vm, w, v)?;
            let object = w
                .tree
                .get_mut(id)
                .and_then(|n| n.kind.object_mut())
                .ok_or_else(|| err(t!(CoreObjectOnlyCollision)))?;
            object.set_collision(path);
            w.resolve_collision(id)
                .map_err(|m| err(m).with_hints([super::super::collision::store::fix_note()]))?;
        }
        "objects" => super::scroll::set_objects(vm, w, id, v)?,
        "font" => {
            let path = font_arg(vm, w, v)?;
            match w.tree.get_mut(id).map(|n| &mut n.kind) {
                Some(NodeKind::Text(o, t)) => {
                    if t.font != path {
                        o.text_size = None;
                    }
                    t.font = path;
                }
                _ => {
                    return Err(err(t!(CoreObjectNoFont, class = class_name(w, id)))
                        .with_hints(super::docs::doc_hints("Text.font")));
                }
            }
            // `load.font` loaded the file already, so this only measures.
            w.resolve_text(id).map_err(err)?;
        }
        _ => {
            let data = match name {
                // `Score.text = score` shows what `str(score)` makes of it (numbers, bools,
                // lists, objects; `engine-api.md` §5.2). `nil` stays an error.
                "text" if !v.is_nil() => DataValue::Str(vm.str_value(w, v)?),
                _ => to_property_data(vm, v).map_err(err)?,
            };
            if name == "type" {
                if let Some(e) = super::joystick::type_problem(w, id, &data) {
                    return Err(e);
                }
            }
            check_property_range(w, id, name, &data)?;
            if name == "type" && data != DataValue::Nil {
                if let Some(e) = super::scroll::body_problem(w, id) {
                    return Err(e);
                }
            }
            // `Camera` is the camera (`docs/m15.1.md` §5.1); only the camera node keeps it.
            if let ("name", DataValue::Str(new)) = (name, &data) {
                if !matches!(w.tree.get(id).map(|n| &n.kind), Some(NodeKind::Camera(_))) {
                    super::shake::check_object_name(new)?;
                }
            }
            w.tree
                .set_property(&w.registry, id, name, &data)
                .map_err(|e| {
                    let e = property_error(w, id, name, e);
                    if name == "text" && v.is_nil() {
                        e.with_hints([empty_text_note()])
                    } else {
                        e
                    }
                })?;
            if name == "text" {
                // Measured now, so `size` is right on the next line. A broken font of a
                // scene object was reported when the scene started; it is not this line's
                // error.
                let _ = w.resolve_text(id);
            }
            if name == "name" {
                // A scroll's `objects` may name it now (or no longer).
                let _ = w.scroll.take_problems();
                w.join_scrolls(id);
                super::scroll::joined(w)?;
            }
        }
    }
    cancel_tweens(vm, w, id, name);
    Ok(())
}

/// Under a `nil` text (`T.text = nil`, `create.Text(..., nil)`).
pub(crate) fn empty_text_note() -> String {
    t!(CoreObjectNoteNilText)
}

/// A number out of the range of property `name` (see [`check_range`]), with its usage.
pub(crate) fn check_property_range(
    w: &World,
    id: NodeId,
    name: &str,
    data: &DataValue,
) -> Result<(), RuntimeError> {
    if !w.script.strict_ranges {
        return Ok(());
    }
    let Some(class) = w.tree.get(id).map(|n| n.class()) else {
        return Ok(());
    };
    let range = w.registry.property(class, name).and_then(|(_, i)| i.range);
    check_range(w, name, range, data, || {
        super::docs::property_hints(class_name(w, id), name)
    })
}

fn color_info(w: &World, id: NodeId) -> Result<crate::classdb::PropertyInfo, RuntimeError> {
    let class = w.tree.get(id).ok_or_else(|| destroyed(w, id))?.class();
    w.registry
        .property(class, "color")
        .map(|(_, info)| info.clone())
        .ok_or_else(|| err(t!(CoreObjectNoColor, class = class_name(w, id))))
}

// ---- parts -------------------------------------------------------------------------------

/// The node a part belongs to; `camera.limit` finds (or, when `create` is set, makes) the
/// scene's camera.
fn part_node(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    create: bool,
) -> Result<Option<NodeId>, RuntimeError> {
    if r.part == Some(PART_MODULE_LIMIT) {
        return modules::camera_node(vm, w, create);
    }
    node_of(w, r).map(Some)
}

/// `load.texture(...).scale` / `load.collision(...).flipX`: a value, not an object's part.
fn not_on_object(full: &str) -> RuntimeError {
    if full.starts_with("collision.") {
        err(t!(CoreObjectCollisionNotOnObject, full = full))
            .with_hints(super::docs::doc_hints("Collision.flipX"))
    } else {
        err(t!(CoreObjectPictureNotOnObject, full = full))
    }
}

fn get_part_prop(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    full: &str,
) -> Result<Value, RuntimeError> {
    if r.part.is_none() {
        return Err(not_on_object(full));
    }
    let Some(id) = part_node(vm, w, r, false)? else {
        // No camera yet: the defaults.
        let camera = NodeKind::Camera(Default::default());
        return prop_value(vm, camera.get(full).unwrap_or(PropValue::Nil));
    };
    if full.starts_with("scroll.") {
        // The range follows the members (also ones changed on the lines just before).
        w.update_scroll_range(id);
    }
    let value = w.tree.property(id, full).ok_or_else(|| {
        err(t!(
            CoreObjectNoProperty,
            class = class_name(w, id),
            name = full
        ))
    })?;
    prop_value(vm, value)
}

fn set_part_prop(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    full: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    if r.part.is_none() {
        return Err(not_on_object(full));
    }
    check_not_drawing_changing(w, &format!("'{full}'"))?;
    let Some(id) = part_node(vm, w, r, true)? else {
        return Err(err(t!(CoreObjectNoSceneCamera)));
    };
    if full.starts_with("body.") || full.starts_with("groundCheck.") {
        if let Some(e) = super::joystick::body_problem(w, id, full) {
            return Err(e);
        }
    }
    let data = to_property_data(vm, v).map_err(err)?;
    if full == "body.shape" && data == DataValue::Str("collision".to_owned()) {
        let has_file = w
            .tree
            .get(id)
            .and_then(|n| n.kind.object())
            .is_some_and(|o| o.collision.is_some());
        if !has_file {
            let name = w.tree.name_any(id).unwrap_or("obj").to_owned();
            return Err(err(t!(CoreObjectNoCollisionFile, name = name))
                .with_hints(super::docs::doc_hints("GameObject.collision")));
        }
    }
    check_property_range(w, id, full, &data)?;
    w.tree
        .set_property(&w.registry, id, full, &data)
        .map_err(|e| property_error(w, id, full, e))?;
    if full.starts_with("scroll.") {
        // Kept inside the range at once, so a read on the next line agrees.
        w.update_scroll_range(id);
    }
    cancel_tweens(vm, w, id, full);
    Ok(())
}

// ---- colors ------------------------------------------------------------------------------

/// A new color value (`RGB(...)`, `RGBA(...)`).
pub(crate) fn new_color(
    vm: &mut Vm<World>,
    w: &mut World,
    color: Color,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.color;
    let h = w.script.colors.insert(color.clamped());
    vm.new_native_object(class, NativeHandle(h))
}

/// The color of a color value or of an object's `color` part.
fn color_of(w: &World, r: NativeRef) -> Result<Color, RuntimeError> {
    if r.part == Some(PART_COLOR) {
        let id = node_of(w, r)?;
        return w
            .tree
            .get(id)
            .and_then(|n| n.kind.object())
            .map(|o| o.color)
            .ok_or_else(|| err(t!(CoreObjectNoColorHere)));
    }
    if r.part == Some(super::joystick::PART_KNOB_COLOR) {
        let id = node_of(w, r)?;
        return super::joystick::knob_color_of(w, id).ok_or_else(|| err(t!(CoreObjectNoColorHere)));
    }
    w.script
        .colors
        .get(r.handle.0)
        .copied()
        .ok_or_else(|| err(t!(CoreInternalColorFreed)))
}

/// A color from a script value: a color value, `[r, g, b]`, `[r, g, b, a]` or `"#hex"`.
/// Channels are clamped (`engine-api.md` §4.3).
pub(crate) fn to_color(vm: &Vm<World>, w: &World, v: Value) -> Result<Color, RuntimeError> {
    if let (Some(r), Some(ids)) = (vm.native_ref(v), w.script.ids) {
        if r.class == ids.color {
            return color_of(w, r);
        }
    }
    if let Some(s) = vm.as_str(v) {
        return Color::from_hex(s).ok_or_else(|| err(t!(CoreValueNotAColor, text = s)));
    }
    if vm.list_items(v).is_some() {
        let data = to_property_data(vm, v).map_err(err)?;
        let c = Color::from_data_unclamped(&data).map_err(err)?;
        check_color_range(w, "color", &c)?;
        return Ok(c.clamped());
    }
    Err(err(t!(CoreColorNotAColorValue, found = vm.type_name(v))))
}

/// Argument `i` of an engine function as a color: a value that cannot be a color names
/// the argument (and the VM adds the usage and the note on how to write colors).
pub(crate) fn arg_color(
    vm: &Vm<World>,
    w: &World,
    args: &[Value],
    i: usize,
) -> Result<Color, RuntimeError> {
    let v = args.get(i).copied().unwrap_or(Value::Nil);
    let colorish = vm.as_str(v).is_some()
        || vm.list_items(v).is_some()
        || matches!((vm.native_ref(v), w.script.ids), (Some(r), Some(ids)) if r.class == ids.color);
    match to_color(vm, w, v) {
        Ok(c) => Ok(c),
        Err(e) if colorish => Err(e.with_usage()),
        Err(_) => Err(RuntimeError::bad_argument(
            i,
            &t!(CoreArgColor),
            vm.type_name(v),
        )),
    }
}

/// `print(color)`: `RGB(255, 0, 0)`, or `RGBA(255, 0, 0, 50)` when it is not solid.
fn color_to_string(
    _: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Option<String>, RuntimeError> {
    let c = color_of(w, r)?;
    let num = |v: f64| {
        if v.fract() == 0.0 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    };
    Ok(Some(if c.a == 100.0 {
        format!("RGB({}, {}, {})", num(c.r), num(c.g), num(c.b))
    } else {
        format!(
            "RGBA({}, {}, {}, {})",
            num(c.r),
            num(c.g),
            num(c.b),
            num(c.a)
        )
    }))
}

/// `print(obj)`: `<GameObject "A">`, `<Text "Score">`, `<Player "Hero">` (a destroyed
/// object says so).
fn object_to_string(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Option<String>, RuntimeError> {
    if r.part.is_some() {
        return Ok(None);
    }
    let id = NodeId::from_bits(r.handle.0);
    let class = vm.type_name(r.value).to_owned();
    let alive = w.tree.is_alive(id);
    let name = w
        .tree
        .name_any(id)
        .map(str::to_owned)
        .or_else(|| w.script.graveyard.get(&id.to_bits()).cloned());
    Ok(Some(match (name, alive) {
        (Some(name), true) => format!("<{class} {name:?}>"),
        (Some(name), false) => format!("<{class} {name:?} (destroyed)>"),
        (None, _) => format!("<{class} (destroyed)>"),
    }))
}

/// `A.texture.scale = 2` on an object without a texture (`obj.texture` is `nil` then), and
/// `A.collision.flipX` without a collision file.
fn object_nil_hint(w: &World, _: NativeClassId, h: NativeHandle, name: &str) -> Option<String> {
    let object = w.tree.name_any(NodeId::from_bits(h.0))?;
    // A class-body line runs before the object gets its name (`texture.flipX = true` above
    // the `texture` line).
    if object.is_empty() {
        return match name {
            "texture" => Some(t!(CoreObjectNilTextureYet)),
            "collision" => Some(t!(CoreObjectNilCollisionYet)),
            _ => None,
        };
    }
    match name {
        "texture" => Some(t!(CoreObjectNilTexture, name = object)),
        "collision" => Some(t!(CoreObjectNilCollision, name = object)),
        _ => None,
    }
}

/// `event.touch.x` when the event has no finger, `event.other.x` without another object.
fn event_nil_hint(w: &World, _: NativeClassId, h: NativeHandle, name: &str) -> Option<String> {
    let data = w.script.events.get(h.0)?;
    let kind = data.kind;
    Some(match (name, kind) {
        ("touch" | "x" | "y" | "id", None) => t!(CoreEventNilTouch, name = name),
        ("touch" | "x" | "y" | "id", Some(k)) => t!(CoreEventNilTouchKind, name = name, kind = k),
        ("other", _) => t!(CoreEventNilOther),
        ("object", _) => t!(CoreEventNilObject),
        ("key", None) => t!(CoreEventNilKey),
        ("key", Some(k)) => t!(CoreEventNilKeyKind, kind = k),
        _ => return None,
    })
}

fn channel(c: &Color, i: usize) -> f64 {
    match i {
        0 => c.r,
        1 => c.g,
        2 => c.b,
        _ => c.a,
    }
}

fn get_channel(w: &World, r: NativeRef, i: usize) -> Result<Value, RuntimeError> {
    Ok(Value::Float(channel(&color_of(w, r)?, i)))
}

fn set_channel(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    i: usize,
    v: Value,
) -> Result<(), RuntimeError> {
    let names = ["r", "g", "b", "a"];
    let n = number(vm, v, &format!("color.{}", names[i]))?;
    let max = if i == 3 { 100.0 } else { 255.0 };
    if w.script.strict_ranges && !(0.0..=max).contains(&n) {
        return Err(out_of_range(
            &format!("color.{}", names[i]),
            &t!(CoreRangeBetween, min = 0, max = max),
            n,
        )
        .with_hints(vec![
            t!(CoreColorUsageChannel, channel = names[i], max = max),
            t!(
                CoreColorExampleChannel,
                channel = names[i],
                example = if i == 3 { 50 } else { 200 }
            ),
        ]));
    }
    let mut c = color_of(w, r)?;
    match i {
        0 => c.r = n,
        1 => c.g = n,
        2 => c.b = n,
        _ => c.a = n,
    }
    let c = c.clamped();
    if r.part == Some(PART_COLOR) {
        check_not_drawing_with(w, Msg::CoreDrawColorNotAllowed)?;
        let id = node_of(w, r)?;
        if let Some(o) = w.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
            o.color = c;
        }
        cancel_tweens(vm, w, id, "color");
    } else if r.part == Some(super::joystick::PART_KNOB_COLOR) {
        check_not_drawing_with(w, Msg::CoreDrawColorNotAllowed)?;
        let id = node_of(w, r)?;
        super::joystick::set_knob_color(w, id, c);
        cancel_tweens(vm, w, id, "knob.color");
    } else if let Some(slot) = w.script.colors.get_mut(r.handle.0) {
        *slot = c;
    }
    Ok(())
}

// ---- textures and fonts ------------------------------------------------------------------

fn intern_path(list: &mut Vec<ResPath>, path: ResPath) -> u64 {
    match list.iter().position(|p| *p == path) {
        Some(i) => i as u64,
        None => {
            list.push(path);
            (list.len() - 1) as u64
        }
    }
}

/// The value of `load.texture(path)` (the path is checked by the caller).
pub(crate) fn texture_value(
    vm: &mut Vm<World>,
    w: &mut World,
    path: ResPath,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.texture;
    // Decoded now, so a broken picture is an error of the `load.texture` line.
    let vfs = w.vfs_rc();
    w.textures.load(vfs.as_ref(), &path).map_err(err)?;
    let h = intern_path(&mut w.script.textures, path);
    vm.new_native_object(class, NativeHandle(h))
}

/// The value of `load.font(path)` (the file is loaded by the caller).
pub(crate) fn font_value(
    vm: &mut Vm<World>,
    w: &mut World,
    path: ResPath,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.font;
    let h = intern_path(&mut w.script.fonts, path);
    vm.new_native_object(class, NativeHandle(h))
}

pub(crate) fn texture_arg(
    vm: &Vm<World>,
    w: &World,
    v: Value,
) -> Result<Option<ResPath>, RuntimeError> {
    if v.is_nil() {
        return Ok(None);
    }
    let ids = ids(w)?;
    if let Some(r) = vm.native_ref(v).filter(|r| r.class == ids.texture) {
        return match r.part {
            None => Ok(w
                .script
                .textures
                .get(usize::try_from(r.handle.0).unwrap_or(usize::MAX))
                .cloned()),
            Some(_) => {
                let id = node_of(w, r)?;
                Ok(w.tree
                    .get(id)
                    .and_then(|n| n.kind.object())
                    .and_then(|o| o.texture.clone()))
            }
        };
    }
    if vm.as_str(v).is_some() {
        return Err(err(t!(CorePictureNeedsPicture)));
    }
    Err(err(t!(
        CorePictureNeedsTextureValue,
        found = vm.type_name(v)
    )))
}

/// `==` of textures: the same picture (`load.texture("a.png") == load.texture("a.png")`,
/// `obj.texture == t`), whether the value comes from `load.texture` or is an object's
/// `texture` part. Other operators and other operands keep the VM's behavior.
fn texture_operator(
    vm: &mut Vm<World>,
    w: &mut World,
    op: NativeOp,
    a: Value,
    b: Value,
) -> Result<Option<Value>, RuntimeError> {
    if op != NativeOp::Eq {
        return Ok(None);
    }
    let texture = ids(w)?.texture;
    let is_texture = |v: Value| vm.native_ref(v).is_some_and(|r| r.class == texture);
    if !(is_texture(a) && is_texture(b)) {
        return Ok(None);
    }
    // A part of a destroyed object has no picture: not equal to anything (`==` never fails).
    let picture = |v: Value| texture_arg(vm, w, v).ok().flatten();
    let same = match (picture(a), picture(b)) {
        (Some(pa), Some(pb)) => pa == pb,
        _ => false,
    };
    Ok(Some(Value::Bool(same)))
}

// ---- collisions ---------------------------------------------------------------------------

/// The value of `load.collision(path)` (the file is loaded by the caller).
pub(crate) fn collision_value(
    vm: &mut Vm<World>,
    w: &mut World,
    path: ResPath,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.collision;
    let h = intern_path(&mut w.script.collisions, path);
    vm.new_native_object(class, NativeHandle(h))
}

/// The file of a collision value or of an object's collision part.
fn collision_path(w: &World, r: NativeRef) -> Result<Option<ResPath>, RuntimeError> {
    match r.part {
        None => Ok(w
            .script
            .collisions
            .get(usize::try_from(r.handle.0).unwrap_or(usize::MAX))
            .cloned()),
        Some(_) => {
            let id = node_of(w, r)?;
            Ok(w.tree
                .get(id)
                .and_then(|n| n.kind.object())
                .and_then(|o| o.collision.clone()))
        }
    }
}

/// What `obj.collision = v` stores: a `load.collision` value or another object's
/// collision (its file, not its `flipX`), or `nil`.
fn collision_arg(vm: &Vm<World>, w: &World, v: Value) -> Result<Option<ResPath>, RuntimeError> {
    if v.is_nil() {
        return Ok(None);
    }
    let ids = ids(w)?;
    let hints = || super::docs::doc_hints("GameObject.collision");
    if let Some(r) = vm.native_ref(v).filter(|r| r.class == ids.collision) {
        return collision_path(w, r);
    }
    if let Some(text) = vm.as_str(v) {
        return Err(err(t!(CoreCollisionNeedsValue, text = text)).with_hints(hints()));
    }
    if vm.native_ref(v).is_some_and(|r| r.class == ids.texture) {
        return Err(err(t!(CoreCollisionPictureNotCollision)).with_hints(hints()));
    }
    Err(err(t!(CoreCollisionNeedsLoad, found = vm.type_name(v))).with_hints(hints()))
}

/// `collision.path`.
fn get_collision_path(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Value, RuntimeError> {
    match collision_path(w, r)? {
        Some(p) => vm.new_string(p.as_str().to_owned()),
        None => Ok(Value::Nil),
    }
}

/// `print(collision)`: `collision("collisions/cat.mcol")`.
fn collision_to_string(
    _: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Option<String>, RuntimeError> {
    Ok(Some(match collision_path(w, r)? {
        Some(p) => format!("collision({:?})", p.as_str()),
        None => "collision(nil)".to_owned(),
    }))
}

/// `a == b` for collisions: the same file, whether a value or an object's part.
fn collision_operator(
    vm: &mut Vm<World>,
    w: &mut World,
    op: NativeOp,
    a: Value,
    b: Value,
) -> Result<Option<Value>, RuntimeError> {
    if op != NativeOp::Eq {
        return Ok(None);
    }
    let class = ids(w)?.collision;
    let file = |v: Value| {
        vm.native_ref(v)
            .filter(|r| r.class == class)
            .map(|r| collision_path(w, r).ok().flatten())
    };
    match (file(a), file(b)) {
        (Some(fa), Some(fb)) => Ok(Some(Value::Bool(fa.is_some() && fa == fb))),
        _ => Ok(None),
    }
}

/// `a == b` for fonts: the same file (`load.font` keeps one font per path), like textures.
fn font_operator(
    vm: &mut Vm<World>,
    w: &mut World,
    op: NativeOp,
    a: Value,
    b: Value,
) -> Result<Option<Value>, RuntimeError> {
    if op != NativeOp::Eq {
        return Ok(None);
    }
    let font = ids(w)?.font;
    let is_font = |v: Value| vm.native_ref(v).is_some_and(|r| r.class == font);
    if !(is_font(a) && is_font(b)) {
        return Ok(None);
    }
    let file = |v: Value| font_arg(vm, w, v).ok().flatten();
    let same = match (file(a), file(b)) {
        (Some(fa), Some(fb)) => fa == fb,
        _ => false,
    };
    Ok(Some(Value::Bool(same)))
}

fn font_arg(vm: &Vm<World>, w: &World, v: Value) -> Result<Option<ResPath>, RuntimeError> {
    if v.is_nil() {
        return Ok(None);
    }
    let ids = ids(w)?;
    match vm.native_ref(v).filter(|r| r.class == ids.font) {
        Some(r) => Ok(w
            .script
            .fonts
            .get(usize::try_from(r.handle.0).unwrap_or(usize::MAX))
            .cloned()),
        None if vm.as_str(v).is_some() => {
            Err(err(t!(CoreFontNeedsLoaded)).with_hints(super::docs::doc_hints("Text.font")))
        }
        None => Err(err(t!(CoreFontNeedsLoad, found = vm.type_name(v)))
            .with_hints(super::docs::doc_hints("Text.font"))),
    }
}

// ---- events ------------------------------------------------------------------------------

/// The hidden `event` value of a handler (`engine-api.md` §7.1) or of `input(event)`.
pub(crate) fn new_event_with(
    vm: &mut Vm<World>,
    w: &mut World,
    data: EventData,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.event;
    let h = w.script.events.insert(data);
    vm.new_native_object(class, NativeHandle(h))
}

/// A finger value (`touch[i]`, `event.touch`): a snapshot with `x`, `y`, `id`.
pub(crate) fn touch_value(
    vm: &mut Vm<World>,
    w: &mut World,
    finger: Finger,
) -> Result<Value, RuntimeError> {
    let class = ids(w)?.touch;
    let h = w.script.touches.insert(finger);
    vm.new_native_object(class, NativeHandle(h))
}

fn touch_field(w: &World, r: NativeRef, field: &str) -> Result<Value, RuntimeError> {
    let f = w
        .script
        .touches
        .get(r.handle.0)
        .ok_or_else(|| err(t!(CoreInternalFingerGone)))?;
    Ok(match field {
        "x" => Value::Float(f.x),
        "y" => Value::Float(f.y),
        _ => Value::Int(f.id),
    })
}

/// `event.touch`, `event.x`, `event.y`, `event.id`, `event.type`, `event.key`.
fn event_field(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    field: &str,
) -> Result<Value, RuntimeError> {
    let Some(data) = w.script.events.get_mut(r.handle.0) else {
        return Ok(Value::Nil);
    };
    let touch = data.touch;
    match field {
        "touch" => match touch {
            Some(f) => touch_value(vm, w, f),
            None => Ok(Value::Nil),
        },
        "x" => Ok(touch.map_or(Value::Nil, |f| Value::Float(f.x))),
        "y" => Ok(touch.map_or(Value::Nil, |f| Value::Float(f.y))),
        "id" => Ok(touch.map_or(Value::Nil, |f| Value::Int(f.id))),
        "type" => Ok(data.kind.map_or(Value::Nil, |k| vm.intern(k))),
        _ => match data.key.clone() {
            Some(k) => vm.new_string(k),
            None => Ok(Value::Nil),
        },
    }
}

fn event_object(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    other: bool,
) -> Result<Value, RuntimeError> {
    let data = w.script.events.get(r.handle.0);
    let id = data.and_then(|d| if other { d.other } else { d.object });
    match id {
        Some(id) if w.tree.is_alive(id) => object_value(vm, w, id),
        _ => Ok(Value::Nil),
    }
}

// ---- construction and lifetime -----------------------------------------------------------

/// Creates the node of a new script object (`Player()`, `create.class.Player(...)`), or
/// takes over the `.mscn` node the bindings are attaching a script to.
fn construct_node(
    vm: &mut Vm<World>,
    w: &mut World,
    class: NativeClassId,
    args: &[Value],
) -> Result<NativeHandle, RuntimeError> {
    let ids = ids(w)?;
    let (registry_class, name) = if class == ids.text {
        (ClassRegistry::TEXT, "Text")
    } else if class == ids.scroll {
        (ClassRegistry::SCROLL, "Scroll")
    } else if class == ids.joystick {
        (ClassRegistry::JOYSTICK, "Joystick")
    } else if class == ids.game_object {
        (ClassRegistry::GAME_OBJECT, "GameObject")
    } else {
        return Err(err(t!(CoreInternalUnknownEngineClass)));
    };
    if !args.is_empty() {
        return Err(err(t!(CoreObjectTakesNoValues, name = name)));
    }
    if let Some(id) = w.script.adopt.take() {
        let node_class = w.tree.get(id).map(|n| n.class());
        if node_class != Some(registry_class) {
            let found = node_class.map_or("?", |c| w.registry.class(c).name);
            let node = w.tree.name_any(id).unwrap_or("?").to_owned();
            return Err(err(t!(
                CoreObjectScriptClassMismatch,
                node = node,
                name = name,
                found = found
            )));
        }
        return Ok(handle(id));
    }
    check_not_drawing_with(w, Msg::CoreDrawCreatingNotAllowed)?;
    let kind =
        NodeKind::for_class(registry_class).ok_or_else(|| err(t!(CoreInternalNotNodeClass)))?;
    let id = w.tree.create("", kind).map_err(|e| err(e.to_string()))?;
    let _ = vm;
    Ok(handle(id))
}

/// Frees a node that never entered the scene (made with `Player()` and dropped, or whose
/// construction failed).
fn discard_detached(w: &mut World, id: NodeId) {
    let detached = w
        .tree
        .get(id)
        .is_some_and(|n| n.parent().is_none() && !n.is_in_tree())
        && w.tree.root() != Some(id);
    if detached {
        let _ = w.tree.discard(id);
    }
}

fn construct_failed(_: &mut Vm<World>, w: &mut World, r: NativeRef) {
    discard_detached(w, NodeId::from_bits(r.handle.0));
}

fn finalize_node(w: &mut World, _: NativeClassId, h: NativeHandle) {
    w.script.graveyard.remove(&h.0);
    discard_detached(w, NodeId::from_bits(h.0));
}

// ---- methods -----------------------------------------------------------------------------

fn receiver(vm: &Vm<World>, args: &[Value]) -> Result<NativeRef, RuntimeError> {
    args.first()
        .and_then(|&v| vm.native_ref(v))
        .ok_or_else(|| err(t!(CoreInternalNoObject)))
}

/// `obj.move(dx, dy)` (`engine-api.md` §10.4): with collisions for dynamic and kinematic
/// objects (in the next physics step), at once for the others.
fn object_move(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(vm, args)?;
    let dx = arg_number(vm, args, 1)?;
    let dy = arg_number(vm, args, 2)?;
    check_not_drawing(w, "move")?;
    let id = node_of(w, r)?;
    w.prepare_body(id);
    w.physics
        .move_object(&mut w.tree, &w.collisions, id, finite(dx), finite(dy));
    Ok(Value::Nil)
}

/// `obj.jump(speed)`: the upward speed in pixels per second (dynamic objects only).
fn object_jump(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let r = receiver(vm, args)?;
    let speed = arg_number(vm, args, 1)?;
    check_not_drawing(w, "jump")?;
    let id = node_of(w, r)?;
    w.prepare_body(id);
    match w.physics.jump(&w.tree, &w.collisions, id, finite(speed)) {
        Ok(()) => Ok(Value::Nil),
        Err(JumpError::NotDynamic) => {
            let name = w.tree.get(id).map_or("?", |n| n.name()).to_owned();
            // Joysticks, scrolls and their members never have a body: `type = dynamic` is
            // not the way out.
            if super::joystick::is_joystick(w, id) {
                return Err(err(t!(CoreJoystickNoJump, name = name))
                    .with_hints(super::docs::doc_hints("Joystick.type")));
            }
            if let Some(e) = super::scroll::body_problem(w, id) {
                return Err(e);
            }
            let message = match w
                .tree
                .get(id)
                .and_then(|n| n.kind.object())
                .and_then(|o| o.body_type)
            {
                Some(t) => t!(CoreObjectJumpNotDynamic, name = name, kind = t.as_str()),
                None => t!(CoreObjectJumpNotDynamicNil, name = name),
            };
            Err(err(message).with_hints([
                t!(CoreObjectNoteJumpDynamic, name = name),
                t!(CoreObjectExampleJump),
            ]))
        }
    }
}

/// What `isTouching(...)` / `isTouching.class(...)` look for.
enum TouchQuery {
    Name(String),
    Object(NodeId),
    Class(String),
}

fn touching_matches(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    query: TouchQuery,
) -> Result<Value, RuntimeError> {
    let id = node_of(w, r)?;
    w.prepare_body(id);
    let others = w.physics.touching(&w.tree, &w.collisions, id);
    let found = others.into_iter().any(|other| match &query {
        TouchQuery::Name(name) => w.tree.get(other).is_some_and(|n| n.name() == name),
        TouchQuery::Object(o) => other == *o,
        TouchQuery::Class(class) => modules::is_of_class(vm, w, other, class),
    });
    Ok(Value::Bool(found))
}

/// `obj.isTouching("Name")` (also an object: `isTouching(Enemy)`).
fn touching_call(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let usage = || {
        vec![
            t!(CoreTouchingUsage),
            t!(CoreTouchingExample),
            t!(CoreTouchingNoteClass),
        ]
    };
    let [arg] = args else {
        return Err(err(t!(
            LangCallWrongCount,
            name = "isTouching",
            expected = t!(LangCallArgsExact, count = 1),
            given = args.len()
        ))
        .with_hints(usage()));
    };
    if let Some(name) = vm.as_str(*arg) {
        let name = name.to_owned();
        return touching_matches(vm, w, r, TouchQuery::Name(name));
    }
    if let Some(other) = node_of_value(vm, w, *arg) {
        return touching_matches(vm, w, r, TouchQuery::Object(other));
    }
    Err(err(t!(CoreTouchingNeedsName, found = vm.type_name(*arg))).with_hints(usage()))
}

/// `obj.isTouching.class("Platform")`: touches an object of that class (or a subclass).
fn touching_class(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let r = receiver(vm, args)?;
    let class = arg_text(vm, args, 1)
        .map_err(|e| e.with_hints([t!(CoreTouchingUsageClass), t!(CoreTouchingExampleClass)]))?;
    modules::check_class_exists(vm, w, &class)?;
    touching_matches(vm, w, r, TouchQuery::Class(class))
}

// ---- create.class.X ------------------------------------------------------------------------

/// The callable behind `create.class.Player` / `create.Player`.
pub(crate) fn maker(vm: &mut Vm<World>, w: &mut World, class: &str) -> Result<Value, RuntimeError> {
    let id = ids(w)?.maker;
    let index = match w.script.makers.iter().position(|m| m == class) {
        Some(i) => i,
        None => {
            w.script.makers.push(class.to_owned());
            w.script.makers.len() - 1
        }
    };
    vm.new_native_object(id, NativeHandle(index as u64))
}

fn maker_call(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let class = usize::try_from(r.handle.0)
        .ok()
        .and_then(|i| w.script.makers.get(i))
        .cloned()
        .ok_or_else(|| err(t!(CoreInternalUnknownClassMaker)))?;
    modules::create_class(vm, w, &class, args)
}

/// `create.class.<Name>`.
fn factory_member(
    vm: &mut Vm<World>,
    w: &mut World,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name).map(str::to_owned) else {
        return Ok(None);
    };
    if !modules::project_has_class(vm, &name) {
        return Err(err(t!(CoreClassNoClass, name = name)));
    }
    maker(vm, w, &name).map(Some)
}

/// `create.class("Player", 0, 0)`: the class name goes after the dot.
fn factory_call(
    vm: &mut Vm<World>,
    _: &mut World,
    _: NativeRef,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let example = match args.first().and_then(|&v| vm.as_str(v)) {
        Some(name) if is_identifier(name) => {
            t!(CoreClassExample, name = name)
        }
        _ => t!(CoreClassExampleDefault),
    };
    Err(err(t!(CoreClassNotAFunction)).with_hints(vec![t!(CoreClassUsage), example]))
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

// ---- registration ------------------------------------------------------------------------

/// Read/write node properties: `props!(desc; "x", "y")`.
macro_rules! props {
    ($desc:expr; $($name:literal),* $(,)?) => {
        $desc $(.property(
            $name,
            LockType::Any,
            |vm, w, r| get_node_prop(vm, w, r, $name),
            Some(|vm, w, r, v| set_node_prop(vm, w, r, $name, v)),
        ))*
    };
}

/// Read-only node properties (parts, values of later milestones).
macro_rules! read_only {
    ($desc:expr; $($name:literal),* $(,)?) => {
        $desc $(.property($name, LockType::Any, |vm, w, r| get_node_prop(vm, w, r, $name), None))*
    };
}

/// Properties of a part: `part_props!(desc; "scale" => "texture.scale")`.
macro_rules! part_props {
    ($desc:expr; $($name:literal => $full:literal),* $(,)?) => {
        $desc $(.property(
            $name,
            LockType::Any,
            |vm, w, r| get_part_prop(vm, w, r, $full),
            Some(|vm, w, r, v| set_part_prop(vm, w, r, $full, v)),
        ))*
    };
}

/// The script names of the registry's node properties bound above (parts are bound
/// through their part classes). A test checks this list against the registry.
#[cfg(test)]
pub(crate) const GAME_OBJECT_PROPERTIES: &[&str] = &[
    "name",
    "x",
    "y",
    "xy",
    "rotation",
    "scale",
    "size",
    "alpha",
    "color",
    "texture",
    "rounding",
    "shape",
    "fixed",
    "visible",
    "flipX",
    "type",
    "gravity",
    "collision",
];
#[cfg(test)]
pub(crate) const TEXT_PROPERTIES: &[&str] = &["text", "font"];
#[cfg(test)]
pub(crate) const SCROLL_PROPERTIES: &[&str] = &["objects", "deadzone", "direction", "momentum"];
#[cfg(test)]
pub(crate) const JOYSTICK_PROPERTIES: &[&str] =
    &["type", "radius", "deadzone", "strength", "angle", "active"];
#[cfg(test)]
pub(crate) const CAMERA_PROPERTIES: &[&str] = &["name", "x", "y", "zoom", "offset", "smooth"];

/// Registers the engine classes. Returns their ids (the `camera` module is added later).
pub(crate) fn register_classes(vm: &mut Vm<World>) -> Result<NativeIds, String> {
    let node_hooks = NativeHooks {
        to_string: Some(object_to_string),
        nil_hint: Some(object_nil_hint),
        on_construct_failed: Some(construct_failed),
        finalize: Some(finalize_node),
        ..NativeHooks::default()
    };
    let game_object = props!(NativeClassDesc::<World>::new("GameObject");
        "name", "x", "y", "xy", "rotation", "scale", "size", "alpha", "color", "texture",
        "rounding", "shape", "fixed", "visible", "flipX", "type", "gravity", "collision");
    let game_object = read_only!(game_object; "body", "groundCheck", "isGrounded", "isTouching")
        .property(
            "animation",
            LockType::Any,
            |vm, w, r| get_node_prop(vm, w, r, "animation"),
            Some(|_, w, r, _| {
                let id = node_of(w, r)?;
                let name = w.tree.name_any(id).unwrap_or("obj").to_owned();
                Err(super::anim::set_error(&name))
            }),
        )
        // False once the object was destroyed (every other access then fails), so loops over
        // `find.objects(...)` can skip the dead ones (`docs/m15.1.md` §3).
        .property(
            "exists",
            LockType::Any,
            |_, w, r| Ok(Value::Bool(w.tree.is_alive(NodeId::from_bits(r.handle.0)))),
            None,
        )
        .method("move", 2, Some(2), object_move)
        .method("jump", 1, Some(1), object_jump)
        .method("shake", 3, Some(3), super::shake::object_shake)
        .constructor(construct_node)
        .hooks(node_hooks);
    let game_object = vm.register_native_class(game_object)?;
    let text = props!(NativeClassDesc::<World>::new("Text").parent(game_object); "text", "font");
    let text = vm.register_native_class(text)?;
    let scroll = props!(NativeClassDesc::<World>::new("Scroll").parent(game_object);
        "objects", "deadzone", "direction", "momentum");
    let scroll = read_only!(scroll; "scroll");
    let scroll = vm.register_native_class(scroll)?;
    let scroll_position = part_props!(NativeClassDesc::<World>::new("ScrollPosition");
        "x" => "scroll.x", "y" => "scroll.y")
    .property(
        "maxX",
        LockType::Any,
        |vm, w, r| get_part_prop(vm, w, r, "scroll.maxX"),
        None,
    )
    .property(
        "maxY",
        LockType::Any,
        |vm, w, r| get_part_prop(vm, w, r, "scroll.maxY"),
        None,
    );
    let scroll_position = vm.register_native_class(scroll_position)?;
    // `type` (the joystick's mode) is the inherited GameObject property; the registry
    // gives it the joystick's values.
    let joystick = props!(NativeClassDesc::<World>::new("Joystick").parent(game_object);
        "radius", "deadzone");
    let joystick = read_only!(joystick; "strength", "angle", "active", "knob", "direction");
    let joystick = vm.register_native_class(joystick)?;
    let joystick_knob = vm.register_native_class(super::joystick::knob_class())?;
    let joystick_direction = vm.register_native_class(super::joystick::direction_class())?;
    let camera = props!(NativeClassDesc::<World>::new("Camera");
        "name", "x", "y", "zoom", "offset", "smooth");
    let camera = read_only!(camera; "limit").hooks(node_hooks);
    let camera = vm.register_native_class(camera)?;

    let texture = part_props!(NativeClassDesc::<World>::new("Texture");
        "scale" => "texture.scale", "rounding" => "texture.rounding", "flipX" => "texture.flipX")
    .hooks(NativeHooks {
        operator: Some(texture_operator),
        ..NativeHooks::default()
    });
    let texture = vm.register_native_class(texture)?;
    let font =
        vm.register_native_class(NativeClassDesc::<World>::new("Font").hooks(NativeHooks {
            operator: Some(font_operator),
            ..NativeHooks::default()
        }))?;
    let color = NativeClassDesc::<World>::new("Color")
        .property(
            "r",
            LockType::Any,
            |_, w, r| get_channel(w, r, 0),
            Some(|vm, w, r, v| set_channel(vm, w, r, 0, v)),
        )
        .property(
            "g",
            LockType::Any,
            |_, w, r| get_channel(w, r, 1),
            Some(|vm, w, r, v| set_channel(vm, w, r, 1, v)),
        )
        .property(
            "b",
            LockType::Any,
            |_, w, r| get_channel(w, r, 2),
            Some(|vm, w, r, v| set_channel(vm, w, r, 2, v)),
        )
        .property(
            "a",
            LockType::Any,
            |_, w, r| get_channel(w, r, 3),
            Some(|vm, w, r, v| set_channel(vm, w, r, 3, v)),
        )
        .hooks(NativeHooks {
            to_string: Some(color_to_string),
            finalize: Some(|w, _, h| w.script.colors.remove(h.0)),
            ..NativeHooks::default()
        });
    let color = vm.register_native_class(color)?;
    let body = part_props!(NativeClassDesc::<World>::new("Body");
        "rounding" => "body.rounding", "shape" => "body.shape", "canRotate" => "body.canRotate",
        "sensor" => "body.sensor", "friction" => "body.friction", "bounce" => "body.bounce");
    let body = vm.register_native_class(body)?;
    let ground_check = part_props!(NativeClassDesc::<World>::new("GroundCheck");
        "distance" => "groundCheck.distance", "angle" => "groundCheck.angle");
    let ground_check = vm.register_native_class(ground_check)?;
    let camera_limit = part_props!(NativeClassDesc::<World>::new("CameraLimit");
        "left" => "limit.left", "right" => "limit.right", "top" => "limit.top",
        "bottom" => "limit.bottom");
    let camera_limit = vm.register_native_class(camera_limit)?;
    // Named as scripts write it, so messages say `isTouching has no method 'X'`.
    let is_touching = vm.register_native_class(
        NativeClassDesc::<World>::new("isTouching")
            .method("class", 1, Some(1), touching_class)
            .hooks(NativeHooks {
                call: Some(touching_call),
                ..NativeHooks::default()
            }),
    )?;
    let event = NativeClassDesc::<World>::new("Event")
        .property(
            "object",
            LockType::Any,
            |vm, w, r| event_object(vm, w, r, false),
            None,
        )
        .property(
            "other",
            LockType::Any,
            |vm, w, r| event_object(vm, w, r, true),
            None,
        )
        // Presses injected by name (tests) have no finger.
        .property(
            "touch",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "touch"),
            None,
        )
        .property(
            "x",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "x"),
            None,
        )
        .property(
            "y",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "y"),
            None,
        )
        .property(
            "id",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "id"),
            None,
        )
        .property(
            "type",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "type"),
            None,
        )
        .property(
            "key",
            LockType::Any,
            |vm, w, r| event_field(vm, w, r, "key"),
            None,
        )
        // `released` because a scroll took the finger (`docs/m15.1.md` §6).
        .property(
            "scrolled",
            LockType::Any,
            |_, w, r| {
                Ok(Value::Bool(
                    w.script.events.get(r.handle.0).is_some_and(|d| d.scrolled),
                ))
            },
            None,
        )
        .hooks(NativeHooks {
            finalize: Some(|w, _, h| w.script.events.remove(h.0)),
            nil_hint: Some(event_nil_hint),
            ..NativeHooks::default()
        });
    let event = vm.register_native_class(event)?;
    let touch = NativeClassDesc::<World>::new("Touch")
        .property("x", LockType::Any, |_, w, r| touch_field(w, r, "x"), None)
        .property("y", LockType::Any, |_, w, r| touch_field(w, r, "y"), None)
        .property("id", LockType::Any, |_, w, r| touch_field(w, r, "id"), None)
        .hooks(NativeHooks {
            finalize: Some(|w, _, h| w.script.touches.remove(h.0)),
            ..NativeHooks::default()
        });
    let touch = vm.register_native_class(touch)?;
    let maker = vm.register_native_class(NativeClassDesc::<World>::new("ClassMaker").hooks(
        NativeHooks {
            call: Some(maker_call),
            ..NativeHooks::default()
        },
    ))?;
    // Named as scripts write them, so messages say `create.shape has no method 'X'`.
    let class_factory = vm.register_native_class(
        NativeClassDesc::<World>::new("create.class").hooks(NativeHooks {
            get_member: Some(factory_member),
            call: Some(factory_call),
            ..NativeHooks::default()
        }),
    )?;
    let shape_factory = vm.register_native_class(
        NativeClassDesc::<World>::new("create.shape")
            .method("Square", 5, Some(5), modules::shape_square)
            .method("Circle", 4, Some(4), modules::shape_circle)
            .method("square", 5, Some(5), modules::shape_square)
            .method("circle", 4, Some(4), modules::shape_circle),
    )?;
    let sound = vm.register_native_class(super::sound::sound_class())?;
    let animation = vm.register_native_class(super::anim::animation_class())?;
    let collision =
        part_props!(NativeClassDesc::<World>::new("Collision"); "flipX" => "collision.flipX")
            .property("path", LockType::Any, get_collision_path, None)
            .hooks(NativeHooks {
                to_string: Some(collision_to_string),
                operator: Some(collision_operator),
                ..NativeHooks::default()
            });
    let collision = vm.register_native_class(collision)?;
    Ok(NativeIds {
        game_object,
        text,
        camera,
        scroll,
        scroll_position,
        joystick,
        joystick_knob,
        joystick_direction,
        texture,
        font,
        color,
        body,
        ground_check,
        camera_limit,
        is_touching,
        event,
        touch,
        maker,
        class_factory,
        shape_factory,
        sound,
        animation,
        collision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every registry property of the node classes is reachable from scripts: directly, or
    // through a part (`texture.scale` → the Texture part's `scale`).
    #[test]
    fn bindings_cover_the_registry() {
        let r = ClassRegistry::builtin();
        let parts = [
            "texture.scale",
            "texture.rounding",
            "texture.flipX",
            "collision.flipX",
            "body.rounding",
            "body.shape",
            "body.canRotate",
            "body.sensor",
            "body.friction",
            "body.bounce",
            "groundCheck.distance",
            "groundCheck.angle",
            "limit.left",
            "limit.right",
            "limit.top",
            "limit.bottom",
            "scroll.x",
            "scroll.y",
            "scroll.maxX",
            "scroll.maxY",
            "knob.color",
            "knob.texture",
            "knob.size",
            "direction.x",
            "direction.y",
        ];
        for (class, own) in [
            (ClassRegistry::GAME_OBJECT, GAME_OBJECT_PROPERTIES),
            (ClassRegistry::TEXT, TEXT_PROPERTIES),
            (ClassRegistry::CAMERA, CAMERA_PROPERTIES),
            (ClassRegistry::SCROLL, SCROLL_PROPERTIES),
            (ClassRegistry::JOYSTICK, JOYSTICK_PROPERTIES),
        ] {
            for p in r.class(class).properties.iter() {
                assert!(
                    own.contains(&p.name) || parts.contains(&p.name),
                    "{} is not bound",
                    p.name
                );
            }
        }
        assert_eq!(tween_group("y"), "xy");
        assert_eq!(tween_group("color.g"), "color");
        assert_eq!(tween_group("alpha"), "alpha");
    }
}
