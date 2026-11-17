//! The component catalog: which node types a document may use.
//!
//! The catalog is a closed registry. A node whose type is not registered
//! makes the document invalid; there is never a silent fallback.
//!
//! [`Catalog::standard`] is the built-in set. It has short generic names
//! (`header`, `value`, `slider`, `chart`, ...) and the original `watch_*`
//! names of the WUI v1 circular-display profile. Register your own
//! components with [`Catalog::with`]:
//!
//! ```
//! use weaver_genui::{Catalog, Component, Kind};
//!
//! let catalog = Catalog::standard()
//!     .with(Component::leaf("rating").requires(["stars"]))
//!     .with(Component::leaf("switch").kind(Kind::Toggle));
//! assert!(catalog.get("rating").is_some());
//! assert_eq!(catalog.kind_of("switch"), Kind::Toggle);
//! ```

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use crate::tiles::TileSpec;

/// What a component *is*, independent of its type name.
///
/// Validation and local interaction depend on the kind, so a custom
/// component registered with [`Component::kind`] behaves like the built-in
/// one: a component of kind [`Kind::Slider`] can be dragged, a
/// [`Kind::Toggle`] flips on press, and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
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
    Chart,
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
    Table,
    Input,
    Dialog,
    /// Long text with light Markdown formatting (agent tiles).
    Markdown,
    /// A unified diff (agent tiles).
    Diff,
    /// Label and value pairs (agent tiles).
    KeyValue,
    /// The last lines of a log (agent tiles).
    Log,
    /// Items with a done mark (agent tiles).
    Checklist,
    /// A plan of steps, each with a state (agent tiles).
    Steps,
    /// A request for the user's approval (agent tiles).
    Approval,
    /// Boxes joined by arrows (agent tiles).
    Diagram,
    /// A component with no built-in behaviour.
    Unknown,
}

impl Kind {
    /// Whether the kind arranges its children (and so takes part in layout
    /// as a container).
    pub fn is_container(self) -> bool {
        matches!(
            self,
            Kind::Column
                | Kind::Row
                | Kind::Page
                | Kind::Panel
                | Kind::List
                | Kind::ActionGroup
                | Kind::QuickActions
                | Kind::Dialog
        )
    }

    /// Whether the user can change the component's value locally.
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            Kind::Action
                | Kind::Tabs
                | Kind::Toggle
                | Kind::Choice
                | Kind::Stepper
                | Kind::Slider
                | Kind::Table
                | Kind::Input
                | Kind::Approval
        )
    }
}

/// One registered component type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    type_id: Cow<'static, str>,
    kind: Kind,
    children_allowed: bool,
    required_props: Vec<Cow<'static, str>>,
    legacy: bool,
    tile: Option<&'static TileSpec>,
}

impl Component {
    /// A component that may hold children.
    pub fn container(type_id: impl Into<Cow<'static, str>>) -> Self {
        Component {
            type_id: type_id.into(),
            kind: Kind::Unknown,
            children_allowed: true,
            required_props: Vec::new(),
            legacy: false,
            tile: None,
        }
    }

    /// A component that never holds children.
    pub fn leaf(type_id: impl Into<Cow<'static, str>>) -> Self {
        Component {
            children_allowed: false,
            ..Component::container(type_id)
        }
    }

    /// Give the component built-in behaviour (validation and interaction).
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// Props that every node of this type must supply.
    pub fn requires<I, S>(mut self, props: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<Cow<'static, str>>,
    {
        self.required_props
            .extend(props.into_iter().map(Into::into));
        self
    }

    /// Keep accepting the type in documents, but leave it out of
    /// [`Catalog::json_schema`] and [`Catalog::prompt`] so generators use
    /// the current name instead.
    pub fn legacy(mut self) -> Self {
        self.legacy = true;
        self
    }

    /// A strictly typed agent-tile component (see [`crate::tiles`]): its
    /// props are closed and type-checked, and its actions may only `emit`.
    pub fn tile(spec: &'static TileSpec) -> Self {
        let base = if spec.children_allowed {
            Component::container(spec.type_id)
        } else {
            Component::leaf(spec.type_id)
        };
        Component {
            tile: Some(spec),
            ..base
                .kind(spec.kind)
                .requires(spec.fields.iter().filter(|f| f.required).map(|f| f.name))
        }
    }

    /// The agent-tile schema, when the component is one.
    pub fn tile_spec(&self) -> Option<&'static TileSpec> {
        self.tile
    }

    /// The interaction events an action on this component may listen for.
    pub fn events(&self) -> &'static [&'static str] {
        match self.tile {
            Some(spec) => spec.events,
            None => &["press"],
        }
    }

    /// Whether the type is a legacy alias (see [`Component::legacy`]).
    pub fn is_legacy(&self) -> bool {
        self.legacy
    }

    /// The type name documents use.
    pub fn type_id(&self) -> &str {
        &self.type_id
    }

    /// The behaviour of the component.
    pub fn component_kind(&self) -> Kind {
        self.kind
    }

    /// Whether nodes of this type may have children.
    pub fn children_allowed(&self) -> bool {
        self.children_allowed
    }

    /// Props every node of this type must supply.
    pub fn required_props(&self) -> impl Iterator<Item = &str> {
        self.required_props.iter().map(|p| p.as_ref())
    }
}

/// Size budgets enforced on every document.
///
/// Budgets keep generated UI cheap to validate and render, and stop a
/// runaway generator from producing an unbounded tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The deepest a tree may nest. The root is depth 1.
    pub max_depth: usize,
    /// The most nodes one document may hold.
    pub max_nodes: usize,
}

impl Limits {
    /// Small screens such as a watch: 6 levels, 80 nodes.
    pub const COMPACT: Limits = Limits {
        max_depth: 6,
        max_nodes: 80,
    };
    /// Desktop and web screens: 16 levels, 2000 nodes.
    pub const DESKTOP: Limits = Limits {
        max_depth: 16,
        max_nodes: 2000,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::COMPACT
    }
}

/// A closed set of components plus the size budgets for documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    components: Vec<Component>,
    limits: Limits,
}

/// `(type id, kind, children allowed, required props)`.
type Entry = (&'static str, Kind, bool, &'static [&'static str]);

const STANDARD: &[Entry] = &[
    // Layout.
    ("column", Kind::Column, true, &[]),
    ("row", Kind::Row, true, &[]),
    ("text", Kind::Text, true, &[]),
    // Generic names.
    ("page", Kind::Page, true, &[]),
    ("header", Kind::Header, false, &["title"]),
    ("label", Kind::Text, false, &["content"]),
    ("value", Kind::Value, false, &["label"]),
    ("status", Kind::Status, false, &[]),
    ("divider", Kind::Divider, false, &[]),
    ("icon", Kind::Icon, false, &[]),
    ("panel", Kind::Panel, true, &[]),
    ("card", Kind::Panel, true, &[]),
    ("meter", Kind::Meter, true, &["label"]),
    ("sparkline", Kind::Sparkline, false, &[]),
    ("chart", Kind::Chart, false, &[]),
    ("arc_meter", Kind::ArcMeter, false, &[]),
    ("progress", Kind::Progress, false, &[]),
    ("code", Kind::CodePreview, false, &[]),
    ("terminal", Kind::Terminal, true, &[]),
    ("button", Kind::Action, false, &["label"]),
    ("button_group", Kind::ActionGroup, true, &[]),
    ("list", Kind::List, true, &[]),
    ("item", Kind::RowItem, true, &["title"]),
    ("tabs", Kind::Tabs, true, &[]),
    ("toggle", Kind::Toggle, true, &[]),
    ("choice", Kind::Choice, true, &[]),
    ("stepper", Kind::Stepper, true, &[]),
    ("slider", Kind::Slider, true, &[]),
    ("quick_actions", Kind::QuickActions, true, &[]),
    ("toast", Kind::Toast, false, &[]),
    ("loading", Kind::Loading, false, &[]),
    ("empty", Kind::Empty, false, &[]),
    ("error", Kind::Error, false, &[]),
    ("badge", Kind::SourceBadge, false, &[]),
    ("table", Kind::Table, false, &["columns"]),
    ("input", Kind::Input, false, &["label"]),
    ("dialog", Kind::Dialog, true, &["title"]),
    // WUI v1 circular-display profile.
    ("watch_page", Kind::Page, true, &[]),
    ("watch_header", Kind::Header, false, &["title"]),
    ("watch_text", Kind::Text, false, &["content"]),
    ("watch_value", Kind::Value, false, &["label"]),
    ("watch_status", Kind::Status, false, &[]),
    ("watch_divider", Kind::Divider, false, &[]),
    ("watch_icon", Kind::Icon, false, &[]),
    ("watch_panel", Kind::Panel, true, &[]),
    ("watch_meter", Kind::Meter, true, &["label"]),
    ("watch_sparkline", Kind::Sparkline, false, &[]),
    ("watch_arc_meter", Kind::ArcMeter, false, &[]),
    ("watch_progress", Kind::Progress, false, &[]),
    ("watch_code_preview", Kind::CodePreview, false, &[]),
    ("watch_terminal", Kind::Terminal, true, &[]),
    ("watch_action", Kind::Action, false, &["label"]),
    ("watch_action_group", Kind::ActionGroup, true, &[]),
    ("watch_list", Kind::List, true, &[]),
    ("watch_row", Kind::RowItem, true, &["title"]),
    ("watch_tabs", Kind::Tabs, true, &[]),
    ("watch_toggle", Kind::Toggle, true, &[]),
    ("watch_choice", Kind::Choice, true, &[]),
    ("watch_stepper", Kind::Stepper, true, &[]),
    ("watch_slider", Kind::Slider, true, &[]),
    ("watch_quick_actions", Kind::QuickActions, true, &[]),
    ("watch_pin_control", Kind::PinControl, true, &[]),
    ("watch_toast", Kind::Toast, false, &[]),
    ("watch_loading", Kind::Loading, false, &[]),
    ("watch_empty", Kind::Empty, false, &[]),
    ("watch_error", Kind::Error, false, &[]),
    ("watch_source_badge", Kind::SourceBadge, false, &[]),
];

impl Catalog {
    /// A catalog with no components and compact limits.
    pub fn empty() -> Self {
        Catalog {
            components: Vec::new(),
            limits: Limits::default(),
        }
    }

    /// The built-in components with compact (watch-sized) limits.
    pub fn standard() -> Self {
        let components = STANDARD
            .iter()
            .map(|&(type_id, kind, children, required)| {
                let base = if children {
                    Component::container(type_id)
                } else {
                    Component::leaf(type_id)
                };
                let component = base.kind(kind).requires(required.iter().copied());
                if type_id.starts_with("watch_") {
                    component.legacy()
                } else {
                    component
                }
            })
            .collect();
        Catalog {
            components,
            limits: Limits::COMPACT,
        }
    }

    /// The built-in components with desktop-sized limits.
    pub fn desktop() -> Self {
        Catalog::standard().with_limits(Limits::DESKTOP)
    }

    /// The agent-tile components ([`crate::tiles::TILES`]) with compact
    /// limits: a closed, strictly typed set for windows an agent drives.
    pub fn tiles() -> Self {
        Catalog {
            components: crate::tiles::TILES.iter().map(Component::tile).collect(),
            limits: Limits::COMPACT,
        }
    }

    /// Register a component. A component with the same type id is replaced.
    pub fn with(mut self, component: Component) -> Self {
        self.register(component);
        self
    }

    /// Register a component in place. A component with the same type id is
    /// replaced.
    pub fn register(&mut self, component: Component) {
        match self
            .components
            .iter_mut()
            .find(|c| c.type_id == component.type_id)
        {
            Some(slot) => *slot = component,
            None => self.components.push(component),
        }
    }

    /// Replace the size budgets.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The size budgets.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// The registration for `type_id`, if there is one.
    pub fn get(&self, type_id: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.type_id == type_id)
    }

    /// The kind of `type_id`, or [`Kind::Unknown`] if it is not registered.
    pub fn kind_of(&self, type_id: &str) -> Kind {
        self.get(type_id).map_or(Kind::Unknown, |c| c.kind)
    }

    /// Every registered component.
    pub fn components(&self) -> impl Iterator<Item = &Component> {
        self.components.iter()
    }

    pub(crate) fn shared_standard() -> Arc<Catalog> {
        static STANDARD_CATALOG: OnceLock<Arc<Catalog>> = OnceLock::new();
        STANDARD_CATALOG
            .get_or_init(|| Arc::new(Catalog::standard()))
            .clone()
    }
}

impl Default for Catalog {
    fn default() -> Self {
        Catalog::standard()
    }
}

/// The kind of a built-in type id, or [`Kind::Unknown`].
pub fn kind_of(type_id: &str) -> Kind {
    Catalog::shared_standard().kind_of(type_id)
}
