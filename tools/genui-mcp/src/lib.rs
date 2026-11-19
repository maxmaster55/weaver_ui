//! Shared pieces of the weaver-genui MCP server and its window renderer.
//!
//! Each window is its own `weaver-genui-view` process listening on a Unix
//! socket `<runtime dir>/weaver-genui/<window id>.sock`. The MCP server talks
//! to it with one JSON request per line and reads one JSON reply per line.
//! Windows outlive the MCP session that opened them, so any agent can list
//! and reattach to them.

pub mod client;
pub mod lesson;
pub mod model;
pub mod render;
pub mod svg;
pub mod teach;
pub mod theme;
pub mod watch;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;
use weaver_genui::{Catalog, Document, Json};

/// The directory that holds the window sockets: `$XDG_RUNTIME_DIR/weaver-genui`,
/// or a per-user directory under the temp dir when that is unset.
pub fn socket_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("weaver-genui"),
        None => {
            use std::os::unix::fs::MetadataExt;
            let uid = std::fs::metadata("/proc/self").map_or(0, |m| m.uid());
            std::env::temp_dir().join(format!("weaver-genui-{uid}"))
        }
    }
}

/// Creates the socket directory, readable by this user only.
pub fn ensure_socket_dir() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = socket_dir();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

/// The socket of window `id`.
pub fn socket_path(id: &str) -> PathBuf {
    socket_dir().join(format!("{id}.sock"))
}

/// Window ids are short slugs: `[a-z0-9_-]`, 1 to 48 bytes.
pub fn valid_window_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Sends one request to window `id` and returns its reply. A reply with
/// `"ok": false` becomes `Err` with the window's error text.
pub fn request(id: &str, req: &Value, timeout: Duration) -> Result<Value, String> {
    let path = socket_path(id);
    let mut stream =
        UnixStream::connect(&path).map_err(|e| format!("window {id} is not open ({e})"))?;
    stream.set_read_timeout(Some(timeout)).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("window {id}: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("window {id} did not answer ({e})"))?;
    if reply.trim().is_empty() {
        return Err(format!("window {id} closed the connection"));
    }
    let value: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(value)
    } else {
        Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown error")
            .to_string())
    }
}

/// Fills the envelope fields an agent may leave out (`version`, `revision`,
/// `document_id`), then parses and validates the document against the
/// agent-tile catalog.
/// Returns the document's JSON text.
pub fn prepare_document(document: &Value, window_id: &str) -> Result<String, String> {
    let mut doc = match document {
        Value::String(text) => {
            serde_json::from_str(text).map_err(|e| format!("document is not JSON: {e}"))?
        }
        other => other.clone(),
    };
    let Some(obj) = doc.as_object_mut() else {
        return Err("document must be a JSON object with a `root` node".into());
    };
    if !obj.contains_key("root") {
        // Accept a bare node as the root.
        if obj.contains_key("type") && obj.contains_key("id") {
            let node = Value::Object(std::mem::take(obj));
            obj.insert("root".into(), node);
        } else {
            return Err(
                "document needs a `root` node ({\"id\", \"type\", \"props\", \"children\"})".into(),
            );
        }
    }
    obj.entry("version").or_insert(json!("1.0"));
    // Older agents name the profile; tiles are the default here. A lesson
    // is any document with state.
    if obj.get("profile").is_some_and(|p| p == "lesson") {
        obj.entry("state").or_insert(json!({}));
    }
    if obj
        .get("profile")
        .is_some_and(|p| p == "desktop" || p == "lesson")
    {
        obj.remove("profile");
    }
    obj.entry("revision").or_insert(json!(1));
    obj.entry("document_id").or_insert(json!(window_id));
    let text = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    check_document(&text)?;
    Ok(text)
}

/// Whether document text is an interactive lesson: it has `state` (or
/// `timers`). Lessons use the desktop components (sliders, charts, cards,
/// formulas and update actions) and the built-in animated renderer;
/// everything else is agent tiles.
pub fn is_lesson(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .is_some_and(|o| o.contains_key("state") || o.contains_key("timers"))
}

/// Parses and validates document text: agent tiles, or a lesson.
pub fn check_document(text: &str) -> Result<Document, String> {
    let catalog = if is_lesson(text) {
        Catalog::desktop()
    } else {
        Catalog::tiles()
    };
    let doc = Document::from_json_with(text, catalog).map_err(|e| {
        let fix = serde_json::from_str::<Value>(text)
            .ok()
            .filter(|_| !is_lesson(text))
            .and_then(|v| teach::missing_state(&v));
        match fix {
            Some(fix) => format!("invalid document: {e}. {fix}"),
            None => format!("invalid document: {e}"),
        }
    })?;
    match doc.logic_errors().first() {
        Some(e) => Err(format!("invalid document: formula {e}")),
        None => Ok(doc),
    }
}

/// weaver-genui JSON to serde JSON.
pub fn to_value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Num(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
        Json::Str(s) => Value::String(s.clone()),
        Json::Arr(items) => Value::Array(items.iter().map(to_value).collect()),
        Json::Obj(members) => Value::Object(
            members
                .iter()
                .map(|(k, v)| (k.clone(), to_value(v)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declined_toggle_change_is_undone() {
        use crate::model::Model;
        use weaver_genui::tiles::Interaction;
        let mut m = Model::new("w".into(), "w".into());
        let doc = json!({ "root": { "id": "root", "type": "column", "children": [
            { "id": "live", "type": "toggle", "props": { "label": "Live", "on": false },
              "actions": [{ "on": "change", "action": { "kind": "emit", "event": "live", "confirm": true } }] }
        ] } });
        m.load(&prepare_document(&doc, "w").unwrap()).unwrap();
        let pending = m
            .interact("live", Interaction::Toggle(true))
            .expect("asks first");
        let on = |m: &Model| {
            m.doc
                .as_ref()
                .unwrap()
                .node("live")
                .unwrap()
                .props
                .get("on")
                .cloned()
        };
        assert_eq!(on(&m), Some(Json::Bool(true)));
        m.cancel(&pending);
        assert_eq!(on(&m), Some(Json::Bool(false)));
        assert!(m.events.is_empty());
    }

    #[test]
    fn null_clears_an_optional_prop() {
        use crate::model::Model;
        let mut m = Model::new("w".into(), "w".into());
        let doc = json!({ "root": { "id": "p", "type": "progress", "props": { "label": "x", "value": 0.5, "eta_s": 30 } } });
        m.load(&prepare_document(&doc, "w").unwrap()).unwrap();
        m.patch(&json!([{ "op": "set_property", "node_id": "p", "path": "/props/eta_s", "value": null }]), None)
            .unwrap();
        assert!(m.doc.as_ref().unwrap().root.props.get("eta_s").is_none());
    }

    #[test]
    fn documents_get_their_envelope_filled_in() {
        let doc = json!({ "root": { "id": "root", "type": "heading", "props": { "text": "Hi" } } });
        let text = prepare_document(&doc, "w1").unwrap();
        let parsed = check_document(&text).unwrap();
        assert_eq!(parsed.document_id, "w1");
        assert_eq!(parsed.revision, 1);
    }

    #[test]
    fn a_bare_node_becomes_the_root() {
        let node = json!({ "id": "root", "type": "heading", "props": { "text": "Hi" } });
        assert!(prepare_document(&node, "w1").is_ok());
        let as_text = Value::String(node.to_string());
        assert!(prepare_document(&as_text, "w1").is_ok());
    }

    #[test]
    fn invalid_documents_are_rejected_with_the_reason() {
        let bad = json!({ "root": { "id": "r", "type": "nope" } });
        assert!(prepare_document(&bad, "w1").unwrap_err().contains("nope"));
        let danger = json!({ "root": { "id": "b", "type": "button", "props": { "label": "Stop", "style": "danger" },
            "actions": [{ "on": "press", "action": { "kind": "emit", "event": "stop" } }] } });
        assert!(prepare_document(&danger, "w1")
            .unwrap_err()
            .contains("confirm"));
        assert!(prepare_document(&json!([1]), "w1").is_err());
    }

    #[test]
    fn lessons_use_the_desktop_components_and_run_their_rules() {
        let doc = json!({ "state": { "n": 0 }, "root": { "id": "page", "type": "page", "children": [
            { "id": "v", "type": "value", "props": { "label": "N" }, "bind": { "value": "=n" } },
            { "id": "add", "type": "button", "props": { "label": "Add" },
              "actions": [{ "on": "press", "action": { "kind": "update", "set": { "n": "n + 1" } } }] } ] } });
        let text = prepare_document(&doc, "l").unwrap();
        assert!(is_lesson(&text));
        let mut m = model::Model::new("l".into(), "l".into());
        m.load(&text).unwrap();
        assert!(m.lesson);
        m.doc.as_mut().unwrap().press("add").unwrap();
        assert_eq!(m.doc.as_ref().unwrap().state("n"), Some(&Json::Num(1.0)));
        let typo = json!({ "state": { "n": 0 }, "root": { "id": "v", "type": "value", "props": { "label": "N" }, "bind": { "value": "=m" } } });
        assert!(prepare_document(&typo, "l").unwrap_err().contains("\"m\""));
        let failing = json!({ "state": { "n": 0 }, "root": { "id": "v", "type": "value", "props": { "label": "N" }, "bind": { "value": "=1 / n" } } });
        assert!(prepare_document(&failing, "l")
            .unwrap_err()
            .contains("division"));
    }

    #[test]
    fn window_ids_are_slugs() {
        assert!(valid_window_id("fix-login_2"));
        for bad in ["", "Caps", "a/b", "../x", &"x".repeat(49)] {
            assert!(!valid_window_id(bad), "{bad}");
        }
    }

    #[test]
    fn models_apply_patches_and_queue_events() {
        let mut m = model::Model::new("t".into(), "t".into());
        let doc = json!({ "root": { "id": "root", "type": "column", "children": [
            { "id": "go", "type": "button", "props": { "label": "Go" },
              "actions": [{ "on": "press", "action": { "kind": "emit", "event": "go" } }] },
            { "id": "p", "type": "progress", "props": { "label": "P", "value": 0.1 } } ] } });
        m.load(&prepare_document(&doc, "t").unwrap()).unwrap();
        let ops =
            json!([{ "op": "set_property", "node_id": "p", "path": "/props/value", "value": 0.5 }]);
        assert_eq!(m.patch(&ops, None).unwrap(), 2);
        assert!(m
            .patch(&json!([{ "op": "remove_node", "node_id": "ghost" }]), None)
            .is_err());
        assert_eq!(m.revision(), 2);
        assert!(m
            .interact("go", weaver_genui::tiles::Interaction::Press)
            .is_none());
        assert_eq!(m.events.pop_front().unwrap()["event"], "go");
    }
}
