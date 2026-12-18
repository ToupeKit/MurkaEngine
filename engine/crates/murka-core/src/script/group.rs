//! Groups for scripts (`docs/m16.md` §6): `create.Group`, the `Group` value (`visible`,
//! `alpha`, `color`, `x`, `y`, `xy` for every member, `objects`, `count`, `name`, `exists`,
//! `add`, `remove`), the `group` module (`group.Shop`), `find.group` and `destroy.group`.
//! The groups themselves live in [`crate::group::Groups`].

use murka_i18n::t;
use murka_lang::{
    LockType, NativeClassDesc, NativeHandle, NativeHooks, NativeOp, NativeRef, RuntimeError, Value,
    Vm,
};

use super::modules::destroy_node;
use super::objects::{get_node_prop, ids, node_of_value, object_value, set_node_prop};
use super::values::{check_not_drawing, err, number};
use crate::classdb::PropValue;
use crate::engine::World;
use crate::group::Rule;
use crate::tree::NodeId;

/// Properties a group sets on every member (`docs/m16.md` §6.4).
const SHARED: &[&str] = &["visible", "alpha", "color"];
/// Properties that move every member by the same amount.
const MOVES: &[&str] = &["x", "y", "xy"];

/// The usage and example of `create.Group`, under group errors.
fn usage_hints() -> Vec<String> {
    super::docs::doc_hints("create.Group")
}

/// "note: for each object use a loop: ..." and "note: a group sets ...".
fn loop_hints(group: &str, member: &str) -> Vec<String> {
    vec![
        t!(CoreGroupNoteLoop, group = group, name = member),
        t!(CoreGroupNoteProps),
    ]
}

/// The `Group` value of group `id`.
pub(crate) fn group_value(vm: &mut Vm<World>, w: &World, id: u64) -> Result<Value, RuntimeError> {
    let class = ids(w)?.group;
    vm.new_native_object(class, NativeHandle(id))
}

/// The group id behind a `Group` value (also one that no longer exists).
pub(crate) fn group_of(vm: &Vm<World>, w: &World, v: Value) -> Option<u64> {
    let ids = w.script.ids?;
    let r = vm.native_ref(v)?;
    (r.class == ids.group && r.part.is_none()).then_some(r.handle.0)
}

/// "there is no group named 'X' in this scene", with close names and the usage.
fn no_group(w: &World, name: &str) -> RuntimeError {
    let mut hints = Vec::new();
    let close = murka_lang::docs::close_matches(name, w.groups.names(), |_| false);
    if let Some(c) = close.first() {
        hints.push(format!("{} group.{c}", murka_lang::docs::example_label()));
    }
    hints.extend(usage_hints());
    err(t!(CoreGroupNoGroup, name = name)).with_hints(hints)
}

/// The id of a group value that still exists, or the error that it does not.
fn live(w: &World, r: NativeRef) -> Result<u64, RuntimeError> {
    let id = r.handle.0;
    if w.groups.get(id).is_some() {
        return Ok(id);
    }
    let name = w.groups.name_of(id).unwrap_or("?").to_owned();
    Err(no_group(w, &name))
}

fn name_of(w: &World, id: u64) -> String {
    w.groups.name_of(id).unwrap_or("?").to_owned()
}

/// The current members that scripts can see (objects, not scene roots).
fn members(w: &World, id: u64) -> Vec<NodeId> {
    w.groups.get(id).map_or_else(Vec::new, |g| {
        g.members(&w.tree)
            .into_iter()
            .filter(|&n| super::objects::is_object(w, n))
            .collect()
    })
}

/// The member rules of `values` (names, objects, lists of those). `nil` is skipped.
fn rules_from(vm: &Vm<World>, w: &World, values: &[Value]) -> Result<Vec<Rule>, RuntimeError> {
    let mut out = Vec::new();
    for &v in values {
        if v.is_nil() {
            continue;
        }
        if let Some(items) = vm.list_items(v) {
            for &item in items {
                out.push(rule_of(vm, w, item)?);
            }
            continue;
        }
        out.push(rule_of(vm, w, v)?);
    }
    Ok(out)
}

fn rule_of(vm: &Vm<World>, w: &World, v: Value) -> Result<Rule, RuntimeError> {
    if let Some(s) = vm.as_str(v) {
        return Ok(Rule::Name(s.to_owned()));
    }
    if let Some(id) = node_of_value(vm, w, v) {
        if !w.tree.is_alive(id) {
            return Err(super::values::destroyed(w, id));
        }
        return Ok(Rule::Object(id));
    }
    if let Some(g) = group_of(vm, w, v) {
        return Err(err(t!(CoreGroupNoNesting, name = name_of(w, g))).with_hints(usage_hints()));
    }
    Err(err(t!(CoreGroupBadMember, ty = vm.type_name(v))).with_hints(usage_hints()))
}

// ---- create, find, destroy ----------------------------------------------------------------

/// `create.Group(name, objects...)` (also `create.group`).
pub(crate) fn create_group(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "create")?;
    let name = args
        .get(1)
        .and_then(|&v| vm.as_str(v))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| err(t!(CoreGroupNeedsName)).with_hints(usage_hints()))?;
    let rules = rules_from(vm, w, args.get(2..).unwrap_or(&[]))?;
    let id = w.groups.create(&name, rules);
    group_value(vm, w, id)
}

/// `find.group(name)`: the group, or `nil`.
pub(crate) fn find_group(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let name = super::values::arg_text(vm, args, 1)?;
    match w.groups.by_name(&name).map(|g| g.id) {
        Some(id) => group_value(vm, w, id),
        None => Ok(Value::Nil),
    }
}

/// `destroy.group(nameOrGroup)`: destroys every member object and the group.
pub(crate) fn destroy_group(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    check_not_drawing(w, "destroy")?;
    let target = args.get(1).copied().unwrap_or(Value::Nil);
    let id = if let Some(name) = vm.as_str(target) {
        let name = name.to_owned();
        match w.groups.by_name(&name) {
            Some(g) => g.id,
            None => return Err(no_group(w, &name)),
        }
    } else if let Some(id) = group_of(vm, w, target) {
        if w.groups.get(id).is_none() {
            // Destroying a group twice changes nothing.
            return Ok(Value::Nil);
        }
        id
    } else {
        return Err(RuntimeError::bad_argument(
            1,
            &t!(CoreArgTextQuotes),
            vm.type_name(target),
        ));
    };
    for node in members(w, id) {
        destroy_node(vm, w, node);
    }
    w.groups.remove(id);
    Ok(Value::Nil)
}

/// `group.Shop`: the group named `Shop` (`docs/m16.md` §6.5).
fn module_member(
    vm: &mut Vm<World>,
    w: &mut World,
    _: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name).map(str::to_owned) else {
        return Ok(None);
    };
    match w.groups.by_name(&name).map(|g| g.id) {
        Some(id) => group_value(vm, w, id).map(Some),
        None => Err(no_group(w, &name)),
    }
}

/// The `group` module.
pub(crate) fn group_module() -> NativeClassDesc<World> {
    NativeClassDesc::<World>::new("group").hooks(NativeHooks {
        get_member: Some(module_member),
        ..NativeHooks::default()
    })
}

// ---- properties ---------------------------------------------------------------------------

/// The script object of member `id` as a native reference.
fn member_ref(vm: &mut Vm<World>, w: &mut World, id: NodeId) -> Result<NativeRef, RuntimeError> {
    let v = object_value(vm, w, id)?;
    vm.native_ref(v)
        .ok_or_else(|| err(t!(CoreObjectNotAnObject)))
}

fn number_prop(w: &World, id: NodeId, name: &str) -> f64 {
    match w.tree.property(id, name) {
        Some(PropValue::Float(f)) => f,
        Some(PropValue::Int(i)) => i as f64,
        _ => 0.0,
    }
}

fn position(w: &World, id: NodeId) -> (f64, f64) {
    (number_prop(w, id, "x"), number_prop(w, id, "y"))
}

/// Reading a forwarded property: the first member's value.
fn get_shared(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
) -> Result<Value, RuntimeError> {
    let id = live(w, r)?;
    let Some(&first) = members(w, id).first() else {
        return Err(err(t!(
            CoreGroupEmptyRead,
            name = name_of(w, id),
            property = name
        )));
    };
    let m = member_ref(vm, w, first)?;
    get_node_prop(vm, w, m, name)
}

/// `Menu.visible = false`, `Menu.alpha = 50`, `Menu.color = ...`: every member.
fn set_shared(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    let id = live(w, r)?;
    for node in members(w, id) {
        if !w.tree.is_alive(node) {
            continue;
        }
        let m = member_ref(vm, w, node)?;
        set_node_prop(vm, w, m, name, v)?;
    }
    Ok(())
}

/// `Menu.x = 0`, `Menu.x += 300`, `Menu.xy = 10, 20`: the first member gets the value, the
/// others move by the same amount (`docs/m16.md` §6.4).
fn set_moved(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: &str,
    v: Value,
) -> Result<(), RuntimeError> {
    let id = live(w, r)?;
    let all = members(w, id);
    let Some((&first, rest)) = all.split_first() else {
        return Ok(());
    };
    let before = position(w, first);
    let m = member_ref(vm, w, first)?;
    set_node_prop(vm, w, m, name, v)?;
    let after = position(w, first);
    let (dx, dy) = (after.0 - before.0, after.1 - before.1);
    for &node in rest {
        if !w.tree.is_alive(node) {
            continue;
        }
        let (x, y) = position(w, node);
        let m = member_ref(vm, w, node)?;
        if name != "y" {
            set_node_prop(vm, w, m, "x", Value::Float(x + dx))?;
        }
        if name != "x" {
            set_node_prop(vm, w, m, "y", Value::Float(y + dy))?;
        }
    }
    Ok(())
}

/// `Menu.objects`: the current members (a snapshot).
fn get_objects(vm: &mut Vm<World>, w: &mut World, r: NativeRef) -> Result<Value, RuntimeError> {
    let id = live(w, r)?;
    let mut items = Vec::new();
    for node in members(w, id) {
        items.push(object_value(vm, w, node)?);
    }
    Ok(vm.new_list(items))
}

/// `Menu.objects = "A", "B"` replaces every member; `nil` empties the group.
fn set_objects(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    v: Value,
) -> Result<(), RuntimeError> {
    let id = live(w, r)?;
    let rules = rules_from(vm, w, &[v])?;
    if let Some(g) = w.groups.get_mut(id) {
        g.rules.clear();
        g.excluded.clear();
        for rule in rules {
            g.add(rule);
        }
    }
    Ok(())
}

fn read_only(name: &str) -> RuntimeError {
    err(t!(CoreGroupReadOnly, property = name))
        .with_hints(super::docs::doc_hints(&format!("Group.{name}")))
}

/// `Menu.add(objects...)` and `Menu.remove(objects...)`.
fn change_members(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
    add: bool,
) -> Result<Value, RuntimeError> {
    let r = args
        .first()
        .and_then(|&v| vm.native_ref(v))
        .ok_or_else(|| err(t!(CoreInternalNoObject)))?;
    let id = live(w, r)?;
    let rules = rules_from(vm, w, args.get(1..).unwrap_or(&[])).map_err(|e| e.with_usage())?;
    if let Some(g) = w.groups.get_mut(id) {
        for rule in rules {
            if add {
                g.add(rule);
            } else {
                g.remove(&rule);
            }
        }
    }
    Ok(Value::Nil)
}

/// `Menu.rotation`, `Menu.jump(5)`: not forwarded; the hint shows a loop.
fn other_member(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: Value,
) -> Result<Option<Value>, RuntimeError> {
    let Some(name) = vm.as_str(name).map(str::to_owned) else {
        return Ok(None);
    };
    let group = name_of(w, r.handle.0);
    let is_method = vm
        .host_info()
        .native_classes
        .get("GameObject")
        .is_some_and(|i| i.methods.contains(&name));
    let message = if is_method {
        t!(CoreGroupCannotCall, name = name)
    } else {
        t!(CoreGroupCannotSet, property = name)
    };
    Err(err(message).with_hints(loop_hints(&group, &name)))
}

fn other_set(
    vm: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
    name: Value,
    _: Value,
) -> Result<bool, RuntimeError> {
    let name = vm.as_str(name).unwrap_or("?").to_owned();
    let group = name_of(w, r.handle.0);
    Err(err(t!(CoreGroupCannotSet, property = name.as_str()))
        .with_hints(loop_hints(&group, &format!("{name} = ..."))))
}

fn group_to_string(
    _: &mut Vm<World>,
    w: &mut World,
    r: NativeRef,
) -> Result<Option<String>, RuntimeError> {
    Ok(Some(format!("<Group \"{}\">", name_of(w, r.handle.0))))
}

/// `a == b` for two values of the same group (each `group.Menu` read makes a new value).
fn group_operator(
    vm: &mut Vm<World>,
    w: &mut World,
    op: NativeOp,
    a: Value,
    b: Value,
) -> Result<Option<Value>, RuntimeError> {
    if op != NativeOp::Eq {
        return Ok(None);
    }
    match (group_of(vm, w, a), group_of(vm, w, b)) {
        (Some(x), Some(y)) => Ok(Some(Value::Bool(x == y))),
        _ => Ok(None),
    }
}

macro_rules! shared {
    ($desc:expr; $($name:literal),* $(,)?) => {
        $desc $(.property(
            $name,
            LockType::Any,
            |vm, w, r| get_shared(vm, w, r, $name),
            Some(|vm, w, r, v| set_shared(vm, w, r, $name, v)),
        ))*
    };
}

macro_rules! moved {
    ($desc:expr; $($name:literal),* $(,)?) => {
        $desc $(.property(
            $name,
            LockType::Any,
            |vm, w, r| get_shared(vm, w, r, $name),
            Some(|vm, w, r, v| set_moved(vm, w, r, $name, v)),
        ))*
    };
}

/// The `Group` value type.
pub(crate) fn group_class() -> NativeClassDesc<World> {
    let desc = shared!(NativeClassDesc::<World>::new("Group"); "visible", "alpha", "color");
    let desc = moved!(desc; "x", "y", "xy");
    desc.property("objects", LockType::Any, get_objects, Some(set_objects))
        .property(
            "count",
            LockType::Any,
            |_, w, r| {
                let id = live(w, r)?;
                Ok(Value::Int(members(w, id).len() as i64))
            },
            Some(|_, _, _, _| Err(read_only("count"))),
        )
        .property(
            "name",
            LockType::Any,
            |vm, w, r| vm.new_string(name_of(w, r.handle.0)),
            Some(|_, _, _, _| Err(read_only("name"))),
        )
        .property(
            "exists",
            LockType::Any,
            |_, w, r| Ok(Value::Bool(w.groups.get(r.handle.0).is_some())),
            Some(|_, _, _, _| Err(read_only("exists"))),
        )
        .method("add", 1, None, |vm, w, args| {
            change_members(vm, w, args, true)
        })
        .method("remove", 1, None, |vm, w, args| {
            change_members(vm, w, args, false)
        })
        .hooks(NativeHooks {
            get_member: Some(other_member),
            set_member: Some(other_set),
            to_string: Some(group_to_string),
            operator: Some(group_operator),
            ..NativeHooks::default()
        })
}

// ---- smooth changes -----------------------------------------------------------------------

/// `Menu.alpha.smooth = 0, 0.5`, `Menu.x.smooth = 300, 1`: a smooth change of every member
/// (`x`, `y`, `xy`: each moves by the same amount). `true` if `object` is a group (the
/// tween hook goes on with other values otherwise).
pub(crate) fn smooth(
    vm: &mut Vm<World>,
    w: &mut World,
    args: &[Value],
    hook: murka_lang::NativeFn<World>,
) -> Result<bool, RuntimeError> {
    let [object, property, targets, seconds] = args else {
        return Ok(false);
    };
    let Some(r) = vm.native_ref(*object) else {
        return Ok(false);
    };
    if group_of(vm, w, *object).is_none() {
        return Ok(false);
    }
    let id = live(w, r)?;
    let name = vm.as_str(*property).unwrap_or("?").to_owned();
    let moves = MOVES.contains(&name.as_str());
    if !moves && (name == "visible" || !SHARED.contains(&name.as_str())) {
        let group = name_of(w, id);
        return Err(
            err(t!(CoreGroupCannotSet, property = format!("{name}.smooth")))
                .with_hints(loop_hints(&group, &format!("{name}.smooth = ..."))),
        );
    }
    let all = members(w, id);
    let Some((&first, rest)) = all.split_first() else {
        return Ok(true);
    };
    let before = position(w, first);
    let first_value = object_value(vm, w, first)?;
    hook(vm, w, &[first_value, *property, *targets, *seconds])?;
    let items: Vec<Value> = vm
        .list_items(*targets)
        .map(<[Value]>::to_vec)
        .unwrap_or_default();
    // The first member's change checked the values; they are numbers now.
    let goal: Vec<f64> = if moves {
        items
            .iter()
            .map(|&v| number(vm, v, &name))
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };
    for &node in rest {
        if !w.tree.is_alive(node) {
            continue;
        }
        let value = object_value(vm, w, node)?;
        let list = if moves {
            let (x, y) = position(w, node);
            let moved: Vec<Value> = match (name.as_str(), goal.as_slice()) {
                ("x", [gx]) => vec![Value::Float(x + gx - before.0)],
                ("y", [gy]) => vec![Value::Float(y + gy - before.1)],
                ("xy", [gx, gy]) => vec![
                    Value::Float(x + gx - before.0),
                    Value::Float(y + gy - before.1),
                ],
                _ => return Ok(true),
            };
            vm.new_list(moved)
        } else {
            *targets
        };
        let root = vm.root(list);
        let result = hook(vm, w, &[value, *property, list, *seconds]);
        vm.unroot(root);
        result?;
    }
    Ok(true)
}
