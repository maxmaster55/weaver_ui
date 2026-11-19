//! Client side of the window protocol: open, change, watch, read and close
//! windows over their Unix sockets. Shared by the MCP server and the
//! `weaver-genui` command line tool, so both behave the same.

use crate::{ensure_socket_dir, prepare_document, request, socket_dir, socket_path};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a single ordinary request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a single `events` request may block.
pub const MAX_WAIT: Duration = Duration::from_secs(120);

/// Is window `id` up and answering?
pub fn is_open(id: &str) -> bool {
    request(id, &json!({ "op": "info" }), Duration::from_secs(2)).is_ok()
}

/// A window id made from a title: lowercase, words joined by `-`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "window".into()
    } else {
        out
    }
}

/// A free id derived from `title`: its slug, or the slug with `-2`, `-3`...
pub fn free_id(title: &str) -> String {
    let base = slug(title);
    let mut id = base.clone();
    let mut n = 2;
    while is_open(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Size of a window to open; `None` uses the viewer's default (460 px wide,
/// as tall as the content).
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    pub width: Option<f64>,
    pub height: Option<f64>,
}

fn read_log(id: &str) -> String {
    std::fs::read_to_string(socket_dir().join(format!("{id}.log")))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Starts a `weaver-genui-view` process (found next to the running binary)
/// and waits until its socket answers.
fn spawn_view(id: &str, title: &str, size: Size) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let view = exe.with_file_name("weaver-genui-view");
    let dir = ensure_socket_dir().map_err(|e| e.to_string())?;
    let log = std::fs::File::create(dir.join(format!("{id}.log"))).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&view);
    cmd.args(["--id", id, "--title", title])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .process_group(0);
    if let Some(w) = size.width {
        cmd.args(["--width", &w.clamp(200.0, 2400.0).to_string()]);
    }
    if let Some(h) = size.height {
        cmd.args(["--height", &h.clamp(120.0, 1600.0).to_string()]);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", view.display()))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if is_open(id) {
            // Reap the window when it exits, so no zombie is left behind.
            // The thread dies with a short-lived caller (the CLI); the
            // window then gets reparented and reaped by init.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("the window exited ({status}). {}", read_log(id)));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Do not leave a window to appear after the call has failed.
    let _ = child.kill();
    let _ = child.wait();
    Err(format!(
        "the window did not start within 10 s. {}",
        read_log(id)
    ))
}

/// Opens window `id` showing `document` and returns its revision. Fails if
/// the id is taken, the document is invalid (checked before anything opens)
/// or the native window cannot start.
pub fn open(id: &str, title: &str, document: &Value, size: Size) -> Result<Value, String> {
    if is_open(id) {
        return Err(format!(
            "window `{id}` is already open: patch it, or replace its document"
        ));
    }
    let text = prepare_document(document, id)?;
    // Lessons lay out side by side; give them room unless a width was asked for.
    let size = Size {
        width: size.width.or(crate::is_lesson(&text).then_some(720.0)),
        ..size
    };
    spawn_view(id, title, size)?;
    let reply = match request(
        id,
        &json!({ "op": "load", "document": text }),
        REQUEST_TIMEOUT,
    ) {
        Ok(reply) => reply,
        Err(e) => {
            let _ = close(id);
            return Err(e);
        }
    };
    // The socket is created before the native window. Wait for eframe to
    // initialize, so a missing display cannot look like success.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match request(id, &json!({ "op": "info" }), Duration::from_secs(1)) {
            Ok(info) if info["ready"] == true => return Ok(reply["revision"].clone()),
            Ok(_) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    let _ = close(id);
    Err(format!(
        "native window failed to initialize: {}",
        read_log(id)
    ))
}

/// Replaces the whole document; returns the new revision.
pub fn set_document(id: &str, document: &Value) -> Result<Value, String> {
    let text = prepare_document(document, id)?;
    let reply = request(
        id,
        &json!({ "op": "load", "document": text }),
        REQUEST_TIMEOUT,
    )?;
    Ok(reply["revision"].clone())
}

/// Applies patch operations atomically; returns the new revision.
pub fn patch(id: &str, operations: &Value, base_revision: Option<&Value>) -> Result<Value, String> {
    let mut req = json!({ "op": "patch", "operations": operations });
    if let Some(base) = base_revision {
        req["base_revision"] = base.clone();
    }
    Ok(request(id, &req, REQUEST_TIMEOUT)?["revision"].clone())
}

/// Adds, replaces or (with `null`) removes live sources; returns how many
/// remain.
pub fn watch(id: &str, sources: &Value) -> Result<Value, String> {
    let req = json!({ "op": "watch", "sources": sources });
    Ok(request(id, &req, REQUEST_TIMEOUT)?["sources"].clone())
}

/// Takes the unread events, waiting up to `wait` (capped at `MAX_WAIT`) for
/// one to arrive. Returns `(events, closed)`.
pub fn events(id: &str, wait: Duration) -> Result<(Value, Value), String> {
    let ms = wait.min(MAX_WAIT).as_millis() as u64;
    let reply = request(
        id,
        &json!({ "op": "events", "wait_ms": ms }),
        Duration::from_millis(ms) + REQUEST_TIMEOUT,
    )?;
    Ok((reply["events"].clone(), reply["closed"].clone()))
}

/// Calls `on_event` with every event of window `id` as it happens, until the
/// window closes (the last event is `{"kind":"closed"}`) or `on_event`
/// returns `false`. This does not consume the queue read by [`events`].
pub fn subscribe(id: &str, mut on_event: impl FnMut(Value) -> bool) -> Result<(), String> {
    let mut stream = UnixStream::connect(socket_path(id))
        .map_err(|e| format!("window {id} is not open ({e})"))?;
    stream
        .write_all(b"{\"op\":\"subscribe\"}\n")
        .map_err(|e| format!("window {id}: {e}"))?;
    let mut lines = BufReader::new(stream).lines();
    let first = lines
        .next()
        .ok_or_else(|| format!("window {id} closed the connection"))?
        .map_err(|e| format!("window {id}: {e}"))?;
    let ack: Value = serde_json::from_str(&first).map_err(|e| e.to_string())?;
    if ack["ok"] != true {
        return Err(ack["error"].as_str().unwrap_or("unknown error").to_string());
    }
    for line in lines {
        let line = line.map_err(|e| format!("window {id}: {e}"))?;
        let event: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if !on_event(event) {
            break;
        }
    }
    Ok(())
}

/// The open windows: `[{window_id, title, revision, pending_events}]`.
/// Sockets left behind by windows that died are removed.
pub fn list() -> Vec<Value> {
    let mut windows = Vec::new();
    let Ok(entries) = std::fs::read_dir(socket_dir()) else {
        return windows;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".sock") else {
            continue;
        };
        match request(id, &json!({ "op": "info" }), Duration::from_secs(2)) {
            Ok(info) => windows.push(json!({
                "window_id": id,
                "title": info["title"],
                "revision": info["revision"],
                "pending_events": info["pending_events"],
            })),
            Err(_) => {
                let _ = std::fs::remove_file(socket_path(id));
            }
        }
    }
    windows
}

/// Closes window `id`.
pub fn close(id: &str) -> Result<(), String> {
    request(id, &json!({ "op": "close" }), REQUEST_TIMEOUT).map(|_| ())
}
