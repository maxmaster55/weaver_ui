//! Describe a catalog to a generator: a JSON Schema and a prompt guide.
//!
//! A model writes better documents when it is told exactly what is allowed.
//! [`Catalog::json_schema`] gives a JSON Schema (draft 2020-12) for whole
//! documents, ready for structured-output APIs, and [`Catalog::prompt`] gives
//! a short plain-text guide to put in a system prompt. Both come from the
//! same catalog, so a custom component shows up in both.
//!
//! ```
//! use weaver_genui::Catalog;
//!
//! let catalog = Catalog::standard();
//! let schema = catalog.json_schema();
//! assert_eq!(schema.get("title").and_then(|t| t.as_str()), Some("weaver-genui document"));
//! assert!(catalog.prompt().contains("- header (leaf): title*"));
//! ```
//!
//! The schema checks shape: types, required props, which nodes take
//! children, and action bodies. [`Document::validate`](crate::Document::validate)
//! still has the final say on ids, depth and size limits.

use std::fmt::Write as _;

use crate::{Catalog, Component, Json, Kind};

/// The JSON type a prop takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropType {
    /// A string.
    Text,
    /// A finite number.
    Number,
    /// `true` or `false`.
    Bool,
    /// An array of numbers.
    Numbers,
    /// An array of strings.
    Texts,
    /// An array of rows, each an array of string, number, boolean or null
    /// cells.
    Rows,
    /// One of a fixed set of strings.
    OneOf(&'static [&'static str]),
}

/// One documented prop of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropSpec {
    /// The prop name.
    pub name: &'static str,
    /// Its JSON type.
    pub ty: PropType,
    /// What it does, in a few words.
    pub doc: &'static str,
}

/// A `PropSpec` literal (a macro so slices of them promote to statics).
macro_rules! p {
    ($name:expr, $ty:expr, $doc:expr $(,)?) => {
        PropSpec {
            name: $name,
            ty: $ty,
            doc: $doc,
        }
    };
}

use PropType::{Bool, Number, Numbers, OneOf, Rows, Text, Texts};

const TONES: &[&str] = &["good", "warn", "bad", "neutral"];

/// Layout props any node may carry.
pub const LAYOUT_PROPS: &[PropSpec] = &[
    p!("width", Number, "fixed width in px"),
    p!("height", Number, "fixed height in px"),
    p!(
        "grow",
        Number,
        "share of spare space along the parent's axis"
    ),
    p!("gap", Number, "space between children, 0..4096"),
    p!("padding", Number, "inner space, 0..4096"),
    p!(
        "align",
        OneOf(&["start", "center", "end", "stretch"]),
        "cross-axis alignment"
    ),
    p!(
        "justify",
        OneOf(&[
            "start",
            "center",
            "end",
            "space_between",
            "space_around",
            "space_evenly"
        ]),
        "main-axis alignment",
    ),
    p!(
        "columns",
        Number,
        "lay children out as a grid with this many columns"
    ),
    p!("span", Number, "grid columns this node covers"),
];

/// A one-line description of what a kind is for.
pub fn describe(kind: Kind) -> &'static str {
    match kind {
        Kind::Page => "the root of a screen; stacks its children",
        Kind::Column => "stacks children vertically",
        Kind::Row => "places children side by side",
        Kind::Panel => "a card that groups related content",
        Kind::List => "a vertical list, usually of items",
        Kind::ActionGroup | Kind::QuickActions => "a row of buttons",
        Kind::Header => "a page or section title",
        Kind::Text => "a paragraph of text",
        Kind::Value => "a labelled number, optionally with a trend",
        Kind::Status | Kind::SourceBadge => "a small coloured status chip",
        Kind::Divider => "a horizontal rule",
        Kind::Icon => "a single icon",
        Kind::Meter | Kind::Progress => "a labelled horizontal bar",
        Kind::ArcMeter => "a circular gauge",
        Kind::Sparkline => "a tiny line chart without axes",
        Kind::Chart => "a line, area, bar or donut chart",
        Kind::CodePreview => "monospaced code",
        Kind::Terminal => "monospaced terminal output",
        Kind::Action => "a button; pressing it runs an action",
        Kind::RowItem => "a list row with a title and subtitle",
        Kind::Tabs => "a tab strip; the user picks one",
        Kind::Toggle => "an on/off switch the user can flip",
        Kind::Choice => "a set of options; the user picks one",
        Kind::Stepper => "a number the user steps up and down",
        Kind::Slider => "a number the user drags between min and max",
        Kind::Toast => "a short notification",
        Kind::Loading => "a loading placeholder",
        Kind::Empty => "an empty-state message",
        Kind::Error => "an error message",
        Kind::PinControl => "a PIN entry pad",
        Kind::Table => "rows of data under column headers; the user can sort by a column",
        Kind::Input => "a one-line text field; Enter runs its press action with args.value",
        Kind::Dialog => "a modal window over the page, hidden until a button opens it",
        Kind::Markdown => "long text with light Markdown formatting",
        Kind::Diff => "a unified diff",
        Kind::KeyValue => "label and value pairs",
        Kind::Log => "the last lines of a log",
        Kind::Checklist => "items with a done mark",
        Kind::Steps => "a plan of steps, each with a state",
        Kind::Approval => "a request for the user's approval",
        Kind::Diagram => "boxes joined by arrows",
        Kind::Unknown => "a custom component",
    }
}

/// The props a kind understands, beyond [`LAYOUT_PROPS`].
pub fn props_of(kind: Kind) -> &'static [PropSpec] {
    const RANGE: [PropSpec; 3] = [
        p!("min", Number, "lowest value, default 0"),
        p!("max", Number, "highest value, default 100"),
        p!("unit", Text, "suffix such as % or ms"),
    ];
    match kind {
        Kind::Header => &[
            p!("title", Text, "the heading"),
            p!("subtitle", Text, "a line under the heading"),
            p!("icon", Text, "icon name"),
            p!("status_label", Text, "a chip at the right"),
            p!("tone", OneOf(TONES), "colour of the chip"),
        ],
        Kind::Panel => &[p!("title", Text, "a heading inside the card")],
        Kind::Dialog => &[
            p!("title", Text, "the dialog's heading"),
            p!("open", Bool, "shown now (usually false; a button opens it)"),
        ],
        Kind::Text => &[p!("content", Text, "the text")],
        Kind::Value => &[
            p!("label", Text, "what the number is"),
            p!("value", Number, "the number"),
            p!("unit", Text, "suffix such as % or ms"),
            p!("decimals", Number, "decimal places to show"),
            p!("trend", Text, "a short change note such as +4%"),
            p!("icon", Text, "icon name"),
        ],
        Kind::Status | Kind::SourceBadge => &[
            p!("label", Text, "chip text"),
            p!("tone", OneOf(TONES), "chip colour"),
        ],
        Kind::Icon => &[
            p!("name", Text, "icon name"),
            p!("color", Text, "CSS colour"),
            p!("size", Number, "size in px, default 24"),
        ],
        Kind::Meter | Kind::Progress | Kind::ArcMeter => {
            const P: [PropSpec; 5] = [
                p!("label", Text, "what is measured"),
                p!("value", Number, "the current value"),
                RANGE[0],
                RANGE[1],
                RANGE[2],
            ];
            &P
        }
        Kind::Sparkline => &[p!("series", Numbers, "up to 128 numbers")],
        Kind::Chart => &[
            p!("title", Text, "chart heading"),
            p!(
                "chart",
                OneOf(&["line", "area", "bar", "donut"]),
                "chart type"
            ),
            p!("series", Numbers, "up to 128 numbers"),
            p!("labels", Texts, "x labels, or slice names for donut"),
            p!("series_name", Text, "legend name"),
            p!("min", Number, "fixed bottom of the y axis"),
            p!("max", Number, "fixed top of the y axis"),
        ],
        Kind::CodePreview | Kind::Terminal => &[p!("content", Text, "the code or output")],
        Kind::Action => &[
            p!("label", Text, "button text"),
            p!("icon", Text, "icon name"),
            p!(
                "variant",
                OneOf(&["primary", "secondary", "danger"]),
                "button style"
            ),
            p!(
                "confirm",
                Text,
                "ask first: press once to show this, again to run"
            ),
        ],
        Kind::RowItem => &[
            p!("title", Text, "row title"),
            p!("subtitle", Text, "second line"),
            p!("icon", Text, "icon name"),
        ],
        Kind::Tabs => &[
            p!("tabs", Texts, "tab names"),
            p!("selected", Text, "the selected tab"),
        ],
        Kind::Choice => &[
            p!("items", Texts, "option names"),
            p!("selected", Text, "the selected option"),
        ],
        Kind::Toggle => &[
            p!("label", Text, "what it switches"),
            p!("on", Bool, "whether it is on"),
        ],
        Kind::Slider | Kind::Stepper => {
            const P: [PropSpec; 5] = [
                p!("label", Text, "what it sets"),
                p!("value", Number, "the current value"),
                RANGE[0],
                RANGE[1],
                RANGE[2],
            ];
            &P
        }
        Kind::Toast | Kind::Loading | Kind::Empty | Kind::Error => {
            &[p!("message", Text, "the message")]
        }
        Kind::Input => &[
            p!("label", Text, "what to type"),
            p!("value", Text, "the text"),
            p!("placeholder", Text, "shown while empty"),
            p!(
                "max_length",
                Number,
                "most characters, default 200, at most 1000"
            ),
            p!("secret", Bool, "show dots instead of the text"),
        ],
        Kind::Table => &[
            p!("columns", Texts, "header names, at most 16"),
            p!("rows", Rows, "one array of cells per row, at most 200"),
            p!("sort_by", Text, "the column to sort by"),
            p!("sort_desc", Bool, "sort descending"),
            p!("align", Texts, "left or right per column"),
            p!("empty", Text, "shown when there are no rows"),
        ],
        _ => &[],
    }
}

fn type_schema(ty: PropType) -> Json {
    match ty {
        Text => Json::object().with("type", "string"),
        Number => Json::object().with("type", "number"),
        Bool => Json::object().with("type", "boolean"),
        Numbers => Json::object()
            .with("type", "array")
            .with("maxItems", crate::MAX_LITERAL_SERIES)
            .with("items", Json::object().with("type", "number")),
        Texts => Json::object()
            .with("type", "array")
            .with("items", Json::object().with("type", "string")),
        OneOf(values) => Json::object().with("enum", strings(values.iter().copied())),
        Rows => Json::object()
            .with("type", "array")
            .with("maxItems", crate::table::MAX_ROWS)
            .with(
                "items",
                Json::object()
                    .with("type", "array")
                    .with("maxItems", crate::table::MAX_COLUMNS)
                    .with(
                        "items",
                        Json::object()
                            .with("type", strings(["string", "number", "boolean", "null"])),
                    ),
            ),
    }
}

fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Json {
    Json::Arr(items.into_iter().map(Json::from).collect())
}

fn reference(name: &str) -> Json {
    Json::object().with("$ref", format!("#/$defs/{name}"))
}

/// The props object schema for one component.
fn props_schema(component: &Component) -> Json {
    let mut properties = Json::object();
    for spec in props_of(component.component_kind())
        .iter()
        .chain(LAYOUT_PROPS)
    {
        let mut schema = type_schema(spec.ty);
        schema.insert("description", spec.doc);
        properties.insert(spec.name, schema);
    }
    // Required props that the kind does not document are still strings
    // (custom components name their own).
    for name in component.required_props() {
        if properties.get(name).is_none() {
            properties.insert(name, Json::object());
        }
    }
    Json::object()
        .with("type", "object")
        .with("properties", properties)
}

/// The schema for one node of `component`'s type.
fn node_schema(component: &Component) -> Json {
    let kind = component.component_kind();
    let mut properties = Json::object()
        .with("id", reference("id"))
        .with("type", Json::object().with("const", component.type_id()))
        .with("props", props_schema(component))
        .with("bind", reference("bind"))
        .with("actions", reference("actions"));
    if component.children_allowed() {
        properties.insert(
            "children",
            Json::object()
                .with("type", "array")
                .with("items", reference("node")),
        );
    }
    let mut schema = Json::object()
        .with("type", "object")
        .with("description", describe(kind))
        .with("required", strings(["id", "type"]))
        .with("properties", properties)
        .with("additionalProperties", false);
    // A required prop may be given literally or bound to a live source.
    let required: Vec<Json> = component
        .required_props()
        .map(|name| {
            let has = |field: &str| {
                Json::object()
                    .with(
                        "properties",
                        Json::object()
                            .with(field, Json::object().with("required", strings([name]))),
                    )
                    .with("required", strings([field]))
            };
            Json::object().with("anyOf", Json::Arr(vec![has("props"), has("bind")]))
        })
        .collect();
    if !required.is_empty() {
        schema.insert("allOf", Json::Arr(required));
    }
    schema
}

/// What a state name looks like.
const NAME_PATTERN: &str = "^[A-Za-z_][A-Za-z0-9_]*$";

fn action_schema() -> Json {
    let kind = |name: &str, props: Json, required: &[&str]| {
        Json::object()
            .with("type", "object")
            .with(
                "properties",
                props.with("kind", Json::object().with("const", name)),
            )
            .with("required", strings(required.iter().copied()))
            .with("additionalProperties", false)
    };
    let command = kind(
        "invoke_registered_command",
        Json::object()
            .with(
                "command_id",
                Json::object()
                    .with("type", "string")
                    .with("minLength", 1)
                    .with("maxLength", 128)
                    .with("description", "a command the host has registered"),
            )
            .with("args", Json::object().with("type", "object")),
        &["kind", "command_id"],
    );
    let toggle = kind("toggle_local", Json::object(), &["kind"]);
    let set = kind(
        "set_local_property",
        Json::object()
            .with(
                "property",
                Json::object().with("enum", strings(["value", "on", "selected"])),
            )
            .with("value", Json::object()),
        &["kind", "property", "value"],
    );
    let open = kind(
        "open_dialog",
        Json::object().with(
            "target",
            Json::object()
                .with("type", "string")
                .with("description", "the id of a dialog"),
        ),
        &["kind", "target"],
    );
    let close = kind(
        "close_dialog",
        Json::object().with("target", Json::object().with("type", "string")),
        &["kind"],
    );
    let changes = Json::object()
        .with("type", "object")
        .with(
            "description",
            "state name to a formula (text) or a literal value",
        )
        .with(
            "propertyNames",
            Json::object().with("pattern", NAME_PATTERN),
        );
    let update = kind(
        "update",
        Json::object()
            .with(
                "if",
                Json::object()
                    .with("type", "string")
                    .with("description", "a formula; when false, \"else\" applies"),
            )
            .with("set", changes.clone())
            .with("else", changes),
        &["kind"],
    );
    Json::object().with("type", "array").with(
        "items",
        Json::object()
            .with("type", "object")
            .with(
                "properties",
                Json::object()
                    .with("on", Json::object().with("const", "press"))
                    .with(
                        "action",
                        Json::object().with(
                            "oneOf",
                            Json::Arr(vec![command, toggle, set, open, close, update]),
                        ),
                    ),
            )
            .with("required", strings(["on", "action"]))
            .with("additionalProperties", false),
    )
}

/// How to write interactive documents, for [`Catalog::prompt`].
const INTERACTIVE_GUIDE: &str = "
Interactive documents (lessons, simulations, quizzes): give the document \"state\": {name: value} \
and \"motion\": \"expressive\". Bind any prop to a formula with a leading = : \
\"bind\": {\"title\": \"='Count: ' + count\"}. Formulas use + - * / % ^, < <= > >= == !=, \
&& || !, c ? a : b, xs[i], 'text', [lists], pi, and functions abs min max clamp round floor \
ceil sqrt pow sin cos tan exp ln lerp len range map filter count sum avg first last push pop \
shift slice sort contains join fixed str num upper lower, with arrow functions: \
map(range(60), i => amp * sin(i / 6)). Bind \"visible\" to hide a node and \"emphasis\" \
(low|normal|high) to highlight one. A control bound to a bare name (\"value\": \"=amp\") \
reads and writes that state. Buttons change state with an update action; every formula in \
\"set\" reads the state from before the press. \"timers\": [{\"every\": ms, \"if\": formula, \
\"set\": {...}}] animate over time. Give charts \"min\"/\"max\" so changes stay visible.
";

impl Catalog {
    /// Components a generator should use: everything except the legacy
    /// `watch_*` aliases, which documents may still contain.
    fn public_components(&self) -> impl Iterator<Item = &Component> {
        self.components().filter(|c| !c.is_legacy())
    }

    /// A JSON Schema (draft 2020-12) for documents built from this catalog.
    ///
    /// Hand it to a structured-output API so a model can only produce
    /// documents of the right shape. Serialise it with `to_string()`.
    pub fn json_schema(&self) -> Json {
        let limits = self.limits();
        let nodes: Vec<Json> = self.public_components().map(node_schema).collect();
        let defs = Json::object()
            .with(
                "id",
                Json::object()
                    .with("type", "string")
                    .with("minLength", 1)
                    .with("description", "unique within the document"),
            )
            .with(
                "bind",
                Json::object()
                    .with("type", "object")
                    .with(
                        "description",
                        "prop name to a live source the host registered, or to \"=formula\" over the document state",
                    )
                    .with(
                        "additionalProperties",
                        Json::object().with("type", "string"),
                    ),
            )
            .with("actions", action_schema())
            .with("node", Json::object().with("oneOf", Json::Arr(nodes)));
        Json::object()
            .with("$schema", "https://json-schema.org/draft/2020-12/schema")
            .with("title", "weaver-genui document")
            .with(
                "description",
                format!(
                    "A UI document. Trees may nest {} deep and hold {} nodes.",
                    limits.max_depth, limits.max_nodes
                ),
            )
            .with("type", "object")
            .with(
                "properties",
                Json::object()
                    .with("version", Json::object().with("const", "1.0"))
                    .with(
                        "document_id",
                        Json::object().with("type", "string").with("minLength", 1),
                    )
                    .with(
                        "revision",
                        Json::object().with("type", "integer").with("minimum", 1),
                    )
                    .with(
                        "motion",
                        Json::object().with("enum", strings(["standard", "expressive", "calm"])),
                    )
                    .with(
                        "state",
                        Json::object()
                            .with("type", "object")
                            .with(
                                "description",
                                "named values that formulas read and update actions change",
                            )
                            .with(
                                "propertyNames",
                                Json::object().with("pattern", NAME_PATTERN),
                            )
                            .with("maxProperties", crate::logic::MAX_STATE),
                    )
                    .with(
                        "timers",
                        Json::object()
                            .with("type", "array")
                            .with("maxItems", crate::logic::MAX_TIMERS)
                            .with(
                                "items",
                                Json::object()
                                    .with("type", "object")
                                    .with(
                                        "properties",
                                        Json::object()
                                            .with(
                                                "every",
                                                Json::object()
                                                    .with("type", "number")
                                                    .with("minimum", 16)
                                                    .with("description", "period in ms"),
                                            )
                                            .with("if", Json::object().with("type", "string"))
                                            .with("set", Json::object().with("type", "object"))
                                            .with("else", Json::object().with("type", "object")),
                                    )
                                    .with("required", strings(["every"]))
                                    .with("additionalProperties", false),
                            ),
                    )
                    .with("root", reference("node")),
            )
            .with(
                "required",
                strings(["version", "document_id", "revision", "root"]),
            )
            .with("additionalProperties", false)
            .with("$defs", defs)
    }

    /// A short plain-text guide to this catalog, for a model's system prompt.
    ///
    /// Each component gets one line: its name, whether it takes children,
    /// its props (`*` marks required ones) and what it is for.
    pub fn prompt(&self) -> String {
        let limits = self.limits();
        let mut out = String::from(
            "Write a weaver-genui document as JSON:\n\
             {\"version\": \"1.0\", \"document_id\": \"...\", \"revision\": 1, \"root\": NODE}\n\
             NODE = {\"id\": unique string, \"type\": a component below, \"props\": {...}, \
             \"children\": [NODE...] (containers only), \"bind\": {prop: source}, \
             \"actions\": [{\"on\": \"press\", \"action\": ACTION}]}\n\
             ACTION = {\"kind\": \"invoke_registered_command\", \"command_id\": \"...\"} \
             | {\"kind\": \"toggle_local\"} \
             | {\"kind\": \"set_local_property\", \"property\": \"value\", \"value\": ...} \
             | {\"kind\": \"open_dialog\", \"target\": \"dialog id\"} \
             | {\"kind\": \"close_dialog\"} \
             | {\"kind\": \"update\", \"if\": formula, \"set\": {name: formula}, \"else\": {name: formula}}\n",
        );
        let _ = writeln!(
            out,
            "Nest at most {} levels and use at most {} nodes.\n\nComponents:",
            limits.max_depth, limits.max_nodes
        );
        for component in self.public_components() {
            let kind = component.component_kind();
            let required: Vec<&str> = component.required_props().collect();
            let mut props: Vec<String> = props_of(kind)
                .iter()
                .map(|spec| {
                    let star = if required.contains(&spec.name) {
                        "*"
                    } else {
                        ""
                    };
                    match spec.ty {
                        OneOf(values) => format!("{}{star} ({})", spec.name, values.join("|")),
                        _ => format!("{}{star}", spec.name),
                    }
                })
                .collect();
            for name in &required {
                if !props_of(kind).iter().any(|spec| spec.name == *name) {
                    props.push(format!("{name}*"));
                }
            }
            let shape = if component.children_allowed() {
                "container"
            } else {
                "leaf"
            };
            let props = if props.is_empty() {
                String::new()
            } else {
                format!(": {}", props.join(", "))
            };
            let _ = writeln!(
                out,
                "- {} ({shape}){props}. {}",
                component.type_id(),
                describe(kind)
            );
        }
        out.push_str(
            "\nAny node may also set layout props: width, height, grow, gap, padding, \
             align, justify, columns, span.\n",
        );
        out.push_str(INTERACTIVE_GUIDE);
        out
    }
}
