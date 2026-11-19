//! Documents: a versioned, validated tree of nodes.

use std::fmt;
use std::sync::Arc;

use crate::json::{parse_json, write_json};
use crate::logic::Timer;
use crate::{Catalog, Emphasis, Error, Json, Kind, Node, Op, Patch, Result};

/// How deep the *reader* will nest before it gives up.
///
/// Deeper than any catalog limit, so an over-deep document is reported by
/// [`Document::validate`] rather than by the parser.
const PARSE_MAX_DEPTH: usize = 32;

/// A whole document: an id, a revision and a tree of [`Node`]s.
///
/// ```
/// use weaver_genui::{Document, Node};
///
/// let mut doc = Document::new(
///     "status",
///     Node::new("page", "page")
///         .child(Node::new("title", "header").prop("title", "Status")),
/// );
/// doc.validate()?;
///
/// doc.apply(doc.patch("rename").set("title", "title", "Device status"))?;
/// assert_eq!(doc.revision, 2);
/// assert_eq!(doc.node("title").unwrap().str_prop("title"), Some("Device status"));
/// # Ok::<(), weaver_genui::Error>(())
/// ```
#[derive(Clone)]
pub struct Document {
    /// The envelope version. This crate speaks WUI v1.
    pub version: String,
    /// The identity of this document. A patch must name it.
    pub document_id: String,
    /// The revision of this document. A patch must be based on it.
    pub revision: i64,
    /// The root of the tree.
    pub root: Node,
    /// The motion character the document asks for (`"motion"`).
    pub motion: Motion,
    /// Named values that formulas read and rules change (`"state"`), a
    /// JSON object. See [`logic`](crate::logic).
    pub state: Json,
    /// Rules that run on a clock (`"timers"`), driven by
    /// [`tick`](Self::tick).
    pub timers: Vec<Timer>,
    /// Time banked toward each timer's next run, in milliseconds.
    pub(crate) clocks: Vec<f64>,
    catalog: Arc<Catalog>,
}

/// The motion character a document asks for. Generators choose intent,
/// never durations or curves; the renderer maps it to its motion system and
/// honours reduced-motion settings regardless.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Motion {
    /// Tighter springs with little overshoot, for busy screens.
    Standard,
    /// Lively springs that bounce into place. The default.
    #[default]
    Expressive,
    /// Minimal motion, for content that updates often or sits in
    /// peripheral view.
    Calm,
}

impl Motion {
    /// Every motion character.
    pub const ALL: [Motion; 3] = [Motion::Standard, Motion::Expressive, Motion::Calm];

    /// The name a document uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Motion::Standard => "standard",
            Motion::Expressive => "expressive",
            Motion::Calm => "calm",
        }
    }

    /// The motion character with this document name.
    pub fn parse(name: &str) -> Option<Motion> {
        Motion::ALL.into_iter().find(|m| m.as_str() == name)
    }
}

impl Document {
    /// A revision-1 document using the standard catalog. Call
    /// [`validate`](Self::validate) before handing it to a renderer.
    pub fn new(document_id: impl Into<String>, root: Node) -> Self {
        Document {
            version: "1.0".into(),
            document_id: document_id.into(),
            revision: 1,
            root,
            motion: Motion::default(),
            state: Json::object(),
            timers: Vec::new(),
            clocks: Vec::new(),
            catalog: Catalog::shared_standard(),
        }
    }

    /// Parse and validate a document with the standard catalog.
    ///
    /// ```
    /// use weaver_genui::Document;
    ///
    /// let doc = Document::from_json(r#"{
    ///   "version": "1.0", "document_id": "hello", "revision": 1,
    ///   "root": {"id": "title", "type": "header", "props": {"title": "Hello"}}
    /// }"#)?;
    /// assert_eq!(doc.root.str_prop("title"), Some("Hello"));
    /// # Ok::<(), weaver_genui::Error>(())
    /// ```
    pub fn from_json(json: &str) -> Result<Self> {
        let document = parse_document(json)?;
        document.validate()?;
        Ok(document)
    }

    /// Parse and validate a document against your own catalog.
    pub fn from_json_with(json: &str, catalog: impl Into<Arc<Catalog>>) -> Result<Self> {
        let document = parse_document(json)?.with_catalog(catalog);
        document.validate()?;
        Ok(document)
    }

    /// Use `catalog` for validation, patches and interaction.
    pub fn with_catalog(mut self, catalog: impl Into<Arc<Catalog>>) -> Self {
        self.catalog = catalog.into();
        self
    }

    /// The catalog this document is checked against.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The kind of `node` according to this document's catalog.
    pub fn kind_of(&self, node: &Node) -> Kind {
        self.catalog.kind_of(&node.type_id)
    }

    /// Compact JSON for storing or sending the document.
    pub fn to_json(&self) -> String {
        let mut fields = vec![
            ("version".into(), Json::Str(self.version.clone())),
            ("document_id".into(), Json::Str(self.document_id.clone())),
            ("revision".into(), Json::Num(self.revision as f64)),
        ];
        if self.motion != Motion::default() {
            fields.push(("motion".into(), Json::Str(self.motion.as_str().into())));
        }
        if !self.state.as_obj().is_some_and(<[_]>::is_empty) {
            fields.push(("state".into(), self.state.clone()));
        }
        if !self.timers.is_empty() {
            fields.push((
                "timers".into(),
                Json::Arr(self.timers.iter().map(Timer::to_json).collect()),
            ));
        }
        fields.push(("root".into(), self.root.to_json()));
        let value = Json::Obj(fields);
        let mut out = String::new();
        write_json(&value, &mut out);
        out
    }

    /// Check the whole document against the catalog and its limits.
    ///
    /// Fails on an unregistered type, a missing required prop, a duplicate
    /// id, children on a leaf component, an invalid action or literal value,
    /// or a tree over the catalog's depth or node budget.
    pub fn validate(&self) -> Result<()> {
        let mut ids: Vec<&str> = Vec::new();
        let mut count = 0usize;
        crate::validate::node(&self.catalog, &self.root, 1, &mut ids, &mut count)?;
        crate::logic::validate(self)
    }

    /// The node with this id.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.root.find(id)
    }

    /// The node with this id, mutably.
    ///
    /// Direct edits skip validation and do not bump the revision; prefer
    /// [`apply`](Self::apply) for changes that other parties should see.
    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.root.find_mut(id)
    }

    /// Every node, depth first from the root.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.root.walk()
    }

    /// Start a patch against the current revision.
    ///
    /// The patch is plain data until you [`apply`](Self::apply) it.
    pub fn patch(&self, transaction_id: impl Into<String>) -> Patch {
        Patch::new(&self.document_id, self.revision, transaction_id)
    }

    /// Apply a patch atomically.
    ///
    /// The patch runs on a clone; the clone is validated; only a valid clone
    /// is committed and the revision advanced. A stale, malformed or
    /// invalidating patch leaves this document exactly as it was.
    pub fn apply(&mut self, patch: impl std::borrow::Borrow<Patch>) -> Result<()> {
        let patch = patch.borrow();
        if patch.document_id != self.document_id {
            return Err(Error::BadPatch(format!(
                "patch targets document {:?}, this document is {:?}",
                patch.document_id, self.document_id
            )));
        }
        if patch.base_revision != self.revision {
            return Err(Error::StaleRevision {
                expected: self.revision,
                got: patch.base_revision,
            });
        }
        let mut next = self.clone();
        for op in &patch.operations {
            match op {
                Op::SetState { name, value } => {
                    next.state.insert(name.as_str(), value.clone());
                }
                _ => op.apply_to(&mut next.root)?,
            }
        }
        next.validate()?;
        next.revision = self.revision + 1;
        *self = next;
        Ok(())
    }

    /// Parse a JSON patch and [`apply`](Self::apply) it.
    pub fn apply_json(&mut self, patch: &str) -> Result<()> {
        let patch = Patch::from_json(patch)?;
        self.apply(&patch)
    }

    /// Same as [`apply`](Self::apply). Kept for code written against 0.1.
    pub fn apply_patch(&mut self, patch: &Patch) -> Result<()> {
        self.apply(patch)
    }
}

impl PartialEq for Document {
    /// Documents are equal when their content is; the catalog is ignored.
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.document_id == other.document_id
            && self.revision == other.revision
            && self.root == other.root
            && self.motion == other.motion
            && self.state == other.state
    }
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("version", &self.version)
            .field("document_id", &self.document_id)
            .field("revision", &self.revision)
            .field("state", &self.state)
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl std::str::FromStr for Document {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Document::from_json(s)
    }
}

/// Parse a document without validating it.
///
/// Most code wants [`Document::from_json`], which also validates.
pub fn parse_document(json: &str) -> Result<Document> {
    let value = parse_json(json)?;
    let version = value
        .get("version")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("version"))?
        .to_string();
    if !(version == "1" || version.starts_with("1.")) {
        return Err(Error::Json(format!(
            "unsupported WUI version {version:?}: this crate speaks WUI v1"
        )));
    }
    let document_id = value
        .get("document_id")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("document_id"))?
        .to_string();
    let revision = value
        .get("revision")
        .and_then(Json::as_i64)
        .ok_or(Error::Missing("revision"))?;
    let motion = match value.get("motion") {
        None | Some(Json::Null) => Motion::default(),
        Some(m) => m.as_str().and_then(Motion::parse).ok_or_else(|| {
            Error::Json("\"motion\" must be \"standard\", \"expressive\" or \"calm\"".into())
        })?,
    };
    let state = match value.get("state") {
        None | Some(Json::Null) => Json::object(),
        Some(Json::Obj(fields)) => Json::Obj(fields.clone()),
        Some(_) => return Err(Error::Json("\"state\" must be an object".into())),
    };
    let timers = match value.get("timers") {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Arr(items)) => items.iter().map(Timer::from_json).collect::<Result<_>>()?,
        Some(_) => return Err(Error::Json("\"timers\" must be an array".into())),
    };
    let root = value.get("root").ok_or(Error::Missing("root"))?;
    let root = parse_node(root, 1)?;
    Ok(Document {
        version,
        document_id,
        revision,
        root,
        motion,
        state,
        timers,
        clocks: Vec::new(),
        catalog: Catalog::shared_standard(),
    })
}

/// Encode a document as compact JSON. Same as [`Document::to_json`].
pub fn document_json(document: &Document) -> String {
    document.to_json()
}

pub(crate) fn parse_node(value: &Json, depth: usize) -> Result<Node> {
    if depth > PARSE_MAX_DEPTH {
        return Err(Error::TooDeep);
    }
    let id = value
        .get("id")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("id"))?
        .to_string();
    let type_id = value
        .get("type")
        .and_then(Json::as_str)
        .ok_or(Error::Missing("type"))?
        .to_string();
    let props = match value.get("props") {
        Some(Json::Obj(fields)) => Json::Obj(fields.clone()),
        None | Some(Json::Null) => Json::object(),
        Some(_) => {
            return Err(Error::Json(format!(
                "node {id:?}: \"props\" must be an object"
            )));
        }
    };
    let mut children = Vec::new();
    if let Some(raw) = value.get("children") {
        let items = raw
            .as_arr()
            .ok_or_else(|| Error::Json(format!("node {id:?}: \"children\" must be an array")))?;
        for item in items {
            children.push(parse_node(item, depth + 1)?);
        }
    }
    let bind = match value.get("bind") {
        Some(Json::Obj(fields)) => Some(Json::Obj(fields.clone())),
        None | Some(Json::Null) => None,
        Some(_) => {
            return Err(Error::Json(format!(
                "node {id:?}: \"bind\" must be an object"
            )));
        }
    };
    let actions = match value.get("actions") {
        Some(Json::Arr(items)) => Some(Json::Arr(items.clone())),
        None | Some(Json::Null) => None,
        Some(_) => {
            return Err(Error::Json(format!(
                "node {id:?}: \"actions\" must be an array"
            )));
        }
    };
    let emphasis = match value.get("emphasis") {
        None | Some(Json::Null) => Emphasis::Normal,
        Some(e) => e.as_str().and_then(Emphasis::parse).ok_or_else(|| {
            Error::Json(format!(
                "node {id:?}: \"emphasis\" must be \"low\", \"normal\" or \"high\""
            ))
        })?,
    };
    Ok(Node {
        id,
        type_id,
        props,
        children,
        bind,
        actions,
        emphasis,
    })
}
