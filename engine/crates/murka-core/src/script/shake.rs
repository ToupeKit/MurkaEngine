//! `obj.shake(magnitude, frequency, seconds)` and `camera.shake(...)` (`docs/m15.1.md` §5), and
//! the reserved object name `Camera` (§5.1).

use murka_i18n::t;
use murka_lang::{NativeRef, RuntimeError, Value, Vm};

use super::modules::camera_node;
use super::objects::node_of;
use super::values::{arg_number, check_not_drawing, err};
use crate::engine::World;
use crate::shake::{MAX_FREQUENCY, MAX_MAGNITUDE, MIN_FREQUENCY};
use crate::tree::NodeId;

/// The reserved name and why (`Camera` is the camera, §5.1).
pub(crate) const RESERVED_NAME: &str = "Camera";

/// The message and hints for an object that is named `Camera` (`None`: the name is fine).
/// Shared by the compile-time check of a literal name and the run-time checks.
pub(crate) fn reserved_name_problem(name: &str) -> Option<(String, Vec<String>)> {
    if name != RESERVED_NAME {
        return None;
    }
    Some((
        t!(CoreShakeReservedName),
        vec![t!(CoreShakeNoteReserved), t!(CoreShakeExampleReserved)],
    ))
}

/// The run-time error for an object that is named `Camera`.
pub(crate) fn check_object_name(name: &str) -> Result<(), RuntimeError> {
    match reserved_name_problem(name) {
        Some((message, hints)) => Err(err(message).with_hints(hints)),
        None => Ok(()),
    }
}

/// What the three arguments ask for: `None` stops the shake.
fn shake_args(vm: &Vm<World>, args: &[Value]) -> Result<Option<(f64, f64, f64)>, RuntimeError> {
    let magnitude = arg_number(vm, args, 1)?;
    let frequency = arg_number(vm, args, 2)?;
    let seconds = arg_number(vm, args, 3)?;
    // The usage, example and notes of the call are added to every error here.
    let bad = |message: String| err(message).with_usage();
    for (what, v) in [
        ("magnitude", magnitude),
        ("frequency", frequency),
        ("seconds", seconds),
    ] {
        if !v.is_finite() || v < 0.0 {
            return Err(bad(t!(CoreShakeMinZero, what = what, got = v)));
        }
    }
    // 0 magnitude or 0 seconds stops the shake; then the frequency does not matter.
    if magnitude == 0.0 || seconds == 0.0 {
        return Ok(None);
    }
    if magnitude > MAX_MAGNITUDE {
        return Err(bad(t!(
            CoreShakeMaxMagnitude,
            max = MAX_MAGNITUDE,
            got = magnitude
        )));
    }
    if !(MIN_FREQUENCY..=MAX_FREQUENCY).contains(&frequency) {
        return Err(bad(t!(
            CoreShakeFrequencyRange,
            min = MIN_FREQUENCY,
            max = MAX_FREQUENCY,
            got = frequency
        )));
    }
    Ok(Some((magnitude, frequency, seconds)))
}

/// `obj.shake(magnitude, frequency, seconds)`: the picture of the object (and its children)
/// shakes; its position, body and touches do not move.
pub(crate) fn object_shake(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let r: NativeRef = args
        .first()
        .and_then(|&v| vm.native_ref(v))
        .ok_or_else(|| err(t!(CoreInternalNoObject)))?;
    let shake = shake_args(vm, args)?;
    check_not_drawing(w, "shake")?;
    let id: NodeId = node_of(w, r)?;
    w.set_shake(id, shake);
    Ok(Value::Nil)
}

/// `camera.shake(magnitude, frequency, seconds)`: the whole view shakes (`fixed` objects
/// stay still).
pub(crate) fn camera_shake(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let shake = shake_args(vm, args)?;
    check_not_drawing(w, "camera.shake")?;
    // Stopping needs no camera: there is nothing to stop in a scene without one.
    let Some(id) = camera_node(vm, w, shake.is_some())? else {
        return Ok(Value::Nil);
    };
    w.set_shake(id, shake);
    Ok(Value::Nil)
}
