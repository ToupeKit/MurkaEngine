//! Frame animations for scripts (milestone M12, `docs/engine-api.md` §12):
//! `create.Animation(name, frames...)` and the `obj.animation` part (`play`, `stop`,
//! `pause`, `resume`, `speed`, `loop`, `name`). The playback itself is in
//! [`crate::animation`] and runs in the engine's ANIMATE phase.

use murka_lang::{LockType, NativeClassDesc, NativeRef, RuntimeError, Value, Vm};

use super::modules::project_file;
use super::objects::{cancel_tweens, ids, node_of};
use super::values::{arg_text, check_not_drawing, check_range, err, finite};
use crate::animation::{AnimPhase, AnimState};
use crate::classdb::{Range, ResKind};
use crate::engine::World;
use crate::tree::NodeId;
use crate::value::DataValue;

/// The name of `play`'s frame rate in range errors.
const PLAY_FPS: &str = "the fps of animation.play";

/// `Player.animation = "CatRun"`: the part is not set, its `play` is called.
pub(crate) fn set_error(object: &str) -> RuntimeError {
    err(format!(
        "{object}.animation cannot be set: play an animation with \
         {object}.animation.play(\"Name\", fps, loop)"
    ))
    .with_hints([
        format!("usage: {object}.animation.play(name, fps = 12, loop = true)"),
        format!("example: {object}.animation.play(\"CatRun\", 12, true)"),
        "note: a still picture: obj.texture = load.texture(\"cat.png\")".to_owned(),
    ])
}

/// `create.Animation(name, frames...)`: every frame is a picture of the project (or a list
/// of them); all are decoded now, so playing never waits for a file.
pub(crate) fn create_animation(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create.Animation")?;
    let name = arg_text(vm, args, 1)?;
    if name.is_empty() {
        return Err(err("an animation needs a name, got \"\"").with_usage());
    }
    let mut texts = Vec::new();
    for (i, &v) in args.iter().enumerate().skip(2) {
        if let Some(items) = vm.list_items(v) {
            for &item in items {
                texts.push((i, item));
            }
        } else {
            texts.push((i, v));
        }
    }
    if texts.is_empty() {
        return Err(err(format!("the animation '{name}' needs at least one picture")).with_usage());
    }
    let mut frames = Vec::with_capacity(texts.len());
    for (i, v) in texts {
        let Some(text) = vm.as_str(v) else {
            return Err(RuntimeError::bad_argument(
                i,
                "a picture path in quotes",
                vm.type_name(v),
            ));
        };
        let path = project_file(w.vfs(), text, ResKind::Texture, "create.Animation")
            .map_err(|(message, hints)| err(message).with_usage().with_hints(hints))?;
        let vfs = w.vfs_rc();
        w.textures
            .load(vfs.as_ref(), &path)
            .map_err(|m| err(m).with_usage())?;
        frames.push(path);
    }
    w.animations.define(&name, frames);
    Ok(Value::Nil)
}

fn receiver(vm: &Vm<World>, args: &[Value]) -> Result<NativeRef, RuntimeError> {
    args.first()
        .and_then(|&v| vm.native_ref(v))
        .ok_or_else(|| err("internal error: no animation part"))
}

fn state(w: &World, id: NodeId) -> Result<&AnimState, RuntimeError> {
    w.tree
        .get(id)
        .and_then(|n| n.kind.object())
        .map(|o| &o.animation)
        .ok_or_else(|| err("only objects have an animation"))
}

fn state_mut(w: &mut World, id: NodeId) -> Result<&mut AnimState, RuntimeError> {
    w.tree
        .get_mut(id)
        .and_then(|n| n.kind.object_mut())
        .map(|o| &mut o.animation)
        .ok_or_else(|| err("only objects have an animation"))
}

/// A frame rate set by a script: a finite number, 0 or more; out of range (also NaN and
/// infinity) is an error in runs that stop on errors and is the nearest allowed value in
/// exported games (`engine-api.md` §4.3): infinity there is the largest speed, not 0.
fn fps_value(w: &World, what: &str, doc: &str, fps: f64) -> Result<f64, RuntimeError> {
    check_range(
        w,
        what,
        Some(Range::NON_NEGATIVE),
        &DataValue::Float(fps),
        || super::docs::doc_hints(doc),
    )?;
    if fps == f64::INFINITY && w.script.strict_ranges {
        let mut lines = super::docs::doc_hints(doc);
        lines.push(
            "note: an exported game does not stop here: it uses the largest speed".to_owned(),
        );
        return Err(err(format!(
            "{what} must be a finite number of frames per second (0 or more), got inf"
        ))
        .with_hints(lines));
    }
    Ok(clamp_fps(fps))
}

/// NaN and negative speeds are 0, infinity is the largest finite speed.
fn clamp_fps(fps: f64) -> f64 {
    if fps == f64::INFINITY {
        f64::MAX
    } else {
        finite(fps).max(0.0)
    }
}

/// "there is no animation named 'X'" with a close name, or how to make one.
fn no_animation(w: &World, name: &str) -> RuntimeError {
    let names = w.animations.names();
    let close = murka_lang::docs::close_matches(name, names.iter().copied(), |_| false);
    match close.first() {
        Some(c) => err(format!(
            "there is no animation named '{name}' (did you mean '{c}'?)"
        ))
        .with_usage(),
        // The usage's note says how to make one.
        None => err(format!("there is no animation named '{name}'")).with_usage(),
    }
}

/// `obj.animation.play(name, fps, loop)`: starts at the first frame. Playing the animation
/// that already plays (or is paused) keeps its frame and only takes the new speed and
/// loop, so calling `play` every frame from `update` works.
fn play(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "animation.play")?;
    let r = receiver(vm, args)?;
    let id = node_of(w, r)?;
    let v = args.get(1).copied().unwrap_or(Value::Nil);
    let name = match vm.as_str(v) {
        Some(text) => text.to_owned(),
        None => {
            return Err(RuntimeError::bad_argument(
                1,
                "an animation name in quotes",
                vm.type_name(v),
            ));
        }
    };
    let fps = match args.get(2).copied() {
        None | Some(Value::Nil) => None,
        Some(Value::Int(n)) => Some(fps_value(w, PLAY_FPS, "Animation.play", n as f64)?),
        Some(Value::Float(f)) => Some(fps_value(w, PLAY_FPS, "Animation.play", f)?),
        Some(other) => {
            return Err(RuntimeError::bad_argument(
                2,
                "a number of frames per second",
                vm.type_name(other),
            )
            .with_hints(["note: write the number without quotes: 12, not \"12\"".to_owned()]));
        }
    };
    let looped = match args.get(3).copied() {
        None | Some(Value::Nil) => None,
        Some(Value::Bool(b)) => Some(b),
        Some(other) => {
            return Err(RuntimeError::bad_argument(
                3,
                "true (repeat) or false (play once)",
                vm.type_name(other),
            ));
        }
    };
    let Some(first) = w.animations.frames(&name).and_then(|f| f.first()).cloned() else {
        return Err(no_animation(w, &name));
    };
    if fps.is_some() {
        cancel_tweens(vm, w, id, "animation.speed");
    }
    let a = state_mut(w, id)?;
    if let Some(fps) = fps {
        a.speed = fps;
    }
    if let Some(looped) = looped {
        a.looped = looped;
    }
    let same = a.current.as_deref() == Some(name.as_str())
        && matches!(a.phase, AnimPhase::Playing | AnimPhase::Paused);
    a.phase = AnimPhase::Playing;
    if !same {
        a.current = Some(name);
        a.frame = 0;
        a.time = 0.0;
        w.show_first_frame(id, &first);
    }
    Ok(Value::Nil)
}

/// `stop`: stops and shows the first frame; `name` becomes `nil`.
fn stop(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "animation.stop")?;
    let id = node_of(w, receiver(vm, args)?)?;
    let a = state_mut(w, id)?;
    a.phase = AnimPhase::Stopped;
    a.frame = 0;
    a.time = 0.0;
    let first = a
        .current
        .clone()
        .and_then(|name| w.animations.frames(&name)?.first().cloned());
    if let Some(first) = first {
        w.show_frame(id, &first);
    }
    Ok(Value::Nil)
}

/// `pause`: freezes on the current frame (only a playing animation).
fn pause(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "animation.pause")?;
    let id = node_of(w, receiver(vm, args)?)?;
    let a = state_mut(w, id)?;
    if a.phase == AnimPhase::Playing {
        a.phase = AnimPhase::Paused;
    }
    Ok(Value::Nil)
}

/// `resume`: goes on after `pause` (a stopped or finished animation needs `play`).
fn resume(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "animation.resume")?;
    let id = node_of(w, receiver(vm, args)?)?;
    let a = state_mut(w, id)?;
    if a.phase == AnimPhase::Paused {
        a.phase = AnimPhase::Playing;
    }
    Ok(Value::Nil)
}

fn get(vm: &mut Vm<World>, w: &mut World, r: NativeRef, name: &str) -> Result<Value, RuntimeError> {
    let id = node_of(w, r)?;
    let a = state(w, id)?;
    Ok(match name {
        "speed" => Value::Float(a.speed),
        "loop" => Value::Bool(a.looped),
        "name" => match a.name() {
            Some(n) => {
                let n = n.to_owned();
                vm.new_string(n)?
            }
            None => Value::Nil,
        },
        _ => Value::Nil,
    })
}

fn set(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    check_not_drawing(w, &format!("changing 'animation.{name}'"))?;
    let id = node_of(w, r)?;
    match name {
        "speed" => {
            let fps = match v {
                Value::Int(n) => n as f64,
                Value::Float(f) => f,
                other => {
                    return Err(err(format!(
                        "animation.speed must be a number of frames per second, got {}",
                        vm.type_name(other)
                    ))
                    .with_hints(super::docs::doc_hints("Animation.speed")));
                }
            };
            let fps = fps_value(w, "animation.speed", "Animation.speed", fps)?;
            cancel_tweens(vm, w, id, "animation.speed");
            state_mut(w, id)?.speed = fps;
        }
        "loop" => {
            let Value::Bool(b) = v else {
                return Err(err(format!(
                    "animation.loop must be true or false, got {}",
                    vm.type_name(v)
                ))
                .with_hints(super::docs::doc_hints("Animation.loop")));
            };
            state_mut(w, id)?.looped = b;
        }
        _ => return Err(err(format!("'animation.{name}' cannot be changed"))),
    }
    Ok(())
}

/// The `animation` part class (named as messages show it: `Animation has no method 'X'`).
pub(crate) fn animation_class() -> NativeClassDesc<World> {
    NativeClassDesc::<World>::new("Animation")
        .property(
            "speed",
            LockType::Any,
            |vm, w, r| get(vm, w, r, "speed"),
            Some(|vm, w, r, v| set(vm, w, r, "speed", v)),
        )
        .property(
            "loop",
            LockType::Any,
            |vm, w, r| get(vm, w, r, "loop"),
            Some(|vm, w, r, v| set(vm, w, r, "loop", v)),
        )
        .property(
            "name",
            LockType::Any,
            |vm, w, r| get(vm, w, r, "name"),
            Some(|_, _, _, _| {
                Err(
                    err("animation.name cannot be set: it tells which animation plays")
                        .with_hints(super::docs::doc_hints("Animation.play")),
                )
            }),
        )
        .method("play", 1, Some(3), play)
        .method("stop", 0, Some(0), stop)
        .method("pause", 0, Some(0), pause)
        .method("resume", 0, Some(0), resume)
}

/// A script set `texture`: the animation stops (`engine-api.md` §12).
pub(crate) fn texture_set(w: &mut World, id: NodeId) {
    if let Ok(a) = state_mut(w, id) {
        a.current = None;
        a.phase = AnimPhase::Stopped;
        a.frame = 0;
        a.time = 0.0;
    }
}

/// The animation of an object for smooth changes of `animation.speed`.
pub(crate) fn speed(w: &World, id: NodeId) -> Option<f64> {
    state(w, id).ok().map(|a| a.speed)
}

pub(crate) fn set_speed(w: &mut World, id: NodeId, fps: f64) {
    if let Ok(a) = state_mut(w, id) {
        a.speed = clamp_fps(fps);
    }
}

/// The animation class's VM id must exist before a part can be made.
pub(crate) fn part(vm: &mut Vm<World>, w: &World, r: NativeRef) -> Result<Value, RuntimeError> {
    let class = ids(w)?.animation;
    vm.new_native_part(class, r, super::objects::PART_ANIMATION)
}

/// Frames named by literal texts in `create.Animation(...)` that the project does not have
/// (for `murka check`).
pub(crate) fn frame_problem(
    vfs: &dyn crate::vfs::Vfs,
    text: &str,
) -> Option<(String, Vec<String>)> {
    project_file(vfs, text, ResKind::Texture, "create.Animation").err()
}
