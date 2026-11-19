//! MCP server (stdio, newline-delimited JSON-RPC 2.0) that lets agents open
//! native weaver-genui windows, update them with patches and read back what
//! the user clicked. Each window is a `weaver-genui-view` process started
//! next to this binary; windows outlive the MCP session.

use genui_mcp::{client, prepare_document, valid_window_id};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::Duration;
use weaver_genui::tiles::catalog_json;

const PROTOCOL: &str = "2025-06-18";
const SUPPORTED: [&str; 4] = ["2025-06-18", "2025-03-26", "2024-11-05", "2025-11-25"];

const GUIDE: &str = r#"weaver-genui windows show a declarative UI document in a native window on the user's desktop. They have two uses; decide which before you open one:
- SHOW your work (agent tiles, below): the task, a steps list, progress, the files you touch, commands you run, approvals you need. Keep one window per task and update it with patches as you work; do not reopen it for every change.
- TEACH (a lesson, see "Lessons" at the end): when the user wants to understand something (explain, how does X work, what does X do, why, what happens if, A vs B, quiz me) and changing an input and watching the result would make it click. Open a lesson the user plays with: an explorer with sliders, a simulation with buttons, a step-through with Step/Play, or a quiz.

Document: {"root": NODE, "motion"?: "standard"|"expressive"|"calm"} (version/revision/document_id are filled in for you; motion is intent: calm for dashboards that update often).
NODE: {"id": "unique-id", "type": TYPE, "props": {...}, "children": [NODE...]?, "actions": [...]?, "emphasis": "low"|"normal"|"high"?}
Ids: letters, digits, _ - . : /  (unique in the document). At most 80 nodes, depth 6.

Layout types (children allowed): column, row   props: gap = none|small|medium|large
Leaf types and props (req = required):
  heading   text(req)
  text      text(req), tone = normal|muted|success|warning|danger
  markdown  text(req)
  diff      text(req, unified diff), title
  value     label(req), value(req, number or text), unit
  meter     label(req), value(req, number), min, max, unit
  progress  label(req), value (0..1) or indeterminate=true (one of the two is required), eta_s
  status    label(req), state(req) = idle|running|waiting|attention|done|failed, detail
  kv        rows(req) = [{"label": "...", "value": scalar}]
  table     columns(req) = ["A","B"], rows(req) = [["a1","b1"], ...]
  log       lines(req) = ["..."], title
  checklist items(req) = [{"label": "...", "done": bool}], title
  steps     steps(req) = [{"label": "...", "state": pending|running|done|failed|skipped}]
  chart     series(req) = [numbers], label, unit, kind = line|area|bar|donut, labels = [texts] (bar / slice names)   events: select {index,label,value}
  gauge     label(req), value(req, number), min, max, unit   (round 270-degree meter)
  diagram   nodes(req) = [texts] (boxes joined by arrows, in order), direction = right|down, title   events: select {index,label}
  button    label(req), style = primary|secondary|danger      events: press
  toggle    label(req), on                                    events: change
  approval  title(req), detail, command                       events: approve, deny
Actions (how the user talks back): "actions": [{"on": "press", "action": {"kind": "emit", "event": "stop", "confirm": true}}]
  confirm=true makes the window ask the user before the event is delivered. Read events with genui_get_events.
  Rules: a danger button's action needs confirm=true; an approval needs emit actions on both approve (with confirm=true) and deny.
  Setting a prop to null removes it.

Patch operations (genui_patch_window):
  {"op": "set_property", "node_id": "build.progress", "path": "/props/value", "value": 0.4}
  {"op": "set_property", "node_id": "state", "path": "/emphasis", "value": "high"}
  {"op": "insert_node", "parent_id": "root", "node": NODE, "after": "sibling-id"}   (or "before"; neither = append)
  {"op": "remove_node", "node_id": "approval"}
  {"op": "move_node", "node_id": "x", "parent_id": "root", "before": "y"}
  {"op": "replace_node", "node_id": "x", "node": NODE}
A patch applies all its operations or none. Motion is automatic: new nodes enter, removed nodes exit, values animate, layout changes move smoothly.

Lessons: a document with "state": {...} is a lesson. It uses the desktop components instead of the tiles above (page, row, column, card, header, label, value, slider, stepper, toggle, choice, tabs, button, chart, progress, status, icon, toast, ...), formulas ("bind": {"title": "='Msg ' + n"}), update actions that change state on a press, and timers. The window runs it by itself; you only read events for commands. Before your first lesson call genui_catalog: "lesson_design" says which pattern fits the request and how to build it, "lesson_examples" has a complete document for each pattern, and "lessons" lists the components and formulas. Lesson windows default to 720 px wide; the reply to genui_open_window lists "hints" when a lesson would not teach well.

Example document:
{"root": {"id": "root", "type": "column", "props": {"gap": "medium"}, "children": [
  {"id": "title", "type": "heading", "props": {"text": "Fix the login bug"}},
  {"id": "state", "type": "status", "props": {"label": "Agent", "state": "running", "detail": "reading auth.rs"}},
  {"id": "progress", "type": "progress", "props": {"label": "Plan", "value": 0.25}},
  {"id": "plan", "type": "steps", "props": {"steps": [
    {"label": "Reproduce", "state": "done"}, {"label": "Find the cause", "state": "running"},
    {"label": "Fix and test", "state": "pending"}]}},
  {"id": "stop", "type": "button", "props": {"label": "Stop", "style": "danger"},
   "actions": [{"on": "press", "action": {"kind": "emit", "event": "stop", "confirm": true}}]}]}}"#;

fn tools() -> Value {
    let id = json!({ "type": "string", "description": "Window id: lowercase letters, digits, - and _ (max 48)." });
    let document = json!({
        "type": "object",
        "description": "A weaver-genui document: {\"root\": NODE}. See genui_catalog for the components.",
    });
    json!([
        {
            "name": "genui_catalog",
            "description": "How to write weaver-genui documents and patches, the agent-tile catalog, and everything for interactive lessons: when to teach and which pattern fits (lesson_design), a complete example of each pattern (lesson_examples) and the lesson components and formulas (lessons). Read this before your first window, and before your first lesson.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "genui_open_window",
            "description": format!("Open a native window on the user's desktop showing a UI document. Returns the window id. Use it to show the user what you are working on (then keep it current with genui_patch_window), or to teach them something with an interactive lesson they play with.\n\n{GUIDE}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Window title." },
                    "document": document,
                    "window_id": id,
                    "width": { "type": "number", "description": "Width in px (default 460)." },
                    "height": { "type": "number", "description": "Height in px. Omit to fit the content." },
                },
                "required": ["title", "document"],
            },
        },
        {
            "name": "genui_patch_window",
            "description": "Apply patch operations to a window's document (set_property, insert_node, remove_node, move_node, replace_node). All operations apply or none. Returns the new revision.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window_id": id,
                    "operations": { "type": "array", "items": { "type": "object" }, "minItems": 1 },
                    "base_revision": { "type": "integer", "description": "Optional: reject the patch if the document has moved past this revision." },
                },
                "required": ["window_id", "operations"],
            },
        },
        {
            "name": "genui_set_document",
            "description": "Replace a window's whole document. Nodes with the same id animate from their old state; prefer genui_patch_window for small changes.",
            "inputSchema": {
                "type": "object",
                "properties": { "window_id": id, "document": document },
                "required": ["window_id", "document"],
            },
        },
        {
            "name": "genui_get_events",
            "description": "Read what the user did in a window: button presses, approvals, denials, toggles (events declared with `actions`). Events are removed once read. wait_seconds > 0 blocks until an event arrives or the time runs out (max 120).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window_id": id,
                    "wait_seconds": { "type": "number", "minimum": 0, "maximum": 120 },
                },
                "required": ["window_id"],
            },
        },
        {
            "name": "genui_watch",
            "description": "Link live values to a window once, instead of patching on every change. Each source tails a file and keeps the first capture group of every new match of its regex. Bind props to a source id in the document: \"bind\": {\"value\": \"loss\"} (value, meter, gauge, progress: latest number x scale), {\"series\": \"loss\"} (chart: recent history), {\"detail\": \"step\"} (text props: latest capture as text). The window updates and animates by itself until the source is removed (null) or the window closes. Example: {\"loss\": {\"file\": \"/abs/train.log\", \"regex\": \"loss ([0-9.]+)\"}, \"dl\": {\"file\": \"/abs/curl.log\", \"regex\": \"([0-9.]+)%\", \"scale\": 0.01}}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window_id": id,
                    "sources": {
                        "type": "object",
                        "description": "source id -> {file (absolute path), regex (with one capture group), every_ms (100..60000, default 500), scale (default 1), history (2..128 points, default 64)}, or null to remove it",
                        "additionalProperties": { "type": ["object", "null"] },
                    },
                },
                "required": ["window_id", "sources"],
            },
        },
        {
            "name": "genui_list_windows",
            "description": "List the open weaver-genui windows (from any agent session) with title and revision.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "genui_close_window",
            "description": "Close a window.",
            "inputSchema": { "type": "object", "properties": { "window_id": id }, "required": ["window_id"] },
            "annotations": { "destructiveHint": true },
        },
    ])
}

type ToolResult = Result<Value, String>;

/// Advice on a lesson that validated but would not teach well.
fn lesson_hints(text: &str) -> Option<Value> {
    genui_mcp::check_document(text)
        .ok()
        .and_then(|doc| genui_mcp::teach::hints(&doc))
}

fn with_hints(mut reply: Value, hints: Option<Value>) -> Value {
    if let Some(hints) = hints {
        reply["hints"] = hints;
        reply["note"] = json!(
            "The lesson is open, but it may not teach well. Fix the hints with genui_set_document."
        );
    }
    reply
}

fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string argument `{name}`"))
}

fn window_arg(args: &Value) -> Result<String, String> {
    let id = str_arg(args, "window_id")?;
    if !valid_window_id(id) {
        return Err(format!(
            "invalid window_id `{id}`: use lowercase letters, digits, - and _"
        ));
    }
    Ok(id.to_string())
}

fn size_arg(args: &Value) -> client::Size {
    client::Size {
        width: args.get("width").and_then(Value::as_f64),
        height: args.get("height").and_then(Value::as_f64),
    }
}

fn open_window(args: &Value) -> ToolResult {
    let title = str_arg(args, "title")?;
    let document = args.get("document").ok_or("missing argument `document`")?;
    let id = match args.get("window_id").and_then(Value::as_str) {
        Some(id) if valid_window_id(id) => id.to_string(),
        Some(id) => return Err(format!("invalid window_id `{id}`")),
        None => client::free_id(title),
    };
    // Validate first, so a bad document never opens a window.
    let hints = lesson_hints(&prepare_document(document, &id)?);
    let revision = client::open(&id, title, document, size_arg(args))?;
    Ok(with_hints(json!({ "window_id": id, "revision": revision }), hints))
}

fn call(name: &str, args: &Value) -> ToolResult {
    match name {
        "genui_catalog" => Ok(json!({
            "guide": GUIDE,
            "lessons": weaver_genui::Catalog::desktop().prompt(),
            "lesson_design": genui_mcp::teach::DESIGN,
            "lesson_examples": genui_mcp::teach::examples(),
            "catalog": serde_json::from_str::<Value>(&catalog_json()).unwrap_or(Value::Null),
        })),
        "genui_open_window" => open_window(args),
        "genui_patch_window" => {
            let id = window_arg(args)?;
            let ops = args.get("operations").cloned().unwrap_or(Value::Null);
            let revision = client::patch(&id, &ops, args.get("base_revision"))?;
            Ok(json!({ "window_id": id, "revision": revision }))
        }
        "genui_watch" => {
            let id = window_arg(args)?;
            let sources = args.get("sources").cloned().unwrap_or(Value::Null);
            let n = client::watch(&id, &sources)?;
            Ok(json!({ "window_id": id, "sources": n }))
        }
        "genui_set_document" => {
            let id = window_arg(args)?;
            let document = args.get("document").ok_or("missing argument `document`")?;
            let hints = lesson_hints(&prepare_document(document, &id)?);
            let revision = client::set_document(&id, document)?;
            Ok(with_hints(json!({ "window_id": id, "revision": revision }), hints))
        }
        "genui_get_events" => {
            let id = window_arg(args)?;
            let wait = args
                .get("wait_seconds")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, client::MAX_WAIT.as_secs_f64());
            let (events, closed) = client::events(&id, Duration::from_secs_f64(wait))?;
            Ok(json!({ "window_id": id, "events": events, "closed": closed }))
        }
        "genui_list_windows" => Ok(json!({ "windows": client::list() })),
        "genui_close_window" => {
            let id = window_arg(args)?;
            client::close(&id)?;
            Ok(json!({ "window_id": id, "closed": true }))
        }
        _ => Err(format!("unknown tool `{name}`")),
    }
}

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    // Notifications get no reply.
    let id = id?;
    let result = match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"]
                .as_str()
                .unwrap_or(PROTOCOL);
            let version = if SUPPORTED.contains(&asked) {
                asked
            } else {
                PROTOCOL
            };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "weaver-genui", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Open native UI windows on the user's desktop to show what you are doing (genui_open_window), keep them current with genui_patch_window, and read the user's answers with genui_get_events. When the user wants to understand something (explain, how does it work, what happens if, quiz me) and playing with it would help, open an interactive lesson instead: call genui_catalog and follow lesson_design. Call genui_catalog for the component reference.",
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let params = &msg["params"];
            let name = params["name"].as_str().unwrap_or("");
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            let (text, is_error) = match call(name, args) {
                Ok(value) => (
                    serde_json::to_string_pretty(&value).unwrap_or_default(),
                    false,
                ),
                Err(e) => (e, true),
            };
            Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
        }
        _ => Err(json!({ "code": -32601, "message": format!("method not found: {method}") })),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    })
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(handle).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => handle(&msg),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": format!("parse error: {e}") },
            })),
        };
        if let Some(reply) = reply {
            let _ = writeln!(stdout, "{reply}");
            let _ = stdout.flush();
        }
    }
}
