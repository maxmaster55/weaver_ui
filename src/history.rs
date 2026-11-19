//! Undo and redo.
//!
//! [`History`] remembers earlier states of a document's tree. Wrap each
//! change in [`History::edit`] (a patch, a key press, a pointer press, any
//! closure) and [`undo`](History::undo) / [`redo`](History::redo) move
//! between them. Undoing is itself a patch from [`Document::diff`], so the
//! revision moves forward, other copies of the document can follow along,
//! and a renderer animates the step back like any other change.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new("d", Node::new("t", "header").prop("title", "Draft"));
//! let mut history = History::new();
//!
//! history.edit(&mut doc, |doc| doc.apply(doc.patch("rename").set("t", "title", "Final")))?;
//! assert_eq!(doc.node("t").unwrap().str_prop("title"), Some("Final"));
//!
//! history.undo(&mut doc)?;
//! assert_eq!(doc.node("t").unwrap().str_prop("title"), Some("Draft"));
//! history.redo(&mut doc)?;
//! assert_eq!(doc.node("t").unwrap().str_prop("title"), Some("Final"));
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! Edits that belong together, such as typing a word or holding an arrow on
//! a slider, can share one undo step with [`History::edit_grouped`].

use std::collections::VecDeque;

use crate::{Document, Json, Node, Patch, Result};

/// A tree and the document state that go with one undo step.
type Snapshot = (Node, Json);

/// How many steps a [`History`] keeps unless told otherwise.
pub const DEFAULT_HISTORY_LIMIT: usize = 100;

/// Undo and redo stacks for one document: wrap changes in [`edit`](Self::edit),
/// then [`undo`](Self::undo) and [`redo`](Self::redo).
#[derive(Clone, Debug)]
pub struct History {
    /// Trees before each edit, oldest first.
    undo: VecDeque<Snapshot>,
    /// Trees undone, most recent last.
    redo: Vec<Snapshot>,
    limit: usize,
    /// The group of the last recorded edit, while further edits of that
    /// group should join it.
    open_group: Option<String>,
}

impl Default for History {
    fn default() -> Self {
        History::new()
    }
}

impl History {
    /// An empty history keeping up to [`DEFAULT_HISTORY_LIMIT`] steps.
    pub fn new() -> Self {
        History::with_limit(DEFAULT_HISTORY_LIMIT)
    }

    /// An empty history keeping up to `limit` steps (at least one).
    pub fn with_limit(limit: usize) -> Self {
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            open_group: None,
        }
    }

    /// Run `change` on `doc` and remember the state before it as one undo
    /// step. A change that leaves the tree as it was (or fails without
    /// touching it) records nothing. Whatever `change` returns is returned.
    pub fn edit<R>(&mut self, doc: &mut Document, change: impl FnOnce(&mut Document) -> R) -> R {
        self.edit_with(doc, None, change)
    }

    /// Like [`edit`](Self::edit), but consecutive edits with the same
    /// `group` (for example a node id while the user types into it) undo
    /// together as one step.
    pub fn edit_grouped<R>(
        &mut self,
        doc: &mut Document,
        group: &str,
        change: impl FnOnce(&mut Document) -> R,
    ) -> R {
        self.edit_with(doc, Some(group), change)
    }

    fn edit_with<R>(
        &mut self,
        doc: &mut Document,
        group: Option<&str>,
        change: impl FnOnce(&mut Document) -> R,
    ) -> R {
        let before = (doc.root.clone(), doc.state.clone());
        let out = change(doc);
        if (&doc.root, &doc.state) != (&before.0, &before.1) {
            self.redo.clear();
            let joins = group.is_some() && self.open_group.as_deref() == group;
            if !joins {
                self.undo.push_back(before);
                if self.undo.len() > self.limit {
                    self.undo.pop_front();
                }
            }
            self.open_group = group.map(str::to_owned);
        }
        out
    }

    /// Apply `patch` to `doc` as one undo step.
    pub fn apply(
        &mut self,
        doc: &mut Document,
        patch: impl std::borrow::Borrow<Patch>,
    ) -> Result<()> {
        self.edit(doc, |doc| doc.apply(patch))
    }

    /// Step back. Returns the patch that was applied, or `None` when there
    /// is nothing to undo.
    pub fn undo(&mut self, doc: &mut Document) -> Result<Option<Patch>> {
        let Some(root) = self.undo.pop_back() else {
            return Ok(None);
        };
        self.open_group = None;
        match restore(doc, &root, "undo") {
            Ok((patch, replaced)) => {
                self.redo.push(replaced);
                Ok(Some(patch))
            }
            Err(e) => {
                self.undo.push_back(root);
                Err(e)
            }
        }
    }

    /// Step forward again after an undo. Returns the patch that was
    /// applied, or `None` when there is nothing to redo. Any new edit clears
    /// the redo steps.
    pub fn redo(&mut self, doc: &mut Document) -> Result<Option<Patch>> {
        let Some(root) = self.redo.pop() else {
            return Ok(None);
        };
        self.open_group = None;
        match restore(doc, &root, "redo") {
            Ok((patch, replaced)) => {
                self.undo.push_back(replaced);
                Ok(Some(patch))
            }
            Err(e) => {
                self.redo.push(root);
                Err(e)
            }
        }
    }

    /// Whether [`undo`](Self::undo) would do something.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`redo`](Self::redo) would do something.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Forget every step, for example after loading a new document.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open_group = None;
    }
}

/// Bring `doc` back to the tree `root` with one patch. Returns the patch and
/// the tree it replaced.
fn restore(doc: &mut Document, snapshot: &Snapshot, name: &str) -> Result<(Patch, Snapshot)> {
    let current = (doc.root.clone(), doc.state.clone());
    let mut patch = doc.patch(format!("{name}-{}", doc.revision));
    patch.operations = crate::diff::diff_nodes(&doc.root, &snapshot.0);
    patch
        .operations
        .extend(crate::diff::diff_state(&doc.state, &snapshot.1));
    doc.apply(&patch)?;
    Ok((patch, current))
}
