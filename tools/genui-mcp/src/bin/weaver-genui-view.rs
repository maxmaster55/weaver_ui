//! One native weaver-genui window. Started by the MCP server; listens on a
//! Unix socket for one JSON request per line:
//!
//! - `{"op":"load","document":"<json text>"}` -> `{"ok":true,"revision":n}`
//! - `{"op":"patch","operations":[..],"base_revision":n?}` -> `{"ok":true,"revision":n}`
//! - `{"op":"events","wait_ms":n?}` -> `{"ok":true,"events":[..],"closed":bool}`
//! - `{"op":"subscribe"}` -> `{"ok":true}`, then one event per line as it
//!   happens, until the window closes (the last line is `{"kind":"closed"}`)
//!   or the client hangs up. Independent of the `events` queue.
//! - `{"op":"info"}` -> `{"ok":true,"title":..,"revision":..,"pid":..}`
//! - `{"op":"watch","sources":{id: {file, regex, every_ms?, scale?, history?} | null}}` -> `{"ok":true,"sources":n}`
//! - `{"op":"close"}` -> `{"ok":true}`
//!
//! Usage: weaver-genui-view --id ID [--title T] [--width W] [--height H]

use eframe::egui;
use genui_mcp::model::{Model, Shared};
use genui_mcp::render::View;
use genui_mcp::{socket_path, valid_window_id};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_REQUEST: usize = 1 << 20;
const MAX_WAIT_MS: u64 = 120_000;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn handle(shared: &Shared, req: &Value) -> Value {
    let (lock, cvar) = &**shared;
    let op = req.get("op").and_then(Value::as_str).unwrap_or("");
    let fail = |e: String| json!({ "ok": false, "error": e });
    match op {
        "load" => {
            let Some(text) = req.get("document").and_then(Value::as_str) else {
                return fail("load needs `document` as JSON text".into());
            };
            let result = lock.lock().unwrap().load(text);
            // The opening window may be waiting for its first document.
            cvar.notify_all();
            match result {
                Ok(revision) => json!({ "ok": true, "revision": revision }),
                Err(e) => fail(e),
            }
        }
        "patch" => {
            let ops = req.get("operations").cloned().unwrap_or(Value::Null);
            let base = req.get("base_revision").and_then(Value::as_i64);
            match lock.lock().unwrap().patch(&ops, base) {
                Ok(revision) => json!({ "ok": true, "revision": revision }),
                Err(e) => fail(e),
            }
        }
        "events" => {
            let wait = req
                .get("wait_ms")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(MAX_WAIT_MS);
            let deadline = Instant::now() + Duration::from_millis(wait);
            let mut m = lock.lock().unwrap();
            while m.events.is_empty() && !m.closed {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                m = cvar.wait_timeout(m, left).unwrap().0;
            }
            let events: Vec<Value> = m.events.drain(..).collect();
            json!({ "ok": true, "events": events, "closed": m.closed })
        }
        "watch" => {
            let sources = req.get("sources").cloned().unwrap_or(Value::Null);
            match lock.lock().unwrap().watch(&sources) {
                Ok(n) => json!({ "ok": true, "sources": n }),
                Err(e) => fail(e),
            }
        }
        "info" => {
            let m = lock.lock().unwrap();
            json!({
                "ok": true,
                "title": m.title,
                "revision": m.revision(),
                "document_id": m.doc.as_ref().map(|d| d.document_id.clone()),
                "pending_events": m.events.len(),
                "ready": m.repaint.is_some(),
                "pid": std::process::id(),
            })
        }
        "close" => {
            {
                let mut m = lock.lock().unwrap();
                m.close_requested = true;
                if let Some(ctx) = &m.repaint {
                    ctx.request_repaint();
                }
            }
            // Free the id before replying, so the agent can reopen it at once.
            mark_closed(shared);
            // A window that is not on screen may not draw again soon; do
            // not wait for it.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(2));
                std::process::exit(0);
            });
            json!({ "ok": true })
        }
        _ => fail(format!("unknown op `{op}`")),
    }
}

/// Marks the window closed, wakes waiting agents and removes the socket,
/// once: a second call does nothing, so it never unlinks the socket of a
/// new window that reused the id.
fn mark_closed(shared: &Shared) -> bool {
    let (lock, cvar) = &**shared;
    let mut m = lock.lock().unwrap();
    if m.closed {
        return false;
    }
    m.closed = true;
    m.push_event(json!({ "kind": "closed" }));
    cvar.notify_all();
    let _ = std::fs::remove_file(socket_path(&m.id));
    true
}

/// Closes the window on the way out of the process.
fn finish(shared: &Shared) {
    if mark_closed(shared) {
        // Give waiting agents a moment to read the close event.
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The most connections served at once.
const MAX_CONNECTIONS: usize = 32;
/// How long a connection may sit without sending a whole request.
const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

fn serve(shared: Shared, stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let mut writer = stream;
    loop {
        let mut line = String::new();
        match (&mut reader).take(MAX_REQUEST as u64).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if !line.ends_with('\n') {
            // Longer than MAX_REQUEST: answer once and hang up rather than
            // read the rest of the line as further requests.
            let _ = writer.write_all(b"{\"ok\":false,\"error\":\"request too large\"}\n");
            return;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) if req["op"] == "subscribe" => {
                stream_events(&shared, reader.into_inner(), writer);
                return;
            }
            Ok(req) => handle(&shared, &req),
            Err(e) => json!({ "ok": false, "error": format!("bad request: {e}") }),
        };
        let mut out = reply.to_string();
        out.push('\n');
        if writer.write_all(out.as_bytes()).is_err() {
            return;
        }
    }
}

/// How often an idle subscription checks that its client is still there.
const SUBSCRIBER_CHECK: Duration = Duration::from_secs(5);

/// Serves a `subscribe` request: writes each event as a line as it happens.
/// The connection is used for nothing else afterwards.
fn stream_events(shared: &Shared, mut probe: UnixStream, mut writer: UnixStream) {
    let events = shared.0.lock().unwrap().subscribe();
    if writer.write_all(b"{\"ok\":true}\n").is_err() {
        return;
    }
    // The client sends nothing more, so a read that returns 0 means it hung up.
    let _ = probe.set_read_timeout(Some(Duration::from_millis(1)));
    loop {
        match events.recv_timeout(SUBSCRIBER_CHECK) {
            Ok(event) => {
                let mut line = event.to_string();
                line.push('\n');
                if writer.write_all(line.as_bytes()).is_err() {
                    return;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if matches!(probe.read(&mut [0u8; 64]), Ok(0)) {
                    return;
                }
            }
            // The window closed (after sending `closed`) or dropped us.
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

struct App {
    shared: Shared,
    view: View,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.view.ui(ctx, &self.shared);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(id) = arg(&args, "--id").filter(|id| valid_window_id(id)) else {
        eprintln!("usage: weaver-genui-view --id <a-z0-9_-> [--title T] [--width W] [--height H]");
        std::process::exit(2);
    };
    let title = arg(&args, "--title").unwrap_or_else(|| id.clone());
    let width: f32 = arg(&args, "--width")
        .and_then(|w| w.parse().ok())
        .unwrap_or(460.0);
    let height: Option<f32> = arg(&args, "--height").and_then(|h| h.parse().ok());

    let path = socket_path(&id);
    let _ = genui_mcp::ensure_socket_dir();
    if UnixStream::connect(&path).is_ok() {
        eprintln!("window {id} is already open");
        std::process::exit(1);
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| {
        eprintln!("cannot listen on {}: {e}", path.display());
        std::process::exit(1);
    });

    let shared: Shared = Arc::new((
        Mutex::new(Model::new(id.clone(), title.clone())),
        Condvar::new(),
    ));
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            let open = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming().flatten() {
                if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (shared, open) = (shared.clone(), open.clone());
                std::thread::spawn(move || {
                    serve(shared, stream);
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
    }

    // Live sources: read them here, off the UI thread, so a hidden window
    // stays current and the agent never has to poll.
    {
        let shared = shared.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            let mut m = shared.0.lock().unwrap();
            if m.closed {
                break;
            }
            m.poll_sources();
        });
    }

    // Wait briefly for the first document so the window can open at the
    // height that fits it: tiling compositors (niri) fix a floating
    // window's size when it opens.
    let theme = genui_mcp::theme::Theme::load();
    let opening_height = height.unwrap_or_else(|| {
        let (lock, cvar) = &*shared;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut m = lock.lock().unwrap();
        while m.doc.is_none() && Instant::now() < deadline {
            m = cvar.wait_timeout(m, Duration::from_millis(50)).unwrap().0;
        }
        m.doc
            .as_ref()
            .map_or(240.0, |doc| {
                genui_mcp::render::measure(&theme, &doc.root, width)
            })
            .clamp(120.0, 900.0)
            .round()
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_app_id("weaver-genui-view")
            .with_inner_size([width, opening_height])
            // A fixed-size window: tiling compositors such as niri open it
            // floating at its own size instead of stretching it to a
            // column. The window resizes itself to fit its content.
            .with_min_inner_size([width, opening_height])
            .with_max_inner_size([width, opening_height]),
        ..Default::default()
    };
    let mut view = View::default();
    view.auto_height = height.is_none();
    view.theme = theme;
    view.asked_height = opening_height;
    eprintln!("theme: {}", view.theme.name);
    let app_shared = shared.clone();
    let result = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            app_shared.0.lock().unwrap().repaint = Some(cc.egui_ctx.clone());
            Ok(Box::new(App {
                shared: app_shared,
                view,
            }))
        }),
    );

    finish(&shared);
    if let Err(e) = result {
        eprintln!("window error: {e}");
        std::process::exit(1);
    }
}
