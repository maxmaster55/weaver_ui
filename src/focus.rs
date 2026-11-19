//! Keyboard focus and navigation.
//!
//! [`Focus`] remembers which interactive node has the keyboard and turns key
//! presses into the same bounded changes a pointer makes. Tab moves through
//! buttons, toggles, sliders, steppers, tabs, choices and tables in tree
//! order; Enter and Space press; arrows, Home and End move values and
//! selections (wrapping round for tabs and choices) and pick a table's
//! sort column. Escape cancels a button waiting for confirmation.
//!
//! ```
//! use weaver_genui::prelude::*;
//!
//! let mut doc = Document::new(
//!     "d",
//!     Node::new("page", "page")
//!         .child(Node::new("volume", "slider").prop("label", "Volume").prop("value", 5).prop("max", 10))
//!         .child(Node::new("save", "button").prop("label", "Save").on_press(Action::command("save"))),
//! );
//! let mut focus = Focus::new();
//!
//! focus.key(&mut doc, Key::Tab)?; // focus the slider
//! focus.key(&mut doc, Key::Right)?; // 5 -> 5.5 (a twentieth of the range)
//! assert_eq!(doc.node("volume").unwrap().num_prop("value"), Some(5.5));
//!
//! focus.key(&mut doc, Key::Tab)?; // focus the button
//! let pressed = focus.key(&mut doc, Key::Enter)?;
//! assert!(matches!(pressed, Activation::Command { command_id, .. } if command_id == "save"));
//! # Ok::<(), weaver_genui::Error>(())
//! ```

use crate::{Activation, Document, Json, Kind, Node, Result};

/// A key the document understands. Use [`Key::from_dom`] to map a browser
/// `KeyboardEvent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Focus the next control.
    Tab,
    /// Focus the previous control.
    ShiftTab,
    /// Press the focused control.
    Enter,
    /// Press the focused control.
    Space,
    /// Decrease or select the previous option.
    Left,
    /// Increase or select the next option.
    Right,
    /// Increase or select the next option.
    Up,
    /// Decrease or select the previous option.
    Down,
    /// Jump to the minimum or the first option.
    Home,
    /// Jump to the maximum or the last option.
    End,
    /// Type a character into a text input.
    Char(char),
    /// Delete the last character of a text input.
    Backspace,
    /// Cancel: disarm a button waiting for confirmation, or close the
    /// dialog on top.
    Escape,
}

impl Key {
    /// Map a DOM `KeyboardEvent.key` (and whether Shift is held).
    pub fn from_dom(key: &str, shift: bool) -> Option<Key> {
        Some(match key {
            "Tab" if shift => Key::ShiftTab,
            "Tab" => Key::Tab,
            "Enter" => Key::Enter,
            " " | "Spacebar" => Key::Space,
            "ArrowLeft" => Key::Left,
            "ArrowRight" => Key::Right,
            "ArrowUp" => Key::Up,
            "ArrowDown" => Key::Down,
            "Home" => Key::Home,
            "End" => Key::End,
            "Backspace" => Key::Backspace,
            "Escape" | "Esc" => Key::Escape,
            // A printable character, such as "a", "É" or "7".
            _ => {
                let mut chars = key.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if !c.is_control() => Key::Char(c),
                    _ => return None,
                }
            }
        })
    }
}

/// Which control has the keyboard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    id: Option<String>,
}

impl Document {
    /// Interactive nodes in the order Tab visits them: tree order, keeping
    /// every control and every node with a press action.
    pub fn focus_order(&self) -> Vec<&str> {
        // Nodes hidden by a `visible` formula take no focus.
        let shown = self.has_formulas().then(|| self.resolved().into_owned());
        self.nodes()
            .filter(|node| self.kind_of(node).is_interactive() || node.actions.is_some())
            .filter(|node| self.is_reachable(&node.id))
            .filter(|node| {
                shown
                    .as_ref()
                    .is_none_or(|doc| doc.node(&node.id).is_some())
            })
            .map(|node| node.id.as_str())
            .collect()
    }
}

impl Focus {
    /// Nothing focused.
    pub fn new() -> Self {
        Focus::default()
    }

    /// The focused node id, if any.
    pub fn get(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// The focused node id, if it is still focusable in `doc` (a patch may
    /// have removed it).
    pub fn current<'a>(&self, doc: &'a Document) -> Option<&'a str> {
        let id = self.id.as_deref()?;
        doc.focus_order()
            .into_iter()
            .find(|candidate| *candidate == id)
    }

    /// Focus `id`, for example after a pointer press.
    pub fn set(&mut self, id: impl Into<String>) {
        self.id = Some(id.into());
    }

    /// Focus nothing.
    pub fn clear(&mut self) {
        self.id = None;
    }

    /// Handle one key. Tab and Shift-Tab move focus (wrapping round);
    /// every other key acts on the focused control. A key with nothing to
    /// act on returns [`Activation::None`].
    pub fn key(&mut self, doc: &mut Document, key: Key) -> Result<Activation> {
        match key {
            Key::Tab | Key::ShiftTab => {
                self.step(doc, if key == Key::Tab { 1 } else { -1 });
                // Leaving a button that waits for confirmation cancels it.
                doc.disarm(None)?;
                Ok(Activation::None)
            }
            // Escape cancels a pending confirmation first, then closes the
            // dialog on top.
            Key::Escape => {
                if doc.disarm(None)? {
                    return Ok(Activation::Changed);
                }
                match doc.open_dialog().map(|d| d.id.clone()) {
                    Some(id) => doc.show_dialog(&id, false),
                    None => Ok(Activation::None),
                }
            }
            _ => match self.current(doc).map(str::to_owned) {
                Some(id) => act(doc, &id, key),
                None => Ok(Activation::None),
            },
        }
    }

    fn step(&mut self, doc: &Document, by: isize) {
        let order = doc.focus_order();
        if order.is_empty() {
            self.id = None;
            return;
        }
        let len = order.len() as isize;
        let next = match self
            .id
            .as_deref()
            .and_then(|id| order.iter().position(|o| *o == id))
        {
            Some(at) => (at as isize + by).rem_euclid(len),
            None if by > 0 => 0,
            None => len - 1,
        };
        self.id = Some(order[next as usize].to_owned());
    }
}

/// Apply `key` to the focused node `id`.
fn act(doc: &mut Document, id: &str, key: Key) -> Result<Activation> {
    let Some(node) = doc.resolved_node(id) else {
        return Ok(Activation::None);
    };
    let kind = doc.kind_of(&node);
    let press = matches!(key, Key::Enter | Key::Space);
    match kind {
        Kind::Input => crate::input::key(doc, &node, key),
        Kind::Tabs | Kind::Choice => {
            let list = if kind == Kind::Tabs { "tabs" } else { "items" };
            let options = options(&node, list);
            let at = node
                .str_prop("selected")
                .and_then(|s| options.iter().position(|o| *o == s));
            let last = options.len().checked_sub(1);
            let target = match (key, at, last) {
                (_, _, None) => None,
                (Key::Enter | Key::Space, Some(at), Some(last)) => {
                    Some(if at == last { 0 } else { at + 1 })
                }
                // Arrows wrap, as in the WAI-ARIA tabs and radio group patterns.
                (Key::Right | Key::Up, Some(at), Some(last)) => {
                    Some(if at == last { 0 } else { at + 1 })
                }
                (Key::Left | Key::Down, Some(at), Some(last)) => {
                    Some(if at == 0 { last } else { at - 1 })
                }
                (Key::Home, _, _) => Some(0),
                (Key::End, _, last) => last,
                (_, None, _) => Some(0),
                _ => None,
            };
            match target {
                Some(i) if Some(i) != at && !node.is_bound("selected") => {
                    doc.set_local_property(id, "selected", Json::from(options[i]))?;
                    Ok(Activation::Changed)
                }
                _ => Ok(Activation::None),
            }
        }
        Kind::Slider | Kind::Stepper => {
            if node.is_bound("value") {
                return Ok(Activation::None);
            }
            let slider = kind == Kind::Slider;
            let min = node
                .num_prop("min")
                .unwrap_or(if slider { 0.0 } else { f64::MIN });
            let max = node
                .num_prop("max")
                .unwrap_or(if slider { 1.0 } else { f64::MAX });
            let step = node
                .num_prop("step")
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(if slider {
                    (max - min).abs() / 20.0
                } else {
                    1.0
                });
            let value = node.num_prop("value").unwrap_or(min.max(0.0));
            let next = match key {
                Key::Right | Key::Up => value + step,
                Key::Left | Key::Down => value - step,
                Key::Home if min > f64::MIN => min,
                Key::End if max < f64::MAX => max,
                _ => return Ok(Activation::None),
            };
            let next = next.clamp(min.min(max), max.max(min));
            if next == value {
                return Ok(Activation::None);
            }
            doc.set_local_property(id, "value", Json::Num(next))?;
            Ok(Activation::Changed)
        }
        Kind::Table => {
            let columns: Vec<String> = crate::table::columns(&node)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let Some(last) = columns.len().checked_sub(1) else {
                return Ok(Activation::None);
            };
            let at = crate::table::sort_column(&node);
            let target = match (key, at) {
                // Enter flips the direction (or starts sorting by the first column).
                (Key::Enter | Key::Space, at) => at.unwrap_or(0),
                (Key::Right | Key::Down, Some(at)) => (at + 1).min(last),
                (Key::Left | Key::Up, Some(at)) => at.saturating_sub(1),
                (Key::Right | Key::Down | Key::Home, None) | (Key::Home, _) => 0,
                (Key::End, _) => last,
                _ => return Ok(Activation::None),
            };
            if Some(target) == at && !press {
                return Ok(Activation::None);
            }
            doc.sort_table(id, &columns[target])
        }
        _ if press => doc.press(id),
        _ => Ok(Activation::None),
    }
}

fn options<'a>(node: &'a Node, key: &str) -> Vec<&'a str> {
    node.get(key)
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_str)
        .collect()
}
