//! `Joystick` for scripts (`docs/m15.1.md` §8): `create.Joystick`, the `knob` part
//! (`Move.knob.color`, `texture`, `size`), the `direction` part (`Move.direction.x`, `y`) and
//! the errors of `type`. The behavior lives in [`crate::joystick`].

use murka_i18n::t;
use murka_lang::{LockType, NativeClassDesc, NativeRef, RuntimeError, Value, Vm};

use super::modules;
use super::objects::{
    cancel_tweens, check_property_range, node_of, object_value, texture_arg, texture_value,
    to_color,
};
use super::values::{
    arg_number, check_color_range, check_not_drawing, destroyed, err, to_property_data,
};
use crate::classdb::PropValue;
use crate::engine::World;
use crate::node::NodeKind;
use crate::tree::NodeId;
use crate::value::DataValue;

/// `Move.knob` (`color`, `texture`, `size`).
pub(crate) const PART_KNOB: u32 = 11;
/// `Move.direction` (`x`, `y`).
pub(crate) const PART_DIRECTION: u32 = 12;
/// `Move.knob.color`: a view of the knob's color, so `Move.knob.color.r = 0.5` sticks like
/// `obj.color.r = ...` does.
pub(crate) const PART_KNOB_COLOR: u32 = 13;

/// The knob color of the joystick behind a `knob.color` view.
pub(crate) fn knob_color_of(w: &World, id: NodeId) -> Option<crate::value::Color> {
    match w.tree.get(id).map(|n| &n.kind) {
        Some(NodeKind::Joystick(_, j)) => Some(j.knob_color),
        _ => None,
    }
}

/// Writes the knob color of the joystick behind a `knob.color` view.
pub(crate) fn set_knob_color(w: &mut World, id: NodeId, color: crate::value::Color) {
    if let Some(NodeKind::Joystick(_, j)) = w.tree.get_mut(id).map(|n| &mut n.kind) {
        j.knob_color = color;
    }
}

pub(crate) fn is_joystick(w: &World, id: NodeId) -> bool {
    matches!(
        w.tree.get(id).map(|n| &n.kind),
        Some(NodeKind::Joystick(..))
    )
}

/// `Move.type = <bool>`: written inside a class, `fixed` is the object's own `fixed`
/// (`docs/m15.1.md` §8, answer 84a), so the bare word cannot be used there.
pub(crate) fn type_problem(w: &World, id: NodeId, data: &DataValue) -> Option<RuntimeError> {
    if !is_joystick(w, id) {
        return None;
    }
    let name = match w.tree.name_any(id) {
        Some(n) if !n.is_empty() => t!(CoreJoystickSubjectNamed, name = n),
        // Still being made (a class-body line).
        _ => t!(CoreJoystickSubjectThis),
    };
    let mut hints = super::docs::doc_hints("Joystick.type");
    let message = match data {
        DataValue::Bool(_) => {
            hints.push(t!(CoreJoystickNoteFixedInClass));
            t!(CoreJoystickTypeBool, name = name)
        }
        DataValue::Str(s) if matches!(s.as_str(), "static" | "kinematic") => {
            hints.push(t!(CoreJoystickNoteNoBodyType));
            t!(CoreJoystickTypeGot, name = name, got = s)
        }
        DataValue::Nil => {
            t!(CoreJoystickTypeNil, name = name)
        }
        _ => return None,
    };
    Some(err(message).with_hints(hints))
}

/// `Move.body.shape = ...`, `Move.collision = ...`: a joystick has no physics body.
pub(crate) fn body_problem(w: &World, id: NodeId, what: &str) -> Option<RuntimeError> {
    if !is_joystick(w, id) {
        return None;
    }
    let name = w.tree.name_any(id).unwrap_or("Joystick");
    Some(
        err(t!(CoreJoystickNoBody, name = name, what = what))
            .with_hints(super::docs::doc_hints("Joystick.type")),
    )
}

/// `Move.knob` / `Move.direction`.
pub(crate) fn part(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
) -> Result<Value, RuntimeError> {
    let ids = super::objects::ids(w)?;
    match name {
        "knob" => vm.new_native_part(ids.joystick_knob, r, PART_KNOB),
        _ => vm.new_native_part(ids.joystick_direction, r, PART_DIRECTION),
    }
}

fn knob_get(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    member: &str,
) -> Result<Value, RuntimeError> {
    let id = node_of(w, r)?;
    let Some(NodeKind::Joystick(_, j)) = w.tree.get(id).map(|n| &n.kind) else {
        return Err(destroyed(w, id));
    };
    match member {
        "color" => {
            let ids = super::objects::ids(w)?;
            vm.new_native_part(ids.color, r, PART_KNOB_COLOR)
        }
        "texture" => match j.knob_texture.clone() {
            Some(path) => texture_value(vm, w, path),
            None => Ok(Value::Nil),
        },
        // Without a size: the radius (half the base).
        _ => Ok(Value::Float(j.knob_size.unwrap_or(j.radius))),
    }
}

fn knob_set(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    member: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    let full = format!("knob.{member}");
    check_not_drawing(w, &format!("changing '{full}'"))?;
    let id = node_of(w, r)?;
    let hints = || super::docs::doc_hints(&format!("JoystickKnob.{member}"));
    let value = match member {
        "color" => {
            let color = to_color(vm, w, v).map_err(|e| e.with_hints(hints()))?;
            check_color_range(w, &full, &color)?;
            PropValue::Color(color.clamped())
        }
        "texture" => {
            let path = texture_arg(vm, w, v).map_err(|e| e.with_hints(hints()))?;
            path.map_or(PropValue::Nil, PropValue::Res)
        }
        _ => {
            let data = to_property_data(vm, v).map_err(err)?;
            check_property_range(w, id, &full, &data)?;
            let class = crate::classdb::ClassRegistry::JOYSTICK;
            let info = w
                .registry
                .property(class, &full)
                .map(|(_, i)| i.clone())
                .ok_or_else(|| err(t!(CoreJoystickNoProperty, name = full)))?;
            info.convert(&data)
                .map_err(|m| err(m).with_hints(hints()))?
        }
    };
    if let Some(node) = w.tree.get_mut(id) {
        node.kind
            .set(&full, value)
            .map_err(|_| err(t!(CoreObjectCannotSetValue, name = full)))?;
    }
    if member == "texture" {
        w.resolve_knob_texture(id).map_err(err)?;
    }
    cancel_tweens(vm, w, id, &full);
    Ok(())
}

fn direction_get(w: &World, r: NativeRef, axis: usize) -> Result<Value, RuntimeError> {
    let id = node_of(w, r)?;
    match w.tree.get(id).map(|n| &n.kind) {
        Some(NodeKind::Joystick(_, j)) => Ok(Value::Float(j.direction[axis])),
        _ => Err(destroyed(w, id)),
    }
}

/// The `knob` part class.
pub(crate) fn knob_class() -> NativeClassDesc<World> {
    let mut desc = NativeClassDesc::<World>::new("JoystickKnob");
    desc = desc
        .property(
            "color",
            LockType::Any,
            |vm, w, r| knob_get(vm, w, r, "color"),
            Some(|vm, w, r, v| knob_set(vm, w, r, "color", v)),
        )
        .property(
            "texture",
            LockType::Any,
            |vm, w, r| knob_get(vm, w, r, "texture"),
            Some(|vm, w, r, v| knob_set(vm, w, r, "texture", v)),
        )
        .property(
            "size",
            LockType::Any,
            |vm, w, r| knob_get(vm, w, r, "size"),
            Some(|vm, w, r, v| knob_set(vm, w, r, "size", v)),
        );
    desc
}

/// The `direction` part class (read only).
pub(crate) fn direction_class() -> NativeClassDesc<World> {
    NativeClassDesc::<World>::new("JoystickDirection")
        .property("x", LockType::Any, |_, w, r| direction_get(w, r, 0), None)
        .property("y", LockType::Any, |_, w, r| direction_get(w, r, 1), None)
}

/// `create.Joystick(name, x, y, width, height, radius)` (also `create.joystick`).
pub(crate) fn create_joystick(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    let name = super::values::arg_text(vm, args, 1)?;
    super::shake::check_object_name(&name)?;
    let x = arg_number(vm, args, 2)?;
    let y = arg_number(vm, args, 3)?;
    let width = arg_number(vm, args, 4)?;
    let height = arg_number(vm, args, 5)?;
    let radius = arg_number(vm, args, 6)?;
    super::scroll::check_finite(
        w,
        &[("width", width), ("height", height), ("radius", radius)],
        "create.Joystick",
    )?;
    if w.script.strict_ranges && radius < 0.0 {
        return Err(
            super::values::out_of_range("radius", &t!(CoreRangeAtLeast, min = 0), radius)
                .with_hints(super::docs::doc_hints("create.Joystick")),
        );
    }
    let _ = w.scroll.take_problems();
    let id = w
        .create_joystick(&name, x, y, [width, height], radius)
        .map_err(modules::engine_error)?;
    // A scroll that names it says why it cannot take it.
    super::scroll::joined(w)?;
    object_value(vm, w, id)
}
