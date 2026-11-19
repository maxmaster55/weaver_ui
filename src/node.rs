//! Nodes: the building blocks of a document tree.

use crate::Json;

/// How strongly a node asks for attention. Generators choose intent; the
/// renderer chooses colour, weight and motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Emphasis {
    /// Recedes: secondary detail.
    Low,
    /// The default.
    #[default]
    Normal,
    /// Draws the eye: the thing the user should look at now.
    High,
}

impl Emphasis {
    /// Every emphasis, lowest first.
    pub const ALL: [Emphasis; 3] = [Emphasis::Low, Emphasis::Normal, Emphasis::High];

    /// The name a document uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Emphasis::Low => "low",
            Emphasis::Normal => "normal",
            Emphasis::High => "high",
        }
    }

    /// The emphasis with this document name.
    pub fn parse(name: &str) -> Option<Emphasis> {
        Emphasis::ALL.into_iter().find(|e| e.as_str() == name)
    }
}

/// One node of a document tree.
///
/// A node has a stable `id` that survives patches, a component `type_id`
/// from the [`Catalog`](crate::Catalog), literal `props`, optional
/// `bind`ings to reactive sources, optional `actions`, and children.
///
/// Build nodes with the chainable methods:
///
/// ```
/// use weaver_genui::Node;
///
/// let card = Node::new("cpu", "card")
///     .child(Node::new("cpu-title", "header").prop("title", "CPU"))
///     .child(
///         Node::new("cpu-load", "value")
///             .prop("label", "Load")
///             .bind("value", "host.cpu"),
///     );
/// assert_eq!(card.children.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The stable id of this node. Ids survive patches.
    pub id: String,
    /// The registered component type.
    pub type_id: String,
    /// The component props, always a JSON object.
    pub props: Json,
    /// The children of this node.
    pub children: Vec<Node>,
    /// Bindings from a prop name to a reactive source id.
    pub bind: Option<Json>,
    /// Explicit event descriptors (see [`Action`](crate::Action)).
    pub actions: Option<Json>,
    /// How strongly the node asks for attention (`"emphasis"`).
    pub emphasis: Emphasis,
}

impl Node {
    /// A node with no props or children.
    pub fn new(id: impl Into<String>, type_id: impl Into<String>) -> Self {
        Node {
            id: id.into(),
            type_id: type_id.into(),
            props: Json::object(),
            children: Vec::new(),
            bind: None,
            actions: None,
            emphasis: Emphasis::Normal,
        }
    }

    /// Set how strongly the node asks for attention.
    pub fn emphasis(mut self, emphasis: Emphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    /// Set a literal prop.
    pub fn prop(mut self, key: impl Into<String>, value: impl Into<Json>) -> Self {
        self.props.insert(key, value);
        self
    }

    /// Bind a prop to a reactive source: the renderer reads `prop` from the
    /// source `source_id` instead of the literal props. A source that starts
    /// with `=` is a formula over the document's state instead (see
    /// [`logic`](crate::logic)): `.bind("title", "='Count: ' + count")`.
    pub fn bind(mut self, prop: impl Into<String>, source_id: impl Into<String>) -> Self {
        self.bind
            .get_or_insert_with(Json::object)
            .insert(prop, source_id.into());
        self
    }

    /// Run `action` when the node is pressed: an [`Action`](crate::Action),
    /// or a [`Rule`](crate::Rule) that changes the document's state.
    pub fn on_press(mut self, action: impl Into<crate::Action>) -> Self {
        let item = Json::object()
            .with("on", "press")
            .with("action", action.into().to_json());
        match self.actions.get_or_insert_with(|| Json::Arr(Vec::new())) {
            Json::Arr(items) => items.push(item),
            other => *other = Json::Arr(vec![item]),
        }
        self
    }

    /// Append a child.
    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    /// Append several children.
    pub fn children(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(children);
        self
    }

    /// The literal prop `key`, if it is set.
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.props.get(key)
    }

    /// The literal prop `key` as a string.
    pub fn str_prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).and_then(Json::as_str)
    }

    /// The literal prop `key` as a number.
    pub fn num_prop(&self, key: &str) -> Option<f64> {
        self.props.get(key).and_then(Json::as_f64)
    }

    /// The source id bound to `prop`, if any.
    pub fn binding(&self, prop: &str) -> Option<&str> {
        self.bind.as_ref()?.get(prop)?.as_str()
    }

    /// Whether `prop` is bound to a source.
    pub fn is_bound(&self, prop: &str) -> bool {
        self.bind.as_ref().is_some_and(|b| b.get(prop).is_some())
    }

    /// This node and every descendant, depth first.
    pub fn walk(&self) -> impl Iterator<Item = &Node> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            let node = stack.pop()?;
            stack.extend(node.children.iter().rev());
            Some(node)
        })
    }

    /// The descendant (or this node) with `id`.
    pub fn find(&self, id: &str) -> Option<&Node> {
        self.walk().find(|n| n.id == id)
    }

    /// The descendant (or this node) with `id`, mutably.
    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter_mut().find_map(|c| c.find_mut(id))
    }

    /// The node as a JSON value, in the WUI document format.
    pub fn to_json(&self) -> Json {
        let mut fields = vec![
            ("id".into(), Json::Str(self.id.clone())),
            ("type".into(), Json::Str(self.type_id.clone())),
            ("props".into(), self.props.clone()),
        ];
        if !self.children.is_empty() {
            fields.push((
                "children".into(),
                Json::Arr(self.children.iter().map(Node::to_json).collect()),
            ));
        }
        if let Some(bind) = &self.bind {
            fields.push(("bind".into(), bind.clone()));
        }
        if let Some(actions) = &self.actions {
            fields.push(("actions".into(), actions.clone()));
        }
        if self.emphasis != Emphasis::Normal {
            fields.push(("emphasis".into(), Json::Str(self.emphasis.as_str().into())));
        }
        Json::Obj(fields)
    }
}

/// Whether `prop` of `node` is bound to a source.
pub fn has_binding(node: &Node, prop: &str) -> bool {
    node.is_bound(prop)
}
