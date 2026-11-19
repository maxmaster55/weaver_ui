//! Animated rendering (the `svg` + `motion` features).

use std::collections::{BTreeMap, HashMap};

use weaver_layout::AnimatedLayout;
use weaver_motion::{Animated, MotionToken, SpringConfig, Tween};

use super::{emphasis_level, static_views, FocusRing, SvgRenderer, View};
use crate::layout::Rect;
use crate::motion::scheme_of;
use crate::{Document, Motion, Node, Signals};

/// The keyboard focus ring: it springs to the focused node and fades in
/// and out without overshoot.
struct Ring {
    target: Option<String>,
    x: Animated<f64>,
    y: Animated<f64>,
    width: Animated<f64>,
    height: Animated<f64>,
    opacity: Animated<f64>,
}

impl Ring {
    fn new(spatial: SpringConfig, fade: SpringConfig) -> Self {
        Ring {
            target: None,
            x: Animated::resting(0.0, spatial),
            y: Animated::resting(0.0, spatial),
            width: Animated::resting(0.0, spatial),
            height: Animated::resting(0.0, spatial),
            opacity: Animated::resting(0.0, fade),
        }
    }

    fn spatial(&mut self) -> [&mut Animated<f64>; 4] {
        [&mut self.x, &mut self.y, &mut self.width, &mut self.height]
    }

    /// Aim at `rect`, or fade out where it is when there is none. A ring
    /// that was hidden jumps to its first target instead of flying in.
    fn retarget(&mut self, rect: Option<Rect>) {
        match rect {
            Some(r) => {
                let hidden = self.opacity.value() < 0.01 && self.opacity.target() == 0.0;
                for (value, to) in self
                    .spatial()
                    .into_iter()
                    .zip([r.x, r.y, r.width, r.height])
                {
                    if hidden {
                        value.snap(to);
                    } else {
                        value.set_target(to);
                    }
                }
                self.opacity.set_target(1.0);
            }
            None => self.opacity.set_target(0.0),
        }
    }

    fn settle(&mut self) {
        for value in self.spatial() {
            value.settle();
        }
        self.opacity.settle();
    }

    fn advance(&mut self, dt: f64) -> bool {
        let mut active = self.opacity.advance(dt);
        for value in self.spatial() {
            active |= value.advance(dt);
        }
        active
    }

    fn frame(&self) -> Option<FocusRing> {
        Some(FocusRing {
            rect: Rect::new(
                self.x.value(),
                self.y.value(),
                self.width.value(),
                self.height.value(),
            ),
            opacity: self.opacity.value().clamp(0.0, 1.0),
        })
        .filter(|ring| ring.opacity > 0.001)
    }
}

/// Seconds a node must have been unchanged for its next change to pulse.
const POP_QUIET: f64 = 0.4;

struct Ghost {
    node: Node,
    view: View,
    fade: Animated<f64>,
}

struct Appear {
    spring: Animated<f64>,
    /// The draw-on progress: outline traced, then content revealed.
    draw: Tween<f64>,
    starts_at: f64,
}

use crate::draw::draw_config;

/// Animates a document as it is shown and changed.
///
/// Call [`show`](Self::show) (or [`show_live`](Self::show_live)) whenever
/// the document or its data changes, [`advance`](Self::advance) every
/// frame, and draw [`svg`](Self::svg). New nodes are drawn one after
/// another, as if by hand: a pen traces each box's border, then its content
/// is revealed from the left. Nodes that move spring to their new place, and numbers, gauges and
/// charts glide to their new values. All motion comes from the Weave
/// motion engine, and reduced motion turns every change into a snap.
///
/// ```
/// use weaver_genui::{Document, Node};
/// use weaver_genui::render::{Scene, SvgRenderer};
///
/// let doc = Document::new(
///     "d",
///     Node::new("page", "page").child(Node::new("v", "value").prop("label", "Users").prop("value", 1200)),
/// );
/// let mut scene = Scene::new(SvgRenderer::new(400.0, 200.0));
/// scene.show(&doc);
/// while scene.advance(1.0 / 60.0) {}
/// assert!(scene.svg().contains("1200"));
/// ```
pub struct Scene {
    renderer: SvgRenderer,
    doc: Option<Document>,
    targets: BTreeMap<String, View>,
    boxes: AnimatedLayout<String>,
    appear: HashMap<String, Appear>,
    numbers: HashMap<String, Animated<f64>>,
    series: HashMap<String, Vec<Animated<f64>>>,
    /// Table rows by node id and row key: each row's display slot, so rows
    /// spring to their new place when the order changes.
    rows: HashMap<String, HashMap<String, Animated<f64>>>,
    /// Buttons fading to and from their armed (confirm) colour.
    armed: HashMap<String, Animated<f64>>,
    /// Dialogs: how open (a fade, no overshoot) and their scale (a spring).
    dialogs: HashMap<String, (Animated<f64>, Animated<f64>)>,
    /// Content pulses: 1 just after a node's content changed, ringing to 0.
    pops: HashMap<String, Animated<f64>>,
    /// Emphasis, -1 (low) to 1 (high), so a node lights up or recedes smoothly.
    emphasis: HashMap<String, Animated<f64>>,
    /// Nodes that left the document, fading out where they were.
    ghosts: Vec<Ghost>,
    /// When each node's content last changed (scene clock), so a node fed
    /// a steady stream of changes doesn't flash on every one.
    changed_at: HashMap<String, f64>,
    /// The motion character in use; the document's `motion` picks it.
    motion: Option<Motion>,
    /// Whether the motion character was fixed with [`Scene::motion`].
    motion_fixed: bool,
    /// The spring of content pulses (the scheme's fast spatial spring).
    pop: SpringConfig,
    ring: Ring,
    spring: SpringConfig,
    /// Critically damped, for colour and opacity, which must not overshoot.
    fade: SpringConfig,
    clock: f64,
    stagger: f64,
    reduced_motion: bool,
}

impl Scene {
    /// A scene drawn by `renderer`.
    pub fn new(renderer: SvgRenderer) -> Self {
        Scene {
            renderer,
            doc: None,
            targets: BTreeMap::new(),
            boxes: AnimatedLayout::new(),
            appear: HashMap::new(),
            numbers: HashMap::new(),
            series: HashMap::new(),
            rows: HashMap::new(),
            armed: HashMap::new(),
            dialogs: HashMap::new(),
            pops: HashMap::new(),
            emphasis: HashMap::new(),
            ghosts: Vec::new(),
            changed_at: HashMap::new(),
            motion: None,
            motion_fixed: false,
            pop: scheme_of(Motion::Standard).spatial_fast,
            ring: Ring::new(
                MotionToken::DefaultSpatial
                    .spring_config()
                    .expect("spatial tokens are springs"),
                // Critically damped: opacity never overshoots.
                MotionToken::GentleSpatial
                    .spring_config()
                    .expect("spatial tokens are springs"),
            ),
            spring: MotionToken::DefaultSpatial
                .spring_config()
                .expect("spatial tokens are springs"),
            fade: MotionToken::GentleSpatial
                .spring_config()
                .expect("spatial tokens are springs"),
            clock: 0.0,
            stagger: crate::draw::DRAW_STAGGER,
            reduced_motion: false,
        }
    }

    /// Use this motion character whatever the documents ask for. By
    /// default a scene follows each document's `motion`: `expressive`
    /// springs are bouncier and slower to settle, `calm` never overshoots.
    pub fn motion(mut self, motion: Motion) -> Self {
        self.use_motion(motion);
        self.motion_fixed = true;
        self
    }

    fn use_motion(&mut self, motion: Motion) {
        if self.motion == Some(motion) {
            return;
        }
        self.motion = Some(motion);
        let scheme = scheme_of(motion);
        self.pop = scheme.spatial_fast;
        self.spring = match motion {
            // The standard look keeps the springs it always had.
            Motion::Standard => MotionToken::DefaultSpatial
                .spring_config()
                .expect("spatial tokens are springs"),
            _ => scheme.spatial_default,
        };
        // The layout's spring can only be chosen while nothing is placed.
        if self.targets.is_empty() {
            self.boxes = AnimatedLayout::with_spring(self.spring);
            self.boxes.set_reduced_motion(self.reduced_motion);
        }
    }

    /// Delay between consecutive new nodes appearing (default 0.14 s).
    pub fn stagger(mut self, seconds: f64) -> Self {
        self.stagger = seconds.max(0.0);
        self
    }

    /// Snap every change instead of animating it.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.boxes.set_reduced_motion(reduced);
        if reduced {
            self.settle();
        }
    }

    /// Draw a focus ring around `id` (see [`Focus`](crate::Focus)), or hide
    /// it with `None`. The ring springs from node to node and fades in and
    /// out; call this whenever focus changes.
    pub fn focus(&mut self, id: Option<&str>) {
        self.ring.target = id.map(str::to_owned);
        let rect = self.focus_rect();
        self.ring.retarget(rect);
        if self.reduced_motion {
            self.ring.settle();
        }
    }

    fn focus_rect(&self) -> Option<Rect> {
        let id = self.ring.target.as_deref()?;
        self.targets.get(id).map(|view| view.rect)
    }

    /// Show a document using its literal props.
    pub fn show(&mut self, doc: &Document) {
        let doc = &*doc.resolved();
        let (w, h) = self.renderer.size();
        let layout = doc.layout(w, h);
        let views = static_views(doc, &layout, |_, _| None, |_| Vec::new());
        self.retarget(doc, views);
    }

    /// Show a document with live values from `signals`.
    pub fn show_live<C>(&mut self, doc: &Document, signals: &Signals<C>, context: &C) {
        let doc = &*doc.resolved();
        let (w, h) = self.renderer.size();
        let layout = doc.layout(w, h);
        let views = static_views(
            doc,
            &layout,
            |node, prop| signals.read_bound(node, prop, context),
            |id| signals.history(id),
        );
        self.retarget(doc, views);
    }

    fn retarget(&mut self, doc: &Document, views: BTreeMap<String, View>) {
        if !self.motion_fixed {
            self.use_motion(doc.motion);
        }
        self.track_changes(doc, &views);
        let mut delay = 0.0;
        // Nodes in closed dialogs are not seen, so they take no turn in the
        // one-after-another entrance.
        let hidden = crate::dialog::hidden_ids(doc);
        for node in doc.nodes() {
            let id = &node.id;
            let view = &views[id];
            if !self.appear.contains_key(id) {
                let mut spring = Animated::new(0.0, 0.0, self.spring);
                let mut draw = Tween::resting(0.0, draw_config());
                if self.reduced_motion {
                    spring = Animated::resting(1.0, self.spring);
                    draw = Tween::resting(1.0, draw_config());
                }
                self.appear.insert(
                    id.clone(),
                    Appear {
                        spring,
                        draw,
                        starts_at: self.clock + delay,
                    },
                );
                if !hidden.contains(id) {
                    delay += self.stagger;
                }
            }
            if let Some(n) = view.number {
                let value = self
                    .numbers
                    .entry(id.clone())
                    .or_insert_with(|| Animated::resting(0.0, self.spring));
                value.set_target(n);
            }
            if let Some(slots) = &view.row_slots {
                let keys = crate::table::row_keys(node);
                let rows = self.rows.entry(id.clone()).or_default();
                rows.retain(|key, _| keys.contains(key));
                for (key, slot) in keys.into_iter().zip(slots) {
                    match rows.get_mut(&key) {
                        Some(row) => row.set_target(*slot),
                        // A new row starts in place; the table fades it in.
                        None => {
                            rows.insert(key, Animated::resting(*slot, self.spring));
                        }
                    }
                }
            }
            if view.armed > 0.0 || self.armed.contains_key(id) {
                let fade = self.fade;
                self.armed
                    .entry(id.clone())
                    .or_insert_with(|| Animated::resting(0.0, fade))
                    .set_target(view.armed);
            }
            if doc.kind_of(node) == crate::Kind::Dialog {
                let (fade, spring) = (self.fade, self.spring);
                let (open, scale) = self.dialogs.entry(id.clone()).or_insert_with(|| {
                    // A dialog first seen starts where it is.
                    (
                        Animated::resting(view.open, fade),
                        Animated::resting(view.scale, spring),
                    )
                });
                open.set_target(view.open);
                scale.set_target(view.scale);
            }
            if let Some(series) = &view.series {
                let values = self.series.entry(id.clone()).or_default();
                values.truncate(series.len());
                for (i, v) in series.iter().enumerate() {
                    match values.get_mut(i) {
                        Some(a) => a.set_target(*v),
                        None => values.push(Animated::new(0.0, *v, self.spring)),
                    }
                }
            }
        }
        self.appear.retain(|id, _| views.contains_key(id));
        self.pops.retain(|id, _| views.contains_key(id));
        self.changed_at.retain(|id, _| views.contains_key(id));
        self.emphasis.retain(|id, _| views.contains_key(id));
        self.numbers.retain(|id, _| views.contains_key(id));
        self.series.retain(|id, _| views.contains_key(id));
        self.rows.retain(|id, _| views.contains_key(id));
        self.armed.retain(|id, _| views.contains_key(id));
        self.dialogs.retain(|id, _| views.contains_key(id));
        self.boxes
            .set_targets(views.iter().map(|(id, v)| (id.clone(), v.rect)));
        self.targets = views;
        self.doc = Some(doc.clone());
        // Follow the focused node if it moved, and fade out if it is gone.
        let rect = self.focus_rect();
        self.ring.retarget(rect);
        if self.reduced_motion {
            self.settle();
        }
    }

    /// Pulse nodes whose content changed, follow emphasis, and keep nodes
    /// that left as fading ghosts.
    fn track_changes(&mut self, doc: &Document, views: &BTreeMap<String, View>) {
        let Some(old) = self.doc.take() else {
            for node in doc.nodes() {
                let level = emphasis_level(node);
                self.emphasis
                    .insert(node.id.clone(), Animated::resting(level, self.fade));
            }
            return;
        };
        for node in doc.nodes() {
            let level = emphasis_level(node);
            let fade = self.fade;
            self.emphasis
                .entry(node.id.clone())
                .or_insert_with(|| Animated::resting(level, fade))
                .set_target(level);
            let Some(before) = old.node(&node.id) else {
                continue;
            };
            let changed = before.props != node.props || before.emphasis != node.emphasis;
            if !changed || crate::layout::is_layout_only(before, node) {
                continue;
            }
            // Pulse on a change after a quiet spell: a press, not a stream.
            let last = self.changed_at.insert(node.id.clone(), self.clock);
            let quiet = last.is_none_or(|at| self.clock - at >= POP_QUIET);
            if quiet && !self.reduced_motion {
                self.pops
                    .insert(node.id.clone(), Animated::new(1.0, 0.0, self.pop));
            }
        }
        // Nodes that left: fade each out where it last was.
        self.ghosts.retain(|g| !views.contains_key(&g.node.id));
        if self.reduced_motion {
            return;
        }
        for node in old.nodes() {
            if views.contains_key(&node.id) || old.kind_of(node) == crate::Kind::Dialog {
                continue;
            }
            let Some(mut view) = self.targets.get(&node.id).cloned() else {
                continue;
            };
            if let Some(r) = self.boxes.rect(&node.id) {
                view.rect = r;
            }
            view.appear = self.appear.get(&node.id).map_or(1.0, |a| a.spring.value());
            view.draw = 1.0;
            view.pop = 0.0;
            if let Some(n) = self.numbers.get(&node.id) {
                if view.number.is_some() {
                    view.number = Some(n.value());
                }
            }
            let mut ghost = node.clone();
            ghost.children.clear();
            let from = view.appear.clamp(0.0, 1.0);
            self.ghosts.push(Ghost {
                node: ghost,
                view,
                fade: Animated::new(from, 0.0, self.fade),
            });
        }
    }

    /// Jump every animation to its end.
    pub fn settle(&mut self) {
        self.ghosts.clear();
        for p in self.pops.values_mut() {
            p.settle();
        }
        for e in self.emphasis.values_mut() {
            e.settle();
        }
        for a in self.appear.values_mut() {
            a.spring.set_target(1.0);
            a.spring.settle();
            a.draw.snap(1.0);
        }
        for n in self.numbers.values_mut() {
            n.settle();
        }
        for v in self.series.values_mut().flatten() {
            v.settle();
        }
        for row in self.rows.values_mut().flat_map(HashMap::values_mut) {
            row.settle();
        }
        for a in self.armed.values_mut() {
            a.settle();
        }
        for (open, scale) in self.dialogs.values_mut() {
            open.settle();
            scale.settle();
        }
        self.ring.settle();
        self.boxes.set_reduced_motion(true);
        self.boxes.set_reduced_motion(self.reduced_motion);
    }

    /// Advance by `dt` seconds. Returns whether anything is still moving.
    pub fn advance(&mut self, dt: f64) -> bool {
        self.clock += dt;
        let mut active = self.boxes.advance(dt);
        for a in self.appear.values_mut() {
            if self.clock >= a.starts_at && a.spring.target() < 1.0 {
                a.spring.set_target(1.0);
                a.draw.set_target(1.0);
            }
            active |= a.spring.advance(dt) || a.spring.target() < 1.0;
            active |= a.draw.advance(dt);
        }
        for n in self.numbers.values_mut() {
            active |= n.advance(dt);
        }
        for v in self.series.values_mut().flatten() {
            active |= v.advance(dt);
        }
        for row in self.rows.values_mut().flat_map(HashMap::values_mut) {
            active |= row.advance(dt);
        }
        for a in self.armed.values_mut() {
            active |= a.advance(dt);
        }
        for (open, scale) in self.dialogs.values_mut() {
            active |= open.advance(dt);
            active |= scale.advance(dt);
        }
        for p in self.pops.values_mut() {
            active |= p.advance(dt);
        }
        for e in self.emphasis.values_mut() {
            active |= e.advance(dt);
        }
        for g in &mut self.ghosts {
            active |= g.fade.advance(dt);
        }
        self.ghosts
            .retain(|g| g.fade.value() > 0.01 || g.fade.target() > 0.0);
        active |= self.ring.advance(dt);
        active
    }

    /// The current frame as SVG.
    pub fn svg(&self) -> String {
        let Some(doc) = &self.doc else {
            return String::new();
        };
        let mut views = self.targets.clone();
        for (id, view) in &mut views {
            if let Some(r) = self.boxes.rect(id) {
                view.rect = r;
            }
            view.appear = self.appear.get(id).map_or(1.0, |a| a.spring.value());
            view.draw = self.appear.get(id).map_or(1.0, |a| a.draw.value());
            if self.ring.target.as_deref() == Some(id.as_str()) {
                view.caret = self.ring.opacity.value().clamp(0.0, 1.0);
            }
            if let Some(n) = self.numbers.get(id) {
                if let Some(target) = view.number {
                    view.number = Some(n.value());
                    view.places = Some(super::places_of(target));
                }
            }
            if let (Some(rows), Some(node)) = (self.rows.get(id), doc.node(id)) {
                let slots = crate::table::row_keys(node)
                    .iter()
                    .map(|key| rows.get(key).map_or(0.0, Animated::value))
                    .collect();
                view.row_slots = Some(slots);
            }
            if let Some(s) = self.series.get(id) {
                view.series = Some(s.iter().map(Animated::value).collect());
            }
            if let Some(a) = self.armed.get(id) {
                view.armed = a.value().clamp(0.0, 1.0);
            }
            if let Some((open, scale)) = self.dialogs.get(id) {
                view.open = open.value().clamp(0.0, 1.0);
                view.scale = scale.value();
            }
            if let Some(p) = self.pops.get(id) {
                view.pop = p.value();
            }
            if let Some(e) = self.emphasis.get(id) {
                view.emphasis = e.value();
            }
        }
        let ghosts: Vec<(Node, View)> = self
            .ghosts
            .iter()
            .map(|g| {
                let mut view = g.view.clone();
                view.appear = g.fade.value().clamp(0.0, 1.0);
                (g.node.clone(), view)
            })
            .collect();
        self.renderer.paint(doc, &views, self.ring.frame(), &ghosts)
    }
}
