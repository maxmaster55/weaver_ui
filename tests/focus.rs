//! Keyboard focus and navigation.

use weaver_genui::prelude::*;

fn form() -> Document {
    Document::new(
        "form",
        Node::new("page", "page")
            .child(Node::new("title", "header").prop("title", "Settings"))
            .child(
                Node::new("wifi", "toggle")
                    .prop("label", "Wi-Fi")
                    .prop("on", false),
            )
            .child(
                Node::new("volume", "slider")
                    .prop("label", "Volume")
                    .prop("value", 0.5),
            )
            .child(
                Node::new("count", "stepper")
                    .prop("label", "Copies")
                    .prop("value", 1)
                    .prop("min", 1)
                    .prop("max", 3),
            )
            .child(
                Node::new("mode", "choice")
                    .prop("items", vec!["low", "mid", "high"])
                    .prop("selected", "low"),
            )
            .child(
                Node::new("save", "button")
                    .prop("label", "Save")
                    .on_press(Action::command("save")),
            ),
    )
}

#[test]
fn tab_order_is_tree_order_of_controls_and_wraps() {
    let mut doc = form();
    assert_eq!(
        doc.focus_order(),
        ["wifi", "volume", "count", "mode", "save"]
    );
    let mut focus = Focus::new();
    let mut seen = Vec::new();
    for _ in 0..6 {
        focus.key(&mut doc, Key::Tab).unwrap();
        seen.push(focus.get().unwrap().to_owned());
    }
    assert_eq!(seen, ["wifi", "volume", "count", "mode", "save", "wifi"]);
    focus.key(&mut doc, Key::ShiftTab).unwrap();
    assert_eq!(focus.get(), Some("save"));
    let mut fresh = Focus::new();
    fresh.key(&mut doc, Key::ShiftTab).unwrap();
    assert_eq!(fresh.get(), Some("save"));
}

#[test]
fn enter_and_space_press_toggles_and_buttons() {
    let mut doc = form();
    let mut focus = Focus::new();
    focus.set("wifi");
    assert_eq!(
        focus.key(&mut doc, Key::Space).unwrap(),
        Activation::Changed
    );
    assert_eq!(doc.node("wifi").unwrap().get("on"), Some(&Json::Bool(true)));
    focus.set("save");
    match focus.key(&mut doc, Key::Enter).unwrap() {
        Activation::Command { command_id, .. } => assert_eq!(command_id, "save"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn arrows_step_sliders_and_steppers_and_stop_at_the_ends() {
    let mut doc = form();
    let mut focus = Focus::new();
    focus.set("volume");
    focus.key(&mut doc, Key::Right).unwrap();
    assert_eq!(doc.node("volume").unwrap().num_prop("value"), Some(0.55));
    focus.key(&mut doc, Key::End).unwrap();
    assert_eq!(doc.node("volume").unwrap().num_prop("value"), Some(1.0));
    let revision = doc.revision;
    assert_eq!(focus.key(&mut doc, Key::Up).unwrap(), Activation::None);
    assert_eq!(doc.revision, revision, "no patch at the end of the range");

    focus.set("count");
    assert_eq!(focus.key(&mut doc, Key::Down).unwrap(), Activation::None);
    focus.key(&mut doc, Key::Up).unwrap();
    focus.key(&mut doc, Key::Up).unwrap();
    focus.key(&mut doc, Key::Up).unwrap();
    assert_eq!(doc.node("count").unwrap().num_prop("value"), Some(3.0));
}

#[test]
fn arrows_and_enter_move_through_choices() {
    let mut doc = form();
    let mut focus = Focus::new();
    focus.set("mode");
    let selected = |doc: &Document| {
        doc.node("mode")
            .unwrap()
            .str_prop("selected")
            .map(str::to_owned)
    };
    focus.key(&mut doc, Key::Right).unwrap();
    assert_eq!(selected(&doc).as_deref(), Some("mid"));
    focus.key(&mut doc, Key::End).unwrap();
    assert_eq!(selected(&doc).as_deref(), Some("high"));
    focus.key(&mut doc, Key::Right).unwrap(); // arrows wrap round
    assert_eq!(selected(&doc).as_deref(), Some("low"));
    focus.key(&mut doc, Key::Left).unwrap();
    assert_eq!(selected(&doc).as_deref(), Some("high"));
    focus.key(&mut doc, Key::Enter).unwrap(); // Enter wraps too
    assert_eq!(selected(&doc).as_deref(), Some("low"));
}

#[test]
fn keys_do_nothing_without_focus_or_on_bound_values() {
    let mut doc = Document::new(
        "d",
        Node::new("s", "slider")
            .prop("label", "Live")
            .bind("value", "host.load"),
    );
    let mut focus = Focus::new();
    assert_eq!(focus.key(&mut doc, Key::Enter).unwrap(), Activation::None);
    focus.key(&mut doc, Key::Tab).unwrap();
    assert_eq!(focus.key(&mut doc, Key::Right).unwrap(), Activation::None);
    assert_eq!(doc.revision, 1);
}

#[test]
fn focus_on_a_removed_node_is_dropped() {
    let mut doc = form();
    let mut focus = Focus::new();
    focus.set("save");
    doc.apply(doc.patch("rm").remove_node("save")).unwrap();
    assert_eq!(focus.current(&doc), None);
    assert_eq!(focus.key(&mut doc, Key::Enter).unwrap(), Activation::None);
}

#[test]
fn dom_keys_map_to_keys() {
    assert_eq!(Key::from_dom("Tab", true), Some(Key::ShiftTab));
    assert_eq!(Key::from_dom(" ", false), Some(Key::Space));
    assert_eq!(Key::from_dom("ArrowUp", false), Some(Key::Up));
    assert_eq!(Key::from_dom("a", false), Some(Key::Char('a')));
    assert_eq!(Key::from_dom("Escape", false), Some(Key::Escape));
    assert_eq!(Key::from_dom("F1", false), None);
}
