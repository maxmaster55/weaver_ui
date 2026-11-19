//! A window's state, shared by the socket threads (which apply documents and
//! patches) and the UI thread (which lays out, ticks and draws). Changes are
//! applied off the UI thread, so agents get replies even while the window is
//! hidden and not drawing.

use crate::{check_document, to_value};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;
use weaver_genui::motion::TileMotion;
use weaver_genui::tiles::Interaction;
use weaver_genui::{parse_patch, Activation, Document};

/// How many unread events a window keeps.
pub const MAX_EVENTS: usize = 256;

pub struct Model {
    pub id: String,
    pub title: String,
    pub start: Instant,
    pub doc: Option<Document>,
    /// What the window draws: `doc` with props bound to live sources filled.
    pub shown: Option<Document>,
    /// Live sources (genui_watch).
    pub watch: crate::watch::Watch,
    /// Also keeps the nodes it draws, exiting ones included.
    pub motion: TileMotion,
    /// Events not yet read with the `events` request (pull).
    pub events: VecDeque<Value>,
    /// Connections that asked for every event as it happens (push). Each
    /// gets its own copy; reading the pull queue does not affect them.
    subscribers: Vec<SyncSender<Value>>,
    /// The window is gone (closed by the user or by an agent).
    pub closed: bool,
    /// An agent asked the window to close.
    pub close_requested: bool,
    /// Wakes the UI thread after a change.
    pub repaint: Option<eframe::egui::Context>,
    /// The document is an interactive lesson (it has state), drawn by
    /// weaver-genui's own animated renderer instead of as tiles.
    pub lesson: bool,
}

pub type Shared = Arc<(Mutex<Model>, Condvar)>;

impl Model {
    pub fn new(id: String, title: String) -> Self {
        Model {
            id,
            title,
            start: Instant::now(),
            doc: None,
            shown: None,
            watch: Default::default(),
            motion: TileMotion::default(),
            events: VecDeque::new(),
            subscribers: Vec::new(),
            closed: false,
            close_requested: false,
            repaint: None,
            lesson: false,
        }
    }

    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    pub fn changed(&mut self) {
        let now = self.now();
        self.shown = self.doc.as_ref().map(|d| self.watch.fill(d));
        if let Some(doc) = self.shown.as_ref().filter(|_| !self.lesson) {
            self.motion.update(doc, now);
        }
        if let Some(ctx) = &self.repaint {
            ctx.request_repaint();
        }
    }

    /// Sets live sources (see [`crate::watch`]). Returns how many are active.
    pub fn watch(&mut self, sources: &Value) -> Result<usize, String> {
        let n = self.watch.set(sources)?;
        self.watch.poll();
        self.changed();
        Ok(n)
    }

    /// Reads due live sources; redraws when a reading changed.
    pub fn poll_sources(&mut self) {
        if !self.watch.is_empty() && self.watch.poll() {
            self.changed();
        }
    }

    pub fn revision(&self) -> i64 {
        self.doc.as_ref().map_or(0, |d| d.revision)
    }

    /// Replaces the document. Nodes that stay keep their motion state, so a
    /// new document animates from the old one.
    pub fn load(&mut self, text: &str) -> Result<i64, String> {
        let mut doc = check_document(text)?;
        self.lesson = crate::is_lesson(text);
        // Keep revisions increasing across loads so patches stay ordered.
        if let Some(old) = &self.doc {
            if doc.revision <= old.revision {
                doc.revision = old.revision + 1;
            }
        }
        self.doc = Some(doc);
        self.changed();
        Ok(self.revision())
    }

    /// Applies patch operations. `base_revision` defaults to the current one.
    pub fn patch(&mut self, operations: &Value, base_revision: Option<i64>) -> Result<i64, String> {
        let Some(doc) = &mut self.doc else {
            return Err("the window has no document yet".into());
        };
        let ops = match operations {
            Value::Array(ops) if !ops.is_empty() => ops,
            _ => return Err("operations must be a non-empty array".into()),
        };
        let patch = json!({
            "document_id": doc.document_id,
            "base_revision": base_revision.unwrap_or(doc.revision),
            "transaction_id": format!("mcp-{}", doc.revision + 1),
            "operations": ops,
        });
        let patch = parse_patch(&patch.to_string()).map_err(|e| format!("invalid patch: {e}"))?;
        doc.apply_patch(&patch)
            .map_err(|e| format!("patch rejected: {e}"))?;
        self.changed();
        Ok(self.revision())
    }

    /// Applies a user interaction. Returns an event that still needs the
    /// user's confirmation, if any; other events are queued for agents.
    pub fn interact(&mut self, node_id: &str, interaction: Interaction) -> Option<Value> {
        let doc = self.doc.as_mut()?;
        let revision = doc.revision;
        let activation = match doc.interact(node_id, interaction) {
            Ok(a) => a,
            Err(e) => {
                self.push_event(
                    json!({ "kind": "error", "node_id": node_id, "error": e.to_string() }),
                );
                return None;
            }
        };
        if self.doc.as_ref().is_some_and(|d| d.revision != revision) {
            self.changed();
        }
        match activation {
            Activation::Emit {
                node_id,
                event,
                confirm,
                value,
            } => {
                let event = json!({
                    "kind": "emit",
                    "node_id": node_id,
                    "event": event,
                    "value": value.as_ref().map(to_value),
                });
                if confirm {
                    return Some(event);
                }
                self.push_event(event);
            }
            Activation::Command { command_id, args } => {
                self.push_event(json!({
                    "kind": "command",
                    "node_id": node_id,
                    "command_id": command_id,
                    "args": args.as_ref().map(to_value),
                }));
            }
            _ => {}
        }
        None
    }

    /// The user declined the confirmation for `event`: undo the local change
    /// that came with it (a toggle flips before its `change` is confirmed).
    pub fn cancel(&mut self, event: &Value) {
        let (Some(node_id), Some(on)) = (
            event.get("node_id").and_then(Value::as_str),
            event.get("value").and_then(Value::as_bool),
        ) else {
            return;
        };
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let is_toggle = doc
            .node(node_id)
            .is_some_and(|n| doc.kind_of(n) == weaver_genui::Kind::Toggle);
        if is_toggle && doc.set_local_property(node_id, "on", (!on).into()).is_ok() {
            self.changed();
        }
    }

    /// Queues what a press in a lesson window asks of the agent: a
    /// registered command (`invoke_registered_command`), with its args.
    pub fn lesson_activation(&mut self, node_id: &str, activation: Activation) -> bool {
        match activation {
            Activation::Command { command_id, args } => {
                self.push_event(json!({
                    "kind": "command",
                    "node_id": node_id,
                    "command_id": command_id,
                    "args": args.as_ref().map(to_value),
                    "state": self.doc.as_ref().map(|d| to_value(&d.state)),
                }));
                true
            }
            _ => false,
        }
    }

    pub fn push_event(&mut self, mut event: Value) {
        if let Some(obj) = event.as_object_mut() {
            obj.insert("time".into(), json!((self.now() * 1000.0).round() / 1000.0));
        }
        // A subscriber that stopped reading, or hung up, is dropped rather
        // than left to grow a backlog.
        self.subscribers.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        });
        // Nothing follows `closed`: hang up so every stream ends.
        if event["kind"] == "closed" {
            self.subscribers.clear();
        }
        self.events.push_back(event);
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    /// Starts delivering every later event to the returned receiver. The
    /// stream ends (the sender is dropped) after the `closed` event, or if
    /// the receiver falls more than `MAX_EVENTS` behind.
    pub fn subscribe(&mut self) -> Receiver<Value> {
        let (tx, rx) = sync_channel(MAX_EVENTS);
        if self.closed {
            let _ = tx.try_send(json!({ "kind": "closed" }));
        } else {
            self.subscribers.push(tx);
        }
        rx
    }
}

/// Queues `event` and wakes waiting agents.
pub fn emit(shared: &Shared, event: Value) {
    let (lock, cvar) = &**shared;
    lock.lock().unwrap().push_event(event);
    cvar.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscribers_each_get_every_event_without_draining_the_queue() {
        let mut m = Model::new("w".into(), "w".into());
        let (a, b) = (m.subscribe(), m.subscribe());
        m.push_event(json!({ "kind": "emit", "event": "go" }));
        assert_eq!(a.try_recv().unwrap()["event"], "go");
        assert_eq!(b.try_recv().unwrap()["event"], "go");
        assert_eq!(m.events.len(), 1, "the pull queue keeps its copy");
    }

    #[test]
    fn closed_ends_every_stream() {
        let mut m = Model::new("w".into(), "w".into());
        let rx = m.subscribe();
        m.push_event(json!({ "kind": "closed" }));
        assert_eq!(rx.recv().unwrap()["kind"], "closed");
        assert!(rx.recv().is_err(), "sender dropped after closed");
        // Subscribing to a closed window gets `closed` at once, then ends.
        m.closed = true;
        let late = m.subscribe();
        assert_eq!(late.recv().unwrap()["kind"], "closed");
        assert!(late.recv().is_err());
    }

    #[test]
    fn a_subscriber_that_hangs_up_or_falls_behind_is_dropped() {
        let mut m = Model::new("w".into(), "w".into());
        drop(m.subscribe());
        let slow = m.subscribe();
        for i in 0..=MAX_EVENTS {
            m.push_event(json!({ "kind": "emit", "n": i }));
        }
        assert!(m.subscribers.is_empty());
        assert_eq!(slow.iter().count(), MAX_EVENTS, "it keeps what it had");
    }
}
