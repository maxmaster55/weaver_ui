//! # weaver-genui
//!
//! Declarative UI documents that a program, a server or an LLM can generate,
//! and that any renderer can draw.
//!
//! A [`Document`] is a tree of [`Node`]s. Each node names a component from a
//! [`Catalog`] (`header`, `value`, `slider`, `chart`, ...), carries literal
//! props, and can *bind* props to live [`Signals`]. Documents change through
//! revisioned [`Patch`]es that apply atomically: a patch either fully applies
//! and validates, or the document is left untouched.
//!
//! ```
//! use weaver_genui::{Document, Node, Signals};
//!
//! // 1. Describe the UI (or parse it with `Document::from_json`).
//! let mut doc = Document::new(
//!     "dashboard",
//!     Node::new("page", "page")
//!         .child(Node::new("title", "header").prop("title", "Server"))
//!         .child(Node::new("cpu", "value").prop("label", "CPU").bind("value", "host.cpu")),
//! );
//! doc.validate()?;
//!
//! // 2. Feed it live data.
//! struct Host { cpu: f64 }
//! let mut signals = Signals::<Host>::new();
//! signals.number("host.cpu", |h| h.cpu);
//! let reading = signals.read_bound(doc.node("cpu").unwrap(), "value", &Host { cpu: 41.0 });
//! assert_eq!(reading.unwrap().text, "41");
//!
//! // 3. Change it with a patch.
//! doc.apply(doc.patch("rename").set("title", "title", "Server (eu-1)"))?;
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! By default the crate has no dependencies and draws nothing: renderers map
//! component kinds to their own visuals. Optional features add more:
//!
//! - `layout`: `Document::layout` computes a rectangle for every node
//!   (flexbox and grid, via `weaver-layout`).
//! - `svg`: `render::SvgRenderer` draws a document to SVG with charts
//!   (`weaver-charts`) and icons (`weaver-icons`).
//! - `motion`: `render::Scene` animates a document with springs as it
//!   appears, reflows and changes.
//!
//! Everything is *bounded on purpose*: the catalog is closed, documents have
//! depth and node budgets ([`Limits`]), patches are atomic, and a source that
//! cannot be read is offline rather than a made-up value.

#![warn(missing_docs)]

mod catalog;
mod dialog;
mod diff;
mod document;
pub mod draw;
mod error;
pub mod expr;
mod focus;
mod hints;
mod history;
mod input;
mod interact;
mod json;
#[cfg(feature = "layout")]
pub mod layout;
pub mod logic;
#[cfg(feature = "motion")]
pub mod motion;
mod node;
mod patch;
#[cfg(feature = "svg")]
pub mod render;
pub mod round;
pub mod schema;
mod signals;
pub mod stream;
pub mod table;
pub mod tiles;
mod validate;

pub use catalog::{kind_of, Catalog, Component, Kind, Limits};
pub use document::{document_json, parse_document, Document, Motion};
pub use error::{Error, Result};
pub use focus::{Focus, Key};
pub use history::{History, DEFAULT_HISTORY_LIMIT};
pub use interact::{Action, Activation, HitRegion};
pub use json::{parse_json, Json};
pub use logic::{Rule, Timer};
pub use node::{has_binding, Emphasis, Node};
pub use patch::{parse_patch, set_node_property, Op, Patch, Position};
pub use signals::{
    collect_subscriptions, format_number, resolve_signal, DataQuality, ReactiveState,
    SignalHistory, SignalRegistry, SignalType, SignalValue, Signals, MAX_HISTORY_SAMPLES,
    MAX_SIGNAL_SUBSCRIPTIONS, MAX_SOURCES, SIGNAL_SAMPLE_INTERVAL_MS,
};
pub use stream::DocumentStream;
pub use validate::MAX_LITERAL_SERIES;

/// Everything you need in one import: `use weaver_genui::prelude::*;`.
pub mod prelude {
    pub use crate::{
        Action, Activation, Catalog, Component, DataQuality, Document, Emphasis, Error, Focus,
        History, Json, Key, Kind, Limits, Motion, Node, Patch, Rule, SignalValue, Signals,
    };
}

/// Names from 0.1, kept so older code still compiles.
#[doc(hidden)]
pub mod compat {
    pub use crate::Document as WuiDocument;
    pub use crate::Error as WuiError;
    pub use crate::Node as WuiNode;
    pub use crate::Op as WuiOp;
    pub use crate::Patch as WuiPatch;
    pub use crate::{Activation as WuiActivation, HitRegion as WuiHitRegion};
}
#[doc(hidden)]
pub use compat::*;
#[doc(hidden)]
pub use round::{
    safe_chord_half_width_du, safe_chord_width_du, safe_chord_width_px, CENTER, DESIGN_SIZE,
    SAFE_RADIUS, VISUAL_RADIUS,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const DOC: &str = r#"{"version":"1.0","document_id":"example","revision":1,
        "root":{"id":"root","type":"column","props":{},"children":[
          {"id":"title","type":"watch_header","props":{"title":"Status"}}
        ]}}"#;

    #[test]
    fn parses_catalogued_documents_and_round_trips_them() {
        let document = parse_document(DOC).unwrap();
        assert_eq!(document.root.children[0].id, "title");
        assert_eq!(parse_document(&document_json(&document)).unwrap(), document);
        assert!(Catalog::standard().get("watch_header").is_some());
        assert!(Catalog::standard().get("unregistered").is_none());
    }

    #[test]
    fn patches_are_revisioned_and_atomic() {
        let mut document = parse_document(DOC).unwrap();
        let patch = parse_patch(
            r#"{"document_id":"example","base_revision":1,
          "transaction_id":"edit-title","operations":[{"op":"set_property",
          "node_id":"title","path":"/props/title","value":"Updated"}]}"#,
        )
        .unwrap();
        document.apply_patch(&patch).unwrap();
        assert_eq!(document.revision, 2);
        assert_eq!(
            document
                .node("title")
                .unwrap()
                .props
                .get("title")
                .unwrap()
                .as_str(),
            Some("Updated")
        );

        let before = document.clone();
        let stale = parse_patch(
            r#"{"document_id":"example","base_revision":1,
          "transaction_id":"stale","operations":[]}"#,
        )
        .unwrap();
        assert!(document.apply_patch(&stale).is_err());
        assert_eq!(document, before);
    }

    #[test]
    fn typed_sources_and_sample_history_are_bounded() {
        let mut registry = SignalRegistry::<()>::new();
        registry.register("sample", SignalType::Number, |_| SignalValue::live(12.5));
        registry.register("invalid", SignalType::Number, |_| {
            SignalValue::boolean(true, DataQuality::Live)
        });
        assert_eq!(resolve_signal("sample", &(), &registry).number, Some(12.5));
        assert_eq!(
            resolve_signal("invalid", &(), &registry).quality,
            DataQuality::Offline
        );

        let mut history = SignalHistory::default();
        let subscriptions = BTreeSet::from(["sample".to_string()]);
        history.sample(&subscriptions, &registry, &(), 0);
        history.sample(&subscriptions, &registry, &(), 500);
        history.sample(&subscriptions, &registry, &(), 1_000);
        assert_eq!(history.series("sample"), vec![12.5, 12.5]);
    }
}

/// The README's examples, compiled as doctests.
#[cfg(all(doctest, feature = "svg", feature = "motion"))]
#[doc = include_str!("../README.md")]
pub struct ReadmeDoctests;
