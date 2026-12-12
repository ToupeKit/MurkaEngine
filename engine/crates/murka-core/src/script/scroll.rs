//! `Scroll` for scripts (`docs/m15.1.md` §6): `create.Scroll`, `objects`, the `scroll` part
//! (`Shop.scroll.y`, `maxX`, `maxY`) and the checks that keep physics objects and other
//! scrolls out of a scroll. The behavior lives in [`crate::scroll`].

use murka_i18n::t;
use murka_lang::{RuntimeError, Value, Vm};

use super::modules;
use super::objects::{node_of_value, object_value};
use super::values::{arg_number, check_not_drawing, err};
use crate::engine::World;
use crate::node::NodeKind;
use crate::scroll::{Member, scroll_of};
use crate::tree::NodeId;

/// `Shop.scroll` (`x`, `y`, `maxX`, `maxY`).
pub(crate) const PART_SCROLL: u32 = 10;

/// How to write `objects`, for its errors.
pub(crate) fn objects_hints() -> Vec<String> {
    let mut hints = super::docs::doc_hints("Scroll.objects");
    hints.push(t!(CoreScrollNoteObjects));
    hints
}

/// `Shop.objects`: the list as written (names and objects; destroyed objects are left out).
pub(crate) fn get_objects(
    vm: &mut Vm<World>,
    w: &mut World,
    id: NodeId,
) -> Result<Value, RuntimeError> {
    let members = match w.tree.get(id).map(|n| &n.kind) {
        Some(NodeKind::Scroll(_, s)) => s.members.clone(),
        _ => return Err(err(t!(CoreScriptOnlyScrollHasObjects))),
    };
    let mut items = Vec::with_capacity(members.len());
    for m in members {
        match m {
            Member::Name(n) => items.push(vm.new_string(n)?),
            Member::Object(o) if w.tree.is_alive(o) => items.push(object_value(vm, w, o)?),
            Member::Object(_) => {}
        }
    }
    Ok(vm.new_list(items))
}

/// One entry of `objects = ...`.
fn member(vm: &Vm<World>, w: &World, v: Value) -> Result<Member, RuntimeError> {
    if let Some(s) = vm.as_str(v) {
        return Ok(Member::Name(s.to_owned()));
    }
    if let Some(id) = node_of_value(vm, w, v) {
        if !w.tree.is_alive(id) {
            return Err(super::values::destroyed(w, id));
        }
        return Ok(Member::Object(id));
    }
    Err(err(t!(CoreScrollNeedsNames, found = vm.type_name(v))).with_hints(objects_hints()))
}

/// `Shop.objects = "A", "B"` (a list), `= "A"`, `= Cat`, `= nil` (none): replaces the
/// list and applies it at once.
pub(crate) fn set_objects(
    vm: &mut Vm<World>,
    w: &mut World,
    id: NodeId,
    v: Value,
) -> Result<(), RuntimeError> {
    let members = if v.is_nil() {
        Vec::new()
    } else if let Some(items) = vm.list_items(v).map(<[Value]>::to_vec) {
        items
            .into_iter()
            .map(|item| member(vm, w, item))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec![member(vm, w, v)?]
    };
    w.set_scroll_members(id, members)
        .map_err(|p| err(p).with_hints(objects_hints()))
}

/// `obj.type = dynamic` on a scroll or one of its members: an error (scrolls and their
/// objects take no part in physics).
pub(crate) fn body_problem(w: &World, id: NodeId) -> Option<RuntimeError> {
    let name = w.tree.name_any(id).unwrap_or("obj").to_owned();
    if matches!(w.tree.get(id).map(|n| &n.kind), Some(NodeKind::Scroll(..))) {
        return Some(
            err(t!(CoreScrollNoBody, name = name))
                .with_hints(super::docs::doc_hints("create.Scroll")),
        );
    }
    let scroll = scroll_of(&w.tree, id)?;
    let scroll_name = w.tree.name_any(scroll).unwrap_or("?");
    Some(
        err(t!(
            CoreScrollMemberNoPhysics,
            name = name,
            scroll = scroll_name
        ))
        .with_hints([t!(CoreScrollNoteTakeOut, name = name, scroll = scroll_name)]),
    )
}

/// The first object that could not join a scroll during the last call, as its error.
pub(crate) fn joined(w: &mut World) -> Result<(), RuntimeError> {
    match w.scroll.take_problems().into_iter().next() {
        Some(p) => Err(err(p).with_hints(objects_hints())),
        None => Ok(()),
    }
}

/// A size or radius given to `create.Scroll` / `create.Joystick` is a finite number: in a run
/// that stops on errors, `nan` and `inf` are refused like `Move.radius = nan` is (exported
/// games make them 0 instead, see [`check_range`](super::values::check_range)).
pub(crate) fn check_finite(
    w: &World,
    values: &[(&str, f64)],
    hints_of: &str,
) -> Result<(), RuntimeError> {
    if !w.script.strict_ranges {
        return Ok(());
    }
    for (name, v) in values {
        if !v.is_finite() {
            let mut hints = super::docs::doc_hints(hints_of);
            hints.push(t!(CoreValueNoteExportedClamps));
            return Err(
                super::values::out_of_range(name, &t!(CoreRangeFinite), *v).with_hints(hints)
            );
        }
    }
    Ok(())
}

/// `create.Scroll(name, x, y, width, height)` (also `create.scroll`).
pub(crate) fn create_scroll(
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
    check_finite(w, &[("width", width), ("height", height)], "create.Scroll")?;
    let _ = w.scroll.take_problems();
    let id = w
        .create_scroll(&name, x, y, width, height)
        .map_err(modules::engine_error)?;
    joined(w)?;
    object_value(vm, w, id)
}
