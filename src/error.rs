//! The single error type of the crate.

use std::fmt;

/// Everything that can go wrong with a document or a patch.
///
/// Every failing operation leaves the document it was applied to unchanged,
/// so an error is always safe to log and ignore.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The text was not valid JSON, or not the shape the profile expects.
    Json(String),
    /// A required field was absent.
    Missing(&'static str),
    /// A component needs a prop that the node does not supply.
    MissingProp {
        /// The node that is missing the prop.
        node_id: String,
        /// The prop the component requires.
        prop: String,
    },
    /// The document named a component that is not in the catalog.
    UnknownType(String),
    /// Two nodes claimed the same id.
    DuplicateId(String),
    /// The document nests deeper than the catalog's limits allow.
    TooDeep,
    /// The document has more nodes than the catalog's limits allow.
    TooManyNodes,
    /// A leaf component was given children.
    LeafWithChildren(String),
    /// The patch was based on a revision the document has moved past.
    StaleRevision {
        /// The document's current revision.
        expected: i64,
        /// The revision the patch was written against.
        got: i64,
    },
    /// The patch is malformed or does not apply.
    BadPatch(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Json(m) => write!(f, "invalid document: {m}"),
            Error::Missing(field) => write!(f, "missing required field {field:?}"),
            Error::MissingProp { node_id, prop } => {
                write!(f, "node {node_id:?} needs the prop {prop:?}")
            }
            Error::UnknownType(t) => write!(f, "{t:?} is not a registered component type"),
            Error::DuplicateId(id) => write!(f, "two nodes use the id {id:?}"),
            Error::TooDeep => write!(f, "the document nests too deeply"),
            Error::TooManyNodes => write!(f, "the document has too many nodes"),
            Error::LeafWithChildren(t) => write!(f, "{t:?} cannot have children"),
            Error::StaleRevision { expected, got } => write!(
                f,
                "stale patch: written for revision {got}, the document is at revision {expected}"
            ),
            Error::BadPatch(m) => write!(f, "bad patch: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// The crate's result type.
pub type Result<T, E = Error> = std::result::Result<T, E>;
