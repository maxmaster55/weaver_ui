//! Animated rendering (the `svg` + `motion` features).

use std::collections::{BTreeMap, HashMap};

use weave_core::{Animated, MotionToken, SpringConfig};
use weaver_layout::AnimatedLayout;

use super::{static_views, SvgRenderer, View};
use crate::{Document, Signals};

struct Appear {
    spring: Animated<f64>,
    starts_at: f64,
}

/// Animates a document as it is shown and changed.
///
/// Call [`show`](Self::show) (or [`show_live`](Self::show_live)) whenever
/// the document or its data changes, [`advance`](Self::advance) every
/// frame, and draw [`svg`](Self::svg). New nodes rise in one after another,
/// nodes that move spring to their new place, and numbers, gauges and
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
    spring: SpringConfig,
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
            spring: MotionToken::DefaultSpatial
                .spring_config()
                .expect("spatial tokens are springs"),
            clock: 0.0,
            stagger: 0.07,
            reduced_motion: false,
        }
    }

    /// Delay between consecutive new nodes appearing (default 0.07 s).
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

    /// Show a document using its literal props.
    pub fn show(&mut self, doc: &Document) {
        let (w, h) = self.renderer.size();
        let layout = doc.layout(w, h);
        let views = static_views(doc, &layout, |_, _| None, |_| Vec::new());
        self.retarget(doc, views);
    }

    /// Show a document with live values from `signals`.
    pub fn show_live<C>(&mut self, doc: &Document, signals: &Signals<C>, context: &C) {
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
        let mut delay = 0.0;
        for node in doc.nodes() {
            let id = &node.id;
            let view = &views[id];
            if !self.appear.contains_key(id) {
                let mut spring = Animated::new(0.0, 0.0, self.spring);
                if self.reduced_motion {
                    spring = Animated::resting(1.0, self.spring);
                }
                self.appear.insert(
                    id.clone(),
                    Appear {
                        spring,
                        starts_at: self.clock + delay,
                    },
                );
                delay += self.stagger;
            }
            if let Some(n) = view.number {
                let value = self
                    .numbers
                    .entry(id.clone())
                    .or_insert_with(|| Animated::resting(0.0, self.spring));
                value.set_target(n);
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
        self.numbers.retain(|id, _| views.contains_key(id));
        self.series.retain(|id, _| views.contains_key(id));
        self.boxes
            .set_targets(views.iter().map(|(id, v)| (id.clone(), v.rect)));
        self.targets = views;
        self.doc = Some(doc.clone());
        if self.reduced_motion {
            self.settle();
        }
    }

    /// Jump every animation to its end.
    pub fn settle(&mut self) {
        for a in self.appear.values_mut() {
            a.spring.set_target(1.0);
            a.spring.settle();
        }
        for n in self.numbers.values_mut() {
            n.settle();
        }
        for v in self.series.values_mut().flatten() {
            v.settle();
        }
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
            }
            active |= a.spring.advance(dt) || a.spring.target() < 1.0;
        }
        for n in self.numbers.values_mut() {
            active |= n.advance(dt);
        }
        for v in self.series.values_mut().flatten() {
            active |= v.advance(dt);
        }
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
            if let Some(n) = self.numbers.get(id) {
                if let Some(target) = view.number {
                    view.number = Some(n.value());
                    view.places = Some(super::places_of(target));
                }
            }
            if let Some(s) = self.series.get(id) {
                view.series = Some(s.iter().map(Animated::value).collect());
            }
        }
        self.renderer.paint(doc, &views)
    }
}
