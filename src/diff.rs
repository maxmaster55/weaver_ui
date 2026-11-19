//! Diffing: turn "here is the whole new UI" into the smallest patch.
//!
//! A model or a server often finds it easier to send a complete document
//! than a patch. [`Document::diff`] compares the current document with the
//! new one and returns a [`Patch`] that changes only what changed: a new
//! title becomes one `set_property`, a new row becomes one `insert_child`,
//! and a reordered list moves only the items that left their order. Nodes
//! are matched by id, so a renderer keeps their state and animates them
//! from where they were instead of redrawing everything.
//!
//! ```
//! use weaver_genui::{Document, Node, Op};
//!
//! let mut doc = Document::new(
//!     "todo",
//!     Node::new("list", "list")
//!         .child(Node::new("milk", "item").prop("title", "Milk"))
//!         .child(Node::new("eggs", "item").prop("title", "Eggs")),
//! );
//! let next = Document::new(
//!     "todo",
//!     Node::new("list", "list")
//!         .child(Node::new("eggs", "item").prop("title", "Eggs"))
//!         .child(Node::new("milk", "item").prop("title", "Oat milk")),
//! );
//!
//! let patch = doc.diff(&next);
//! assert_eq!(patch.operations.len(), 3); // move "eggs" (remove + insert), retitle "milk"
//! doc.apply(&patch)?;
//! assert_eq!(doc.root, next.root);
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use std::collections::{HashMap, HashSet};

use crate::{Document, Json, Node, Op, Patch};

impl Document {
    /// A patch that turns this document's tree into `target`'s.
    ///
    /// Applying it with [`apply`](Self::apply) leaves `self.root` equal to
    /// `target.root`, provided `target` is valid. The patch is written against
    /// this document's id and revision, whatever `target` says.
    pub fn diff(&self, target: &Document) -> Patch {
        let mut patch = self.patch(format!("diff-{}", self.revision));
        patch.operations = diff_nodes(&self.root, &target.root);
        patch
            .operations
            .extend(diff_state(&self.state, &target.state));
        patch
    }
}

/// `set_state` operations that turn the state `from` into `to`.
pub(crate) fn diff_state(from: &Json, to: &Json) -> Vec<Op> {
    to.as_obj()
        .unwrap_or(&[])
        .iter()
        .filter(|(name, value)| from.get(name) != Some(value))
        .map(|(name, value)| Op::SetState {
            name: name.clone(),
            value: value.clone(),
        })
        .collect()
}

/// Operations that turn the tree `from` into the tree `to`.
///
/// Removals come first, so a node that moves to another parent is removed
/// from its old place before it is inserted in the new one and ids never
/// clash. Then each kept node is updated top-down.
pub(crate) fn diff_nodes(from: &Node, to: &Node) -> Vec<Op> {
    if from.id != to.id || from.type_id != to.type_id {
        return vec![Op::ReplaceNode {
            node_id: from.id.clone(),
            node: to.clone(),
        }];
    }
    let mut removals = Vec::new();
    let mut updates = Vec::new();
    diff_kept(from, to, &mut removals, &mut updates);
    removals.extend(updates);
    removals
}

/// `from` and `to` share an id and a type. Push the removals of children
/// that leave and the operations that update everything else.
fn diff_kept(from: &Node, to: &Node, removals: &mut Vec<Op>, updates: &mut Vec<Op>) {
    diff_fields(from, to, updates);

    // A child stays in place when it keeps its id and type under this parent
    // and is part of the longest run of children that kept their order.
    let target: HashMap<&str, &Node> = to.children.iter().map(|c| (c.id.as_str(), c)).collect();
    let kept: Vec<usize> = from
        .children
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            target
                .get(c.id.as_str())
                .is_some_and(|t| t.type_id == c.type_id)
        })
        .map(|(i, _)| i)
        .collect();
    let old_index: HashMap<&str, usize> = kept
        .iter()
        .map(|&i| (from.children[i].id.as_str(), i))
        .collect();
    let in_target_order: Vec<usize> = to
        .children
        .iter()
        .filter_map(|c| old_index.get(c.id.as_str()).copied())
        .collect();
    let staying: HashSet<usize> = longest_increasing(&in_target_order).into_iter().collect();

    for (i, child) in from.children.iter().enumerate() {
        if !staying.contains(&i) {
            removals.push(Op::RemoveNode {
                node_id: child.id.clone(),
            });
        }
    }
    for (index, child) in to.children.iter().enumerate() {
        match old_index.get(child.id.as_str()) {
            Some(&old) if staying.contains(&old) => {
                diff_kept(&from.children[old], child, removals, updates);
            }
            _ => updates.push(Op::InsertChild {
                parent_id: to.id.clone(),
                index,
                node: child.clone(),
            }),
        }
    }
}

/// Update props, bindings and actions, one prop at a time where that is
/// enough and the whole section where it is not (a prop was removed or the
/// props were reordered).
fn diff_fields(from: &Node, to: &Node, ops: &mut Vec<Op>) {
    let set = |ops: &mut Vec<Op>, path: String, value: Json| {
        ops.push(Op::SetProperty {
            node_id: to.id.clone(),
            path,
            value,
        });
    };

    if from.props != to.props {
        match prop_changes(&from.props, &to.props) {
            Some(changes) => {
                for (key, value) in changes {
                    set(ops, format!("/props/{key}"), value.clone());
                }
            }
            None => set(ops, "/props".into(), to.props.clone()),
        }
    }
    if from.bind != to.bind {
        set(ops, "/bind".into(), to.bind.clone().unwrap_or(Json::Null));
    }
    if from.actions != to.actions {
        set(
            ops,
            "/actions".into(),
            to.actions.clone().unwrap_or(Json::Null),
        );
    }
    if from.emphasis != to.emphasis {
        set(
            ops,
            "/emphasis".into(),
            Json::Str(to.emphasis.as_str().into()),
        );
    }
}

/// The props that changed, when setting them one by one yields exactly
/// `to`: no prop was removed, kept props kept their order and new props
/// come last. `None` means "replace the whole object".
fn prop_changes<'a>(from: &Json, to: &'a Json) -> Option<Vec<(&'a str, &'a Json)>> {
    let (Json::Obj(old), Json::Obj(new)) = (from, to) else {
        return None;
    };
    // A key containing `/` cannot be addressed one by one.
    if new.iter().any(|(k, _)| k.contains('/') || k.is_empty()) || new.len() < old.len() {
        return None;
    }
    if old.iter().zip(new).any(|((a, _), (b, _))| a != b) {
        return None;
    }
    let changes: Vec<(&str, &Json)> = new
        .iter()
        .enumerate()
        .filter(|(i, (_, v))| old.get(*i).map(|(_, o)| o) != Some(v))
        .map(|(_, (k, v))| (k.as_str(), v))
        .collect();
    // Setting a key to `null` removes it, so a literal null needs the whole
    // object.
    if changes.iter().any(|(_, v)| **v == Json::Null) {
        return None;
    }
    Some(changes)
}

/// The values of the longest strictly increasing subsequence of `seq`
/// (patience sorting, O(n log n)).
fn longest_increasing(seq: &[usize]) -> Vec<usize> {
    // tails[k]: index into seq of the smallest tail of a run of length k+1.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; seq.len()];
    for (i, &value) in seq.iter().enumerate() {
        let at = tails.partition_point(|&t| seq[t] < value);
        prev[i] = at.checked_sub(1).map(|k| tails[k]);
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut cursor = tails.last().copied();
    while let Some(i) = cursor {
        out.push(seq[i]);
        cursor = prev[i];
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::longest_increasing;

    #[test]
    fn finds_the_longest_increasing_run() {
        assert_eq!(longest_increasing(&[]), Vec::<usize>::new());
        assert_eq!(longest_increasing(&[0, 1, 2]), [0, 1, 2]);
        assert_eq!(longest_increasing(&[2, 0, 1]), [0, 1]);
        assert_eq!(longest_increasing(&[1, 2, 0]), [1, 2]);
        assert_eq!(longest_increasing(&[3, 1, 4, 0, 5, 2, 6]).len(), 4);
    }
}
