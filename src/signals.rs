//! Reactive sources: live data that documents bind to.
//!
//! A document never contains live values. A node *binds* a prop to a source
//! id (`"bind": {"value": "host.cpu"}`), and the host registers a reader for
//! that id. Readers receive a context you choose (your app state), so the
//! document stays plain data and the host stays in control.
//!
//! ```
//! use weaver_genui::{DataQuality, Signals};
//!
//! struct Host { cpu: f64, name: String }
//!
//! let mut signals = Signals::<Host>::new();
//! signals.number("host.cpu", |h| h.cpu);
//! signals.text("host.name", |h| h.name.clone());
//!
//! let host = Host { cpu: 37.5, name: "atlas".into() };
//! assert_eq!(signals.read("host.cpu", &host).number, Some(37.5));
//! assert_eq!(signals.read("host.name", &host).text, "atlas");
//! // Unknown sources are offline, never a made-up value.
//! assert_eq!(signals.read("nope", &host).quality, DataQuality::Offline);
//! ```

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::marker::PhantomData;
use std::sync::Arc;

use crate::{Document, Node};

/// How fresh, and how truthful, a bound reading is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataQuality {
    /// Read now, from a live source.
    Live,
    /// Read from a recent cache.
    Cached,
    /// Known to be old.
    Stale,
    /// A fixture, not a real reading.
    Demo,
    /// The source could not be read.
    Offline,
    /// The source was refused.
    Denied,
}

impl DataQuality {
    /// The word the user reads. The quality is never colour-only.
    pub fn label(&self) -> &'static str {
        match self {
            DataQuality::Live => "LIVE",
            DataQuality::Cached => "CACHED",
            DataQuality::Stale => "STALE",
            DataQuality::Demo => "DEMO",
            DataQuality::Offline => "OFFLINE",
            DataQuality::Denied => "DENIED",
        }
    }
}

/// One resolved reading.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalValue {
    /// How the reading was obtained.
    pub quality: DataQuality,
    /// The reading as text, empty when there is nothing to show.
    pub text: String,
    /// The reading as a number, when the source produced one.
    pub number: Option<f64>,
    /// The reading as a boolean, when the source produced one.
    pub boolean: Option<bool>,
    /// A bounded time series, when the source produced one.
    pub series: Vec<f64>,
}

impl SignalValue {
    /// A reading that does not exist. Never a made-up number.
    pub fn offline() -> Self {
        SignalValue {
            quality: DataQuality::Offline,
            text: String::new(),
            number: None,
            boolean: None,
            series: Vec::new(),
        }
    }

    /// A live reading.
    pub fn live(number: f64) -> Self {
        SignalValue {
            quality: DataQuality::Live,
            text: format_number(number),
            number: Some(number),
            boolean: None,
            series: Vec::new(),
        }
    }

    /// A demo fixture.
    pub fn demo(number: f64) -> Self {
        SignalValue {
            quality: DataQuality::Demo,
            text: format_number(number),
            number: Some(number),
            boolean: None,
            series: Vec::new(),
        }
    }

    /// A text reading.
    pub fn text(value: impl Into<String>, quality: DataQuality) -> Self {
        Self {
            quality,
            text: value.into(),
            number: None,
            boolean: None,
            series: Vec::new(),
        }
    }

    /// A boolean reading.
    pub fn boolean(value: bool, quality: DataQuality) -> Self {
        Self {
            quality,
            text: value.to_string(),
            number: None,
            boolean: Some(value),
            series: Vec::new(),
        }
    }

    /// A series reading. Too long or non-finite series read as offline.
    pub fn series(values: Vec<f64>, quality: DataQuality) -> Self {
        if values.len() > MAX_HISTORY_SAMPLES || values.iter().any(|value| !value.is_finite()) {
            return Self::offline();
        }
        Self {
            quality,
            text: String::new(),
            number: None,
            boolean: None,
            series: values,
        }
    }
}

/// Runtime type declared for a registered WUI signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalType {
    /// A finite number.
    Number,
    /// Text.
    Text,
    /// True or false.
    Boolean,
    /// A bounded list of numbers.
    Series,
}

type SignalReader<C> = Arc<dyn Fn(&C) -> SignalValue + Send + Sync>;

struct SignalSource<C> {
    signal_type: SignalType,
    read: SignalReader<C>,
}

/// Extensible source catalog shared by bindings, subscriptions, and history.
/// Readers are sampled by the host on render cadence and may capture shared
/// application state, so generated UI never needs a special case per source.
pub struct SignalRegistry<C = ()> {
    sources: BTreeMap<String, SignalSource<C>>,
    context: PhantomData<fn(&C)>,
}

impl<C> Default for SignalRegistry<C> {
    fn default() -> Self {
        Self {
            sources: BTreeMap::new(),
            context: PhantomData,
        }
    }
}

/// Most sources one registry holds.
pub const MAX_SOURCES: usize = 256;

impl<C> SignalRegistry<C> {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with a few fixed demo sources (`demo.server.*`), handy
    /// for previews and tests.
    pub fn with_demo_sources() -> Self {
        let mut registry = Self::new();
        registry.register_builtins();
        registry
    }

    /// Register a numeric source.
    pub fn number<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> f64 + Send + Sync + 'static,
    {
        self.register(id, SignalType::Number, move |c| {
            let value = read(c);
            if value.is_finite() {
                SignalValue::live(value)
            } else {
                SignalValue::offline()
            }
        });
    }

    /// Register a text source.
    pub fn text<F, S>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> S + Send + Sync + 'static,
        S: Into<String>,
    {
        self.register(id, SignalType::Text, move |c| {
            SignalValue::text(read(c), DataQuality::Live)
        });
    }

    /// Register a boolean source.
    pub fn boolean<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> bool + Send + Sync + 'static,
    {
        self.register(id, SignalType::Boolean, move |c| {
            SignalValue::boolean(read(c), DataQuality::Live)
        });
    }

    /// Register a time-series source (at most [`MAX_HISTORY_SAMPLES`]
    /// finite values; anything else reads as offline).
    pub fn series<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> Vec<f64> + Send + Sync + 'static,
    {
        self.register(id, SignalType::Series, move |c| {
            SignalValue::series(read(c), DataQuality::Live)
        });
    }

    /// Register a typed source with full control over quality. Re-registering
    /// an id replaces it. Ids must be 1..=96 bytes.
    pub fn register<F>(&mut self, id: impl Into<String>, signal_type: SignalType, reader: F)
    where
        F: Fn(&C) -> SignalValue + Send + Sync + 'static,
    {
        let id = id.into();
        if id.is_empty()
            || id.len() > 96
            || self.sources.len() >= MAX_SOURCES && !self.sources.contains_key(&id)
        {
            return;
        }
        self.sources.insert(
            id,
            SignalSource {
                signal_type,
                read: Arc::new(reader),
            },
        );
    }

    /// The declared type of a source.
    pub fn signal_type(&self, id: &str) -> Option<SignalType> {
        self.sources.get(id).map(|source| source.signal_type)
    }

    /// Read a source. Unknown sources and values of the wrong type are
    /// [`DataQuality::Offline`].
    pub fn resolve(&self, id: &str, context: &C) -> SignalValue {
        let Some(source) = self.sources.get(id) else {
            return SignalValue::offline();
        };
        let value = (source.read)(context);
        if value_matches_type(&value, source.signal_type) {
            value
        } else {
            SignalValue::offline()
        }
    }

    fn register_builtins(&mut self) {
        self.register("demo.server.cpu_percent", SignalType::Number, |_| {
            SignalValue::demo(42.0)
        });
        self.register("demo.server.ram_gb", SignalType::Number, |_| {
            SignalValue::demo(3.2)
        });
        self.register("demo.server.net_down_mbps", SignalType::Number, |_| {
            SignalValue::demo(12.4)
        });
        self.register("demo.server.cpu_history", SignalType::Series, |_| {
            SignalValue {
                quality: DataQuality::Demo,
                text: format_number(42.0),
                number: None,
                boolean: None,
                series: vec![28.0, 35.0, 40.0, 38.0, 45.0, 52.0, 48.0, 42.0],
            }
        });
    }
}

fn value_matches_type(value: &SignalValue, signal_type: SignalType) -> bool {
    if value.quality == DataQuality::Offline || value.quality == DataQuality::Denied {
        return true;
    }
    match signal_type {
        SignalType::Number => {
            value.number.is_some_and(f64::is_finite)
                && value.boolean.is_none()
                && value.series.is_empty()
        }
        SignalType::Text => {
            value.number.is_none() && value.boolean.is_none() && value.series.is_empty()
        }
        SignalType::Boolean => {
            value.number.is_none() && value.boolean.is_some() && value.series.is_empty()
        }
        SignalType::Series => {
            value.number.is_none()
                && value.series.len() <= MAX_HISTORY_SAMPLES
                && value.series.iter().all(|v| v.is_finite())
        }
    }
}

/// Most samples kept per source.
pub const MAX_HISTORY_SAMPLES: usize = 60;
/// Most distinct sources one document can subscribe to.
pub const MAX_SIGNAL_SUBSCRIPTIONS: usize = 256;
/// Minimum time between two history samples.
pub const SIGNAL_SAMPLE_INTERVAL_MS: u32 = 1_000;

/// Bounded per-source history of numeric readings, for charts.
#[derive(Default)]
pub struct SignalHistory {
    last_sample_ms: Option<u32>,
    values: BTreeMap<String, VecDeque<f64>>,
}

impl SignalHistory {
    /// Record one reading of every numeric source in `sources`, at most once
    /// per [`SIGNAL_SAMPLE_INTERVAL_MS`].
    pub fn sample<C>(
        &mut self,
        sources: &BTreeSet<String>,
        registry: &SignalRegistry<C>,
        context: &C,
        now_ms: u32,
    ) {
        let due = self
            .last_sample_ms
            .is_none_or(|last| now_ms.wrapping_sub(last) >= SIGNAL_SAMPLE_INTERVAL_MS);
        if !due {
            return;
        }
        self.last_sample_ms = Some(now_ms);
        self.values.retain(|id, _| sources.contains(id));
        for id in sources {
            if registry.signal_type(id) != Some(SignalType::Number) {
                continue;
            }
            let reading = registry.resolve(id, context);
            let Some(number) = reading.number.filter(|v| v.is_finite()) else {
                continue;
            };
            let samples = self.values.entry(id.clone()).or_default();
            if samples.len() == MAX_HISTORY_SAMPLES {
                samples.pop_front();
            }
            samples.push_back(number);
        }
    }

    /// The recorded readings of `id`, oldest first.
    pub fn series(&self, id: &str) -> Vec<f64> {
        self.values
            .get(id)
            .map(|samples| samples.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// Sources, subscriptions and history for one document: the one object most
/// hosts need.
///
/// Register readers, then call [`tick`](Self::tick) on your update cadence.
pub struct Signals<C = ()> {
    /// The registered sources.
    pub registry: SignalRegistry<C>,
    /// Recorded numeric history.
    pub history: SignalHistory,
    /// Source ids the current document binds to.
    pub subscriptions: BTreeSet<String>,
}

/// The 0.1 name of [`Signals`].
pub type ReactiveState<C = ()> = Signals<C>;

impl<C> Default for Signals<C> {
    fn default() -> Self {
        Self {
            registry: SignalRegistry::new(),
            history: SignalHistory::default(),
            subscriptions: BTreeSet::new(),
        }
    }
}

impl<C> Signals<C> {
    /// No sources yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a numeric source.
    pub fn number<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> f64 + Send + Sync + 'static,
    {
        self.registry.number(id, read);
    }

    /// Register a text source.
    pub fn text<F, S>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> S + Send + Sync + 'static,
        S: Into<String>,
    {
        self.registry.text(id, read);
    }

    /// Register a boolean source.
    pub fn boolean<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> bool + Send + Sync + 'static,
    {
        self.registry.boolean(id, read);
    }

    /// Register a time-series source.
    pub fn series<F>(&mut self, id: impl Into<String>, read: F)
    where
        F: Fn(&C) -> Vec<f64> + Send + Sync + 'static,
    {
        self.registry.series(id, read);
    }

    /// Read a source now.
    pub fn read(&self, id: &str, context: &C) -> SignalValue {
        self.registry.resolve(id, context)
    }

    /// Read whatever `prop` of `node` is bound to, if it is bound.
    pub fn read_bound(&self, node: &Node, prop: &str, context: &C) -> Option<SignalValue> {
        node.binding(prop).map(|id| self.read(id, context))
    }

    /// Recorded history of a numeric source, oldest first.
    pub fn history(&self, id: &str) -> Vec<f64> {
        self.history.series(id)
    }

    /// Rebuild subscriptions from `document` and record history (at most
    /// once a second). Call it once per frame or update.
    pub fn tick(&mut self, document: &Document, context: &C, now_ms: u32) {
        self.sample_document(document, context, now_ms);
    }

    /// Register a typed source with full control over quality.
    pub fn register<F>(&mut self, id: impl Into<String>, signal_type: SignalType, reader: F)
    where
        F: Fn(&C) -> SignalValue + Send + Sync + 'static,
    {
        self.registry.register(id, signal_type, reader);
    }

    /// Rebuild subscriptions from a validated document and sample numeric
    /// sources at the bounded cadence used by chart bindings.
    pub fn sample_document(&mut self, document: &Document, context: &C, now_ms: u32) {
        self.subscriptions.clear();
        collect_subscriptions(&document.root, &mut self.subscriptions);
        self.history
            .sample(&self.subscriptions, &self.registry, context, now_ms);
    }
}

/// Add every source id that `node` and its descendants bind to.
pub fn collect_subscriptions(node: &Node, target: &mut BTreeSet<String>) {
    if target.len() >= MAX_SIGNAL_SUBSCRIPTIONS {
        return;
    }
    if let Some(bindings) = &node.bind {
        if let Some(bindings) = bindings.as_obj() {
            for (_, value) in bindings {
                if target.len() >= MAX_SIGNAL_SUBSCRIPTIONS {
                    break;
                }
                if let Some(id) = value.as_str() {
                    target.insert(id.to_string());
                }
            }
        }
    }
    for child in &node.children {
        if target.len() >= MAX_SIGNAL_SUBSCRIPTIONS {
            break;
        }
        collect_subscriptions(child, target);
    }
}

/// Format a number the way the watch shows it: no trailing `.0`.
pub fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return "--".to_string();
    }
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.trunc()).abs() < 1e-9 {
        format!("{}", rounded.trunc() as i64)
    } else {
        let mut text = format!("{rounded:.2}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

/// Resolve a registered source. Unknown sources and invalid values are offline.
pub fn resolve_signal<C>(
    source_id: &str,
    context: &C,
    registry: &SignalRegistry<C>,
) -> SignalValue {
    registry.resolve(source_id, context)
}
