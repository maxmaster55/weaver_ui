//! Motion of the animated `Scene`: counts read cleanly, settle exactly, and
//! reduced motion skips straight to the end.
#![cfg(all(feature = "svg", feature = "motion"))]

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer};

fn users(value: f64) -> Document {
    Document::new(
        "d",
        Node::new("v", "value")
            .prop("label", "Users")
            .prop("value", value),
    )
}

/// Every number drawn as text in a frame.
fn numbers(svg: &str) -> Vec<String> {
    svg.split('>')
        .filter_map(|part| part.split('<').next())
        .filter(|text| !text.is_empty() && text.parse::<f64>().is_ok())
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_count_toward_a_whole_number_shows_whole_numbers() {
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.show(&users(10.0));
    scene.settle();
    scene.show(&users(37.0));
    let mut seen = Vec::new();
    while scene.advance(1.0 / 60.0) {
        seen.extend(numbers(&scene.svg()));
    }
    assert!(seen.len() > 3, "the count should take several frames");
    assert!(
        seen.iter().all(|n| !n.contains('.')),
        "fractional count shown: {seen:?}"
    );
    assert!(
        seen.iter().any(|n| n != "10" && n != "37"),
        "no in-between values"
    );
}

#[test]
fn a_count_toward_a_decimal_keeps_its_places_and_settles_exactly() {
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.show(&users(1.0));
    scene.settle();
    scene.show(&users(2.5));
    let mut frames = 0;
    while scene.advance(1.0 / 60.0) {
        frames += 1;
        assert!(frames < 600, "the count never settled");
        for n in numbers(&scene.svg()) {
            assert!(n.split('.').nth(1).map_or(0, str::len) <= 1, "{n}");
        }
    }
    assert_eq!(numbers(&scene.svg()), vec!["2.5"]);
}

#[test]
fn reduced_motion_jumps_to_the_new_value() {
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.set_reduced_motion(true);
    scene.show(&users(10.0));
    scene.show(&users(37.0));
    scene.advance(1.0 / 60.0);
    assert_eq!(numbers(&scene.svg()), vec!["37"]);
}
