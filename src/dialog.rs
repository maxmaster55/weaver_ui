//! Dialogs: modal windows over the page.
//!
//! A `dialog` node is a container with a `title`, written anywhere in the
//! tree and hidden until it is opened. A button opens it with
//! [`Action::open_dialog`](crate::Action::open_dialog) (`open_dialog` in
//! JSON) and a button inside closes it with `close_dialog`. While a dialog
//! is open it is modal: only its controls take the keyboard and the
//! pointer, Escape closes it, and pressing the dimmed page around it closes
//! it too. The renderer fades the page and springs the dialog in.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new(
//!     "d",
//!     Node::new("page", "page")
//!         .child(Node::new("about", "button").prop("label", "About").on_press(Action::open_dialog("info")))
//!         .child(
//!             Node::new("info", "dialog")
//!                 .prop("title", "About")
//!                 .child(Node::new("ok", "button").prop("label", "OK").on_press(Action::CloseDialog)),
//!         ),
//! );
//! assert_eq!(doc.focus_order(), ["about"]); // the closed dialog is hidden
//! doc.press("about")?;
//! assert_eq!(doc.open_dialog().map(|d| d.id.as_str()), Some("info"));
//! assert_eq!(doc.focus_order(), ["ok"]); // and now it is modal
//! doc.press("ok")?;
//! assert!(doc.open_dialog().is_none());
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use crate::{Activation, Document, Error, Json, Kind, Node, Result};

/// Whether `node` is a dialog that is open.
pub(crate) fn is_open(doc: &Document, node: &Node) -> bool {
    doc.kind_of(node) == Kind::Dialog && node.get("open").and_then(Json::as_bool) == Some(true)
}

/// Ids of every node inside a closed dialog (and the closed dialogs).
// Used by the animated scene, which needs both `svg` and `motion`.
#[cfg_attr(not(all(feature = "svg", feature = "motion")), allow(dead_code))]
pub(crate) fn hidden_ids(doc: &Document) -> std::collections::HashSet<String> {
    fn walk(
        doc: &Document,
        node: &Node,
        hidden: bool,
        out: &mut std::collections::HashSet<String>,
    ) {
        let hidden = hidden || (doc.kind_of(node) == Kind::Dialog && !is_open(doc, node));
        if hidden {
            out.insert(node.id.clone());
        }
        for child in &node.children {
            walk(doc, child, hidden, out);
        }
    }
    let mut out = std::collections::HashSet::new();
    walk(doc, &doc.root, false, &mut out);
    out
}

impl Document {
    /// The dialog on top: the last open dialog in tree order.
    pub fn open_dialog(&self) -> Option<&Node> {
        self.nodes().filter(|n| is_open(self, n)).last()
    }

    /// Open or close the dialog `id`, as its buttons do.
    pub fn show_dialog(&mut self, id: &str, open: bool) -> Result<Activation> {
        let node = self
            .node(id)
            .ok_or_else(|| Error::BadPatch(format!("no dialog {id:?}")))?;
        if self.kind_of(node) != Kind::Dialog {
            return Err(Error::BadPatch(format!("{id:?} is not a dialog")));
        }
        if is_open(self, node) == open {
            return Ok(Activation::None);
        }
        self.set_local_property(id, "open", Json::Bool(open))?;
        Ok(Activation::Changed)
    }

    /// The id of the innermost dialog that contains node `id`.
    pub fn dialog_of(&self, id: &str) -> Option<&str> {
        fn walk<'a>(
            doc: &Document,
            node: &'a Node,
            id: &str,
            dialog: Option<&'a str>,
        ) -> Option<Option<&'a str>> {
            let dialog = if doc.kind_of(node) == Kind::Dialog {
                Some(node.id.as_str())
            } else {
                dialog
            };
            if node.id == id {
                return Some(dialog);
            }
            node.children.iter().find_map(|c| walk(doc, c, id, dialog))
        }
        walk(self, &self.root, id, None).flatten()
    }

    /// Whether node `id` can be seen and used now: it is not inside a
    /// closed dialog, and when a dialog is open it is inside that dialog.
    pub fn is_reachable(&self, id: &str) -> bool {
        let top = self.open_dialog().map(|d| d.id.as_str());
        let mut inside_top = top.is_none();
        // Every dialog around the node must be open.
        for dialog in &self.dialog_chain(id) {
            let open = self.node(dialog).is_some_and(|d| is_open(self, d));
            if !open {
                return false;
            }
            if Some(dialog.as_str()) == top {
                inside_top = true;
            }
        }
        inside_top
    }

    /// The ids of the dialogs around `id`, outermost first (including `id`
    /// itself when it is a dialog).
    fn dialog_chain(&self, id: &str) -> Vec<String> {
        fn walk(doc: &Document, node: &Node, id: &str, chain: &mut Vec<String>) -> bool {
            let dialog = doc.kind_of(node) == Kind::Dialog;
            if dialog {
                chain.push(node.id.clone());
            }
            if node.id == id || node.children.iter().any(|c| walk(doc, c, id, chain)) {
                return true;
            }
            if dialog {
                chain.pop();
            }
            false
        }
        let mut chain = Vec::new();
        walk(self, &self.root, id, &mut chain);
        chain
    }
}
