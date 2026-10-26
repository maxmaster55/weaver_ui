//! Bounded declarative UI documents, patches, and reactive sources for Weaver.
//!
//! The crate contains a validated, versioned document envelope, stable node
//! ids, a closed component catalog, typed source bindings, explicit action
//! descriptors, revisioned patches, and bounded sample history. It does not
//! include a renderer or depend on a particular application or UI backend.
//!
//! Everything here is *bounded on purpose*:
//!
//! * the component catalog is a closed registry -- an unregistered type id is
//!   a validation error, never a silent fallback;
//! * a document is at most [`MAX_DEPTH`] levels deep and [`MAX_NODES`] nodes;
//! * a patch is applied to a **clone**, the clone is validated, and only a
//!   valid clone is committed. A broken or stale patch leaves the previous
//!   valid UI byte-identical;
//! * a source that cannot be read reads as *offline*, never as a made-up value.
//! * patches validate a clone before commit, so failed updates are atomic.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::marker::PhantomData;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Geometry helpers for circular-display adapters.
// ---------------------------------------------------------------------------

/// The design space is a 240x240 square centred on the physical circle.
pub const DESIGN_SIZE: i32 = 240;

/// The centre of the design space, in design units.
pub const CENTER: i32 = 120;

/// The visual radius of the screen, in design units.
pub const VISUAL_RADIUS: i32 = 120;

/// The conservative safe radius, in design units.
pub const SAFE_RADIUS: i32 = 104;

/// The half width of the safe chord at `y_du`, in design units.
///
/// `half_width(y) = sqrt(max(0, Rs^2 - (y - 120)^2))`.
pub fn safe_chord_half_width_du(y_du: i32) -> i32 {
    let dy = (y_du - CENTER).abs() as i64;
    let r2 = (SAFE_RADIUS as i64) * (SAFE_RADIUS as i64);
    let d2 = r2 - dy * dy;
    if d2 <= 0 {
        return 0;
    }
    isqrt(d2)
}

/// The full width of the safe chord at `y_du`, in design units.
///
/// `width(y) = 2 * sqrt(max(0, Rs^2 - (y - 120)^2))`.
pub fn safe_chord_width_du(y_du: i32) -> i32 {
    2 * safe_chord_half_width_du(y_du)
}

/// The full width of the safe chord at `y_px`, in panel pixels.
///
/// `panel_px` is the width of the round panel (480 on the Watch7 44 mm).
pub fn safe_chord_width_px(y_px: i32, panel_px: i32) -> i32 {
    if panel_px <= 0 {
        return 0;
    }
    let y_du = y_px * DESIGN_SIZE / panel_px;
    let half = safe_chord_half_width_du(y_du) as i64;
    (2 * half * panel_px as i64 / DESIGN_SIZE as i64) as i32
}

/// Integer square root, rounded down.
fn isqrt(n: i64) -> i32 {
    if n <= 0 {
        return 0;
    }
    let mut x = (n as f64).sqrt() as i64;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x as i32
}

// ---------------------------------------------------------------------------
// JSON -- a small zero-dependency reader
// ---------------------------------------------------------------------------

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// The member named `key`, when this is an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The string inside this value, when it is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The number inside this value, when it is a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    /// The number inside this value, truncated to an integer.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) if n.is_finite() => Some(*n as i64),
            _ => None,
        }
    }

    /// The elements inside this value, when it is an array.
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }

    /// The members inside this value, when it is an object.
    pub fn as_obj(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(o) => Some(o),
            _ => None,
        }
    }

    /// The boolean inside this value, when it is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// How deep the JSON reader will nest before it gives up.
///
/// The reader is recursive, so it needs a hard stop: a hostile document must
/// not be able to overflow the stack.
const JSON_MAX_DEPTH: usize = 64;

/// Parse a JSON document.
pub fn parse_json(s: &str) -> Result<Json, WuiError> {
    let mut p = JsonParser {
        src: s.as_bytes(),
        pos: 0,
        depth: 0,
    };
    p.skip_ws();
    let value = p.value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(p.err("trailing characters after the JSON value"));
    }
    Ok(value)
}

struct JsonParser<'a> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
}

impl JsonParser<'_> {
    fn err(&self, what: &str) -> WuiError {
        WuiError::Json(format!("{what} at byte {}", self.pos))
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len()
            && matches!(self.src[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn value(&mut self) -> Result<Json, WuiError> {
        self.skip_ws();
        let Some(c) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match c {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(self.err("unexpected character")),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, WuiError> {
        if self.src[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(self.err("unknown literal"))
        }
    }

    fn number(&mut self) -> Result<Json, WuiError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
        text.parse::<f64>()
            .ok()
            .filter(|number| number.is_finite())
            .map(Json::Num)
            .ok_or_else(|| self.err("malformed or nonfinite number"))
    }

    fn string(&mut self) -> Result<String, WuiError> {
        if self.peek() != Some(b'"') {
            return Err(self.err("expected a string"));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.err("unterminated string"));
            };
            self.pos += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(esc) = self.peek() else {
                        return Err(self.err("unterminated escape"));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                // A high surrogate: a low surrogate must follow.
                                if self.peek() == Some(b'\\') {
                                    self.pos += 1;
                                    if self.peek() == Some(b'u') {
                                        self.pos += 1;
                                        let low = self.hex4()?;
                                        if (0xDC00..0xE000).contains(&low) {
                                            let combined =
                                                0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                                            out.push(
                                                char::from_u32(combined).unwrap_or('\u{fffd}'),
                                            );
                                            continue;
                                        }
                                    }
                                }
                                out.push('\u{fffd}');
                            } else {
                                out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                            }
                        }
                        _ => return Err(self.err("unknown escape")),
                    }
                }
                _ => {
                    // Collect the raw UTF-8 bytes of this code point.
                    let len = utf8_len(c);
                    let start = self.pos - 1;
                    self.pos = start + len;
                    if self.pos > self.src.len() {
                        return Err(self.err("truncated UTF-8 sequence"));
                    }
                    match std::str::from_utf8(&self.src[start..self.pos]) {
                        Ok(s) => out.push_str(s),
                        Err(_) => return Err(self.err("invalid UTF-8")),
                    }
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, WuiError> {
        if self.pos + 4 > self.src.len() {
            return Err(self.err("truncated \\u escape"));
        }
        let text = std::str::from_utf8(&self.src[self.pos..self.pos + 4])
            .map_err(|_| self.err("invalid \\u escape"))?;
        let cp = u32::from_str_radix(text, 16).map_err(|_| self.err("invalid \\u escape"))?;
        self.pos += 4;
        Ok(cp)
    }

    fn array(&mut self) -> Result<Json, WuiError> {
        self.depth += 1;
        if self.depth > JSON_MAX_DEPTH {
            return Err(self.err("JSON nests too deeply"));
        }
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(self.err("expected ',' or ']'")),
            }
        }
    }

    fn object(&mut self) -> Result<Json, WuiError> {
        self.depth += 1;
        if self.depth > JSON_MAX_DEPTH {
            return Err(self.err("JSON nests too deeply"));
        }
        self.pos += 1; // '{'
        let mut fields: Vec<(String, Json)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':'"));
            }
            self.pos += 1;
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Obj(fields));
                }
                _ => return Err(self.err("expected ',' or '}'")),
            }
        }
    }
}

/// The length of the UTF-8 sequence that starts with `first`.
fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

// ---------------------------------------------------------------------------
// The WUI v1 component catalog.
// ---------------------------------------------------------------------------

/// One registered component.
pub struct ComponentSpec {
    /// The type id a document refers to.
    pub type_id: &'static str,
    /// The version of this registration.
    pub version: &'static str,
    /// Whether the component may hold children.
    pub children_allowed: bool,
    /// Props a document must supply.
    pub required_props: &'static [&'static str],
}

/// Every component a WUI document may name.
///
/// The generic Weaver types `column`, `row` and `text` are reused as the
/// layout primitives; the registered `watch_*` types describe the circular
/// display profile and can be mapped by any adapter.
pub const CATALOG: &[ComponentSpec] = &[
    // Layout primitives.
    ComponentSpec {
        type_id: "column",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "row",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "text",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    // Foundation.
    ComponentSpec {
        type_id: "watch_page",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_header",
        version: "1.0",
        children_allowed: false,
        required_props: &["title"],
    },
    ComponentSpec {
        type_id: "watch_text",
        version: "1.0",
        children_allowed: false,
        required_props: &["content"],
    },
    ComponentSpec {
        type_id: "watch_value",
        version: "1.0",
        children_allowed: false,
        required_props: &["label"],
    },
    ComponentSpec {
        type_id: "watch_status",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_divider",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_icon",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    // Read-only data.
    ComponentSpec {
        type_id: "watch_panel",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_meter",
        version: "1.0",
        children_allowed: true,
        required_props: &["label"],
    },
    ComponentSpec {
        type_id: "watch_sparkline",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_arc_meter",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_progress",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_code_preview",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_terminal",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    // Local interaction.
    ComponentSpec {
        type_id: "watch_action",
        version: "1.0",
        children_allowed: false,
        required_props: &["label"],
    },
    ComponentSpec {
        type_id: "watch_action_group",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_list",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_row",
        version: "1.0",
        children_allowed: true,
        required_props: &["title"],
    },
    ComponentSpec {
        type_id: "watch_tabs",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_toggle",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_choice",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_stepper",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_slider",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_quick_actions",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_pin_control",
        version: "1.0",
        children_allowed: true,
        required_props: &[],
    },
    // OS-adjacent feedback.
    ComponentSpec {
        type_id: "watch_toast",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_loading",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_empty",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_error",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
    ComponentSpec {
        type_id: "watch_source_badge",
        version: "1.0",
        children_allowed: false,
        required_props: &[],
    },
];

/// The registration for `type_id`, if it is registered.
pub fn lookup(type_id: &str) -> Option<&'static ComponentSpec> {
    CATALOG.iter().find(|c| c.type_id == type_id)
}

/// Semantic component kinds used by validation and adapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Column,
    Row,
    Text,
    Page,
    Header,
    Value,
    Status,
    Divider,
    Icon,
    Panel,
    Action,
    ActionGroup,
    List,
    RowItem,
    Tabs,
    Toggle,
    Choice,
    Stepper,
    Slider,
    Meter,
    Sparkline,
    ArcMeter,
    Progress,
    CodePreview,
    Terminal,
    QuickActions,
    Toast,
    Loading,
    Empty,
    Error,
    SourceBadge,
    PinControl,
    Unknown,
}

pub fn kind_of(type_id: &str) -> Kind {
    match type_id {
        "column" => Kind::Column,
        "row" => Kind::Row,
        "text" | "watch_text" => Kind::Text,
        "watch_page" => Kind::Page,
        "watch_header" => Kind::Header,
        "watch_value" => Kind::Value,
        "watch_status" => Kind::Status,
        "watch_divider" => Kind::Divider,
        "watch_icon" => Kind::Icon,
        "watch_panel" => Kind::Panel,
        "watch_action" => Kind::Action,
        "watch_action_group" => Kind::ActionGroup,
        "watch_list" => Kind::List,
        "watch_row" => Kind::RowItem,
        "watch_tabs" => Kind::Tabs,
        "watch_toggle" => Kind::Toggle,
        "watch_choice" => Kind::Choice,
        "watch_stepper" => Kind::Stepper,
        "watch_slider" => Kind::Slider,
        "watch_meter" => Kind::Meter,
        "watch_sparkline" => Kind::Sparkline,
        "watch_arc_meter" => Kind::ArcMeter,
        "watch_progress" => Kind::Progress,
        "watch_code_preview" => Kind::CodePreview,
        "watch_terminal" => Kind::Terminal,
        "watch_quick_actions" => Kind::QuickActions,
        "watch_toast" => Kind::Toast,
        "watch_loading" => Kind::Loading,
        "watch_empty" => Kind::Empty,
        "watch_error" => Kind::Error,
        "watch_source_badge" => Kind::SourceBadge,
        "watch_pin_control" => Kind::PinControl,
        _ => Kind::Unknown,
    }
}

fn prop_f64(node: &WuiNode, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(value) = node.props.get(key) {
            if let Some(number) = value.as_f64() {
                return Some(number);
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// The document
// ---------------------------------------------------------------------------

/// The maximum nesting depth of a document tree.
pub const MAX_DEPTH: usize = 6;

/// The maximum number of logical nodes in one document.
pub const MAX_NODES: usize = 80;

/// How deep the *reader* will nest before it gives up.
///
/// Deeper than [`MAX_DEPTH`], so that an over-deep document is reported by
/// [`WuiDocument::validate`] rather than by the parser.
const PARSE_MAX_DEPTH: usize = 32;

/// One node of a WUI tree.
#[derive(Clone, Debug, PartialEq)]
pub struct WuiNode {
    /// The stable id of this node. Ids survive patches.
    pub id: String,
    /// The registered component type.
    pub type_id: String,
    /// The component props.
    pub props: Json,
    /// The children of this node.
    pub children: Vec<WuiNode>,
    /// The typed source bindings of this node.
    pub bind: Option<Json>,
    /// The explicit event descriptors of this node.
    pub actions: Option<Json>,
}

/// A whole WUI document.
#[derive(Clone, Debug, PartialEq)]
pub struct WuiDocument {
    /// The envelope version. This profile speaks WUI v1.
    pub version: String,
    /// The identity of this document. A patch must name it.
    pub document_id: String,
    /// The revision of this document. A patch must be based on it.
    pub revision: i64,
    /// The root of the tree.
    pub root: WuiNode,
}

/// Screen-space bounds for a visible, locally interactive WUI component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WuiHitRegion {
    pub node_id: String,
    pub type_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WuiActivation {
    None,
    Changed,
    RegisteredCommand {
        command_id: String,
        args: Option<Json>,
    },
}

/// Encode a validated WUI snapshot for local pinning.
pub fn document_json(document: &WuiDocument) -> String {
    fn node_json(node: &WuiNode) -> Json {
        let mut fields = vec![
            ("id".into(), Json::Str(node.id.clone())),
            ("type".into(), Json::Str(node.type_id.clone())),
            ("props".into(), node.props.clone()),
        ];
        if !node.children.is_empty() {
            fields.push((
                "children".into(),
                Json::Arr(node.children.iter().map(node_json).collect()),
            ));
        }
        if let Some(bind) = &node.bind {
            fields.push(("bind".into(), bind.clone()));
        }
        if let Some(actions) = &node.actions {
            fields.push(("actions".into(), actions.clone()));
        }
        Json::Obj(fields)
    }
    let value = Json::Obj(vec![
        ("version".into(), Json::Str(document.version.clone())),
        (
            "document_id".into(),
            Json::Str(document.document_id.clone()),
        ),
        ("revision".into(), Json::Num(document.revision as f64)),
        ("root".into(), node_json(&document.root)),
    ]);
    let mut out = String::new();
    write_json(&value, &mut out);
    out
}

fn write_json(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Json::Num(value) => out.push_str(&value.to_string()),
        Json::Str(value) => {
            out.push('"');
            for ch in value.chars() {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Json::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (index, (key, item)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(&Json::Str(key.clone()), out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

/// Everything that can go wrong with a WUI document or patch.
#[derive(Clone, Debug, PartialEq)]
pub enum WuiError {
    /// The text was not valid JSON, or not the shape the profile expects.
    Json(String),
    /// A required field was absent.
    Missing(&'static str),
    /// The document named a component that is not registered.
    UnknownType(String),
    /// Two nodes claimed the same id.
    DuplicateId(String),
    /// The document nests deeper than [`MAX_DEPTH`].
    TooDeep,
    /// The document has more than [`MAX_NODES`] nodes.
    TooManyNodes,
    /// A leaf component was given children.
    LeafWithChildren(String),
    /// The patch was based on a revision the document has moved past.
    StaleRevision { expected: i64, got: i64 },
    /// The patch is malformed or does not apply.
    BadPatch(String),
}

impl std::fmt::Display for WuiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WuiError::Json(m) => write!(f, "wui: invalid JSON: {m}"),
            WuiError::Missing(field) => write!(f, "wui: missing required field {field:?}"),
            WuiError::UnknownType(t) => write!(f, "wui: unregistered component type {t:?}"),
            WuiError::DuplicateId(id) => write!(f, "wui: duplicate node id {id:?}"),
            WuiError::TooDeep => write!(f, "wui: document nests deeper than {MAX_DEPTH} levels"),
            WuiError::TooManyNodes => write!(f, "wui: document holds more than {MAX_NODES} nodes"),
            WuiError::LeafWithChildren(t) => {
                write!(f, "wui: leaf component {t:?} cannot have children")
            }
            WuiError::StaleRevision { expected, got } => write!(
                f,
                "wui: stale patch (base revision {got}, document is at revision {expected})"
            ),
            WuiError::BadPatch(m) => write!(f, "wui: bad patch: {m}"),
        }
    }
}

impl std::error::Error for WuiError {}

/// Parse a WUI document from JSON.
pub fn parse_document(json: &str) -> Result<WuiDocument, WuiError> {
    let value = parse_json(json)?;
    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("version"))?
        .to_string();
    if !(version == "1" || version.starts_with("1.")) {
        return Err(WuiError::Json(format!(
            "unsupported WUI version {version:?}: this host speaks WUI v1"
        )));
    }
    let document_id = value
        .get("document_id")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("document_id"))?
        .to_string();
    let revision = value
        .get("revision")
        .and_then(|v| v.as_i64())
        .ok_or(WuiError::Missing("revision"))?;
    let root = value.get("root").ok_or(WuiError::Missing("root"))?;
    let root = parse_node(root, 1)?;
    Ok(WuiDocument {
        version,
        document_id,
        revision,
        root,
    })
}

fn parse_node(value: &Json, depth: usize) -> Result<WuiNode, WuiError> {
    if depth > PARSE_MAX_DEPTH {
        return Err(WuiError::TooDeep);
    }
    let id = value
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("id"))?
        .to_string();
    let type_id = value
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("type"))?
        .to_string();
    let props = match value.get("props") {
        Some(Json::Obj(fields)) => Json::Obj(fields.clone()),
        None | Some(Json::Null) => Json::Obj(Vec::new()),
        Some(_) => {
            return Err(WuiError::Json(format!(
                "node {id:?}: \"props\" must be an object"
            )));
        }
    };
    let mut children = Vec::new();
    if let Some(raw) = value.get("children") {
        let items = raw
            .as_arr()
            .ok_or_else(|| WuiError::Json(format!("node {id:?}: \"children\" must be an array")))?;
        for item in items {
            children.push(parse_node(item, depth + 1)?);
        }
    }
    let bind = match value.get("bind") {
        Some(Json::Obj(fields)) => Some(Json::Obj(fields.clone())),
        None | Some(Json::Null) => None,
        Some(_) => {
            return Err(WuiError::Json(format!(
                "node {id:?}: \"bind\" must be an object"
            )));
        }
    };
    let actions = match value.get("actions") {
        Some(Json::Arr(items)) => Some(Json::Arr(items.clone())),
        None | Some(Json::Null) => None,
        Some(_) => {
            return Err(WuiError::Json(format!(
                "node {id:?}: \"actions\" must be an array"
            )));
        }
    };
    Ok(WuiNode {
        id,
        type_id,
        props,
        children,
        bind,
        actions,
    })
}

impl WuiDocument {
    /// Check the whole document against the catalog and the budgets.
    ///
    /// Fails on an unregistered type, a missing required prop, a duplicate id,
    /// children on a leaf component, a tree deeper than [`MAX_DEPTH`] or a
    /// tree with more than [`MAX_NODES`] nodes.
    pub fn validate(&self) -> Result<(), WuiError> {
        let mut ids: Vec<&str> = Vec::new();
        let mut count = 0usize;
        validate_node(&self.root, 1, &mut ids, &mut count)
    }

    /// The node with this id, if the document has one.
    pub fn node(&self, id: &str) -> Option<&WuiNode> {
        find_ref(&self.root, id)
    }

    /// The node with this id, mutably, if the document has one.
    pub fn node_mut(&mut self, id: &str) -> Option<&mut WuiNode> {
        find_mut(&mut self.root, id)
    }

    /// Apply one bounded local control update as a normal revisioned patch.
    pub fn set_local_property(
        &mut self,
        node_id: &str,
        property: &str,
        mut value: Json,
    ) -> Result<(), WuiError> {
        let node = self
            .node(node_id)
            .cloned()
            .ok_or_else(|| WuiError::BadPatch("interactive node disappeared".into()))?;
        let valid = match (kind_of(&node.type_id), property, &value) {
            (Kind::Toggle, "value" | "on", Json::Bool(_)) => {
                !has_binding(&node, "value") && !has_binding(&node, "on")
            }
            (Kind::Tabs, "selected", Json::Str(selected)) => {
                !has_binding(&node, "selected")
                    && node
                        .props
                        .get("tabs")
                        .and_then(Json::as_arr)
                        .is_some_and(|items| {
                            items.iter().any(|item| item.as_str() == Some(selected))
                        })
            }
            (Kind::Choice, "selected", Json::Str(selected)) => {
                !has_binding(&node, "selected")
                    && node
                        .props
                        .get("items")
                        .and_then(Json::as_arr)
                        .is_some_and(|items| {
                            items.iter().any(|item| item.as_str() == Some(selected))
                        })
            }
            (Kind::Slider | Kind::Stepper, "value", Json::Num(number)) => {
                !has_binding(&node, "value") && number.is_finite()
            }
            _ => false,
        };
        if !valid {
            return Err(WuiError::BadPatch(format!(
                "local update is not allowed for {:?}.{}",
                node.type_id, property
            )));
        }
        if let Json::Num(number) = &mut value {
            *number = clamp_number(&node, *number);
        }
        let patch = WuiPatch {
            document_id: self.document_id.clone(),
            base_revision: self.revision,
            transaction_id: format!("local-{}", self.revision),
            operations: vec![WuiOp::SetProperty {
                node_id: node_id.to_owned(),
                path: format!("/props/{property}"),
                value,
            }],
        };
        self.apply_patch(&patch)
    }

    /// Activate a hit-tested catalog component. This accepts only bounded local
    /// value changes or an explicit command ID for the host registry to resolve.
    pub fn activate(
        &mut self,
        node_id: &str,
        x: i32,
        region: &WuiHitRegion,
    ) -> Result<WuiActivation, WuiError> {
        let node = self
            .node(node_id)
            .cloned()
            .ok_or_else(|| WuiError::BadPatch("interactive node disappeared".into()))?;
        if let Some(item) = node
            .actions
            .as_ref()
            .and_then(Json::as_arr)
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("on").and_then(Json::as_str) == Some("press"))
            })
        {
            let action = item.get("action").ok_or(WuiError::Missing("action"))?;
            match action.get("kind").and_then(Json::as_str).unwrap_or("") {
                "invoke_registered_command" => {
                    if kind_of(&node.type_id) != Kind::Action {
                        return Err(WuiError::Json(format!(
                            "node {:?}: registered commands require watch_action",
                            node.id
                        )));
                    }
                    let id = action
                        .get("command_id")
                        .and_then(Json::as_str)
                        .ok_or(WuiError::Missing("command_id"))?;
                    return Ok(WuiActivation::RegisteredCommand {
                        command_id: id.to_owned(),
                        args: action.get("args").cloned(),
                    });
                }
                "toggle_local" => {
                    let value = node.props.get("value").or_else(|| node.props.get("on"));
                    let next = !value.and_then(Json::as_bool).unwrap_or(false);
                    let property = if node.props.get("value").is_some() {
                        "value"
                    } else {
                        "on"
                    };
                    return self
                        .set_local_property(node_id, property, Json::Bool(next))
                        .map(|_| WuiActivation::Changed);
                }
                "set_local_property" => {
                    let property = action
                        .get("property")
                        .and_then(Json::as_str)
                        .ok_or(WuiError::Missing("property"))?;
                    let value = action
                        .get("value")
                        .cloned()
                        .ok_or(WuiError::Missing("value"))?;
                    return self
                        .set_local_property(node_id, property, value)
                        .map(|_| WuiActivation::Changed);
                }
                _ => return Ok(WuiActivation::None),
            }
        }

        let node = self
            .node(node_id)
            .cloned()
            .ok_or_else(|| WuiError::BadPatch("interactive node disappeared".into()))?;
        match kind_of(&node.type_id) {
            Kind::Toggle if !has_binding(&node, "value") && !has_binding(&node, "on") => {
                let property = if node.props.get("value").is_some() {
                    "value"
                } else {
                    "on"
                };
                let value = !node
                    .props
                    .get(property)
                    .and_then(Json::as_bool)
                    .unwrap_or(false);
                self.set_local_property(node_id, property, Json::Bool(value))
                    .map(|_| WuiActivation::Changed)
            }
            Kind::Tabs => {
                if has_binding(&node, "selected") {
                    return Ok(WuiActivation::None);
                }
                let options: Vec<Json> = node
                    .props
                    .get("tabs")
                    .and_then(Json::as_arr)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|item| item.as_str().is_some())
                    .cloned()
                    .collect();
                let count = options.len();
                if count == 0 {
                    return Ok(WuiActivation::None);
                }
                let width = region.width.min(300);
                let left = region.x + (region.width - width) / 2;
                let index = (((x - left).max(0) as i64 * count as i64) / width.max(1) as i64)
                    .min(count as i64 - 1) as usize;
                self.set_local_property(node_id, "selected", options[index].clone())
                    .map(|_| WuiActivation::Changed)
            }
            Kind::Choice => {
                if has_binding(&node, "selected") {
                    return Ok(WuiActivation::None);
                }
                let options: Vec<Json> = node
                    .props
                    .get("items")
                    .and_then(Json::as_arr)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|item| item.as_str().is_some())
                    .cloned()
                    .collect();
                if options.is_empty() {
                    return Ok(WuiActivation::None);
                }
                let selected = node.props.get("selected").and_then(Json::as_str);
                let index = options
                    .iter()
                    .position(|item| item.as_str() == selected)
                    .unwrap_or(0);
                self.set_local_property(
                    node_id,
                    "selected",
                    options[(index + 1) % options.len()].clone(),
                )
                .map(|_| WuiActivation::Changed)
            }
            Kind::Stepper => {
                if has_binding(&node, "value") {
                    return Ok(WuiActivation::None);
                }
                let center = region.x + region.width / 2;
                let delta = if x < center - 5 {
                    -1.0
                } else if x >= center + 15 {
                    1.0
                } else {
                    return Ok(WuiActivation::None);
                };
                let current = node
                    .props
                    .get("value")
                    .and_then(Json::as_f64)
                    .unwrap_or(0.0);
                self.set_local_property(
                    node_id,
                    "value",
                    Json::Num(clamp_number(&node, current + delta)),
                )
                .map(|_| WuiActivation::Changed)
            }
            Kind::Slider => {
                if has_binding(&node, "value") {
                    return Ok(WuiActivation::None);
                }
                let width = region.width.min(260).max(60);
                let left = region.x + (region.width - width) / 2;
                let fraction = ((x - left) as f64 / width as f64).clamp(0.0, 1.0);
                self.set_local_property(node_id, "value", Json::Num(clamp_number(&node, fraction)))
                    .map(|_| WuiActivation::Changed)
            }
            _ => Ok(WuiActivation::None),
        }
    }

    /// Apply a patch transaction.
    ///
    /// The patch is applied to a *clone* of this document; the clone is
    /// validated; only a valid clone is committed and the revision advanced.
    /// A patch that is stale, malformed or would produce an invalid document
    /// leaves this document exactly as it was.
    pub fn apply_patch(&mut self, patch: &WuiPatch) -> Result<(), WuiError> {
        if patch.document_id != self.document_id {
            return Err(WuiError::BadPatch(format!(
                "patch targets document {:?}, this document is {:?}",
                patch.document_id, self.document_id
            )));
        }
        if patch.base_revision != self.revision {
            return Err(WuiError::StaleRevision {
                expected: self.revision,
                got: patch.base_revision,
            });
        }
        let mut next = self.clone();
        for op in &patch.operations {
            apply_op(&mut next, op)?;
        }
        next.validate()?;
        next.revision = self.revision + 1;
        *self = next;
        Ok(())
    }
}

fn validate_node<'a>(
    node: &'a WuiNode,
    depth: usize,
    ids: &mut Vec<&'a str>,
    count: &mut usize,
) -> Result<(), WuiError> {
    if depth > MAX_DEPTH {
        return Err(WuiError::TooDeep);
    }
    *count += 1;
    if *count > MAX_NODES {
        return Err(WuiError::TooManyNodes);
    }
    if ids.iter().any(|seen| *seen == node.id.as_str()) {
        return Err(WuiError::DuplicateId(node.id.clone()));
    }
    ids.push(node.id.as_str());
    let spec = lookup(&node.type_id).ok_or_else(|| WuiError::UnknownType(node.type_id.clone()))?;
    for required in spec.required_props {
        if node.props.get(required).is_none() {
            return Err(WuiError::Missing(required));
        }
    }
    for key in ["gap", "padding"] {
        if let Some(value) = node.props.get(key) {
            if !value
                .as_f64()
                .is_some_and(|v| v.is_finite() && (0.0..=240.0).contains(&v))
            {
                return Err(WuiError::Json(format!(
                    "node {:?}: {key} must be 0..240 design units",
                    node.id
                )));
            }
        }
    }
    for key in ["min", "max"] {
        if let Some(value) = node.props.get(key) {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return Err(WuiError::Json(format!(
                    "node {:?}: {key} must be finite",
                    node.id
                )));
            }
        }
    }
    if let Some(actions) = &node.actions {
        let Some(items) = actions.as_arr() else {
            return Err(WuiError::Json(format!(
                "node {:?}: actions must be an array",
                node.id
            )));
        };
        for item in items {
            let event = item.get("on").and_then(Json::as_str).ok_or_else(|| {
                WuiError::Json(format!("node {:?}: action needs an event", node.id))
            })?;
            if event != "press" {
                return Err(WuiError::Json(format!(
                    "node {:?}: unsupported action event {event:?}",
                    node.id
                )));
            }
            let action = item.get("action").ok_or_else(|| {
                WuiError::Json(format!("node {:?}: action body is missing", node.id))
            })?;
            let kind = action.get("kind").and_then(Json::as_str).ok_or_else(|| {
                WuiError::Json(format!("node {:?}: action kind is missing", node.id))
            })?;
            match kind {
                "invoke_registered_command" => {
                    let command = action
                        .get("command_id")
                        .and_then(Json::as_str)
                        .filter(|id| !id.is_empty() && id.len() <= 128)
                        .ok_or_else(|| {
                            WuiError::Json(format!("node {:?}: command_id is invalid", node.id))
                        })?;
                    let _ = command;
                    if action
                        .get("args")
                        .is_some_and(|args| !matches!(args, Json::Obj(_)))
                    {
                        return Err(WuiError::Json(format!(
                            "node {:?}: action args must be an object",
                            node.id
                        )));
                    }
                }
                "toggle_local" => {
                    if !matches!(kind_of(&node.type_id), Kind::Toggle) {
                        return Err(WuiError::Json(format!(
                            "node {:?}: toggle_local requires watch_toggle",
                            node.id
                        )));
                    }
                }
                "set_local_property" => {
                    let property = action.get("property").and_then(Json::as_str).unwrap_or("");
                    let value = action.get("value").ok_or_else(|| {
                        WuiError::Json(format!("node {:?}: local value is missing", node.id))
                    })?;
                    let valid = match (kind_of(&node.type_id), property, value) {
                        (Kind::Toggle, "value" | "on", Json::Bool(_)) => true,
                        (Kind::Tabs | Kind::Choice, "selected", Json::Str(_)) => true,
                        (Kind::Slider | Kind::Stepper, "value", Json::Num(number)) => {
                            number.is_finite()
                        }
                        _ => false,
                    };
                    if !valid {
                        return Err(WuiError::Json(format!(
                            "node {:?}: local property is not allowed for this component",
                            node.id
                        )));
                    }
                }
                _ => {
                    return Err(WuiError::Json(format!(
                        "node {:?}: unknown action kind {kind:?}",
                        node.id
                    )));
                }
            }
        }
    }
    if matches!(
        kind_of(&node.type_id),
        Kind::Value | Kind::Meter | Kind::Progress | Kind::ArcMeter
    ) {
        if let Some(value) = node.props.get("value") {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return Err(WuiError::Json(format!(
                    "node {:?}: literal value must be a finite number",
                    node.id
                )));
            }
        }
    }
    if matches!(kind_of(&node.type_id), Kind::Sparkline) {
        if let Some(series) = node.props.get("series") {
            let valid = series.as_arr().is_some_and(|points| {
                points.len() <= 128
                    && points
                        .iter()
                        .all(|point| point.as_f64().is_some_and(f64::is_finite))
            });
            if !valid {
                return Err(WuiError::Json(format!(
                    "node {:?}: literal series must contain at most 128 finite numbers",
                    node.id
                )));
            }
        }
    }
    if !spec.children_allowed && !node.children.is_empty() {
        return Err(WuiError::LeafWithChildren(node.type_id.clone()));
    }
    for child in &node.children {
        validate_node(child, depth + 1, ids, count)?;
    }
    Ok(())
}

fn find_ref<'a>(node: &'a WuiNode, id: &str) -> Option<&'a WuiNode> {
    if node.id == id {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_ref(child, id) {
            return Some(found);
        }
    }
    None
}

pub fn has_binding(node: &WuiNode, key: &str) -> bool {
    node.bind
        .as_ref()
        .is_some_and(|bindings| bindings.get(key).is_some())
}

fn clamp_number(node: &WuiNode, value: f64) -> f64 {
    let min = prop_f64(node, &["min"]).unwrap_or_else(|| {
        if kind_of(&node.type_id) == Kind::Slider {
            0.0
        } else {
            f64::MIN
        }
    });
    let max = prop_f64(node, &["max"]).unwrap_or_else(|| {
        if kind_of(&node.type_id) == Kind::Slider {
            1.0
        } else {
            f64::MAX
        }
    });
    value.clamp(min.min(max), max.max(min))
}

fn find_mut<'a>(node: &'a mut WuiNode, id: &str) -> Option<&'a mut WuiNode> {
    if node.id == id {
        return Some(node);
    }
    for child in &mut node.children {
        if let Some(found) = find_mut(child, id) {
            return Some(found);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Patches
// ---------------------------------------------------------------------------

/// One operation of a patch transaction.
#[derive(Clone, Debug, PartialEq)]
pub enum WuiOp {
    /// Set one property of one node.
    SetProperty {
        node_id: String,
        path: String,
        value: Json,
    },
    /// Insert a child into a parent at an index.
    InsertChild {
        parent_id: String,
        index: usize,
        node: WuiNode,
    },
    /// Remove the child of a parent at an index.
    RemoveChild { parent_id: String, index: usize },
    /// Replace a node (and its subtree) outright.
    ReplaceNode { node_id: String, node: WuiNode },
}

/// A patch transaction against a document.
#[derive(Clone, Debug, PartialEq)]
pub struct WuiPatch {
    /// The document this patch is for.
    pub document_id: String,
    /// The revision this patch was composed against.
    pub base_revision: i64,
    /// The identity of this transaction.
    pub transaction_id: String,
    /// The operations, applied in order.
    pub operations: Vec<WuiOp>,
}

/// Parse a patch transaction from JSON.
pub fn parse_patch(json: &str) -> Result<WuiPatch, WuiError> {
    let value = parse_json(json)?;
    let document_id = value
        .get("document_id")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("document_id"))?
        .to_string();
    let base_revision = value
        .get("base_revision")
        .and_then(|v| v.as_i64())
        .ok_or(WuiError::Missing("base_revision"))?;
    let transaction_id = value
        .get("transaction_id")
        .and_then(|v| v.as_str())
        .ok_or(WuiError::Missing("transaction_id"))?
        .to_string();
    let raw = value
        .get("operations")
        .and_then(|v| v.as_arr())
        .ok_or(WuiError::Missing("operations"))?;
    let mut operations = Vec::with_capacity(raw.len());
    for op in raw {
        operations.push(parse_op(op)?);
    }
    Ok(WuiPatch {
        document_id,
        base_revision,
        transaction_id,
        operations,
    })
}

fn parse_op(value: &Json) -> Result<WuiOp, WuiError> {
    let kind = value
        .get("op")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WuiError::BadPatch("an operation has no \"op\"".into()))?;
    match kind {
        "set_property" => Ok(WuiOp::SetProperty {
            node_id: value
                .get("node_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WuiError::BadPatch("set_property has no \"node_id\"".into()))?
                .to_string(),
            path: value
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WuiError::BadPatch("set_property has no \"path\"".into()))?
                .to_string(),
            value: value.get("value").cloned().unwrap_or(Json::Null),
        }),
        "insert_child" => {
            let node = value
                .get("node")
                .ok_or_else(|| WuiError::BadPatch("insert_child has no \"node\"".into()))?;
            Ok(WuiOp::InsertChild {
                parent_id: value
                    .get("parent_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| WuiError::BadPatch("insert_child has no \"parent_id\"".into()))?
                    .to_string(),
                index: value
                    .get("index")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| WuiError::BadPatch("insert_child has no \"index\"".into()))?
                    .max(0) as usize,
                node: parse_node(node, 1)?,
            })
        }
        "remove_child" => Ok(WuiOp::RemoveChild {
            parent_id: value
                .get("parent_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| WuiError::BadPatch("remove_child has no \"parent_id\"".into()))?
                .to_string(),
            index: value
                .get("index")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| WuiError::BadPatch("remove_child has no \"index\"".into()))?
                .max(0) as usize,
        }),
        "replace_node" => {
            let node = value
                .get("node")
                .ok_or_else(|| WuiError::BadPatch("replace_node has no \"node\"".into()))?;
            Ok(WuiOp::ReplaceNode {
                node_id: value
                    .get("node_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| WuiError::BadPatch("replace_node has no \"node_id\"".into()))?
                    .to_string(),
                node: parse_node(node, 1)?,
            })
        }
        other => Err(WuiError::BadPatch(format!("unknown operation {other:?}"))),
    }
}

fn apply_op(doc: &mut WuiDocument, op: &WuiOp) -> Result<(), WuiError> {
    match op {
        WuiOp::SetProperty {
            node_id,
            path,
            value,
        } => {
            let node = find_mut(&mut doc.root, node_id)
                .ok_or_else(|| WuiError::BadPatch(format!("no node with id {node_id:?}")))?;
            set_node_property(node, path, value.clone())
        }
        WuiOp::InsertChild {
            parent_id,
            index,
            node,
        } => {
            let parent = find_mut(&mut doc.root, parent_id)
                .ok_or_else(|| WuiError::BadPatch(format!("no node with id {parent_id:?}")))?;
            if *index > parent.children.len() {
                return Err(WuiError::BadPatch(format!(
                    "cannot insert at index {index}: {} has {} children",
                    parent_id,
                    parent.children.len()
                )));
            }
            parent.children.insert(*index, node.clone());
            Ok(())
        }
        WuiOp::RemoveChild { parent_id, index } => {
            let parent = find_mut(&mut doc.root, parent_id)
                .ok_or_else(|| WuiError::BadPatch(format!("no node with id {parent_id:?}")))?;
            if *index >= parent.children.len() {
                return Err(WuiError::BadPatch(format!(
                    "cannot remove index {index}: {} has {} children",
                    parent_id,
                    parent.children.len()
                )));
            }
            parent.children.remove(*index);
            Ok(())
        }
        WuiOp::ReplaceNode { node_id, node } => {
            let slot = find_mut(&mut doc.root, node_id)
                .ok_or_else(|| WuiError::BadPatch(format!("no node with id {node_id:?}")))?;
            *slot = node.clone();
            Ok(())
        }
    }
}

/// Set one property of a node, addressed by a JSON-pointer-ish path.
///
/// `/props/title` sets the `title` prop. `/props/a/b` sets `a.b`, creating
/// intermediate objects. A path that does not start with a known section is
/// read as a path inside `props`.
pub fn set_node_property(node: &mut WuiNode, path: &str, value: Json) -> Result<(), WuiError> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Err(WuiError::BadPatch(
            "a property path must not be empty".into(),
        ));
    }
    match segments[0] {
        "props" => {
            if segments.len() == 1 {
                node.props = value;
                return Ok(());
            }
            set_in_props(node, &segments[1..], value)
        }
        "bind" => {
            if segments.len() == 1 {
                node.bind = Some(value);
                return Ok(());
            }
            let bind = node.bind.get_or_insert_with(|| Json::Obj(Vec::new()));
            match bind {
                Json::Obj(fields) => set_in_object(fields, &segments[1..], value),
                _ => Err(WuiError::BadPatch(
                    "\"bind\" is not an object, so it has no nested properties".into(),
                )),
            }
        }
        "actions" => {
            if segments.len() == 1 {
                node.actions = Some(value);
                return Ok(());
            }
            Err(WuiError::BadPatch(
                "a property path cannot point inside \"actions\"".into(),
            ))
        }
        _ => set_in_props(node, &segments, value),
    }
}

fn set_in_props(node: &mut WuiNode, segments: &[&str], value: Json) -> Result<(), WuiError> {
    if !matches!(node.props, Json::Obj(_)) {
        node.props = Json::Obj(Vec::new());
    }
    match &mut node.props {
        Json::Obj(fields) => set_in_object(fields, segments, value),
        _ => unreachable!("the props object was just ensured"),
    }
}

fn set_in_object(
    fields: &mut Vec<(String, Json)>,
    segments: &[&str],
    value: Json,
) -> Result<(), WuiError> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(WuiError::BadPatch(
            "a property path must not be empty".into(),
        ));
    };
    if rest.is_empty() {
        match fields.iter_mut().find(|(k, _)| k == first) {
            Some(slot) => slot.1 = value,
            None => fields.push((first.to_string(), value)),
        }
        return Ok(());
    }
    let index = match fields.iter().position(|(k, _)| k == first) {
        Some(i) => i,
        None => {
            fields.push((first.to_string(), Json::Obj(Vec::new())));
            fields.len() - 1
        }
    };
    if !matches!(fields[index].1, Json::Obj(_)) {
        fields[index].1 = Json::Obj(Vec::new());
    }
    match &mut fields[index].1 {
        Json::Obj(inner) => set_in_object(inner, rest, value),
        _ => unreachable!("the nested object was just ensured"),
    }
}

// ---------------------------------------------------------------------------
// Typed reactive signals and bounded history.
// ---------------------------------------------------------------------------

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

    pub fn text(value: impl Into<String>, quality: DataQuality) -> Self {
        Self {
            quality,
            text: value.into(),
            number: None,
            boolean: None,
            series: Vec::new(),
        }
    }

    pub fn boolean(value: bool, quality: DataQuality) -> Self {
        Self {
            quality,
            text: value.to_string(),
            number: None,
            boolean: Some(value),
            series: Vec::new(),
        }
    }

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
    Number,
    Text,
    Boolean,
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
        let mut registry = Self {
            sources: BTreeMap::new(),
            context: PhantomData,
        };
        registry.register_builtins();
        registry
    }
}

impl<C> SignalRegistry<C> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an arbitrary typed source. Re-registering an id replaces it.
    pub fn register<F>(&mut self, id: impl Into<String>, signal_type: SignalType, reader: F)
    where
        F: Fn(&C) -> SignalValue + Send + Sync + 'static,
    {
        let id = id.into();
        if id.is_empty()
            || id.len() > 96
            || self.sources.len() >= 64 && !self.sources.contains_key(&id)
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

    pub fn signal_type(&self, id: &str) -> Option<SignalType> {
        self.sources.get(id).map(|source| source.signal_type)
    }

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

pub const MAX_HISTORY_SAMPLES: usize = 60;
pub const MAX_SIGNAL_SUBSCRIPTIONS: usize = 256;
pub const SIGNAL_SAMPLE_INTERVAL_MS: u32 = 1_000;

#[derive(Default)]
pub struct SignalHistory {
    last_sample_ms: Option<u32>,
    values: BTreeMap<String, VecDeque<f64>>,
}

impl SignalHistory {
    pub fn sample<C>(
        &mut self,
        sources: &BTreeSet<String>,
        registry: &SignalRegistry<C>,
        context: &C,
        now_ms: u32,
    ) {
        let due = self.last_sample_ms.map_or(true, |last| {
            now_ms.wrapping_sub(last) >= SIGNAL_SAMPLE_INTERVAL_MS
        });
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

    pub fn series(&self, id: &str) -> Vec<f64> {
        self.values
            .get(id)
            .map(|samples| samples.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// Per-document reactive state. The registry can be extended by the host;
/// subscriptions are rebuilt from validated bindings and history is bounded.
pub struct ReactiveState<C = ()> {
    pub registry: SignalRegistry<C>,
    pub history: SignalHistory,
    pub subscriptions: BTreeSet<String>,
}

impl<C> Default for ReactiveState<C> {
    fn default() -> Self {
        Self {
            registry: SignalRegistry::new(),
            history: SignalHistory::default(),
            subscriptions: BTreeSet::new(),
        }
    }
}

impl<C> ReactiveState<C> {
    pub fn register<F>(&mut self, id: impl Into<String>, signal_type: SignalType, reader: F)
    where
        F: Fn(&C) -> SignalValue + Send + Sync + 'static,
    {
        self.registry.register(id, signal_type, reader);
    }

    /// Rebuild subscriptions from a validated document and sample numeric
    /// sources at the bounded cadence used by chart bindings.
    pub fn sample_document(&mut self, document: &WuiDocument, context: &C, now_ms: u32) {
        self.subscriptions.clear();
        collect_subscriptions(&document.root, &mut self.subscriptions);
        self.history
            .sample(&self.subscriptions, &self.registry, context, now_ms);
    }
}

pub fn collect_subscriptions(node: &WuiNode, target: &mut BTreeSet<String>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = r#"{"version":"1.0","document_id":"example","revision":1,
        "root":{"id":"root","type":"column","props":{},"children":[
          {"id":"title","type":"watch_header","props":{"title":"Status"}}
        ]}}"#;

    #[test]
    fn parses_catalogued_documents_and_round_trips_them() {
        let document = parse_document(DOC).unwrap();
        assert_eq!(document.root.children[0].id, "title");
        assert_eq!(parse_document(&document_json(&document)).unwrap(), document);
        assert!(lookup("watch_header").is_some());
        assert!(lookup("unregistered").is_none());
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
