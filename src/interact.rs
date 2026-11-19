//! Local interaction: presses, toggles, sliders and registered commands.
//!
//! A renderer hit-tests a press and calls [`Document::activate`] (or the
//! simpler [`Document::press`] / [`Document::set_value`]). The document
//! changes itself through a normal revisioned patch, or reports a
//! [`Activation::Command`] for the host to run. Generated UI never runs
//! code: a command is only an id the host maps to its own handler.
//!
//! A button with a `confirm` prop guards a destructive command: the first
//! press *arms* it (it turns red and shows the `confirm` text), and only a
//! second press runs the command. Pressing anything else, moving focus
//! away or pressing Escape disarms it.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new(
//!     "d",
//!     Node::new("wipe", "button")
//!         .prop("label", "Delete all")
//!         .prop("confirm", "Really delete?")
//!         .on_press(Action::command("delete_all")),
//! );
//! assert_eq!(doc.press("wipe")?, Activation::Changed); // armed
//! assert!(matches!(doc.press("wipe")?, Activation::Command { .. }));
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use crate::validate::local_value_allowed;
use crate::{Document, Error, Json, Kind, Node, Result};

/// What pressing a node does. Attach one with [`Node::on_press`].
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Ask the host to run the command registered as `id`.
    Command {
        /// The command id the host looks up.
        id: String,
        /// Optional arguments, a JSON object.
        args: Option<Json>,
    },
    /// Flip a toggle.
    Toggle,
    /// Set a local property to a fixed value.
    Set {
        /// The prop to change.
        property: String,
        /// The value to write.
        value: Json,
    },
    /// Open the `dialog` with this id.
    OpenDialog(String),
    /// Close the dialog this node is in.
    CloseDialog,
    /// Change the document's state (see [`logic`](crate::logic)).
    Update(crate::Rule),
}

impl Action {
    /// Run the host command `id`.
    pub fn command(id: impl Into<String>) -> Self {
        Action::Command {
            id: id.into(),
            args: None,
        }
    }

    /// Run the host command `id` with arguments.
    pub fn command_with(id: impl Into<String>, args: Json) -> Self {
        Action::Command {
            id: id.into(),
            args: Some(args),
        }
    }

    /// Set `property` to `value`.
    pub fn set(property: impl Into<String>, value: impl Into<Json>) -> Self {
        Action::Set {
            property: property.into(),
            value: value.into(),
        }
    }

    /// Open the dialog `id`.
    pub fn open_dialog(id: impl Into<String>) -> Self {
        Action::OpenDialog(id.into())
    }

    pub(crate) fn to_json(&self) -> Json {
        match self {
            Action::Command { id, args } => {
                let mut json = Json::object()
                    .with("kind", "invoke_registered_command")
                    .with("command_id", id);
                if let Some(args) = args {
                    json.insert("args", args.clone());
                }
                json
            }
            Action::Toggle => Json::object().with("kind", "toggle_local"),
            Action::Set { property, value } => Json::object()
                .with("kind", "set_local_property")
                .with("property", property)
                .with("value", value.clone()),
            Action::OpenDialog(target) => Json::object()
                .with("kind", "open_dialog")
                .with("target", target),
            Action::CloseDialog => Json::object().with("kind", "close_dialog"),
            Action::Update(rule) => rule.write(Json::object().with("kind", "update")),
        }
    }
}

/// Screen-space bounds of a visible, interactive node, as the renderer
/// laid it out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HitRegion {
    /// The node that was hit.
    pub node_id: String,
    /// The node's component type.
    pub type_id: String,
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

/// The outcome of a press.
#[derive(Clone, Debug, PartialEq)]
pub enum Activation {
    /// Nothing happened.
    None,
    /// The document changed (and its revision advanced).
    Changed,
    /// The host should run a registered command.
    Command {
        /// The command id.
        command_id: String,
        /// Optional arguments.
        args: Option<Json>,
    },
    /// Deliver `event` from `node_id` back to the agent (agent tiles, see
    /// [`Document::interact`]). When `confirm` is true the host asks the
    /// user first and drops the event if they decline. `value` carries the
    /// new state for value events (a toggle's `change` carries the bool).
    Emit {
        /// The node the event came from.
        node_id: String,
        /// The event name the action declared.
        event: String,
        /// Whether the host must ask the user before delivering it.
        confirm: bool,
        /// The new value, for value events.
        value: Option<Json>,
    },
}

impl Document {
    /// Press a node without position information: buttons report their
    /// command, toggles flip, choices advance to the next item.
    pub fn press(&mut self, node_id: &str) -> Result<Activation> {
        let region = HitRegion {
            node_id: node_id.to_owned(),
            width: 1,
            ..HitRegion::default()
        };
        self.activate(node_id, 0, &region)
    }

    /// Set the value of a slider, stepper, toggle, tabs or choice the way a
    /// user would. The value is clamped to the node's `min`/`max`.
    pub fn set_value(&mut self, node_id: &str, value: impl Into<Json>) -> Result<()> {
        let value = value.into();
        let property = match (&value, self.node(node_id).map(|n| self.kind_of(n))) {
            (Json::Str(_), Some(Kind::Input)) => "value",
            (Json::Str(_), _) => "selected",
            (Json::Bool(_), Some(_)) => {
                let node = self.node(node_id).expect("checked above");
                if node.props.get("on").is_some() {
                    "on"
                } else {
                    "value"
                }
            }
            _ => "value",
        };
        self.set_local_property(node_id, property, value)
    }

    /// Apply one bounded local control update as a normal revisioned patch.
    pub fn set_local_property(
        &mut self,
        node_id: &str,
        property: &str,
        mut value: Json,
    ) -> Result<(), Error> {
        let source = self
            .node(node_id)
            .ok_or_else(|| Error::BadPatch("interactive node disappeared".into()))?;
        // A control bound to a state name ("=volume") writes the state.
        let model = self.model_of(source, property);
        let node = self
            .resolved_node(node_id)
            .ok_or_else(|| Error::BadPatch(format!("{node_id:?} is hidden")))?;
        let kind = self.kind_of(&node);
        let valid = !node.is_bound(property)
            && !(kind == Kind::Toggle && (node.is_bound("value") || node.is_bound("on")))
            && local_value_allowed(kind, property, &value)
            && match (kind, &value) {
                (Kind::Tabs, Json::Str(selected)) => {
                    options(&node, "tabs").contains(&selected.as_str())
                }
                (Kind::Choice, Json::Str(selected)) => {
                    options(&node, "items").contains(&selected.as_str())
                }
                (Kind::Input, Json::Str(text)) => {
                    text.chars().count() <= crate::input::max_length(&node)
                }
                _ => true,
            };
        if !valid {
            return Err(Error::BadPatch(format!(
                "local update is not allowed for {:?}.{}",
                node.type_id, property
            )));
        }
        if let Json::Num(number) = &mut value {
            *number = clamp_number(kind, &node, *number);
        }
        let patch = self.patch(format!("local-{}", self.revision));
        let patch = match model {
            Some(name) => patch.set_state(name, value),
            None => patch.set(node_id, property, value),
        };
        self.apply(patch)
    }

    /// Activate a hit-tested catalog component. This accepts only bounded local
    /// value changes or an explicit command ID for the host registry to resolve.
    ///
    /// Pressing a text input does nothing: it submits with Enter (see
    /// [`Focus`](crate::Focus)).
    pub fn activate(
        &mut self,
        node_id: &str,
        x: i32,
        region: &HitRegion,
    ) -> Result<Activation, Error> {
        self.activate_with(node_id, x, region, false)
    }

    /// Run a text input's press action, as Enter does.
    pub(crate) fn submit_input(&mut self, node_id: &str) -> Result<Activation, Error> {
        let region = HitRegion {
            node_id: node_id.to_owned(),
            width: 1,
            ..HitRegion::default()
        };
        self.activate_with(node_id, 0, &region, true)
    }

    fn activate_with(
        &mut self,
        node_id: &str,
        x: i32,
        region: &HitRegion,
        submit: bool,
    ) -> Result<Activation, Error> {
        // A press anywhere else disarms a button waiting for confirmation.
        self.disarm(Some(node_id))?;
        let node = self
            .resolved_node(node_id)
            .ok_or_else(|| Error::BadPatch("interactive node disappeared".into()))?;
        if self.kind_of(&node) == Kind::Input && !submit {
            return Ok(Activation::None);
        }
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
            let action = item.get("action").ok_or(Error::Missing("action"))?;
            match action.get("kind").and_then(Json::as_str).unwrap_or("") {
                "invoke_registered_command" => {
                    if !matches!(self.kind_of(&node), Kind::Action | Kind::Input) {
                        return Err(Error::Json(format!(
                            "node {:?}: registered commands require a button or input",
                            node.id
                        )));
                    }
                    let id = action
                        .get("command_id")
                        .and_then(Json::as_str)
                        .ok_or(Error::Missing("command_id"))?;
                    if self.kind_of(&node) == Kind::Action && needs_confirm(&node) {
                        let armed = is_armed(&node);
                        self.set_local_property(node_id, "armed", Json::Bool(!armed))?;
                        if !armed {
                            return Ok(Activation::Changed);
                        }
                    }
                    return Ok(Activation::Command {
                        command_id: id.to_owned(),
                        args: action.get("args").cloned(),
                    });
                }
                "toggle_local" => {
                    let value = node.props.get("value").or_else(|| node.props.get("on"));
                    let next = !value.and_then(Json::as_bool).unwrap_or(false);
                    let property = if node.props.get("on").is_some() {
                        "on"
                    } else {
                        "value"
                    };
                    return self
                        .set_local_property(node_id, property, Json::Bool(next))
                        .map(|_| Activation::Changed);
                }
                "set_local_property" => {
                    let property = action
                        .get("property")
                        .and_then(Json::as_str)
                        .ok_or(Error::Missing("property"))?;
                    let value = action
                        .get("value")
                        .cloned()
                        .ok_or(Error::Missing("value"))?;
                    return self
                        .set_local_property(node_id, property, value)
                        .map(|_| Activation::Changed);
                }
                "update" => {
                    let rule = crate::Rule::from_json(action)?;
                    return Ok(if self.run_rule(&rule)? {
                        Activation::Changed
                    } else {
                        Activation::None
                    });
                }
                "open_dialog" | "close_dialog" => {
                    let open = action.get("kind").and_then(Json::as_str) == Some("open_dialog");
                    let target = match action.get("target").and_then(Json::as_str) {
                        Some(target) => target.to_owned(),
                        None => self
                            .dialog_of(node_id)
                            .ok_or_else(|| {
                                Error::BadPatch(format!("{node_id:?} is not in a dialog"))
                            })?
                            .to_owned(),
                    };
                    return self.show_dialog(&target, open);
                }
                _ => return Ok(Activation::None),
            }
        }

        let node = self
            .resolved_node(node_id)
            .ok_or_else(|| Error::BadPatch("interactive node disappeared".into()))?;
        let kind = self.kind_of(&node);
        match kind {
            Kind::Toggle if !node.is_bound("value") && !node.is_bound("on") => {
                let property = if node.props.get("on").is_some() {
                    "on"
                } else {
                    "value"
                };
                let value = !node
                    .props
                    .get(property)
                    .and_then(Json::as_bool)
                    .unwrap_or(false);
                self.set_local_property(node_id, property, Json::Bool(value))
                    .map(|_| Activation::Changed)
            }
            Kind::Tabs => {
                if node.is_bound("selected") {
                    return Ok(Activation::None);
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
                    return Ok(Activation::None);
                }
                let width = region.width.min(300);
                let left = region.x + (region.width - width) / 2;
                let index = (((x - left).max(0) as i64 * count as i64) / width.max(1) as i64)
                    .min(count as i64 - 1) as usize;
                self.set_local_property(node_id, "selected", options[index].clone())
                    .map(|_| Activation::Changed)
            }
            Kind::Choice => {
                if node.is_bound("selected") {
                    return Ok(Activation::None);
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
                    return Ok(Activation::None);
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
                .map(|_| Activation::Changed)
            }
            Kind::Stepper => {
                if node.is_bound("value") {
                    return Ok(Activation::None);
                }
                let center = region.x + region.width / 2;
                let delta = if x < center - 5 {
                    -1.0
                } else if x >= center + 15 {
                    1.0
                } else {
                    return Ok(Activation::None);
                };
                let current = node
                    .props
                    .get("value")
                    .and_then(Json::as_f64)
                    .unwrap_or(0.0);
                self.set_local_property(
                    node_id,
                    "value",
                    Json::Num(clamp_number(kind, &node, current + delta)),
                )
                .map(|_| Activation::Changed)
            }
            Kind::Slider => {
                if node.is_bound("value") {
                    return Ok(Activation::None);
                }
                // The track spans the whole node, as the renderer draws it.
                let fraction = ((x - region.x) as f64 / region.width.max(1) as f64).clamp(0.0, 1.0);
                let min = node.num_prop("min").unwrap_or(0.0);
                let max = node.num_prop("max").unwrap_or(1.0);
                let mut value = min + fraction * (max - min);
                if let Some(step) = node.num_prop("step").filter(|s| *s > 0.0) {
                    value = min + ((value - min) / step).round() * step;
                    // Keep 0.1 steps from printing as 0.30000000000000004.
                    value = (value * 1e9).round() / 1e9;
                }
                self.set_local_property(
                    node_id,
                    "value",
                    Json::Num(clamp_number(kind, &node, value)),
                )
                .map(|_| Activation::Changed)
            }
            _ => Ok(Activation::None),
        }
    }
}

impl Document {
    /// Disarm every button waiting for confirmation, except `keep`. Returns
    /// whether anything changed.
    pub fn disarm(&mut self, keep: Option<&str>) -> Result<bool> {
        let armed: Vec<String> = self
            .nodes()
            .filter(|n| is_armed(n) && Some(n.id.as_str()) != keep)
            .map(|n| n.id.clone())
            .collect();
        if armed.is_empty() {
            return Ok(false);
        }
        let mut patch = self.patch(format!("disarm-{}", self.revision));
        for id in armed {
            patch = patch.set(id, "armed", false);
        }
        self.apply(patch)?;
        Ok(true)
    }
}

/// Whether pressing `node` asks for confirmation first.
fn needs_confirm(node: &Node) -> bool {
    node.str_prop("confirm").is_some_and(|c| !c.is_empty())
}

/// Whether `node` is armed: pressed once, waiting for the confirming press.
pub(crate) fn is_armed(node: &Node) -> bool {
    needs_confirm(node) && node.get("armed").and_then(Json::as_bool) == Some(true)
}

/// The text a button shows: its `confirm` text while armed, else `label`.
#[cfg_attr(not(feature = "layout"), allow(dead_code))]
pub(crate) fn button_label(node: &Node) -> &str {
    if is_armed(node) {
        node.str_prop("confirm").unwrap_or_default()
    } else {
        node.str_prop("label").unwrap_or_default()
    }
}

fn options<'a>(node: &'a Node, key: &str) -> Vec<&'a str> {
    node.props
        .get(key)
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_str)
        .collect()
}

fn clamp_number(kind: Kind, node: &Node, value: f64) -> f64 {
    let (default_min, default_max) = if kind == Kind::Slider {
        (0.0, 1.0)
    } else {
        (f64::MIN, f64::MAX)
    };
    let min = node.num_prop("min").unwrap_or(default_min);
    let max = node.num_prop("max").unwrap_or(default_max);
    value.clamp(min.min(max), max.max(min))
}
