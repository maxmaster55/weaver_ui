//! Buttons with a `confirm` prop: press once to arm, again to run.

use weaver_genui::prelude::*;

fn doc() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(
                Node::new("wipe", "button")
                    .prop("label", "Delete all")
                    .prop("confirm", "Really delete?")
                    .on_press(Action::command("delete_all")),
            )
            .child(
                Node::new("wifi", "toggle")
                    .prop("label", "Wi-Fi")
                    .prop("value", false),
            ),
    )
}

fn armed(doc: &Document) -> bool {
    doc.node("wipe")
        .unwrap()
        .get("armed")
        .and_then(Json::as_bool)
        == Some(true)
}

#[test]
fn the_second_press_runs_the_command() {
    let mut doc = doc();
    assert_eq!(doc.press("wipe").unwrap(), Activation::Changed);
    assert!(armed(&doc));
    let fired = doc.press("wipe").unwrap();
    assert!(matches!(fired, Activation::Command { command_id, .. } if command_id == "delete_all"));
    assert!(!armed(&doc), "running the command disarms the button");
}

#[test]
fn pressing_elsewhere_tab_and_escape_disarm() {
    let mut doc = doc();
    doc.press("wipe").unwrap();
    doc.press("wifi").unwrap();
    assert!(!armed(&doc));

    let mut focus = Focus::new();
    focus.set("wipe");
    focus.key(&mut doc, Key::Enter).unwrap();
    assert!(armed(&doc));
    assert_eq!(
        focus.key(&mut doc, Key::Escape).unwrap(),
        Activation::Changed
    );
    assert!(!armed(&doc));
    assert_eq!(focus.key(&mut doc, Key::Escape).unwrap(), Activation::None);

    focus.key(&mut doc, Key::Enter).unwrap();
    focus.key(&mut doc, Key::Tab).unwrap();
    assert!(!armed(&doc));
    assert_eq!(Key::from_dom("Escape", false), Some(Key::Escape));
}

#[test]
fn buttons_without_confirm_run_at_once() {
    let mut doc = Document::new(
        "d",
        Node::new("save", "button")
            .prop("label", "Save")
            .on_press(Action::command("save")),
    );
    assert!(matches!(
        doc.press("save").unwrap(),
        Activation::Command { .. }
    ));
}

#[test]
fn the_catalog_describes_confirm() {
    assert!(Catalog::standard().prompt().contains("confirm"));
}

#[cfg(all(feature = "svg", feature = "motion"))]
mod motion {
    use super::*;
    use weaver_genui::render::{Scene, SvgRenderer, Theme};

    /// How far the armed colour shows in a frame (0 when it is not drawn).
    fn armed_opacity(svg: &str) -> f64 {
        let bad = format!("fill=\"{}\"", Theme::dark().bad);
        svg.split("<g opacity=\"")
            .skip(1)
            .find(|part| part.split("</g>").next().is_some_and(|g| g.contains(&bad)))
            .and_then(|part| part.split('"').next()?.parse().ok())
            .unwrap_or(0.0)
    }

    #[test]
    fn arming_fades_in_without_overshoot_and_settles_exactly() {
        let mut doc = doc();
        let mut scene = Scene::new(SvgRenderer::new(400.0, 200.0).theme(Theme::dark()));
        scene.show(&doc);
        scene.settle();
        assert_eq!(armed_opacity(&scene.svg()), 0.0);

        doc.press("wipe").unwrap();
        scene.show(&doc);
        let mut seen = Vec::new();
        while scene.advance(1.0 / 60.0) {
            seen.push(armed_opacity(&scene.svg()));
        }
        assert!(
            seen.len() > 3,
            "the colour change should take several frames"
        );
        assert!(
            seen.windows(2).all(|w| w[1] >= w[0]),
            "no overshoot: {seen:?}"
        );
        assert_eq!(armed_opacity(&scene.svg()), 1.0);
        assert!(scene.svg().contains("Really delete?"));
    }

    #[test]
    fn reduced_motion_snaps_the_armed_colour() {
        let mut doc = doc();
        let mut scene = Scene::new(SvgRenderer::new(400.0, 200.0).theme(Theme::dark()));
        scene.set_reduced_motion(true);
        scene.show(&doc);
        doc.press("wipe").unwrap();
        scene.show(&doc);
        assert_eq!(armed_opacity(&scene.svg()), 1.0);
    }
}
