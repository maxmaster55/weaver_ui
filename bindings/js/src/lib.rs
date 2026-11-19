//! JavaScript bindings for `weaver-genui`, built with `wasm-bindgen`.
//!
//! The JS-facing API lives in `js/index.js`, which wraps these exports and
//! turns their JSON strings into plain objects. Values cross the boundary
//! as JSON text so the bindings stay small and need no serde.

use std::collections::BTreeMap;

use wasm_bindgen::prelude::*;
use weaver_genui::layout::DocumentLayout;
use weaver_genui::render::{self, SvgRenderer};
use weaver_genui::{
    Activation, Catalog, Focus, History, Json, Key, Patch, SignalType, SignalValue,
};

type Values = BTreeMap<String, Json>;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

fn parse(json: &str) -> Result<Json, JsError> {
    json.parse::<Json>().map_err(js_err)
}

/// A theme by name: `"rune"` (the default), `"pixel"`, `"dark"` or `"light"`.
fn theme(name: Option<&str>) -> render::Theme {
    name.and_then(render::Theme::named).unwrap_or_default()
}

/// The catalog a JS caller names: `"desktop"` or the standard one.
fn catalog_named(name: Option<String>) -> Catalog {
    match name.as_deref() {
        Some("desktop") => Catalog::desktop(),
        _ => Catalog::standard(),
    }
}

/// Builds a document from a model's reply as it streams in.
#[wasm_bindgen]
pub struct DocumentStream {
    inner: weaver_genui::DocumentStream,
}

#[wasm_bindgen]
impl DocumentStream {
    /// A stream checked against the named catalog.
    #[wasm_bindgen(constructor)]
    pub fn new(catalog: Option<String>) -> DocumentStream {
        DocumentStream {
            inner: weaver_genui::DocumentStream::with_catalog(catalog_named(catalog)),
        }
    }

    /// Add text. Returns the document so far when it changed.
    pub fn push(&mut self, chunk: &str) -> Option<Document> {
        self.inner.push(chunk).cloned().map(Document::wrap)
    }

    /// The whole reply, strictly parsed and validated.
    pub fn finish(self) -> Result<Document, JsError> {
        self.inner.finish().map(Document::wrap).map_err(js_err)
    }
}

/// A JSON Schema (draft 2020-12) for documents of the named catalog, as text.
#[wasm_bindgen(js_name = catalogSchema)]
pub fn catalog_schema(catalog: Option<String>) -> String {
    catalog_named(catalog).json_schema().to_string()
}

/// A short guide to the named catalog, for a model's system prompt.
#[wasm_bindgen(js_name = catalogPrompt)]
pub fn catalog_prompt(catalog: Option<String>) -> String {
    catalog_named(catalog).prompt()
}

/// A validated UI document.
#[wasm_bindgen]
pub struct Document {
    inner: weaver_genui::Document,
    /// Every change made through these methods is one undo step.
    history: History,
}

impl Document {
    fn wrap(inner: weaver_genui::Document) -> Document {
        Document {
            inner,
            history: History::new(),
        }
    }
}

#[wasm_bindgen]
impl Document {
    /// Parse a WUI JSON document. `catalog` is `"standard"` (default) or
    /// `"desktop"` (deeper trees, more nodes).
    #[wasm_bindgen(js_name = fromJson)]
    pub fn from_json(json: &str, catalog: Option<String>) -> Result<Document, JsError> {
        let inner =
            weaver_genui::Document::from_json_with(json, catalog_named(catalog)).map_err(js_err)?;
        inner.validate().map_err(js_err)?;
        Ok(Document {
            inner,
            history: History::new(),
        })
    }

    /// The document as JSON text.
    #[wasm_bindgen(js_name = toJson)]
    pub fn to_json(&self) -> String {
        self.inner.to_json()
    }

    /// The current revision. Every applied patch or local change bumps it.
    #[wasm_bindgen(getter)]
    pub fn revision(&self) -> f64 {
        self.inner.revision as f64
    }

    /// Apply a JSON patch atomically. Throws, leaving the document as it
    /// was, if the patch is stale or would make the document invalid.
    #[wasm_bindgen(js_name = applyPatch)]
    pub fn apply_patch(&mut self, json: &str) -> Result<(), JsError> {
        let patch = Patch::from_json(json).map_err(js_err)?;
        self.history.apply(&mut self.inner, patch).map_err(js_err)
    }

    /// The patch (as JSON text) that turns this document into the document
    /// `json`. Nodes are matched by id, so only what changed is touched.
    pub fn diff(&self, json: &str) -> Result<String, JsError> {
        let target = weaver_genui::Document::from_json(json).map_err(js_err)?;
        Ok(self.inner.diff(&target).to_json())
    }

    /// Set one prop on one node (as a JSON value), as a one-step patch.
    #[wasm_bindgen(js_name = setProp)]
    pub fn set_prop(&mut self, node_id: &str, prop: &str, value_json: &str) -> Result<(), JsError> {
        let value = parse(value_json)?;
        let patch = self.inner.patch("set").set(node_id, prop, value);
        self.history.apply(&mut self.inner, patch).map_err(js_err)
    }

    /// One node as JSON text, or `undefined`.
    pub fn node(&self, id: &str) -> Option<String> {
        self.inner.node(id).map(|n| n.to_json().to_string())
    }

    /// Press a node by id. Returns the activation as JSON text.
    pub fn press(&mut self, node_id: &str) -> Result<String, JsError> {
        self.history
            .edit(&mut self.inner, |doc| doc.press(node_id))
            .map(activation_json)
            .map_err(js_err)
    }

    /// Press whatever control is under `(x, y)` in a `width × height`
    /// layout. Returns the activation as JSON text.
    #[wasm_bindgen(js_name = pressAt)]
    pub fn press_at(&mut self, width: f64, height: f64, x: f64, y: f64) -> Result<String, JsError> {
        let layout = self.inner.layout(width, height);
        self.history
            .edit(&mut self.inner, |doc| doc.press_at(&layout, x, y))
            .map(activation_json)
            .map_err(js_err)
    }

    /// Handle a DOM key (`KeyboardEvent.key`) with `focused` holding the
    /// keyboard. Returns `{ focus, handled, activation }` as JSON text.
    /// Tab past the last control (or Shift-Tab before the first) leaves the
    /// document: focus becomes `null` and `handled` is false, so the page's
    /// own tab order carries on.
    pub fn key(
        &mut self,
        focused: Option<String>,
        key: &str,
        shift: bool,
    ) -> Result<String, JsError> {
        let reply = |focus: Option<&str>, handled: bool, activation: Activation| {
            let focus = focus.map_or(Json::Null, Json::from);
            let activation = parse(&activation_json(activation)).unwrap_or(Json::Null);
            Json::object()
                .with("focus", focus)
                .with("handled", handled)
                .with("activation", activation)
                .to_string()
        };
        let Some(key) = Key::from_dom(key, shift) else {
            return Ok(reply(focused.as_deref(), false, Activation::None));
        };
        let mut focus = Focus::new();
        if let Some(id) = &focused {
            focus.set(id.clone());
        }
        if matches!(key, Key::Tab | Key::ShiftTab) {
            let order = self.inner.focus_order();
            let at = focus
                .current(&self.inner)
                .and_then(|id| order.iter().position(|o| *o == id));
            let leaving = match (key, at) {
                (Key::Tab, Some(at)) => at + 1 == order.len(),
                (Key::ShiftTab, Some(0)) => true,
                _ => order.is_empty(),
            };
            if leaving {
                return Ok(reply(None, false, Activation::None));
            }
        }
        // Typing and arrow presses on one control undo together; a press
        // (Enter or Space) is a step of its own.
        let group = match (&focused, key) {
            (_, Key::Enter | Key::Space) | (None, _) => None,
            (Some(id), _) => Some(format!("key:{id}")),
        };
        let activation = match group {
            Some(group) => self
                .history
                .edit_grouped(&mut self.inner, &group, |doc| focus.key(doc, key)),
            None => self
                .history
                .edit(&mut self.inner, |doc| focus.key(doc, key)),
        }
        .map_err(js_err)?;
        // Navigation keys are ours while a control has focus; a typed
        // character only counts if it changed something, so page
        // shortcuts keep working on other controls.
        // Escape closing a dialog counts even with nothing focused.
        let handled = activation != Activation::None
            || (focus.get().is_some() && !matches!(key, Key::Char(_) | Key::Backspace));
        Ok(reply(focus.get(), handled, activation))
    }

    /// The focusable node under `(x, y)` in a `width × height` layout.
    #[wasm_bindgen(js_name = focusableAt)]
    pub fn focusable_at(&self, width: f64, height: f64, x: f64, y: f64) -> Option<String> {
        let layout = self.inner.layout(width, height);
        let order = self.inner.focus_order();
        // The deepest match is the last in tree order.
        order
            .into_iter()
            .rev()
            .find(|id| {
                layout.get(*id).is_some_and(|r| {
                    x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height
                })
            })
            .map(str::to_owned)
    }

    /// Interactive node ids in Tab order, as JSON text.
    #[wasm_bindgen(js_name = focusOrder)]
    pub fn focus_order(&self) -> String {
        Json::from(self.inner.focus_order()).to_string()
    }

    /// Set a control's value (slider, toggle, choice, ...) as a user would.
    #[wasm_bindgen(js_name = setValue)]
    pub fn set_value(&mut self, node_id: &str, value_json: &str) -> Result<(), JsError> {
        let value = parse(value_json)?;
        // Dragging a slider sends many values; they undo as one step.
        let group = format!("value:{node_id}");
        self.history
            .edit_grouped(&mut self.inner, &group, |doc| doc.set_value(node_id, value))
            .map_err(js_err)
    }

    /// Step back. Returns the patch applied (JSON text), or `undefined`
    /// when there is nothing to undo.
    pub fn undo(&mut self) -> Result<Option<String>, JsError> {
        let patch = self.history.undo(&mut self.inner).map_err(js_err)?;
        Ok(patch.map(|p| p.to_json()))
    }

    /// Step forward after an undo. Returns the patch applied (JSON text),
    /// or `undefined` when there is nothing to redo.
    pub fn redo(&mut self) -> Result<Option<String>, JsError> {
        let patch = self.history.redo(&mut self.inner).map_err(js_err)?;
        Ok(patch.map(|p| p.to_json()))
    }

    /// Whether `undo` would do something.
    #[wasm_bindgen(getter, js_name = canUndo)]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether `redo` would do something.
    #[wasm_bindgen(getter, js_name = canRedo)]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Run the document's timers for `dt_ms` milliseconds. Returns whether
    /// the state changed (then show the document again).
    pub fn tick(&mut self, dt_ms: f64) -> Result<bool, JsError> {
        self.inner.tick(dt_ms).map_err(js_err)
    }

    /// Whether the document has timers, so a host keeps ticking it.
    #[wasm_bindgen(getter, js_name = hasTimers)]
    pub fn has_timers(&self) -> bool {
        !self.inner.timers.is_empty()
    }

    /// The whole state as JSON text (an object).
    #[wasm_bindgen(js_name = stateJson)]
    pub fn state_json(&self) -> String {
        self.inner.state.to_string()
    }

    /// Set one state value (JSON text), as a one-step change.
    #[wasm_bindgen(js_name = setState)]
    pub fn set_state(&mut self, name: &str, value_json: &str) -> Result<(), JsError> {
        let value = parse(value_json)?;
        let patch = self.inner.patch("state").set_state(name, value);
        self.history.apply(&mut self.inner, patch).map_err(js_err)
    }

    /// Evaluate a formula against the state. Returns JSON text.
    pub fn eval(&self, formula: &str) -> Result<String, JsError> {
        self.inner
            .eval(formula)
            .map(|v| v.to_string())
            .map_err(js_err)
    }

    /// Formulas that fail right now, as JSON text (an array of strings).
    #[wasm_bindgen(js_name = logicErrors)]
    pub fn logic_errors(&self) -> String {
        weaver_genui::Json::from(self.inner.logic_errors()).to_string()
    }

    /// Advice on making a lesson teach well, as JSON text (an array of strings).
    pub fn hints(&self) -> String {
        weaver_genui::Json::from(self.inner.hints()).to_string()
    }

    /// Node rectangles for a `width × height` area, as JSON text:
    /// `{ "id": { "x", "y", "width", "height" } }`.
    pub fn layout(&self, width: f64, height: f64) -> String {
        layout_json(&self.inner.layout(width, height))
    }
}

fn activation_json(a: Activation) -> String {
    let json = match a {
        Activation::None => Json::object().with("type", "none"),
        Activation::Changed => Json::object().with("type", "changed"),
        Activation::Command { command_id, args } => Json::object()
            .with("type", "command")
            .with("command", command_id)
            .with("args", args.unwrap_or(Json::Null)),
        Activation::Emit {
            node_id,
            event,
            confirm,
            value,
        } => Json::object()
            .with("type", "emit")
            .with("node", node_id)
            .with("event", event)
            .with("confirm", confirm)
            .with("value", value.unwrap_or(Json::Null)),
    };
    json.to_string()
}

fn layout_json(layout: &DocumentLayout) -> String {
    let mut out = Json::object();
    for (id, r) in layout {
        out.insert(
            id,
            Json::object()
                .with("x", r.x)
                .with("y", r.y)
                .with("width", r.width)
                .with("height", r.height),
        );
    }
    out.to_string()
}

/// Live values that documents bind to with `"bind": { "value": "cpu" }`.
#[wasm_bindgen]
#[derive(Default)]
pub struct Signals {
    inner: weaver_genui::Signals<Values>,
    values: Values,
}

#[wasm_bindgen]
impl Signals {
    /// No sources yet.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Signals {
        Signals::default()
    }

    /// Set a source to a JSON value: a number, string, boolean or array of
    /// numbers. The first value decides the source's type.
    pub fn set(&mut self, id: &str, value_json: &str) -> Result<(), JsError> {
        let value = parse(value_json)?;
        if !self.values.contains_key(id) {
            let key = id.to_owned();
            let signal_type = match &value {
                Json::Num(_) => SignalType::Number,
                Json::Bool(_) => SignalType::Boolean,
                Json::Arr(_) => SignalType::Series,
                _ => SignalType::Text,
            };
            self.inner
                .register(id, signal_type, move |values: &Values| {
                    read(values.get(&key), signal_type)
                });
        }
        self.values.insert(id.to_owned(), value);
        Ok(())
    }

    /// Mark a source offline (shown as such instead of a stale value).
    pub fn clear(&mut self, id: &str) {
        self.values.remove(id);
    }

    /// Sample bound numbers into their history (about once a second).
    pub fn tick(&mut self, doc: &Document, now_ms: f64) {
        self.inner.tick(&doc.inner, &self.values, now_ms as u32);
    }
}

fn read(value: Option<&Json>, signal_type: SignalType) -> SignalValue {
    use weaver_genui::DataQuality::Live;
    match (value, signal_type) {
        (Some(Json::Num(n)), _) => SignalValue::live(*n),
        (Some(Json::Bool(b)), _) => SignalValue::boolean(*b, Live),
        (Some(Json::Str(s)), _) => SignalValue::text(s.clone(), Live),
        (Some(Json::Arr(items)), _) => {
            SignalValue::series(items.iter().filter_map(Json::as_f64).collect(), Live)
        }
        _ => SignalValue::offline(),
    }
}

/// Draws documents to SVG strings.
#[wasm_bindgen]
pub struct Renderer {
    inner: SvgRenderer,
}

#[wasm_bindgen]
impl Renderer {
    /// A renderer for a `width × height` area. `theme` is `"rune"` (the default),
    /// `"pixel"`, `"dark"` or `"light"`.
    #[wasm_bindgen(constructor)]
    pub fn new(width: f64, height: f64, theme_name: Option<String>) -> Renderer {
        Renderer {
            inner: SvgRenderer::new(width, height).theme(theme(theme_name.as_deref())),
        }
    }

    /// The document as an SVG string.
    pub fn render(&self, doc: &Document) -> String {
        self.inner.render(&doc.inner)
    }

    /// The document as an SVG string, with bound props read from `signals`.
    #[wasm_bindgen(js_name = renderLive)]
    pub fn render_live(&self, doc: &Document, signals: &Signals) -> String {
        self.inner
            .render_live(&doc.inner, &signals.inner, &signals.values)
    }
}

/// An animated rendering: call `show` when the document changes and
/// `advance` every frame.
#[wasm_bindgen]
pub struct Scene {
    inner: render::Scene,
}

#[wasm_bindgen]
impl Scene {
    /// A scene for a `width × height` area. `theme` is `"rune"` (the default),
    /// `"pixel"`, `"dark"` or `"light"`.
    #[wasm_bindgen(constructor)]
    pub fn new(width: f64, height: f64, theme_name: Option<String>) -> Scene {
        let renderer = SvgRenderer::new(width, height).theme(theme(theme_name.as_deref()));
        Scene {
            inner: render::Scene::new(renderer),
        }
    }

    /// Show a document (the first call animates it in; later calls
    /// animate the changes).
    pub fn show(&mut self, doc: &Document) {
        self.inner.show(&doc.inner);
    }

    /// Show a document with live values.
    #[wasm_bindgen(js_name = showLive)]
    pub fn show_live(&mut self, doc: &Document, signals: &Signals) {
        self.inner
            .show_live(&doc.inner, &signals.inner, &signals.values);
    }

    /// Step the animation by `dt` seconds. Returns `true` while moving.
    pub fn advance(&mut self, dt: f64) -> bool {
        self.inner.advance(dt)
    }

    /// Jump to the end of every animation.
    pub fn settle(&mut self) {
        self.inner.settle();
    }

    /// Skip animation (for users who prefer reduced motion).
    #[wasm_bindgen(js_name = setReducedMotion)]
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.inner.set_reduced_motion(reduced);
    }

    /// Draw a focus ring around `id`, or hide it with `undefined`.
    pub fn focus(&mut self, id: Option<String>) {
        self.inner.focus(id.as_deref());
    }

    /// The current frame as an SVG string.
    pub fn svg(&self) -> String {
        self.inner.svg()
    }
}
