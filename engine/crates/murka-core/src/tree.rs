//! The scene tree (`docs/ARCHITECTURE.md` §6.1): nodes in a generational arena, ordered
//! children, a name index (names work like tags: several objects may share one) and
//! deferred destruction.
//!
//! Lifecycle of a node:
//!
//! - [`SceneTree::create`] makes a **detached** node (not in the tree, not findable by name).
//! - [`SceneTree::add_child`] attaches it; when the parent is in the tree, the subtree
//!   **enters** the tree and the entered nodes are returned in post-order (children first),
//!   which is the order `ready()` runs in.
//! - [`SceneTree::destroy`] queues the node and its subtree: they stop being alive and
//!   findable at once, but stay in the arena until [`SceneTree::flush`] (end of the frame),
//!   so code iterating a snapshot of ids never sees a half-destroyed node.
//! - A freed slot bumps its generation, so old [`NodeId`]s are detected as destroyed.

use murka_i18n::t;
use std::collections::HashMap;
use std::fmt;

use crate::classdb::{ClassId, ClassRegistry, PropValue, PropertyInfo};
use crate::node::{NodeKind, SetError};
use crate::value::DataValue;
use crate::vfs::ResPath;

/// A node handle: arena index plus the generation of the slot when the node was created.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    /// Packs the id into 64 bits, for the VM's `NativeHandle` and `FiberOwner` (both `u64`).
    pub fn to_bits(self) -> u64 {
        (u64::from(self.generation) << 32) | u64::from(self.index)
    }

    pub fn from_bits(bits: u64) -> NodeId {
        NodeId {
            index: bits as u32,
            generation: (bits >> 32) as u32,
        }
    }

    pub fn index(self) -> u32 {
        self.index
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}v{}", self.index, self.generation)
    }
}

/// Which run of a scene a node belongs to. Every scene start gets a new id; leaving the
/// scene frees all nodes of its run (`engine-api.md` §15.2, E7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SceneRunId(pub u32);

/// A script attached to a node in a `.mscn` file (`docs/mscn.md` §3.3). It is only data
/// here; the MurkaPL bindings create the script instance.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptSpec {
    pub path: ResPath,
    /// `class = "Name"` when the file has several candidate classes.
    pub class: Option<String>,
    /// Values for the script's locked fields, in file order.
    pub fields: Vec<(String, DataValue)>,
}

/// One node.
#[derive(Clone, Debug)]
pub struct Node {
    name: String,
    pub kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    in_tree: bool,
    destroyed: bool,
    scene: SceneRunId,
    /// Creation order; among nodes sharing a name, the oldest one wins.
    serial: u64,
    pub script: Option<ScriptSpec>,
}

impl Node {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    pub fn is_in_tree(&self) -> bool {
        self.in_tree
    }

    pub fn scene(&self) -> SceneRunId {
        self.scene
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn class(&self) -> ClassId {
        self.kind.class()
    }
}

/// What an id refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeStatus {
    Alive,
    /// Destroyed (maybe not freed yet). Scripts get "object 'X' was destroyed".
    Destroyed,
    /// Never was a node of this tree.
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// The id does not refer to a live node.
    NotAlive(NodeId),
    /// The child already has a parent; detach it first.
    HasParent(NodeId),
    /// The child is the parent or one of its ancestors.
    Cycle,
    /// The arena cannot hold more nodes (more than `u32::MAX` slots).
    Full,
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TreeError::NotAlive(id) => f.write_str(&t!(CoreTreeNodeDestroyed, id = id.to_string())),
            TreeError::HasParent(id) => {
                f.write_str(&t!(CoreTreeNodeHasParent, id = id.to_string()))
            }
            TreeError::Cycle => f.write_str(&t!(CoreTreeCycle)),
            TreeError::Full => f.write_str(&t!(CoreTreeTooManyObjects)),
        }
    }
}

impl std::error::Error for TreeError {}

#[derive(Clone, Debug)]
struct Slot {
    generation: u32,
    node: Option<Node>,
}

/// The arena of nodes plus the root of the running scene.
#[derive(Clone, Debug, Default)]
pub struct SceneTree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    root: Option<NodeId>,
    /// Alive in-tree nodes by name, oldest first.
    names: HashMap<String, Vec<NodeId>>,
    /// Destroyed nodes waiting for [`SceneTree::flush`].
    queued: Vec<NodeId>,
    next_serial: u64,
    run: SceneRunId,
    alive: usize,
}

impl SceneTree {
    pub fn new() -> Self {
        SceneTree::default()
    }

    /// The scene run that new nodes belong to.
    pub fn current_run(&self) -> SceneRunId {
        self.run
    }

    /// Starts a new scene run; nodes created from now on belong to it.
    pub fn begin_run(&mut self) -> SceneRunId {
        self.run = SceneRunId(self.run.0.wrapping_add(1));
        self.run
    }

    /// Number of alive nodes (in the tree or detached).
    pub fn len(&self) -> usize {
        self.alive
    }

    pub fn is_empty(&self) -> bool {
        self.alive == 0
    }

    /// Creates a detached node.
    pub fn create(&mut self, name: impl Into<String>, kind: NodeKind) -> Result<NodeId, TreeError> {
        let node = Node {
            name: name.into(),
            kind,
            parent: None,
            children: Vec::new(),
            in_tree: false,
            destroyed: false,
            scene: self.run,
            serial: self.next_serial,
            script: None,
        };
        let id = if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(node);
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            let index = u32::try_from(self.slots.len()).map_err(|_| TreeError::Full)?;
            self.slots.push(Slot {
                generation: 0,
                node: Some(node),
            });
            NodeId {
                index,
                generation: 0,
            }
        };
        self.next_serial += 1;
        self.alive += 1;
        Ok(id)
    }

    /// The node in the slot, alive or queued for destruction.
    fn slot_node(&self, id: NodeId) -> Option<&Node> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_ref()
    }

    fn slot_node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_mut()
    }

    /// The node if it is alive (destroyed nodes are `None` even before the flush).
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.slot_node(id).filter(|n| !n.destroyed)
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.slot_node_mut(id).filter(|n| !n.destroyed)
    }

    /// The name of a node that is alive or destroyed but not freed yet (for messages about
    /// destroyed objects).
    pub fn name_any(&self, id: NodeId) -> Option<&str> {
        self.slot_node(id).map(|n| n.name.as_str())
    }

    pub fn is_alive(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    pub fn status(&self, id: NodeId) -> NodeStatus {
        match self.slots.get(id.index as usize) {
            None => NodeStatus::Invalid,
            Some(slot) if slot.generation < id.generation => NodeStatus::Invalid,
            Some(_) if self.is_alive(id) => NodeStatus::Alive,
            Some(_) => NodeStatus::Destroyed,
        }
    }

    /// The root of the running scene.
    pub fn root(&self) -> Option<NodeId> {
        self.root.filter(|&r| self.is_alive(r))
    }

    /// Makes a detached node the root of the tree; it and its subtree enter the tree.
    /// Returns the entered nodes in post-order. Any previous root must be destroyed (or
    /// detached with [`SceneTree::clear_root`]) first.
    pub fn set_root(&mut self, id: NodeId) -> Result<Vec<NodeId>, TreeError> {
        let node = self.get(id).ok_or(TreeError::NotAlive(id))?;
        if node.parent.is_some() {
            return Err(TreeError::HasParent(id));
        }
        if self.root() == Some(id) {
            return Ok(Vec::new());
        }
        if self.root().is_some() {
            self.clear_root();
        }
        self.root = Some(id);
        Ok(self.enter(id))
    }

    /// Takes the root out of the tree (it stays alive, detached). Returns the nodes that
    /// left the tree.
    pub fn clear_root(&mut self) -> Vec<NodeId> {
        match self.root.take() {
            Some(root) if self.slot_node(root).is_some() => self.exit(root),
            _ => Vec::new(),
        }
    }

    /// Appends `child` (detached) to `parent`'s children. If the parent is in the tree, the
    /// child's subtree enters it: the entered nodes are returned in post-order.
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) -> Result<Vec<NodeId>, TreeError> {
        let index = self
            .get(parent)
            .ok_or(TreeError::NotAlive(parent))?
            .children
            .len();
        self.insert_child(parent, index, child)
    }

    /// Like [`SceneTree::add_child`] at position `index` (clamped to the child count).
    pub fn insert_child(
        &mut self,
        parent: NodeId,
        index: usize,
        child: NodeId,
    ) -> Result<Vec<NodeId>, TreeError> {
        let child_node = self.get(child).ok_or(TreeError::NotAlive(child))?;
        if child_node.parent.is_some() || self.root == Some(child) {
            return Err(TreeError::HasParent(child));
        }
        let parent_in_tree = self.get(parent).ok_or(TreeError::NotAlive(parent))?.in_tree;
        // `child` is detached, so it can only be an ancestor of `parent` if it has children
        // (it is the top of its own subtree). A leaf needs no walk; otherwise walk the
        // parent links without allocating.
        let cycle = parent == child
            || (!child_node.children.is_empty() && self.is_ancestor_of(child, parent));
        if cycle {
            return Err(TreeError::Cycle);
        }
        let Some(parent_node) = self.get_mut(parent) else {
            return Err(TreeError::NotAlive(parent));
        };
        let index = index.min(parent_node.children.len());
        parent_node.children.insert(index, child);
        if let Some(c) = self.get_mut(child) {
            c.parent = Some(parent);
        }
        Ok(if parent_in_tree {
            self.enter(child)
        } else {
            Vec::new()
        })
    }

    /// Moves an in-tree node under another in-tree parent at position `index` (clamped),
    /// without leaving the tree: no exit or enter, the name index and the node's state stay
    /// (scroll membership, `crate::scroll`).
    pub fn move_node(&mut self, id: NodeId, parent: NodeId, index: usize) -> Result<(), TreeError> {
        let node = self.get(id).ok_or(TreeError::NotAlive(id))?;
        let old_parent = node.parent;
        let parent_node = self.get(parent).ok_or(TreeError::NotAlive(parent))?;
        if !node.in_tree || !parent_node.in_tree {
            return Err(TreeError::NotAlive(id));
        }
        if parent == id || self.is_ancestor_of(id, parent) {
            return Err(TreeError::Cycle);
        }
        if let Some(p) = old_parent.and_then(|p| self.slot_node_mut(p)) {
            p.children.retain(|&c| c != id);
        }
        let Some(parent_node) = self.get_mut(parent) else {
            return Err(TreeError::NotAlive(parent));
        };
        let index = index.min(parent_node.children.len());
        parent_node.children.insert(index, id);
        if let Some(n) = self.get_mut(id) {
            n.parent = Some(parent);
        }
        Ok(())
    }

    /// The point a scroll member's `x`/`y` are relative to (its scroll's position), or
    /// `None` for other nodes. Scripts and scenes see members in the same coordinates as
    /// every other object (`docs/m15.1.md` §6, answer 81a).
    fn member_origin(&self, id: NodeId) -> Option<[f64; 2]> {
        let scroll = crate::scroll::scroll_of(self, id)?;
        crate::draw::global_xform(self, scroll).map(|xf| [xf.x, xf.y])
    }

    /// True when `ancestor` is above `id` (following parent links).
    fn is_ancestor_of(&self, ancestor: NodeId, id: NodeId) -> bool {
        let mut cur = self.get(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == ancestor {
                return true;
            }
            cur = self.get(p).and_then(|n| n.parent);
        }
        false
    }

    /// Removes a node from its parent at once (it stays alive, detached). Returns the nodes
    /// that left the tree, in pre-order.
    pub fn detach(&mut self, id: NodeId) -> Result<Vec<NodeId>, TreeError> {
        let node = self.get(id).ok_or(TreeError::NotAlive(id))?;
        let Some(parent) = node.parent else {
            if self.root == Some(id) {
                return Ok(self.clear_root());
            }
            return Ok(Vec::new());
        };
        if let Some(p) = self.slot_node_mut(parent) {
            p.children.retain(|&c| c != id);
        }
        if let Some(n) = self.get_mut(id) {
            n.parent = None;
        }
        Ok(self.exit(id))
    }

    fn ancestors_and_self(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        let mut current = self.slot_node(id).and_then(|n| n.parent);
        while let Some(p) = current {
            out.push(p);
            current = self.slot_node(p).and_then(|n| n.parent);
        }
        out
    }

    /// Marks a subtree as in the tree and indexes the names. Returns post-order.
    fn enter(&mut self, id: NodeId) -> Vec<NodeId> {
        let mut order = Vec::new();
        self.collect_post_order(id, &mut order);
        for &n in &order {
            if let Some(node) = self.get_mut(n) {
                node.in_tree = true;
            }
            self.index_name(n);
        }
        order
    }

    /// Marks a subtree as out of the tree and unindexes the names. Returns pre-order.
    fn exit(&mut self, id: NodeId) -> Vec<NodeId> {
        let mut order = Vec::new();
        self.collect_pre_order(id, &mut order);
        for &n in &order {
            self.unindex_name(n);
            if let Some(node) = self.slot_node_mut(n) {
                node.in_tree = false;
            }
        }
        order
    }

    // Explicit stacks instead of recursion: trees built by scripts can be deep.
    fn collect_pre_order(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let Some(node) = self.get(n) else { continue };
            out.push(n);
            stack.extend(node.children.iter().rev().copied());
        }
    }

    fn collect_post_order(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let mut pre = Vec::new();
        // Pre-order with children reversed, then reversed: children before parents and
        // siblings in order.
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let Some(node) = self.get(n) else { continue };
            pre.push(n);
            stack.extend(node.children.iter().copied());
        }
        pre.reverse();
        out.extend(pre);
    }

    fn index_name(&mut self, id: NodeId) {
        let Some(node) = self.get(id) else { return };
        if !node.in_tree {
            return;
        }
        let serial = node.serial;
        let name = node.name.clone();
        let at = self.name_position(&name, serial);
        let list = self.names.entry(name).or_default();
        if list.get(at) == Some(&id) {
            return;
        }
        list.insert(at, id);
    }

    /// Index in the name list (sorted by creation serial) of the first node with a serial
    /// not below `serial`: a binary search, no allocation.
    fn name_position(&self, name: &str, serial: u64) -> usize {
        let Some(list) = self.names.get(name) else {
            return 0;
        };
        list.partition_point(|&other| self.slot_node(other).map_or(0, |n| n.serial) < serial)
    }

    fn unindex_name(&mut self, id: NodeId) {
        let Some((name, serial)) = self.slot_node(id).map(|n| (n.name.clone(), n.serial)) else {
            return;
        };
        let at = self.name_position(&name, serial);
        if let Some(list) = self.names.get_mut(&name) {
            if list.get(at) == Some(&id) {
                list.remove(at);
            }
            if list.is_empty() {
                self.names.remove(&name);
            }
        }
    }

    /// Renames a node (the name index follows).
    pub fn rename(&mut self, id: NodeId, name: impl Into<String>) -> Result<(), TreeError> {
        if !self.is_alive(id) {
            return Err(TreeError::NotAlive(id));
        }
        self.unindex_name(id);
        if let Some(node) = self.get_mut(id) {
            node.name = name.into();
        }
        self.index_name(id);
        Ok(())
    }

    /// Queues `id` and its subtree for destruction. They are no longer alive or findable
    /// from now on; the memory is released by [`SceneTree::flush`]. Returns false if the
    /// node was not alive.
    pub fn destroy(&mut self, id: NodeId) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        let mut order = Vec::new();
        self.collect_pre_order(id, &mut order);
        for &n in &order {
            self.unindex_name(n);
            if let Some(node) = self.slot_node_mut(n) {
                node.destroyed = true;
            }
            self.alive -= 1;
        }
        self.queued.push(id);
        true
    }

    /// Frees every destroyed node (end of the frame). Returns the freed ids, each subtree in
    /// pre-order, so the bindings can drop script instances and cancel fibers.
    pub fn flush(&mut self) -> Vec<NodeId> {
        let mut freed = Vec::new();
        for id in std::mem::take(&mut self.queued) {
            let Some(node) = self.slot_node(id) else {
                continue;
            };
            // Unlink from a parent that survives.
            if let Some(parent) = node.parent {
                if let Some(p) = self.slot_node_mut(parent) {
                    p.children.retain(|&c| c != id);
                }
            }
            if self.root == Some(id) {
                self.root = None;
            }
            self.free_subtree(id, &mut freed);
        }
        freed
    }

    /// Releases the slots of `id` and its descendants (already marked destroyed).
    fn free_subtree(&mut self, id: NodeId, freed: &mut Vec<NodeId>) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            let Some(slot) = self.slots.get_mut(n.index as usize) else {
                continue;
            };
            if slot.generation != n.generation {
                continue;
            }
            let Some(node) = slot.node.take() else {
                continue;
            };
            stack.extend(node.children.iter().rev().copied());
            slot.generation = slot.generation.wrapping_add(1);
            // A slot whose generation would wrap is retired, so an old id can never match a
            // new node.
            if slot.generation != u32::MAX {
                self.free.push(n.index);
            }
            freed.push(n);
        }
    }

    /// Frees a detached subtree at once, without touching nodes queued by
    /// [`SceneTree::destroy`]. No deferral is needed: nodes that never entered the tree
    /// cannot be in any callback snapshot. Used to clean up after a failed instantiation.
    pub fn discard(&mut self, id: NodeId) -> Result<Vec<NodeId>, TreeError> {
        let node = self.get(id).ok_or(TreeError::NotAlive(id))?;
        if node.parent.is_some() || node.in_tree || self.root == Some(id) {
            return Err(TreeError::HasParent(id));
        }
        let mut order = Vec::new();
        self.collect_pre_order(id, &mut order);
        for &n in &order {
            if let Some(node) = self.slot_node_mut(n) {
                node.destroyed = true;
            }
            self.alive -= 1;
        }
        let mut freed = Vec::new();
        self.free_subtree(id, &mut freed);
        Ok(freed)
    }

    /// Destroys every node of a scene run (in the tree or detached) and frees them at once.
    /// Used when a scene ends, during the frame's flush step.
    pub fn free_run(&mut self, run: SceneRunId) -> Vec<NodeId> {
        let ids: Vec<NodeId> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let node = s.node.as_ref()?;
                (node.scene == run && !node.destroyed).then_some(NodeId {
                    index: i as u32,
                    generation: s.generation,
                })
            })
            .collect();
        for id in ids {
            // Only subtree roots of this run; descendants go with them.
            let parent_in_run = self
                .get(id)
                .and_then(|n| n.parent)
                .and_then(|p| self.get(p))
                .is_some_and(|p| p.scene == run);
            if !parent_in_run {
                self.destroy(id);
            }
        }
        self.flush()
    }

    /// The alive children of a node, in order.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.get(id)
            .map(|n| n.children.as_slice())
            .unwrap_or(&[])
            .iter()
            .copied()
            .filter(|&c| self.is_alive(c))
    }

    /// Alive in-tree nodes in tree order (pre-order: parent before children, children in
    /// order). Callers iterate this snapshot and re-check [`SceneTree::is_alive`].
    pub fn tree_order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        if let Some(root) = self.root() {
            self.collect_pre_order(root, &mut out);
        }
        out
    }

    /// The oldest alive in-tree node with this name.
    pub fn find_by_name(&self, name: &str) -> Option<NodeId> {
        self.names.get(name).and_then(|l| l.first().copied())
    }

    /// Every alive in-tree node with this name, oldest first.
    pub fn find_all_by_name(&self, name: &str) -> &[NodeId] {
        self.names.get(name).map_or(&[], Vec::as_slice)
    }

    /// The names of the alive in-tree nodes, in no particular order (for "not found" hints).
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.names
            .iter()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(name, _)| name.as_str())
    }

    /// Alive in-tree nodes of an engine class or its subclasses, in tree order.
    pub fn find_by_class(&self, registry: &ClassRegistry, class: ClassId) -> Vec<NodeId> {
        self.find_all(|_, n| registry.is_subclass(n.class(), class))
    }

    /// Alive in-tree nodes matching `pred`, in tree order (the bindings use it for script
    /// classes: `find.class("Enemy")`).
    pub fn find_all(&self, pred: impl Fn(NodeId, &Node) -> bool) -> Vec<NodeId> {
        self.tree_order()
            .into_iter()
            .filter(|&id| self.get(id).is_some_and(|n| pred(id, n)))
            .collect()
    }

    /// The descendant of `base` at `path` (`"Look"`, `"Body/Look"`), by names.
    pub fn get_at_path(&self, base: NodeId, path: &str) -> Option<NodeId> {
        let mut current = base;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            current = self
                .children(current)
                .find(|&c| self.get(c).is_some_and(|n| n.name == part))?;
        }
        Some(current)
    }

    /// Reads a property by registry name (`name` included).
    pub fn property(&self, id: NodeId, name: &str) -> Option<PropValue> {
        let node = self.get(id)?;
        if name == "name" {
            return Some(PropValue::Str(node.name.clone()));
        }
        let value = node.kind.get(name)?;
        if let (Some([ox, oy]), "x" | "y" | "xy") = (self.member_origin(id), name) {
            return Some(match value {
                PropValue::Float(v) if name == "x" => PropValue::Float(v + ox),
                PropValue::Float(v) => PropValue::Float(v + oy),
                PropValue::Pair([x, y]) => PropValue::Pair([x + ox, y + oy]),
                other => other,
            });
        }
        Some(value)
    }

    /// Converts, clamps and writes a property (`name` renames the node).
    pub fn set_property(
        &mut self,
        registry: &ClassRegistry,
        id: NodeId,
        name: &str,
        value: &DataValue,
    ) -> Result<(), PropertyError> {
        let class = self.get(id).ok_or(PropertyError::NotAlive)?.class();
        let (_, info) = registry
            .property(class, name)
            .ok_or_else(|| PropertyError::Unknown(name.to_owned()))?;
        if info.read_only {
            return Err(PropertyError::ReadOnly(name.to_owned()));
        }
        let converted = info.convert(value).map_err(PropertyError::Type)?;
        self.set_converted(id, info, converted)
    }

    /// Writes a value already converted by [`PropertyInfo::convert`].
    pub fn set_converted(
        &mut self,
        id: NodeId,
        info: &PropertyInfo,
        value: PropValue,
    ) -> Result<(), PropertyError> {
        if info.name == "name" {
            let PropValue::Str(new_name) = value else {
                return Err(PropertyError::Type("'name' needs a text".to_owned()));
            };
            return self
                .rename(id, new_name)
                .map_err(|_| PropertyError::NotAlive);
        }
        let value = match (self.member_origin(id), info.name, value) {
            (Some([ox, _]), "x", PropValue::Float(v)) => PropValue::Float(v - ox),
            (Some([_, oy]), "y", PropValue::Float(v)) => PropValue::Float(v - oy),
            (Some([ox, oy]), "xy", PropValue::Pair([x, y])) => PropValue::Pair([x - ox, y - oy]),
            (_, _, value) => value,
        };
        let node = self.get_mut(id).ok_or(PropertyError::NotAlive)?;
        node.kind.set(info.name, value).map_err(|e| match e {
            SetError::Unknown => PropertyError::Unknown(info.name.to_owned()),
            SetError::ReadOnly => PropertyError::ReadOnly(info.name.to_owned()),
            SetError::WrongType => PropertyError::Type(format!("wrong value for '{}'", info.name)),
        })
    }

    /// `Main/Player/Look`-style path of a node (for messages and tests).
    pub fn path_of(&self, id: NodeId) -> String {
        let mut parts: Vec<&str> = self
            .ancestors_and_self(id)
            .iter()
            .filter_map(|&n| self.slot_node(n).map(|n| n.name.as_str()))
            .collect();
        parts.reverse();
        parts.join("/")
    }
}

/// Why a property could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyError {
    NotAlive,
    Unknown(String),
    ReadOnly(String),
    Type(String),
}

impl fmt::Display for PropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropertyError::NotAlive => f.write_str(&t!(CoreTreeObjectDestroyed)),
            PropertyError::Unknown(n) => f.write_str(&t!(CoreTreeUnknownProperty, name = n)),
            PropertyError::ReadOnly(n) => f.write_str(&t!(CoreObjectReadOnly, name = n)),
            PropertyError::Type(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for PropertyError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::ObjectData;

    fn obj() -> NodeKind {
        NodeKind::GameObject(ObjectData::default())
    }

    fn tree_with_root() -> (SceneTree, NodeId) {
        let mut t = SceneTree::new();
        let root = t.create("Main", NodeKind::Node).unwrap();
        t.set_root(root).unwrap();
        (t, root)
    }

    #[test]
    fn id_bits_round_trip() {
        let id = NodeId {
            index: 7,
            generation: 3,
        };
        assert_eq!(NodeId::from_bits(id.to_bits()), id);
    }

    #[test]
    fn enter_order_is_post_order() {
        let (mut t, root) = tree_with_root();
        let a = t.create("A", obj()).unwrap();
        let a1 = t.create("A1", obj()).unwrap();
        let a2 = t.create("A2", obj()).unwrap();
        assert!(t.add_child(a, a1).unwrap().is_empty());
        t.add_child(a, a2).unwrap();
        assert_eq!(
            t.find_by_name("A1"),
            None,
            "detached nodes are not findable"
        );
        let entered = t.add_child(root, a).unwrap();
        assert_eq!(entered, vec![a1, a2, a]);
        assert_eq!(t.tree_order(), vec![root, a, a1, a2]);
        assert_eq!(t.find_by_name("A2"), Some(a2));
        assert_eq!(t.path_of(a2), "Main/A/A2");
        assert_eq!(t.get_at_path(root, "A/A2"), Some(a2));
        assert_eq!(t.get_at_path(root, "A/Nope"), None);
    }

    #[test]
    fn errors_on_bad_attach() {
        let (mut t, root) = tree_with_root();
        let a = t.create("A", obj()).unwrap();
        let b = t.create("B", obj()).unwrap();
        t.add_child(root, a).unwrap();
        t.add_child(a, b).unwrap();
        assert_eq!(t.add_child(root, b), Err(TreeError::HasParent(b)));
        t.detach(a).unwrap();
        assert_eq!(t.add_child(b, a), Err(TreeError::Cycle));
        assert_eq!(t.add_child(a, root), Err(TreeError::HasParent(root)));
    }

    #[test]
    fn shared_names_oldest_first() {
        let (mut t, root) = tree_with_root();
        let first = t.create("Enemy", obj()).unwrap();
        let second = t.create("Enemy", obj()).unwrap();
        // Attach the newer one first: the oldest still wins.
        t.add_child(root, second).unwrap();
        t.add_child(root, first).unwrap();
        assert_eq!(t.find_by_name("Enemy"), Some(first));
        assert_eq!(t.find_all_by_name("Enemy"), &[first, second]);
        t.destroy(first);
        assert_eq!(t.find_by_name("Enemy"), Some(second));
        t.rename(second, "Boss").unwrap();
        assert_eq!(t.find_by_name("Enemy"), None);
        assert_eq!(t.find_by_name("Boss"), Some(second));
        assert!(t.find_all_by_name("Enemy").is_empty());
    }

    #[test]
    fn deferred_destroy_and_generations() {
        let (mut t, root) = tree_with_root();
        let a = t.create("A", obj()).unwrap();
        let child = t.create("Child", obj()).unwrap();
        t.add_child(a, child).unwrap();
        t.add_child(root, a).unwrap();
        let snapshot = t.tree_order();
        assert!(t.destroy(a));
        assert!(!t.destroy(a), "second destroy is a no-op");
        // Iterating the snapshot is safe; destroyed nodes are skipped by is_alive.
        let alive: Vec<NodeId> = snapshot.into_iter().filter(|&n| t.is_alive(n)).collect();
        assert_eq!(alive, vec![root]);
        assert_eq!(t.status(child), NodeStatus::Destroyed);
        assert_eq!(t.find_by_name("Child"), None);
        assert_eq!(t.len(), 1);
        let freed = t.flush();
        assert_eq!(freed, vec![a, child]);
        assert_eq!(t.children(root).count(), 0);
        assert_eq!(t.status(a), NodeStatus::Destroyed);
        // The slot is reused with a new generation; the old id stays dead.
        let b = t.create("B", obj()).unwrap();
        assert_ne!(b, a);
        assert!(!t.is_alive(a));
        assert!(t.is_alive(b));
        assert_eq!(
            t.status(NodeId {
                index: 99,
                generation: 0
            }),
            NodeStatus::Invalid
        );
    }

    #[test]
    fn discard_frees_detached_nodes_only() {
        let (mut t, root) = tree_with_root();
        let queued = t.create("Queued", obj()).unwrap();
        t.add_child(root, queued).unwrap();
        t.destroy(queued);
        let a = t.create("A", obj()).unwrap();
        let b = t.create("B", obj()).unwrap();
        t.add_child(a, b).unwrap();
        assert_eq!(t.discard(b), Err(TreeError::HasParent(b)));
        assert_eq!(t.discard(root), Err(TreeError::HasParent(root)));
        assert_eq!(t.discard(a), Ok(vec![a, b]));
        assert!(!t.is_alive(a) && !t.is_alive(b));
        assert_eq!(t.len(), 1);
        // The node queued by `destroy` still waits for the flush.
        assert_eq!(t.flush(), vec![queued]);
    }

    #[test]
    fn free_run_destroys_scene_nodes() {
        let mut t = SceneTree::new();
        let run1 = t.begin_run();
        let root = t.create("Main", NodeKind::Node).unwrap();
        t.set_root(root).unwrap();
        let a = t.create("A", obj()).unwrap();
        t.add_child(root, a).unwrap();
        let loose = t.create("Loose", obj()).unwrap();
        let run2 = t.begin_run();
        let next = t.create("Next", NodeKind::Node).unwrap();
        let freed = t.free_run(run1);
        assert_eq!(freed.len(), 3);
        assert!(!t.is_alive(root) && !t.is_alive(a) && !t.is_alive(loose));
        assert!(t.is_alive(next));
        assert_eq!(t.get(next).unwrap().scene(), run2);
        assert_eq!(t.root(), None);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn properties_through_the_tree() {
        let r = ClassRegistry::builtin();
        let (mut t, root) = tree_with_root();
        let a = t.create("A", obj()).unwrap();
        t.add_child(root, a).unwrap();
        t.set_property(&r, a, "alpha", &DataValue::Int(250))
            .unwrap();
        assert_eq!(t.property(a, "alpha"), Some(PropValue::Float(100.0)));
        t.set_property(&r, a, "name", &DataValue::Str("B".into()))
            .unwrap();
        assert_eq!(t.find_by_name("B"), Some(a));
        assert_eq!(
            t.set_property(&r, a, "speed", &DataValue::Int(1)),
            Err(PropertyError::Unknown("speed".into()))
        );
        assert!(matches!(
            t.set_property(&r, a, "x", &DataValue::Bool(true)),
            Err(PropertyError::Type(_))
        ));
        let cams = t.find_by_class(&r, ClassRegistry::GAME_OBJECT);
        assert_eq!(cams, vec![a]);
    }
}
