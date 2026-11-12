//! Native tests of the C ABI: each test thread has its own module state.

use super::*;

const TILE: &str = include_str!("../../examples/agent-tile.wui.json");
const TILE_PATCH: &str = include_str!("../../examples/agent-tile.patch.json");

const DT: f64 = 1.0 / 60.0;

fn read(ptr: *const u8, len: usize) -> String {
    if len == 0 {
        return String::new();
    }
    // SAFETY: the module's own buffer, read before the next call.
    let raw = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf8(raw.to_vec()).unwrap()
}

fn out() -> String {
    read(wui_out_ptr(), wui_out_len())
}

fn error() -> String {
    read(wui_last_error_ptr(), wui_last_error_len())
}

fn out_json() -> Json {
    parse_json(&out()).unwrap()
}

fn new() -> u32 {
    let handle = wui_motion_new(0);
    assert!(handle > 0, "{}", error());
    handle
}

fn update(handle: u32, doc: &str, now: f64) -> i32 {
    unsafe { wui_motion_update(handle, doc.as_ptr(), doc.len(), now) }
}

fn patch(handle: u32, patch: &str, now: f64) -> i32 {
    unsafe { wui_motion_patch(handle, patch.as_ptr(), patch.len(), now) }
}

fn layout(handle: u32, id: &str, x: f64, y: f64, w: f64, h: f64) -> i32 {
    unsafe { wui_motion_layout(handle, id.as_ptr(), id.len(), x, y, w, h) }
}

fn press(handle: u32, id: &str, pressed: bool) -> i32 {
    unsafe { wui_motion_press(handle, id.as_ptr(), id.len(), pressed as i32) }
}

fn interact(handle: u32, id: &str, kind: i32, value: &str, now: f64) -> i32 {
    unsafe {
        wui_interact(
            handle,
            id.as_ptr(),
            id.len(),
            kind,
            value.as_ptr(),
            value.len(),
            now,
        )
    }
}

fn tick(handle: u32, now: f64) -> Json {
    let len = wui_motion_tick(handle, now);
    assert!(len > 0, "{}", error());
    assert_eq!(len as usize, wui_out_len());
    out_json()
}

/// Ticks at 60 Hz from 0 up to `until`, so entrance chains play out.
fn play(handle: u32, until: f64) {
    let mut t = 0.0;
    while t < until {
        t = (t + DT).min(until);
        tick(handle, t);
    }
}

fn node<'a>(frame: &'a Json, id: &str) -> &'a Json {
    frame
        .get("nodes")
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .find(|n| n.get("id").and_then(Json::as_str) == Some(id))
        .unwrap_or_else(|| panic!("no node {id}"))
}

fn f(value: &Json, key: &str) -> f64 {
    value.get(key).and_then(Json::as_f64).unwrap()
}

/// Lays out every node of the agent tile in a simple column.
fn layout_tile(handle: u32) {
    let ids = [
        "tile", "heading", "state", "progress", "counts", "passed", "failed", "plan", "output",
        "stop",
    ];
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(
            layout(handle, id, 0.0, index as f64 * 40.0, 320.0, 36.0),
            0,
            "{id}"
        );
    }
}

#[test]
fn update_then_tick_has_the_frame_shape() {
    let h = new();
    let len = update(h, TILE, 0.0);
    assert!(len > 0, "{}", error());
    let report = out_json();
    let entered = report.get("entered").and_then(Json::as_arr).unwrap();
    assert_eq!(entered.len(), 10);
    for k in ["exited", "animated", "instant", "finished"] {
        assert!(report.get(k).and_then(Json::as_arr).is_some(), "{k}");
    }
    layout_tile(h);

    let frame = tick(h, DT);
    assert_eq!(f(&frame, "time"), DT);
    assert_eq!(frame.get("needs_frame"), Some(&Json::Bool(true)));
    assert_eq!(f(&frame, "revision"), 1.0);
    let nodes = frame.get("nodes").and_then(Json::as_arr).unwrap();
    assert_eq!(nodes.len(), 10);
    let root = node(&frame, "tile");
    assert_eq!(root.get("parent"), Some(&Json::Null));
    assert_eq!(f(root, "opacity"), 1.0);
    let progress = node(&frame, "progress");
    assert_eq!(progress.get("parent").and_then(Json::as_str), Some("tile"));
    for k in [
        "scale",
        "opacity",
        "content_opacity",
        "corner_radius",
        "press",
        "selected",
        "selected_color",
        "entrance",
        "swap",
        "wave_amplitude",
        "wave_phase",
    ] {
        assert!(f(progress, k).is_finite(), "{k}");
    }
    for k in ["waiting", "entering", "exiting"] {
        assert!(progress.get(k).and_then(Json::as_bool).is_some(), "{k}");
    }
    let bounds = progress.get("bounds").unwrap();
    assert_eq!(f(bounds, "y"), 120.0);
    assert_eq!(f(bounds, "width"), 320.0);
    assert!(progress.get("layout").unwrap().get("height").is_some());
    assert!(progress.get("bounds_velocity").unwrap().get("x").is_some());
    let flip = progress.get("flip").unwrap();
    for k in ["translate_x", "translate_y", "scale_x", "scale_y"] {
        assert!(f(flip, k).is_finite(), "{k}");
    }
    assert!(f(progress.get("translate").unwrap(), "y").is_finite());
    assert_eq!(f(progress.get("press_scale").unwrap(), "x"), 1.0);
    let value = progress.get("values").unwrap().get("value").unwrap();
    assert_eq!(f(value, "target"), 0.42);
    assert_eq!(f(value, "velocity"), 0.0);

    // The whole tile settles (calm document); later tiles chained on earlier.
    let mut t = DT;
    for _ in 0..600 {
        t += DT;
        tick(h, t);
    }
    let frame = tick(h, t);
    let stop = node(&frame, "stop");
    assert!((f(stop, "opacity") - 1.0).abs() < 1e-3);
    assert_eq!(stop.get("waiting"), Some(&Json::Bool(false)));
    // A progress reading that is not rising does not wave, so the frame
    // loop can sleep.
    assert_eq!(frame.get("needs_frame"), Some(&Json::Bool(false)));
    assert_eq!(f(node(&frame, "progress"), "wave_amplitude"), 0.0);
    assert_eq!(frame.get("paused"), Some(&Json::Bool(false)));
}

#[test]
fn invalid_document_keeps_the_old_state_and_reports_why() {
    let h = new();
    assert!(update(h, TILE, 0.0) > 0);
    let before = {
        tick(h, 0.5);
        out()
    };

    // Not JSON.
    assert_eq!(update(h, "{", 0.5), ERR_REJECTED);
    assert!(error().contains("expected"), "{}", error());
    assert_eq!(wui_out_len(), 0);
    // Parses but does not validate (unknown desktop prop).
    let bad = TILE.replace("\"eta_s\"", "\"eta_seconds\"");
    assert_eq!(update(h, &bad, 0.5), ERR_REJECTED);
    assert!(error().contains("eta_seconds"), "{}", error());
    // Bad UTF-8.
    let bytes = [b'{', 0xff, b'}'];
    assert_eq!(
        unsafe { wui_motion_update(h, bytes.as_ptr(), bytes.len(), 0.5) },
        ERR_ARGUMENT
    );
    assert!(error().contains("UTF-8"));
    // Null pointer with a length.
    assert_eq!(
        unsafe { wui_motion_update(h, std::ptr::null(), 10, 0.5) },
        ERR_ARGUMENT
    );
    // Empty input.
    assert_eq!(update(h, "", 0.5), ERR_REJECTED);

    tick(h, 0.5);
    assert_eq!(out(), before);
    assert!(wui_motion_document(h) > 0);
    assert!(out().contains("\"agent-api-tests\""));
}

#[test]
fn patch_applies_atomically_and_animates() {
    let h = new();
    assert_eq!(patch(h, TILE_PATCH, 0.0), ERR_NO_DOCUMENT);
    assert!(update(h, TILE, 0.0) > 0);
    layout_tile(h);
    play(h, 10.0);

    // A stale patch changes nothing.
    let stale = TILE_PATCH.replace("\"base_revision\": 1", "\"base_revision\": 0");
    assert_eq!(patch(h, &stale, 10.0), ERR_REJECTED);
    assert!(error().contains("stale"), "{}", error());
    assert_eq!(f(&tick(h, 10.0), "revision"), 1.0);

    assert!(patch(h, TILE_PATCH, 10.0) > 0, "{}", error());
    let report = out_json();
    let exited = report.get("exited").and_then(Json::as_arr).unwrap();
    assert_eq!(exited, &[Json::Str("stop".into())]);
    let entered = report.get("entered").and_then(Json::as_arr).unwrap();
    assert_eq!(entered, &[Json::Str("reset-db".into())]);
    let animated = report.get("animated").and_then(Json::as_arr).unwrap();
    assert!(animated.contains(&Json::Arr(vec![
        Json::Str("progress".into()),
        Json::Str("value".into())
    ])));

    let frame = tick(h, 10.0 + DT);
    assert_eq!(f(&frame, "revision"), 2.0);
    assert_eq!(node(&frame, "stop").get("exiting"), Some(&Json::Bool(true)));
    let value = node(&frame, "progress")
        .get("values")
        .unwrap()
        .get("value")
        .unwrap();
    assert_eq!(f(value, "target"), 0.61);
    assert!(f(value, "value") < 0.61);
    assert!(f(value, "velocity") > 0.0);

    // Exiting nodes stay drawable from their last known version.
    let len = unsafe { wui_motion_node(h, "stop".as_ptr(), 4, 0) };
    assert!(len > 0);
    assert_eq!(
        out_json().get("type").and_then(Json::as_str),
        Some("button")
    );
    // The status text changed instantly: the previous version is kept.
    assert!(unsafe { wui_motion_node(h, "state".as_ptr(), 5, 1) } > 0);
    let previous = out_json();
    assert_eq!(
        previous
            .get("props")
            .unwrap()
            .get("state")
            .and_then(Json::as_str),
        Some("running")
    );
    assert!(unsafe { wui_motion_node(h, "heading".as_ptr(), 7, 1) } > 0);
    assert_eq!(out(), "null");
    assert_eq!(
        unsafe { wui_motion_node(h, "nope".as_ptr(), 4, 0) },
        ERR_UNKNOWN_NODE
    );
}

#[test]
fn layout_and_press_animate_and_reject_bad_input() {
    let h = new();
    assert!(update(h, TILE, 0.0) > 0);
    layout_tile(h);
    play(h, 10.0);

    // A move springs from the old place.
    assert_eq!(layout(h, "stop", 0.0, 500.0, 320.0, 36.0), 0);
    let frame = tick(h, 10.0 + DT);
    let stop = node(&frame, "stop");
    let y = f(stop.get("bounds").unwrap(), "y");
    assert!(y > 360.0 && y < 500.0, "{y}");
    assert_eq!(f(stop.get("layout").unwrap(), "y"), 500.0);
    assert!(f(stop.get("bounds_velocity").unwrap(), "y") > 0.0);

    assert_eq!(press(h, "stop", true), 0);
    let frame = tick(h, 10.0 + 2.0 * DT);
    let stop = node(&frame, "stop");
    assert!(f(stop, "press") > 0.0);
    assert!(f(stop.get("press_scale").unwrap(), "x") > 1.0);
    assert!(f(stop.get("press_size").unwrap(), "x") > 0.0);
    assert!(f(stop, "corner_radius") < 16.0);

    let select = unsafe { wui_motion_select(h, "plan".as_ptr(), 4, 1) };
    assert_eq!(select, 0);
    assert!(f(node(&tick(h, 10.5), "plan"), "selected") > 0.0);

    assert_eq!(press(h, "ghost", true), ERR_UNKNOWN_NODE);
    assert!(error().contains("ghost"));
    assert_eq!(press(h, "", true), ERR_ARGUMENT);
    assert_eq!(layout(h, "ghost", 0.0, 0.0, 1.0, 1.0), ERR_UNKNOWN_NODE);
    assert_eq!(layout(h, "stop", 0.0, 0.0, -1.0, 1.0), ERR_ARGUMENT);
    let long = "x".repeat(MAX_ID_BYTES + 1);
    assert_eq!(press(h, &long, true), ERR_ARGUMENT);
    assert_eq!(press(999, "stop", true), ERR_HANDLE);

    assert_eq!(wui_motion_set_policy(h, 2), 0);
    assert_eq!(wui_motion_set_paused(h, 1), 0);
    assert_eq!(wui_motion_set_paused(h, 0), 0);
    assert_eq!(wui_motion_set_paused(0, 1), ERR_HANDLE);
    assert_eq!(wui_motion_set_policy(h, 7), ERR_ARGUMENT);
    assert_eq!(wui_motion_set_scheme(h, 1), 0);
    assert_eq!(wui_motion_set_scheme(h, -1), ERR_ARGUMENT);
    assert_eq!(wui_motion_follow_document(h, 0), 0);
    assert_eq!(wui_motion_set_corners(h, 12.0, 6.0, 20.0), 0);
    assert_eq!(wui_motion_set_corners(h, -1.0, 6.0, 20.0), ERR_ARGUMENT);
    // Policy off: everything is at rest at once.
    let frame = tick(h, 10.6);
    assert_eq!(f(node(&frame, "stop"), "press"), 1.0);
}

#[test]
fn interaction_emits_and_updates_motion() {
    let h = new();
    assert_eq!(
        interact(h, "stop", INTERACT_PRESS, "", 0.0),
        ERR_NO_DOCUMENT
    );
    assert!(update(h, TILE, 0.0) > 0);

    assert!(
        interact(h, "stop", INTERACT_PRESS, "", 0.1) > 0,
        "{}",
        error()
    );
    let activation = out_json();
    assert_eq!(activation.get("kind").and_then(Json::as_str), Some("emit"));
    assert_eq!(
        activation.get("node_id").and_then(Json::as_str),
        Some("stop")
    );
    assert_eq!(activation.get("event").and_then(Json::as_str), Some("stop"));
    assert_eq!(activation.get("confirm"), Some(&Json::Bool(true)));
    assert_eq!(activation.get("value"), Some(&Json::Null));

    // Pressing a node without an action does nothing.
    assert!(interact(h, "heading", INTERACT_PRESS, "", 0.1) > 0);
    assert_eq!(out(), r#"{"kind":"none"}"#);

    // Approval after the patch inserts one.
    assert!(patch(h, TILE_PATCH, 0.2) > 0);
    assert!(interact(h, "reset-db", INTERACT_DENY, "", 0.3) > 0);
    assert_eq!(
        out_json().get("event").and_then(Json::as_str),
        Some("deny_reset")
    );

    // A local toggle advances the revision and the motion state.
    let toggle = r#"{"op":"insert_node","parent_id":"tile","node":
        {"id":"verbose","type":"toggle","props":{"label":"Verbose","on":false}}}"#;
    let p = format!(
        r#"{{"document_id":"agent-api-tests","base_revision":2,"transaction_id":"t",
        "operations":[{toggle}]}}"#
    );
    assert!(patch(h, &p, 0.4) > 0, "{}", error());
    assert!(
        interact(h, "verbose", INTERACT_TOGGLE, "true", 0.5) > 0,
        "{}",
        error()
    );
    assert_eq!(out(), r#"{"kind":"changed","revision":4}"#);
    let frame = tick(h, 0.5);
    assert_eq!(f(&frame, "revision"), 4.0);
    let instant = node(&frame, "verbose");
    assert!(f(instant, "swap") < 1.0);

    // Bad kinds and values.
    assert_eq!(interact(h, "verbose", 9, "", 0.5), ERR_ARGUMENT);
    assert_eq!(
        interact(h, "verbose", INTERACT_TOGGLE, "", 0.5),
        ERR_ARGUMENT
    );
    assert_eq!(
        interact(h, "verbose", INTERACT_TOGGLE, "1", 0.5),
        ERR_ARGUMENT
    );
    assert_eq!(
        interact(h, "verbose", INTERACT_SELECT, "-1", 0.5),
        ERR_ARGUMENT
    );
    assert_eq!(
        interact(h, "verbose", INTERACT_SELECT, "0", 0.5),
        ERR_REJECTED
    );
    assert_eq!(
        interact(h, "ghost", INTERACT_PRESS, "", 0.5),
        ERR_UNKNOWN_NODE
    );
    assert_eq!(
        interact(h, "verbose", INTERACT_SET_VALUE, "1e999", 0.5),
        ERR_ARGUMENT
    );
}

#[test]
fn non_finite_numbers_are_rejected() {
    let h = new();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(update(h, TILE, bad), ERR_ARGUMENT);
        assert!(error().contains("finite"));
    }
    assert!(update(h, TILE, 0.0) > 0);
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(wui_motion_tick(h, bad), ERR_ARGUMENT);
        assert_eq!(patch(h, TILE_PATCH, bad), ERR_ARGUMENT);
        assert_eq!(layout(h, "stop", bad, 0.0, 1.0, 1.0), ERR_ARGUMENT);
        assert_eq!(layout(h, "stop", 0.0, 0.0, 1.0, bad), ERR_ARGUMENT);
        assert_eq!(interact(h, "stop", INTERACT_PRESS, "", bad), ERR_ARGUMENT);
        assert_eq!(wui_motion_set_corners(h, bad, 1.0, 1.0), ERR_ARGUMENT);
    }
    // Nothing above changed the state: the patch still applies to rev 1.
    assert!(patch(h, TILE_PATCH, 0.1) > 0, "{}", error());
}

#[test]
fn same_calls_give_the_same_frames() {
    let run = || {
        let h = new();
        assert!(update(h, TILE, 0.0) > 0);
        layout_tile(h);
        let mut frames = Vec::new();
        let mut t = 0.0;
        for step in 0..240 {
            t += DT;
            if step == 60 {
                assert!(patch(h, TILE_PATCH, t) > 0);
                assert_eq!(layout(h, "reset-db", 0.0, 80.0, 320.0, 90.0), 0);
            }
            if step == 90 {
                press(h, "heading", true);
            }
            wui_motion_tick(h, t);
            frames.push(out());
        }
        assert_eq!(wui_motion_free(h), 0);
        frames
    };
    assert_eq!(run(), run());
}

#[test]
fn handles_and_memory() {
    assert_eq!(wui_motion_new(3), 0);
    assert!(error().contains("scheme"));
    let a = new();
    let b = new();
    assert_ne!(a, b);
    assert_eq!(wui_motion_free(a), 0);
    assert_eq!(wui_motion_free(a), ERR_HANDLE);
    assert_eq!(wui_motion_tick(a, 0.0), ERR_HANDLE);
    assert_eq!(wui_motion_document(b), ERR_NO_DOCUMENT);
    // Before any update a tick is an empty frame.
    assert_eq!(
        tick(b, 0.0),
        parse_json(r#"{"time":0,"needs_frame":false,"paused":false,"flashes":0,"revision":null,"nodes":[]}"#).unwrap()
    );

    assert!(wui_alloc(0).is_null());
    assert!(wui_alloc(MAX_ALLOC + 1).is_null());
    let ptr = wui_alloc(TILE.len());
    assert!(!ptr.is_null());
    unsafe {
        std::ptr::copy_nonoverlapping(TILE.as_ptr(), ptr, TILE.len());
        assert!(wui_motion_update(b, ptr, TILE.len(), 0.0) > 0);
    }
    // Wrong length (a UTF-16 count, say), then the right one, then again.
    assert_eq!(wui_free(ptr, TILE.len() - 1), ERR_ARGUMENT);
    assert!(error().contains("not a live block"));
    assert_eq!(wui_free(ptr, TILE.len()), 0);
    assert_eq!(wui_free(ptr, TILE.len()), ERR_ARGUMENT);
    // A pointer that never came from wui_alloc.
    let mut local = [0u8; 8];
    assert_eq!(wui_free(local.as_mut_ptr(), 8), ERR_ARGUMENT);
    assert_eq!(wui_free(std::ptr::null_mut(), 4), 0);
    let blocks: Vec<_> = (0..MAX_LIVE_ALLOCS).map(|_| wui_alloc(1)).collect();
    assert!(blocks.iter().all(|p| !p.is_null()));
    assert!(wui_alloc(1).is_null());
    for p in blocks {
        assert_eq!(wui_free(p, 1), 0);
    }

    let mut live = vec![b];
    while live.len() < MAX_INSTANCES {
        live.push(new());
    }
    assert_eq!(wui_motion_new(0), 0);
    for h in live {
        assert_eq!(wui_motion_free(h), 0);
    }
}

#[test]
fn numbers_are_compact_and_finite() {
    let mut out = String::new();
    for v in [
        0.0,
        -0.0,
        1.0,
        214.0,
        0.42,
        1e-7,
        1e300,
        f64::NAN,
        f64::INFINITY,
    ] {
        num(&mut out, v);
        out.push(' ');
    }
    assert_eq!(out, "0 0 1 214 0.42 1e-7 1e300 0 0 ");

    // Large whole numbers stay integers up to 2^53 and re-parse.
    let mut out = String::new();
    for v in [
        1e15,
        9_007_199_254_740_991.0,
        -9_007_199_254_740_991.0,
        1e16,
    ] {
        num(&mut out, v);
        out.push(' ');
    }
    assert_eq!(
        out,
        "1000000000000000 9007199254740991 -9007199254740991 1e16 "
    );
    for text in out.split_whitespace() {
        assert!(parse_json(text).is_ok(), "{text}");
    }
    let mut s = String::new();
    string(&mut s, "a\"b\\\n\u{1}");
    assert_eq!(s, r#""a\"b\\\n\u0001""#);
}

#[test]
fn large_revisions_round_trip() {
    let h = new();
    for revision in [
        999_999_999_999_999_i64,
        1_000_000_000_000_000,
        9_007_199_254_740_991,
    ] {
        let doc = TILE.replace("\"revision\": 1", &format!("\"revision\": {revision}"));
        assert!(update(h, &doc, 0.0) > 0, "{}", error());
        let frame = out_after(wui_motion_tick(h, 0.0));
        assert!(
            frame.contains(&format!("\"revision\":{revision},")),
            "{frame}"
        );
        assert!(parse_json(&frame).is_ok());
        let held = out_after(wui_motion_document(h));
        let parsed = load_document(&held).unwrap();
        assert_eq!(parsed.revision, revision);
        parsed.validate().unwrap();
    }
    // A local change reports the next revision exactly.
    let toggle = TILE
        .replace("\"revision\": 1", "\"revision\": 9007199254740990")
        .replace(
            r#"{ "id": "heading", "type": "heading", "props": { "text": "Run the API test suite" } },"#,
            r#"{ "id": "heading", "type": "heading", "props": { "text": "Run the API test suite" } },
               { "id": "verbose", "type": "toggle", "props": { "label": "Verbose" } },"#,
        );
    assert!(update(h, &toggle, 0.0) > 0, "{}", error());
    assert!(
        interact(h, "verbose", INTERACT_TOGGLE, "true", 0.1) > 0,
        "{}",
        error()
    );
    assert_eq!(out(), r#"{"kind":"changed","revision":9007199254740991}"#);
}

fn out_after(len: i32) -> String {
    assert!(len > 0, "{}", error());
    out()
}

/// The output and error buffers are module-owned and are cleared or
/// replaced during a call; passing them back in as input must be safe and
/// must read what they held before the call.
#[test]
fn module_buffers_may_be_passed_back_as_input() {
    let h = new();
    // The output of `document` is a valid document: feed it straight back.
    assert!(update(h, TILE, 0.0) > 0);
    assert!(wui_motion_document(h) > 0);
    let held = out();
    let len = unsafe { wui_motion_update(h, wui_out_ptr(), wui_out_len(), 0.1) };
    assert!(len > 0, "{}", error());
    assert!(wui_motion_document(h) > 0);
    assert_eq!(out(), held);

    // The error text as a document: rejected (it is not JSON), and the new
    // error replaces the buffer that was read.
    assert_eq!(update(h, "{", 0.2), ERR_REJECTED);
    let first = error();
    let status = unsafe { wui_motion_update(h, wui_last_error_ptr(), wui_last_error_len(), 0.2) };
    assert_eq!(status, ERR_REJECTED);
    assert_ne!(error(), first);

    // The output as a patch, node id and interaction value.
    assert!(update(h, TILE, 0.3) > 0);
    let status = unsafe { wui_motion_patch(h, wui_out_ptr(), wui_out_len(), 0.3) };
    assert_eq!(status, ERR_REJECTED); // an update report is not a patch
    assert_eq!(wui_out_len(), 0);

    assert!(unsafe { wui_motion_node(h, "stop".as_ptr(), 4, 0) } > 0);
    let status = unsafe {
        wui_interact(
            h,
            "stop".as_ptr(),
            4,
            INTERACT_PRESS,
            wui_out_ptr(),
            wui_out_len(),
            0.4,
        )
    };
    assert!(status > 0, "{}", error()); // press ignores the value
    assert_eq!(out_json().get("event").and_then(Json::as_str), Some("stop"));
    // An id that is the error text: unknown, and the error is replaced.
    assert_eq!(press(h, "ghost", true), ERR_UNKNOWN_NODE);
    let status = unsafe { wui_motion_press(h, wui_last_error_ptr(), wui_last_error_len(), 1) };
    assert_eq!(status, ERR_UNKNOWN_NODE);
    assert!(
        error().contains("unknown node id \"unknown node id"),
        "{}",
        error()
    );
    // The out buffer as the id of `node`, whose output then replaces it.
    assert!(wui_motion_tick(h, 0.5) > 0);
    let status = unsafe { wui_motion_node(h, wui_out_ptr(), wui_out_len().min(MAX_ID_BYTES), 0) };
    assert_eq!(status, ERR_UNKNOWN_NODE);
}

const WATCH: &str = r#"{"version":"1","document_id":"w","revision":1,"root":{"id":"r","type":"watch_page","children":[
    {"id":"go","type":"watch_action","props":{"label":"Go"},
     "actions":[{"on":"press","action":{"kind":"invoke_registered_command","command_id":"run","args":{"n":1,"big":9007199254740991}}}]},
    {"id":"tabs","type":"watch_tabs","props":{"tabs":["one","two","three"],"selected":"one"}},
    {"id":"slide","type":"watch_slider","props":{"value":0.5,"min":0,"max":1}}]}}"#;

#[test]
fn approve_select_set_value_and_commands() {
    let h = new();
    assert!(update(h, TILE, 0.0) > 0);
    assert!(patch(h, TILE_PATCH, 0.1) > 0, "{}", error());
    assert!(
        interact(h, "reset-db", INTERACT_APPROVE, "", 0.2) > 0,
        "{}",
        error()
    );
    assert_eq!(
        out(),
        r#"{"kind":"emit","node_id":"reset-db","event":"approve_reset","confirm":true,"value":null}"#
    );
    // Approve does not apply to a button.
    assert_eq!(
        interact(h, "heading", INTERACT_APPROVE, "", 0.2),
        ERR_REJECTED
    );

    let w = new();
    assert!(update(w, WATCH, 0.0) > 0, "{}", error());
    assert!(
        interact(w, "go", INTERACT_PRESS, "", 0.1) > 0,
        "{}",
        error()
    );
    assert_eq!(
        out(),
        r#"{"kind":"command","command_id":"run","args":{"n":1,"big":9007199254740991}}"#
    );

    assert!(
        interact(w, "tabs", INTERACT_SELECT, "2", 0.2) > 0,
        "{}",
        error()
    );
    assert_eq!(out(), r#"{"kind":"changed","revision":2}"#);
    assert!(wui_motion_document(w) > 0);
    let doc = load_document(&out()).unwrap();
    assert_eq!(
        doc.node("tabs").unwrap().props.get("selected"),
        Some(&Json::Str("three".into()))
    );
    assert_eq!(interact(w, "tabs", INTERACT_SELECT, "7", 0.2), ERR_REJECTED);
    assert_eq!(
        interact(w, "tabs", INTERACT_SELECT, "1.5", 0.2),
        ERR_ARGUMENT
    );

    assert!(
        interact(w, "slide", INTERACT_SET_VALUE, "0.8", 0.3) > 0,
        "{}",
        error()
    );
    assert_eq!(out(), r#"{"kind":"changed","revision":3}"#);
    // The motion layer springs the new value.
    let frame = tick(w, 0.3 + DT);
    let value = node(&frame, "slide")
        .get("values")
        .unwrap()
        .get("value")
        .unwrap();
    assert_eq!(f(value, "target"), 0.8);
    assert!(f(value, "value") < 0.8);
    // Clamped to max.
    assert!(interact(w, "slide", INTERACT_SET_VALUE, "5", 0.4) > 0);
    assert!(wui_motion_document(w) > 0);
    let doc = load_document(&out()).unwrap();
    assert_eq!(
        doc.node("slide").unwrap().props.get("value"),
        Some(&Json::Num(1.0))
    );
    assert_eq!(
        interact(w, "slide", INTERACT_SET_VALUE, "\"x\"", 0.4),
        ERR_ARGUMENT
    );
    assert_eq!(
        interact(w, "go", INTERACT_SET_VALUE, "1", 0.4),
        ERR_REJECTED
    );
}

#[test]
fn handles_skip_live_ones_when_they_wrap() {
    let keep = new();
    assert_eq!(keep, 1);
    MODULE.with(|cell| cell.borrow_mut().last_handle = i32::MAX as u32 - 1);
    assert_eq!(new(), i32::MAX as u32);
    // Wraps past i32::MAX to 1, which is live, so 2.
    assert_eq!(new(), 2);
    assert_eq!(wui_motion_free(keep), 0);
}

#[test]
fn layout_rejects_out_of_range_boxes() {
    let h = new();
    assert!(update(h, TILE, 0.0) > 0);
    assert_eq!(layout(h, "stop", 0.0, 0.0, COORD_LIMIT, 1.0), 0);
    assert_eq!(
        layout(h, "stop", 0.0, 0.0, COORD_LIMIT * 2.0, 1.0),
        ERR_ARGUMENT
    );
    assert_eq!(
        layout(h, "stop", -COORD_LIMIT * 2.0, 0.0, 1.0, 1.0),
        ERR_ARGUMENT
    );
    assert!(error().contains("within"));
}
