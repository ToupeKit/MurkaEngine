//! Engine modules for scripts (`docs/engine-api.md` §6, §8, §14, §15): `create`, `destroy`,
//! `find`, `load`, `save`, `scene`, `game`, `screen`, `draw`, `camera`, `touch`, `device`,
//! `hardware` (`audio` and `load.audio` are in `sound.rs`). Also the prelude (`GameObject`, `Text`, `Camera`, `RGB`,
//! `RGBA`, `dynamic`, `static`, `kinematic`), the smooth-change hook and the object-name
//! hook.

use std::rc::Rc;

use murka_i18n::{Msg, t};
use murka_lang::{
    FiberOwner, FiberResult, LiteralArgCheck, LiteralValue, LockType, NativeClassDesc,
    NativeHandle, NativeHooks, NativeRef, RuntimeError, Value, Vm,
};

use super::objects::{
    self, PART_ANIMATION, PART_COLOR, PART_MODULE_LIMIT, PART_TEXTURE, arg_color, cancel_tweens,
    ids, is_object, node_of, node_of_value, object_value, register_object,
};
use super::values::{
    arg_number, arg_text, check_color_range, check_not_drawing, check_not_drawing_changing,
    check_not_drawing_with, check_range, err, finite, from_data, number, text, to_property_data,
    to_save_data,
};
use super::{Tween, TweenTarget, callback};
use crate::classdb::{ClassId, ClassKind, ClassRegistry, PropValue, ResKind};
use crate::draw::{DrawCmd, DrawColor};
use crate::engine::{EngineError, PictureError, World};
use crate::node::{NodeKind, Shape};
use crate::tree::{NodeId, PropertyError};
use crate::value::{Color, DataValue};
use crate::vfs::{ResPath, Vfs};

pub(crate) fn engine_error(e: EngineError) -> RuntimeError {
    match e {
        EngineError::NoScene => err(t!(CoreEngineNoScene)),
        other => err(other.render().trim_end().to_owned()),
    }
}

// ---- names and classes ---------------------------------------------------------------------

/// The oldest object named `name` in the current scene (`engine-api.md` §2.2).
pub(crate) fn find_object(w: &World, name: &str) -> Option<NodeId> {
    w.tree
        .find_all_by_name(name)
        .iter()
        .copied()
        .find(|&id| is_object(w, id))
}

/// "there is no object named 'Кот'", with a note when an object's name looks the same but
/// has a letter of another script (`docs/m16.md` §3.4).
pub(crate) fn no_such_object(w: &World, name: &str) -> RuntimeError {
    let names: Vec<&str> = w
        .tree
        .names()
        .filter(|n| find_object(w, n).is_some())
        .collect();
    err(t!(CoreObjectNoSuchName, name = name)).with_hints(murka_lang::lookalike::note(name, names))
}

/// Is there a class `name` in any file of the project?
pub(crate) fn project_has_class(vm: &mut Vm<World>, name: &str) -> bool {
    vm.project_index()
        .classes()
        .iter()
        .any(|(class, _)| *class == name)
}

/// Finds a class of the project by name and loads its file if needed
/// (`engine-api.md` §3.4: class names are global in the project).
pub(crate) fn find_class(
    vm: &mut Vm<World>,
    w: &mut World,
    name: &str,
) -> Result<Value, RuntimeError> {
    let index = vm.project_index();
    let paths: Vec<String> = index
        .classes()
        .into_iter()
        .filter(|(class, _)| *class == name)
        .map(|(_, path)| path.to_owned())
        .collect();
    let path = match paths.as_slice() {
        [] => {
            return Err(err(t!(CoreClassNoClass, name = name)));
        }
        [path] => path.clone(),
        several => {
            return Err(err(t!(
                CoreClassSeveralFiles,
                name = name,
                files = several.join(", ")
            )));
        }
    };
    if let Some(scene) = w.script.scene_scripts.get(&path) {
        let current = w
            .current_scene()
            .and_then(|s| s.script.as_ref())
            .is_some_and(|s| s.as_str() == path);
        if !current {
            return Err(err(t!(CoreClassInSceneScript, name = name, scene = scene)));
        }
    }
    let module = match vm.load_module(w, &path) {
        Ok(m) => m,
        Err(e) => {
            let text = e.render(vm.sources());
            return Err(err(t!(
                CoreClassCannotLoad,
                path = path,
                name = name,
                text = text.trim_end()
            )));
        }
    };
    vm.module_var(module, name)
        .filter(|&v| vm.class_name(v).is_some())
        .ok_or_else(|| err(t!(CoreClassNotDefinedYet, name = name)))
}

/// Does the class (or a parent) have this name?
fn class_chain_has(vm: &Vm<World>, class: Value, name: &str) -> bool {
    let mut current = Some(class);
    // Class chains are short; the bound only guards against a broken heap.
    for _ in 0..256 {
        let Some(c) = current else { return false };
        if vm.class_name(c) == Some(name) {
            return true;
        }
        current = vm.class_parent(c);
    }
    false
}

/// The engine node class named `name` (`GameObject`, `Text`, `Camera`), if it is one.
fn engine_class(w: &World, name: &str) -> Option<ClassId> {
    w.registry
        .id(name)
        .filter(|&c| w.registry.class(c).kind == ClassKind::Node && c != ClassRegistry::NODE)
}

/// "there is no class named 'X' in the project" unless `name` is an engine class or a
/// class of the project.
pub(crate) fn check_class_exists(
    vm: &mut Vm<World>,
    w: &World,
    name: &str,
) -> Result<(), RuntimeError> {
    if engine_class(w, name).is_none() && !project_has_class(vm, name) {
        return Err(err(t!(CoreClassNoClass, name = name)));
    }
    Ok(())
}

/// Is object `id` of class `name` (a script class or `GameObject`/`Text`/`Camera`, with
/// subclasses)?
pub(crate) fn is_of_class(vm: &Vm<World>, w: &World, id: NodeId, name: &str) -> bool {
    let Some(node) = w.tree.get(id) else {
        return false;
    };
    if !is_object(w, id) {
        return false;
    }
    match engine_class(w, name) {
        Some(c) => w.registry.is_subclass(node.class(), c),
        None => w
            .script
            .objects
            .get(&id)
            .and_then(|e| e.class)
            .is_some_and(|class| class_chain_has(vm, class, name)),
    }
}

/// The objects of class `name` (a script class or `GameObject`/`Text`/`Camera`, with
/// subclasses) in the current scene, in tree order.
fn objects_of_class(
    vm: &mut Vm<World>,
    w: &World,
    name: &str,
) -> Result<Vec<NodeId>, RuntimeError> {
    check_class_exists(vm, w, name)?;
    Ok(w.tree.find_all(|id, _| is_of_class(vm, w, id, name)))
}

// ---- create ------------------------------------------------------------------------------

/// `create.class.X(name, x, y, extra...)` (`engine-api.md` §3.4): the object is made with
/// the class body and `init(extra...)`, then named and placed, then it enters the scene and
/// `ready()` runs on its own fiber (owned by the object) inside this call until it ends or
/// first waits; the rest runs later on the game clock (`engine-api.md` §22.1).
pub(crate) fn create_class(
    vm: &mut Vm<World>,
    w: &mut World,
    class_name: &str,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    if w.current_scene().is_none() {
        return Err(err(t!(CoreEngineNoScene)));
    }
    if args.len() < 3 {
        return Err(err(t!(CoreCreateNeedsNamePosition, class = class_name)));
    }
    let name = text(vm, args[0], &t!(CoreValueWhatObjectName))?;
    super::shake::check_object_name(&name)?;
    let x = finite(number(vm, args[1], "x")?);
    let y = finite(number(vm, args[2], "y")?);
    let class = find_class(vm, w, class_name)?;
    let object = vm.call(w, class, &args[3..]).map_err(RuntimeError::from)?;
    let id = node_of_value(vm, w, object)
        .ok_or_else(|| err(t!(CoreCreateNotGameObject, class = class_name)))?;
    if !w.tree.is_alive(id) {
        return Err(super::values::destroyed(w, id));
    }
    w.tree.rename(id, name).map_err(|e| err(e.to_string()))?;
    if let Some(o) = w.tree.get_mut(id).and_then(|n| n.kind.object_mut()) {
        o.x = x;
        o.y = y;
    }
    let _ = w.scroll.take_problems();
    w.add_object(id).map_err(engine_error)?;
    register_object(vm, w, id, object);
    // A class whose body gives it a body cannot join the scroll that names it.
    super::scroll::joined(w)?;
    let mask = w.script.objects.get(&id).map_or(0, |e| e.mask);
    if mask & callback::READY != 0 {
        let fiber = vm.spawn_method(object, "ready", &[], FiberOwner(id.to_bits()));
        match vm.resume_nested(w, fiber) {
            FiberResult::Suspended(request) => {
                w.script.started_waits.push((fiber, request.seconds))
            }
            FiberResult::Failed(e) => return Err(RuntimeError::from(e)),
            FiberResult::Finished(_) | FiberResult::Cancelled => {}
        }
    }
    Ok(object)
}

fn shape_args(vm: &Vm<World>, args: &[Value]) -> Result<(String, f64, f64), RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    super::shake::check_object_name(&name)?;
    let x = arg_number(vm, args, 2)?;
    let y = arg_number(vm, args, 3)?;
    Ok((name, x, y))
}

/// `create.shape.Square(name, x, y, width, height)`.
pub(crate) fn shape_square(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    let (name, x, y) = shape_args(vm, args)?;
    let width = arg_number(vm, args, 4)?;
    let height = arg_number(vm, args, 5)?;
    let id = w
        .create_square(&name, x, y, width, height)
        .map_err(engine_error)?;
    object_value(vm, w, id)
}

/// `create.shape.Circle(name, x, y, radius)`.
pub(crate) fn shape_circle(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    let (name, x, y) = shape_args(vm, args)?;
    let radius = arg_number(vm, args, 4)?;
    let id = w.create_circle(&name, x, y, radius).map_err(engine_error)?;
    object_value(vm, w, id)
}

/// `create.Square` is a shape unless the project has a class `Square` (then it must say
/// which, `engine-api.md` §6.1). `kind` is the spelling the script used (`Square` or
/// `square`, `docs/m15.1.md` §4): a class named like it, or (for the lowercase spelling) like
/// the capitalized one, makes the call unclear.
fn check_shape_name(vm: &mut Vm<World>, kind: &str) -> Result<(), RuntimeError> {
    let capitalized = capitalize(kind);
    for class in [kind, capitalized.as_str()] {
        if project_has_class(vm, class) {
            return Err(err(shape_clash(kind, class)));
        }
    }
    Ok(())
}

/// The `create` members that a project class of the same name makes unclear (the
/// capitalized spelling; the lowercase one is clear of a class `square` only when no such
/// class exists, see [`lowercase_kind`]).
pub(crate) const CREATE_KINDS: &[&str] = &[
    "Square",
    "Circle",
    "Text",
    "Picture",
    "Animation",
    "Scroll",
    "Joystick",
    "Group",
];

/// `Square` for `square`.
fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The lowercase spelling of a built-in kind (`square` for `Square`).
pub(crate) fn lowercase_kind(kind: &str) -> String {
    kind.to_lowercase()
}

/// The message for `create.square(...)` / `create.Square(...)` (`kind`, as written) when the
/// project has a class `class` that is the same word with the same or the other first letter
/// (a compile error, and the run-time error for cases the compiler cannot see).
pub(crate) fn shape_clash(kind: &str, class: &str) -> String {
    let canonical = capitalize(kind);
    let shape = canonical == "Square" || canonical == "Circle";
    if shape {
        if kind == class {
            t!(CoreCreateClashShape, kind = kind, class = class)
        } else {
            t!(CoreCreateClashShapeOther, kind = kind, class = class)
        }
    } else {
        let what = match canonical.as_str() {
            "Text" => t!(CoreCreateWhatText),
            "Picture" => t!(CoreCreateWhatPicture),
            "Scroll" => t!(CoreCreateWhatScroll),
            "Joystick" => t!(CoreCreateWhatJoystick),
            "Group" => t!(CoreCreateWhatGroup),
            _ => t!(CoreCreateWhatAnimation),
        };
        if kind == class {
            t!(CoreCreateClashKind, kind = kind, class = class, what = what)
        } else {
            t!(
                CoreCreateClashKindOther,
                kind = kind,
                class = class,
                what = what
            )
        }
    }
}

fn create_square(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Square")?;
    shape_square(vm, w, args)
}

fn create_circle(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Circle")?;
    shape_circle(vm, w, args)
}

// The lowercase spellings (`create.square`, `docs/m15.1.md` §4) are the same calls; only
// the clash check names the spelling the script used.
fn create_animation(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Animation")?;
    super::anim::create_animation(vm, w, args)
}

fn create_square_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "square")?;
    shape_square(vm, w, args)
}

fn create_circle_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "circle")?;
    shape_circle(vm, w, args)
}

fn create_text_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "text")?;
    create_text_inner(vm, w, args)
}

fn create_picture_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "picture")?;
    create_picture_inner(vm, w, args)
}

fn create_scroll(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Scroll")?;
    super::scroll::create_scroll(vm, w, args)
}

fn create_scroll_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "scroll")?;
    super::scroll::create_scroll(vm, w, args)
}

fn create_joystick(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Joystick")?;
    super::joystick::create_joystick(vm, w, args)
}

fn create_group(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Group")?;
    super::group::create_group(vm, w, args)
}

fn create_group_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "group")?;
    super::group::create_group(vm, w, args)
}

fn create_joystick_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "joystick")?;
    super::joystick::create_joystick(vm, w, args)
}

fn create_animation_lc(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "animation")?;
    super::anim::create_animation(vm, w, args)
}

/// `create.Text(name, x, y, scale, color, "text")`.
fn create_text(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Text")?;
    create_text_inner(vm, w, args)
}

fn create_text_inner(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    let (name, x, y) = shape_args(vm, args)?;
    let scale = arg_number(vm, args, 4)?;
    let color = arg_color(vm, w, args, 5)?;
    // Any value shows as `str(value)` would (`T.text = score` too); `nil` is no text.
    let shown = match args[6] {
        Value::Nil => {
            return Err(RuntimeError::bad_argument(6, &t!(CoreArgText), "nil")
                .with_hints([objects::empty_text_note()]));
        }
        v => vm.str_value(w, v)?,
    };
    let id = w
        .create_text(&name, x, y, scale, color, &shown)
        .map_err(engine_error)?;
    object_value(vm, w, id)
}

/// `create.Picture(name, x, y, path [, width, height])` (`engine-api.md` §22.10): an object
/// with the picture as its texture and no shape; without width and height it has the
/// picture's size.
fn create_picture(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_shape_name(vm, "Picture")?;
    create_picture_inner(vm, w, args)
}

fn create_picture_inner(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    // args[0] is the module.
    let given = args.len().saturating_sub(1);
    if given != 4 && given != 6 {
        return Err(err(murka_lang::docs::wrong_count_message(
            "create.Picture",
            &[4, 6],
            given,
        ))
        .with_usage());
    }
    let (name, x, y) = shape_args(vm, args)?;
    let path = match vm.as_str(args[4]) {
        Some(text) => {
            let text = text.to_owned();
            picture_file(w.vfs(), &text)
                .map_err(|(message, hints)| err(message).with_usage().with_hints(hints))?
        }
        None => match objects::texture_arg(vm, w, args[4]) {
            Ok(Some(path)) if !args[4].is_nil() => path,
            _ => {
                return Err(RuntimeError::bad_argument(
                    4,
                    &t!(CoreArgPictureFile),
                    vm.type_name(args[4]),
                ));
            }
        },
    };
    let size = if given == 6 {
        let mut size = [0.0; 2];
        for (slot, i) in size.iter_mut().zip([5, 6]) {
            let got = match args[i] {
                Value::Int(n) => (n as f64, n.to_string()),
                Value::Float(f) => (f, murka_lang::value::format_float(f)),
                other => (f64::NAN, vm.type_name(other).to_owned()),
            };
            if !(got.0 > 0.0 && got.0.is_finite()) {
                return Err(RuntimeError::bad_argument(
                    i,
                    &t!(CoreArgNumberAboveZero),
                    &got.1,
                ));
            }
            *slot = got.0;
        }
        Some(size)
    } else {
        None
    };
    let id = w
        .create_picture(&name, x, y, &path, size)
        .map_err(|e| match e {
            PictureError::Engine(e) => engine_error(e),
            PictureError::Picture(message) => err(message).with_usage(),
        })?;
    object_value(vm, w, id)
}

/// The picture file `text` names for `create.Picture`, or why it is none: the message and
/// the hint lines under the call's usage (also used by `murka check` for literal paths).
pub(crate) fn picture_file(vfs: &dyn Vfs, text: &str) -> Result<ResPath, (String, Vec<String>)> {
    project_file(vfs, text, ResKind::Texture, "create.Picture")
}

/// "did you mean 'pictures/cat.png'?": a picture of the project with the same file name in
/// another folder, or the same path in another case.
fn similar_picture(vfs: &dyn Vfs, text: &str) -> Option<String> {
    similar_file(vfs, text, ResKind::Texture)
}

/// A file of `kind` with the same file name in another folder, or the same path in another
/// case.
fn similar_file(vfs: &dyn Vfs, text: &str, kind: ResKind) -> Option<String> {
    let wanted = text.to_lowercase();
    let wanted_name = wanted.rsplit('/').next().unwrap_or(&wanted).to_owned();
    let pictures = super::loader::list_files(vfs, kind.extensions());
    let same_path = pictures
        .iter()
        .find(|p| p.as_str().to_lowercase() == wanted);
    let same_name = || {
        pictures
            .iter()
            .find(|p| p.file_name().to_lowercase() == wanted_name)
    };
    same_path.or_else(same_name).map(|p| p.as_str().to_owned())
}

/// `create.Player(...)`: the class `Player` (`engine-api.md` §6.1).
fn create_member(
    vm: &mut Vm<World>,
    w: &mut World,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name).map(str::to_owned) else {
        return Ok(None);
    };
    if project_has_class(vm, &name) {
        return objects::maker(vm, w, &name).map(Some);
    }
    Ok(None)
}

// ---- destroy and find --------------------------------------------------------------------

/// Destroys an object and its children: names stop working now, the nodes are freed at the
/// end of the frame; their waiting code and smooth changes stop.
pub(crate) fn destroy_node(vm: &mut Vm<World>, w: &mut World, id: NodeId) {
    let mut stack = vec![id];
    let mut all = Vec::new();
    while let Some(n) = stack.pop() {
        if !w.tree.is_alive(n) {
            continue;
        }
        all.push(n);
        stack.extend(w.tree.children(n));
    }
    for &n in &all {
        if w.script.objects.contains_key(&n) {
            if let Some(name) = w.tree.name_any(n) {
                let name = name.to_owned();
                w.script.graveyard.insert(n.to_bits(), name);
            }
        }
        vm.cancel_fibers_of(FiberOwner(n.to_bits()));
        let mut i = 0;
        while i < w.script.tweens.len() {
            if w.script.tweens[i].node() == n {
                let t = w.script.tweens.remove(i);
                if let TweenTarget::Field(root, _) = t.target {
                    vm.unroot(root);
                }
            } else {
                i += 1;
            }
        }
    }
    w.tree.destroy(id);
}

fn destroy_object(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "destroy")?;
    let target = args[1];
    let id = if let Some(name) = vm.as_str(target) {
        let name = name.to_owned();
        find_object(w, &name).ok_or_else(|| no_such_object(w, &name))?
    } else if let Some(id) = node_of_value(vm, w, target) {
        if !w.tree.is_alive(id) {
            // Destroying an object twice changes nothing.
            return Ok(Value::Nil);
        }
        id
    } else {
        return Err(err(t!(CoreDestroyNeedsObject, found = vm.type_name(target))).with_usage());
    };
    destroy_node(vm, w, id);
    Ok(Value::Nil)
}

fn destroy_shape(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "destroy")?;
    let name = arg_text(vm, args, 1)?;
    let shape = Shape::parse(&name).ok_or_else(|| err(t!(CoreDestroyNotAShape, name = name)))?;
    let ids = w
        .tree
        .find_all(|_, n| n.kind.object().and_then(|o| o.shape) == Some(shape));
    for id in ids {
        destroy_node(vm, w, id);
    }
    Ok(Value::Nil)
}

fn destroy_class(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "destroy")?;
    let name = arg_text(vm, args, 1)?;
    for id in objects_of_class(vm, w, &name)? {
        destroy_node(vm, w, id);
    }
    Ok(Value::Nil)
}

fn destroy_all(vm: &mut Vm<World>, w: &mut World, _: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "destroy")?;
    let Some(root) = w.current_scene().map(|s| s.root) else {
        return Ok(Value::Nil);
    };
    let children: Vec<NodeId> = w.tree.children(root).collect();
    for id in children {
        destroy_node(vm, w, id);
    }
    Ok(Value::Nil)
}

fn find_object_native(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    match find_object(w, &name) {
        Some(id) => object_value(vm, w, id),
        None => {
            vm.explain_nil(|name| t!(CoreFindNilHint, name = name), name);
            Ok(Value::Nil)
        }
    }
}

/// Every object named `name` in the current scene, oldest first (index 0 is what the bare
/// name means).
fn objects_named(w: &World, name: &str) -> Vec<NodeId> {
    w.tree
        .find_all_by_name(name)
        .iter()
        .copied()
        .filter(|&id| is_object(w, id))
        .collect()
}

/// `find.objects("Enemy")` (`docs/m15.1.md` §3): a snapshot list of every object with that
/// name, oldest first; empty when there is none.
fn find_objects_native(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    let mut values = Vec::new();
    for id in objects_named(w, &name) {
        values.push(object_value(vm, w, id)?);
    }
    Ok(vm.new_list(values))
}

/// `find.objectAt("Enemy", 2)`, which is what `Enemy[2]` means: the object at that place of
/// `find.objects("Enemy")` (negative counts from the end). An index out of range says how
/// many objects there are.
fn find_object_at_native(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    let index = match args.get(2).copied().unwrap_or(Value::Nil) {
        Value::Int(i) => i,
        other => {
            // Said in the short form the user wrote (`Enemy["x"]`), with its own usage.
            let mut hints = super::docs::numbered_object_hints();
            if let Some(text) = vm.as_str(other) {
                hints.push(murka_lang::docs::note_line(&t!(
                    DocsHintNumberedTextNote,
                    text = text
                )));
            }
            return Err(err(t!(
                CoreFindIndexType,
                name = name,
                got = vm.type_name(other)
            ))
            .with_hints(hints));
        }
    };
    let found = objects_named(w, &name);
    let len = found.len() as i64;
    let pos = if index < 0 { index + len } else { index };
    let Some(&id) = usize::try_from(pos).ok().and_then(|p| found.get(p)) else {
        let message = match found.len() {
            0 => t!(CoreFindIndexEmpty, name = name, index = index),
            1 => t!(CoreFindIndexOne, name = name, index = index),
            n => t!(
                CoreFindIndexMany,
                name = name,
                index = index,
                count = n,
                last = n - 1
            ),
        };
        return Err(err(message).with_hints(super::docs::numbered_object_hints()));
    };
    object_value(vm, w, id)
}

fn find_class_native(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    let mut values = Vec::new();
    for id in objects_of_class(vm, w, &name)? {
        values.push(object_value(vm, w, id)?);
    }
    Ok(vm.new_list(values))
}

// ---- load and save -----------------------------------------------------------------------

/// A project file for `load.*`: a valid path with the right extension that exists.
fn resource_path(
    vm: &Vm<World>,
    w: &World,
    v: Value,
    kind: ResKind,
    what: &str,
) -> Result<ResPath, RuntimeError> {
    let text = vm
        .as_str(v)
        .ok_or_else(|| RuntimeError::bad_argument(1, &t!(CoreArgFilePath), vm.type_name(v)))?;
    project_file(w.vfs(), text, kind, what)
        .map_err(|(message, hints)| err(message).with_usage().with_hints(hints))
}

/// The project file `text` names for `what` (`load.font`), or why it is none: the message
/// and the hint lines under the call's usage. Shared by the call and by `murka check`,
/// which checks literal paths ([`literal_path_checks`]).
pub(crate) fn project_file(
    vfs: &dyn Vfs,
    text: &str,
    kind: ResKind,
    what: &str,
) -> Result<ResPath, (String, Vec<String>)> {
    let path = ResPath::new(text).map_err(|e| {
        (
            t!(CorePropNameReason, name = text, reason = e.to_string()),
            Vec::new(),
        )
    })?;
    let ext = path.extension().map(str::to_ascii_lowercase);
    if !ext
        .as_deref()
        .is_some_and(|e| kind.extensions().contains(&e))
    {
        return Err((
            t!(
                CoreFileWrongExtension,
                what = what,
                extensions = kind.extensions().join(", "),
                text = text
            ),
            Vec::new(),
        ));
    }
    if !vfs.exists(&path) {
        if what == "create.Picture" {
            let mut hints: Vec<String> = similar_picture(vfs, text)
                .into_iter()
                .map(|p| t!(CoreFileDidYouMean, path = p))
                .collect();
            hints.push(t!(CoreFileNotePathsShort));
            return Err((t!(CoreFileNoPicture, text = text), hints));
        }
        return Err((t!(CoreFileNoFile, text = text), vec![t!(CoreFileNotePaths)]));
    }
    Ok(path)
}

/// The collision file `text` names for `load.collision`, read and checked
/// (`docs/collision-editor.md` §3.4), or why it cannot be used: the message and the hint
/// lines under the call's usage. Shared by the call and by `murka check`.
pub(crate) fn collision_file(vfs: &dyn Vfs, text: &str) -> Result<ResPath, (String, Vec<String>)> {
    let path = ResPath::new(text).map_err(|e| {
        (
            t!(CorePropNameReason, name = text, reason = e.to_string()),
            Vec::new(),
        )
    })?;
    let is_mcol = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mcol"));
    if !is_mcol {
        let picture = path.extension().is_some_and(|e| {
            let e = e.to_ascii_lowercase();
            ResKind::Texture.extensions().contains(&e.as_str())
        });
        let mut hints = Vec::new();
        if picture {
            hints.push(t!(CoreFileNotePictureOutline));
        }
        return Err((t!(CoreFileNotMcol, text = text), hints));
    }
    if !vfs.exists(&path) {
        let mut hints: Vec<String> = similar_file(vfs, text, ResKind::Collision)
            .into_iter()
            .map(|p| t!(CoreFileDidYouMean, path = p))
            .collect();
        hints.push(t!(CoreFileNotePathsShort));
        return Err((t!(CoreFileNoCollision, text = text), hints));
    }
    let source = vfs.read_to_string(&path).map_err(|e| {
        (
            t!(CoreMcolCannotRead, path = text, error = e.to_string()),
            Vec::new(),
        )
    })?;
    crate::collision::store::load_text(path.as_str(), &source).map_err(|e| (e.message, e.hints))?;
    Ok(path)
}

/// `load.collision(path)`: the shared pieces of a `.mcol` file, read once per run.
fn load_collision(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let text = vm.as_str(args[1]).ok_or_else(|| {
        RuntimeError::bad_argument(1, &t!(CoreArgFilePath), vm.type_name(args[1]))
    })?;
    let usage =
        |(message, hints): (String, Vec<String>)| err(message).with_usage().with_hints(hints);
    let path = match ResPath::new(text) {
        // Read before: the store has it (or its error) without reading the file again.
        Ok(p) if w.collisions.has_file(&p) => p,
        _ => collision_file(w.vfs(), text).map_err(usage)?,
    };
    let vfs = w.vfs_rc();
    w.collisions
        .load(vfs.as_ref(), &path)
        .map_err(|e| usage((e.message, e.hints)))?;
    objects::collision_value(vm, w, path)
}

/// The `load.*` calls whose literal path `murka check` checks against the project's files
/// (`HostInfo::literal_args`): the same message and hints as when the call runs.
pub(crate) fn literal_path_checks(vfs: Rc<dyn Vfs>) -> Vec<(String, LiteralArgCheck)> {
    let mut checks: Vec<(String, LiteralArgCheck)> = [
        ("load.texture", 1, ResKind::Texture),
        ("load.font", 1, ResKind::Font),
        ("load.audio", 2, ResKind::Audio),
    ]
    .into_iter()
    .map(|(call, arg, kind)| {
        let vfs = Rc::clone(&vfs);
        let check = LiteralArgCheck::new(arg, move |text| {
            project_file(vfs.as_ref(), text, kind, call).err()
        });
        (call.to_owned(), check)
    })
    .collect();
    // `create.Picture("Cat", 0, 0, "cat.png" [, width, height])`: the path is a picture of
    // the project, written in quotes; width and height are numbers above 0.
    let pictures = Rc::clone(&vfs);
    let check = LiteralArgCheck::new(4, move |text| picture_file(pictures.as_ref(), text).err())
        .with_typed(picture_literal_problem);
    checks.push(("create.Picture".to_owned(), check));
    // `load.collision("collisions/cat.mcol")`: the file exists and has no error.
    let collisions = Rc::clone(&vfs);
    let check = LiteralArgCheck::new(1, move |text| {
        collision_file(collisions.as_ref(), text).err()
    });
    checks.push(("load.collision".to_owned(), check));
    // `create.Animation("Run", "cat1.png", "cat2.png")`: every frame after the name, also
    // inside a list (`create.Animation("Run", ["cat1.png", "cat2.png"])`).
    let frames = Rc::clone(&vfs);
    let check = LiteralArgCheck::new(2, move |text| {
        super::anim::frame_problem(frames.as_ref(), text)
    })
    .and_rest()
    .and_lists();
    checks.push(("create.Animation".to_owned(), check));
    // `audio.play("sounds/hit.ogg")`: only texts that look like a file (a name is a sound).
    let check = LiteralArgCheck::new(1, move |text| {
        super::sound::play_path_problem(vfs.as_ref(), text)
    });
    checks.push(("audio.play".to_owned(), check));
    // The lowercase spellings of the kinds (`create.picture`, `docs/m15.1.md` §4) are checked
    // the same way.
    let lowercase: Vec<(String, LiteralArgCheck)> = checks
        .iter()
        .filter(|(call, _)| call == "create.Picture" || call == "create.Animation")
        .map(|(call, check)| (call.to_lowercase(), check.clone()))
        .collect();
    checks.extend(lowercase);
    checks
}

/// A literal argument of `create.Picture` that can never work (`murka check`): a path that
/// is not a text, a width or height that is not a number above 0.
fn picture_literal_problem(
    arg: usize,
    literal: &LiteralValue<'_>,
) -> Option<(String, Vec<String>)> {
    match arg {
        1 => match literal {
            LiteralValue::Str(name) => super::shake::reserved_name_problem(name),
            _ => None,
        },
        4 if !matches!(literal, LiteralValue::Str(_)) => Some((
            t!(CoreFilePictureArgType, found = literal.type_name()),
            Vec::new(),
        )),
        5 | 6 => {
            let got = match *literal {
                LiteralValue::Int(n) if n > 0 => return None,
                LiteralValue::Float(f) if f > 0.0 => return None,
                LiteralValue::Int(n) => n.to_string(),
                LiteralValue::Float(f) => murka_lang::value::format_float(f),
                other => other.type_name().to_owned(),
            };
            let param = if arg == 5 { "width" } else { "height" };
            Some((
                t!(CoreFilePictureSizeArg, arg = arg, param = param, got = got),
                Vec::new(),
            ))
        }
        _ => None,
    }
}

fn load_texture(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let path = resource_path(vm, w, args[1], ResKind::Texture, "load.texture")?;
    objects::texture_value(vm, w, path)
}

fn load_font(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let path = resource_path(vm, w, args[1], ResKind::Font, "load.font")?;
    // Loaded now, so a broken font is an error of the `load.font` line.
    let vfs = w.vfs_rc();
    w.text.load_font(vfs.as_ref(), &path).map_err(|m| {
        err(m)
            .with_usage()
            .with_hints([t!(CoreFileNoteFontFormats)])
    })?;
    objects::font_value(vm, w, path)
}

fn log_save_problem(w: &mut World) {
    if let Some(problem) = w.script.saves.load_error.take() {
        w.script.log.push(format!("warning: {problem}\n"));
    }
}

/// `load.data(name)`, `load.data(name, default)`.
fn load_data(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let key = arg_text(vm, args, 1)?;
    let found = w.script.saves.get(&key);
    log_save_problem(w);
    match found {
        Some(data) => from_data(vm, &data),
        None => Ok(args.get(2).copied().unwrap_or(Value::Nil)),
    }
}

fn save_data(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "save.data")?;
    let key = arg_text(vm, args, 1)?;
    let data = to_save_data(vm, args[2])
        .map_err(|m| err(t!(CoreSaveCannotSaveKey, key = key, reason = m)))?;
    w.script.saves.set(&key, data);
    log_save_problem(w);
    Ok(Value::Nil)
}

fn save_delete(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "save.delete")?;
    let key = arg_text(vm, args, 1)?;
    w.script.saves.delete(&key);
    log_save_problem(w);
    Ok(Value::Nil)
}

/// `save.all()`: every global under its own name (E9); values that cannot be saved are
/// skipped with a warning.
fn save_all(vm: &mut Vm<World>, w: &mut World, _: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "save.all")?;
    for (name, value) in vm.globals() {
        match to_save_data(vm, value) {
            Ok(data) => w.script.saves.set(&name, data),
            Err(m) => w
                .script
                .log
                .push(t!(CoreSaveAllSkipped, name = name, reason = m)),
        }
    }
    log_save_problem(w);
    Ok(Value::Nil)
}

// ---- scene and game ----------------------------------------------------------------------

/// An engine error of a scene call; an unknown scene gets [`no_scene`].
fn scene_error(w: &World, e: EngineError) -> RuntimeError {
    match e {
        EngineError::UnknownScene(name) => no_scene(w, &name),
        other => engine_error(other),
    }
}

/// "there is no scene named 'X'" with a close name (or the list of scenes) and the usage.
fn no_scene(w: &World, name: &str) -> RuntimeError {
    let names: Vec<&str> = w
        .manifest()
        .scenes
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    let close = murka_lang::docs::close_matches(name, names.iter().copied(), |_| false);
    let message = match close.first() {
        Some(c) => t!(CoreSceneNoSceneDidYouMean, name = name, suggestion = c),
        None => t!(CoreSceneNoScene, name = name),
    };
    let mut e = err(message).with_usage();
    if close.is_empty() && !names.is_empty() {
        e = e.with_hints([t!(
            CoreSceneNoteScenes,
            list = murka_lang::docs::quoted_list(&names)
        )]);
    }
    e
}

fn scene_switch(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "scene.switch")?;
    let name = arg_text(vm, args, 1)?;
    w.switch_scene(&name).map_err(|e| scene_error(w, e))?;
    Ok(Value::Nil)
}

fn scene_reload(_: &mut Vm<World>, w: &mut World, _: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "scene.reload")?;
    w.reload_scene().map_err(engine_error)?;
    Ok(Value::Nil)
}

fn scene_preload(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    w.preload_scene(&name).map_err(|e| scene_error(w, e))?;
    Ok(Value::Nil)
}

fn scene_unload(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let name = arg_text(vm, args, 1)?;
    if w.manifest().scene(&name).is_none() {
        return Err(no_scene(w, &name));
    }
    w.unload_scene(&name);
    Ok(Value::Nil)
}

fn game_get(vm: &mut Vm<World>, w: &World, name: &str) -> Result<Value, RuntimeError> {
    let g = &w.game;
    Ok(match name {
        "gravity" => Value::Float(g.gravity),
        "paused" => Value::Bool(g.paused),
        "timeScale" => Value::Float(g.time_scale),
        "fpsLimit" => Value::Int(i64::from(g.fps_limit)),
        "multitouch" => Value::Bool(g.multitouch),
        other => {
            let _ = vm;
            return Err(err(t!(CoreModuleNoProperty, module = "game", name = other)));
        }
    })
}

fn game_set(vm: &mut Vm<World>, w: &mut World, name: &str, v: Value) -> Result<(), RuntimeError> {
    check_not_drawing_changing(w, &format!("game.{name}"))?;
    let module = w
        .registry
        .id("game")
        .ok_or_else(|| err(t!(CoreInternalNoGameModule)))?;
    let info = w
        .registry
        .property(module, name)
        .map(|(_, i)| i.clone())
        .ok_or_else(|| err(t!(CoreModuleNoProperty, module = "game", name = name)))?;
    let data = to_property_data(vm, v).map_err(err)?;
    let key = format!("game.{name}");
    let hints = || super::docs::doc_hints(&key);
    check_range(w, &key, info.range, &data, hints)?;
    let value = info
        .convert(&data)
        .map_err(|m| err(m.replacen(&format!("'{name}'"), &key, 1)).with_hints(hints()))?;
    let g = &mut w.game;
    match (name, value) {
        ("gravity", PropValue::Float(f)) => g.gravity = f,
        ("paused", PropValue::Bool(b)) => {
            g.paused = b;
            // Sounds pause with the game (and sounds played after this line wait).
            w.audio.set_game_paused(b);
        }
        ("timeScale", PropValue::Float(f)) => g.time_scale = f,
        ("fpsLimit", PropValue::Int(i)) => g.fps_limit = u32::try_from(i).unwrap_or(u32::MAX),
        ("multitouch", PropValue::Bool(b)) => g.multitouch = b,
        _ => {
            return Err(err(t!(
                CoreModuleCannotSetValue,
                module = "game",
                name = name
            )));
        }
    }
    Ok(())
}

/// `touch.x`, `touch.y` (the first finger, or where it was last), `touch.pressed`,
/// `touch.id` (`nil` while no finger is down), `touch.count` (`engine-api.md` §6.8).
fn touch_get(vm: &mut Vm<World>, w: &World, name: &str) -> Result<Value, RuntimeError> {
    let _ = vm;
    let input = &w.input;
    let [x, y] = input.position();
    Ok(match name {
        "x" => Value::Float(x),
        "y" => Value::Float(y),
        "pressed" => Value::Bool(!input.fingers().is_empty()),
        "id" => input
            .fingers()
            .first()
            .map_or(Value::Nil, |f| Value::Int(f.id)),
        "count" => Value::Int(i64::try_from(input.fingers().len()).unwrap_or(i64::MAX)),
        other => {
            return Err(err(t!(
                CoreModuleNoProperty,
                module = "touch",
                name = other
            )));
        }
    })
}

/// `touch[i]`: finger `i` (0 = the oldest still down), or `nil` when there are fewer.
fn touch_index(
    vm: &mut Vm<World>,
    w: &mut World,
    _: NativeRef,
    index: Value,
) -> Result<Value, RuntimeError> {
    let Value::Int(i) = index else {
        return Err(err(t!(CoreTouchIndexNeedsInt, found = vm.type_name(index))));
    };
    let finger = usize::try_from(i)
        .ok()
        .and_then(|i| w.input.fingers().get(i).copied());
    match finger {
        Some(f) => objects::touch_value(vm, w, f),
        None => {
            // The detail is "index count".
            let count = w.input.fingers().len();
            vm.explain_nil(explain_touch_nil, format!("{i} {count}"));
            Ok(Value::Nil)
        }
    }
}

/// Why `touch[i]` is nil; `detail` is "i count".
fn explain_touch_nil(detail: &str) -> String {
    let (i, count) = detail.split_once(' ').unwrap_or((detail, "0"));
    let count: usize = count.parse().unwrap_or(0);
    if count == 0 {
        t!(CoreTouchNilNone, index = i)
    } else {
        t!(CoreTouchNilSome, index = i, count = count, last = count - 1)
    }
}

fn screen_get(vm: &mut Vm<World>, w: &World, name: &str) -> Result<Value, RuntimeError> {
    Ok(match name {
        // The visible game area: larger than the design size in `expand` mode when the
        // screen's shape differs from the design's.
        "width" => Value::Float(w.screen.visible[0]),
        "height" => Value::Float(w.screen.visible[1]),
        // The current one: auto-orientation games follow the phone (never "auto").
        "orientation" => vm.new_string(w.orientation().as_str().to_owned())?,
        // The device reports its density in M7; until then Android's baseline (160).
        "dpi" => Value::Float(w.screen.dpi),
        other => {
            return Err(err(t!(
                CoreModuleNoProperty,
                module = "screen",
                name = other
            )));
        }
    })
}

// ---- device, hardware ----------------------------------------------------------------------

/// `device.*` and `hardware.*` (the names of both modules are distinct).
fn device_get(vm: &mut Vm<World>, w: &World, name: &str) -> Result<Value, RuntimeError> {
    let d = &w.device;
    let text = match name {
        "model" => &d.model,
        "manufacturer" => &d.manufacturer,
        "os" => &d.os,
        "osVersion" => &d.os_version,
        "cpu" => &d.cpu,
        "gpu" => &d.gpu,
        // Total memory in MB (an integer).
        "ram" => return Ok(Value::Int(i64::try_from(d.ram_mb).unwrap_or(i64::MAX))),
        other => return Err(err(t!(CoreModuleNoDeviceProperty, name = other))),
    };
    vm.new_string(text.clone())
}

// ---- draw --------------------------------------------------------------------------------

fn drawing(w: &World, what: &str) -> Result<(), RuntimeError> {
    if w.script.draw.active {
        Ok(())
    } else {
        Err(err(t!(CoreDrawOnlyInside, what = what)))
    }
}

fn draw_color(
    vm: &Vm<World>,
    w: &World,
    args: &[Value],
    i: usize,
) -> Result<DrawColor, RuntimeError> {
    let color = match args.get(i) {
        None | Some(Value::Nil) => Color::WHITE,
        Some(_) => arg_color(vm, w, args, i)?,
    };
    Ok(DrawColor::from_color(color, 1.0))
}

fn push_drawing(w: &mut World, cmd: DrawCmd) {
    let fixed = w.script.draw.fixed;
    w.script.draw.items.push((fixed, cmd));
}

/// `draw.rect(x, y, width, height, color)`: `x, y` is the top-left corner; the rectangle
/// extends to the right and down (`engine-api.md` §6.6).
fn draw_rect(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    drawing(w, "draw.rect")?;
    let x = finite(arg_number(vm, args, 1)?);
    let y = finite(arg_number(vm, args, 2)?);
    let width = finite(arg_number(vm, args, 3)?);
    let height = finite(arg_number(vm, args, 4)?);
    let color = draw_color(vm, w, args, 5)?;
    push_drawing(
        w,
        DrawCmd::Rect {
            center: [(x + width / 2.0) as f32, (y - height / 2.0) as f32],
            size: [width.abs() as f32, height.abs() as f32],
            rotation: 0.0,
            rounding: 0.0,
            color,
        },
    );
    Ok(Value::Nil)
}

fn draw_circle(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    drawing(w, "draw.circle")?;
    let x = finite(arg_number(vm, args, 1)?);
    let y = finite(arg_number(vm, args, 2)?);
    let radius = finite(arg_number(vm, args, 3)?).max(0.0);
    let color = draw_color(vm, w, args, 4)?;
    push_drawing(
        w,
        DrawCmd::Circle {
            center: [x as f32, y as f32],
            radius: radius as f32,
            color,
        },
    );
    Ok(Value::Nil)
}

fn draw_line(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    drawing(w, "draw.line")?;
    let mut p = [0.0f32; 4];
    for (i, slot) in p.iter_mut().enumerate() {
        *slot = finite(arg_number(vm, args, i + 1)?) as f32;
    }
    let width = match args.get(5) {
        None | Some(Value::Nil) => 1.0,
        Some(_) => finite(arg_number(vm, args, 5)?).max(0.0),
    };
    let color = draw_color(vm, w, args, 6)?;
    push_drawing(
        w,
        DrawCmd::Line {
            from: [p[0], p[1]],
            to: [p[2], p[3]],
            width: width as f32,
            color,
        },
    );
    Ok(Value::Nil)
}

// ---- camera ------------------------------------------------------------------------------

/// The scene's camera: the first `Camera` node in tree order. With `create`, a camera is
/// added to the scene when there is none (`engine-api.md` §1.3).
pub(crate) fn camera_node(
    _: &mut Vm<World>,
    w: &mut World,
    create: bool,
) -> Result<Option<NodeId>, RuntimeError> {
    let found = w
        .tree
        .find_by_class(&w.registry, ClassRegistry::CAMERA)
        .into_iter()
        .next();
    if found.is_some() || !create {
        return Ok(found);
    }
    check_not_drawing_with(w, Msg::CoreDrawCameraNotAllowed)?;
    let id = w
        .create_object("Camera", NodeKind::Camera(Default::default()))
        .map_err(engine_error)?;
    Ok(Some(id))
}

fn camera_get(vm: &mut Vm<World>, w: &mut World, name: &str) -> Result<Value, RuntimeError> {
    let value = match camera_node(vm, w, false)? {
        Some(id) => w.tree.property(id, name),
        None => NodeKind::Camera(Default::default()).get(name),
    };
    match value {
        Some(PropValue::Pair([x, y])) => Ok(vm.new_list(vec![Value::Float(x), Value::Float(y)])),
        Some(PropValue::Float(f)) => Ok(Value::Float(f)),
        Some(PropValue::Nil) | None => Ok(Value::Nil),
        Some(_) => Err(err(t!(CoreCameraCannotRead, name = name))),
    }
}

fn camera_set(vm: &mut Vm<World>, w: &mut World, name: &str, v: Value) -> Result<(), RuntimeError> {
    check_not_drawing_changing(w, &format!("camera.{name}"))?;
    let id = camera_node(vm, w, true)?.ok_or_else(|| err(t!(CoreEngineNoScene)))?;
    let data = to_property_data(vm, v).map_err(err)?;
    let key = format!("camera.{name}");
    let hints = || super::docs::doc_hints(&key);
    let range = w
        .registry
        .property(ClassRegistry::CAMERA, name)
        .and_then(|(_, i)| i.range);
    check_range(w, &key, range, &data, hints)?;
    w.tree
        .set_property(&w.registry, id, name, &data)
        .map_err(|e| match e {
            PropertyError::Type(m) => {
                err(m.replacen(&format!("'{name}'"), &key, 1)).with_hints(hints())
            }
            e => err(format!("{key}: {e}")),
        })?;
    if matches!(name, "x" | "y") {
        // Moving the camera by hand stops following (`engine-api.md` §6.5).
        set_camera_follow(w, id, None);
    }
    cancel_tweens(vm, w, id, name);
    Ok(())
}

fn set_camera_follow(w: &mut World, camera: NodeId, target: Option<NodeId>) {
    if let Some(NodeKind::Camera(c)) = w.tree.get_mut(camera).map(|n| &mut n.kind) {
        c.follow = target;
    }
}

/// `camera.follow("Player")` or `camera.follow(obj)`: the camera follows the (oldest)
/// object of that name, or that object.
fn camera_follow(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "camera.follow")?;
    let target = match vm.as_str(args[1]) {
        Some(name) => {
            let name = name.to_owned();
            find_object(w, &name).ok_or_else(|| err(t!(CoreCameraNoObject, name = name)))?
        }
        None => match node_of_value(vm, w, args[1]) {
            Some(id) if w.tree.get(id).is_some_and(|n| n.kind.object().is_some()) => id,
            Some(_) => return Err(err(t!(CoreCameraNeedsObjectNotCamera))),
            None => {
                return Err(
                    err(t!(CoreCameraNeedsObject, found = vm.type_name(args[1]))).with_usage(),
                );
            }
        },
    };
    let camera = camera_node(vm, w, true)?.ok_or_else(|| err(t!(CoreEngineNoScene)))?;
    set_camera_follow(w, camera, Some(target));
    // Following decides the position now; running smooth moves of the camera stop.
    for name in ["x", "y"] {
        cancel_tweens(vm, w, camera, name);
    }
    // Without `smooth` the camera is on the object at once (`camera.x` right after this).
    w.update_camera(0.0);
    Ok(Value::Nil)
}

fn camera_stop(vm: &mut Vm<World>, w: &mut World, _: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "camera.stop")?;
    if let Some(id) = camera_node(vm, w, false)? {
        set_camera_follow(w, id, None);
    }
    Ok(Value::Nil)
}

fn camera_limit(vm: &mut Vm<World>, w: &mut World, r: NativeRef) -> Result<Value, RuntimeError> {
    let class = ids(w)?.camera_limit;
    vm.new_native_part(class, r, PART_MODULE_LIMIT)
}

fn camera_reset(vm: &mut Vm<World>, w: &mut World, _: &[Value]) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "camera.reset")?;
    if let Some(id) = camera_node(vm, w, false)? {
        if let Some(node) = w.tree.get_mut(id) {
            node.kind = NodeKind::Camera(Default::default());
        }
        for name in ["x", "y", "zoom", "offset"] {
            cancel_tweens(vm, w, id, name);
        }
    }
    Ok(Value::Nil)
}

// ---- smooth changes (engine-api.md §8) ---------------------------------------------------

/// The numbers of a property for smooth changes (`color` has four).
fn read_numbers(w: &World, id: NodeId, full: &str) -> Option<Vec<f64>> {
    if full == ANIMATION_SPEED {
        return super::anim::speed(w, id).map(|s| vec![s]);
    }
    let object = w.tree.get(id)?.kind.object();
    if let Some(channel) = full.strip_prefix("color.") {
        let c = object?.color;
        return Some(vec![match channel {
            "r" => c.r,
            "g" => c.g,
            "b" => c.b,
            "a" => c.a,
            _ => return None,
        }]);
    }
    if full == "color" {
        let c = object?.color;
        return Some(vec![c.r, c.g, c.b, c.a]);
    }
    match w.tree.property(id, full)? {
        PropValue::Float(f) => Some(vec![f]),
        PropValue::Int(i) => Some(vec![i as f64]),
        PropValue::Pair([x, y]) => Some(vec![x, y]),
        PropValue::Nil if full == "size" => object.map(|o| o.effective_size().to_vec()),
        _ => None,
    }
}

/// `obj.animation.speed` as a smooth-change target (not a registry property).
const ANIMATION_SPEED: &str = "animation.speed";

fn write_numbers(w: &mut World, id: NodeId, full: &str, values: &[f64]) {
    if full == ANIMATION_SPEED {
        if let [fps] = values {
            super::anim::set_speed(w, id, *fps);
        }
        return;
    }
    if full == "color" || full.starts_with("color.") {
        let Some(o) = w.tree.get_mut(id).and_then(|n| n.kind.object_mut()) else {
            return;
        };
        let mut c = o.color;
        match (full, values) {
            ("color", [r, g, b, a]) => {
                c = Color {
                    r: *r,
                    g: *g,
                    b: *b,
                    a: *a,
                }
            }
            ("color.r", [v]) => c.r = *v,
            ("color.g", [v]) => c.g = *v,
            ("color.b", [v]) => c.b = *v,
            ("color.a", [v]) => c.a = *v,
            _ => return,
        }
        o.color = c.clamped();
        return;
    }
    let data = match values {
        [v] => DataValue::Float(*v),
        many => DataValue::List(many.iter().map(|&v| DataValue::Float(v)).collect()),
    };
    let _ = w.tree.set_property(&w.registry, id, full, &data);
}

fn can_be_smooth(w: &World, id: NodeId, full: &str) -> bool {
    if full.starts_with("color.") || full == ANIMATION_SPEED {
        return true;
    }
    let Some(class) = w.tree.get(id).map(|n| n.class()) else {
        return false;
    };
    w.registry
        .property(class, full)
        .is_some_and(|(_, info)| info.smooth)
}

/// The tween hook: `obj.p.smooth = targets..., seconds` gives
/// `[obj, "p", [targets], seconds]`.
/// The VM's timer hook (`docs/m16.md` §5.4): `every N unit do ... end` passes
/// `[owner, seconds, body]`; the VM checked the seconds. The owner is the object of a
/// class-body `every`, otherwise the owner of the running code (an object's `ready()` or
/// the scene); the timer stops with it.
pub(crate) fn timer_hook(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let &[owner, seconds, body] = args else {
        return Err(err(
            "internal error: the timer hook takes three values".to_owned()
        ));
    };
    let Value::Float(interval) = seconds else {
        return Err(err(
            "internal error: the time of a timer is not a number".to_owned()
        ));
    };
    if w.script.timer_count + w.script.new_timers.len() >= super::MAX_TIMERS {
        // A class-body `every` whose runs create objects of the same class: the timers
        // would multiply every frame (`docs/murkapl.md` §7.7).
        let example = murka_lang::docs::example_label();
        let mut hints = vec![
            murka_lang::docs::note_line(&t!(CoreEveryTooManyNote)),
            example,
            "  every 1 s do".to_owned(),
            "      create.class.Enemy(\"Enemy\", 0, 0)".to_owned(),
            "  end".to_owned(),
        ];
        hints.extend(
            vm.docs()
                .hints("every")
                .into_iter()
                .filter(|h| h.starts_with(&murka_lang::docs::usage_label())),
        );
        return Err(
            err(t!(CoreEveryTooMany, max = super::MAX_TIMERS.to_string())).with_hints(hints),
        );
    }
    let scene = w.current_scene().map_or(0, |s| s.root.to_bits());
    let owner = if owner.is_nil() {
        vm.current_fiber()
            .and_then(|f| vm.fiber_owner(f))
            .map_or(scene, |o| o.0)
    } else {
        node_of_value(vm, w, owner).map_or(scene, NodeId::to_bits)
    };
    let body = vm.root(body);
    w.script.new_timers.push(super::NewTimer {
        owner,
        interval,
        body,
    });
    Ok(Value::Nil)
}

pub(crate) fn tween_hook(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let [object, property, targets, seconds] = args else {
        return Err(err(t!(CoreSmoothInternalFour)));
    };
    check_not_drawing_with(w, Msg::CoreDrawSmoothNotAllowed)?;
    let property = text(vm, *property, &t!(CoreValueWhatProperty))?;
    let items = vm
        .list_items(*targets)
        .map(<[Value]>::to_vec)
        .unwrap_or_default();
    let usage = || smooth_usage(&property, items.len());
    let seconds = number(
        vm,
        *seconds,
        &t!(CoreValueWhatSmoothTime, property = property),
    )
    .map_err(|e| e.with_hints(usage()))?;
    if !(seconds >= 0.0 && seconds.is_finite()) {
        return Err(err(t!(CoreSmoothTimeNotNumber, property = property)).with_hints(usage()));
    }

    // A number field of a script object (`self.hp.smooth = 0, 1`).
    if let Some(field) = vm.instance_field(*object, &property) {
        let to = smooth_numbers(vm, &items, &property, 1)?;
        let from = match field {
            Value::Int(i) => i as f64,
            Value::Float(f) => f,
            other => {
                return Err(err(t!(
                    CoreSmoothOnlyNumbers,
                    property = property,
                    found = vm.type_name(other)
                )));
            }
        };
        if to.len() != 1 {
            return Err(err(t!(CoreSmoothNeedsOne, property = property))
                .with_hints(smooth_usage(&property, 1)));
        }
        let id = node_of_value(vm, w, *object).ok_or_else(|| err(t!(CoreSmoothFieldsOfObjects)))?;
        node_of(
            w,
            vm.native_ref(*object)
                .ok_or_else(|| err(t!(CoreSmoothNotAnObject)))?,
        )?;
        let whole = matches!(field, Value::Int(_)) && to[0].fract() == 0.0;
        remove_tween(vm, w, id, &property, true);
        let root = vm.root(*object);
        start_tween(
            vm,
            w,
            Tween {
                target: TweenTarget::Field(root, id),
                property,
                from: vec![from],
                to,
                duration: seconds,
                elapsed: 0.0,
                whole,
            },
        );
        return Ok(Value::Nil);
    }

    // `Menu.alpha.smooth = 0, 0.5`: every object of the group (`docs/m16.md` §6.4).
    if super::group::smooth(vm, w, args, tween_hook)? {
        return Ok(Value::Nil);
    }

    // `Music.volume.smooth = 0, 2`, `audio.volume.smooth = 0, 1`.
    if super::sound::smooth_volume(vm, w, *object, &property, &items, seconds)? {
        return Ok(Value::Nil);
    }

    let Some(r) = vm.native_ref(*object) else {
        return Err(err(t!(
            CoreSmoothOnProperties,
            found = vm.type_name(*object),
            property = property
        )));
    };
    let ids = ids(w)?;
    let (id, full) = if r.part.is_none() && vm.native_class_name(r.class) == Some("camera") {
        let id = camera_node(vm, w, true)?.ok_or_else(|| err(t!(CoreEngineNoScene)))?;
        if matches!(property.as_str(), "x" | "y") {
            // A smooth move of the camera replaces following, like `camera.x = ...`.
            set_camera_follow(w, id, None);
        }
        (id, property.clone())
    } else {
        let id = node_of(w, r)?;
        let full = match r.part {
            None if r.class == ids.game_object
                || r.class == ids.text
                || r.class == ids.camera
                || r.class == ids.scroll
                || r.class == ids.joystick =>
            {
                property.clone()
            }
            Some(PART_TEXTURE) => format!("texture.{property}"),
            Some(PART_COLOR) => format!("color.{property}"),
            Some(PART_ANIMATION) if property == "speed" => ANIMATION_SPEED.to_owned(),
            Some(super::scroll::PART_SCROLL) => format!("scroll.{property}"),
            Some(_) | None => {
                return Err(err(t!(
                    CoreSmoothTypeCannot,
                    kind = vm.type_name(*object),
                    property = property
                ))
                .with_hints(smooth_list(w, id)));
            }
        };
        (id, full)
    };
    let from = read_numbers(w, id, &full)
        .filter(|_| can_be_smooth(w, id, &full))
        .ok_or_else(|| err(t!(CoreSmoothCannot, full = full)).with_hints(smooth_list(w, id)))?;
    let mut to = if full == "color" && items.len() == 1 {
        // `color.smooth = RGB(255, 0, 0), 1` or `"#ff0000", 1`: one color value.
        let c = objects::to_color(vm, w, items[0]).map_err(|e| {
            e.with_hints(vec![t!(CoreSmoothUsageColor), t!(CoreSmoothExampleColor)])
        })?;
        vec![c.r, c.g, c.b, c.a]
    } else {
        smooth_numbers(vm, &items, &full, from.len())?
    };
    if full == "color" && to.len() == 3 {
        // `color.smooth = r, g, b, seconds` keeps the color's alpha.
        to.push(from[3]);
    }
    check_smooth_range(w, id, &full, &to)?;
    if to.len() != from.len() {
        return Err(
            err(t!(CoreSmoothNeedsValues, full = full, count = from.len()))
                .with_hints(smooth_usage(&full, from.len())),
        );
    }
    // `xy` changes as two smooth changes of `x` and `y`: a later `x.smooth` replaces only
    // the x part, like for two separate changes.
    let parts: Vec<(String, f64, f64)> =
        if full == "xy" && w.tree.get(id).is_some_and(|n| n.kind.object().is_some()) {
            vec![
                ("x".to_owned(), from[0], to[0]),
                ("y".to_owned(), from[1], to[1]),
            ]
        } else {
            remove_tween(vm, w, id, &full, false);
            start_tween(
                vm,
                w,
                Tween {
                    target: TweenTarget::Node(id),
                    property: full,
                    from,
                    to,
                    duration: seconds,
                    elapsed: 0.0,
                    whole: false,
                },
            );
            return Ok(Value::Nil);
        };
    remove_tween(vm, w, id, "xy", false);
    for (property, from, to) in parts {
        remove_tween(vm, w, id, &property, false);
        start_tween(
            vm,
            w,
            Tween {
                target: TweenTarget::Node(id),
                property,
                from: vec![from],
                to: vec![to],
                duration: seconds,
                elapsed: 0.0,
                whole: false,
            },
        );
    }
    Ok(Value::Nil)
}

/// The new values of `p.smooth` as numbers (a wrong one gets the usage).
fn smooth_numbers(
    vm: &Vm<World>,
    items: &[Value],
    property: &str,
    count: usize,
) -> Result<Vec<f64>, RuntimeError> {
    items
        .iter()
        .map(|&item| {
            number(vm, item, &t!(CoreValueWhatSmoothValue, property = property))
                .map_err(|e| e.with_hints(smooth_usage(property, count)))
        })
        .collect()
}

/// The targets of a smooth change of a ranged property, in a run that stops on errors
/// (see [`check_range`]).
fn check_smooth_range(w: &World, id: NodeId, full: &str, to: &[f64]) -> Result<(), RuntimeError> {
    if !w.script.strict_ranges {
        return Ok(());
    }
    if full == "color" {
        let c = Color {
            r: to[0],
            g: to[1],
            b: to[2],
            a: to[3],
        };
        return check_color_range(w, "color.smooth", &c);
    }
    let range = if full == ANIMATION_SPEED {
        Some(crate::classdb::Range::NON_NEGATIVE)
    } else if let Some(channel) = full.strip_prefix("color.") {
        let max = if channel == "a" { 100.0 } else { 255.0 };
        Some(crate::classdb::Range {
            min: Some(0.0),
            max: Some(max),
        })
    } else {
        w.tree
            .get(id)
            .and_then(|n| w.registry.property(n.class(), full))
            .and_then(|(_, i)| i.range)
    };
    let data = DataValue::List(to.iter().map(|&v| DataValue::Float(v)).collect());
    check_range(w, &format!("{full}.smooth"), range, &data, || {
        smooth_usage(full, to.len())
    })
}

/// `usage:` and `example:` for `p.smooth` with the wrong number of values.
fn smooth_usage(property: &str, values: usize) -> Vec<String> {
    let (targets, example) = match (property, values) {
        ("xy", _) => ("x, y", "Player.xy.smooth = 100, 200, 1"),
        ("size", _) => ("width, height", "Box.size.smooth = 200, 100, 0.5"),
        ("offset", _) => ("x, y", "camera.offset.smooth = 0, -100, 1"),
        ("color", _) => ("color", "Player.color.smooth = RGB(255, 0, 0), 2"),
        (_, 2) => ("a, b", "Player.xy.smooth = 100, 200, 1"),
        _ => ("value", "Button.alpha.smooth = 0, 0.5"),
    };
    vec![
        t!(CoreSmoothUsage, property = property, targets = targets),
        t!(CoreHintExample, example = example),
    ]
}

/// The properties of an object that can change smoothly, as a note.
fn smooth_list(w: &World, id: NodeId) -> Vec<String> {
    let Some(class) = w.tree.get(id).map(|n| n.class()) else {
        return Vec::new();
    };
    let names: Vec<&str> = w
        .registry
        .properties(class)
        .into_iter()
        .filter(|p| p.smooth && !p.read_only)
        .map(|p| p.name)
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    vec![t!(CoreSmoothNoteList, list = names.join(", "))]
}

/// A new smooth change replaces one of the same property (`engine-api.md` §8).
fn remove_tween(vm: &mut Vm<World>, w: &mut World, id: NodeId, property: &str, field: bool) {
    let mut i = 0;
    while i < w.script.tweens.len() {
        let t = &w.script.tweens[i];
        let same_kind = matches!(t.target, TweenTarget::Field(..)) == field;
        if same_kind && t.node() == id && t.property == property {
            let t = w.script.tweens.remove(i);
            if let TweenTarget::Field(root, _) = t.target {
                vm.unroot(root);
            }
        } else {
            i += 1;
        }
    }
}

fn start_tween(vm: &mut Vm<World>, w: &mut World, tween: Tween) {
    w.script.tweens.push(tween);
    if w.script.tweens.last().is_some_and(|t| t.duration == 0.0) {
        // A time of 0 jumps to the end at once.
        advance_tweens(vm, w, 0.0);
    }
}

/// Moves every smooth change on by `dt` (the ANIMATE phase), with a soft start and a soft
/// end (smoothstep).
pub(crate) fn advance_tweens(vm: &mut Vm<World>, w: &mut World, dt: f64) {
    let running = std::mem::take(&mut w.script.tweens);
    let mut keep = Vec::with_capacity(running.len());
    for mut t in running {
        let id = t.node();
        if !w.tree.is_alive(id) {
            if let TweenTarget::Field(root, _) = t.target {
                vm.unroot(root);
            }
            continue;
        }
        t.elapsed += dt;
        let p = if t.duration <= 0.0 {
            1.0
        } else {
            (t.elapsed / t.duration).clamp(0.0, 1.0)
        };
        let eased = p * p * (3.0 - 2.0 * p);
        let values: Vec<f64> = t
            .from
            .iter()
            .zip(&t.to)
            .map(|(a, b)| a + (b - a) * eased)
            .collect();
        let ok = match &t.target {
            TweenTarget::Node(id) => {
                write_numbers(w, *id, &t.property, &values);
                true
            }
            TweenTarget::Field(root, _) => {
                let object = vm.rooted(root);
                let value = if t.whole {
                    Value::Int(values[0].round() as i64)
                } else {
                    Value::Float(values[0])
                };
                match vm.store_field(object, &t.property, value) {
                    Ok(()) => true,
                    Err(e) => {
                        w.script.log.push(t!(
                            CoreSmoothStopped,
                            property = t.property,
                            error = e.message
                        ));
                        false
                    }
                }
            }
        };
        if ok && p < 1.0 {
            keep.push(t);
        } else if let TweenTarget::Field(root, _) = t.target {
            vm.unroot(root);
        }
    }
    keep.append(&mut w.script.tweens);
    w.script.tweens = keep;
}

// ---- hooks for the VM --------------------------------------------------------------------

/// A bare object name (`Player.x`): the oldest object of that name in the scene.
fn host_name(vm: &mut Vm<World>, w: &mut World, name: Value) -> Result<Value, RuntimeError> {
    let name = text(vm, name, &t!(CoreValueWhatAnObjectName))?;
    match find_object(w, &name) {
        Some(id) => object_value(vm, w, id),
        None => Err(no_such_object(w, &name)),
    }
}

fn rgb(vm: &mut Vm<World>, w: &mut World, args: &[Value]) -> Result<Value, RuntimeError> {
    let what = [
        t!(CoreChannelRed),
        t!(CoreChannelGreen),
        t!(CoreChannelBlue),
        t!(CoreChannelAlpha),
    ];
    let mut c = [0.0, 0.0, 0.0, 100.0];
    for (i, &v) in args.iter().enumerate().take(4) {
        c[i] = match v {
            Value::Int(n) => n as f64,
            Value::Float(f) => f,
            other => {
                return Err(RuntimeError::bad_argument(
                    i + 1,
                    &t!(CoreArgNumberChannel, channel = what[i]),
                    vm.type_name(other),
                ));
            }
        };
    }
    let color = Color {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    };
    let name = if args.len() == 4 { "RGBA()" } else { "RGB()" };
    check_color_range(w, name, &color).map_err(RuntimeError::with_usage)?;
    objects::new_color(vm, w, color)
}

fn removed(message: String) -> RuntimeError {
    err(message)
}

fn create_scene_removed(
    _: &mut Vm<World>,
    _: &mut World,
    _: &[Value],
) -> Result<Value, RuntimeError> {
    Err(removed(t!(CoreRemovedCreateScene)))
}

/// Read/write module properties backed by `get(vm, w, name)` / `set(vm, w, name, v)`.
macro_rules! module_props {
    ($desc:expr, $get:ident, $set:ident; $($name:literal),* $(,)?) => {
        $desc $(.property(
            $name,
            LockType::Any,
            |vm, w, _| $get(vm, w, $name),
            Some(|vm, w, _, v| $set(vm, w, $name, v)),
        ))*
    };
}

macro_rules! module_read_only {
    ($desc:expr, $get:ident; $($name:literal),* $(,)?) => {
        $desc $(.property($name, LockType::Any, |vm, w, _| $get(vm, w, $name), None))*
    };
}

/// Registers the engine modules, the prelude names and the VM hooks.
pub(crate) fn register_modules(vm: &mut Vm<World>, w: &World) -> Result<(), String> {
    let class_ids = w.script.ids.ok_or_else(|| t!(CoreInternalClassesFirst))?;
    let create = NativeClassDesc::<World>::new("create")
        .method("Square", 5, Some(5), create_square)
        .method("Circle", 4, Some(4), create_circle)
        .method("Text", 6, Some(6), create_text)
        .method("Picture", 4, Some(6), create_picture)
        .method("Animation", 2, None, create_animation)
        .method("Scroll", 5, Some(5), create_scroll)
        .method("Joystick", 6, Some(6), create_joystick)
        .method("Group", 1, None, create_group)
        .method("Scene", 1, Some(1), create_scene_removed)
        .method("square", 5, Some(5), create_square_lc)
        .method("circle", 4, Some(4), create_circle_lc)
        .method("text", 6, Some(6), create_text_lc)
        .method("picture", 4, Some(6), create_picture_lc)
        .method("animation", 2, None, create_animation_lc)
        .method("scroll", 5, Some(5), create_scroll_lc)
        .method("joystick", 6, Some(6), create_joystick_lc)
        .method("group", 1, None, create_group_lc)
        .method("scene", 1, Some(1), create_scene_removed)
        .property(
            "class",
            LockType::Any,
            |vm, w, _| {
                let class = ids(w)?.class_factory;
                vm.new_native_object(class, NativeHandle(0))
            },
            None,
        )
        .property(
            "shape",
            LockType::Any,
            |vm, w, _| {
                let class = ids(w)?.shape_factory;
                vm.new_native_object(class, NativeHandle(0))
            },
            None,
        )
        .hooks(NativeHooks {
            get_member: Some(create_member),
            ..NativeHooks::default()
        });
    let destroy = NativeClassDesc::<World>::new("destroy")
        .method("object", 1, Some(1), destroy_object)
        .method("shape", 1, Some(1), destroy_shape)
        .method("class", 1, Some(1), destroy_class)
        .method("group", 1, Some(1), super::group::destroy_group)
        .method("all", 0, Some(0), destroy_all);
    let find = NativeClassDesc::<World>::new("find")
        .method("object", 1, Some(1), find_object_native)
        .method("objects", 1, Some(1), find_objects_native)
        .method("objectAt", 2, Some(2), find_object_at_native)
        .method("class", 1, Some(1), find_class_native)
        .method("group", 1, Some(1), super::group::find_group);
    let load = NativeClassDesc::<World>::new("load")
        .method("texture", 1, Some(1), load_texture)
        .method("font", 1, Some(1), load_font)
        .method("collision", 1, Some(1), load_collision)
        .method("audio", 2, Some(2), super::sound::load_audio)
        .method("data", 1, Some(2), load_data)
        .method("scene", 1, Some(1), |_, _, _| {
            Err(removed(t!(CoreRemovedLoadScene)))
        });
    let save = NativeClassDesc::<World>::new("save")
        .method("data", 2, Some(2), save_data)
        .method("delete", 1, Some(1), save_delete)
        .method("all", 0, Some(0), save_all);
    let scene = NativeClassDesc::<World>::new("scene")
        .method("switch", 1, Some(1), scene_switch)
        .method("reload", 0, Some(0), scene_reload)
        .method("preload", 1, Some(1), scene_preload)
        .method("unload", 1, Some(1), scene_unload)
        .method("load", 1, Some(1), |_, _, _| {
            Err(removed(t!(CoreRemovedSceneLoad)))
        });
    let game = module_props!(NativeClassDesc::<World>::new("game"), game_get, game_set;
        "gravity", "paused", "timeScale", "fpsLimit", "multitouch")
    .method("restart", 0, Some(0), |_, w, _| {
        check_not_drawing(w, "game.restart")?;
        w.restart();
        Ok(Value::Nil)
    })
    .method("exit", 0, Some(0), |_, w, _| {
        w.exit();
        Ok(Value::Nil)
    });
    let screen = module_read_only!(NativeClassDesc::<World>::new("screen"), screen_get;
        "width", "height", "orientation", "dpi");
    let draw = NativeClassDesc::<World>::new("draw")
        .property(
            "fixed",
            LockType::Bool,
            |_, w, _| Ok(Value::Bool(w.script.draw.fixed)),
            Some(|_, w, _, v| {
                w.script.draw.fixed = v.is_truthy();
                Ok(())
            }),
        )
        .method("rect", 4, Some(5), draw_rect)
        .method("circle", 3, Some(4), draw_circle)
        .method("line", 4, Some(6), draw_line)
        .method("clear", 0, Some(0), |_, _, _| {
            Err(removed(t!(CoreRemovedDrawClear)))
        });
    let camera = module_props!(NativeClassDesc::<World>::new("camera"), camera_get, camera_set;
        "x", "y", "zoom", "offset", "smooth")
    .property("limit", LockType::Any, camera_limit, None)
    .method("follow", 1, Some(1), camera_follow)
    .method("stop", 0, Some(0), camera_stop)
    .method("reset", 0, Some(0), camera_reset)
    .method("shake", 3, Some(3), super::shake::camera_shake);
    let audio = super::sound::audio_module();
    let group = super::group::group_module();
    let touch = module_read_only!(NativeClassDesc::<World>::new("touch"), touch_get;
        "x", "y", "pressed", "id", "count")
    .hooks(NativeHooks {
        get_index: Some(touch_index),
        ..NativeHooks::default()
    });
    let device = module_read_only!(NativeClassDesc::<World>::new("device"), device_get;
        "model", "manufacturer", "os", "osVersion");
    let hardware = module_read_only!(NativeClassDesc::<World>::new("hardware"), device_get;
        "cpu", "gpu", "ram");
    for module in [
        create, destroy, find, load, save, scene, game, screen, draw, camera, audio, touch, device,
        hardware, group,
    ] {
        vm.register_native_module(module, NativeHandle(0))?;
    }

    for (name, id) in [
        ("GameObject", class_ids.game_object),
        ("Text", class_ids.text),
        ("Scroll", class_ids.scroll),
        ("Joystick", class_ids.joystick),
        ("Camera", class_ids.camera),
        ("Group", class_ids.group),
    ] {
        let class = vm
            .native_class(id)
            .ok_or_else(|| t!(CoreInternalNoClass, name = name))?;
        vm.set_prelude(name, class);
    }
    // Choice words written bare (`Shop.direction = vertical`, `docs/m15.1.md` §8).
    for word in [
        "dynamic",
        "static",
        "kinematic",
        "vertical",
        "horizontal",
        "both",
        "fixed",
        "following",
    ] {
        let value = vm.intern(word);
        vm.set_prelude(word, value);
    }
    vm.register_native("RGB", 3, Some(3), rgb);
    vm.register_native("RGBA", 4, Some(4), rgb);
    vm.set_tween_hook(Some(tween_hook));
    vm.set_timer_hook(Some(timer_hook));
    vm.set_host_name_hook(Some(host_name));
    vm.add_docs(super::docs::DOCS);
    Ok(())
}
