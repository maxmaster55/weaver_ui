//! Lay out a document with [weaver-layout](https://github.com/maxmaster55/weaver-layout)
//! (the `layout` feature).
//!
//! Every node becomes a box. Containers flow their children (`row` is a
//! row, everything else is a column, and any container with a `columns`
//! prop is a grid), leaves get a sensible default size for their kind, and
//! these props override the defaults on any node:
//!
//! | Prop | Example | Meaning |
//! | --- | --- | --- |
//! | `width`, `height` | `240`, `"50%"` | Fixed or relative size |
//! | `grow` | `1` | Share of leftover space |
//! | `gap`, `padding` | `12` | Space between and inside |
//! | `align` | `"center"` | `start`, `center`, `end`, `stretch` |
//! | `justify` | `"space_between"` | `start`, `center`, `end`, `space_between`, `space_around`, `space_evenly` |
//! | `columns` | `3` | Make a container a grid |
//! | `span` | `2` | Grid columns this child spans |
//!
//! ```
//! use weaver_genui::{Document, Node};
//!
//! let doc = Document::new(
//!     "d",
//!     Node::new("page", "page")
//!         .child(Node::new("title", "header").prop("title", "Hello"))
//!         .child(Node::new("stats", "row")
//!             .child(Node::new("a", "value").prop("label", "A"))
//!             .child(Node::new("b", "value").prop("label", "B"))),
//! );
//! let layout = doc.layout(800.0, 600.0);
//! let (a, b) = (layout["a"], layout["b"]);
//! assert_eq!(a.width, b.width); // row children share the width
//! assert!(b.x > a.x);
//! ```

use std::collections::BTreeMap;

use weaver_layout::{Align, Insets, Justify, LayoutTree, Length, NodeId, Style};
pub use weaver_layout::{Rect, Size};

use crate::{Activation, Document, HitRegion, Json, Kind, Node, Result};

/// Node rectangles by node id.
pub type DocumentLayout = BTreeMap<String, Rect>;

impl Document {
    /// Lay the document out in a `width × height` area.
    ///
    /// Dialogs are laid out on their own, centred over the page, whether
    /// they are open or not (so they can animate out where they were).
    pub fn layout(&self, width: f64, height: f64) -> DocumentLayout {
        // Formulas first: hidden nodes take no space.
        if self.has_formulas() {
            return self.resolved().layout(width, height);
        }
        let mut tree = LayoutTree::new();
        let mut ids = Vec::new();
        let root = build(self, &self.root, &mut tree, &mut ids, None);
        let computed = tree.compute(root, Size::new(width, height));
        let mut out: DocumentLayout = ids
            .into_iter()
            .map(|(id, node)| (id, computed[node]))
            .collect();
        for dialog in self.nodes().filter(|n| self.kind_of(n) == Kind::Dialog) {
            out.extend(layout_dialog(self, dialog, width, height));
        }
        out
    }
}

impl Document {
    /// The innermost node whose rectangle contains `(x, y)`.
    pub fn node_at(&self, layout: &DocumentLayout, x: f64, y: f64) -> Option<&Node> {
        self.path_at(layout, x, y).pop()
    }

    /// Press whatever control is under `(x, y)`, as a click or tap would:
    /// buttons return their command, toggles flip, and tabs, choices,
    /// steppers and sliders pick the value under the point.
    ///
    /// ```
    /// use weaver_genui::prelude::*;
    ///
    /// let mut doc = Document::new(
    ///     "d",
    ///     Node::new("page", "page").child(Node::new("wifi", "toggle").prop("value", false)),
    /// );
    /// let layout = doc.layout(300.0, 200.0);
    /// let r = layout["wifi"];
    /// doc.press_at(&layout, r.x + 5.0, r.y + 5.0)?;
    /// assert_eq!(doc.node("wifi").unwrap().get("value"), Some(&Json::Bool(true)));
    /// # Ok::<(), weaver_genui::Error>(())
    /// ```
    pub fn press_at(&mut self, layout: &DocumentLayout, x: f64, y: f64) -> Result<Activation> {
        // Pressing the dimmed page around an open dialog closes it.
        if let Some(dialog) = self.open_dialog() {
            if !layout.get(&dialog.id).is_some_and(|r| contains(r, x, y)) {
                let id = dialog.id.clone();
                return self.show_dialog(&id, false);
            }
        }
        let target = self
            .path_at(layout, x, y)
            .into_iter()
            .rev()
            .find(|node| is_interactive(self, node))
            .map(|node| node.id.clone());
        let Some(id) = target else {
            return Ok(Activation::None);
        };
        let r = layout[&id];
        if let Some(node) = self.node(&id).filter(|n| self.kind_of(n) == Kind::Table) {
            // Only the header row sorts; pressing a data row does nothing.
            let columns = crate::table::columns(node);
            if y > r.y + crate::table::HEADER_HEIGHT || columns.is_empty() {
                return Ok(Activation::None);
            }
            let at = (((x - r.x) / r.width.max(1.0)) * columns.len() as f64) as usize;
            let column = columns[at.min(columns.len() - 1)].to_owned();
            return self.sort_table(&id, &column);
        }
        let region = HitRegion {
            node_id: id.clone(),
            type_id: self
                .node(&id)
                .map(|n| n.type_id.clone())
                .unwrap_or_default(),
            x: r.x.round() as i32,
            y: r.y.round() as i32,
            width: r.width.round() as i32,
            height: r.height.round() as i32,
        };
        self.activate(&id, x.round() as i32, &region)
    }

    fn path_at(&self, layout: &DocumentLayout, x: f64, y: f64) -> Vec<&Node> {
        let mut path = Vec::new();
        // An open dialog is modal: only it can be hit.
        let mut current = Some(self.open_dialog().unwrap_or(&self.root));
        while let Some(node) = current {
            if !layout.get(&node.id).is_some_and(|r| contains(r, x, y)) {
                break;
            }
            path.push(node);
            current = node
                .children
                .iter()
                .rev()
                .filter(|c| self.kind_of(c) != Kind::Dialog)
                .find(|c| layout.get(&c.id).is_some_and(|r| contains(r, x, y)));
        }
        path
    }
}

/// Space a dialog keeps from the edges of the page.
const DIALOG_MARGIN: f64 = 24.0;
/// Room above a dialog's content for its title.
pub(crate) const DIALOG_TITLE: f64 = 44.0;

/// Rectangles for a dialog and its content, centred in `width × height`.
fn layout_dialog(doc: &Document, dialog: &Node, width: f64, height: f64) -> DocumentLayout {
    let mut tree = LayoutTree::new();
    let mut ids = Vec::new();
    let root = build(doc, dialog, &mut tree, &mut ids, None);
    let room = Size::new(
        (width - 2.0 * DIALOG_MARGIN).max(0.0),
        (height - 2.0 * DIALOG_MARGIN).max(0.0),
    );
    let w = dialog
        .num_prop("width")
        .unwrap_or(420.0)
        .clamp(0.0, room.width);
    let natural = tree.measure(root, Size::new(w, room.height));
    let h = natural.height.min(room.height);
    let computed = tree.compute(root, Size::new(w, h));
    let (x0, y0) = ((width - w) / 2.0, (height - h) / 2.0);
    ids.into_iter()
        .map(|(id, node)| {
            let r = computed[node];
            (id, Rect::new(r.x + x0, r.y + y0, r.width, r.height))
        })
        .collect()
}

/// Layout props: changing only these moves a node but does not change what
/// it shows.
const LAYOUT_PROPS: [&str; 9] = [
    "width", "height", "grow", "gap", "padding", "align", "justify", "columns", "span",
];

/// Whether `before` and `after` differ only in layout props.
pub(crate) fn is_layout_only(before: &Node, after: &Node) -> bool {
    let shown = |n: &Node| -> Vec<(String, Json)> {
        n.props
            .as_obj()
            .unwrap_or(&[])
            .iter()
            .filter(|(k, _)| !LAYOUT_PROPS.contains(&k.as_str()))
            .cloned()
            .collect()
    };
    before.emphasis == after.emphasis && shown(before) == shown(after)
}

fn contains(r: &Rect, x: f64, y: f64) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height
}

fn is_interactive(doc: &Document, node: &Node) -> bool {
    node.actions.is_some() || doc.kind_of(node).is_interactive()
}

fn build(
    doc: &Document,
    node: &Node,
    tree: &mut LayoutTree,
    ids: &mut Vec<(String, NodeId)>,
    parent: Option<Kind>,
) -> NodeId {
    let kind = doc.kind_of(node);
    let style = style_for(node, kind, parent);
    // Dialogs float over the page and are laid out on their own.
    let children: Vec<NodeId> = node
        .children
        .iter()
        .filter(|child| doc.kind_of(child) != Kind::Dialog)
        .map(|child| build(doc, child, tree, ids, Some(kind)))
        .collect();
    let id = tree.node(style, children);
    ids.push((node.id.clone(), id));
    id
}

/// Rough text width for layout: average glyph width is about 0.56 em.
pub(crate) fn text_width(text: &str, size: f64) -> f64 {
    text.chars().count() as f64 * size * 0.56
}

/// Width of a status chip with its label at `size`: dot, label in bold
/// caps (about 0.72 em a glyph, wider than running text), and padding.
pub(crate) fn chip_width(label: &str, size: f64) -> f64 {
    (label.chars().count() as f64 * size * 0.72).max(40.0) + 32.0
}

fn str_prop<'a>(node: &'a Node, key: &str) -> &'a str {
    node.str_prop(key).unwrap_or("")
}

/// The default style of a node, before its props override it.
pub fn default_style(node: &Node, kind: Kind) -> Style {
    let label_w = |key: &str, size: f64| text_width(str_prop(node, key), size);
    match kind {
        Kind::Page => Style::column().padding(24.0).gap(16.0),
        Kind::Column => Style::column().gap(12.0),
        Kind::Row => Style::row().gap(12.0),
        Kind::Panel if !str_prop(node, "title").is_empty() => Style::column()
            .padding(Insets {
                top: 42.0,
                ..Insets::all(16.0)
            })
            .gap(10.0),
        Kind::Panel => Style::column().padding(16.0).gap(10.0),
        Kind::Dialog => Style::column()
            .padding(Insets {
                top: DIALOG_TITLE + 8.0,
                ..Insets::all(20.0)
            })
            .gap(12.0),
        Kind::List => Style::column(),
        Kind::ActionGroup | Kind::QuickActions => Style::row().gap(8.0),
        Kind::Header => Style::new().content(label_w("title", 22.0), 40.0),
        Kind::Text => Style::new().content(label_w("content", 14.0), 20.0),
        Kind::Value => Style::new().content(label_w("label", 12.0).max(80.0), 72.0),
        Kind::Status | Kind::SourceBadge => {
            Style::new().content(chip_width(str_prop(node, "label"), 12.0), 24.0)
        }
        Kind::Divider => Style::new().height(1.0),
        Kind::Input => Style::new().content(240.0, 62.0),
        Kind::Table => {
            // An empty table keeps one row of room for its "No rows" line.
            let rows = crate::table::rows(node).len().max(1) as f64;
            let columns = crate::table::columns(node).len().max(1) as f64;
            Style::new().content(
                (columns * 96.0).max(320.0),
                crate::table::HEADER_HEIGHT + rows * crate::table::ROW_HEIGHT,
            )
        }
        Kind::Icon => {
            let size = node.num_prop("size").unwrap_or(24.0);
            Style::new().size(size, size).align_self(Align::Start)
        }
        Kind::Meter => Style::new().content(160.0, 40.0),
        Kind::Progress => Style::new().content(160.0, 28.0),
        Kind::Sparkline => Style::new().content(160.0, 48.0),
        Kind::Chart => Style::new().content(320.0, 200.0),
        Kind::ArcMeter => Style::new().content(140.0, 140.0),
        Kind::Action => Style::new()
            .content(
                text_width(crate::interact::button_label(node), 14.0) * 1.2
                    + 40.0
                    + if node.get("icon").is_some() {
                        26.0
                    } else {
                        0.0
                    },
                40.0,
            )
            .align_self(Align::Start),
        Kind::RowItem => Style::row()
            .content(200.0, 52.0)
            .padding(Insets::symmetric(8.0, 12.0)),
        Kind::Tabs | Kind::Choice | Kind::Stepper => Style::new().content(200.0, 40.0),
        Kind::Toggle => Style::new().content(200.0, 36.0),
        Kind::Slider => Style::new().content(200.0, 44.0),
        Kind::Toast | Kind::Loading | Kind::Empty | Kind::Error => {
            Style::new().content(200.0, 48.0)
        }
        Kind::CodePreview | Kind::Terminal => Style::new().content(240.0, 120.0),
        Kind::Markdown | Kind::Diff | Kind::Log | Kind::Approval => {
            Style::new().content(240.0, 120.0)
        }
        Kind::KeyValue | Kind::Checklist | Kind::Steps | Kind::Diagram => {
            Style::new().content(200.0, 96.0)
        }
        Kind::PinControl | Kind::Unknown => Style::new().content(0.0, 24.0),
    }
}

fn style_for(node: &Node, kind: Kind, parent: Option<Kind>) -> Style {
    let mut style = default_style(node, kind);
    // Row children share the row equally unless they say otherwise. An
    // icon keeps its size and sits centred, like an arrow between boxes.
    if matches!(parent, Some(Kind::Row)) && kind == Kind::Icon {
        style = style.align_self(Align::Center);
    } else if matches!(parent, Some(Kind::Row)) && node.get("width").is_none() {
        style = style.grow(1.0).width(0.0);
    }
    if let Some(columns) = node.num_prop("columns") {
        let base = style;
        style = Style::grid(columns.max(1.0) as usize)
            .gap(base.gap)
            .padding(base.padding);
    }
    if let Some(w) = length(node.get("width")) {
        style = style.width(w);
    }
    if let Some(h) = length(node.get("height")) {
        style = style.height(h);
    }
    if let Some(grow) = node.num_prop("grow") {
        style = style.grow(grow);
    }
    if let Some(gap) = node.num_prop("gap") {
        style = style.gap(gap);
    }
    if let Some(padding) = node.num_prop("padding") {
        style = style.padding(padding);
    }
    if let Some(span) = node.num_prop("span") {
        style = style.span(span.max(1.0) as usize);
    }
    if let Some(align) = node.str_prop("align").and_then(parse_align) {
        style = style.align(align);
    }
    if let Some(justify) = node.str_prop("justify").and_then(parse_justify) {
        style = style.justify(justify);
    }
    style
}

fn length(value: Option<&Json>) -> Option<Length> {
    match value? {
        Json::Num(n) if n.is_finite() => Some(Length::Px(*n)),
        Json::Str(s) => s
            .strip_suffix('%')
            .and_then(|p| p.trim().parse().ok())
            .map(Length::Percent),
        _ => None,
    }
}

fn parse_align(s: &str) -> Option<Align> {
    Some(match s {
        "start" => Align::Start,
        "center" => Align::Center,
        "end" => Align::End,
        "stretch" => Align::Stretch,
        _ => return None,
    })
}

fn parse_justify(s: &str) -> Option<Justify> {
    Some(match s {
        "start" => Justify::Start,
        "center" => Justify::Center,
        "end" => Justify::End,
        "space_between" | "space-between" => Justify::SpaceBetween,
        "space_around" | "space-around" => Justify::SpaceAround,
        "space_evenly" | "space-evenly" => Justify::SpaceEvenly,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::chip_width;

    #[test]
    fn chips_fit_their_bold_caps_label() {
        // Measured in Chromium: "HEALTHY" at 11 px bold is 52 px wide and
        // "DEGRADED" at 12 px semi-bold 66 px. The label starts 20 px in and
        // needs some padding after it.
        assert!(chip_width("HEALTHY", 11.0) >= 20.0 + 52.0 + 8.0);
        assert!(chip_width("DEGRADED", 12.0) >= 20.0 + 66.0 + 8.0);
    }
}
