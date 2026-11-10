//! A ready-made SVG renderer (the `svg` feature).
//!
//! Draws any document with the standard catalog: layout from
//! [weaver-layout](https://github.com/maxmaster55/weaver-layout), charts from
//! [weaver-charts](https://github.com/maxmaster55/weaver-charts) and icons
//! from [weaver-icons](https://github.com/maxmaster55/weaver-icons). Use it
//! for previews, server-side rendering, snapshots in tests, or as a
//! reference for writing your own renderer.
//!
//! ```
//! use weaver_genui::{Document, Node};
//! use weaver_genui::render::{SvgRenderer, Theme};
//!
//! let doc = Document::new(
//!     "hello",
//!     Node::new("page", "page")
//!         .child(Node::new("title", "header").prop("title", "Hello").prop("icon", "sparkles"))
//!         .child(Node::new("cpu", "value").prop("label", "CPU").prop("value", 42).prop("unit", "%")),
//! );
//! let svg = SvgRenderer::new(480.0, 320.0).theme(Theme::dark()).render(&doc);
//! assert!(svg.contains("Hello"));
//! ```
//!
//! With the `motion` feature, `Scene` animates
//! between documents: new nodes rise in one after another, moved nodes
//! spring to their new place and numbers count to their new value.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use weaver_charts::Chart;
use weaver_layout::Rect;

use crate::layout::text_width;
use crate::{format_number, DataQuality, Document, Json, Kind, Node, SignalValue, Signals};

/// Colours and shapes of the built-in renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Page background.
    pub background: String,
    /// Card background.
    pub surface: String,
    /// Inset background (tracks, chips, inputs).
    pub surface_alt: String,
    /// Main text.
    pub text: String,
    /// Secondary text.
    pub muted: String,
    /// Accent colour for selections and primary actions.
    pub accent: String,
    /// Text on the accent colour.
    pub on_accent: String,
    /// Positive state.
    pub good: String,
    /// Warning state.
    pub warn: String,
    /// Error state.
    pub bad: String,
    /// Card corner radius.
    pub radius: f64,
    /// Font family.
    pub font: String,
    /// Chart colours.
    pub chart: weaver_charts::Theme,
}

impl Theme {
    /// Light theme.
    pub fn light() -> Self {
        let chart = weaver_charts::Theme::light();
        Theme {
            background: "#f2f4f8".into(),
            surface: "#ffffff".into(),
            surface_alt: "#eef1f6".into(),
            text: "#172033".into(),
            muted: "#6b7588".into(),
            accent: "#4f6ef7".into(),
            on_accent: "#ffffff".into(),
            good: "#16a34a".into(),
            warn: "#d97706".into(),
            bad: "#dc2626".into(),
            radius: 14.0,
            font: "DejaVu Sans, Inter, Helvetica, Arial, sans-serif".into(),
            chart: weaver_charts::Theme {
                background: None,
                ..chart
            },
        }
    }

    /// Dark theme.
    pub fn dark() -> Self {
        let chart = weaver_charts::Theme::dark();
        Theme {
            background: "#0f1420".into(),
            surface: "#171e2d".into(),
            surface_alt: "#222b3d".into(),
            text: "#eef2fb".into(),
            muted: "#8d97ad".into(),
            accent: "#6c8cff".into(),
            on_accent: "#0f1420".into(),
            good: "#34d399".into(),
            warn: "#fbbf24".into(),
            bad: "#f87171".into(),
            chart: weaver_charts::Theme {
                background: None,
                ..chart
            },
            ..Theme::light()
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::light()
    }
}

/// Space between a focused node and its ring.
const FOCUS_GAP: f64 = 4.0;

/// Where the keyboard focus ring is drawn in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FocusRing {
    pub rect: Rect,
    pub opacity: f64,
}

/// Everything the painter needs to know about one node in one frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct View {
    /// Where to draw.
    pub rect: Rect,
    /// 0 = not shown yet, 1 = fully shown.
    pub appear: f64,
    /// Resolved numeric value (literal, bound or animated).
    pub number: Option<f64>,
    /// While a number counts toward its target, the target's decimal places,
    /// so a count from 12 to 37 reads 13, 14, ... rather than 13.48.
    pub places: Option<usize>,
    /// Resolved text value.
    pub text: Option<String>,
    /// Resolved boolean value.
    pub boolean: Option<bool>,
    /// Resolved series.
    pub series: Option<Vec<f64>>,
    /// Quality of the bound value, if bound.
    pub quality: Option<DataQuality>,
    /// For a table: the display slot of each data row (0 = top), fractional
    /// while rows move.
    pub row_slots: Option<Vec<f64>>,
    /// For a text input: how visible its caret is (0 = not focused).
    pub caret: f64,
    /// For a button waiting for confirmation: how far it has turned to its
    /// warning colour (0 = normal, 1 = armed).
    pub armed: f64,
    /// For a dialog: how open it is (0 = hidden, 1 = shown), which fades
    /// the page behind it and the dialog itself.
    pub open: f64,
    /// For a dialog: its scale while it springs in (1 = full size).
    pub scale: f64,
    /// How far the node has been drawn (0 = nothing, 1 = finished): its
    /// outline is traced, then its content is revealed from the left.
    pub draw: f64,
}

/// Renders documents to SVG strings.
#[derive(Clone, Debug)]
pub struct SvgRenderer {
    width: f64,
    height: f64,
    theme: Theme,
}

impl SvgRenderer {
    /// A renderer for a `width × height` canvas with the light theme.
    pub fn new(width: f64, height: f64) -> Self {
        SvgRenderer {
            width,
            height,
            theme: Theme::light(),
        }
    }

    /// Use another theme.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Canvas size.
    pub fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    /// Draw a document using only its literal props.
    pub fn render(&self, doc: &Document) -> String {
        let layout = doc.layout(self.width, self.height);
        let views = static_views(doc, &layout, |_, _| None, |_| Vec::new());
        self.paint(doc, &views, None)
    }

    /// Draw a document with a focus ring around the node `focused` (see
    /// [`Focus`](crate::Focus)).
    pub fn render_focused(&self, doc: &Document, focused: Option<&str>) -> String {
        let layout = doc.layout(self.width, self.height);
        let mut views = static_views(doc, &layout, |_, _| None, |_| Vec::new());
        if let Some(view) = focused.and_then(|id| views.get_mut(id)) {
            view.caret = 1.0;
        }
        let ring = focused.and_then(|id| layout.get(id)).map(|rect| FocusRing {
            rect: *rect,
            opacity: 1.0,
        });
        self.paint(doc, &views, ring)
    }

    /// Draw a document, reading bound props from `signals` and chart
    /// history from their recorded samples.
    pub fn render_live<C>(&self, doc: &Document, signals: &Signals<C>, context: &C) -> String {
        let layout = doc.layout(self.width, self.height);
        let views = static_views(
            doc,
            &layout,
            |node, prop| signals.read_bound(node, prop, context),
            |id| signals.history(id),
        );
        self.paint(doc, &views, None)
    }

    pub(crate) fn paint(
        &self,
        doc: &Document,
        views: &BTreeMap<String, View>,
        ring: Option<FocusRing>,
    ) -> String {
        let t = &self.theme;
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="{font}"><rect width="100%" height="100%" fill="{bg}"/>"#,
            w = self.width,
            h = self.height,
            font = esc(&t.font),
            bg = t.background
        );
        if views.values().any(|v| v.draw < 0.999 && v.appear > 0.01) {
            drawing_defs(&mut svg, &draw_prefix(doc), t);
        }
        let mut order = 0usize;
        paint_node(doc, &doc.root, views, t, &mut svg, &mut order);
        // Dialogs float over the page, in tree order.
        for dialog in doc.nodes().filter(|n| doc.kind_of(n) == Kind::Dialog) {
            paint_dialog(
                doc,
                dialog,
                views,
                t,
                &mut svg,
                &mut order,
                self.width,
                self.height,
            );
        }
        if let Some(ring) = ring.filter(|r| r.opacity > 0.001) {
            let r = ring.rect;
            let _ = write!(
                svg,
                r#"<rect class="focus-ring" x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="none" stroke="{}" stroke-width="2" opacity="{:.3}"/>"#,
                r.x - FOCUS_GAP,
                r.y - FOCUS_GAP,
                (r.width + 2.0 * FOCUS_GAP).max(0.0),
                (r.height + 2.0 * FOCUS_GAP).max(0.0),
                t.radius + FOCUS_GAP,
                t.accent,
                ring.opacity.clamp(0.0, 1.0)
            );
        }
        svg.push_str("</svg>");
        svg
    }
}

/// Resolve every node's values from literal props, bindings and history.
pub(crate) fn static_views(
    doc: &Document,
    layout: &BTreeMap<String, Rect>,
    read: impl Fn(&Node, &str) -> Option<SignalValue>,
    history: impl Fn(&str) -> Vec<f64>,
) -> BTreeMap<String, View> {
    let mut views = BTreeMap::new();
    for node in doc.nodes() {
        let kind = doc.kind_of(node);
        let prop = value_prop(kind);
        let mut view = View {
            rect: layout.get(&node.id).copied().unwrap_or_default(),
            appear: 1.0,
            draw: 1.0,
            ..View::default()
        };
        match node.get(prop) {
            Some(Json::Num(n)) => view.number = Some(*n),
            Some(Json::Str(s)) => view.text = Some(s.clone()),
            Some(Json::Bool(b)) => view.boolean = Some(*b),
            _ => {}
        }
        if let Some(series) = node.get("series").and_then(Json::as_arr) {
            view.series = Some(series.iter().filter_map(Json::as_f64).collect());
        }
        if let Some(reading) = read(node, prop) {
            view.quality = Some(reading.quality);
            if reading.number.is_some() || reading.quality == DataQuality::Offline {
                view.number = reading.number;
            }
            if !reading.text.is_empty() && reading.number.is_none() {
                view.text = Some(reading.text.clone());
            }
            if reading.boolean.is_some() {
                view.boolean = reading.boolean;
            }
            if !reading.series.is_empty() {
                view.series = Some(reading.series.clone());
            }
        }
        if matches!(kind, Kind::Sparkline | Kind::Chart) && view.series.is_none() {
            if let Some(source) = node.binding("series").or_else(|| node.binding("value")) {
                let h = history(source);
                if !h.is_empty() {
                    view.series = Some(h);
                }
            }
        }
        if crate::interact::is_armed(node) {
            view.armed = 1.0;
        }
        if kind == Kind::Dialog {
            let open = crate::dialog::is_open(doc, node);
            view.open = if open { 1.0 } else { 0.0 };
            view.scale = if open { 1.0 } else { DIALOG_CLOSED_SCALE };
        }
        if kind == Kind::Table {
            let order = crate::table::display_order(node);
            let mut slots = vec![0.0; order.len()];
            for (slot, &row) in order.iter().enumerate() {
                slots[row] = slot as f64;
            }
            view.row_slots = Some(slots);
        }
        views.insert(node.id.clone(), view);
    }
    views
}

/// The prop that carries a node's main value.
pub(crate) fn value_prop(kind: Kind) -> &'static str {
    match kind {
        Kind::Tabs | Kind::Choice => "selected",
        Kind::Sparkline | Kind::Chart => "series",
        Kind::Text => "content",
        _ => "value",
    }
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn text(svg: &mut String, x: f64, y: f64, size: f64, weight: u16, color: &str, value: &str) {
    let _ = write!(
        svg,
        r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" font-weight="{weight}" fill="{color}">{}</text>"#,
        esc(value)
    );
}

fn text_end(svg: &mut String, x: f64, y: f64, size: f64, weight: u16, color: &str, value: &str) {
    let _ = write!(
        svg,
        r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" font-weight="{weight}" fill="{color}" text-anchor="end">{}</text>"#,
        esc(value)
    );
}

fn text_mid(svg: &mut String, x: f64, y: f64, size: f64, weight: u16, color: &str, value: &str) {
    let _ = write!(
        svg,
        r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" font-weight="{weight}" fill="{color}" text-anchor="middle">{}</text>"#,
        esc(value)
    );
}

fn rect(svg: &mut String, r: Rect, radius: f64, fill: &str) {
    let _ = write!(
        svg,
        r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{radius:.1}" fill="{fill}"/>"#,
        r.x,
        r.y,
        r.width.max(0.0),
        r.height.max(0.0)
    );
}

fn icon(svg: &mut String, name: &str, x: f64, y: f64, size: f64, color: &str, drawn: f64) {
    if let Some(icon) = weaver_icons::get(name) {
        svg.push_str(
            &icon
                .svg()
                .size(size)
                .color(color)
                .drawn(drawn)
                .group_at(x, y),
        );
    }
}

fn embed(svg: &mut String, inner: String, x: f64, y: f64) {
    svg.push_str(&inner.replacen("<svg ", &format!(r#"<svg x="{x:.1}" y="{y:.1}" "#), 1));
}

fn tone_color<'a>(t: &'a Theme, tone: &str) -> &'a str {
    match tone {
        "good" | "ok" | "success" | "live" => &t.good,
        "warn" | "warning" => &t.warn,
        "bad" | "error" | "danger" | "offline" => &t.bad,
        _ => &t.muted,
    }
}

fn shown_number(node: &Node, view: &View) -> String {
    match (view.number, &view.text, view.quality) {
        (_, _, Some(DataQuality::Offline | DataQuality::Denied)) => "--".into(),
        (Some(n), _, _) => {
            let decimals = node.num_prop("decimals");
            let base = match (decimals, view.places) {
                (Some(d), _) => format!("{:.*}", d.clamp(0.0, 6.0) as usize, n),
                (None, Some(p)) => {
                    let scale = 10f64.powi(p as i32);
                    format_number((n * scale).round() / scale)
                }
                (None, None) => format_number(if n.abs() >= 100.0 { n.round() } else { n }),
            };
            format!("{base}{}", node.str_prop("unit").unwrap_or(""))
        }
        (None, Some(text), _) => text.clone(),
        _ => "--".into(),
    }
}

/// Decimal places `shown_number` would print for `n` (0 to 2).
#[cfg(feature = "motion")]
pub(crate) fn places_of(n: f64) -> usize {
    let n = if n.abs() >= 100.0 { n.round() } else { n };
    format_number(n).split('.').nth(1).map_or(0, str::len)
}

fn fraction(node: &Node, view: &View) -> f64 {
    let v = view.number.unwrap_or(0.0);
    let min = node.num_prop("min").unwrap_or(0.0);
    let max = node
        .num_prop("max")
        .unwrap_or(if v > 1.0 { 100.0 } else { 1.0 });
    if (max - min).abs() < f64::EPSILON {
        0.0
    } else {
        ((v - min) / (max - min)).clamp(0.0, 1.0)
    }
}

/// Cut `text` to fit `width` at `size`, ending with an ellipsis.
fn fit(text: &str, width: f64, size: f64) -> String {
    let max = (width / (size * 0.56)).floor().max(0.0) as usize;
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn paint_input(svg: &mut String, node: &Node, view: &View, r: Rect, t: &Theme) {
    let s = |k: &str| node.str_prop(k).unwrap_or("");
    text(svg, r.x + 2.0, r.y + 13.0, 12.0, 600, &t.muted, s("label"));
    let field = Rect::new(r.x, r.y + 22.0, r.width, (r.height - 22.0).max(0.0));
    rect(svg, field, 10.0, &t.surface_alt);
    let value = view.text.clone().unwrap_or_default();
    let (shown, color) = if value.is_empty() {
        (s("placeholder").to_owned(), &t.muted)
    } else if node.get("secret").and_then(Json::as_bool).unwrap_or(false) {
        ("•".repeat(value.chars().count()), &t.text)
    } else {
        (value.clone(), &t.text)
    };
    // Keep the end of long text in view, where typing happens.
    let fits = ((field.width - 30.0) / (14.0 * 0.56)).floor().max(1.0) as usize;
    let count = shown.chars().count();
    let shown = if count > fits {
        let tail: String = shown.chars().skip(count + 1 - fits).collect();
        format!("…{tail}")
    } else {
        shown
    };
    let y = field.y + field.height / 2.0 + 5.0;
    // The caret follows the text as a tspan, so the font engine places it
    // exactly; it is steady (no blink) and fades with focus.
    let caret = if view.caret > 0.001 {
        format!(
            r#"<tspan fill="{}" opacity="{:.3}" font-weight="300">|</tspan>"#,
            t.accent,
            view.caret.clamp(0.0, 1.0)
        )
    } else {
        String::new()
    };
    let (before, after) = if value.is_empty() {
        (caret, esc(&shown))
    } else {
        (esc(&shown), caret)
    };
    let _ = write!(
        svg,
        r#"<text x="{:.1}" y="{y:.1}" font-size="14" font-weight="400" fill="{color}">{before}{after}</text>"#,
        field.x + 14.0
    );
}

fn paint_table(svg: &mut String, node: &Node, view: &View, r: Rect, t: &Theme) {
    use crate::table::{
        cell_text, columns, empty_text, right_aligned, rows, sort_column, HEADER_HEIGHT, ROW_HEIGHT,
    };
    rect(svg, r, t.radius, &t.surface);
    let columns = columns(node);
    if columns.is_empty() {
        return;
    }
    let rows = rows(node);
    let numeric = right_aligned(node);
    let col_w = r.width / columns.len() as f64;
    let pad = 14.0;
    let sorted = sort_column(node);
    let desc = node
        .get("sort_desc")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    // Header.
    for (c, name) in columns.iter().enumerate() {
        let mut label = name.to_uppercase();
        let color = if sorted == Some(c) {
            label.push_str(if desc { " ↓" } else { " ↑" });
            &t.accent
        } else {
            &t.muted
        };
        let label = fit(&label, col_w - 2.0 * pad, 11.0);
        let y = r.y + HEADER_HEIGHT / 2.0 + 4.0;
        if numeric[c] {
            text_end(
                svg,
                r.x + col_w * (c + 1) as f64 - pad,
                y,
                11.0,
                700,
                color,
                &label,
            );
        } else {
            text(
                svg,
                r.x + col_w * c as f64 + pad,
                y,
                11.0,
                700,
                color,
                &label,
            );
        }
    }
    let line = |svg: &mut String, y: f64| {
        let _ = write!(
            svg,
            r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="1" fill="{}"/>"#,
            r.x + pad / 2.0,
            y,
            (r.width - pad).max(0.0),
            t.surface_alt
        );
    };
    line(svg, r.y + HEADER_HEIGHT);
    // Rows, each at its (possibly moving) slot; dividers stay put.
    let fits = ((r.height - HEADER_HEIGHT) / ROW_HEIGHT).floor().max(0.0) as usize;
    for slot in 1..rows.len().min(fits) {
        line(svg, r.y + HEADER_HEIGHT + slot as f64 * ROW_HEIGHT);
    }
    if rows.is_empty() && fits > 0 {
        let message = fit(empty_text(node), r.width - 2.0 * pad, 13.0);
        let x = r.x + (r.width - text_width(&message, 13.0)) / 2.0;
        let y = r.y + HEADER_HEIGHT + ROW_HEIGHT / 2.0 + 5.0;
        text(svg, x, y, 13.0, 400, &t.muted, &message);
    }
    let slots = view.row_slots.as_deref().unwrap_or(&[]);
    for (i, row) in rows.iter().enumerate() {
        let slot = slots.get(i).copied().unwrap_or(i as f64);
        if slot + 1.0 > fits as f64 + 0.01 {
            continue;
        }
        let y = r.y + HEADER_HEIGHT + slot * ROW_HEIGHT + ROW_HEIGHT / 2.0 + 5.0;
        for (c, _) in columns.iter().enumerate() {
            let value = fit(&cell_text(row.get(c)), col_w - 2.0 * pad, 13.0);
            let weight = if c == 0 { 600 } else { 400 };
            if numeric[c] {
                text_end(
                    svg,
                    r.x + col_w * (c + 1) as f64 - pad,
                    y,
                    13.0,
                    weight,
                    &t.text,
                    &value,
                );
            } else {
                text(
                    svg,
                    r.x + col_w * c as f64 + pad,
                    y,
                    13.0,
                    weight,
                    &t.text,
                    &value,
                );
            }
        }
    }
}

/// One frame of a node being drawn: a pen with a soft glow traces its
/// outline, then its fill and content are revealed left to right behind a
/// feathered edge while a faint sheen sweeps across and the line fades.
/// `progress` comes from the Scene's draw-on tween; a finished node is
/// painted plainly.
#[derive(Clone, Copy)]
struct Drawing {
    /// How much of the outline is traced (0..1).
    trace: f64,
    /// How far across the content is revealed (0..1).
    reveal: f64,
    /// The content's opacity (0..1).
    fill: f64,
    /// The outline's opacity (0..1): it fades once the fill is in.
    ink: f64,
    /// Where the sheen is across the box (0..1), while it shows.
    shine: Option<f64>,
}

/// How soft the edge of the reveal is, in pixels.
const FEATHER: f64 = 56.0;

impl Drawing {
    fn at(progress: f64) -> Option<Drawing> {
        let p = progress.clamp(0.0, 1.0);
        if p >= 0.999 {
            return None;
        }
        let phase = |from: f64, to: f64| ((p - from) / (to - from)).clamp(0.0, 1.0);
        // Smoothstep inside each phase so nothing starts or stops abruptly.
        let smooth = |x: f64| x * x * (3.0 - 2.0 * x);
        let shine = phase(0.4, 1.0);
        Some(Drawing {
            trace: smooth(phase(0.0, 0.6)),
            reveal: smooth(phase(0.22, 0.92)),
            fill: smooth(phase(0.18, 0.7)),
            ink: 1.0 - smooth(phase(0.68, 1.0)),
            shine: (shine > 0.0 && shine < 1.0).then_some(smooth(shine)),
        })
    }

    /// Start the node's content: masked to the revealed part with a soft
    /// edge, faded in.
    fn open(self, svg: &mut String, id: &str, r: Rect) {
        // The edge moves from just left of the box to just past its right.
        let edge = r.x - FEATHER + (r.width + 2.0 * FEATHER) * self.reveal;
        let _ = write!(
            svg,
            r#"<mask id="{id}" maskUnits="userSpaceOnUse" x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}"><linearGradient id="{id}-g" gradientUnits="userSpaceOnUse" x1="{a:.1}" y1="0" x2="{edge:.1}" y2="0"><stop offset="0" stop-color="white"/><stop offset="1" stop-color="black"/></linearGradient><rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}" fill="url(#{id}-g)"/></mask><g mask="url(#{id})" opacity="{o:.3}">"#,
            x = r.x - 8.0,
            y = r.y - 8.0,
            w = (r.width + 16.0).max(0.0),
            h = (r.height + 16.0).max(0.0),
            a = edge - FEATHER,
            o = self.fill
        );
    }

    /// End the content, sweep the sheen and trace the outline of a boxed
    /// node over it.
    fn close(
        self,
        svg: &mut String,
        prefix: &str,
        id: &str,
        radius: Option<f64>,
        r: Rect,
        t: &Theme,
    ) {
        svg.push_str("</g>");
        let Some(radius) = radius else {
            return;
        };
        if r.width <= 0.0 || r.height <= 0.0 {
            return;
        }
        let radius = radius.min(r.width / 2.0).min(r.height / 2.0);
        if let Some(shine) = self.shine {
            // A soft diagonal band of light crossing the box once.
            let band = (r.width * 0.45).clamp(60.0, 220.0);
            let x = r.x - band + (r.width + band) * shine;
            let _ = write!(
                svg,
                r#"<clipPath id="{id}-c"><rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{radius:.1}"/></clipPath><rect class="draw-shine" clip-path="url(#{id}-c)" x="{x:.1}" y="{:.1}" width="{band:.1}" height="{:.1}" fill="url(#{prefix}-shine)" opacity="{:.3}"/>"#,
                r.x,
                r.y,
                r.width,
                r.height,
                r.y,
                r.height,
                1.0 - shine * shine,
            );
        }
        if self.ink <= 0.001 {
            return;
        }
        let perimeter = 2.0 * (r.width + r.height) - (8.0 - 2.0 * std::f64::consts::PI) * radius;
        let offset = perimeter * (1.0 - self.trace);
        let shape = format!(
            r#"x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{radius:.1}" fill="none" stroke="{}" stroke-linecap="round" stroke-dasharray="{perimeter:.1} {perimeter:.1}" stroke-dashoffset="{offset:.1}""#,
            r.x, r.y, r.width, r.height, t.accent
        );
        // A blurred glow under a fine line.
        let _ = write!(
            svg,
            r#"<rect {shape} stroke-width="5" filter="url(#{prefix}-blur)" opacity="{:.3}"/><rect class="draw-ink" {shape} stroke-width="1.5" opacity="{:.3}"/>"#,
            0.55 * self.ink,
            self.ink
        );
        // The pen: a soft halo with a bright point at the tip of the line.
        if self.trace > 0.0 && self.trace < 1.0 {
            let (x, y) = point_on_outline(r, radius, perimeter * self.trace);
            let _ = write!(
                svg,
                r#"<circle class="draw-pen" cx="{x:.1}" cy="{y:.1}" r="14" fill="url(#{prefix}-pen)"/><circle cx="{x:.1}" cy="{y:.1}" r="2" fill="white"/>"#
            );
        }
    }
}

/// Shared definitions for drawing a document: the glow's blur, the pen's
/// halo and the sheen. Written once per frame, only while something is
/// being drawn.
fn drawing_defs(svg: &mut String, prefix: &str, t: &Theme) {
    let _ = write!(
        svg,
        r#"<defs><filter id="{prefix}-blur" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="3"/></filter><radialGradient id="{prefix}-pen"><stop offset="0" stop-color="{a}" stop-opacity="0.95"/><stop offset="0.25" stop-color="{a}" stop-opacity="0.55"/><stop offset="1" stop-color="{a}" stop-opacity="0"/></radialGradient><linearGradient id="{prefix}-shine" x1="0" y1="0" x2="1" y2="0.35"><stop offset="0" stop-color="{a}" stop-opacity="0"/><stop offset="0.5" stop-color="{a}" stop-opacity="0.16"/><stop offset="1" stop-color="{a}" stop-opacity="0"/></linearGradient></defs>"#,
        a = t.accent
    );
}

/// The point `distance` along a rounded rectangle's outline, starting where
/// SVG starts stroking a `<rect>`: the top edge, just after the top-left
/// corner, going clockwise.
fn point_on_outline(r: Rect, radius: f64, distance: f64) -> (f64, f64) {
    use std::f64::consts::FRAC_PI_2;
    let (w, h) = (
        (r.width - 2.0 * radius).max(0.0),
        (r.height - 2.0 * radius).max(0.0),
    );
    let arc = FRAC_PI_2 * radius;
    // Straight edges and corners in stroke order: (length, start, kind).
    let corners = [
        (r.x + r.width - radius, r.y + radius, -FRAC_PI_2),
        (r.x + r.width - radius, r.y + r.height - radius, 0.0),
        (r.x + radius, r.y + r.height - radius, FRAC_PI_2),
        (r.x + radius, r.y + radius, std::f64::consts::PI),
    ];
    let edges = [
        ((r.x + radius, r.y), (1.0, 0.0), w),
        ((r.x + r.width, r.y + radius), (0.0, 1.0), h),
        ((r.x + r.width - radius, r.y + r.height), (-1.0, 0.0), w),
        ((r.x, r.y + r.height - radius), (0.0, -1.0), h),
    ];
    let mut left = distance.max(0.0);
    for i in 0..4 {
        let ((sx, sy), (dx, dy), len) = edges[i];
        if left <= len {
            return (sx + dx * left, sy + dy * left);
        }
        left -= len;
        if left <= arc && arc > 0.0 {
            let (cx, cy, start) = corners[i];
            let angle = start + left / radius;
            return (cx + radius * angle.cos(), cy + radius * angle.sin());
        }
        left -= arc;
    }
    (r.x + radius, r.y)
}

/// The id prefix for one document's drawing definitions.
fn draw_prefix(doc: &Document) -> String {
    let safe: String = doc
        .document_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("wd-{safe}")
}

/// A mask id unique to this node and document, so two documents on
/// one web page never share one.
fn clip_id(doc: &Document, node: &Node) -> String {
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    format!("{}-{}", draw_prefix(doc), safe(&node.id))
}

/// The corner radius of a node's box, for kinds that draw one.
fn outline_radius(kind: Kind, r: Rect, t: &Theme) -> Option<f64> {
    match kind {
        Kind::Panel
        | Kind::Value
        | Kind::Chart
        | Kind::Table
        | Kind::Input
        | Kind::List
        | Kind::Toast
        | Kind::Error
        | Kind::Empty
        | Kind::Loading => Some(t.radius),
        Kind::Action | Kind::Tabs | Kind::Choice => Some(r.height / 2.0),
        Kind::CodePreview | Kind::Terminal => Some(10.0),
        _ => None,
    }
}

/// How small a closed dialog is: it springs from here to full size.
pub(crate) const DIALOG_CLOSED_SCALE: f64 = 0.92;

/// A dialog over a dimmed page, scaled about its centre while it springs
/// in or out.
#[allow(clippy::too_many_arguments)]
fn paint_dialog(
    doc: &Document,
    dialog: &Node,
    views: &BTreeMap<String, View>,
    t: &Theme,
    svg: &mut String,
    order: &mut usize,
    width: f64,
    height: f64,
) {
    let Some(view) = views.get(&dialog.id) else {
        return;
    };
    let open = view.open.clamp(0.0, 1.0);
    if open < 0.001 {
        return;
    }
    let _ = write!(
        svg,
        r#"<rect class="scrim" width="{width}" height="{height}" fill="{}" opacity="{:.3}"/>"#,
        t.background,
        0.7 * open
    );
    let r = view.rect;
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let _ = write!(
        svg,
        r#"<g class="dialog" opacity="{open:.3}" transform="translate({cx:.1} {cy:.1}) scale({:.4}) translate({:.1} {:.1})">"#,
        view.scale, -cx, -cy
    );
    // A soft shadow below and a hairline edge lift the dialog off the page.
    let _ = write!(
        svg,
        r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="black" opacity="0.28"/>"#,
        r.x,
        r.y + 10.0,
        r.width,
        r.height,
        t.radius + 4.0
    );
    let _ = write!(
        svg,
        r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="{:.1}" fill="{}" stroke="{}"/>"#,
        r.x,
        r.y,
        r.width,
        r.height,
        t.radius + 4.0,
        t.surface,
        t.surface_alt
    );
    let title = dialog.str_prop("title").unwrap_or("");
    let title = fit(title, r.width - 40.0, 18.0);
    text(svg, r.x + 20.0, r.y + 34.0, 18.0, 700, &t.text, &title);
    for child in &dialog.children {
        paint_node(doc, child, views, t, svg, order);
    }
    svg.push_str("</g>");
}

fn paint_node(
    doc: &Document,
    node: &Node,
    views: &BTreeMap<String, View>,
    t: &Theme,
    svg: &mut String,
    order: &mut usize,
) {
    let Some(view) = views.get(&node.id) else {
        return;
    };
    *order += 1;
    let appear = view.appear.clamp(0.0, 1.0);
    if appear < 0.01 {
        return;
    }
    let lift = (1.0 - appear) * 6.0;
    let r = Rect::new(
        view.rect.x,
        view.rect.y + lift,
        view.rect.width,
        view.rect.height,
    );
    let kind = doc.kind_of(node);
    let drawing = Drawing::at(view.draw);
    let _ = write!(svg, r#"<g opacity="{appear:.3}">"#);
    let prefix = draw_prefix(doc);
    let id = clip_id(doc, node);
    if let Some(d) = drawing {
        d.open(svg, &id, r);
    }
    let s = |k: &str| node.str_prop(k).unwrap_or("");
    match kind {
        Kind::Page
        | Kind::Column
        | Kind::Row
        | Kind::List
        | Kind::ActionGroup
        | Kind::QuickActions => {
            if kind == Kind::List {
                rect(svg, r, t.radius, &t.surface);
            }
        }
        Kind::Panel => {
            rect(svg, r, t.radius, &t.surface);
            if !s("title").is_empty() {
                // Panels with a title reserve their first 28px via padding
                // in the document; draw it in the top padding area.
                text(
                    svg,
                    r.x + 16.0,
                    r.y + 22.0,
                    12.0,
                    700,
                    &t.muted,
                    &s("title").to_uppercase(),
                );
            }
        }
        Kind::Header => {
            let mut x = r.x;
            if !s("icon").is_empty() {
                rect(
                    svg,
                    Rect::new(x, r.y + 2.0, 36.0, 36.0),
                    10.0,
                    &t.surface_alt,
                );
                icon(svg, s("icon"), x + 7.0, r.y + 9.0, 22.0, &t.accent, appear);
                x += 48.0;
            }
            let has_sub = !s("subtitle").is_empty();
            let title_y = if has_sub { r.y + 18.0 } else { r.y + 28.0 };
            text(svg, x, title_y, 22.0, 700, &t.text, s("title"));
            if has_sub {
                text(svg, x, r.y + 38.0, 13.0, 400, &t.muted, s("subtitle"));
            }
            let status = s("status_label");
            if !status.is_empty() {
                let w = crate::layout::chip_width(status, 11.0);
                let chip = Rect::new(r.right() - w, r.y + 8.0, w, 24.0);
                let color = tone_color(
                    t,
                    if s("tone").is_empty() {
                        "good"
                    } else {
                        s("tone")
                    },
                );
                rect(svg, chip, 12.0, &t.surface_alt);
                let _ = write!(
                    svg,
                    r#"<circle cx="{:.1}" cy="{:.1}" r="4" fill="{color}"/>"#,
                    chip.x + 12.0,
                    chip.y + 12.0
                );
                text(
                    svg,
                    chip.x + 20.0,
                    chip.y + 16.0,
                    11.0,
                    700,
                    &t.text,
                    status,
                );
            }
        }
        Kind::Text => {
            let content = view.text.clone().unwrap_or_else(|| s("content").to_owned());
            // Too long for its box: cut with an ellipsis rather than spill.
            let content = fit(&content, r.width.max(0.0), 14.0);
            text(svg, r.x, r.y + 15.0, 14.0, 400, &t.muted, &content);
        }
        Kind::Value => {
            rect(svg, r, t.radius, &t.surface);
            let mut x = r.x + 16.0;
            if !s("icon").is_empty() {
                icon(
                    svg,
                    s("icon"),
                    r.right() - 36.0,
                    r.y + 14.0,
                    20.0,
                    &t.muted,
                    appear,
                );
            }
            text(
                svg,
                x,
                r.y + 24.0,
                11.0,
                700,
                &t.muted,
                &s("label").to_uppercase(),
            );
            let shown = shown_number(node, view);
            text(svg, x, r.y + 56.0, 26.0, 700, &t.text, &shown);
            let trend = s("trend");
            if !trend.is_empty() {
                x += shown.chars().count() as f64 * 26.0 * 0.66 + 12.0;
                let color = if trend.starts_with('-') {
                    &t.bad
                } else {
                    &t.good
                };
                text(svg, x, r.y + 55.0, 12.0, 700, color, trend);
            }
            if let Some(q) = view.quality.filter(|q| *q != DataQuality::Live) {
                text_end(
                    svg,
                    r.right() - 14.0,
                    r.bottom() - 10.0,
                    9.0,
                    700,
                    tone_color(t, &q.label().to_lowercase()),
                    q.label(),
                );
            }
        }
        Kind::Status | Kind::SourceBadge => {
            let label = view.text.clone().unwrap_or_else(|| s("label").to_owned());
            let color = tone_color(t, s("tone"));
            let w = crate::layout::chip_width(&label, 12.0).min(r.width);
            let chip = Rect::new(r.x, r.y, w, r.height);
            rect(svg, chip, r.height / 2.0, &t.surface_alt);
            let _ = write!(
                svg,
                r#"<circle cx="{:.1}" cy="{:.1}" r="4" fill="{color}"/>"#,
                chip.x + 12.0,
                chip.y + r.height / 2.0
            );
            text(
                svg,
                chip.x + 20.0,
                chip.y + r.height / 2.0 + 4.0,
                12.0,
                600,
                &t.text,
                &label,
            );
        }
        Kind::Table => paint_table(svg, node, view, r, t),
        Kind::Input => paint_input(svg, node, view, r, t),
        Kind::Divider => {
            let _ = write!(
                svg,
                r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="1" fill="{}"/>"#,
                r.x, r.y, r.width, t.surface_alt
            );
        }
        Kind::Icon => {
            let color = if s("color").is_empty() {
                t.accent.as_str()
            } else {
                s("color")
            };
            icon(
                svg,
                s("name"),
                r.x,
                r.y,
                r.width.min(r.height),
                color,
                appear,
            );
        }
        Kind::Meter | Kind::Progress => {
            let label = s("label");
            let f = fraction(node, view);
            if !label.is_empty() {
                text(svg, r.x, r.y + 12.0, 12.0, 600, &t.muted, label);
                text_end(
                    svg,
                    r.right(),
                    r.y + 12.0,
                    12.0,
                    700,
                    &t.text,
                    &shown_number(node, view),
                );
            }
            let bar = Rect::new(r.x, r.bottom() - 10.0, r.width, 8.0);
            rect(svg, bar, 4.0, &t.surface_alt);
            rect(
                svg,
                Rect::new(bar.x, bar.y, bar.width * f, bar.height),
                4.0,
                &t.accent,
            );
        }
        Kind::Sparkline => {
            let values = view.series.clone().unwrap_or_default();
            if !values.is_empty() {
                let chart = Chart::sparkline(values)
                    .size(r.width, r.height)
                    .smooth(true);
                embed(svg, chart.to_svg_with(&t.chart), r.x, r.y);
            }
        }
        Kind::Chart => {
            rect(svg, r, t.radius, &t.surface);
            let title = s("title");
            let top = if title.is_empty() { 8.0 } else { 34.0 };
            if !title.is_empty() {
                text(svg, r.x + 16.0, r.y + 24.0, 13.0, 700, &t.text, title);
            }
            let labels: Vec<String> = node
                .get("labels")
                .and_then(Json::as_arr)
                .map(|a| {
                    a.iter()
                        .filter_map(Json::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let values = view.series.clone().unwrap_or_default();
            let name = s("series_name");
            let base = match s("chart") {
                "bar" => Chart::bar(),
                "line" => Chart::line(),
                "donut" => {
                    let mut c = Chart::donut();
                    for (i, v) in values.iter().enumerate() {
                        c = c.slice(labels.get(i).cloned().unwrap_or_default(), *v);
                    }
                    c
                }
                _ => Chart::area(),
            };
            let chart = if s("chart") == "donut" {
                base
            } else {
                base.series(name, values)
                    .labels(labels)
                    .smooth(true)
                    .legend(false)
            };
            let chart = chart.size((r.width - 8.0).max(1.0), (r.height - top - 4.0).max(1.0));
            embed(svg, chart.to_svg_with(&t.chart), r.x + 4.0, r.y + top);
        }
        Kind::ArcMeter => {
            let min = node.num_prop("min").unwrap_or(0.0);
            let max = node.num_prop("max").unwrap_or(100.0);
            let mut chart = Chart::gauge(view.number.unwrap_or(min), min, max)
                .size(r.width, r.height)
                .unit(s("unit"));
            if !s("label").is_empty() {
                chart = chart.labels([s("label")]);
            }
            embed(svg, chart.to_svg_with(&t.chart), r.x, r.y);
        }
        Kind::Action => {
            let variant = s("variant");
            let (fill, ink) = match variant {
                "secondary" => (t.surface_alt.as_str(), t.text.as_str()),
                "danger" => (t.bad.as_str(), t.on_accent.as_str()),
                _ => (t.accent.as_str(), t.on_accent.as_str()),
            };
            rect(svg, r, r.height / 2.0, fill);
            // Armed (waiting for the confirming press): fade to the warning
            // colour, and show the `confirm` text.
            let ink = if view.armed > 0.0 && variant != "danger" {
                let _ = write!(svg, "<g opacity=\"{:.3}\">", view.armed.clamp(0.0, 1.0));
                rect(svg, r, r.height / 2.0, &t.bad);
                svg.push_str("</g>");
                if view.armed > 0.5 {
                    t.on_accent.as_str()
                } else {
                    ink
                }
            } else {
                ink
            };
            let label = crate::interact::button_label(node);
            let has_icon = !s("icon").is_empty();
            let content_w = text_width(label, 14.0) * 1.2 + if has_icon { 24.0 } else { 0.0 };
            let mut x = r.x + (r.width - content_w) / 2.0;
            if has_icon {
                icon(
                    svg,
                    s("icon"),
                    x,
                    r.y + (r.height - 18.0) / 2.0,
                    18.0,
                    ink,
                    appear,
                );
                x += 24.0;
            }
            text(svg, x, r.y + r.height / 2.0 + 5.0, 14.0, 700, ink, label);
        }
        Kind::RowItem => {
            let mut x = r.x + 12.0;
            if !s("icon").is_empty() {
                rect(
                    svg,
                    Rect::new(x, r.y + (r.height - 32.0) / 2.0, 32.0, 32.0),
                    9.0,
                    &t.surface_alt,
                );
                icon(
                    svg,
                    s("icon"),
                    x + 7.0,
                    r.y + (r.height - 18.0) / 2.0,
                    18.0,
                    &t.accent,
                    appear,
                );
                x += 44.0;
            }
            let has_sub = !s("subtitle").is_empty();
            let y = if has_sub {
                r.y + r.height / 2.0 - 2.0
            } else {
                r.y + r.height / 2.0 + 5.0
            };
            text(svg, x, y, 14.0, 600, &t.text, s("title"));
            if has_sub {
                text(svg, x, y + 17.0, 12.0, 400, &t.muted, s("subtitle"));
            }
            let trailing = view
                .text
                .clone()
                .or_else(|| view.number.map(|_| shown_number(node, view)));
            if let Some(v) = trailing {
                text_end(
                    svg,
                    r.right() - 14.0,
                    r.y + r.height / 2.0 + 5.0,
                    13.0,
                    700,
                    &t.text,
                    &v,
                );
            }
            let _ = write!(
                svg,
                r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="1" fill="{}"/>"#,
                r.x + 12.0,
                r.bottom() - 1.0,
                (r.width - 24.0).max(0.0),
                t.surface_alt
            );
        }
        Kind::Toggle => {
            let on = view
                .boolean
                .or_else(|| node.get("on").and_then(Json::as_bool))
                .unwrap_or(false);
            text(
                svg,
                r.x,
                r.y + r.height / 2.0 + 5.0,
                14.0,
                500,
                &t.text,
                s("label"),
            );
            let track = Rect::new(r.right() - 46.0, r.y + (r.height - 26.0) / 2.0, 46.0, 26.0);
            rect(
                svg,
                track,
                13.0,
                if on { &t.accent } else { &t.surface_alt },
            );
            let knob_x = if on {
                track.right() - 13.0
            } else {
                track.x + 13.0
            };
            let _ = write!(
                svg,
                r#"<circle cx="{knob_x:.1}" cy="{:.1}" r="10" fill="{}"/>"#,
                track.y + 13.0,
                if on { &t.on_accent } else { &t.muted }
            );
        }
        Kind::Slider | Kind::Stepper => {
            let f = fraction(node, view);
            text(svg, r.x, r.y + 14.0, 13.0, 500, &t.text, s("label"));
            text_end(
                svg,
                r.right(),
                r.y + 14.0,
                13.0,
                700,
                &t.muted,
                &shown_number(node, view),
            );
            if kind == Kind::Slider {
                let track = Rect::new(r.x, r.bottom() - 12.0, r.width, 6.0);
                rect(svg, track, 3.0, &t.surface_alt);
                rect(
                    svg,
                    Rect::new(track.x, track.y, track.width * f, 6.0),
                    3.0,
                    &t.accent,
                );
                let _ = write!(
                    svg,
                    r#"<circle cx="{:.1}" cy="{:.1}" r="9" fill="{}" stroke="{}" stroke-width="3"/>"#,
                    track.x + track.width * f,
                    track.y + 3.0,
                    t.surface,
                    t.accent
                );
            }
        }
        Kind::Tabs | Kind::Choice => {
            let key = if kind == Kind::Tabs { "tabs" } else { "items" };
            let items: Vec<&str> = node
                .get(key)
                .and_then(Json::as_arr)
                .map(|a| a.iter().filter_map(Json::as_str).collect())
                .unwrap_or_default();
            let selected = view.text.clone().unwrap_or_default();
            rect(svg, r, r.height / 2.0, &t.surface_alt);
            let n = items.len().max(1) as f64;
            let w = r.width / n;
            for (i, item) in items.iter().enumerate() {
                let cell = Rect::new(r.x + w * i as f64 + 3.0, r.y + 3.0, w - 6.0, r.height - 6.0);
                let active = *item == selected;
                if active {
                    rect(svg, cell, cell.height / 2.0, &t.surface);
                }
                text_mid(
                    svg,
                    cell.x + cell.width / 2.0,
                    cell.y + cell.height / 2.0 + 5.0,
                    13.0,
                    if active { 700 } else { 500 },
                    if active { &t.text } else { &t.muted },
                    item,
                );
            }
        }
        Kind::Toast | Kind::Error | Kind::Empty | Kind::Loading => {
            let color = match kind {
                Kind::Error => t.bad.as_str(),
                Kind::Toast => t.accent.as_str(),
                _ => t.muted.as_str(),
            };
            rect(svg, r, t.radius, &t.surface);
            let _ = write!(
                svg,
                r#"<rect x="{:.1}" y="{:.1}" width="4" height="{:.1}" rx="2" fill="{color}"/>"#,
                r.x,
                r.y + 8.0,
                (r.height - 16.0).max(0.0)
            );
            let message = [s("message"), s("title"), s("label")]
                .into_iter()
                .find(|m| !m.is_empty())
                .unwrap_or(match kind {
                    Kind::Loading => "Loading…",
                    Kind::Empty => "Nothing here yet",
                    _ => "",
                });
            text(
                svg,
                r.x + 18.0,
                r.y + r.height / 2.0 + 5.0,
                14.0,
                500,
                &t.text,
                message,
            );
        }
        Kind::CodePreview | Kind::Terminal => {
            rect(svg, r, 10.0, "#0b0f17");
            let content = view.text.clone().unwrap_or_else(|| s("content").to_owned());
            for (i, line) in content
                .lines()
                .take(((r.height - 16.0) / 18.0).max(0.0) as usize)
                .enumerate()
            {
                let _ = write!(
                    svg,
                    r##"<text x="{:.1}" y="{:.1}" font-size="13" font-family="DejaVu Sans Mono, monospace" fill="#c9d4ea">{}</text>"##,
                    r.x + 14.0,
                    r.y + 24.0 + i as f64 * 18.0,
                    esc(line)
                );
            }
        }
        Kind::PinControl | Kind::Unknown | Kind::Dialog => {}
    }
    if let Some(d) = drawing {
        d.close(svg, &prefix, &id, outline_radius(kind, r, t), r, t);
    }
    svg.push_str("</g>");
    for child in &node.children {
        if doc.kind_of(child) != Kind::Dialog {
            paint_node(doc, child, views, t, svg, order);
        }
    }
}

#[cfg(feature = "motion")]
mod scene;
#[cfg(feature = "motion")]
pub use scene::Scene;

#[cfg(test)]
mod drawing_tests {
    use super::{point_on_outline, Rect};

    #[test]
    fn the_pen_walks_the_outline_clockwise() {
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        let close = |(x, y): (f64, f64), (ex, ey): (f64, f64)| {
            assert!(
                (x - ex).abs() < 1e-6 && (y - ey).abs() < 1e-6,
                "({x}, {y}) != ({ex}, {ey})"
            );
        };
        // Square corners: the perimeter is 280.
        close(point_on_outline(r, 0.0, 0.0), (0.0, 0.0));
        close(point_on_outline(r, 0.0, 100.0), (100.0, 0.0));
        close(point_on_outline(r, 0.0, 140.0), (100.0, 40.0));
        close(point_on_outline(r, 0.0, 240.0), (0.0, 40.0));
        // Rounded: start after the corner, and pass through the arc.
        close(point_on_outline(r, 10.0, 0.0), (10.0, 0.0));
        let quarter = std::f64::consts::FRAC_PI_2 * 10.0;
        close(point_on_outline(r, 10.0, 80.0 + quarter), (100.0, 10.0));
    }
}
