//! Document validation against a catalog.

use crate::{Catalog, Error, Json, Kind, Node, Result};

/// Longest literal series a sparkline or chart may carry.
pub const MAX_LITERAL_SERIES: usize = 128;

fn invalid(node: &Node, what: impl std::fmt::Display) -> Error {
    Error::Json(format!("node {:?}: {what}", node.id))
}

pub(crate) fn node<'a>(
    catalog: &Catalog,
    node: &'a Node,
    depth: usize,
    ids: &mut Vec<&'a str>,
    count: &mut usize,
) -> Result<()> {
    let limits = catalog.limits();
    if depth > limits.max_depth {
        return Err(Error::TooDeep);
    }
    *count += 1;
    if *count > limits.max_nodes {
        return Err(Error::TooManyNodes);
    }
    if ids.contains(&node.id.as_str()) {
        return Err(Error::DuplicateId(node.id.clone()));
    }
    ids.push(node.id.as_str());

    let spec = catalog
        .get(&node.type_id)
        .ok_or_else(|| Error::UnknownType(node.type_id.clone()))?;
    for required in spec.required_props() {
        if node.props.get(required).is_none() && !node.is_bound(required) {
            return Err(Error::MissingProp {
                node_id: node.id.clone(),
                prop: required.to_owned(),
            });
        }
    }
    let kind = spec.component_kind();
    if let Some(tile) = spec.tile_spec() {
        crate::tiles::validate(node, tile).map_err(|e| invalid(node, e))?;
    } else {
        spacing(node)?;
        bounds(node)?;
        actions(node, kind)?;
        literal_values(node, kind)?;
        if kind == Kind::Input {
            crate::input::validate(node).map_err(|e| invalid(node, e))?;
        }
        if kind == Kind::Table {
            crate::table::validate(node).map_err(|e| invalid(node, e))?;
        }
    }

    if !spec.children_allowed() && !node.children.is_empty() {
        return Err(Error::LeafWithChildren(node.type_id.clone()));
    }
    for child in &node.children {
        self::node(catalog, child, depth + 1, ids, count)?;
    }
    Ok(())
}

fn spacing(node: &Node) -> Result<()> {
    for key in ["gap", "padding"] {
        if let Some(value) = node.props.get(key) {
            if !value
                .as_f64()
                .is_some_and(|v| v.is_finite() && (0.0..=4096.0).contains(&v))
            {
                return Err(invalid(node, format_args!("{key} must be 0..4096")));
            }
        }
    }
    Ok(())
}

fn bounds(node: &Node) -> Result<()> {
    for key in ["min", "max"] {
        if let Some(value) = node.props.get(key) {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return Err(invalid(node, format_args!("{key} must be finite")));
            }
        }
    }
    Ok(())
}

fn actions(node: &Node, kind: Kind) -> Result<()> {
    let Some(actions) = &node.actions else {
        return Ok(());
    };
    let items = actions
        .as_arr()
        .ok_or_else(|| invalid(node, "actions must be an array"))?;
    for item in items {
        let event = item
            .get("on")
            .and_then(Json::as_str)
            .ok_or_else(|| invalid(node, "action needs an event"))?;
        if event != "press" {
            return Err(invalid(
                node,
                format_args!("unsupported action event {event:?}"),
            ));
        }
        let action = item
            .get("action")
            .ok_or_else(|| invalid(node, "action body is missing"))?;
        let action_kind = action
            .get("kind")
            .and_then(Json::as_str)
            .ok_or_else(|| invalid(node, "action kind is missing"))?;
        match action_kind {
            "invoke_registered_command" => {
                action
                    .get("command_id")
                    .and_then(Json::as_str)
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                    .ok_or_else(|| invalid(node, "command_id is invalid"))?;
                if action
                    .get("args")
                    .is_some_and(|args| !matches!(args, Json::Obj(_)))
                {
                    return Err(invalid(node, "action args must be an object"));
                }
            }
            "toggle_local" => {
                if kind != Kind::Toggle {
                    return Err(invalid(node, "toggle_local requires a toggle"));
                }
            }
            "set_local_property" => {
                let property = action.get("property").and_then(Json::as_str).unwrap_or("");
                let value = action
                    .get("value")
                    .ok_or_else(|| invalid(node, "local value is missing"))?;
                if !local_value_allowed(kind, property, value) {
                    return Err(invalid(
                        node,
                        "local property is not allowed for this component",
                    ));
                }
            }
            // Checked against the document's state in `logic::validate`.
            "update" => {}
            "open_dialog" | "close_dialog" => {
                let target = action.get("target");
                let ok = match target {
                    None => action_kind == "close_dialog",
                    Some(t) => t.as_str().is_some_and(|t| !t.is_empty() && t.len() <= 128),
                };
                if !ok {
                    return Err(invalid(node, "a dialog action needs a target dialog id"));
                }
            }
            other => {
                return Err(invalid(node, format_args!("unknown action kind {other:?}")));
            }
        }
    }
    Ok(())
}

/// Which `(kind, property, value)` combinations a user may change locally.
pub(crate) fn local_value_allowed(kind: Kind, property: &str, value: &Json) -> bool {
    match (kind, property, value) {
        (Kind::Toggle, "value" | "on", Json::Bool(_)) => true,
        (Kind::Action, "armed", Json::Bool(_)) => true,
        (Kind::Dialog, "open", Json::Bool(_)) => true,
        (Kind::Input, "value", Json::Str(_)) => true,
        (Kind::Tabs | Kind::Choice, "selected", Json::Str(_)) => true,
        (Kind::Slider | Kind::Stepper, "value", Json::Num(number)) => number.is_finite(),
        _ => false,
    }
}

fn literal_values(node: &Node, kind: Kind) -> Result<()> {
    if matches!(
        kind,
        Kind::Value | Kind::Meter | Kind::Progress | Kind::ArcMeter
    ) {
        if let Some(value) = node.props.get("value") {
            if !value.as_f64().is_some_and(f64::is_finite) {
                return Err(invalid(node, "literal value must be a finite number"));
            }
        }
    }
    if matches!(kind, Kind::Sparkline | Kind::Chart) {
        if let Some(series) = node.props.get("series") {
            let valid = series.as_arr().is_some_and(|points| {
                points.len() <= MAX_LITERAL_SERIES
                    && points
                        .iter()
                        .all(|point| point.as_f64().is_some_and(f64::is_finite))
            });
            if !valid {
                return Err(invalid(
                    node,
                    format_args!(
                        "literal series must contain at most {MAX_LITERAL_SERIES} finite numbers"
                    ),
                ));
            }
        }
    }
    Ok(())
}
