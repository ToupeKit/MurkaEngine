//! Groups of objects (`docs/m16.md` §6): a named set of objects of the running scene, made
//! with `create.Group("Menu", PlayButton, Title)`. A group is not a node: it is not drawn,
//! has no position of its own and an object may be in several groups. Its members are
//! rules: a name (every object with that name, also ones made or renamed later) or one
//! object. The script side lives in `script/group.rs`.

use crate::tree::{NodeId, SceneTree};

/// One member rule of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Every object with this name, oldest first (live).
    Name(String),
    /// One object.
    Object(NodeId),
}

/// A group of the running scene.
#[derive(Clone, Debug)]
pub struct Group {
    /// Unique for the game run, so a script value of a replaced or removed group does not
    /// reach a new group of the same name.
    pub id: u64,
    pub name: String,
    pub rules: Vec<Rule>,
    /// Objects that `remove(obj)` took out although a name rule names them.
    pub excluded: Vec<NodeId>,
}

impl Group {
    /// The current members in order (rules in the order given, a name's objects oldest
    /// first), each once; destroyed objects are left out.
    pub fn members(&self, tree: &SceneTree) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = Vec::new();
        for rule in &self.rules {
            let found: Vec<NodeId> = match rule {
                Rule::Name(n) => tree.find_all_by_name(n).to_vec(),
                Rule::Object(id) if tree.is_alive(*id) => vec![*id],
                Rule::Object(_) => Vec::new(),
            };
            for id in found {
                if !self.excluded.contains(&id) && !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Is `id` a member now? (Cheaper than [`Group::members`] for one object.)
    pub fn contains(&self, tree: &SceneTree, id: NodeId) -> bool {
        let Some(node) = tree.get(id) else {
            return false;
        };
        !self.excluded.contains(&id)
            && self.rules.iter().any(|r| match r {
                Rule::Name(n) => node.name() == n,
                Rule::Object(o) => *o == id,
            })
    }

    /// Adds a rule (a rule given twice is kept once); an object added again comes back
    /// even when `remove(obj)` took it out of a name rule.
    pub fn add(&mut self, rule: Rule) {
        if let Rule::Object(id) = &rule {
            self.excluded.retain(|e| e != id);
        }
        if !self.rules.contains(&rule) {
            self.rules.push(rule);
        }
    }

    /// `remove("Coin")` drops the name rule; `remove(obj)` drops the object and stops the
    /// name rules from taking it.
    pub fn remove(&mut self, rule: &Rule) {
        self.rules.retain(|r| r != rule);
        if let Rule::Object(id) = rule {
            if !self.excluded.contains(id) {
                self.excluded.push(*id);
            }
        }
    }

    /// Forgets destroyed objects (they left the group when they were destroyed).
    fn prune(&mut self, tree: &SceneTree) {
        self.rules
            .retain(|r| !matches!(r, Rule::Object(id) if !tree.is_alive(*id)));
        self.excluded.retain(|id| tree.is_alive(*id));
    }
}

/// The groups of the running scene, by name. They end with the scene.
#[derive(Debug, Default)]
pub struct Groups {
    list: Vec<Group>,
    next_id: u64,
    /// Names of groups that were replaced or removed, by id (for messages about a group
    /// value that no longer exists).
    gone: Vec<(u64, String)>,
}

/// Remembered names of removed groups; older ones are forgotten (messages only).
const MAX_GONE: usize = 256;

impl Groups {
    /// A new scene starts: every group ends.
    pub fn clear(&mut self) {
        let ended: Vec<Group> = std::mem::take(&mut self.list);
        for g in ended {
            self.forget(g);
        }
    }

    fn forget(&mut self, g: Group) {
        if self.gone.len() >= MAX_GONE {
            self.gone.remove(0);
        }
        self.gone.push((g.id, g.name));
    }

    /// Makes the group `name` with these rules; a group of that name is replaced (its
    /// objects are not touched). Returns the new group's id.
    pub fn create(&mut self, name: &str, rules: Vec<Rule>) -> u64 {
        if let Some(i) = self.list.iter().position(|g| g.name == name) {
            let old = self.list.remove(i);
            self.forget(old);
        }
        self.next_id += 1;
        let mut group = Group {
            id: self.next_id,
            name: name.to_owned(),
            rules: Vec::new(),
            excluded: Vec::new(),
        };
        for rule in rules {
            group.add(rule);
        }
        self.list.push(group);
        self.next_id
    }

    /// Removes the group `id` (`destroy.group`).
    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.list.iter().position(|g| g.id == id) {
            let old = self.list.remove(i);
            self.forget(old);
        }
    }

    pub fn get(&self, id: u64) -> Option<&Group> {
        self.list.iter().find(|g| g.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Group> {
        self.list.iter_mut().find(|g| g.id == id)
    }

    pub fn by_name(&self, name: &str) -> Option<&Group> {
        self.list.iter().find(|g| g.name == name)
    }

    /// The name of group `id`, also of one that no longer exists (for messages).
    pub fn name_of(&self, id: u64) -> Option<&str> {
        self.get(id).map(|g| g.name.as_str()).or_else(|| {
            self.gone
                .iter()
                .rev()
                .find(|(i, _)| *i == id)
                .map(|(_, n)| n.as_str())
        })
    }

    /// The names of the groups (for "did you mean" hints).
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.list.iter().map(|g| g.name.as_str())
    }

    /// Does an event filter or `isTouching` name match object `id`: its own name is the
    /// filter, or it is a member of the group with that name (`docs/m16.md` §6.6)?
    pub fn name_matches(&self, tree: &SceneTree, id: NodeId, filter: &str) -> bool {
        let Some(node) = tree.get(id) else {
            return false;
        };
        node.name() == filter || self.by_name(filter).is_some_and(|g| g.contains(tree, id))
    }

    /// The names of every group that has object `id` as a member.
    pub fn groups_of<'a>(
        &'a self,
        tree: &'a SceneTree,
        id: NodeId,
    ) -> impl Iterator<Item = &'a str> + 'a {
        self.list
            .iter()
            .filter(move |g| g.contains(tree, id))
            .map(|g| g.name.as_str())
    }

    /// Forgets destroyed objects of every group (after the tree freed nodes, so a reused
    /// slot never looks like an old member).
    pub fn prune(&mut self, tree: &SceneTree) {
        for g in &mut self.list {
            g.prune(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::NodeKind;

    fn tree_with(names: &[&str]) -> (SceneTree, Vec<NodeId>) {
        let mut t = SceneTree::new();
        let root = t.create("Root", NodeKind::Node).unwrap();
        t.set_root(root).unwrap();
        let ids = names
            .iter()
            .map(|n| {
                let id = t.create(*n, NodeKind::Node).unwrap();
                t.add_child(root, id).unwrap();
                id
            })
            .collect();
        (t, ids)
    }

    #[test]
    fn members_follow_rules_in_order_without_duplicates() {
        let (t, ids) = tree_with(&["A", "Coin", "B", "Coin"]);
        let mut g = Groups::default();
        let id = g.create(
            "G",
            vec![
                Rule::Object(ids[2]),
                Rule::Name("Coin".into()),
                Rule::Object(ids[1]),
            ],
        );
        assert_eq!(g.get(id).unwrap().members(&t), vec![ids[2], ids[1], ids[3]]);
    }

    #[test]
    fn remove_object_excludes_it_from_name_rules() {
        let (t, ids) = tree_with(&["Coin", "Coin"]);
        let mut g = Groups::default();
        let id = g.create("G", vec![Rule::Name("Coin".into())]);
        g.get_mut(id).unwrap().remove(&Rule::Object(ids[0]));
        assert_eq!(g.get(id).unwrap().members(&t), vec![ids[1]]);
        assert!(!g.name_matches(&t, ids[0], "G"));
        assert!(g.name_matches(&t, ids[1], "G"));
        g.get_mut(id).unwrap().add(Rule::Object(ids[0]));
        // Back in: the name rule takes it again, oldest first.
        assert_eq!(g.get(id).unwrap().members(&t), vec![ids[0], ids[1]]);
    }

    #[test]
    fn destroyed_objects_leave_at_once() {
        let (mut t, ids) = tree_with(&["A", "B"]);
        let mut g = Groups::default();
        let id = g.create("G", vec![Rule::Object(ids[0]), Rule::Name("B".into())]);
        t.destroy(ids[0]);
        t.destroy(ids[1]);
        assert!(g.get(id).unwrap().members(&t).is_empty());
        g.prune(&t);
        assert_eq!(g.get(id).unwrap().rules, vec![Rule::Name("B".into())]);
    }

    #[test]
    fn create_replaces_and_clear_ends_groups() {
        let mut g = Groups::default();
        let first = g.create("Menu", Vec::new());
        let second = g.create("Menu", Vec::new());
        assert_ne!(first, second);
        assert!(g.get(first).is_none());
        assert_eq!(g.name_of(first), Some("Menu"));
        g.clear();
        assert!(g.by_name("Menu").is_none());
        assert_eq!(g.name_of(second), Some("Menu"));
    }
}
