//! Browser (wasm32) build of `weaver_genui::motion`.
//!
//! A small hand-written C ABI over [`TileMotion`] and the WUI document
//! model. JSON goes in and out as UTF-8 strings through linear memory; no
//! bindgen, no serde. `weaver-genui.js` next to this crate wraps it.
//!
//! # Calling convention
//!
//! Every `wui_*` call except the allocator and buffer getters returns an
//! `i32`: a value `>= 0` is success (for calls that produce output, the
//! byte length of the output buffer), a negative value is one of the `ERR_*`
//! codes, and the message is then readable with [`wui_last_error_ptr`] /
//! [`wui_last_error_len`]. Numbers (`now`, rectangles, radii) must be
//! finite; NaN and infinities are rejected with [`ERR_ARGUMENT`]. Times are
//! seconds on any monotonic clock (`performance.now() / 1000`).
//!
//! A rejected call changes nothing: an invalid document or patch, an unknown
//! node id or a bad argument leaves the held document and motion state
//! exactly as they were.
//!
//! # Memory ownership
//!
//! * **Inputs** (documents, patches, ids, interaction values) are owned by
//!   the caller. Reserve them with [`wui_alloc`], write the UTF-8 bytes, pass
//!   `(ptr, len)`, and release them with [`wui_free`] using the same `len`
//!   (the UTF-8 byte length). The module tracks live blocks and refuses a
//!   free with a wrong length, a double free or a foreign pointer. Each call
//!   copies its inputs before it touches any module state and never keeps
//!   or frees them, so any readable range may be passed, including the
//!   output or error buffer itself.
//!   An empty input may be passed as `(0, 0)`.
//! * **Output** ([`wui_out_ptr`] / [`wui_out_len`]) and the **error text**
//!   ([`wui_last_error_ptr`] / [`wui_last_error_len`]) are owned by the
//!   module. They stay valid until the next `wui_*` call other than these
//!   four getters; copy them out (for example with `TextDecoder`) first. A
//!   call that fails empties the output buffer.
//! * Any call may grow linear memory, which detaches JavaScript views of
//!   `memory.buffer`: make a fresh `Uint8Array` after every call.
//! * **Handles** from [`wui_motion_new`] are owned by the caller until
//!   [`wui_motion_free`]. Each holds one document and one [`TileMotion`]; up
//!   to [`MAX_INSTANCES`] may be live at once.
//!
//! State lives in a thread-local, so the module is single-threaded (as wasm
//! in a browser is) and each native test thread sees its own instances.

use std::alloc::Layout;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};

use weaver_genui::motion::{
    CornerRadii, MotionFrame, MotionPolicy, MotionScheme, NodeFrame, Rect, TileMotion,
    UpdateReport, COORD_LIMIT,
};
use weaver_genui::tiles::Interaction;
use weaver_genui::{
    document_json, parse_document, parse_json, parse_patch, Activation, Catalog, Document, Json,
    Kind, Node,
};

/// The longest node id accepted, in bytes.
pub const MAX_ID_BYTES: usize = 64;
/// The longest document, patch or value text accepted, in bytes.
pub const MAX_INPUT_BYTES: usize = 256 * 1024;

/// Parses and validates a document. `"profile": "desktop"` selects the
/// agent-tile catalog; anything else the standard one.
fn load_document(text: &str) -> Result<Document, weaver_genui::Error> {
    let tiles = parse_json(text)?.get("profile").and_then(Json::as_str) == Some("desktop");
    let doc = parse_document(text)?;
    let doc = if tiles {
        doc.with_catalog(Catalog::tiles())
    } else {
        doc
    };
    doc.validate()?;
    Ok(doc)
}

/// The document as JSON text, naming the desktop profile when it uses the
/// agent-tile catalog so [`load_document`] reads it back the same way.
fn document_text(doc: &Document) -> String {
    let text = document_json(doc);
    if *doc.catalog() == Catalog::tiles() {
        format!("{{\"profile\":\"desktop\",{}", &text[1..])
    } else {
        text
    }
}

/// One interaction as the C ABI encodes it.
enum Input {
    Press,
    Toggle(bool),
    Select(usize),
    SetValue(f64),
    Approve,
    Deny,
}

/// Applies an interaction: tiles through `Document::interact`, standard
/// components through `press` and `set_value`.
fn apply_input(
    doc: &mut Document,
    id: &str,
    input: Input,
) -> Result<Activation, weaver_genui::Error> {
    let node = doc
        .node(id)
        .cloned()
        .ok_or(weaver_genui::Error::Missing("node"))?;
    let tile = doc
        .catalog()
        .get(&node.type_id)
        .is_some_and(|c| c.tile_spec().is_some());
    let not_applicable = |what: &str| {
        weaver_genui::Error::Json(format!(
            "node {id:?}: {what} does not apply to {:?}",
            node.type_id
        ))
    };
    let changed =
        |doc: &mut Document, value: Json| doc.set_value(id, value).map(|()| Activation::Changed);
    match input {
        Input::Press if tile => doc.interact(id, Interaction::Press),
        Input::Press => doc.press(id),
        Input::Toggle(on) if tile => doc.interact(id, Interaction::Toggle(on)),
        Input::Toggle(on) => match doc.kind_of(&node) {
            Kind::Toggle => changed(doc, Json::Bool(on)),
            _ => Err(not_applicable("toggle")),
        },
        Input::Approve if tile => doc.interact(id, Interaction::Approve),
        Input::Deny if tile => doc.interact(id, Interaction::Deny),
        Input::Approve => Err(not_applicable("approve")),
        Input::Deny => Err(not_applicable("deny")),
        Input::Select(index) => {
            let key = match doc.kind_of(&node) {
                Kind::Tabs => "tabs",
                Kind::Choice => "items",
                _ => return Err(not_applicable("select")),
            };
            let options: Vec<&str> = node
                .props
                .get(key)
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .filter_map(Json::as_str)
                .collect();
            let option = options.get(index).ok_or_else(|| {
                weaver_genui::Error::Json(format!(
                    "node {id:?}: option {index} does not exist; there are {}",
                    options.len()
                ))
            })?;
            changed(doc, Json::Str((*option).to_string()))
        }
        Input::SetValue(n) => match doc.kind_of(&node) {
            Kind::Slider | Kind::Stepper => changed(doc, Json::Num(n)),
            _ => Err(not_applicable("set value")),
        },
    }
}

/// The handle is not live (never created, or already freed).
pub const ERR_HANDLE: i32 = -1;
/// A bad argument: null pointer, bad UTF-8, oversized input, non-finite
/// number, unknown enum code, or malformed interaction value.
pub const ERR_ARGUMENT: i32 = -2;
/// The document, patch or interaction was rejected by `weaver-genui`.
pub const ERR_REJECTED: i32 = -3;
/// No node with that id is known to the motion state or document.
pub const ERR_UNKNOWN_NODE: i32 = -4;
/// The call needs a document and none has been loaded with
/// [`wui_motion_update`] yet.
pub const ERR_NO_DOCUMENT: i32 = -5;
/// An internal failure (a caught panic, or a re-entrant call).
pub const ERR_INTERNAL: i32 = -6;

/// The most motion instances that may be live at once.
pub const MAX_INSTANCES: usize = 256;
/// The largest block [`wui_alloc`] hands out, in bytes.
pub const MAX_ALLOC: usize = 16 * 1024 * 1024;
/// The most [`wui_alloc`] blocks that may be live at once.
pub const MAX_LIVE_ALLOCS: usize = 1024;

/// Interaction kind codes for [`wui_interact`].
pub const INTERACT_PRESS: i32 = 0;
/// Toggle; the value is a JSON boolean.
pub const INTERACT_TOGGLE: i32 = 1;
/// Select option `n`; the value is a JSON whole number.
pub const INTERACT_SELECT: i32 = 2;
/// Set a slider / stepper value; the value is a JSON number.
pub const INTERACT_SET_VALUE: i32 = 3;
/// Approve an `approval`.
pub const INTERACT_APPROVE: i32 = 4;
/// Deny an `approval`.
pub const INTERACT_DENY: i32 = 5;

struct Instance {
    motion: TileMotion,
    doc: Option<Document>,
}

#[derive(Default)]
struct Module {
    instances: BTreeMap<u32, Instance>,
    last_handle: u32,
    out: String,
    error: String,
}

thread_local! {
    static MODULE: RefCell<Module> = RefCell::new(Module::default());
    /// Live [`wui_alloc`] blocks: address -> length.
    static ALLOCS: RefCell<BTreeMap<usize, usize>> = const { RefCell::new(BTreeMap::new()) };
}

/// A failed call: an `ERR_*` code and its message.
struct Fail(i32, String);

type Outcome = Result<i32, Fail>;

fn argument(message: impl Into<String>) -> Fail {
    Fail(ERR_ARGUMENT, message.into())
}

fn rejected(error: impl std::fmt::Display) -> Fail {
    Fail(ERR_REJECTED, error.to_string())
}

fn unknown_node(id: &str) -> Fail {
    Fail(ERR_UNKNOWN_NODE, format!("unknown node id {id:?}"))
}

/// Runs one ABI call: borrows the module, catches panics (natively; the
/// wasm release build aborts instead, and the code is written not to
/// panic), records the error text.
fn run(call: impl FnOnce(&mut Module) -> Outcome) -> i32 {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        MODULE.with(|cell| match cell.try_borrow_mut() {
            Ok(mut module) => call(&mut module),
            Err(_) => Err(Fail(ERR_INTERNAL, "re-entrant call".into())),
        })
    }))
    .unwrap_or_else(|_| Err(Fail(ERR_INTERNAL, "internal error".into())));
    match outcome {
        Ok(value) => value,
        Err(Fail(code, message)) => {
            MODULE.with(|cell| {
                if let Ok(mut module) = cell.try_borrow_mut() {
                    module.error = message;
                    module.out.clear();
                }
            });
            code
        }
    }
}

fn instance(instances: &mut BTreeMap<u32, Instance>, handle: u32) -> Result<&mut Instance, Fail> {
    instances.get_mut(&handle).ok_or_else(|| {
        Fail(
            ERR_HANDLE,
            format!("no motion instance with handle {handle}"),
        )
    })
}

/// Replaces the output buffer and returns its length.
fn put(out: &mut String, text: String) -> Outcome {
    let len =
        i32::try_from(text.len()).map_err(|_| Fail(ERR_INTERNAL, "output too large".into()))?;
    *out = text;
    Ok(len)
}

fn finite(value: f64, what: &str) -> Result<f64, Fail> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(argument(format!("{what} must be a finite number")))
    }
}

/// Copies `len` bytes at `ptr` into an owned buffer.
///
/// Every entry point copies its inputs with this *before* it borrows the
/// module, so no slice of caller memory is alive while module-owned buffers
/// (the output and error text, which a caller may legally pass back in) are
/// cleared or reallocated, and no input outlives the copy.
///
/// # Safety
///
/// Unless `len` is 0, `ptr..ptr + len` must be readable memory. On wasm32 a
/// range past the end of linear memory is rejected rather than read.
unsafe fn copy_bytes(
    ptr: *const u8,
    len: usize,
    limit: usize,
    what: &str,
) -> Result<Vec<u8>, Fail> {
    if len == 0 {
        return Ok(Vec::new());
    }
    if len > limit {
        return Err(argument(format!(
            "{what} is {len} bytes, the limit is {limit}"
        )));
    }
    if ptr.is_null() {
        return Err(argument(format!("{what} pointer is null")));
    }
    let end = (ptr as usize)
        .checked_add(len)
        .ok_or_else(|| argument(format!("{what} range overflows")))?;
    #[cfg(target_arch = "wasm32")]
    {
        let memory = (core::arch::wasm32::memory_size(0) as u64) * 65536;
        if end as u64 > memory {
            return Err(argument(format!("{what} lies outside linear memory")));
        }
    }
    let _ = end;
    let mut copy = Vec::with_capacity(len);
    // SAFETY: non-null and in bounds (checked on wasm32; the caller's
    // contract natively); `copy` has capacity `len` and is a fresh
    // allocation, so the ranges do not overlap. No reference to caller
    // memory is created, and no module borrow is active.
    unsafe {
        std::ptr::copy_nonoverlapping(ptr, copy.as_mut_ptr(), len);
        copy.set_len(len);
    }
    Ok(copy)
}

/// Copies a UTF-8 string; see [`copy_bytes`].
unsafe fn copy_text(ptr: *const u8, len: usize, limit: usize, what: &str) -> Result<String, Fail> {
    let raw = unsafe { copy_bytes(ptr, len, limit, what) }?;
    String::from_utf8(raw).map_err(|e| argument(format!("{what} is not valid UTF-8: {e}")))
}

/// Copies a non-empty node id; see [`copy_bytes`].
unsafe fn copy_id(ptr: *const u8, len: usize) -> Result<String, Fail> {
    let id = unsafe { copy_text(ptr, len, MAX_ID_BYTES, "node id") }?;
    if id.is_empty() {
        return Err(argument("node id is empty"));
    }
    Ok(id)
}

fn scheme_code(code: i32) -> Result<MotionScheme, Fail> {
    match code {
        0 => Ok(MotionScheme::standard()),
        1 => Ok(MotionScheme::expressive()),
        2 => Ok(MotionScheme::calm()),
        _ => Err(argument(format!(
            "unknown scheme code {code} (0 standard, 1 expressive, 2 calm)"
        ))),
    }
}

fn policy_code(code: i32) -> Result<MotionPolicy, Fail> {
    match code {
        0 => Ok(MotionPolicy::Full),
        1 => Ok(MotionPolicy::Reduced),
        2 => Ok(MotionPolicy::Off),
        _ => Err(argument(format!(
            "unknown policy code {code} (0 full, 1 reduced, 2 off)"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

/// Reserves `len` bytes (1 ..= [`MAX_ALLOC`]) for an input. Returns null for
/// 0, oversized requests, more than [`MAX_LIVE_ALLOCS`] live blocks, or when
/// memory is exhausted. Release with [`wui_free`] and the same `len`.
#[no_mangle]
pub extern "C" fn wui_alloc(len: usize) -> *mut u8 {
    if len == 0 || len > MAX_ALLOC {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return std::ptr::null_mut();
    };
    ALLOCS.with(|cell| {
        let Ok(mut live) = cell.try_borrow_mut() else {
            return std::ptr::null_mut();
        };
        if live.len() >= MAX_LIVE_ALLOCS {
            return std::ptr::null_mut();
        }
        // SAFETY: the layout has a non-zero size.
        let ptr = unsafe { std::alloc::alloc(layout) };
        if !ptr.is_null() {
            live.insert(ptr as usize, len);
        }
        ptr
    })
}

/// Releases a block from [`wui_alloc`]. Returns 0, or [`ERR_ARGUMENT`] (and
/// frees nothing) unless `ptr` is a live block reserved with exactly this
/// `len`: a wrong length, a double free or a foreign pointer is refused
/// rather than handed to the allocator. A null pointer is a no-op.
// Safe to call with any pointer: it is only dereferenced (deallocated)
// after it was found in the table of live `wui_alloc` blocks.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[no_mangle]
pub extern "C" fn wui_free(ptr: *mut u8, len: usize) -> i32 {
    if ptr.is_null() {
        return 0;
    }
    let known = ALLOCS.with(|cell| {
        cell.try_borrow_mut().is_ok_and(|mut live| {
            if live.get(&(ptr as usize)) == Some(&len) {
                live.remove(&(ptr as usize));
                true
            } else {
                false
            }
        })
    });
    if !known {
        let message = format!("wui_free: {ptr:p} is not a live block of {len} bytes");
        MODULE.with(|cell| {
            if let Ok(mut module) = cell.try_borrow_mut() {
                module.error = message;
            }
        });
        return ERR_ARGUMENT;
    }
    match Layout::from_size_align(len, 1) {
        Ok(layout) => {
            // SAFETY: `ptr` was returned by `wui_alloc` with this exact
            // layout and was still live (now removed from the table).
            unsafe { std::alloc::dealloc(ptr, layout) };
            0
        }
        Err(_) => ERR_INTERNAL,
    }
}

/// The output buffer of the last call that produced output.
#[no_mangle]
pub extern "C" fn wui_out_ptr() -> *const u8 {
    MODULE.with(|cell| {
        cell.try_borrow()
            .map_or(std::ptr::null(), |module| module.out.as_ptr())
    })
}

/// The byte length of the output buffer.
#[no_mangle]
pub extern "C" fn wui_out_len() -> usize {
    MODULE.with(|cell| cell.try_borrow().map_or(0, |module| module.out.len()))
}

/// The UTF-8 message of the last failed call.
#[no_mangle]
pub extern "C" fn wui_last_error_ptr() -> *const u8 {
    MODULE.with(|cell| {
        cell.try_borrow()
            .map_or(std::ptr::null(), |module| module.error.as_ptr())
    })
}

/// The byte length of the last error message.
#[no_mangle]
pub extern "C" fn wui_last_error_len() -> usize {
    MODULE.with(|cell| cell.try_borrow().map_or(0, |module| module.error.len()))
}

// ---------------------------------------------------------------------------
// Instances
// ---------------------------------------------------------------------------

/// Creates a motion instance with scheme `0` standard, `1` expressive or
/// `2` calm and full motion. Returns a handle `>= 1`, or 0 on failure (see
/// the last error). The document's own `motion` intent replaces the scheme
/// at each update unless [`wui_motion_follow_document`] turns that off.
#[no_mangle]
pub extern "C" fn wui_motion_new(scheme: i32) -> u32 {
    let result = run(|module| {
        let scheme = scheme_code(scheme)?;
        if module.instances.len() >= MAX_INSTANCES {
            return Err(argument(format!(
                "{MAX_INSTANCES} motion instances are live; free one first"
            )));
        }
        let mut handle = module.last_handle;
        loop {
            handle = if handle >= i32::MAX as u32 {
                1
            } else {
                handle + 1
            };
            if !module.instances.contains_key(&handle) {
                break;
            }
        }
        module.last_handle = handle;
        module.instances.insert(
            handle,
            Instance {
                motion: TileMotion::new(scheme),
                doc: None,
            },
        );
        Ok(handle as i32)
    });
    if result > 0 {
        result as u32
    } else {
        0
    }
}

/// Frees an instance and its document. Returns 0, or [`ERR_HANDLE`].
#[no_mangle]
pub extern "C" fn wui_motion_free(handle: u32) -> i32 {
    run(|module| {
        module.instances.remove(&handle).map(|_| 0).ok_or_else(|| {
            Fail(
                ERR_HANDLE,
                format!("no motion instance with handle {handle}"),
            )
        })
    })
}

/// Parses and validates a whole WUI document, makes it the held document
/// and diffs it into the motion state at `now`. The output is the update
/// report: `{"entered":[id],"exited":[id],"animated":[[id,prop]],
/// "instant":[[id,prop]],"finished":[id]}`. On error the previous document
/// and motion are kept.
///
/// # Safety
///
/// `ptr..ptr + len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_update(
    handle: u32,
    ptr: *const u8,
    len: usize,
    now: f64,
) -> i32 {
    let json = unsafe { copy_text(ptr, len, MAX_INPUT_BYTES, "document") };
    run(|module| {
        let now = finite(now, "now")?;
        let json = json?;
        let inst = instance(&mut module.instances, handle)?;
        let doc = load_document(&json).map_err(rejected)?;
        let report = inst.motion.update(&doc, now);
        inst.doc = Some(doc);
        put(&mut module.out, report_json(&report))
    })
}

/// Applies a patch transaction to the held document (atomically: a stale,
/// malformed or invalidating patch changes nothing) and diffs the result
/// into the motion state at `now`. The output is the update report.
///
/// # Safety
///
/// `ptr..ptr + len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_patch(
    handle: u32,
    ptr: *const u8,
    len: usize,
    now: f64,
) -> i32 {
    let json = unsafe { copy_text(ptr, len, MAX_INPUT_BYTES, "patch") };
    run(|module| {
        let now = finite(now, "now")?;
        let json = json?;
        let inst = instance(&mut module.instances, handle)?;
        let doc = inst
            .doc
            .as_mut()
            .ok_or_else(|| Fail(ERR_NO_DOCUMENT, "no document loaded".into()))?;
        let patch = parse_patch(&json).map_err(rejected)?;
        doc.apply_patch(&patch).map_err(rejected)?;
        let report = inst.motion.update(doc, now);
        put(&mut module.out, report_json(&report))
    })
}

/// Reports where the renderer laid out node `id` (px, any origin shared by
/// the tile). The first report places it; later ones animate there. Width
/// and height must be `>= 0`. Returns 0, or [`ERR_UNKNOWN_NODE`].
///
/// # Safety
///
/// `id_ptr..id_ptr + id_len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_layout(
    handle: u32,
    id_ptr: *const u8,
    id_len: usize,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> i32 {
    let id = unsafe { copy_id(id_ptr, id_len) };
    run(|module| {
        let rect = Rect::new(
            finite(x, "x")?,
            finite(y, "y")?,
            finite(width, "width")?,
            finite(height, "height")?,
        );
        if width < 0.0 || height < 0.0 {
            return Err(argument("width and height must not be negative"));
        }
        if [x, y, width, height].iter().any(|v| v.abs() > COORD_LIMIT) {
            return Err(argument(format!(
                "coordinates and sizes must be within {COORD_LIMIT} px"
            )));
        }
        let id = id?;
        let inst = instance(&mut module.instances, handle)?;
        if inst.motion.layout(&id, rect) {
            Ok(0)
        } else {
            Err(unknown_node(&id))
        }
    })
}

/// Presses (`pressed != 0`) or releases node `id`. Returns 0, or
/// [`ERR_UNKNOWN_NODE`].
///
/// # Safety
///
/// `id_ptr..id_ptr + id_len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_press(
    handle: u32,
    id_ptr: *const u8,
    id_len: usize,
    pressed: i32,
) -> i32 {
    let id = unsafe { copy_id(id_ptr, id_len) };
    run(|module| {
        let id = id?;
        let inst = instance(&mut module.instances, handle)?;
        if inst.motion.press(&id, pressed != 0) {
            Ok(0)
        } else {
            Err(unknown_node(&id))
        }
    })
}

/// Selects (`selected != 0`) or deselects node `id`. Returns 0, or
/// [`ERR_UNKNOWN_NODE`].
///
/// # Safety
///
/// `id_ptr..id_ptr + id_len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_select(
    handle: u32,
    id_ptr: *const u8,
    id_len: usize,
    selected: i32,
) -> i32 {
    let id = unsafe { copy_id(id_ptr, id_len) };
    run(|module| {
        let id = id?;
        let inst = instance(&mut module.instances, handle)?;
        if inst.motion.select(&id, selected != 0) {
            Ok(0)
        } else {
            Err(unknown_node(&id))
        }
    })
}

/// Sets the motion policy: `0` full, `1` reduced, `2` off.
#[no_mangle]
pub extern "C" fn wui_motion_set_policy(handle: u32, code: i32) -> i32 {
    run(|module| {
        let policy = policy_code(code)?;
        instance(&mut module.instances, handle)?
            .motion
            .set_policy(policy);
        Ok(0)
    })
}

/// Pauses live-data motion (`1`) or resumes it (`0`): waves stop and value
/// changes snap; interaction and entrances keep moving.
#[no_mangle]
pub extern "C" fn wui_motion_set_paused(handle: u32, paused: i32) -> i32 {
    run(|module| {
        instance(&mut module.instances, handle)?
            .motion
            .set_paused(paused != 0);
        Ok(0)
    })
}

/// Sets the scheme: `0` standard, `1` expressive, `2` calm. While the
/// instance follows the document (the default) the next update replaces it
/// with the document's `motion`.
#[no_mangle]
pub extern "C" fn wui_motion_set_scheme(handle: u32, code: i32) -> i32 {
    run(|module| {
        let scheme = scheme_code(code)?;
        instance(&mut module.instances, handle)?
            .motion
            .set_scheme(scheme);
        Ok(0)
    })
}

/// Whether updates adopt the document's `motion` intent as the scheme
/// (`follow != 0`, the default) or keep the one set by
/// [`wui_motion_set_scheme`].
#[no_mangle]
pub extern "C" fn wui_motion_follow_document(handle: u32, follow: i32) -> i32 {
    run(|module| {
        instance(&mut module.instances, handle)?
            .motion
            .set_follow_document_motion(follow != 0);
        Ok(0)
    })
}

/// Sets the corner radii (px, finite, `>= 0`) that press and selection move
/// between. Defaults: 16 at rest, 8 pressed, 28 selected.
#[no_mangle]
pub extern "C" fn wui_motion_set_corners(
    handle: u32,
    rest: f64,
    pressed: f64,
    selected: f64,
) -> i32 {
    run(|module| {
        let corners = CornerRadii {
            rest: finite(rest, "rest")?,
            pressed: finite(pressed, "pressed")?,
            selected: finite(selected, "selected")?,
        };
        if rest < 0.0 || pressed < 0.0 || selected < 0.0 {
            return Err(argument("corner radii must not be negative"));
        }
        instance(&mut module.instances, handle)?
            .motion
            .set_corners(corners);
        Ok(0)
    })
}

/// Advances to `now` and writes the frame as JSON to the output buffer:
///
/// ```json
/// {"time":1.5,"needs_frame":true,"revision":3,"nodes":[{
///   "id":"a","parent":"page",
///   "bounds":{"x":0,"y":0,"width":200,"height":80},   // or null
///   "bounds_velocity":{"x":0,"y":0,"width":0,"height":0},
///   "layout":{"x":0,"y":0,"width":200,"height":80},   // or null
///   "flip":{"translate_x":0,"translate_y":0,"scale_x":1,"scale_y":1},
///   "translate":{"x":0,"y":0},"scale":1,"opacity":1,"content_opacity":1,
///   "corner_radius":16,"press":0,"press_scale":{"x":1,"y":1},
///   "selected":0,"selected_color":0,"entrance":1,
///   "waiting":false,"entering":false,"exiting":false,"swap":1,
///   "values":{"value":{"value":0.4,"velocity":0.1,"target":0.42}},
///   "wave_amplitude":1,"wave_phase":2.1}]}
/// ```
///
/// `revision` is the held document's revision (`null` before the first
/// update). Returns the output length.
#[no_mangle]
pub extern "C" fn wui_motion_tick(handle: u32, now: f64) -> i32 {
    run(|module| {
        let now = finite(now, "now")?;
        let inst = instance(&mut module.instances, handle)?;
        let frame = inst.motion.tick(now);
        let revision = inst.doc.as_ref().map(|doc| doc.revision);
        put(&mut module.out, frame_json(&frame, revision))
    })
}

/// Writes the held document (after patches and interactions) as WUI JSON to
/// the output buffer. Returns the output length, or [`ERR_NO_DOCUMENT`].
#[no_mangle]
pub extern "C" fn wui_motion_document(handle: u32) -> i32 {
    run(|module| {
        let inst = instance(&mut module.instances, handle)?;
        let doc = inst
            .doc
            .as_ref()
            .ok_or_else(|| Fail(ERR_NO_DOCUMENT, "no document loaded".into()))?;
        put(&mut module.out, document_text(doc))
    })
}

/// Writes the last known version of node `id`, without children, as
/// `{"id","type","props","bind"?,"actions"?,"emphasis"}`. Exiting nodes are
/// no longer in the document; draw them from this. With `previous != 0` it
/// is the node before its last instant change (for the `swap` cross-fade),
/// or `null` if there is none. Returns the output length, or
/// [`ERR_UNKNOWN_NODE`].
///
/// # Safety
///
/// `id_ptr..id_ptr + id_len` must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_motion_node(
    handle: u32,
    id_ptr: *const u8,
    id_len: usize,
    previous: i32,
) -> i32 {
    let id = unsafe { copy_id(id_ptr, id_len) };
    run(|module| {
        let id = id?;
        let inst = instance(&mut module.instances, handle)?;
        let current = inst.motion.node(&id).ok_or_else(|| unknown_node(&id))?;
        let node = if previous != 0 {
            inst.motion.previous(&id)
        } else {
            Some(current)
        };
        let mut out = String::new();
        match node {
            Some(node) => node_json(&mut out, node),
            None => out.push_str("null"),
        }
        put(&mut module.out, out)
    })
}

/// Applies an interaction to node `id` of the held document and, if it
/// changed the document, updates the motion at `now`.
///
/// `kind`: `0` press, `1` toggle (value: JSON bool), `2` select (value: JSON
/// whole number), `3` set value (value: JSON number), `4` approve, `5` deny.
/// The value is ignored for the other kinds and may be `(0, 0)`.
///
/// The output is what the host must do next:
/// `{"kind":"none"}`, `{"kind":"changed","revision":n}`,
/// `{"kind":"command","command_id":s,"args":json|null}` or
/// `{"kind":"emit","node_id":s,"event":s,"confirm":b,"value":json|null}`.
/// An `emit` goes back to the agent (after asking the user when `confirm`).
///
/// # Safety
///
/// Both ranges must be readable (see the module docs).
#[no_mangle]
pub unsafe extern "C" fn wui_interact(
    handle: u32,
    id_ptr: *const u8,
    id_len: usize,
    kind: i32,
    value_ptr: *const u8,
    value_len: usize,
    now: f64,
) -> i32 {
    let id = unsafe { copy_id(id_ptr, id_len) };
    let value_text = unsafe { copy_text(value_ptr, value_len, MAX_INPUT_BYTES, "value") };
    run(|module| {
        let now = finite(now, "now")?;
        let id = id?;
        let value_text = value_text?;
        let value = || -> Result<Json, Fail> {
            if value_text.trim().is_empty() {
                return Err(argument("this interaction needs a value"));
            }
            parse_json(&value_text).map_err(|e| argument(e.to_string()))
        };
        let interaction = match kind {
            INTERACT_PRESS => Input::Press,
            INTERACT_TOGGLE => Input::Toggle(
                value()?
                    .as_bool()
                    .ok_or_else(|| argument("a toggle value must be true or false"))?,
            ),
            INTERACT_SELECT => {
                let index = value()?
                    .as_f64()
                    .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= 1e9)
                    .map(|n| n as usize)
                    .ok_or_else(|| argument("a select value must be a whole number >= 0"))?;
                Input::Select(index)
            }
            INTERACT_SET_VALUE => {
                let number = value()?
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| argument("a set-value value must be a finite number"))?;
                Input::SetValue(number)
            }
            INTERACT_APPROVE => Input::Approve,
            INTERACT_DENY => Input::Deny,
            _ => {
                return Err(argument(format!(
                    "unknown interaction kind {kind} (0 press, 1 toggle, 2 select, \
                     3 set value, 4 approve, 5 deny)"
                )))
            }
        };
        let inst = instance(&mut module.instances, handle)?;
        let doc = inst
            .doc
            .as_mut()
            .ok_or_else(|| Fail(ERR_NO_DOCUMENT, "no document loaded".into()))?;
        if doc.node(&id).is_none() {
            return Err(unknown_node(&id));
        }
        let revision = doc.revision;
        let activation = apply_input(doc, &id, interaction).map_err(rejected)?;
        if doc.revision != revision {
            inst.motion.update(doc, now);
        }
        put(&mut module.out, activation_json(&activation, doc.revision))
    })
}

// ---------------------------------------------------------------------------
// JSON output
// ---------------------------------------------------------------------------

/// Whole numbers below this magnitude are written as integers; above it,
/// `f64` no longer holds every integer and the shortest round-trip form
/// (`1e16`) is used.
const EXACT_INTEGERS: f64 = 9_007_199_254_740_992.0; // 2^53

/// A finite number, shortest round-trip form; whole numbers without `.0`.
/// Non-finite values (never produced by the motion layer) are written as 0
/// so the output is always valid JSON with finite numbers.
fn num(out: &mut String, value: f64) {
    if !value.is_finite() {
        out.push('0');
    } else if value == value.trunc() && value.abs() < EXACT_INTEGERS {
        let _ = write!(out, "{}", value as i64);
    } else {
        let _ = write!(out, "{value:?}");
    }
}

fn string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn boolean(out: &mut String, value: bool) {
    out.push_str(if value { "true" } else { "false" });
}

fn json(out: &mut String, value: &Json) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => boolean(out, *b),
        Json::Num(n) => num(out, *n),
        Json::Str(s) => string(out, s),
        Json::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json(out, item);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (index, (key, item)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                string(out, key);
                out.push(':');
                json(out, item);
            }
            out.push('}');
        }
    }
}

/// Writes `"key":` (with a leading comma unless `first`).
fn key(out: &mut String, name: &str, first: bool) {
    if !first {
        out.push(',');
    }
    out.push('"');
    out.push_str(name);
    out.push_str("\":");
}

fn rect(out: &mut String, r: &Rect) {
    out.push_str("{\"x\":");
    num(out, r.x);
    out.push_str(",\"y\":");
    num(out, r.y);
    out.push_str(",\"width\":");
    num(out, r.width);
    out.push_str(",\"height\":");
    num(out, r.height);
    out.push('}');
}

fn xy(out: &mut String, x: f64, y: f64) {
    out.push_str("{\"x\":");
    num(out, x);
    out.push_str(",\"y\":");
    num(out, y);
    out.push('}');
}

fn strings(out: &mut String, items: &[String]) {
    out.push('[');
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        string(out, item);
    }
    out.push(']');
}

fn pairs(out: &mut String, items: &[(String, String)]) {
    out.push('[');
    for (index, (a, b)) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('[');
        string(out, a);
        out.push(',');
        string(out, b);
        out.push(']');
    }
    out.push(']');
}

fn report_json(report: &UpdateReport) -> String {
    let mut out = String::from("{");
    key(&mut out, "entered", true);
    strings(&mut out, &report.entered);
    key(&mut out, "exited", false);
    strings(&mut out, &report.exited);
    key(&mut out, "animated", false);
    pairs(&mut out, &report.animated);
    key(&mut out, "instant", false);
    pairs(&mut out, &report.instant);
    key(&mut out, "finished", false);
    strings(&mut out, &report.finished);
    out.push('}');
    out
}

fn node_frame_json(out: &mut String, n: &NodeFrame) {
    out.push('{');
    key(out, "id", true);
    string(out, &n.id);
    key(out, "parent", false);
    match &n.parent {
        Some(parent) => string(out, parent),
        None => out.push_str("null"),
    }
    key(out, "bounds", false);
    match &n.bounds {
        Some(b) => rect(out, b),
        None => out.push_str("null"),
    }
    key(out, "bounds_velocity", false);
    rect(out, &n.bounds_velocity);
    key(out, "layout", false);
    match &n.layout {
        Some(l) => rect(out, l),
        None => out.push_str("null"),
    }
    key(out, "flip", false);
    out.push_str("{\"translate_x\":");
    num(out, n.flip.translate_x);
    out.push_str(",\"translate_y\":");
    num(out, n.flip.translate_y);
    out.push_str(",\"scale_x\":");
    num(out, n.flip.scale_x);
    out.push_str(",\"scale_y\":");
    num(out, n.flip.scale_y);
    out.push('}');
    key(out, "translate", false);
    xy(out, n.translate.x, n.translate.y);
    for (name, value) in [
        ("scale", n.scale),
        ("opacity", n.opacity),
        ("content_opacity", n.content_opacity),
        ("corner_radius", n.corner_radius),
        ("press", n.press),
    ] {
        key(out, name, false);
        num(out, value);
    }
    key(out, "press_scale", false);
    xy(out, n.press_scale.x, n.press_scale.y);
    key(out, "press_size", false);
    xy(out, n.press_size.x, n.press_size.y);
    for (name, value) in [
        ("selected", n.selected),
        ("selected_color", n.selected_color),
        ("entrance", n.entrance),
    ] {
        key(out, name, false);
        num(out, value);
    }
    for (name, value) in [
        ("waiting", n.waiting),
        ("entering", n.entering),
        ("exiting", n.exiting),
    ] {
        key(out, name, false);
        boolean(out, value);
    }
    key(out, "swap", false);
    num(out, n.swap);
    key(out, "crossfade", false);
    num(out, n.crossfade);
    key(out, "moved_from", false);
    match &n.moved_from {
        Some(r) => rect(out, r),
        None => out.push_str("null"),
    }
    key(out, "highlight", false);
    num(out, n.highlight);
    key(out, "values", false);
    out.push('{');
    for (index, v) in n.values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        string(out, &v.name);
        out.push_str(":{\"value\":");
        num(out, v.value);
        out.push_str(",\"velocity\":");
        num(out, v.velocity);
        out.push_str(",\"target\":");
        num(out, v.target);
        out.push_str(",\"snapped\":");
        boolean(out, v.snapped);
        out.push('}');
    }
    out.push('}');
    key(out, "wave_amplitude", false);
    num(out, n.wave_amplitude);
    key(out, "wave_phase", false);
    num(out, n.wave_phase);
    out.push('}');
}

fn frame_json(frame: &MotionFrame, revision: Option<i64>) -> String {
    let mut out = String::with_capacity(64 + frame.nodes.len() * 640);
    out.push('{');
    key(&mut out, "time", true);
    num(&mut out, frame.time);
    key(&mut out, "needs_frame", false);
    boolean(&mut out, frame.needs_frame);
    key(&mut out, "paused", false);
    boolean(&mut out, frame.paused);
    key(&mut out, "flashes", false);
    let _ = write!(out, "{}", frame.flashes);
    key(&mut out, "revision", false);
    match revision {
        Some(r) => {
            let _ = write!(out, "{r}");
        }
        None => out.push_str("null"),
    }
    key(&mut out, "nodes", false);
    out.push('[');
    for (index, node) in frame.nodes.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        node_frame_json(&mut out, node);
    }
    out.push_str("]}");
    out
}

fn node_json(out: &mut String, node: &Node) {
    out.push('{');
    key(out, "id", true);
    string(out, &node.id);
    key(out, "type", false);
    string(out, &node.type_id);
    key(out, "props", false);
    json(out, &node.props);
    if let Some(bind) = &node.bind {
        key(out, "bind", false);
        json(out, bind);
    }
    if let Some(actions) = &node.actions {
        key(out, "actions", false);
        json(out, actions);
    }
    key(out, "emphasis", false);
    string(out, node.emphasis.as_str());
    out.push('}');
}

fn activation_json(activation: &Activation, revision: i64) -> String {
    let mut out = String::from("{");
    let optional = |out: &mut String, value: &Option<Json>| match value {
        Some(value) => json(out, value),
        None => out.push_str("null"),
    };
    key(&mut out, "kind", true);
    match activation {
        Activation::None => string(&mut out, "none"),
        Activation::Changed => {
            string(&mut out, "changed");
            key(&mut out, "revision", false);
            let _ = write!(out, "{revision}");
        }
        Activation::Command { command_id, args } => {
            string(&mut out, "command");
            key(&mut out, "command_id", false);
            string(&mut out, command_id);
            key(&mut out, "args", false);
            optional(&mut out, args);
        }
        Activation::Emit {
            node_id,
            event,
            confirm,
            value,
        } => {
            string(&mut out, "emit");
            key(&mut out, "node_id", false);
            string(&mut out, node_id);
            key(&mut out, "event", false);
            string(&mut out, event);
            key(&mut out, "confirm", false);
            boolean(&mut out, *confirm);
            key(&mut out, "value", false);
            optional(&mut out, value);
        }
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests;
