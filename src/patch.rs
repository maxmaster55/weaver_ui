//! Patches: revisioned, atomic edits to a document.
//!
//! A patch names the document and the revision it was written against, and
//! carries a list of operations. [`Document::apply`](crate::Document::apply)
//! runs them on a clone and commits only if the result validates, so a
//! patch either fully applies or changes nothing.
//!
//! Build patches in code from the document:
//!
//! ```
//! use weaver_genui::{Document, Node};
//!
//! let mut doc = Document::new("todo", Node::new("list", "list"));
//! let patch = doc
//!     .patch("add-first")
//!     .append("list", Node::new("milk", "item").prop("title", "Buy milk"))
//!     .append("list", Node::new("bread", "item").prop("title", "Buy bread"));
//! doc.apply(patch)?;
//!
//! doc.apply(doc.patch("done").remove_node("milk"))?;
//! assert_eq!(doc.node("list").unwrap().children.len(), 1);
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! or parse them from JSON (the format an LLM or a server sends):
//!
//! ```
//! # use weaver_genui::Patch;
//! let patch = Patch::from_json(r#"{
//!   "document_id": "todo", "base_revision": 1, "transaction_id": "t1",
//!   "operations": [{"op": "set_property", "node_id": "milk",
//!                   "path": "/props/title", "value": "Buy oat milk"}]
//! }"#)?;
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use crate::document::parse_node;
use crate::json::{parse_json, write_json};
use crate::{Error, Json, Node, Result};

/// One operation of a patch.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Set one property of one node. `path` is `/props/<name>` (nested
    /// paths create intermediate objects), `/bind/<name>` or `/actions`.
    SetProperty {
        /// The node to change.
        node_id: String,
        /// Where to write.
        path: String,
        /// The new value.
        value: Json,
    },
    /// Insert a child at an index.
    InsertChild {
        /// The parent node.
        parent_id: String,
        /// Position among the parent's children; may equal the child count.
        index: usize,
        /// The new subtree.
        node: Node,
    },
    /// Add a child after the existing ones.
    AppendChild {
        /// The parent node.
        parent_id: String,
        /// The new subtree.
        node: Node,
    },
    /// Remove the child at an index.
    RemoveChild {
        /// The parent node.
        parent_id: String,
        /// Position of the child to remove.
        index: usize,
    },
    /// Remove a node, wherever it is. The root cannot be removed.
    RemoveNode {
        /// The node to remove.
        node_id: String,
    },
    /// Replace a node and its subtree.
    ReplaceNode {
        /// The node to replace.
        node_id: String,
        /// The new subtree.
        node: Node,
    },
    /// Insert a node next to a sibling, addressed by id rather than index.
    InsertNode {
        /// The parent node.
        parent_id: String,
        /// The new subtree.
        node: Node,
        /// Where among the parent's children.
        position: Position,
    },
    /// Move a node (with its subtree) under a parent. A node cannot move
    /// into its own subtree, and the root cannot move.
    MoveNode {
        /// The node to move.
        node_id: String,
        /// The new parent.
        parent_id: String,
        /// Where among the new parent's children.
        position: Position,
    },
    /// Set (or add) the document state value `name` (see
    /// [`logic`](crate::logic)).
    SetState {
        /// The state name.
        name: String,
        /// The new value.
        value: Json,
    },
}

/// Where [`Op::InsertNode`] and [`Op::MoveNode`] put a node among its
/// siblings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Position {
    /// After the last child.
    #[default]
    End,
    /// Just before the sibling with this id.
    Before(String),
    /// Just after the sibling with this id.
    After(String),
}

impl Position {
    /// The index to insert at among `parent`'s children.
    fn index_in(&self, parent: &Node) -> Result<usize> {
        let find = |id: &str| {
            parent
                .children
                .iter()
                .position(|c| c.id == id)
                .ok_or_else(|| Error::BadPatch(format!("{id:?} is not a child of {:?}", parent.id)))
        };
        match self {
            Position::End => Ok(parent.children.len()),
            Position::Before(id) => find(id),
            Position::After(id) => find(id).map(|i| i + 1),
        }
    }

    fn parse(value: &Json, op: &str) -> Result<Position> {
        let sibling = |key: &str| -> Result<Option<String>> {
            match value.get(key) {
                None | Some(Json::Null) => Ok(None),
                Some(Json::Str(id)) => Ok(Some(id.clone())),
                Some(_) => Err(Error::BadPatch(format!("{op}: {key:?} must be a string"))),
            }
        };
        match (sibling("before")?, sibling("after")?) {
            (Some(_), Some(_)) => Err(Error::BadPatch(format!(
                "{op}: give \"before\" or \"after\", not both"
            ))),
            (Some(id), None) => Ok(Position::Before(id)),
            (None, Some(id)) => Ok(Position::After(id)),
            (None, None) => Ok(Position::End),
        }
    }

    fn write(&self, json: Json) -> Json {
        match self {
            Position::End => json,
            Position::Before(id) => json.with("before", id),
            Position::After(id) => json.with("after", id),
        }
    }
}

fn missing_node(id: &str) -> Error {
    Error::BadPatch(format!("no node with id {id:?}"))
}

impl Op {
    pub(crate) fn apply_to(&self, root: &mut Node) -> Result<()> {
        match self {
            Op::SetState { .. } => Err(Error::BadPatch(
                "set_state applies to a document, not a node".into(),
            )),
            Op::SetProperty {
                node_id,
                path,
                value,
            } => {
                let node = root
                    .find_mut(node_id)
                    .ok_or_else(|| missing_node(node_id))?;
                set_node_property(node, path, value.clone())
            }
            Op::InsertChild {
                parent_id,
                index,
                node,
            } => {
                let parent = root
                    .find_mut(parent_id)
                    .ok_or_else(|| missing_node(parent_id))?;
                if *index > parent.children.len() {
                    return Err(Error::BadPatch(format!(
                        "cannot insert at index {index}: {parent_id:?} has {} children",
                        parent.children.len()
                    )));
                }
                parent.children.insert(*index, node.clone());
                Ok(())
            }
            Op::AppendChild { parent_id, node } => {
                let parent = root
                    .find_mut(parent_id)
                    .ok_or_else(|| missing_node(parent_id))?;
                parent.children.push(node.clone());
                Ok(())
            }
            Op::RemoveChild { parent_id, index } => {
                let parent = root
                    .find_mut(parent_id)
                    .ok_or_else(|| missing_node(parent_id))?;
                if *index >= parent.children.len() {
                    return Err(Error::BadPatch(format!(
                        "cannot remove index {index}: {parent_id:?} has {} children",
                        parent.children.len()
                    )));
                }
                parent.children.remove(*index);
                Ok(())
            }
            Op::RemoveNode { node_id } => {
                if root.id == *node_id {
                    return Err(Error::BadPatch("the root node cannot be removed".into()));
                }
                if remove_descendant(root, node_id) {
                    Ok(())
                } else {
                    Err(missing_node(node_id))
                }
            }
            Op::ReplaceNode { node_id, node } => {
                let slot = root
                    .find_mut(node_id)
                    .ok_or_else(|| missing_node(node_id))?;
                *slot = node.clone();
                Ok(())
            }
            Op::InsertNode {
                parent_id,
                node,
                position,
            } => {
                let parent = root
                    .find_mut(parent_id)
                    .ok_or_else(|| missing_node(parent_id))?;
                let index = position.index_in(parent)?;
                parent.children.insert(index, node.clone());
                Ok(())
            }
            Op::MoveNode {
                node_id,
                parent_id,
                position,
            } => {
                if root.id == *node_id {
                    return Err(Error::BadPatch("the root node cannot move".into()));
                }
                let moving = root.find(node_id).ok_or_else(|| missing_node(node_id))?;
                if moving.find(parent_id).is_some() {
                    return Err(Error::BadPatch(format!(
                        "cannot move {node_id:?} into its own subtree"
                    )));
                }
                if root.find(parent_id).is_none() {
                    return Err(missing_node(parent_id));
                }
                let moving = moving.clone();
                remove_descendant(root, node_id);
                let parent = root
                    .find_mut(parent_id)
                    .ok_or_else(|| missing_node(parent_id))?;
                let index = position.index_in(parent)?;
                parent.children.insert(index, moving);
                Ok(())
            }
        }
    }

    fn to_json(&self) -> Json {
        match self {
            Op::SetState { name, value } => Json::object()
                .with("op", "set_state")
                .with("name", name)
                .with("value", value.clone()),
            Op::SetProperty {
                node_id,
                path,
                value,
            } => Json::object()
                .with("op", "set_property")
                .with("node_id", node_id)
                .with("path", path)
                .with("value", value.clone()),
            Op::InsertChild {
                parent_id,
                index,
                node,
            } => Json::object()
                .with("op", "insert_child")
                .with("parent_id", parent_id)
                .with("index", *index)
                .with("node", node.to_json()),
            Op::AppendChild { parent_id, node } => Json::object()
                .with("op", "append_child")
                .with("parent_id", parent_id)
                .with("node", node.to_json()),
            Op::RemoveChild { parent_id, index } => Json::object()
                .with("op", "remove_child")
                .with("parent_id", parent_id)
                .with("index", *index),
            Op::RemoveNode { node_id } => Json::object()
                .with("op", "remove_node")
                .with("node_id", node_id),
            Op::ReplaceNode { node_id, node } => Json::object()
                .with("op", "replace_node")
                .with("node_id", node_id)
                .with("node", node.to_json()),
            Op::InsertNode {
                parent_id,
                node,
                position,
            } => position.write(
                Json::object()
                    .with("op", "insert_node")
                    .with("parent_id", parent_id)
                    .with("node", node.to_json()),
            ),
            Op::MoveNode {
                node_id,
                parent_id,
                position,
            } => position.write(
                Json::object()
                    .with("op", "move_node")
                    .with("node_id", node_id)
                    .with("parent_id", parent_id),
            ),
        }
    }
}

fn remove_descendant(node: &mut Node, id: &str) -> bool {
    if let Some(index) = node.children.iter().position(|c| c.id == id) {
        node.children.remove(index);
        return true;
    }
    node.children.iter_mut().any(|c| remove_descendant(c, id))
}

/// A revisioned list of operations against one document.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The document this patch is for.
    pub document_id: String,
    /// The revision this patch was composed against.
    pub base_revision: i64,
    /// The identity of this transaction, for logs and de-duplication.
    pub transaction_id: String,
    /// The operations, applied in order.
    pub operations: Vec<Op>,
}

impl Patch {
    /// An empty patch. Usually you call
    /// [`Document::patch`](crate::Document::patch) instead.
    pub fn new(
        document_id: impl Into<String>,
        base_revision: i64,
        transaction_id: impl Into<String>,
    ) -> Self {
        Patch {
            document_id: document_id.into(),
            base_revision,
            transaction_id: transaction_id.into(),
            operations: Vec::new(),
        }
    }

    /// Parse a patch from JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        parse_patch(json)
    }

    /// Compact JSON for sending or logging the patch.
    pub fn to_json(&self) -> String {
        let value = Json::object()
            .with("document_id", &self.document_id)
            .with("base_revision", self.base_revision)
            .with("transaction_id", &self.transaction_id)
            .with(
                "operations",
                Json::Arr(self.operations.iter().map(Op::to_json).collect()),
            );
        let mut out = String::new();
        write_json(&value, &mut out);
        out
    }

    /// Add any operation.
    pub fn op(mut self, op: Op) -> Self {
        self.operations.push(op);
        self
    }

    /// Set the literal prop `prop` of `node_id`.
    pub fn set(self, node_id: impl Into<String>, prop: &str, value: impl Into<Json>) -> Self {
        self.set_path(node_id, format!("/props/{prop}"), value)
    }

    /// Set a value by path, such as `/props/style/color` or `/bind/value`.
    pub fn set_path(
        self,
        node_id: impl Into<String>,
        path: impl Into<String>,
        value: impl Into<Json>,
    ) -> Self {
        self.op(Op::SetProperty {
            node_id: node_id.into(),
            path: path.into(),
            value: value.into(),
        })
    }

    /// Bind `prop` of `node_id` to the source `source_id`.
    pub fn bind(
        self,
        node_id: impl Into<String>,
        prop: &str,
        source_id: impl Into<String>,
    ) -> Self {
        self.set_path(node_id, format!("/bind/{prop}"), source_id.into())
    }

    /// Set the document state value `name` (see [`logic`](crate::logic)).
    pub fn set_state(self, name: impl Into<String>, value: impl Into<Json>) -> Self {
        self.op(Op::SetState {
            name: name.into(),
            value: value.into(),
        })
    }

    /// Insert `node` as child number `index` of `parent_id`.
    pub fn insert(self, parent_id: impl Into<String>, index: usize, node: Node) -> Self {
        self.op(Op::InsertChild {
            parent_id: parent_id.into(),
            index,
            node,
        })
    }

    /// Add `node` as the last child of `parent_id`.
    pub fn append(self, parent_id: impl Into<String>, node: Node) -> Self {
        self.op(Op::AppendChild {
            parent_id: parent_id.into(),
            node,
        })
    }

    /// Remove child number `index` of `parent_id`.
    pub fn remove(self, parent_id: impl Into<String>, index: usize) -> Self {
        self.op(Op::RemoveChild {
            parent_id: parent_id.into(),
            index,
        })
    }

    /// Remove the node `node_id` wherever it is.
    pub fn remove_node(self, node_id: impl Into<String>) -> Self {
        self.op(Op::RemoveNode {
            node_id: node_id.into(),
        })
    }

    /// Replace the node `node_id` (and its subtree) with `node`.
    pub fn replace(self, node_id: impl Into<String>, node: Node) -> Self {
        self.op(Op::ReplaceNode {
            node_id: node_id.into(),
            node,
        })
    }
}

/// Parse a patch from JSON. Same as [`Patch::from_json`].
pub fn parse_patch(json: &str) -> Result<Patch> {
    let value = parse_json(json)?;
    let document_id = value
        .get("document_id")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("document_id"))?
        .to_string();
    let base_revision = value
        .get("base_revision")
        .and_then(Json::as_i64)
        .ok_or(Error::Missing("base_revision"))?;
    let transaction_id = value
        .get("transaction_id")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("transaction_id"))?
        .to_string();
    let raw = value
        .get("operations")
        .and_then(Json::as_arr)
        .ok_or(Error::Missing("operations"))?;
    let operations = raw.iter().map(parse_op).collect::<Result<_>>()?;
    Ok(Patch {
        document_id,
        base_revision,
        transaction_id,
        operations,
    })
}

fn field<'a>(value: &'a Json, op: &str, key: &str) -> Result<&'a Json> {
    value
        .get(key)
        .ok_or_else(|| Error::BadPatch(format!("{op} has no {key:?}")))
}

fn str_field(value: &Json, op: &str, key: &str) -> Result<String> {
    field(value, op, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::BadPatch(format!("{op}: {key:?} must be a string")))
}

fn index_field(value: &Json, op: &str) -> Result<usize> {
    field(value, op, "index")?
        .as_i64()
        .map(|i| i.max(0) as usize)
        .ok_or_else(|| Error::BadPatch(format!("{op}: \"index\" must be a number")))
}

fn parse_op(value: &Json) -> Result<Op> {
    let kind = value
        .get("op")
        .and_then(Json::as_str)
        .ok_or_else(|| Error::BadPatch("an operation has no \"op\"".into()))?;
    Ok(match kind {
        "set_property" => Op::SetProperty {
            node_id: str_field(value, kind, "node_id")?,
            path: str_field(value, kind, "path")?,
            value: value.get("value").cloned().unwrap_or(Json::Null),
        },
        "insert_child" => Op::InsertChild {
            parent_id: str_field(value, kind, "parent_id")?,
            index: index_field(value, kind)?,
            node: parse_node(field(value, kind, "node")?, 1)?,
        },
        "append_child" => Op::AppendChild {
            parent_id: str_field(value, kind, "parent_id")?,
            node: parse_node(field(value, kind, "node")?, 1)?,
        },
        "remove_child" => Op::RemoveChild {
            parent_id: str_field(value, kind, "parent_id")?,
            index: index_field(value, kind)?,
        },
        "remove_node" => Op::RemoveNode {
            node_id: str_field(value, kind, "node_id")?,
        },
        "replace_node" => Op::ReplaceNode {
            node_id: str_field(value, kind, "node_id")?,
            node: parse_node(field(value, kind, "node")?, 1)?,
        },
        "insert_node" => Op::InsertNode {
            parent_id: str_field(value, kind, "parent_id")?,
            node: parse_node(field(value, kind, "node")?, 1)?,
            position: Position::parse(value, kind)?,
        },
        "set_state" => Op::SetState {
            name: str_field(value, kind, "name")?,
            value: value.get("value").cloned().unwrap_or(Json::Null),
        },
        "move_node" => Op::MoveNode {
            node_id: str_field(value, kind, "node_id")?,
            parent_id: str_field(value, kind, "parent_id")?,
            position: Position::parse(value, kind)?,
        },
        other => return Err(Error::BadPatch(format!("unknown operation {other:?}"))),
    })
}

/// Set one property of a node, addressed by a JSON-pointer-ish path.
///
/// `/props/title` sets the `title` prop. `/props/a/b` sets `a.b`, creating
/// intermediate objects. `/props`, `/bind` and `/actions` replace the whole
/// section; `null` clears `/bind` and `/actions`, and removes a key inside
/// `props` or `bind`. `/emphasis` sets the
/// node's emphasis (`null` resets it to normal). A path that does not start with a known section is
/// read as a path inside `props`.
pub fn set_node_property(node: &mut Node, path: &str, value: Json) -> Result<()> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Err(Error::BadPatch("a property path must not be empty".into()));
    }
    match segments[0] {
        "props" => {
            if segments.len() == 1 {
                node.props = value;
                return Ok(());
            }
            set_in_props(node, &segments[1..], value)
        }
        "bind" => {
            if segments.len() == 1 {
                // `null` clears the bindings, as it does when parsing a node.
                node.bind = (value != Json::Null).then_some(value);
                return Ok(());
            }
            let bind = node.bind.get_or_insert_with(|| Json::Obj(Vec::new()));
            match bind {
                Json::Obj(fields) => set_in_object(fields, &segments[1..], value),
                _ => Err(Error::BadPatch(
                    "\"bind\" is not an object, so it has no nested properties".into(),
                )),
            }
        }
        "emphasis" if segments.len() == 1 => {
            node.emphasis = match &value {
                Json::Null => crate::Emphasis::Normal,
                v => v.as_str().and_then(crate::Emphasis::parse).ok_or_else(|| {
                    Error::BadPatch("emphasis must be \"low\", \"normal\" or \"high\"".into())
                })?,
            };
            Ok(())
        }
        "actions" => {
            if segments.len() == 1 {
                node.actions = (value != Json::Null).then_some(value);
                return Ok(());
            }
            Err(Error::BadPatch(
                "a property path cannot point inside \"actions\"".into(),
            ))
        }
        _ => set_in_props(node, &segments, value),
    }
}

fn set_in_props(node: &mut Node, segments: &[&str], value: Json) -> Result<()> {
    if !matches!(node.props, Json::Obj(_)) {
        node.props = Json::Obj(Vec::new());
    }
    match &mut node.props {
        Json::Obj(fields) => set_in_object(fields, segments, value),
        _ => unreachable!("the props object was just ensured"),
    }
}

fn set_in_object(fields: &mut Vec<(String, Json)>, segments: &[&str], value: Json) -> Result<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(Error::BadPatch("a property path must not be empty".into()));
    };
    if rest.is_empty() {
        match fields.iter_mut().position(|(k, _)| k == first) {
            // `null` removes the key, so an optional prop can be cleared.
            Some(i) if value == Json::Null => {
                fields.remove(i);
            }
            Some(i) => fields[i].1 = value,
            None if value == Json::Null => {}
            None => fields.push((first.to_string(), value)),
        }
        return Ok(());
    }
    let index = match fields.iter().position(|(k, _)| k == first) {
        Some(i) => i,
        None => {
            fields.push((first.to_string(), Json::Obj(Vec::new())));
            fields.len() - 1
        }
    };
    if !matches!(fields[index].1, Json::Obj(_)) {
        fields[index].1 = Json::Obj(Vec::new());
    }
    match &mut fields[index].1 {
        Json::Obj(inner) => set_in_object(inner, rest, value),
        _ => unreachable!("the nested object was just ensured"),
    }
}
