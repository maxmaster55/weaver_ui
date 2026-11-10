//! Streaming: show a document while a model is still writing it.
//!
//! Language models answer token by token. [`DocumentStream`] takes the text
//! as it arrives and, after every chunk, gives the largest valid document
//! the text so far describes: unfinished JSON is closed at the last complete
//! value, and nodes that are not finished yet (no id, no type, a required
//! prop still missing) are left out until they are. Hand each one to a
//! `Scene` and the UI builds itself on screen as the model types.
//!
//! ```
//! use weaver_genui::DocumentStream;
//!
//! let reply = r#"{"version":"1.0","document_id":"d","revision":1,
//!   "root":{"id":"page","type":"page","children":[
//!     {"id":"title","type":"header","props":{"title":"Server"}},
//!     {"id":"cpu","type":"value","props":{"label":"CPU","value":41}}]}}"#;
//!
//! let mut stream = DocumentStream::new();
//! let mut seen = Vec::new();
//! for chunk in reply.as_bytes().chunks(16) {
//!     if let Some(doc) = stream.push(std::str::from_utf8(chunk).unwrap()) {
//!         seen.push(doc.nodes().count());
//!     }
//! }
//! seen.dedup();
//! assert_eq!(seen, [1, 2, 3]); // the page, then the header, then the value
//! let doc = stream.finish()?; // the whole reply, strictly checked
//! assert_eq!(doc.nodes().count(), 3);
//! # Ok::<(), weaver_genui::Error>(())
//! ```
//!
//! Text before the first `{` (a sentence, a code fence) and after the
//! document is ignored.

use std::sync::Arc;

use crate::document::parse_node;
use crate::{parse_json, Catalog, Document, Error, Json, Node, Result};

/// Builds a document from text that arrives in pieces. See the
/// [module docs](crate::stream).
#[derive(Clone, Debug)]
pub struct DocumentStream {
    text: String,
    catalog: Arc<Catalog>,
    latest: Option<Document>,
}

impl Default for DocumentStream {
    fn default() -> Self {
        DocumentStream::new()
    }
}

impl DocumentStream {
    /// A stream checked against the standard catalog.
    pub fn new() -> Self {
        DocumentStream::with_catalog(Catalog::shared_standard())
    }

    /// A stream checked against `catalog`.
    pub fn with_catalog(catalog: impl Into<Arc<Catalog>>) -> Self {
        DocumentStream {
            text: String::new(),
            catalog: catalog.into(),
            latest: None,
        }
    }

    /// Add the next piece of text. Returns the document so far when it
    /// changed (a node appeared or a value finished), else `None`.
    pub fn push(&mut self, chunk: &str) -> Option<&Document> {
        self.text.push_str(chunk);
        let next = parse_partial_with(&self.text, self.catalog.clone())?;
        if self.latest.as_ref().is_some_and(|d| d.root == next.root) {
            return None;
        }
        self.latest = Some(next);
        self.latest.as_ref()
    }

    /// The latest document, if enough text has arrived to show anything.
    pub fn document(&self) -> Option<&Document> {
        self.latest.as_ref()
    }

    /// All the text so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The reply is complete: parse all of it strictly and validate it, so
    /// a reply that stopped early or broke a rule is an error rather than
    /// a quietly shortened document.
    pub fn finish(self) -> Result<Document> {
        let start = self.text.find('{').ok_or(Error::Missing("root"))?;
        let end = json_end(&self.text[start..]).ok_or_else(|| {
            Error::Json("the document is not complete: the reply stopped early".into())
        })?;
        let doc = Document::from_json_with(&self.text[start..start + end], self.catalog)?;
        doc.validate()?;
        Ok(doc)
    }
}

/// The largest valid document described by the start of `text`, checked
/// against the standard catalog. See [`DocumentStream`].
pub fn parse_partial(text: &str) -> Option<Document> {
    parse_partial_with(text, Catalog::shared_standard())
}

/// [`parse_partial`] against `catalog`.
pub fn parse_partial_with(text: &str, catalog: impl Into<Arc<Catalog>>) -> Option<Document> {
    let catalog = catalog.into();
    let start = text.find('{')?;
    let value = parse_json(&complete_prefix(&text[start..])?).ok()?;
    let root = partial_node(value.get("root")?, &catalog, 1)?;
    let mut doc = Document::new(
        value
            .get("document_id")
            .and_then(Json::as_str)
            .unwrap_or("stream"),
        root,
    )
    .with_catalog(catalog);
    if let Some(version) = value.get("version").and_then(Json::as_str) {
        doc.version = version.to_owned();
    }
    doc.revision = value.get("revision").and_then(Json::as_i64).unwrap_or(1);
    doc.validate().ok()?;
    Some(doc)
}

/// The node in `value` and its finished children, or `None` while the node
/// itself is unfinished or invalid.
fn partial_node(value: &Json, catalog: &Catalog, depth: usize) -> Option<Node> {
    let Json::Obj(fields) = value else {
        return None;
    };
    if depth > catalog.limits().max_depth {
        return None;
    }
    // The node without its children; while its actions are still arriving,
    // without them too, so a button shows before its action is complete.
    let shell = |skip: &[&str]| {
        Json::Obj(
            fields
                .iter()
                .filter(|(k, _)| k != "children" && !skip.contains(&k.as_str()))
                .cloned()
                .collect(),
        )
    };
    let valid = |shell: Json| {
        let node = parse_node(&shell, depth).ok()?;
        let (mut ids, mut count) = (Vec::new(), 0);
        crate::validate::node(catalog, &node, depth, &mut ids, &mut count).ok()?;
        Some(node)
    };
    let mut node = valid(shell(&[])).or_else(|| valid(shell(&["actions"])))?;
    if let Some(children) = value.get("children").and_then(Json::as_arr) {
        node.children = children
            .iter()
            .filter_map(|child| partial_node(child, catalog, depth + 1))
            .collect();
    }
    Some(node)
}

/// One open container while scanning.
#[derive(Clone, Copy, PartialEq)]
enum Frame {
    /// In an object, waiting for a key, a colon, a value or a comma.
    Object(Expect),
    /// In an array, waiting for a value or a comma.
    Array(Expect),
}

#[derive(Clone, Copy, PartialEq)]
enum Expect {
    Key,
    Colon,
    Value,
    Comma,
}

/// Cut `text` (which starts with `{`) after its last complete value and
/// close every container still open, giving valid JSON. `None` when nothing
/// complete has arrived yet.
pub(crate) fn complete_prefix(text: &str) -> Option<String> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut safe: Option<(usize, String)> = None;
    let mut in_string = false;
    let mut escaped = false;
    let mut in_scalar = false;
    let closers = |stack: &[Frame]| -> String {
        stack
            .iter()
            .rev()
            .map(|f| match f {
                Frame::Object(_) => '}',
                Frame::Array(_) => ']',
            })
            .collect()
    };
    // A value just finished at byte `end`: the enclosing container now
    // waits for a comma, and the text up to `end` is a safe cut.
    let finish_value = |stack: &mut Vec<Frame>, safe: &mut Option<(usize, String)>, end| {
        match stack.last_mut() {
            Some(Frame::Object(e)) => *e = Expect::Comma,
            Some(Frame::Array(e)) => *e = Expect::Comma,
            None => {}
        }
        *safe = Some((end, closers(stack)));
    };

    for (i, c) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
                match stack.last_mut() {
                    Some(Frame::Object(e @ Expect::Key)) => *e = Expect::Colon,
                    _ => finish_value(&mut stack, &mut safe, i + 1),
                }
            }
            continue;
        }
        if in_scalar {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.') {
                continue;
            }
            in_scalar = false;
            finish_value(&mut stack, &mut safe, i);
        }
        match c {
            '{' | '[' => {
                stack.push(if c == '{' {
                    Frame::Object(Expect::Key)
                } else {
                    Frame::Array(Expect::Value)
                });
                safe = Some((i + 1, closers(&stack)));
            }
            '}' | ']' => {
                stack.pop()?;
                if stack.is_empty() {
                    return Some(text[..=i].to_owned());
                }
                finish_value(&mut stack, &mut safe, i + 1);
            }
            '"' => in_string = true,
            ':' => {
                if let Some(Frame::Object(e)) = stack.last_mut() {
                    *e = Expect::Value;
                }
            }
            ',' => match stack.last_mut() {
                Some(Frame::Object(e)) => *e = Expect::Key,
                Some(Frame::Array(e)) => *e = Expect::Value,
                None => {}
            },
            c if c.is_whitespace() => {}
            _ => in_scalar = true,
        }
    }
    let (end, close) = safe?;
    let mut out = text[..end].trim_end().to_owned();
    // A cut right after `{"key":` or a trailing comma would not parse.
    while out.ends_with(',') {
        out.pop();
    }
    out.push_str(&close);
    Some(out)
}

/// The length of the complete JSON value at the start of `text`, if it is
/// complete.
fn json_end(text: &str) -> Option<usize> {
    let whole = complete_prefix(text)?;
    (text.get(..whole.len()) == Some(whole.as_str())).then_some(whole.len())
}

#[cfg(test)]
mod tests {
    use super::complete_prefix;

    fn closes(text: &str, expect: Option<&str>) {
        assert_eq!(complete_prefix(text).as_deref(), expect, "{text}");
    }

    #[test]
    fn closes_unfinished_json_at_the_last_complete_value() {
        closes("{", Some("{}"));
        closes(r#"{"a""#, Some("{}"));
        closes(r#"{"a":"#, Some("{}"));
        closes(r#"{"a":"hel"#, Some("{}"));
        closes(r#"{"a":"hello""#, Some(r#"{"a":"hello"}"#));
        closes(r#"{"a":12"#, Some("{}"));
        closes(r#"{"a":12,"#, Some(r#"{"a":12}"#));
        closes(r#"{"a":[1,2,{"b":tr"#, Some(r#"{"a":[1,2,{}]}"#));
        closes(r#"{"a":"x\"y"}"#, Some(r#"{"a":"x\"y"}"#));
        closes(r#"{"a":1} trailing"#, Some(r#"{"a":1}"#));
    }
}
