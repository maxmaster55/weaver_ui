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

fn two_buttons() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(Node::new("a", "button").prop("label", "One"))
            .child(Node::new("b", "button").prop("label", "Two")),
    )
}

/// The focus ring's `(x, y, opacity)`, if one is drawn.
fn ring(svg: &str) -> Option<(f64, f64, f64)> {
    let tag = &svg[svg.find(r#"class="focus-ring""#)?..];
    let attr = |name: &str| -> &str {
        let start = tag.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        &tag[start..start + tag[start..].find('"').unwrap()]
    };
    let at = attr("transform");
    let (x, y) = at["translate(".len()..at.len() - 1]
        .split_once(' ')
        .unwrap();
    Some((
        x.parse().unwrap(),
        y.parse().unwrap(),
        attr("opacity").parse().unwrap(),
    ))
}

#[test]
fn the_focus_ring_springs_between_nodes_and_settles_exactly() {
    let doc = two_buttons();
    let layout = doc.layout(300.0, 200.0);
    let (a, b) = (layout["a"], layout["b"]);
    let mut scene = Scene::new(SvgRenderer::new(300.0, 200.0));
    scene.show(&doc);
    scene.settle();
    assert_eq!(ring(&scene.svg()), None);

    scene.focus(Some("a"));
    while scene.advance(1.0 / 60.0) {}
    assert_eq!(ring(&scene.svg()), Some((a.x - 4.0, a.y - 4.0, 1.0)));

    scene.focus(Some("b"));
    scene.advance(1.0 / 60.0);
    let (_, mid_y, _) = ring(&scene.svg()).unwrap();
    assert!(
        mid_y > a.y - 4.0 && mid_y < b.y - 4.0,
        "the ring should travel"
    );
    while scene.advance(1.0 / 60.0) {}
    assert_eq!(ring(&scene.svg()), Some((b.x - 4.0, b.y - 4.0, 1.0)));

    scene.focus(None);
    scene.advance(1.0 / 60.0);
    let (_, _, fading) = ring(&scene.svg()).unwrap();
    assert!(fading < 1.0 && fading > 0.0);
    while scene.advance(1.0 / 60.0) {}
    assert_eq!(ring(&scene.svg()), None);
}

#[test]
fn the_focus_ring_fades_without_overshoot() {
    let mut scene = Scene::new(SvgRenderer::new(300.0, 200.0));
    scene.show(&two_buttons());
    scene.settle();
    scene.focus(Some("a"));
    while scene.advance(1.0 / 120.0) {
        if let Some((_, _, opacity)) = ring(&scene.svg()) {
            assert!(opacity <= 1.0, "opacity overshot: {opacity}");
        }
    }
}

#[test]
fn reduced_motion_snaps_the_focus_ring() {
    let doc = two_buttons();
    let b = doc.layout(300.0, 200.0)["b"];
    let mut scene = Scene::new(SvgRenderer::new(300.0, 200.0));
    scene.set_reduced_motion(true);
    scene.show(&doc);
    scene.focus(Some("a"));
    scene.focus(Some("b"));
    assert_eq!(ring(&scene.svg()), Some((b.x - 4.0, b.y - 4.0, 1.0)));
    scene.focus(None);
    assert_eq!(ring(&scene.svg()), None);
}

#[test]
fn the_static_renderer_draws_the_focus_ring() {
    let doc = two_buttons();
    let a = doc.layout(300.0, 200.0)["a"];
    let renderer = SvgRenderer::new(300.0, 200.0);
    assert_eq!(
        ring(&renderer.render_focused(&doc, Some("a"))),
        Some((a.x - 4.0, a.y - 4.0, 1.0))
    );
    assert_eq!(ring(&renderer.render_focused(&doc, None)), None);
}

fn ranked(sort_desc: bool) -> Document {
    let rows = Json::Arr(
        [("api", 112), ("auth", 48), ("cdn", 9)]
            .iter()
            .map(|(name, ms)| Json::Arr(vec![(*name).into(), (*ms).into()]))
            .collect(),
    );
    Document::new(
        "d",
        Node::new("t", "table")
            .prop("columns", vec!["Service", "ms"])
            .prop("rows", rows)
            .prop("sort_by", "ms")
            .prop("sort_desc", sort_desc),
    )
}

/// The y of each row's first cell, by name.
fn row_y(svg: &str, name: &str) -> f64 {
    let at = svg.find(&format!(">{name}</text>")).expect("row drawn");
    let tag = &svg[svg[..at].rfind("<text").unwrap()..at];
    let start = tag.find(" y=\"").unwrap() + 4;
    tag[start..start + tag[start..].find('"').unwrap()]
        .parse()
        .unwrap()
}

#[test]
fn table_rows_spring_to_their_new_order_and_settle_exactly() {
    let mut scene = Scene::new(SvgRenderer::new(400.0, 200.0));
    scene.show(&ranked(false));
    scene.settle();
    let (top, bottom) = (row_y(&scene.svg(), "cdn"), row_y(&scene.svg(), "api"));
    assert!(top < bottom);

    scene.show(&ranked(true));
    scene.advance(1.0 / 60.0);
    let moving = row_y(&scene.svg(), "api");
    assert!(
        moving < bottom && moving > top,
        "api should be on its way up"
    );
    while scene.advance(1.0 / 60.0) {}
    assert_eq!(row_y(&scene.svg(), "api"), top);
    assert_eq!(row_y(&scene.svg(), "cdn"), bottom);
}

#[test]
fn reduced_motion_reorders_table_rows_at_once() {
    let mut scene = Scene::new(SvgRenderer::new(400.0, 200.0));
    scene.set_reduced_motion(true);
    scene.show(&ranked(false));
    let top = row_y(&scene.svg(), "cdn");
    scene.show(&ranked(true));
    assert_eq!(row_y(&scene.svg(), "api"), top);
}

fn caret_opacity(svg: &str) -> Option<f64> {
    let tag = &svg[svg.find("<tspan")?..];
    let start = tag.find(" opacity=\"").unwrap() + 10;
    Some(
        tag[start..start + tag[start..].find('"').unwrap()]
            .parse()
            .unwrap(),
    )
}

#[test]
fn the_input_caret_fades_in_with_focus_and_is_steady() {
    let doc = Document::new(
        "d",
        Node::new("q", "input")
            .prop("label", "Search")
            .prop("value", "api"),
    );
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.show(&doc);
    scene.settle();
    assert_eq!(caret_opacity(&scene.svg()), None, "no caret without focus");
    scene.focus(Some("q"));
    scene.advance(1.0 / 60.0);
    let rising = caret_opacity(&scene.svg()).unwrap();
    assert!(rising > 0.0 && rising < 1.0);
    while scene.advance(1.0 / 60.0) {}
    assert_eq!(caret_opacity(&scene.svg()), Some(1.0));
    // Steady: once settled, nothing keeps animating (no blink loop).
    assert!(!scene.advance(1.0 / 60.0));
    assert!(scene.svg().contains(">api<tspan"));
}

#[test]
fn reduced_motion_shows_the_caret_at_once() {
    let doc = Document::new("d", Node::new("q", "input").prop("label", "Search"));
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.set_reduced_motion(true);
    scene.show(&doc);
    scene.focus(Some("q"));
    assert_eq!(caret_opacity(&scene.svg()), Some(1.0));
}

/// The outline still to trace on the first boxed node, if one is being drawn.
fn ink_left(svg: &str) -> Option<f64> {
    let rest = svg.split("class=\"draw-ink\"").nth(1)?;
    rest.split("stroke-dashoffset=\"")
        .nth(1)?
        .split('"')
        .next()?
        .parse()
        .ok()
}

#[test]
fn nodes_are_drawn_on_then_settle_to_the_plain_frame() {
    let doc = Document::new(
        "d",
        Node::new("page", "page")
            .child(
                Node::new("v", "value")
                    .prop("label", "Users")
                    .prop("value", 5),
            )
            .child(Node::new("go", "button").prop("label", "Go")),
    );
    let mut scene = Scene::new(SvgRenderer::new(400.0, 300.0));
    scene.show(&doc);
    let mut left = Vec::new();
    let mut pen = false;
    while scene.advance(1.0 / 60.0) {
        let svg = scene.svg();
        pen |= svg.contains("draw-pen");
        if let Some(l) = ink_left(&svg) {
            left.push(l);
        }
    }
    assert!(pen, "a pen dot leads the line");
    assert!(left.len() > 5, "the outline takes several frames: {left:?}");
    assert!(left.windows(2).all(|w| w[1] <= w[0]), "the line only grows");
    let done = scene.svg();
    assert!(!done.contains("draw-ink") && !done.contains("mask=") && !done.contains("<defs>"));
    assert_eq!(done, SvgRenderer::new(400.0, 300.0).render(&doc));
}

#[test]
fn reduced_motion_skips_drawing() {
    let doc = users(3.0);
    let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
    scene.set_reduced_motion(true);
    scene.show(&doc);
    scene.advance(1.0 / 60.0);
    assert!(!scene.svg().contains("draw-ink"));
    assert!(!scene.svg().contains("mask="));
}
