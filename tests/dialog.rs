//! Dialogs: hidden until opened, modal while open, closed by Escape, by a
//! close button or by pressing the page around them.

use weaver_genui::prelude::*;

fn doc() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(
                Node::new("delete", "button")
                    .prop("label", "Delete")
                    .on_press(Action::open_dialog("sure")),
            )
            .child(
                Node::new("sure", "dialog")
                    .prop("title", "Delete the project?")
                    .child(Node::new("note", "label").prop("content", "This cannot be undone."))
                    .child(
                        Node::new("buttons", "button_group")
                            .child(
                                Node::new("cancel", "button")
                                    .prop("label", "Cancel")
                                    .on_press(Action::CloseDialog),
                            )
                            .child(
                                Node::new("yes", "button")
                                    .prop("label", "Delete")
                                    .prop("variant", "danger")
                                    .on_press(Action::command("delete")),
                            ),
                    ),
            ),
    )
}

#[test]
fn a_dialog_opens_traps_focus_and_closes() {
    let mut doc = doc();
    doc.validate().unwrap();
    assert_eq!(doc.focus_order(), ["delete"]);
    assert_eq!(doc.press("delete").unwrap(), Activation::Changed);
    assert_eq!(doc.focus_order(), ["cancel", "yes"]);

    let mut focus = Focus::new();
    focus.key(&mut doc, Key::Tab).unwrap();
    assert_eq!(focus.get(), Some("cancel"));
    focus.key(&mut doc, Key::Tab).unwrap();
    focus.key(&mut doc, Key::Tab).unwrap();
    assert_eq!(focus.get(), Some("cancel"), "Tab wraps inside the dialog");
    focus.key(&mut doc, Key::Enter).unwrap();
    assert!(doc.open_dialog().is_none());

    doc.press("delete").unwrap();
    assert_eq!(
        focus.key(&mut doc, Key::Escape).unwrap(),
        Activation::Changed
    );
    assert!(doc.open_dialog().is_none());
}

#[test]
fn dialog_actions_round_trip_through_json() {
    let doc = doc();
    let again = Document::from_json(&doc.to_json()).unwrap();
    assert_eq!(again.root, doc.root);
    let bad = r#"{"version":"1.0","document_id":"d","revision":1,"root":{"id":"b","type":"button",
      "props":{"label":"x"},"actions":[{"on":"press","action":{"kind":"open_dialog"}}]}}"#;
    assert!(
        Document::from_json(bad).is_err(),
        "open_dialog needs a target"
    );
    assert!(Catalog::standard().prompt().contains("open_dialog"));
}

#[cfg(feature = "layout")]
#[test]
fn an_open_dialog_is_centred_and_modal() {
    let mut doc = doc();
    let layout = doc.layout(800.0, 600.0);
    let d = layout["sure"];
    assert!((d.x + d.width / 2.0 - 400.0).abs() < 0.5);
    assert!((d.y + d.height / 2.0 - 300.0).abs() < 0.5);
    assert!(d.height < 300.0, "sized to its content: {d:?}");
    let yes = layout["yes"];
    assert!(yes.x >= d.x && yes.y + yes.height <= d.y + d.height);

    // Closed: pressing where its button would be does nothing.
    assert_eq!(
        doc.press_at(&layout, yes.x + 2.0, yes.y + 2.0).unwrap(),
        Activation::None
    );
    let open = layout["delete"];
    doc.press_at(&layout, open.x + 2.0, open.y + 2.0).unwrap();
    let pressed = doc.press_at(&layout, yes.x + 2.0, yes.y + 2.0).unwrap();
    assert!(matches!(pressed, Activation::Command { .. }));
    // Pressing the page around it closes it.
    doc.press_at(&layout, 5.0, 5.0).unwrap();
    assert!(doc.open_dialog().is_none());
}

#[cfg(all(feature = "svg", feature = "motion"))]
mod motion {
    use super::*;
    use weaver_genui::render::{Scene, SvgRenderer};

    /// The scrim's opacity in a frame (0 when not drawn).
    fn scrim(svg: &str) -> f64 {
        svg.split("class=\"scrim\"")
            .nth(1)
            .and_then(|s| s.split("opacity=\"").nth(1))
            .and_then(|s| s.split('"').next()?.parse().ok())
            .unwrap_or(0.0)
    }

    #[test]
    fn opening_fades_without_overshoot_and_settles_exactly() {
        let mut doc = doc();
        let mut scene = Scene::new(SvgRenderer::new(800.0, 600.0));
        scene.show(&doc);
        scene.settle();
        assert!(!scene.svg().contains("class=\"dialog\""));
        doc.press("delete").unwrap();
        scene.show(&doc);
        let mut seen = Vec::new();
        while scene.advance(1.0 / 60.0) {
            seen.push(scrim(&scene.svg()));
        }
        assert!(seen.len() > 3);
        assert!(seen.windows(2).all(|w| w[1] >= w[0]), "{seen:?}");
        assert_eq!(scrim(&scene.svg()), 0.7);
        assert!(scene.svg().contains("scale(1.0000)"));

        doc.show_dialog("sure", false).unwrap();
        scene.show(&doc);
        while scene.advance(1.0 / 60.0) {}
        assert!(!scene.svg().contains("class=\"dialog\""));
    }

    #[test]
    fn reduced_motion_snaps_dialogs() {
        let mut doc = doc();
        let mut scene = Scene::new(SvgRenderer::new(800.0, 600.0));
        scene.set_reduced_motion(true);
        scene.show(&doc);
        doc.press("delete").unwrap();
        scene.show(&doc);
        assert_eq!(scrim(&scene.svg()), 0.7);
    }
}

#[cfg(all(feature = "svg", feature = "motion"))]
#[test]
fn hidden_dialog_content_does_not_delay_the_entrance() {
    use weaver_genui::render::{Scene, SvgRenderer};
    // The dialog comes first in the tree; the button after it must still
    // start appearing at once.
    let doc = Document::new(
        "d",
        Node::new("page", "page")
            .child(
                Node::new("info", "dialog")
                    .prop("title", "About")
                    .child(Node::new("a", "label").prop("content", "a"))
                    .child(Node::new("b", "label").prop("content", "b"))
                    .child(Node::new("c", "label").prop("content", "c")),
            )
            .child(Node::new("go", "button").prop("label", "Go")),
    );
    let mut with = Scene::new(SvgRenderer::new(400.0, 300.0)).stagger(0.5);
    with.show(&doc);
    let mut without = Scene::new(SvgRenderer::new(400.0, 300.0)).stagger(0.5);
    let mut plain = doc.clone();
    plain.root.children.remove(0);
    without.show(&plain);
    // The button is the second node shown, so it starts after one stagger.
    for _ in 0..45 {
        with.advance(1.0 / 60.0);
        without.advance(1.0 / 60.0);
    }
    assert!(without.svg().contains(">Go<"));
    assert!(
        with.svg().contains(">Go<"),
        "hidden nodes delayed the button"
    );
}
