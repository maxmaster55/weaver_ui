//! Lays out a desktop-profile document, reports the layout to `TileMotion`,
//! and draws each motion frame with egui as a plain canvas. egui's own
//! animation is not used: every movement comes from `TileMotion`.

use crate::model::Shared;
use crate::theme::{Corners, Theme};
use eframe::egui::{
    self, epaint::TextShape, text::Fonts, Color32, FontFamily, FontId, Galley, Key, Pos2,
    Rect as ERect, Stroke, Vec2 as EVec2, ViewportCommand,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use weaver_genui::draw::{self, Phases};
use weaver_genui::motion::{NodeFrame, Rect};
use weaver_genui::tiles::Interaction;
use weaver_genui::{Json, Node};

/// Window margin around the document.
pub const MARGIN: f32 = 16.0;
const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 6.0;
const CARD_PAD_X: f32 = 16.0;
const CARD_PAD_Y: f32 = 14.0;
/// Corner radius of cards and of buttons (pixel corners step from these).
const CARD_RADIUS: f32 = 14.0;
const BUTTON_RADIUS: f32 = 8.0;
const MAX_LINES: usize = 40;

fn state_color(t: &Theme, state: &str) -> Color32 {
    match state {
        "running" => t.working,
        "waiting" | "attention" => t.attention,
        "done" => t.ok,
        "failed" => t.fault,
        _ => t.soft,
    }
}

fn tone_color(t: &Theme, tone: &str) -> Color32 {
    match tone {
        "success" => t.ok,
        "warning" => t.attention,
        "danger" => t.fault,
        "muted" => t.soft,
        _ => t.text,
    }
}

// ---------------------------------------------------------------------------
// Leaf content: one description used both to measure and to draw.
// ---------------------------------------------------------------------------

enum Item {
    Text(Pos2, Arc<Galley>),
    Fill(ERect, Color32, f32),
    /// Track rect, filled fraction, colour, indeterminate.
    Bar(ERect, f32, Color32, bool),
    /// A control: box, action, label, style.
    Button(ERect, &'static str, Arc<Galley>, &'static str),
    /// A switch: box, on.
    Switch(ERect, bool),
    /// A weaver-charts SVG, rasterised (and cached) at draw time.
    Svg(ERect, Arc<String>),
    /// A stroked polyline in leaf coordinates.
    Seg(Vec<Pos2>, Color32, f32),
    /// A filled triangle (arrow heads).
    Tri([Pos2; 3], Color32),
    /// An outlined, filled box: rect, fill, outline.
    Frame(ERect, Color32, Color32),
    /// A stroked arc: centre, radius, start and end angle (radians, 0 = 3
    /// o'clock, clockwise), width, colour. Round caps.
    Arc(Pos2, f32, f32, f32, f32, Color32),
    /// Something the pointer can hover (tooltip, highlight) and, with a
    /// `select` action, click: zone, item index, tooltip, marker point.
    Region(Zone, usize, Option<Arc<Galley>>, Option<Pos2>, bool),
}

#[derive(Clone, Copy)]
enum Zone {
    Rect(ERect),
    /// Centre, inner and outer radius, start and end angle.
    Ring(Pos2, f32, f32, f32, f32),
}

impl Zone {
    fn contains(&self, p: Pos2) -> bool {
        match *self {
            Zone::Rect(r) => r.contains(p),
            Zone::Ring(c, r0, r1, a0, a1) => {
                let d = p - c;
                let r = d.length();
                let mut a = d.y.atan2(d.x);
                while a < a0 {
                    a += std::f32::consts::TAU;
                }
                r >= r0 && r <= r1 && a <= a1
            }
        }
    }
    fn map(&self, map: &dyn Fn(Pos2) -> Pos2) -> Zone {
        match *self {
            Zone::Rect(r) => Zone::Rect(ERect::from_min_max(map(r.min), map(r.max))),
            Zone::Ring(c, r0, r1, a0, a1) => {
                let k = (map(c + EVec2::X) - map(c)).x;
                Zone::Ring(map(c), r0 * k, r1 * k, a0, a1)
            }
        }
    }
    fn bounds(&self) -> ERect {
        match *self {
            Zone::Rect(r) => r,
            Zone::Ring(c, _, r1, _, _) => ERect::from_center_size(c, EVec2::splat(2.0 * r1)),
        }
    }
}

fn has_action(node: &Node, on: &str) -> bool {
    node.actions
        .as_ref()
        .and_then(Json::as_arr)
        .is_some_and(|a| {
            a.iter()
                .any(|x| x.get("on").and_then(Json::as_str) == Some(on))
        })
}

fn path_points(cmds: &[weaver_charts::PathCmd]) -> Vec<Pos2> {
    use weaver_charts::PathCmd as P;
    cmds.iter()
        .filter_map(|c| match *c {
            P::MoveTo(x, y) | P::LineTo(x, y) | P::CubicTo(_, _, _, _, x, y) => {
                Some(Pos2::new(x as f32, y as f32))
            }
            _ => None,
        })
        .collect()
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The system theme as a weaver-charts theme: transparent background, theme
/// colours for grid, labels and series, and the font the SVG raster loads.
fn chart_theme(t: &Theme) -> weaver_charts::Theme {
    weaver_charts::Theme {
        background: None,
        grid: hex(t.line),
        axis: hex(t.line),
        label: hex(t.soft),
        track: hex(t.raised),
        value: hex(t.text),
        series: [t.accent, t.ok, t.attention, t.working, t.fault, t.soft]
            .iter()
            .map(|c| hex(*c))
            .collect(),
        font: crate::svg::family(t),
    }
}

/// A chart's hover/click region: the zone, its index, its label and where
/// its tooltip points.
type ChartZone = (Zone, usize, String, Option<Pos2>);

/// A chart node as SVG (weaver-charts, without the centre text of donuts,
/// which is drawn natively), plus hover/click regions in chart coordinates.
fn chart_parts(
    cx: &Cx,
    node: &Node,
    w: f32,
    h: f32,
) -> (String, Vec<ChartZone>, Option<(String, String)>) {
    let series: Vec<f64> = prop(node, "series")
        .and_then(Json::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(Json::as_f64)
                .filter(|v| v.is_finite())
                .collect()
        })
        .unwrap_or_default();
    let labels: Vec<String> = prop(node, "labels")
        .and_then(Json::as_arr)
        .map(|a| a.iter().map(scalar).collect())
        .unwrap_or_default();
    let unit = prop_str(node, "unit");
    let name_of = |i: usize| {
        labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("#{}", i + 1))
    };
    let kind = prop_str(node, "kind");
    let chart = match kind {
        "donut" => {
            let mut c = weaver_charts::Chart::donut();
            for (i, v) in series.iter().enumerate() {
                c = c.slice(name_of(i), *v);
            }
            c
        }
        _ => {
            let base = match kind {
                "bar" => weaver_charts::Chart::bar(),
                "area" => weaver_charts::Chart::area(),
                _ => weaver_charts::Chart::line(),
            };
            base.series(prop_str(node, "label").to_owned(), series.clone())
                .labels(labels.clone())
                .legend(false)
                .smooth(cx.t.radius > 0.0)
        }
    }
    .size(w.max(1.0) as f64, h.max(1.0) as f64);
    let mut shapes = chart.shapes();
    let mut regions = Vec::new();
    let mut centre = None;
    let tip = |i: usize| {
        format!(
            "{}  {} {}",
            name_of(i),
            series.get(i).map_or(String::new(), |v| fmt_value(*v, *v)),
            unit
        )
        .trim()
        .to_owned()
    };
    match kind {
        "donut" => {
            shapes.retain(|s| !matches!(s, weaver_charts::Shape::Text { .. }));
            let total: f64 = series.iter().map(|v| v.max(0.0)).sum();
            let (c, outer) = (Pos2::new(w / 2.0, h / 2.0), w.min(h) / 2.0 - 6.0);
            let mut a = -std::f32::consts::FRAC_PI_2;
            for (i, v) in series.iter().enumerate() {
                if total <= 0.0 || *v <= 0.0 {
                    continue;
                }
                let sweep = (std::f64::consts::TAU * v / total) as f32;
                let pct = 100.0 * v / total;
                regions.push((
                    Zone::Ring(c, outer * 0.62, outer, a, a + sweep),
                    i,
                    format!("{}  {:.1}%", tip(i), pct),
                    None,
                ));
                a += sweep;
            }
            if let Some((i, top)) = series.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
                if total > 0.0 {
                    centre = Some((format!("{:.0}%", 100.0 * top / total), name_of(i)));
                }
            }
        }
        "bar" => {
            let bars: Vec<ERect> = shapes
                .iter()
                .filter_map(|s| match *s {
                    weaver_charts::Shape::Rect {
                        x,
                        y,
                        width,
                        height,
                        role: weaver_charts::Role::SeriesFill(_),
                        ..
                    } => Some(ERect::from_min_size(
                        Pos2::new(x as f32, y as f32),
                        EVec2::new(width as f32, height as f32),
                    )),
                    _ => None,
                })
                .collect();
            for (i, r) in bars.into_iter().enumerate() {
                regions.push((
                    Zone::Rect(ERect::from_x_y_ranges(r.x_range(), 0.0..=r.max.y)),
                    i,
                    tip(i),
                    None,
                ));
            }
        }
        _ => {
            let pts = shapes
                .iter()
                .find_map(|s| match s {
                    weaver_charts::Shape::Path {
                        cmds,
                        role: weaver_charts::Role::SeriesStroke(0),
                        ..
                    } => Some(path_points(cmds)),
                    _ => None,
                })
                .unwrap_or_default();
            if pts.len() == series.len() {
                for (i, p) in pts.iter().enumerate() {
                    let l = if i == 0 {
                        p.x - 8.0
                    } else {
                        (pts[i - 1].x + p.x) / 2.0
                    };
                    let r = if i + 1 == pts.len() {
                        p.x + 8.0
                    } else {
                        (pts[i + 1].x + p.x) / 2.0
                    };
                    regions.push((
                        Zone::Rect(ERect::from_x_y_ranges(l..=r, 0.0..=h)),
                        i,
                        tip(i),
                        Some(*p),
                    ));
                }
            }
        }
    }
    (
        weaver_charts::to_svg(&shapes, w as f64, h as f64, &chart_theme(cx.t)),
        regions,
        centre,
    )
}

fn prop<'a>(node: &'a Node, key: &str) -> Option<&'a Json> {
    node.props.get(key)
}
fn prop_str<'a>(node: &'a Node, key: &str) -> &'a str {
    prop(node, key).and_then(Json::as_str).unwrap_or("")
}
fn prop_num(node: &Node, key: &str) -> Option<f64> {
    prop(node, key).and_then(Json::as_f64)
}
fn scalar(json: &Json) -> String {
    match json {
        Json::Str(s) => s.clone(),
        Json::Num(n) => fmt_value(*n, *n),
        Json::Bool(b) => b.to_string(),
        Json::Null => "—".into(),
        _ => String::new(),
    }
}

fn fmt_value(v: f64, target: f64) -> String {
    if target.fract() == 0.0 && target.abs() < 1e15 {
        let n = v.round() as i64;
        let digits = n.unsigned_abs().to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        if n < 0 {
            out.insert(0, '-');
        }
        out
    } else if v.abs() >= 1e15 {
        format!("{v:e}")
    } else {
        format!("{v:.2}")
    }
}

struct Cx<'a> {
    fonts: &'a Fonts,
    t: &'a Theme,
}

impl Cx<'_> {
    fn heading(
        &self,
        text: impl Into<String>,
        size: f32,
        color: Color32,
        wrap: f32,
    ) -> Arc<Galley> {
        self.fonts.layout(
            text.into(),
            FontId::new(size, FontFamily::Name("heading".into())),
            color,
            // Narrow row columns can leave a negative width.
            wrap.max(10.0),
        )
    }
    fn text(&self, text: impl Into<String>, size: f32, color: Color32, wrap: f32) -> Arc<Galley> {
        self.fonts.layout(
            text.into(),
            FontId::new(size, FontFamily::Proportional),
            color,
            // Narrow row columns can leave a negative width.
            wrap.max(10.0),
        )
    }
    /// Small labels and buttons: the theme's label face.
    fn label(&self, text: impl Into<String>, size: f32, color: Color32, wrap: f32) -> Arc<Galley> {
        self.fonts.layout(
            text.into(),
            FontId::new(size, FontFamily::Name("label".into())),
            color,
            wrap.max(10.0),
        )
    }
    /// Big numbers: the theme's number face, at its scale.
    fn number(&self, text: impl Into<String>, size: f32, color: Color32, wrap: f32) -> Arc<Galley> {
        self.fonts.layout(
            text.into(),
            FontId::new(
                size * self.t.number_scale,
                FontFamily::Name("number".into()),
            ),
            color,
            wrap.max(10.0),
        )
    }
    fn mono(&self, text: impl Into<String>, size: f32, color: Color32, wrap: f32) -> Arc<Galley> {
        self.fonts.layout(
            text.into(),
            FontId::new(size * self.t.number_scale, FontFamily::Monospace),
            color,
            // Narrow row columns can leave a negative width.
            wrap.max(10.0),
        )
    }
}

/// The items of leaf `node` laid out in width `w`, and its height. `value`
/// is the animated `(value, target)` when drawing.
fn leaf(cx: &Cx, node: &Node, w: f32, value: Option<(f64, f64)>) -> (Vec<Item>, f32) {
    let mut items = Vec::new();
    let (pad_x, pad_y) = pads(cx.t, node);
    let cw = (w - 2.0 * pad_x).max(10.0);
    let x = pad_x;
    let mut y = pad_y;
    let put = |items: &mut Vec<Item>, y: &mut f32, x: f32, g: Arc<Galley>, gap: f32| {
        let h = g.size().y;
        items.push(Item::Text(Pos2::new(x, *y), g));
        *y += h + gap;
    };
    let num_value = || {
        value.unwrap_or_else(|| {
            let v = prop_num(node, "value").unwrap_or(0.0);
            (v, v)
        })
    };
    let title = |items: &mut Vec<Item>, y: &mut f32, key: &str| {
        let t = prop_str(node, key);
        if !t.is_empty() {
            put(items, y, x, cx.text(t, 12.0, cx.t.soft, cw), 4.0);
        }
    };
    match node.type_id.as_str() {
        "heading" => put(
            &mut items,
            &mut y,
            x,
            cx.heading(prop_str(node, "text"), 20.0, cx.t.heading, cw),
            0.0,
        ),
        "text" | "markdown" => {
            let g = cx.text(
                prop_str(node, "text"),
                14.0,
                tone_color(cx.t, prop_str(node, "tone")),
                cw,
            );
            put(&mut items, &mut y, x, g, 0.0);
        }
        "status" => {
            let label = cx.label(prop_str(node, "label"), 11.0, cx.t.soft, cw);
            let state = prop_str(node, "state");
            let color = state_color(cx.t, state);
            let pill = cx.label(state, 11.0, color, f32::INFINITY);
            let line = 20.0;
            let lw = label.size().x;
            items.push(Item::Text(
                Pos2::new(x, y + (line - label.size().y) / 2.0),
                label,
            ));
            let pr = ERect::from_min_size(
                Pos2::new(x + lw + 8.0, y),
                EVec2::new(pill.size().x + 16.0, line),
            );
            items.push(Item::Fill(pr, color.gamma_multiply(0.18), 10.0));
            items.push(Item::Text(
                Pos2::new(pr.min.x + 8.0, y + (line - pill.size().y) / 2.0),
                pill,
            ));
            y += line;
            let detail = prop_str(node, "detail");
            if !detail.is_empty() {
                y += 4.0;
                put(
                    &mut items,
                    &mut y,
                    x,
                    cx.text(detail, 13.0, cx.t.soft, cw),
                    0.0,
                );
            }
        }
        "value" => {
            put(
                &mut items,
                &mut y,
                x,
                cx.label(prop_str(node, "label"), 11.0, cx.t.soft, cw),
                2.0,
            );
            let shown = match prop(node, "value") {
                Some(Json::Num(_)) => {
                    let (v, target) = num_value();
                    fmt_value(v, target)
                }
                Some(other) => scalar(other),
                None => String::new(),
            };
            let unit = prop_str(node, "unit");
            let text = if unit.is_empty() {
                shown
            } else {
                format!("{shown} {unit}")
            };
            put(
                &mut items,
                &mut y,
                x,
                cx.number(text, 24.0, cx.t.text, cw),
                0.0,
            );
        }
        "progress" | "meter" => {
            let indeterminate = prop(node, "indeterminate").and_then(Json::as_bool) == Some(true)
                || (node.type_id == "progress" && prop(node, "value").is_none());
            let (v, target) = num_value();
            let (lo, hi) = if node.type_id == "meter" {
                (
                    prop_num(node, "min").unwrap_or(0.0),
                    prop_num(node, "max").unwrap_or(100.0),
                )
            } else {
                (0.0, 1.0)
            };
            let t = if hi > lo {
                ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let unit = prop_str(node, "unit");
            let readout = if indeterminate {
                String::new()
            } else if node.type_id == "meter" {
                let n = fmt_value(v, target);
                if unit.is_empty() {
                    n
                } else {
                    format!("{n} {unit}")
                }
            } else {
                format!("{:.0}%", t * 100.0)
            };
            let pct = cx.number(readout, 12.0, cx.t.text, f32::INFINITY);
            items.push(Item::Text(Pos2::new(x + cw - pct.size().x, y), pct));
            put(
                &mut items,
                &mut y,
                x,
                cx.label(prop_str(node, "label"), 11.0, cx.t.soft, cw - 60.0),
                5.0,
            );
            let color = if node.type_id == "meter" {
                cx.t.ok
            } else {
                cx.t.accent
            };
            items.push(Item::Bar(
                ERect::from_min_size(Pos2::new(x, y), EVec2::new(cw, 8.0)),
                t as f32,
                color,
                indeterminate,
            ));
            y += 8.0;
        }
        "steps" | "checklist" => {
            title(&mut items, &mut y, "title");
            let key = if node.type_id == "steps" {
                "steps"
            } else {
                "items"
            };
            let rows = prop(node, key).and_then(Json::as_arr).unwrap_or(&[]);
            for row in rows {
                let label = row.get("label").and_then(Json::as_str).unwrap_or("");
                let state = if node.type_id == "steps" {
                    row.get("state").and_then(Json::as_str).unwrap_or("pending")
                } else if row.get("done").and_then(Json::as_bool) == Some(true) {
                    "done"
                } else {
                    "pending"
                };
                let (mark, color) = match state {
                    "done" => ("✔", cx.t.ok),
                    "running" => ("▶", cx.t.accent),
                    "failed" => ("✖", cx.t.fault),
                    "skipped" => ("–", cx.t.soft),
                    _ => ("○", cx.t.soft),
                };
                items.push(Item::Text(
                    Pos2::new(x, y + 2.0),
                    cx.text(mark, 12.0, color, f32::INFINITY),
                ));
                let dim = matches!(state, "pending" | "skipped");
                let g = cx.text(
                    label,
                    14.0,
                    if dim { cx.t.soft } else { cx.t.text },
                    cw - 20.0,
                );
                put(&mut items, &mut y, x + 20.0, g, 3.0);
            }
            if !rows.is_empty() {
                y -= 3.0;
            }
        }
        "log" => {
            title(&mut items, &mut y, "title");
            let lines: Vec<&str> = prop(node, "lines")
                .and_then(Json::as_arr)
                .map(|a| a.iter().filter_map(Json::as_str).collect())
                .unwrap_or_default();
            let start = lines.len().saturating_sub(8);
            let g = cx.mono(lines[start..].join("\n"), 11.5, cx.t.soft, cw - 12.0);
            let h = g.size().y + 10.0;
            items.push(Item::Fill(
                ERect::from_min_size(Pos2::new(x, y), EVec2::new(cw, h)),
                cx.t.inset,
                5.0,
            ));
            items.push(Item::Text(Pos2::new(x + 6.0, y + 5.0), g));
            y += h;
        }
        "diff" => {
            title(&mut items, &mut y, "title");
            let text = prop_str(node, "text");
            let top = y;
            y += 5.0;
            let mut fills = Vec::new();
            for line in text.lines().take(MAX_LINES) {
                let color = if line.starts_with("+++") || line.starts_with("---") {
                    cx.t.soft
                } else if line.starts_with('+') {
                    cx.t.ok
                } else if line.starts_with('-') {
                    cx.t.fault
                } else if line.starts_with("@@") {
                    cx.t.accent
                } else {
                    cx.t.soft
                };
                let g = cx.mono(line, 11.5, color, cw - 12.0);
                fills.push(Item::Text(Pos2::new(x + 6.0, y), g.clone()));
                y += g.size().y;
            }
            y += 5.0;
            items.push(Item::Fill(
                ERect::from_min_max(Pos2::new(x, top), Pos2::new(x + cw, y)),
                cx.t.inset,
                5.0,
            ));
            items.extend(fills);
        }
        "kv" => {
            let rows = prop(node, "rows").and_then(Json::as_arr).unwrap_or(&[]);
            for row in rows {
                let label = cx.text(
                    row.get("label").and_then(Json::as_str).unwrap_or(""),
                    13.0,
                    cx.t.soft,
                    cw * 0.4,
                );
                let value = cx.text(
                    row.get("value").map(scalar).unwrap_or_default(),
                    13.0,
                    cx.t.text,
                    cw * 0.6 - 8.0,
                );
                let h = label.size().y.max(value.size().y);
                items.push(Item::Text(Pos2::new(x, y), label));
                items.push(Item::Text(Pos2::new(x + cw * 0.4 + 8.0, y), value));
                y += h + 3.0;
            }
            if !rows.is_empty() {
                y -= 3.0;
            }
        }
        "table" => {
            let columns: Vec<&str> = prop(node, "columns")
                .and_then(Json::as_arr)
                .map(|a| a.iter().filter_map(Json::as_str).collect())
                .unwrap_or_default();
            let n = columns.len().max(1) as f32;
            let col_w = cw / n;
            let mut row_h = 0.0f32;
            for (i, c) in columns.iter().enumerate() {
                let g = cx.label(*c, 11.0, cx.t.soft, col_w - 6.0);
                row_h = row_h.max(g.size().y);
                items.push(Item::Text(Pos2::new(x + i as f32 * col_w, y), g));
            }
            y += row_h + 4.0;
            items.push(Item::Fill(
                ERect::from_min_size(Pos2::new(x, y - 2.0), EVec2::new(cw, 1.0)),
                cx.t.raised,
                0.0,
            ));
            for row in prop(node, "rows")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .take(MAX_LINES)
            {
                let cells = row.as_arr().unwrap_or(&[]);
                let mut h = 0.0f32;
                for (i, cell) in cells.iter().enumerate().take(columns.len().max(1)) {
                    let g = cx.text(scalar(cell), 13.0, cx.t.text, col_w - 6.0);
                    h = h.max(g.size().y);
                    items.push(Item::Text(Pos2::new(x + i as f32 * col_w, y + 2.0), g));
                }
                y += h + 4.0;
            }
        }
        "gauge" => {
            // Drawn natively: the arc follows the animated value and the
            // number stays crisp while it counts.
            let (v, _) = num_value();
            let (min, max) = (
                prop_num(node, "min").unwrap_or(0.0),
                prop_num(node, "max").unwrap_or(100.0),
            );
            let h = 130.0;
            let c = Pos2::new(x + cw / 2.0, y + h / 2.0 + h * 0.06);
            let r = cw.min(h) / 2.0 - 12.0;
            let thick = r * 0.2;
            let (a0, sweep) = (0.75 * std::f32::consts::PI, 1.5 * std::f32::consts::PI);
            let f = if max > min {
                ((v - min) / (max - min)).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            items.push(Item::Arc(c, r, a0, a0 + sweep, thick, cx.t.raised));
            if f > 0.0 {
                items.push(Item::Arc(c, r, a0, a0 + sweep * f, thick, cx.t.accent));
            }
            let num = cx.number(
                format!(
                    "{}{}",
                    fmt_value(v, prop_num(node, "value").unwrap_or(v)),
                    prop_str(node, "unit")
                ),
                (r * 0.4).round(),
                cx.t.text,
                f32::INFINITY,
            );
            let lab = cx.label(prop_str(node, "label"), 10.0, cx.t.soft, r * 1.6);
            let ny = c.y - num.size().y * 0.62;
            items.push(Item::Text(
                Pos2::new(c.x - lab.size().x / 2.0, ny + num.size().y),
                lab,
            ));
            items.push(Item::Text(Pos2::new(c.x - num.size().x / 2.0, ny), num));
            y += h;
        }
        "chart" => {
            if prop_str(node, "kind") != "donut" {
                // Header: label on the left, the latest value on the right (trends only).
                let series = prop(node, "series")
                    .and_then(Json::as_arr)
                    .filter(|_| prop_str(node, "kind") != "bar");
                if let Some(last) = series.and_then(|a| a.iter().rev().find_map(Json::as_f64)) {
                    let r = cx.text(
                        format!("{} {}", fmt_value(last, last), prop_str(node, "unit")),
                        12.0,
                        cx.t.text,
                        f32::INFINITY,
                    );
                    items.push(Item::Text(Pos2::new(x + cw - r.size().x, y), r));
                }
                put(
                    &mut items,
                    &mut y,
                    x,
                    cx.label(prop_str(node, "label"), 11.0, cx.t.soft, cw - 80.0),
                    2.0,
                );
            }
            let h = 150.0;
            let (svg, regions, centre) = chart_parts(cx, node, cw, h);
            items.push(Item::Svg(
                ERect::from_min_size(Pos2::new(x, y), EVec2::new(cw, h)),
                Arc::new(svg),
            ));
            if let Some((big, small)) = centre {
                let c = Pos2::new(x + cw / 2.0, y + h / 2.0);
                let g = cx.number(big, 22.0, cx.t.text, f32::INFINITY);
                let l = cx.text(small, 11.0, cx.t.soft, 90.0);
                let top = c.y - (g.size().y + l.size().y) / 2.0;
                items.push(Item::Text(
                    Pos2::new(c.x - l.size().x / 2.0, top + g.size().y),
                    l,
                ));
                items.push(Item::Text(Pos2::new(c.x - g.size().x / 2.0, top), g));
            }
            let off = EVec2::new(x, y);
            for (zone, i, tip, mark) in regions {
                let zone = match zone {
                    Zone::Rect(r) => Zone::Rect(r.translate(off)),
                    Zone::Ring(c, r0, r1, a0, a1) => Zone::Ring(c + off, r0, r1, a0, a1),
                };
                items.push(Item::Region(
                    zone,
                    i,
                    Some(cx.text(tip, 12.0, cx.t.text, f32::INFINITY)),
                    mark.map(|p| p + off),
                    has_action(node, "select"),
                ));
            }
            y += h;
        }
        "diagram" => {
            title(&mut items, &mut y, "title");
            let nodes: Vec<String> = prop(node, "nodes")
                .and_then(Json::as_arr)
                .map(|a| a.iter().map(scalar).collect())
                .unwrap_or_default();
            let n = nodes.len().max(1) as f32;
            let gap = 26.0;
            let bw = (cw - (n - 1.0) * gap) / n;
            let across = prop_str(node, "direction") != "down" && bw >= 64.0;
            let ink = cx.t.soft;
            if across {
                let gs: Vec<_> = nodes
                    .iter()
                    .map(|t| cx.text(t.clone(), 13.0, cx.t.text, bw - 12.0))
                    .collect();
                let bh = gs.iter().map(|g| g.size().y).fold(0.0, f32::max) + 16.0;
                for (i, g) in gs.into_iter().enumerate() {
                    let bx = x + i as f32 * (bw + gap);
                    items.push(Item::Frame(
                        ERect::from_min_size(Pos2::new(bx, y), EVec2::new(bw, bh)),
                        cx.t.raised,
                        cx.t.line,
                    ));
                    items.push(Item::Region(
                        Zone::Rect(ERect::from_min_size(Pos2::new(bx, y), EVec2::new(bw, bh))),
                        i,
                        None,
                        None,
                        has_action(node, "select"),
                    ));
                    items.push(Item::Text(
                        Pos2::new(bx + (bw - g.size().x) / 2.0, y + (bh - g.size().y) / 2.0),
                        g,
                    ));
                    if i > 0 {
                        let my = y + bh / 2.0;
                        let (x0, x1) = (bx - gap + 3.0, bx - 3.0);
                        items.push(Item::Seg(
                            vec![Pos2::new(x0, my), Pos2::new(x1 - 6.0, my)],
                            ink,
                            1.5,
                        ));
                        items.push(Item::Tri(
                            [
                                Pos2::new(x1, my),
                                Pos2::new(x1 - 7.0, my - 4.5),
                                Pos2::new(x1 - 7.0, my + 4.5),
                            ],
                            ink,
                        ));
                    }
                }
                y += bh;
            } else {
                for (i, t) in nodes.iter().enumerate() {
                    if i > 0 {
                        let mx = x + cw / 2.0;
                        items.push(Item::Seg(
                            vec![Pos2::new(mx, y + 3.0), Pos2::new(mx, y + 13.0)],
                            ink,
                            1.5,
                        ));
                        items.push(Item::Tri(
                            [
                                Pos2::new(mx, y + 19.0),
                                Pos2::new(mx - 4.5, y + 12.0),
                                Pos2::new(mx + 4.5, y + 12.0),
                            ],
                            ink,
                        ));
                        y += 22.0;
                    }
                    let g = cx.text(t.clone(), 13.0, cx.t.text, cw - 16.0);
                    let bh = g.size().y + 14.0;
                    items.push(Item::Frame(
                        ERect::from_min_size(Pos2::new(x, y), EVec2::new(cw, bh)),
                        cx.t.raised,
                        cx.t.line,
                    ));
                    items.push(Item::Region(
                        Zone::Rect(ERect::from_min_size(Pos2::new(x, y), EVec2::new(cw, bh))),
                        i,
                        None,
                        None,
                        has_action(node, "select"),
                    ));
                    items.push(Item::Text(
                        Pos2::new(x + (cw - g.size().x) / 2.0, y + 7.0),
                        g,
                    ));
                    y += bh;
                }
            }
        }
        "button" => {
            let style = match prop_str(node, "style") {
                "danger" => "danger",
                "primary" => "primary",
                _ => "secondary",
            };
            let color = if style == "danger" {
                cx.t.fault
            } else if style == "primary" {
                cx.t.on_accent
            } else {
                cx.t.text
            };
            let g = cx.label(prop_str(node, "label"), 12.0, color, f32::INFINITY);
            let r = ERect::from_min_size(Pos2::new(x, y), EVec2::new(g.size().x + 28.0, 30.0));
            items.push(Item::Button(r, "press", g, style));
            y += 30.0;
        }
        "toggle" => {
            let on = prop(node, "on").and_then(Json::as_bool) == Some(true);
            items.push(Item::Switch(
                ERect::from_min_size(Pos2::new(x, y + 1.0), EVec2::new(34.0, 20.0)),
                on,
            ));
            let g = cx.text(prop_str(node, "label"), 14.0, cx.t.text, cw - 44.0);
            let h = g.size().y.max(22.0);
            items.push(Item::Text(
                Pos2::new(x + 44.0, y + (22.0 - g.size().y).max(0.0) / 2.0),
                g,
            ));
            y += h;
        }
        "approval" => {
            let top = y;
            put(
                &mut items,
                &mut y,
                x + 10.0,
                cx.text(prop_str(node, "title"), 14.5, cx.t.text, cw - 10.0),
                4.0,
            );
            let detail = prop_str(node, "detail");
            if !detail.is_empty() {
                put(
                    &mut items,
                    &mut y,
                    x + 10.0,
                    cx.text(detail, 13.0, cx.t.soft, cw - 10.0),
                    4.0,
                );
            }
            let command = prop_str(node, "command");
            if !command.is_empty() {
                let g = cx.mono(command, 11.5, cx.t.text, cw - 22.0);
                let r = ERect::from_min_size(
                    Pos2::new(x + 10.0, y),
                    EVec2::new(cw - 10.0, g.size().y + 8.0),
                );
                items.push(Item::Fill(r, cx.t.inset, 4.0));
                items.push(Item::Text(Pos2::new(x + 16.0, y + 4.0), g));
                y += r.height() + 8.0;
            }
            let half = (cw - 18.0) / 2.0;
            let approve = cx.label("Approve", 12.0, cx.t.on_accent, f32::INFINITY);
            let deny = cx.label("Deny", 12.0, cx.t.text, f32::INFINITY);
            items.push(Item::Button(
                ERect::from_min_size(Pos2::new(x + 10.0, y), EVec2::new(half, 30.0)),
                "approve",
                approve,
                "primary",
            ));
            items.push(Item::Button(
                ERect::from_min_size(Pos2::new(x + 18.0 + half, y), EVec2::new(half, 30.0)),
                "deny",
                deny,
                "secondary",
            ));
            y += 30.0;
            items.insert(
                0,
                Item::Fill(
                    ERect::from_min_max(Pos2::new(x, top), Pos2::new(x + 3.0, y)),
                    cx.t.attention,
                    1.5,
                ),
            );
        }
        other => {
            let text = ["label", "title", "text"]
                .iter()
                .map(|k| prop_str(node, k))
                .find(|t| !t.is_empty())
                .unwrap_or("");
            put(
                &mut items,
                &mut y,
                x,
                cx.text(format!("{other}  {text}"), 13.0, cx.t.soft, cw),
                0.0,
            );
        }
    }
    (items, y + pad_y)
}

/// Whether a leaf sits on a card (when the theme has cards): everything but
/// titles, prose and controls.
fn on_card(t: &Theme, node: &Node) -> bool {
    t.card.is_some()
        && !matches!(
            node.type_id.as_str(),
            "heading" | "text" | "markdown" | "button" | "toggle"
        )
}

/// A leaf's inner padding: roomier on a card.
fn pads(t: &Theme, node: &Node) -> (f32, f32) {
    if on_card(t, node) {
        (CARD_PAD_X, CARD_PAD_Y)
    } else {
        (PAD_X, PAD_Y)
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

fn gap(t: &Theme, node: &Node) -> f32 {
    let gap = match prop_str(node, "gap") {
        "none" => 0.0,
        "small" => 6.0,
        "large" => 16.0,
        _ => 10.0,
    };
    // Room for the hard shadow under cards.
    gap + t.shadow
}

fn padding(node: &Node) -> f32 {
    match prop_str(node, "padding") {
        "small" => 6.0,
        "medium" => 10.0,
        "large" => 16.0,
        _ => 0.0,
    }
}

fn is_container(node: &Node) -> bool {
    node.type_id == "column" || node.type_id == "row"
}

/// Lays out `node` at (`x`, `y`) in width `w`; returns its height.
fn lay(cx: &Cx, node: &Node, x: f32, y: f32, w: f32, out: &mut Vec<(String, ERect)>) -> f32 {
    let pad = padding(node);
    let h = if node.type_id == "row" {
        let n = node.children.len().max(1) as f32;
        let g = gap(cx.t, node);
        let cw = (w - 2.0 * pad - g * (n - 1.0)) / n;
        let mut h: f32 = 0.0;
        for (i, child) in node.children.iter().enumerate() {
            h = h.max(lay(
                cx,
                child,
                x + pad + i as f32 * (cw + g),
                y + pad,
                cw,
                out,
            ));
        }
        h + 2.0 * pad
    } else if node.type_id == "column" {
        let g = gap(cx.t, node);
        let mut cy = y + pad;
        for (i, child) in node.children.iter().enumerate() {
            if i > 0 {
                cy += g;
            }
            cy += lay(cx, child, x + pad, cy, w - 2.0 * pad, out);
        }
        cy + pad - y
    } else {
        leaf(cx, node, w, None).1
    };
    out.push((
        node.id.clone(),
        ERect::from_min_size(Pos2::new(x, y), EVec2::new(w, h)),
    ));
    h
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

struct Pressed {
    id: String,
    act: &'static str,
    rect: ERect,
    index: usize,
}

struct Hit {
    rect: ERect,
    id: String,
    act: &'static str,
    on: bool,
    /// Item index for `select`; the zone refines `rect` (donut slices).
    index: usize,
    zone: Option<Zone>,
}

impl Hit {
    fn contains(&self, p: Pos2) -> bool {
        self.rect.contains(p) && self.zone.is_none_or(|z| z.contains(p))
    }
}

#[derive(Default)]
pub struct View {
    sent: HashMap<String, Rect>,
    pressed: Option<Pressed>,
    hits: Vec<Hit>,
    confirm: Option<Value>,
    /// Where a press started while the confirm card was open. Only a press
    /// and release on the same answer count (so the release that opened the
    /// card, or a drag onto a button, does not answer it).
    confirm_press: Option<Pos2>,
    /// The height last asked of the compositor (set to the opening height).
    pub asked_height: f32,
    /// Scroll offset when the content is taller than the window.
    scroll: f32,
    /// Fit the window height to the content.
    pub auto_height: bool,
    /// The system theme; reloaded when its files change.
    pub theme: Theme,
    styled: bool,
    checked_at: f64,
    /// Rasterised chart SVGs.
    raster: crate::svg::Raster,
    /// The lesson renderer, for documents with state.
    lesson: crate::lesson::LessonView,
}

impl View {
    pub fn ui(&mut self, ctx: &egui::Context, shared: &Shared) {
        let (lock, cvar) = &**shared;
        // Follow the system theme: reload when its files change. Loading
        // may run fc-match, so do it before taking the model lock.
        let now = lock.lock().unwrap().now();
        if now - self.checked_at > 1.0 {
            self.checked_at = now;
            if self.theme.stale() {
                self.theme = Theme::load();
                self.styled = false;
            }
        }
        let mut m = lock.lock().unwrap();
        if m.repaint.is_none() {
            m.repaint = Some(ctx.clone());
        }
        if m.close_requested {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if !self.styled {
            self.styled = true;
            ctx.set_fonts(self.theme.fonts());
            ctx.set_visuals(visuals(&self.theme));
            m.motion.set_drawing(self.theme.drawing);
            m.motion.set_policy(if self.theme.motion {
                weaver_genui::motion::MotionPolicy::Full
            } else {
                weaver_genui::motion::MotionPolicy::Off
            });
            // egui installs the fonts next frame; lay out and draw then.
            self.sent.clear();
            ctx.request_repaint();
            return;
        }
        if m.lesson {
            let frame = self.lesson.ui(ctx, &mut m, &self.theme.name, now);
            drop(m);
            if frame.notify {
                cvar.notify_all();
            }
            self.fit_height(ctx, frame.content_height - 2.0 * MARGIN);
            if frame.animating || ctx.input(|i| i.pointer.any_down()) {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            return;
        }
        let t = self.theme.clone();
        let fonts = ctx.fonts(|f| f.clone());
        let cx = Cx {
            fonts: &fonts,
            t: &t,
        };
        let mut animating = false;
        let mut content_h = 0.0;
        let mut notify = false;

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(t.bg).inner_margin(MARGIN))
            .show(ctx, |ui| {
                let area = ui.max_rect();
                let Some(doc) = m.shown.as_ref() else {
                    ui.label(egui::RichText::new("waiting for a document…").color(t.soft));
                    return;
                };

                // Layout -> TileMotion (only what changed).
                let mut layout = Vec::new();
                content_h = lay(&cx, &doc.root, 0.0, 0.0, area.width(), &mut layout);
                // Content taller than the window scrolls (tiling compositors
                // may not let the window grow after it opened).
                let overflow = (content_h - area.height()).max(0.0);
                let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
                self.scroll = (self.scroll - wheel).clamp(0.0, overflow);
                if wheel != 0.0 && overflow > 0.0 {
                    ctx.request_repaint();
                }
                let origin = area.min - EVec2::new(0.0, self.scroll);
                // Forget nodes that left, so one re-inserted later with the
                // same rect still gets its layout.
                self.sent
                    .retain(|id, _| layout.iter().any(|(laid, _)| laid == id));
                for (id, r) in layout {
                    let rect = Rect::new(
                        r.min.x as f64,
                        r.min.y as f64,
                        r.width() as f64,
                        r.height() as f64,
                    );
                    if self.sent.get(&id) != Some(&rect) && m.motion.layout(&id, rect) {
                        self.sent.insert(id, rect);
                    }
                }

                // Pointer: press a control, release over it to activate.
                let (pos, down, up) = ctx.input(|i| {
                    (
                        i.pointer.interact_pos(),
                        i.pointer.primary_pressed(),
                        i.pointer.primary_released(),
                    )
                });
                if self.confirm.is_none() {
                    if down {
                        if let Some(hit) =
                            pos.and_then(|p| self.hits.iter().rfind(|h| h.contains(p)))
                        {
                            m.motion.press(&hit.id, true);
                            self.pressed = Some(Pressed {
                                id: hit.id.clone(),
                                act: hit.act,
                                rect: hit.rect,
                                index: hit.index,
                            });
                        } else {
                            // No title bar under niri: drag anywhere else
                            // to move the window.
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                    }
                    if let Some(pr) = &self.pressed {
                        let inside = pos.is_some_and(|p| pr.rect.contains(p));
                        if up || !inside {
                            let (id, act, index) = (pr.id.clone(), pr.act, pr.index);
                            m.motion.press(&id, false);
                            self.pressed = None;
                            if up && inside {
                                let on = self
                                    .hits
                                    .iter()
                                    .find(|h| h.id == id && h.act == act)
                                    .is_some_and(|h| h.on);
                                let interaction = match act {
                                    "approve" => Interaction::Approve,
                                    "deny" => Interaction::Deny,
                                    "toggle" => Interaction::Toggle(!on),
                                    "select" => Interaction::Select(index),
                                    _ => Interaction::Press,
                                };
                                self.confirm = m.interact(&id, interaction);
                                notify = true;
                            }
                        }
                    }
                }

                let frame = m.motion.tick(now);
                animating = frame.needs_frame;
                let painter = ui.painter_at(area);
                let hover = ctx.input(|i| i.pointer.hover_pos());
                let mut hits = Vec::new();
                for n in &frame.nodes {
                    if let Some(node) = m.motion.node(&n.id) {
                        let prev = m.motion.previous(&n.id);
                        self.draw(&cx, &painter, origin, n, node, prev, hover, &mut hits);
                    }
                }
                // Only the visible part of a scrolled control takes clicks.
                self.hits = hits
                    .into_iter()
                    .filter_map(|mut h: Hit| {
                        h.rect = h.rect.intersect(area);
                        (h.rect.is_positive()).then_some(h)
                    })
                    .collect();
                if overflow > 0.0 {
                    // A thin scroll indicator on the right edge.
                    let track = area.height();
                    let len = (track * area.height() / content_h).max(24.0);
                    let top = area.min.y + (track - len) * (self.scroll / overflow);
                    let bar = ERect::from_min_size(
                        Pos2::new(area.max.x + MARGIN / 2.0 - 2.0, top),
                        EVec2::new(3.0, len),
                    );
                    ui.painter().rect_filled(bar, 1.5 * t.radius, t.line);
                }
            });

        // Confirmation for actions that ask for it: a card drawn in the
        // theme, over the dimmed window.
        if let Some(event) = self.confirm.clone() {
            let name = event
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let node_id = event.get("node_id").and_then(Value::as_str).unwrap_or("");
            let what = m
                .motion
                .node(node_id)
                .map(|n| {
                    ["title", "label"]
                        .iter()
                        .map(|k| prop_str(n, k))
                        .find(|s| !s.is_empty())
                        .unwrap_or("")
                        .to_string()
                })
                .unwrap_or_default();
            if ctx.input(|i| i.pointer.primary_pressed()) {
                self.confirm_press = ctx.input(|i| i.pointer.interact_pos());
            }
            match confirm_card(ctx, &cx, &name, &what, self.confirm_press) {
                Some(true) => {
                    self.confirm = None;
                    self.confirm_press = None;
                    m.push_event(event);
                    notify = true;
                }
                Some(false) => {
                    self.confirm = None;
                    self.confirm_press = None;
                    m.cancel(&event);
                }
                None => {}
            }
        }
        drop(m);
        if notify {
            cvar.notify_all();
        }

        self.fit_height(ctx, content_h);

        if animating || self.pressed.is_some() || self.confirm.is_some() {
            ctx.request_repaint();
        } else {
            // Agents' changes wake the window; this is only a safety net.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Fit the window to its content.
    fn fit_height(&mut self, ctx: &egui::Context, content_h: f32) {
        if self.auto_height && content_h > 0.0 {
            let want = (content_h + 2.0 * MARGIN).clamp(120.0, 1000.0).round();
            if (want - self.asked_height).abs() > 2.0 {
                self.asked_height = want;
                let width = ctx.screen_rect().width();
                let size = EVec2::new(width, want);
                // min = max keeps the window fixed-size (floating in niri).
                // Move the bound on the growing side first so min <= max
                // holds at every step.
                let current = ctx.screen_rect().height();
                if want > current {
                    ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(size));
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(size));
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(size));
                    ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(size));
                }
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        cx: &Cx,
        painter: &egui::Painter,
        origin: Pos2,
        n: &NodeFrame,
        node: &Node,
        prev: Option<&Node>,
        hover: Option<Pos2>,
        hits: &mut Vec<Hit>,
    ) {
        let t = &self.theme;
        let Some(b) = n.bounds else { return };
        if n.waiting || is_container(node) {
            return;
        }
        let alpha = (n.opacity * n.crossfade).clamp(0.0, 1.0) as f32;
        if alpha <= 0.002 {
            return;
        }
        let size = EVec2::new(b.width as f32, b.height as f32);
        let centre = origin
            + EVec2::new(
                (b.x + n.translate.x) as f32 + size.x / 2.0,
                (b.y + n.translate.y) as f32 + size.y / 2.0,
            );
        let scale = n.scale as f32;
        let rect = ERect::from_center_size(centre, size * scale);
        let map = |p: Pos2| centre + (p.to_vec2() - size / 2.0) * scale;
        if n.highlight > 0.001 {
            painter.rect_stroke(
                rect.expand(2.0),
                8.0 * t.radius,
                Stroke::new(2.0_f32, t.accent.gamma_multiply(0.7 * n.highlight as f32)),
            );
        }
        let animated = n.value("value").map(|v| (v.value, v.target));
        // Drawn on (see weaver_genui::draw): the card and content fade in
        // behind an edge that sweeps across while a pen traces the card.
        let phases = t.drawing.then(|| Phases::at(n.draw)).flatten();
        let filled = phases.map_or(1.0, |p| p.fill as f32);
        let card = t.card.filter(|_| on_card(t, node));
        if let Some(card) = card {
            let edge = t.card_border.map(|c| Stroke::new(1.0_f32, c));
            paint_box(
                painter,
                t,
                rect,
                CARD_RADIUS,
                card,
                edge,
                t.shadow,
                alpha * filled,
            );
        }
        let base = painter;
        let painter = &match phases {
            Some(p) => {
                let edge = rect.min.x + (rect.width() + 2.0 * EDGE) * p.reveal as f32 - EDGE;
                let mut shown = rect.expand(t.shadow + 4.0);
                shown.max.x = shown.max.x.min(edge);
                painter.with_clip_rect(shown.intersect(painter.clip_rect()))
            }
            None => painter.clone(),
        };
        let content = (alpha * filled * n.content_opacity as f32).clamp(0.0, 1.0);
        let swap = n.swap as f32;
        if swap < 1.0 {
            if let Some(prev) = prev {
                let (items, _) = leaf(cx, prev, size.x, animated);
                self.paint(painter, &items, &map, content * (1.0 - swap), n, None, None);
            }
        }
        let (items, _) = leaf(cx, node, size.x, animated);
        let interactive = !n.exiting && content > 0.5;
        self.paint(
            painter,
            &items,
            &map,
            content * swap,
            n,
            hover,
            interactive.then_some(hits),
        );
        if let (Some(p), true) = (phases, card.is_some()) {
            trace(base, t, rect, p, alpha);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        painter: &egui::Painter,
        items: &[Item],
        map: &dyn Fn(Pos2) -> Pos2,
        alpha: f32,
        n: &NodeFrame,
        hover: Option<Pos2>,
        mut hits: Option<&mut Vec<Hit>>,
    ) {
        if alpha <= 0.002 {
            return;
        }
        let t = &self.theme;
        let maprect = |r: ERect| ERect::from_min_max(map(r.min), map(r.max));
        for item in items {
            match item {
                Item::Text(p, g) => {
                    painter
                        .add(TextShape::new(map(*p), g.clone(), t.text).with_opacity_factor(alpha));
                }
                Item::Fill(r, color, radius) => {
                    painter.rect_filled(
                        maprect(*r),
                        *radius * t.radius,
                        color.gamma_multiply(alpha),
                    );
                }
                Item::Bar(r, frac, color, indeterminate) => {
                    let r = maprect(*r);
                    painter.rect_filled(r, 4.0 * t.radius, t.raised.gamma_multiply(alpha));
                    let fill = if *indeterminate {
                        // A slow sweep; still under pause / reduced motion.
                        let phase = (n.wave_phase / std::f64::consts::TAU) as f32;
                        let w = r.width() * 0.3;
                        ERect::from_min_size(
                            Pos2::new(r.min.x + phase * (r.width() - w), r.min.y),
                            EVec2::new(w, r.height()),
                        )
                    } else {
                        ERect::from_min_size(r.min, EVec2::new(r.width() * frac, r.height()))
                    };
                    painter.rect_filled(fill, 4.0 * t.radius, color.gamma_multiply(alpha));
                    // Progress wave: only while the reading advances.
                    let amp = n.wave_amplitude as f32;
                    if amp > 0.01 && fill.width() > 1.0 && !indeterminate {
                        let stripes = painter.with_clip_rect(fill.intersect(painter.clip_rect()));
                        let offset = (n.wave_phase / std::f64::consts::TAU) as f32 * 20.0;
                        let mut x = fill.min.x - 20.0 + offset;
                        while x < fill.max.x {
                            stripes.rect_filled(
                                ERect::from_min_size(
                                    Pos2::new(x, fill.min.y),
                                    EVec2::new(10.0, fill.height()),
                                ),
                                0.0,
                                Color32::from_white_alpha((70.0 * amp * alpha) as u8),
                            );
                            x += 20.0;
                        }
                    }
                }
                Item::Svg(r, svg) => {
                    let r = maprect(*r);
                    if let Some(tex) =
                        self.raster
                            .texture(painter.ctx(), svg, r.size(), &self.theme)
                    {
                        painter.image(
                            tex,
                            r,
                            ERect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE.gamma_multiply(alpha),
                        );
                    }
                }
                Item::Arc(c, r, a0, a1, width, color) => {
                    let k = (map(*c + EVec2::X) - map(*c)).x;
                    let (c, r, w) = (map(*c), r * k, width * k);
                    let n = ((a1 - a0).abs() / 0.04).ceil().max(2.0) as usize;
                    let pts: Vec<Pos2> = (0..=n)
                        .map(|i| {
                            let a = a0 + (a1 - a0) * i as f32 / n as f32;
                            c + EVec2::new(a.cos(), a.sin()) * r
                        })
                        .collect();
                    let col = color.gamma_multiply(alpha);
                    painter.circle_filled(pts[0], w / 2.0, col);
                    painter.circle_filled(pts[n], w / 2.0, col);
                    painter.add(egui::Shape::line(pts, Stroke::new(w, col)));
                }
                Item::Region(zone, index, tip, mark, clickable) => {
                    let z = zone.map(map);
                    let over = hover.is_some_and(|p| z.contains(p)) && alpha > 0.5;
                    if over {
                        match (mark, z) {
                            (Some(m), Zone::Rect(r)) => {
                                let m = map(*m);
                                painter.line_segment(
                                    [Pos2::new(m.x, r.min.y), Pos2::new(m.x, r.max.y)],
                                    Stroke::new(1.0_f32, t.soft.gamma_multiply(0.5)),
                                );
                                painter.circle_filled(m, 4.0, t.accent);
                            }
                            (None, Zone::Rect(r)) => {
                                painter.rect_stroke(
                                    r,
                                    6.0 * t.radius,
                                    Stroke::new(1.5_f32, t.accent),
                                );
                            }
                            _ => {}
                        }
                        if let (Some(g), Some(p)) = (tip, hover) {
                            let size = g.size() + EVec2::new(16.0, 8.0);
                            let clip = painter.clip_rect();
                            let mut at = p + EVec2::new(12.0, -size.y - 6.0);
                            at.x = at.x.min(clip.max.x - size.x).max(clip.min.x);
                            at.y = at.y.max(clip.min.y);
                            let r = ERect::from_min_size(at, size);
                            painter.rect(r, 5.0 * t.radius, t.raised, Stroke::new(1.0_f32, t.line));
                            painter.galley(r.min + EVec2::new(8.0, 4.0), g.clone(), t.text);
                        }
                    }
                    if *clickable {
                        if let Some(hits) = hits.as_deref_mut() {
                            hits.push(Hit {
                                rect: z.bounds(),
                                id: n.id.clone(),
                                act: "select",
                                on: false,
                                index: *index,
                                zone: Some(z),
                            });
                        }
                    }
                }
                Item::Seg(pts, color, width) => {
                    painter.add(egui::Shape::line(
                        pts.iter().map(|p| map(*p)).collect(),
                        Stroke::new(*width, color.gamma_multiply(alpha)),
                    ));
                }
                Item::Tri(pts, color) => {
                    painter.add(egui::Shape::convex_polygon(
                        pts.iter().map(|p| map(*p)).collect(),
                        color.gamma_multiply(alpha),
                        Stroke::NONE,
                    ));
                }
                Item::Frame(r, fill, line) => {
                    let r = maprect(*r);
                    painter.rect(
                        r,
                        6.0 * t.radius,
                        fill.gamma_multiply(alpha),
                        Stroke::new(t.border.max(1.0), line.gamma_multiply(alpha)),
                    );
                }
                Item::Switch(r, on) => {
                    let r = maprect(*r);
                    let track = if *on { t.accent } else { t.line };
                    painter.rect_filled(
                        r,
                        r.height() / 2.0 * t.radius.min(1.0),
                        track.gamma_multiply(alpha),
                    );
                    let knob_x = if *on {
                        r.max.x - r.height() / 2.0
                    } else {
                        r.min.x + r.height() / 2.0
                    };
                    let knob = r.height() / 2.0 - 3.0;
                    painter.rect_filled(
                        ERect::from_center_size(
                            Pos2::new(knob_x, r.center().y),
                            EVec2::splat(2.0 * knob),
                        ),
                        knob * t.radius.min(1.0),
                        t.text.gamma_multiply(alpha),
                    );
                    if let Some(hits) = hits.as_deref_mut() {
                        hits.push(Hit {
                            rect: r.expand(4.0),
                            id: n.id.clone(),
                            act: "toggle",
                            on: *on,
                            index: 0,
                            zone: None,
                        });
                    }
                }
                Item::Button(r, act, g, style) => {
                    let base = maprect(*r);
                    // Press feedback changes the control's box size (wider,
                    // shorter); the label keeps its size.
                    let pressed = self
                        .pressed
                        .as_ref()
                        .is_some_and(|p| p.id == n.id && p.act == *act)
                        || (n.press > 0.001 && self.pressed.as_ref().is_none_or(|p| p.id != n.id));
                    let r = if pressed {
                        ERect::from_center_size(
                            base.center(),
                            EVec2::new(
                                base.width() * n.press_scale.x as f32,
                                base.height() * n.press_scale.y as f32,
                            ),
                        )
                    } else {
                        base
                    };
                    let hovered = hover.is_some_and(|h| base.contains(h));
                    let (fill, edge) = match *style {
                        "primary" => (t.accent, t.accent),
                        "danger" => (t.fault.gamma_multiply(0.12), t.fault),
                        _ => (t.raised, t.line),
                    };
                    let fill = if hovered { brighten(fill, 1.15) } else { fill };
                    let edge = if t.card.is_some() && *style != "danger" {
                        fill
                    } else {
                        edge
                    };
                    paint_box(
                        painter,
                        t,
                        r,
                        BUTTON_RADIUS,
                        fill,
                        Some(Stroke::new(t.border, edge)),
                        t.shadow / 2.0,
                        alpha,
                    );
                    painter.add(
                        TextShape::new(r.center() - g.size() / 2.0, g.clone(), t.text)
                            .with_opacity_factor(alpha),
                    );
                    if let Some(hits) = hits.as_deref_mut() {
                        hits.push(Hit {
                            rect: base,
                            id: n.id.clone(),
                            act,
                            on: false,
                            index: 0,
                            zone: None,
                        });
                    }
                }
            }
        }
    }
}

/// How soft the reveal's edge is, px (the clip is hard; this is how far
/// past the box the edge starts and ends).
const EDGE: f32 = 24.0;

/// A box in the theme's corner style on its hard shadow, `alpha` applied
/// to everything. Pixel corners are cut by whole steps; round ones use the
/// theme's radius scale.
#[allow(clippy::too_many_arguments)]
fn paint_box(
    painter: &egui::Painter,
    t: &Theme,
    r: ERect,
    radius: f32,
    fill: Color32,
    stroke: Option<Stroke>,
    shadow: f32,
    alpha: f32,
) {
    if alpha <= 0.002 {
        return;
    }
    let shadow = shadow.round();
    let fill = fill.gamma_multiply(alpha);
    let stroke = stroke.map(|s| Stroke::new(s.width, s.color.gamma_multiply(alpha)));
    match t.corners {
        Corners::Round => {
            let rounding = radius * t.radius;
            if shadow > 0.0 {
                painter.rect_filled(
                    r.translate(EVec2::splat(shadow)),
                    rounding,
                    t.shadow_color.gamma_multiply(alpha),
                );
            }
            painter.rect(r, rounding, fill, stroke.unwrap_or(Stroke::NONE));
        }
        Corners::Pixel(_) => {
            let n = t
                .corners
                .step(radius as f64, r.width() as f64, r.height() as f64)
                as f32;
            // A stepped box is two overlapping rectangles.
            let parts = |r: ERect| {
                [
                    ERect::from_min_max(
                        Pos2::new(r.min.x + n, r.min.y),
                        Pos2::new(r.max.x - n, r.max.y),
                    ),
                    ERect::from_min_max(
                        Pos2::new(r.min.x, r.min.y + n),
                        Pos2::new(r.max.x, r.max.y - n),
                    ),
                ]
            };
            if shadow > 0.0 {
                for part in parts(r.translate(EVec2::splat(shadow))) {
                    painter.rect_filled(part, 0.0, t.shadow_color.gamma_multiply(alpha));
                }
            }
            for part in parts(r) {
                painter.rect_filled(part, 0.0, fill);
            }
            if let Some(stroke) = stroke.filter(|s| s.width > 0.0 && s.color != fill) {
                let points = outline_points(t, r, radius);
                painter.add(egui::Shape::closed_line(points, stroke));
            }
        }
    }
}

/// The outline of `r` as the drawing pen walks it.
fn outline_points(t: &Theme, r: ERect, radius: f32) -> Vec<Pos2> {
    let radius = match t.corners {
        Corners::Round => radius * t.radius,
        Corners::Pixel(_) => radius,
    };
    draw::outline(
        r.min.x as f64,
        r.min.y as f64,
        r.width() as f64,
        r.height() as f64,
        radius as f64,
        t.corners,
    )
    .into_iter()
    .map(|(x, y)| Pos2::new(x as f32, y as f32))
    .collect()
}

/// The pen tracing a card: a soft glow under a fine line, and a bright
/// point at its tip.
fn trace(painter: &egui::Painter, t: &Theme, r: ERect, p: Phases, alpha: f32) {
    let ink = (p.ink as f32 * alpha).clamp(0.0, 1.0);
    if ink <= 0.002 || p.trace <= 0.0 {
        return;
    }
    let points: Vec<(f64, f64)> = outline_points(t, r, CARD_RADIUS)
        .into_iter()
        .map(|q| (q.x as f64, q.y as f64))
        .collect();
    let along = draw::perimeter(&points) * p.trace;
    let line: Vec<Pos2> = draw::traced(&points, along)
        .into_iter()
        .map(|(x, y)| Pos2::new(x as f32, y as f32))
        .collect();
    let width = match t.corners {
        Corners::Round => 1.5,
        Corners::Pixel(px) => (px / 2.0) as f32,
    };
    for (w, a) in [(width + 6.0, 0.12), (width + 3.0, 0.25), (width, 1.0)] {
        painter.add(egui::Shape::line(
            line.clone(),
            Stroke::new(w, t.accent.gamma_multiply(a * ink)),
        ));
    }
    if p.trace < 1.0 {
        if let Some(&tip) = line.last() {
            for (radius, a) in [(12.0, 0.08), (7.0, 0.18), (4.0, 0.45)] {
                painter.circle_filled(tip, radius, t.accent.gamma_multiply(a * ink));
            }
            painter.circle_filled(tip, 2.0, Color32::WHITE.gamma_multiply(ink));
        }
    }
}

fn brighten(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| ((v as f32 * k).min(255.0)) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// egui's own widgets (the confirm dialog) in the theme's colours.
fn visuals(t: &Theme) -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    let radius = egui::Rounding::same(6.0 * t.radius);
    v.panel_fill = t.bg;
    v.window_fill = t.bg;
    v.extreme_bg_color = t.inset;
    v.window_stroke = Stroke::new(t.border, t.accent);
    v.window_rounding = radius;
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.override_text_color = Some(t.text);
    v.selection.bg_fill = t.accent;
    v.selection.stroke = Stroke::new(1.0_f32, t.on_accent);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.noninteractive,
    ] {
        w.rounding = radius;
    }
    v.widgets.inactive.weak_bg_fill = t.raised;
    v.widgets.inactive.bg_stroke = Stroke::new(t.border, t.line);
    v.widgets.hovered.weak_bg_fill = brighten(t.raised, 1.2);
    v.widgets.hovered.bg_stroke = Stroke::new(t.border, t.accent);
    v.widgets.active.weak_bg_fill = t.accent;
    v
}

/// Draws the confirm card; returns `Some(true)` on confirm, `Some(false)` on
/// cancel, `None` while undecided.
fn confirm_card(
    ctx: &egui::Context,
    cx: &Cx,
    event: &str,
    what: &str,
    pressed_at: Option<Pos2>,
) -> Option<bool> {
    let t = cx.t;
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("confirm"),
    ));
    painter.rect_filled(screen, 0.0, Color32::from_black_alpha(150));

    let width = (screen.width() - 48.0).clamp(200.0, 360.0);
    let inner = width - 36.0;
    let title = cx.heading("Confirm", 13.0, t.accent, inner);
    let body = cx.text(
        if what.is_empty() {
            format!("Send \u{201c}{event}\u{201d} to the agent?")
        } else {
            format!("{what}: send \u{201c}{event}\u{201d} to the agent?")
        },
        14.0,
        t.text,
        inner,
    );
    let height = 18.0 + title.size().y + 10.0 + body.size().y + 18.0 + 30.0 + 18.0;
    let card = ERect::from_center_size(screen.center(), EVec2::new(width, height));
    painter.rect(
        card,
        6.0 * t.radius,
        t.bg,
        Stroke::new(t.border.max(1.0), t.accent),
    );
    let mut y = card.min.y + 18.0;
    let x = card.min.x + 18.0;
    let th = title.size().y;
    painter.add(TextShape::new(Pos2::new(x, y), title, t.text));
    y += th + 10.0;
    let bh = body.size().y;
    painter.add(TextShape::new(Pos2::new(x, y), body, t.text));
    y += bh + 18.0;

    let half = (inner - 10.0) / 2.0;
    let ok = ERect::from_min_size(Pos2::new(x, y), EVec2::new(half, 30.0));
    let cancel = ERect::from_min_size(Pos2::new(x + half + 10.0, y), EVec2::new(half, 30.0));
    let (hover, clicked, enter, escape) = ctx.input(|i| {
        (
            i.pointer.hover_pos(),
            i.pointer
                .primary_released()
                .then(|| i.pointer.interact_pos())
                .flatten(),
            i.key_pressed(Key::Enter),
            i.key_pressed(Key::Escape),
        )
    });
    for (r, label, primary) in [(ok, "Confirm", true), (cancel, "Cancel", false)] {
        let hovered = hover.is_some_and(|h| r.contains(h));
        let (fill, edge, text) = if primary {
            (t.accent, t.accent, t.on_accent)
        } else {
            (t.raised, t.line, t.text)
        };
        let fill = if hovered { brighten(fill, 1.15) } else { fill };
        painter.rect(
            r,
            7.0 * t.radius,
            fill,
            Stroke::new(t.border, if hovered { t.accent } else { edge }),
        );
        let g = cx.text(label, 14.0, text, f32::INFINITY);
        painter.add(TextShape::new(r.center() - g.size() / 2.0, g, text));
    }
    // Which answer a point gives: confirm, cancel (the button or outside
    // the card), or none (the card's text).
    let answer = |p: Pos2| {
        if ok.contains(p) {
            Some(true)
        } else if cancel.contains(p) || !card.contains(p) {
            Some(false)
        } else {
            None
        }
    };
    let clicked = clicked
        .zip(pressed_at)
        .and_then(|(up, down)| answer(up).filter(|a| answer(down) == Some(*a)));
    if enter || clicked == Some(true) {
        Some(true)
    } else if escape || clicked == Some(false) {
        Some(false)
    } else {
        None
    }
}

/// The window height that fits `root` at `width` (window margins included),
/// measured before the window exists so it can open at the right size.
pub fn measure(theme: &Theme, root: &Node, width: f32) -> f32 {
    let fonts = Fonts::new(1.0, 8192, theme.fonts());
    // The heading family exists only once fonts are set; make sure it does.
    let cx = Cx {
        fonts: &fonts,
        t: theme,
    };
    let mut out = Vec::new();
    lay(&cx, root, 0.0, 0.0, width - 2.0 * MARGIN, &mut out) + 2.0 * MARGIN
}
