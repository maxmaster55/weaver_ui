//! Design hints for interactive documents.
//!
//! A lesson can be valid and still teach nothing: a slider that writes no
//! state, a button without an action, a chart whose axis rescales so the
//! change it should show disappears. [`Document::hints`] points those out
//! in plain sentences, so a model that generated the document can fix it.
//! Hints are advice, never errors: the document still runs.

use crate::expr::Expr;
use crate::logic::{formula, Rule};
use crate::{Document, Json, Kind, Node};

/// Controls the user changes directly.
fn is_control(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Slider | Kind::Stepper | Kind::Toggle | Kind::Choice | Kind::Tabs | Kind::Input
    )
}

/// The prop a control writes when the user changes it.
fn model_prop(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Toggle => &["on", "value"],
        Kind::Choice | Kind::Tabs => &["selected"],
        _ => &["value"],
    }
}

fn names_in(source: &str, out: &mut Vec<String>) {
    if let Ok(expr) = Expr::parse(source) {
        out.extend(expr.names());
    }
}

fn binds(node: &Node) -> impl Iterator<Item = (&str, &str)> {
    node.bind
        .as_ref()
        .and_then(Json::as_obj)
        .unwrap_or(&[])
        .iter()
        .filter_map(|(prop, source)| Some((prop.as_str(), formula(source.as_str()?)?)))
}

fn rules(node: &Node) -> Vec<Rule> {
    node.actions
        .as_ref()
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|a| a.get("action"))
        .filter(|a| a.get("kind").and_then(Json::as_str) == Some("update"))
        .filter_map(|a| Rule::from_json(a).ok())
        .collect()
}

fn rule_names(rule: &Rule, read: &mut Vec<String>, written: &mut Vec<String>) {
    if let Some(when) = &rule.when {
        names_in(when, read);
    }
    for (name, value) in rule.set.iter().chain(&rule.otherwise) {
        written.push(name.clone());
        if let Some(source) = value.as_str() {
            names_in(source, read);
        }
    }
}

impl Document {
    /// Advice on making an interactive document teach well: state nobody
    /// sees, controls that change nothing, buttons without actions, charts
    /// that rescale, timers that never stop. Empty for a document without
    /// state, and for a good lesson.
    ///
    /// ```
    /// use weaver_genui::prelude::*;
    ///
    /// let doc = Document::new(
    ///     "demo",
    ///     Node::new("page", "page")
    ///         .child(Node::new("amp", "slider").prop("label", "Amplitude"))
    ///         .child(Node::new("out", "value").prop("label", "Peak").bind("value", "=2 * amp")),
    /// )
    /// .with_state("amp", 1);
    /// let hints = doc.hints();
    /// assert!(hints[0].contains("\"amp\" is not bound to state"));
    /// ```
    pub fn hints(&self) -> Vec<String> {
        if self.state.as_obj().is_none_or(|s| s.is_empty()) && self.timers.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let (mut read, mut written) = (Vec::new(), Vec::new());
        let mut explains = false;
        for node in self.nodes() {
            let kind = self.kind_of(node);
            for (prop, source) in binds(node) {
                names_in(source, &mut read);
                if matches!(prop, "content" | "title" | "subtitle" | "label" | "message")
                    && matches!(
                        kind,
                        Kind::Text | Kind::Header | Kind::Toast | Kind::Status | Kind::Panel
                    )
                {
                    explains = true;
                }
            }
            for rule in rules(node) {
                rule_names(&rule, &mut read, &mut written);
            }
            if is_control(kind) {
                let model = model_prop(kind).iter().find_map(|p| self.model_of(node, p));
                match model {
                    Some(name) => written.push(name),
                    None => out.push(format!(
                        "control {:?} is not bound to state, so changing it changes nothing: \
                         bind its {} to \"=name\" of a state value that formulas read",
                        node.id,
                        model_prop(kind)[0]
                    )),
                }
            }
            if kind == Kind::Action
                && node
                    .actions
                    .as_ref()
                    .and_then(Json::as_arr)
                    .is_none_or(|a| a.is_empty())
            {
                out.push(format!(
                    "button {:?} has no action: give it an update action that changes state",
                    node.id
                ));
            }
            if kind == Kind::Chart
                && binds(node).any(|(p, _)| p == "series")
                && (node.get("min").is_none() || node.get("max").is_none())
            {
                out.push(format!(
                    "chart {:?} draws a formula without both min and max, so its axis rescales \
                     and hides the change: set min and max",
                    node.id
                ));
            }
        }
        for timer in &self.timers {
            rule_names(&timer.rule, &mut read, &mut written);
            if timer.rule.when.is_none() {
                out.push(
                    "a timer has no \"if\", so it runs forever: gate it with a state like \
                     playing and a Play/Pause button"
                        .into(),
                );
            }
        }
        if written.is_empty() {
            out.push(
                "nothing changes state, so this is a static picture: add a control bound to \
                 \"=name\", a button with an update action, or a timer"
                    .into(),
            );
        }
        for (name, _) in self.state.as_obj().unwrap_or(&[]) {
            if !read.contains(name) {
                out.push(format!(
                    "state {name:?} is never shown: bind a prop to a formula that reads it, or drop it"
                ));
            }
        }
        if !explains {
            out.push(
                "nothing explains what just happened: add a one-line label whose content is a \
                 formula over the state (\"bind\": {\"content\": \"=note\"})"
                    .into(),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    fn lesson(name: &str) -> Document {
        let path = format!(
            "{}/examples/lessons/{name}.wui.json",
            env!("CARGO_MANIFEST_DIR")
        );
        Document::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn the_example_lessons_need_no_hints() {
        for name in ["channel", "wave", "sort", "quiz"] {
            assert_eq!(lesson(name).hints(), Vec::<String>::new(), "{name}");
        }
    }

    #[test]
    fn documents_without_state_get_no_hints() {
        let doc = Document::new("d", Node::new("p", "page").child(Node::new("b", "button")));
        assert!(doc.hints().is_empty());
    }

    #[test]
    fn a_static_lesson_is_called_out() {
        let doc = Document::new(
            "d",
            Node::new("page", "page")
                .child(Node::new("go", "button").prop("label", "Go"))
                .child(Node::new("plot", "chart").bind("series", "=map(range(9), i => i * k)")),
        )
        .with_state("k", 2)
        .with_state("unused", 0);
        let hints = doc.hints().join("\n");
        assert!(hints.contains("button \"go\" has no action"), "{hints}");
        assert!(hints.contains("chart \"plot\""), "{hints}");
        assert!(hints.contains("static picture"), "{hints}");
        assert!(hints.contains("state \"unused\" is never shown"), "{hints}");
        assert!(hints.contains("nothing explains"), "{hints}");
    }

    #[test]
    fn an_ungated_timer_is_called_out() {
        let doc = Document::new(
            "d",
            Node::new("page", "page").child(
                Node::new("t", "label")
                    .prop("content", "")
                    .bind("content", "='t = ' + t"),
            ),
        )
        .with_state("t", 0)
        .with_timer(100.0, Rule::new().set("t", "t + 1"));
        let hints = doc.hints();
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert!(hints[0].contains("runs forever"));
    }
}
