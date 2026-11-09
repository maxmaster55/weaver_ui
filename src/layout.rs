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

use crate::{Document, Json, Kind, Node};

/// Node rectangles by node id.
pub type DocumentLayout = BTreeMap<String, Rect>;

impl Document {
    /// Lay the document out in a `width × height` area.
    pub fn layout(&self, width: f64, height: f64) -> DocumentLayout {
        let mut tree = LayoutTree::new();
        let mut ids = Vec::new();
        let root = build(self, &self.root, &mut tree, &mut ids, None);
        let computed = tree.compute(root, Size::new(width, height));
        ids.into_iter()
            .map(|(id, node)| (id, computed[node]))
            .collect()
    }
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
    let children: Vec<NodeId> = node
        .children
        .iter()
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
        Kind::Panel => Style::column().padding(16.0).gap(10.0),
        Kind::List => Style::column(),
        Kind::ActionGroup | Kind::QuickActions => Style::row().gap(8.0),
        Kind::Header => Style::new().content(label_w("title", 22.0), 40.0),
        Kind::Text => Style::new().content(label_w("content", 14.0), 20.0),
        Kind::Value => Style::new().content(label_w("label", 12.0).max(80.0), 72.0),
        Kind::Status | Kind::SourceBadge => {
            Style::new().content(label_w("label", 12.0).max(40.0) + 24.0, 24.0)
        }
        Kind::Divider => Style::new().height(1.0),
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
                label_w("label", 14.0) * 1.2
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
        Kind::PinControl | Kind::Unknown => Style::new().content(0.0, 24.0),
    }
}

fn style_for(node: &Node, kind: Kind, parent: Option<Kind>) -> Style {
    let mut style = default_style(node, kind);
    // Row children share the row equally unless they say otherwise.
    if matches!(parent, Some(Kind::Row)) && node.get("width").is_none() {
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
