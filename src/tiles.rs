//! Agent tiles: a closed, strictly typed component set for windows that an
//! agent (an LLM tool user) opens and drives.
//!
//! [`Catalog::tiles`](crate::Catalog::tiles) registers every component in
//! [`TILES`]. Unlike the standard catalog, a tile's props are *closed* and
//! typed: a misspelt prop, a value of the wrong type or an out-of-range
//! number is a validation error that names what was expected, which is what
//! a generator needs to correct itself. Tile actions only `emit` events back
//! to the agent; a host asks the user first when an action sets
//! `"confirm": true`.
//!
//! ```
//! use weaver_genui::tiles::Interaction;
//! use weaver_genui::{Activation, Catalog, Document};
//!
//! let mut doc = Document::from_json_with(
//!     r#"{"version":"1.0","document_id":"task","revision":1,
//!         "root":{"id":"root","type":"column","props":{"gap":"medium"},"children":[
//!           {"id":"state","type":"status","props":{"label":"Agent","state":"running"}},
//!           {"id":"stop","type":"button","props":{"label":"Stop","style":"danger"},
//!            "actions":[{"on":"press","action":{"kind":"emit","event":"stop","confirm":true}}]}
//!         ]}}"#,
//!     Catalog::tiles(),
//! )?;
//! let activation = doc.interact("stop", Interaction::Press)?;
//! assert!(matches!(activation, Activation::Emit { confirm: true, .. }));
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use crate::json::write_json;
use crate::{format_number, Activation, Catalog, Document, Error, Json, Kind, Node, Result};

/// The longest value a [`FieldType::Text`] prop may hold, in bytes.
pub const MAX_TEXT_BYTES: usize = 1024;
/// The longest value a [`FieldType::LongText`] prop may hold, in bytes.
pub const MAX_LONG_TEXT_BYTES: usize = 16 * 1024;
/// The most items in a record list (`kv` rows, `checklist` items, `steps`).
pub const MAX_LIST_ITEMS: usize = 64;
/// The most lines a `log` holds.
pub const MAX_LOG_LINES: usize = 200;
/// The most body rows a `table` holds.
pub const MAX_TABLE_ROWS: usize = 100;
/// The most columns a `table` holds.
pub const MAX_TABLE_COLUMNS: usize = 12;
/// The most points in a `chart` series.
pub const MAX_SERIES_POINTS: usize = 128;
/// The most boxes in a `diagram`.
pub const MAX_DIAGRAM_NODES: usize = 12;
/// The largest `progress.eta_s`, in seconds (one year).
pub const MAX_ETA_S: f64 = 31_536_000.0;
/// The longest node id, event name or signal id, in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// The most props one tile node carries.
pub const MAX_PROPS: usize = 64;
/// The most actions one tile node carries.
pub const MAX_ACTIONS: usize = 8;
/// The characters ids and event names are made of, besides letters and digits.
pub const NAME_PUNCTUATION: &str = "_-.:/";

/// Text tones.
pub const TONES: &[&str] = &["normal", "muted", "success", "warning", "danger"];
/// Layout gaps. Agents choose intent; renderers choose pixels.
pub const GAPS: &[&str] = &["none", "small", "medium", "large"];
/// `status.state` values.
pub const STATUS_STATES: &[&str] = &["idle", "running", "waiting", "attention", "done", "failed"];
/// `steps[].state` values.
pub const STEP_STATES: &[&str] = &["pending", "running", "done", "failed", "skipped"];
/// `button.style` values. `danger` buttons must confirm.
pub const BUTTON_STYLES: &[&str] = &["primary", "secondary", "danger"];
/// Chart kinds (drawn with weaver-charts). `line` is the default.
pub const CHART_KINDS: &[&str] = &["line", "area", "bar", "donut"];
/// Which way a `diagram` flows.
pub const DIAGRAM_DIRECTIONS: &[&str] = &["right", "down"];

/// The type of one prop value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldType {
    /// A string of at most [`MAX_TEXT_BYTES`] bytes.
    Text,
    /// A string of at most [`MAX_LONG_TEXT_BYTES`] bytes. Hosts show it as
    /// text, never as HTML or markup they execute.
    LongText,
    /// Any finite number.
    Number,
    /// A finite number from `.0` to `.1`, inclusive.
    Range(f64, f64),
    /// `true` or `false`.
    Bool,
    /// One of these strings.
    Enum(&'static [&'static str]),
    /// A [`FieldType::Text`] or a finite number.
    Scalar,
    /// A list of at most this many [`FieldType::Text`] items.
    TextList(usize),
    /// A list of at most this many finite numbers.
    NumberList(usize),
    /// A list of at most `max_items` objects, each with exactly these fields
    /// (required ones must be present, no others are allowed).
    Records {
        /// The fields of each object.
        fields: &'static [Field],
        /// The most objects.
        max_items: usize,
    },
    /// Rows of text cells.
    Grid {
        /// The most rows.
        max_rows: usize,
        /// The most cells per row.
        max_columns: usize,
    },
}

impl FieldType {
    /// Whether a signal can supply a value of this type through `bind`. No
    /// signal carries a text list, records or a grid, so those are always
    /// literal.
    pub fn bindable(&self) -> bool {
        !matches!(
            self,
            FieldType::TextList(_) | FieldType::Records { .. } | FieldType::Grid { .. }
        )
    }

    /// A short name for the type, as agents see it in [`catalog_json`].
    pub fn describe(&self) -> String {
        match self {
            FieldType::Text => "text".into(),
            FieldType::LongText => "long_text".into(),
            FieldType::Number => "number".into(),
            FieldType::Range(min, max) => {
                format!("number {}..{}", format_number(*min), format_number(*max))
            }
            FieldType::Bool => "bool".into(),
            FieldType::Enum(values) => format!("one of {}", values.join("|")),
            FieldType::Scalar => "text or number".into(),
            FieldType::TextList(max) => format!("list of up to {max} texts"),
            FieldType::NumberList(max) => format!("list of up to {max} numbers"),
            FieldType::Records { max_items, .. } => format!("list of up to {max_items} objects"),
            FieldType::Grid {
                max_rows,
                max_columns,
            } => format!("up to {max_rows} rows of up to {max_columns} text cells"),
        }
    }
}

/// One declared prop of a tile (or one field of a record).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The prop name.
    pub name: &'static str,
    /// The value type.
    pub ty: FieldType,
    /// Whether a document must supply it (literally or through `bind`).
    pub required: bool,
}

const fn req(name: &'static str, ty: FieldType) -> Field {
    Field {
        name,
        ty,
        required: true,
    }
}

const fn opt(name: &'static str, ty: FieldType) -> Field {
    Field {
        name,
        ty,
        required: false,
    }
}

/// One tile component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileSpec {
    /// The type id documents use.
    pub type_id: &'static str,
    /// Its behaviour.
    pub kind: Kind,
    /// Whether it may hold children.
    pub children_allowed: bool,
    /// Its props. No others are accepted.
    pub fields: &'static [Field],
    /// The events its actions may listen for.
    pub events: &'static [&'static str],
    /// Rules a schema cannot express, in one sentence (may be empty).
    pub notes: &'static str,
}

// The specs are constants without NaN bounds, so equality is total.
impl Eq for TileSpec {}

impl TileSpec {
    /// The declared prop with this name.
    pub fn field(&self, name: &str) -> Option<&'static Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

const fn tile(
    type_id: &'static str,
    kind: Kind,
    children_allowed: bool,
    fields: &'static [Field],
    events: &'static [&'static str],
    notes: &'static str,
) -> TileSpec {
    TileSpec {
        type_id,
        kind,
        children_allowed,
        fields,
        events,
        notes,
    }
}

const NONE: &[&str] = &[];
const LAYOUT: &[Field] = &[opt("gap", FieldType::Enum(GAPS))];
const RECORD_LIST: usize = MAX_LIST_ITEMS;

/// Every agent-tile component.
pub const TILES: &[TileSpec] = &[
    tile("column", Kind::Column, true, LAYOUT, NONE, ""),
    tile(
        "row",
        Kind::Row,
        true,
        LAYOUT,
        NONE,
        "Splits its width evenly between children.",
    ),
    tile(
        "heading",
        Kind::Header,
        false,
        &[req("text", FieldType::Text)],
        NONE,
        "",
    ),
    tile(
        "text",
        Kind::Text,
        false,
        &[
            req("text", FieldType::Text),
            opt("tone", FieldType::Enum(TONES)),
        ],
        NONE,
        "",
    ),
    tile(
        "markdown",
        Kind::Markdown,
        false,
        &[req("text", FieldType::LongText)],
        NONE,
        "Shown as plain text or safe Markdown formatting; never rendered as HTML.",
    ),
    tile(
        "diff",
        Kind::Diff,
        false,
        &[
            opt("title", FieldType::Text),
            req("text", FieldType::LongText),
        ],
        NONE,
        "text is a unified diff, shown as text.",
    ),
    tile(
        "value",
        Kind::Value,
        false,
        &[
            req("label", FieldType::Text),
            req("value", FieldType::Scalar),
            opt("unit", FieldType::Text),
        ],
        NONE,
        "",
    ),
    tile(
        "meter",
        Kind::Meter,
        false,
        &[
            req("label", FieldType::Text),
            req("value", FieldType::Number),
            opt("min", FieldType::Number),
            opt("max", FieldType::Number),
            opt("unit", FieldType::Text),
        ],
        NONE,
        "min defaults to 0 and max to 100; min must be below max. Hosts clamp value.",
    ),
    tile(
        "progress",
        Kind::Progress,
        false,
        &[
            req("label", FieldType::Text),
            opt("value", FieldType::Range(0.0, 1.0)),
            opt("eta_s", FieldType::Range(0.0, MAX_ETA_S)),
            opt("indeterminate", FieldType::Bool),
        ],
        NONE,
        "value (0..1) is required unless indeterminate is true.",
    ),
    tile(
        "status",
        Kind::Status,
        false,
        &[
            req("label", FieldType::Text),
            req("state", FieldType::Enum(STATUS_STATES)),
            opt("detail", FieldType::Text),
        ],
        NONE,
        "",
    ),
    tile(
        "kv",
        Kind::KeyValue,
        false,
        &[req(
            "rows",
            FieldType::Records {
                fields: &[
                    req("label", FieldType::Text),
                    req("value", FieldType::Scalar),
                ],
                max_items: RECORD_LIST,
            },
        )],
        NONE,
        "",
    ),
    tile(
        "table",
        Kind::Table,
        false,
        &[
            req("columns", FieldType::TextList(MAX_TABLE_COLUMNS)),
            req(
                "rows",
                FieldType::Grid {
                    max_rows: MAX_TABLE_ROWS,
                    max_columns: MAX_TABLE_COLUMNS,
                },
            ),
        ],
        NONE,
        "columns must not be empty; every row has one cell per column.",
    ),
    tile(
        "log",
        Kind::Log,
        false,
        &[
            opt("title", FieldType::Text),
            req("lines", FieldType::TextList(MAX_LOG_LINES)),
        ],
        NONE,
        "Hosts show the newest lines when space is short.",
    ),
    tile(
        "checklist",
        Kind::Checklist,
        false,
        &[
            opt("title", FieldType::Text),
            req(
                "items",
                FieldType::Records {
                    fields: &[req("label", FieldType::Text), req("done", FieldType::Bool)],
                    max_items: RECORD_LIST,
                },
            ),
        ],
        NONE,
        "",
    ),
    tile(
        "steps",
        Kind::Steps,
        false,
        &[req(
            "steps",
            FieldType::Records {
                fields: &[
                    req("label", FieldType::Text),
                    req("state", FieldType::Enum(STEP_STATES)),
                ],
                max_items: RECORD_LIST,
            },
        )],
        NONE,
        "",
    ),
    tile(
        "chart",
        Kind::Chart,
        false,
        &[
            opt("label", FieldType::Text),
            req("series", FieldType::NumberList(MAX_SERIES_POINTS)),
            opt("unit", FieldType::Text),
            opt("kind", FieldType::Enum(CHART_KINDS)),
            opt("labels", FieldType::TextList(MAX_SERIES_POINTS)),
        ],
        &["select"],
        "kind defaults to line; labels name the points (bars, donut slices). Hovering shows each value; a select action makes points, bars and slices clickable (value {index, label, value}). series may be bound to a Series signal instead of given literally.",
    ),
    tile(
        "gauge",
        Kind::ArcMeter,
        false,
        &[
            req("label", FieldType::Text),
            req("value", FieldType::Number),
            opt("min", FieldType::Number),
            opt("max", FieldType::Number),
            opt("unit", FieldType::Text),
        ],
        NONE,
        "A round 270-degree meter. min defaults to 0 and max to 100; min must be below max.",
    ),
    tile(
        "diagram",
        Kind::Diagram,
        false,
        &[
            req("nodes", FieldType::TextList(MAX_DIAGRAM_NODES)),
            opt("direction", FieldType::Enum(DIAGRAM_DIRECTIONS)),
            opt("title", FieldType::Text),
        ],
        &["select"],
        "Boxes joined by arrows, in order: a flow or pipeline. direction defaults to right. A select action makes the boxes clickable (value {index, label}).",
    ),
    tile(
        "button",
        Kind::Action,
        false,
        &[
            req("label", FieldType::Text),
            opt("style", FieldType::Enum(BUTTON_STYLES)),
        ],
        &["press"],
        "A danger button's emit action must set confirm: true.",
    ),
    tile(
        "toggle",
        Kind::Toggle,
        false,
        &[req("label", FieldType::Text), opt("on", FieldType::Bool)],
        &["change"],
        "A change action emits the new state as the event value.",
    ),
    tile(
        "approval",
        Kind::Approval,
        false,
        &[
            req("title", FieldType::Text),
            opt("detail", FieldType::LongText),
            opt("command", FieldType::LongText),
        ],
        &["approve", "deny"],
        "Needs emit actions on both approve and deny; the approve action must set confirm: true.",
    ),
];

/// Props checked against other props or actions by [`check_rules`]. Binding
/// one would let a live value skip the rule, so they are always literal.
const CROSS_CHECKED: &[(&str, &str)] = &[
    ("button", "style"),
    ("meter", "min"),
    ("meter", "max"),
    ("gauge", "min"),
    ("gauge", "max"),
    ("table", "columns"),
    ("table", "rows"),
];

/// Whether `name` is 1..=`max` bytes of letters, digits and
/// [`NAME_PUNCTUATION`].
pub fn valid_name(name: &str, max: usize) -> bool {
    !name.is_empty()
        && name.len() <= max
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || NAME_PUNCTUATION.contains(c))
}

/// Check one value against a prop type. The error says what was expected.
pub fn check_value(ty: &FieldType, value: &Json) -> std::result::Result<(), String> {
    let text = |max: usize, value: &Json| match value.as_str() {
        Some(s) if s.len() <= max => Ok(()),
        Some(s) => Err(format!("is {} bytes, the limit is {max}", s.len())),
        None => Err(format!("must be text of at most {max} bytes")),
    };
    let finite = |value: &Json| value.as_f64().is_some_and(f64::is_finite);
    match ty {
        FieldType::Text => text(MAX_TEXT_BYTES, value),
        FieldType::LongText => text(MAX_LONG_TEXT_BYTES, value),
        FieldType::Number => finite(value)
            .then_some(())
            .ok_or_else(|| "must be a finite number".into()),
        FieldType::Range(min, max) => value
            .as_f64()
            .filter(|n| n.is_finite() && (*min..=*max).contains(n))
            .map(|_| ())
            .ok_or_else(|| {
                format!(
                    "must be a number from {} to {}",
                    format_number(*min),
                    format_number(*max)
                )
            }),
        FieldType::Bool => value
            .as_bool()
            .map(|_| ())
            .ok_or_else(|| "must be true or false".into()),
        FieldType::Enum(values) => value
            .as_str()
            .filter(|s| values.contains(s))
            .map(|_| ())
            .ok_or_else(|| format!("must be one of {}", values.join(", "))),
        FieldType::Scalar => {
            if finite(value) {
                Ok(())
            } else if value.as_str().is_some() {
                text(MAX_TEXT_BYTES, value)
            } else {
                Err(format!(
                    "must be a finite number or text of at most {MAX_TEXT_BYTES} bytes"
                ))
            }
        }
        FieldType::TextList(max) => {
            let items = list(value, *max, "texts")?;
            for (i, item) in items.iter().enumerate() {
                text(MAX_TEXT_BYTES, item).map_err(|m| format!("item {i} {m}"))?;
            }
            Ok(())
        }
        FieldType::NumberList(max) => {
            let items = list(value, *max, "finite numbers")?;
            match items.iter().position(|item| !finite(item)) {
                Some(i) => Err(format!("item {i} must be a finite number")),
                None => Ok(()),
            }
        }
        FieldType::Records { fields, max_items } => {
            let items = list(value, *max_items, "objects")?;
            for (i, item) in items.iter().enumerate() {
                check_record(fields, item).map_err(|m| format!("item {i}: {m}"))?;
            }
            Ok(())
        }
        FieldType::Grid {
            max_rows,
            max_columns,
        } => {
            let rows = list(value, *max_rows, "rows")?;
            for (r, row) in rows.iter().enumerate() {
                let cells =
                    list(row, *max_columns, "text cells").map_err(|m| format!("row {r} {m}"))?;
                for (c, cell) in cells.iter().enumerate() {
                    text(MAX_TEXT_BYTES, cell).map_err(|m| format!("row {r} cell {c} {m}"))?;
                }
            }
            Ok(())
        }
    }
}

fn list<'a>(value: &'a Json, max: usize, what: &str) -> std::result::Result<&'a [Json], String> {
    match value.as_arr() {
        Some(items) if items.len() <= max => Ok(items),
        Some(items) => Err(format!("has {} items, the limit is {max}", items.len())),
        None => Err(format!("must be a list of at most {max} {what}")),
    }
}

fn check_record(fields: &[Field], item: &Json) -> std::result::Result<(), String> {
    let Some(members) = item.as_obj() else {
        return Err("must be an object".into());
    };
    for (key, value) in members {
        let Some(spec) = fields.iter().find(|f| f.name == key) else {
            let names: Vec<&str> = fields.iter().map(|f| f.name).collect();
            return Err(format!(
                "unknown field {key:?}; allowed: {}",
                names.join(", ")
            ));
        };
        check_value(&spec.ty, value).map_err(|m| format!("field {key:?} {m}"))?;
    }
    for spec in fields.iter().filter(|f| f.required) {
        if item.get(spec.name).is_none() {
            return Err(format!("missing field {:?}", spec.name));
        }
    }
    Ok(())
}

fn unknown(spec: &TileSpec, section: &str, key: &str) -> String {
    let names: Vec<&str> = spec.fields.iter().map(|f| f.name).collect();
    format!(
        "unknown {section} {key:?} for {:?}; allowed: {}",
        spec.type_id,
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(", ")
        }
    )
}

/// Check one node against its tile spec: id, props, bindings, actions and
/// the rules that span props. Required props, children and budgets are
/// checked by the caller.
pub(crate) fn validate(node: &Node, spec: &TileSpec) -> std::result::Result<(), String> {
    if !valid_name(&node.id, MAX_NAME_BYTES) {
        return Err(format!(
            "id must be 1-{MAX_NAME_BYTES} letters, digits or {NAME_PUNCTUATION}"
        ));
    }
    let Some(props) = node.props.as_obj() else {
        return Err("props must be an object".into());
    };
    if props.len() > MAX_PROPS {
        return Err(format!("{} props, the limit is {MAX_PROPS}", props.len()));
    }
    for (key, value) in props {
        let field = spec.field(key).ok_or_else(|| unknown(spec, "prop", key))?;
        check_value(&field.ty, value).map_err(|m| format!("prop {key:?} {m}"))?;
    }
    if let Some(bind) = &node.bind {
        let bindings = bind.as_obj().ok_or("bind must be an object")?;
        for (prop, source) in bindings {
            if !source.as_str().is_some_and(|id| valid_name(id, 96)) {
                return Err(format!("bind.{prop} must name a signal id"));
            }
            let field = spec
                .field(prop)
                .ok_or_else(|| unknown(spec, "bind", prop))?;
            if !field.ty.bindable() {
                return Err(format!(
                    "bind.{prop} has a list, record or grid type that no signal carries; give it literally"
                ));
            }
            if CROSS_CHECKED.contains(&(spec.type_id, prop.as_str())) {
                return Err(format!(
                    "bind.{prop} is checked against other props or actions, so it must be given literally"
                ));
            }
        }
    }
    check_actions(node, spec)?;
    check_rules(node, spec)
}

fn check_actions(node: &Node, spec: &TileSpec) -> std::result::Result<(), String> {
    let Some(actions) = &node.actions else {
        return Ok(());
    };
    let items = actions.as_arr().ok_or("actions must be an array")?;
    if items.len() > MAX_ACTIONS {
        return Err(format!(
            "{} actions, the limit is {MAX_ACTIONS}",
            items.len()
        ));
    }
    let mut seen: Vec<&str> = Vec::new();
    for item in items {
        only_fields(item, &["on", "action"])?;
        let event = item
            .get("on")
            .and_then(Json::as_str)
            .ok_or("action needs an event in \"on\"")?;
        if !spec.events.contains(&event) {
            return Err(if spec.events.is_empty() {
                format!("{:?} takes no actions", spec.type_id)
            } else {
                format!(
                    "unsupported action event {event:?}; {:?} accepts: {}",
                    spec.type_id,
                    spec.events.join(", ")
                )
            });
        }
        if seen.contains(&event) {
            return Err(format!("more than one action for event {event:?}"));
        }
        seen.push(event);
        let action = item.get("action").ok_or("action body is missing")?;
        let kind = action
            .get("kind")
            .and_then(Json::as_str)
            .ok_or("action kind is missing")?;
        if kind != "emit" {
            return Err(format!(
                "action kind {kind:?} is not available for tiles; use emit"
            ));
        }
        only_fields(action, &["kind", "event", "confirm"])?;
        if !action
            .get("event")
            .and_then(Json::as_str)
            .is_some_and(|name| valid_name(name, MAX_NAME_BYTES))
        {
            return Err(format!(
                "emit needs an \"event\" of 1-{MAX_NAME_BYTES} letters, digits or {NAME_PUNCTUATION}"
            ));
        }
        if action.get("confirm").is_some_and(|c| c.as_bool().is_none()) {
            return Err("emit \"confirm\" must be true or false".into());
        }
    }
    Ok(())
}

fn only_fields(value: &Json, allowed: &[&str]) -> std::result::Result<(), String> {
    let members = value.as_obj().ok_or("must be an object")?;
    match members.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
        Some((key, _)) => Err(format!(
            "unknown field {key:?}; allowed: {}",
            allowed.join(", ")
        )),
        None => Ok(()),
    }
}

/// The `action` body of the node's action for `event`, if it has one.
fn action_for<'a>(node: &'a Node, event: &str) -> Option<&'a Json> {
    node.actions
        .as_ref()
        .and_then(Json::as_arr)?
        .iter()
        .find(|item| item.get("on").and_then(Json::as_str) == Some(event))
        .and_then(|item| item.get("action"))
}

/// Whether the node's action for `event` exists and sets `confirm: true`.
fn confirms(node: &Node, event: &str) -> Option<bool> {
    action_for(node, event).map(|action| action.get("confirm") == Some(&Json::Bool(true)))
}

/// Rules that span more than one prop or action. A prop whose literal value
/// a rule reads is listed in [`CROSS_CHECKED`], so `bind` cannot route
/// around the rule.
fn check_rules(node: &Node, spec: &TileSpec) -> std::result::Result<(), String> {
    let props = &node.props;
    match spec.kind {
        Kind::Action => {
            let danger = props.get("style").and_then(Json::as_str) == Some("danger");
            if danger && confirms(node, "press") == Some(false) {
                return Err("a danger button's press action must set \"confirm\": true".into());
            }
        }
        Kind::Approval => {
            match confirms(node, "approve") {
                None => return Err("an approval needs an emit action on \"approve\"".into()),
                Some(false) => {
                    return Err("an approval's approve action must set \"confirm\": true".into())
                }
                Some(true) => {}
            }
            if confirms(node, "deny").is_none() {
                return Err("an approval needs an emit action on \"deny\"".into());
            }
        }
        Kind::Meter | Kind::ArcMeter => {
            let min = props.get("min").and_then(Json::as_f64).unwrap_or(0.0);
            let max = props.get("max").and_then(Json::as_f64).unwrap_or(100.0);
            if min >= max {
                return Err(format!(
                    "min ({}) must be below max ({})",
                    format_number(min),
                    format_number(max)
                ));
            }
        }
        Kind::Progress => {
            let indeterminate = props.get("indeterminate") == Some(&Json::Bool(true));
            if props.get("value").is_none() && !indeterminate && !node.is_bound("value") {
                return Err("progress needs a value from 0 to 1 or \"indeterminate\": true".into());
            }
        }
        Kind::Table => {
            if let Some(columns) = props.get("columns").and_then(Json::as_arr) {
                if columns.is_empty() {
                    return Err("a table needs at least one column".into());
                }
                let rows = props.get("rows").and_then(Json::as_arr).unwrap_or(&[]);
                for (index, row) in rows.iter().enumerate() {
                    let cells = row.as_arr().map_or(0, <[Json]>::len);
                    if cells != columns.len() {
                        return Err(format!(
                            "table row {index} has {cells} cells, the table has {} columns",
                            columns.len()
                        ));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// A geometry-free user interaction with one tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    /// Press: runs a `press` action; without one, flips a toggle.
    Press,
    /// Set a toggle to this state; runs its `change` action if it has one.
    Toggle(bool),
    /// Approve an `approval`: delivers its `approve` action.
    Approve,
    /// Deny an `approval`: delivers its `deny` action.
    Deny,
    /// Pick item `i` of a `chart` (bar, point or slice) or a `diagram` (box):
    /// runs its `select` action with `{"index", "label", "value"?}`.
    Select(usize),
}

fn emit(node: &Node, action: &Json, value: Option<Json>) -> Result<Activation> {
    let event = action
        .get("event")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("event"))?;
    Ok(Activation::Emit {
        node_id: node.id.clone(),
        event: event.to_owned(),
        confirm: action.get("confirm") == Some(&Json::Bool(true)),
        value,
    })
}

impl Document {
    /// Apply a user interaction to a tile.
    ///
    /// Returns [`Activation::Emit`] when the tile's action reports an event
    /// to the agent (the host asks the user first when `confirm` is set),
    /// [`Activation::Changed`] when only local state changed (a toggle
    /// without a `change` action), and [`Activation::None`] otherwise. Any
    /// local change is committed as a revision before this returns.
    pub fn interact(&mut self, node_id: &str, interaction: Interaction) -> Result<Activation> {
        let node = self
            .node(node_id)
            .cloned()
            .ok_or_else(|| Error::BadPatch(format!("no node with id {node_id:?}")))?;
        let kind = self.kind_of(&node);
        let not_applicable = |what: &str| {
            Error::Json(format!(
                "node {:?}: {what} does not apply to {:?}",
                node.id, node.type_id
            ))
        };
        match interaction {
            Interaction::Press => {
                if let Some(action) = action_for(&node, "press") {
                    return emit(&node, action, None);
                }
                if kind == Kind::Toggle {
                    let on = node
                        .props
                        .get("on")
                        .and_then(Json::as_bool)
                        .unwrap_or(false);
                    return self.interact(node_id, Interaction::Toggle(!on));
                }
                Ok(Activation::None)
            }
            Interaction::Toggle(on) => {
                if kind != Kind::Toggle {
                    return Err(not_applicable("toggle"));
                }
                let bound = node.is_bound("on");
                if !bound {
                    self.set_local_property(node_id, "on", Json::Bool(on))?;
                }
                match action_for(&node, "change") {
                    Some(action) => emit(&node, action, Some(Json::Bool(on))),
                    None if !bound => Ok(Activation::Changed),
                    None => Ok(Activation::None),
                }
            }
            Interaction::Approve | Interaction::Deny => {
                let event = if interaction == Interaction::Approve {
                    "approve"
                } else {
                    "deny"
                };
                let action = action_for(&node, event).ok_or_else(|| not_applicable(event))?;
                emit(&node, action, None)
            }
            Interaction::Select(index) => {
                if kind != Kind::Chart && kind != Kind::Diagram {
                    return Err(not_applicable("select"));
                }
                let Some(action) = action_for(&node, "select") else {
                    return Ok(Activation::None);
                };
                let names = node.props.get(if kind == Kind::Diagram {
                    "nodes"
                } else {
                    "labels"
                });
                let label = names
                    .and_then(Json::as_arr)
                    .and_then(|a| a.get(index))
                    .cloned();
                let value = node
                    .props
                    .get("series")
                    .and_then(Json::as_arr)
                    .and_then(|a| a.get(index))
                    .cloned();
                let mut v = vec![("index".to_string(), Json::Num(index as f64))];
                v.push(("label".to_string(), label.unwrap_or(Json::Null)));
                if let Some(value) = value {
                    v.push(("value".to_string(), value));
                }
                emit(&node, action, Some(Json::Obj(v)))
            }
        }
    }
}

/// The tile catalog as JSON, for agents: every component with its typed
/// props, events and rules, the action and patch operations, and the
/// limits. An MCP server can hand this out as a tool result.
pub fn catalog_json() -> String {
    let s = |v: &str| Json::Str(v.into());
    let strs = |v: &[&str]| Json::Arr(v.iter().map(|x| s(x)).collect());
    let obj = |fields: Vec<(&str, Json)>| {
        Json::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    };
    fn fields_json(fields: &[Field]) -> Json {
        Json::Arr(
            fields
                .iter()
                .map(|f| {
                    let mut out = vec![
                        ("name".to_string(), Json::Str(f.name.into())),
                        ("type".to_string(), Json::Str(f.ty.describe())),
                        ("required".to_string(), Json::Bool(f.required)),
                    ];
                    if let FieldType::Records { fields, .. } = f.ty {
                        out.push(("fields".to_string(), fields_json(fields)));
                    }
                    Json::Obj(out)
                })
                .collect(),
        )
    }
    let components = TILES
        .iter()
        .map(|t| {
            let mut fields = vec![
                ("type", s(t.type_id)),
                ("children", Json::Bool(t.children_allowed)),
                ("props", fields_json(t.fields)),
                ("events", strs(t.events)),
            ];
            if !t.notes.is_empty() {
                fields.push(("rules", s(t.notes)));
            }
            obj(fields)
        })
        .collect();
    let op = |name: &str, fields: &[&str], description: &str| {
        obj(vec![
            ("op", s(name)),
            ("fields", strs(fields)),
            ("description", s(description)),
        ])
    };
    let operations = Json::Arr(vec![
        op(
            "set_property",
            &["node_id", "path", "value"],
            "Set /props/<name>, /bind[/...], /actions or /emphasis; null clears.",
        ),
        op(
            "insert_node",
            &["parent_id", "node", "before?", "after?"],
            "Insert a node before or after a sibling id, or append.",
        ),
        op(
            "move_node",
            &["node_id", "parent_id", "before?", "after?"],
            "Move a node under a parent (not into its own subtree).",
        ),
        op(
            "remove_node",
            &["node_id"],
            "Remove a node and its subtree (not the root).",
        ),
        op(
            "replace_node",
            &["node_id", "node"],
            "Replace a node and its subtree.",
        ),
        op(
            "insert_child",
            &["parent_id", "index", "node"],
            "Insert a child at an index.",
        ),
        op(
            "remove_child",
            &["parent_id", "index"],
            "Remove the child at an index.",
        ),
    ]);
    let limits = Catalog::tiles().limits();
    let n = |v: usize| Json::Num(v as f64);
    let value = obj(vec![
        ("wui_version", s("1.0")),
        ("catalog", s("tiles")),
        (
            "document_fields",
            strs(&["version", "document_id", "revision", "root", "motion?"]),
        ),
        (
            "node_fields",
            strs(&["id", "type", "props?", "children?", "bind?", "actions?", "emphasis?"]),
        ),
        ("motion", strs(&["standard", "expressive", "calm"])),
        ("emphasis", strs(&["low", "normal", "high"])),
        ("components", Json::Arr(components)),
        (
            "actions",
            Json::Arr(vec![obj(vec![
                ("kind", s("emit")),
                ("fields", strs(&["event", "confirm?"])),
                (
                    "description",
                    s("Return an event to the agent. confirm: true makes the host ask the user first; destructive actions must set it."),
                ),
            ])]),
        ),
        ("operations", operations),
        (
            "limits",
            obj(vec![
                ("max_depth", n(limits.max_depth)),
                ("max_nodes", n(limits.max_nodes)),
                ("max_props", n(MAX_PROPS)),
                ("max_actions_per_node", n(MAX_ACTIONS)),
                ("max_name_bytes", n(MAX_NAME_BYTES)),
                ("max_text_bytes", n(MAX_TEXT_BYTES)),
                ("max_long_text_bytes", n(MAX_LONG_TEXT_BYTES)),
            ]),
        ),
    ]);
    let mut out = String::new();
    write_json(&value, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(root: &str) -> Result<Document> {
        Document::from_json_with(
            &format!(r#"{{"version":"1.0","document_id":"t","revision":1,"root":{root}}}"#),
            Catalog::tiles(),
        )
    }

    fn err(root: &str) -> String {
        doc(root).unwrap_err().to_string()
    }

    #[test]
    fn accepts_a_task_window() {
        let d = doc(r#"{"id":"root","type":"column","props":{"gap":"medium"},"children":[
            {"id":"title","type":"heading","props":{"text":"Fix the test"}},
            {"id":"state","type":"status","props":{"label":"Agent","state":"running"},"emphasis":"high"},
            {"id":"progress","type":"progress","props":{"label":"Plan","value":0.1}},
            {"id":"plan","type":"steps","props":{"steps":[{"label":"Reproduce","state":"running"}]}},
            {"id":"log","type":"log","props":{"lines":["$ cargo test"]}},
            {"id":"files","type":"kv","props":{"rows":[{"label":"read","value":7}]}},
            {"id":"t","type":"table","props":{"columns":["a","b"],"rows":[["1","2"]]}},
            {"id":"ok","type":"approval","props":{"title":"Apply?"},"actions":[
              {"on":"approve","action":{"kind":"emit","event":"apply","confirm":true}},
              {"on":"deny","action":{"kind":"emit","event":"skip"}}]}]}"#)
        .unwrap();
        assert_eq!(d.node("state").unwrap().emphasis, crate::Emphasis::High);
        let mut root = String::new();
        write_json(&d.root.to_json(), &mut root);
        assert_eq!(doc(&root).unwrap().root, d.root);
    }

    #[test]
    fn accepts_charts_gauges_and_diagrams() {
        doc(r#"{"id":"root","type":"column","children":[
            {"id":"b","type":"chart","props":{"kind":"bar","series":[1,2],"labels":["a","b"]}},
            {"id":"d","type":"chart","props":{"kind":"donut","series":[3,4]}},
            {"id":"g","type":"gauge","props":{"label":"cpu","value":40,"unit":"%"}},
            {"id":"f","type":"diagram","props":{"nodes":["a","b","c"],"direction":"down"}}]}"#)
        .unwrap();
        assert!(
            err(r#"{"id":"c","type":"chart","props":{"kind":"pie","series":[1]}}"#)
                .contains("kind")
        );
        let mut d = doc(
            r#"{"id":"b","type":"chart","props":{"kind":"bar","series":[5,7],"labels":["a","b"]},
            "actions":[{"on":"select","action":{"kind":"emit","event":"pick"}}]}"#,
        )
        .unwrap();
        match d.interact("b", Interaction::Select(1)).unwrap() {
            Activation::Emit { event, value, .. } => {
                assert_eq!(event, "pick");
                let v = value.unwrap();
                assert_eq!(v.get("label"), Some(&Json::Str("b".into())));
                assert_eq!(v.get("value"), Some(&Json::Num(7.0)));
            }
            other => panic!("{other:?}"),
        }
        assert!(err(
            r#"{"id":"g","type":"gauge","props":{"label":"x","value":1,"min":5,"max":5}}"#
        )
        .contains("below max"));
        assert!(
            err(r#"{"id":"f","type":"diagram","props":{"nodes":["a"],"direction":"up"}}"#)
                .contains("direction")
        );
    }

    #[test]
    fn rejects_unknown_and_mistyped_props() {
        assert!(
            err(r#"{"id":"a","type":"heading","props":{"text":"x","size":3}}"#)
                .contains("unknown prop \"size\"")
        );
        assert!(
            err(r#"{"id":"a","type":"status","props":{"label":"x","state":"stopped"}}"#)
                .contains("must be one of idle")
        );
        assert!(
            err(r#"{"id":"a","type":"progress","props":{"label":"x","value":2}}"#)
                .contains("from 0 to 1")
        );
        assert!(
            err(r#"{"id":"a","type":"steps","props":{"steps":[{"label":"x"}]}}"#)
                .contains("missing field \"state\"")
        );
        assert!(err(r#"{"id":"a b","type":"heading","props":{"text":"x"}}"#).contains("id must"));
        assert!(err(r#"{"id":"a","type":"watch_text","props":{}}"#).contains("watch_text"));
    }

    #[test]
    fn enforces_cross_prop_rules() {
        assert!(err(
            r#"{"id":"b","type":"button","props":{"label":"x","style":"danger"},
            "actions":[{"on":"press","action":{"kind":"emit","event":"stop"}}]}"#
        )
        .contains("confirm"));
        assert!(err(
            r#"{"id":"a","type":"approval","props":{"title":"x"},"actions":[
            {"on":"approve","action":{"kind":"emit","event":"y","confirm":true}}]}"#
        )
        .contains("deny"));
        assert!(err(
            r#"{"id":"m","type":"meter","props":{"label":"x","value":1,"min":5,"max":5}}"#
        )
        .contains("below max"));
        assert!(
            err(r#"{"id":"t","type":"table","props":{"columns":["a"],"rows":[["1","2"]]}}"#)
                .contains("2 cells")
        );
        assert!(err(r#"{"id":"b","type":"button","props":{"label":"x"},
            "actions":[{"on":"change","action":{"kind":"emit","event":"y"}}]}"#)
        .contains("accepts: press"));
        assert!(err(r#"{"id":"b","type":"button","props":{"label":"x"},
            "actions":[{"on":"press","action":{"kind":"toggle_local"}}]}"#)
        .contains("use emit"));
    }

    #[test]
    fn interactions_emit_events() {
        let mut d = doc(r#"{"id":"root","type":"column","children":[
            {"id":"live","type":"toggle","props":{"label":"Live","on":false},
             "actions":[{"on":"change","action":{"kind":"emit","event":"live"}}]},
            {"id":"ok","type":"approval","props":{"title":"Apply?"},"actions":[
              {"on":"approve","action":{"kind":"emit","event":"apply","confirm":true}},
              {"on":"deny","action":{"kind":"emit","event":"skip"}}]}]}"#)
        .unwrap();
        let a = d.interact("live", Interaction::Press).unwrap();
        assert_eq!(
            a,
            Activation::Emit {
                node_id: "live".into(),
                event: "live".into(),
                confirm: false,
                value: Some(Json::Bool(true)),
            }
        );
        assert_eq!(d.revision, 2);
        assert_eq!(
            d.node("live").unwrap().props.get("on"),
            Some(&Json::Bool(true))
        );
        assert!(matches!(
            d.interact("ok", Interaction::Approve).unwrap(),
            Activation::Emit { confirm: true, ref event, .. } if event == "apply"
        ));
        assert!(d.interact("ok", Interaction::Toggle(true)).is_err());
    }

    #[test]
    fn positional_patches_and_emphasis() {
        let mut d = doc(r#"{"id":"root","type":"column","children":[
            {"id":"a","type":"heading","props":{"text":"A"}},
            {"id":"b","type":"heading","props":{"text":"B"}}]}"#)
        .unwrap();
        d.apply_json(r#"{"document_id":"t","base_revision":1,"transaction_id":"x","operations":[
            {"op":"insert_node","parent_id":"root","after":"a","node":{"id":"c","type":"heading","props":{"text":"C"}}},
            {"op":"move_node","node_id":"b","parent_id":"root","before":"a"},
            {"op":"set_property","node_id":"c","path":"/emphasis","value":"high"}]}"#)
            .unwrap();
        let ids: Vec<&str> = d.root.children.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
        assert_eq!(d.node("c").unwrap().emphasis, crate::Emphasis::High);
        let bad = d.apply_json(
            r#"{"document_id":"t","base_revision":2,"transaction_id":"y","operations":[
            {"op":"move_node","node_id":"root","parent_id":"a"}]}"#,
        );
        assert!(bad.is_err());
        assert!(catalog_json().contains("\"approval\""));
    }
}
