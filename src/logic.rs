//! Interactive logic: state, formulas, rules and timers.
//!
//! This is what turns a document from a picture into a small program, such
//! as a lesson the reader plays with: a slider drives a simulation, a
//! button pushes a message into a queue, a quiz checks an answer. It stays
//! data, so a model can write it and you can validate it, and it runs only
//! the [`expr`](crate::expr) formula language on the document's own state.
//!
//! Four pieces:
//!
//! - **State**: named values on the document (`"state": {"count": 0}`).
//! - **Formulas**: bind any prop to a formula with a leading `=`
//!   (`"bind": {"title": "='Count: ' + count"}`). `visible` hides a node
//!   while it is false and `emphasis` picks `low`/`normal`/`high`. A formula
//!   that is just a name (`"=volume"`) is two-way: a slider, toggle, input,
//!   choice, tabs or stepper bound that way writes the state back.
//! - **Rules**: the `update` action changes state when a node is pressed:
//!   `{"kind": "update", "if": "count < 10", "set": {"count": "count + 1"}, "else": {...}}`.
//!   Every formula in `set` reads the state from *before* the rule, so the
//!   assignments happen at once.
//! - **Timers**: `"timers": [{"every": 500, "if": "playing", "set": {...}}]`
//!   run a rule on a clock you drive with [`Document::tick`].
//!
//! State changes are ordinary revisioned patches (`set_state` operations),
//! so undo, diff and streaming keep working.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new(
//!     "counter",
//!     Node::new("page", "page")
//!         .child(Node::new("count", "value").prop("label", "Clicks").bind("value", "=clicks"))
//!         .child(Node::new("more", "button").prop("label", "Click")
//!             .on_press(Rule::new().set("clicks", "clicks + 1")))
//!         .child(Node::new("done", "toast").prop("message", "Ten!").bind("visible", "=clicks >= 10")),
//! )
//! .with_state("clicks", 0);
//! doc.validate()?;
//!
//! doc.press("more")?;
//! assert_eq!(doc.state("clicks"), Some(&Json::Num(1.0)));
//! // Renderers draw the resolved document: formulas filled in, hidden nodes gone.
//! let shown = doc.resolved();
//! assert_eq!(shown.node("count").unwrap().num_prop("value"), Some(1.0));
//! assert!(shown.node("done").is_none());
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use std::borrow::Cow;

use crate::expr::{truthy, Expr};
use crate::{Document, Emphasis, Error, Json, Node, Result};

/// Most named state values one document may hold.
pub const MAX_STATE: usize = 64;
/// Most timers one document may have.
pub const MAX_TIMERS: usize = 8;
/// Largest state, as JSON text, in bytes.
pub const MAX_STATE_BYTES: usize = 64 * 1024;
/// How many times one timer may catch up in a single [`Document::tick`].
const MAX_CATCH_UP: u32 = 4;

/// A change to the document's state: `set` these names to these formulas,
/// when `when` holds, and otherwise apply `otherwise`.
///
/// A value in `set` that is text is a formula; any other JSON value is
/// written as it is. To write text, quote it inside the formula: `"'done'"`.
///
/// ```
/// use weaver_genui::{Action, Rule};
///
/// let send = Rule::new()
///     .when("len(queue) < capacity")
///     .set("queue", "push(queue, next)")
///     .set("next", "next + 1")
///     .otherwise("blocked", true);
/// let _press: Action = send.into();
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    /// The condition, a formula. No condition means always.
    pub when: Option<String>,
    /// What to set when the condition holds.
    pub set: Vec<(String, Json)>,
    /// What to set when it does not.
    pub otherwise: Vec<(String, Json)>,
}

impl Rule {
    /// A rule that does nothing yet.
    pub fn new() -> Self {
        Rule::default()
    }

    /// Only apply `set` when the formula `condition` is true.
    pub fn when(mut self, condition: impl Into<String>) -> Self {
        self.when = Some(condition.into());
        self
    }

    /// Set the state `name` to `value` (a formula when it is text).
    pub fn set(mut self, name: impl Into<String>, value: impl Into<Json>) -> Self {
        self.set.push((name.into(), value.into()));
        self
    }

    /// When the condition is false, set `name` to `value` instead.
    pub fn otherwise(mut self, name: impl Into<String>, value: impl Into<Json>) -> Self {
        self.otherwise.push((name.into(), value.into()));
        self
    }

    /// Read a rule from the fields of an `update` action or a timer.
    pub fn from_json(value: &Json) -> Result<Rule> {
        let pairs = |key: &str| -> Result<Vec<(String, Json)>> {
            match value.get(key) {
                None | Some(Json::Null) => Ok(Vec::new()),
                Some(Json::Obj(fields)) => Ok(fields.clone()),
                Some(_) => Err(Error::Json(format!(
                    "{key:?} must be an object of state names"
                ))),
            }
        };
        let when = match value.get("if") {
            None | Some(Json::Null) => None,
            Some(Json::Str(s)) => Some(s.clone()),
            Some(Json::Bool(b)) => Some(b.to_string()),
            Some(_) => return Err(Error::Json("\"if\" must be a formula".into())),
        };
        Ok(Rule {
            when,
            set: pairs("set")?,
            otherwise: pairs("else")?,
        })
    }

    /// Write the rule's fields into `json` (an action or timer object).
    pub fn write(&self, mut json: Json) -> Json {
        if let Some(when) = &self.when {
            json.insert("if", when.as_str());
        }
        json.insert("set", Json::Obj(self.set.clone()));
        if !self.otherwise.is_empty() {
            json.insert("else", Json::Obj(self.otherwise.clone()));
        }
        json
    }

    fn check(&self, state: &Json) -> Result<()> {
        if self.set.is_empty() && self.otherwise.is_empty() {
            return Err(Error::Json("a rule needs \"set\" or \"else\"".into()));
        }
        if let Some(when) = &self.when {
            check_formula(when, state)?;
        }
        for (name, value) in self.set.iter().chain(&self.otherwise) {
            if state.get(name).is_none() {
                return Err(Error::Json(format!(
                    "a rule sets {name:?}, which is not in the document's state"
                )));
            }
            if let Json::Str(formula) = value {
                check_formula(formula, state)?;
            }
        }
        Ok(())
    }

    /// The state changes this rule makes, all computed from `state`.
    pub fn changes(&self, state: &Json) -> Result<Vec<(String, Json)>> {
        let holds = match &self.when {
            Some(c) => truthy(&Expr::parse(c)?.eval(state)?),
            None => true,
        };
        let pairs = if holds { &self.set } else { &self.otherwise };
        let mut out = Vec::with_capacity(pairs.len());
        for (name, value) in pairs {
            let next = match value {
                Json::Str(formula) => Expr::parse(formula)?.eval(state)?,
                literal => literal.clone(),
            };
            if state.get(name) != Some(&next) {
                out.push((name.clone(), next));
            }
        }
        Ok(out)
    }
}

/// A rule that runs every `every_ms` milliseconds of [`Document::tick`].
#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    /// The period, in milliseconds (at least 16).
    pub every_ms: f64,
    /// What to do each period.
    pub rule: Rule,
}

impl Timer {
    /// Run `rule` every `every_ms` milliseconds.
    pub fn every(every_ms: f64, rule: Rule) -> Self {
        Timer { every_ms, rule }
    }

    pub(crate) fn from_json(value: &Json) -> Result<Timer> {
        let every_ms = value
            .get("every")
            .and_then(Json::as_f64)
            .ok_or_else(|| Error::Json("a timer needs \"every\" (milliseconds)".into()))?;
        Ok(Timer {
            every_ms,
            rule: Rule::from_json(value)?,
        })
    }

    pub(crate) fn to_json(&self) -> Json {
        self.rule.write(Json::object().with("every", self.every_ms))
    }
}

impl From<Rule> for crate::Action {
    fn from(rule: Rule) -> Self {
        crate::Action::Update(rule)
    }
}

/// The formula of a binding, without its leading `=`.
pub(crate) fn formula(source: &str) -> Option<&str> {
    source.strip_prefix('=')
}

fn check_formula(source: &str, state: &Json) -> Result<Expr> {
    let expr = Expr::parse(source)?;
    if let Some(name) = expr.names().into_iter().find(|n| state.get(n).is_none()) {
        return Err(Error::Json(format!(
            "formula {source:?} reads {name:?}, which is not in the document's state"
        )));
    }
    Ok(expr)
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
        && !matches!(
            name,
            "true" | "false" | "null" | "and" | "or" | "not" | "pi" | "tau" | "e"
        )
}

/// Check the state, timers, formulas and rules of `doc`.
pub(crate) fn validate(doc: &Document) -> Result<()> {
    let fields = doc
        .state
        .as_obj()
        .ok_or_else(|| Error::Json("\"state\" must be an object".into()))?;
    if fields.len() > MAX_STATE {
        return Err(Error::Json(format!(
            "\"state\" has more than {MAX_STATE} values"
        )));
    }
    if let Some((name, _)) = fields.iter().find(|(name, _)| !is_name(name)) {
        return Err(Error::Json(format!(
            "state name {name:?} must be letters, digits and _, and not a keyword"
        )));
    }
    if doc.state.to_string().len() > MAX_STATE_BYTES {
        return Err(Error::Json(format!(
            "\"state\" is larger than {MAX_STATE_BYTES} bytes"
        )));
    }
    if doc.timers.len() > MAX_TIMERS {
        return Err(Error::Json(format!("more than {MAX_TIMERS} timers")));
    }
    for timer in &doc.timers {
        if !(16.0..=3_600_000.0).contains(&timer.every_ms) {
            return Err(Error::Json(
                "a timer's \"every\" must be 16..3600000 ms".into(),
            ));
        }
        timer
            .rule
            .check(&doc.state)
            .map_err(|e| context("timer", e))?;
    }
    for node in doc.nodes() {
        if let Some(bind) = node.bind.as_ref().and_then(Json::as_obj) {
            for (prop, source) in bind {
                if let Some(f) = source.as_str().and_then(formula) {
                    check_formula(f, &doc.state)
                        .map_err(|e| context(&format!("node {:?} bind.{prop}", node.id), e))?;
                }
            }
        }
        for action in node.actions.as_ref().and_then(Json::as_arr).unwrap_or(&[]) {
            let Some(body) = action.get("action") else {
                continue;
            };
            if body.get("kind").and_then(Json::as_str) == Some("update") {
                Rule::from_json(body)
                    .and_then(|rule| rule.check(&doc.state))
                    .map_err(|e| context(&format!("node {:?}", node.id), e))?;
            }
        }
    }
    Ok(())
}

fn context(place: &str, error: Error) -> Error {
    match error {
        Error::Json(message) => Error::Json(format!("{place}: {message}")),
        other => other,
    }
}

impl Document {
    /// Add a named state value (builder style).
    pub fn with_state(mut self, name: impl Into<String>, value: impl Into<Json>) -> Self {
        self.state.insert(name, value);
        self
    }

    /// Add a timer (builder style). Drive it with [`tick`](Self::tick).
    pub fn with_timer(mut self, every_ms: f64, rule: Rule) -> Self {
        self.timers.push(Timer::every(every_ms, rule));
        self
    }

    /// The state value `name`.
    pub fn state(&self, name: &str) -> Option<&Json> {
        self.state.get(name)
    }

    /// Evaluate a formula against this document's state.
    pub fn eval(&self, formula: &str) -> Result<Json> {
        Expr::parse(formula)?.eval(&self.state)
    }

    /// Whether any node computes a prop with a formula.
    pub fn has_formulas(&self) -> bool {
        self.nodes().any(|n| {
            n.bind.as_ref().and_then(Json::as_obj).is_some_and(|b| {
                b.iter()
                    .any(|(_, s)| s.as_str().and_then(formula).is_some())
            })
        })
    }

    /// The document as it should be drawn: every formula evaluated into its
    /// prop, `visible: false` nodes left out, `emphasis` applied. A document
    /// without formulas is returned as it is.
    ///
    /// A formula that fails (say, it divides by zero) leaves its prop as the
    /// literal value, if there is one; see [`logic_errors`](Self::logic_errors).
    pub fn resolved(&self) -> Cow<'_, Document> {
        if !self.has_formulas() {
            return Cow::Borrowed(self);
        }
        let mut doc = self.clone();
        resolve(&mut doc.root, &self.state);
        Cow::Owned(doc)
    }

    /// The node `id` as it is drawn (see [`resolved`](Self::resolved)), or
    /// `None` when it does not exist or is hidden.
    pub fn resolved_node(&self, id: &str) -> Option<Node> {
        self.resolved().node(id).cloned()
    }

    /// Every formula that fails right now, as `"node.prop: message"`.
    /// Handy to show a model what it got wrong.
    pub fn logic_errors(&self) -> Vec<String> {
        let mut out = Vec::new();
        for node in self.nodes() {
            for (prop, source) in node.bind.as_ref().and_then(Json::as_obj).unwrap_or(&[]) {
                if let Some(f) = source.as_str().and_then(formula) {
                    if let Err(e) = Expr::parse(f).and_then(|e| e.eval(&self.state)) {
                        out.push(format!("{}.{prop}: {e}", node.id));
                    }
                }
            }
        }
        out
    }

    /// Apply `rule` to the state as one patch. Returns whether anything
    /// changed.
    pub fn run_rule(&mut self, rule: &Rule) -> Result<bool> {
        let changes = rule.changes(&self.state)?;
        if changes.is_empty() {
            return Ok(false);
        }
        let mut patch = self.patch(format!("rule-{}", self.revision));
        for (name, value) in changes {
            patch = patch.set_state(name, value);
        }
        self.apply(patch)?;
        Ok(true)
    }

    /// Advance the document's timers by `dt_ms` milliseconds, running each
    /// one that comes due. Returns whether the state changed.
    ///
    /// ```
    /// use weaver_genui::prelude::*;
    ///
    /// let mut doc = Document::new("clock", Node::new("t", "value").prop("label", "Seconds").bind("value", "=seconds"))
    ///     .with_state("seconds", 0)
    ///     .with_timer(1000.0, Rule::new().set("seconds", "seconds + 1"));
    /// doc.tick(2500.0)?;
    /// assert_eq!(doc.state("seconds"), Some(&Json::Num(2.0)));
    /// # Ok::<(), weaver_genui::Error>(())
    /// ```
    pub fn tick(&mut self, dt_ms: f64) -> Result<bool> {
        if self.timers.is_empty() || !dt_ms.is_finite() || dt_ms <= 0.0 {
            return Ok(false);
        }
        self.clocks.resize(self.timers.len(), 0.0);
        let mut changed = false;
        for i in 0..self.timers.len() {
            let every = self.timers[i].every_ms.max(16.0);
            self.clocks[i] += dt_ms;
            let mut runs = 0;
            while self.clocks[i] >= every {
                self.clocks[i] -= every;
                runs += 1;
                if runs > MAX_CATCH_UP {
                    // Too far behind (a paused tab): drop the backlog.
                    self.clocks[i] %= every;
                    break;
                }
                let rule = self.timers[i].rule.clone();
                changed |= self.run_rule(&rule)?;
            }
        }
        Ok(changed)
    }

    /// The state name a two-way formula binds `prop` of `node` to.
    pub(crate) fn model_of(&self, node: &Node, prop: &str) -> Option<String> {
        let source = formula(node.binding(prop)?)?;
        let expr = Expr::parse(source).ok()?;
        let name = expr.as_name()?;
        self.state.get(name).map(|_| name.to_owned())
    }
}

fn resolve(node: &mut Node, state: &Json) {
    node.children.retain(|child| visible(child, state));
    let Some(Json::Obj(bind)) = node.bind.take() else {
        for child in &mut node.children {
            resolve(child, state);
        }
        return;
    };
    let mut kept = Vec::new();
    for (prop, source) in bind {
        let Some(f) = source.as_str().and_then(formula) else {
            kept.push((prop, source));
            continue;
        };
        let Ok(value) = Expr::parse(f).and_then(|e| e.eval(state)) else {
            continue;
        };
        match prop.as_str() {
            "visible" => {}
            "emphasis" => {
                if let Some(e) = value.as_str().and_then(Emphasis::parse) {
                    node.emphasis = e;
                }
            }
            _ => node.props.insert(prop, value),
        }
    }
    node.bind = (!kept.is_empty()).then_some(Json::Obj(kept));
    for child in &mut node.children {
        resolve(child, state);
    }
}

fn visible(node: &Node, state: &Json) -> bool {
    match node.binding("visible").and_then(formula) {
        Some(f) => Expr::parse(f)
            .and_then(|e| e.eval(state))
            .map_or(true, |v| truthy(&v)),
        None => node.get("visible").and_then(Json::as_bool) != Some(false),
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    /// The bounded channel from the README lesson: capacity 1, a sender
    /// that suspends when the buffer is full, a receiver that frees it.
    fn channel() -> Document {
        Document::from_json(include_str!("../examples/lessons/channel.wui.json")).unwrap()
    }

    #[test]
    fn a_rule_runs_on_press_and_formulas_follow() {
        let mut doc = channel();
        assert_eq!(
            doc.resolved().node("buffer").unwrap().str_prop("title"),
            Some("Empty")
        );
        doc.press("send").unwrap();
        assert_eq!(
            doc.resolved().node("buffer").unwrap().str_prop("title"),
            Some("Msg 1")
        );
        doc.press("send").unwrap(); // full: the sender suspends
        assert_eq!(doc.state("waiting"), Some(&Json::Num(2.0)));
        let shown = doc.resolved();
        assert_eq!(shown.node("tx").unwrap().emphasis, Emphasis::High);
        assert_eq!(
            shown.node("tx-state").unwrap().str_prop("label"),
            Some("suspended: Msg 2")
        );
        doc.press("recv").unwrap(); // frees the slot; msg 2 moves in
        assert_eq!(doc.state("received"), Some(&Json::Num(1.0)));
        assert_eq!(
            doc.resolved().node("buffer").unwrap().str_prop("title"),
            Some("Msg 2")
        );
        assert_eq!(
            doc.resolved().node("tx-state").unwrap().str_prop("label"),
            Some("ready")
        );
    }

    #[test]
    fn two_way_bindings_write_state() {
        let mut doc = Document::new(
            "wave",
            Node::new("page", "page")
                .child(
                    Node::new("amp", "slider")
                        .prop("label", "Amplitude")
                        .prop("min", 0)
                        .prop("max", 5)
                        .bind("value", "=amp"),
                )
                .child(
                    Node::new("on", "toggle")
                        .prop("label", "Show")
                        .bind("on", "=show"),
                )
                .child(
                    Node::new("plot", "chart")
                        .bind("series", "=map(range(8), i => amp * i)")
                        .bind("visible", "=show"),
                ),
        )
        .with_state("amp", 1)
        .with_state("show", true);
        doc.validate().unwrap();
        doc.set_value("amp", 9).unwrap(); // clamped to max
        assert_eq!(doc.state("amp"), Some(&Json::Num(5.0)));
        let mut focus = Focus::new();
        focus.set("amp");
        focus.key(&mut doc, Key::Left).unwrap();
        assert!(doc.state("amp").unwrap().as_f64().unwrap() < 5.0);
        doc.press("on").unwrap();
        assert_eq!(doc.state("show"), Some(&Json::Bool(false)));
        assert!(doc.resolved().node("plot").is_none());
        assert!(!doc.focus_order().contains(&"plot"));
        // Undo works on state like on anything else.
        let mut history = History::new();
        history.edit(&mut doc, |d| d.press("on")).unwrap();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.state("show"), Some(&Json::Bool(false)));
    }

    #[test]
    fn bad_logic_is_a_validation_error() {
        let base = || {
            Document::new(
                "d",
                Node::new("v", "value")
                    .prop("label", "x")
                    .bind("value", "=count"),
            )
            .with_state("count", 0)
        };
        assert!(base().validate().is_ok());
        let typo = Document::new(
            "d",
            Node::new("v", "value")
                .prop("label", "x")
                .bind("value", "=cuont"),
        )
        .with_state("count", 0);
        assert!(typo.validate().unwrap_err().to_string().contains("cuont"));
        let syntax = Document::new(
            "d",
            Node::new("v", "value")
                .prop("label", "x")
                .bind("value", "=count +"),
        )
        .with_state("count", 0);
        assert!(syntax.validate().is_err());
        let rule = base().with_timer(100.0, Rule::new().set("nope", 1));
        assert!(rule.validate().is_err());
    }

    #[test]
    fn json_round_trips_state_and_timers() {
        let doc = channel().with_timer(
            500.0,
            Rule::new().when("auto").set("received", "received + 1"),
        );
        let doc = doc.with_state("auto", false);
        let again = Document::from_json(&doc.to_json()).unwrap();
        assert_eq!(again, doc);
        assert_eq!(again.timers, doc.timers);
    }

    #[test]
    fn timers_catch_up_but_not_forever() {
        let mut doc = Document::new(
            "d",
            Node::new("v", "value")
                .prop("label", "n")
                .bind("value", "=n"),
        )
        .with_state("n", 0)
        .with_timer(100.0, Rule::new().set("n", "n + 1"));
        doc.tick(250.0).unwrap();
        assert_eq!(doc.state("n"), Some(&Json::Num(2.0)));
        doc.tick(60_000.0).unwrap();
        assert!(doc.state("n").unwrap().as_f64().unwrap() <= 7.0);
    }
}
