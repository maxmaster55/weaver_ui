//! Text inputs: typing, deleting and submitting through [`Focus`](crate::Focus).
//!
//! An `input` node shows a `label` above a one-line field holding `value`
//! (or its `placeholder` while empty). Typing appends at the end, Backspace
//! deletes the last character, and Enter runs the node's press action with
//! the text added to its args as `"value"`. `secret: true` shows dots.
//! The text never grows past `max_length` characters (default 200, at most
//! 1000), so typed or generated input stays bounded.

use crate::{Activation, Document, Json, Key, Node, Result};

/// `max_length` when a node does not set it.
pub const DEFAULT_MAX_LENGTH: usize = 200;
/// The largest `max_length` a node may ask for.
pub const MAX_LENGTH_LIMIT: usize = 1000;

/// The most characters `node` may hold.
pub(crate) fn max_length(node: &Node) -> usize {
    node.num_prop("max_length")
        .filter(|n| n.is_finite() && *n >= 0.0)
        .map_or(DEFAULT_MAX_LENGTH, |n| (n as usize).min(MAX_LENGTH_LIMIT))
}

pub(crate) fn validate(node: &Node) -> std::result::Result<(), String> {
    if let Some(n) = node.get("max_length") {
        if !n
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=MAX_LENGTH_LIMIT as f64).contains(&n))
        {
            return Err(format!("max_length must be 0..{MAX_LENGTH_LIMIT}"));
        }
    }
    match node.get("value") {
        None => Ok(()),
        Some(Json::Str(text)) if text.chars().count() <= max_length(node) => Ok(()),
        Some(Json::Str(_)) => Err("value is longer than max_length".into()),
        Some(_) => Err("value must be a string".into()),
    }
}

/// Apply `key` to the input `node`.
pub(crate) fn key(doc: &mut Document, node: &Node, key: Key) -> Result<Activation> {
    if node.is_bound("value") {
        return Ok(Activation::None);
    }
    let text = node.str_prop("value").unwrap_or("");
    let next = match key {
        Key::Char(c) => push(text, c, node),
        Key::Space => push(text, ' ', node),
        Key::Backspace => {
            let mut text = text.to_owned();
            text.pop().map(|_| text)
        }
        Key::Enter => return submit(doc, node),
        _ => None,
    };
    match next {
        Some(next) => {
            doc.set_local_property(&node.id, "value", Json::Str(next))?;
            Ok(Activation::Changed)
        }
        None => Ok(Activation::None),
    }
}

fn push(text: &str, c: char, node: &Node) -> Option<String> {
    (text.chars().count() < max_length(node)).then(|| format!("{text}{c}"))
}

/// Enter: the node's command, with the current text added as `args.value`.
fn submit(doc: &mut Document, node: &Node) -> Result<Activation> {
    let value = Json::from(node.str_prop("value").unwrap_or(""));
    Ok(match doc.submit_input(&node.id)? {
        Activation::Command { command_id, args } => {
            let mut args = match args {
                Some(Json::Obj(fields)) => Json::Obj(fields),
                _ => Json::object(),
            };
            args.insert("value", value);
            Activation::Command {
                command_id,
                args: Some(args),
            }
        }
        other => other,
    })
}
