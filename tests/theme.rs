#![cfg(feature = "svg")]
//! The built-in themes.

use weaver_genui::render::{Corners, SvgRenderer, Theme};
use weaver_genui::{Document, Node};

fn card() -> Document {
    Document::new(
        "d",
        Node::new("page", "page")
            .child(Node::new("title", "header").prop("title", "Server"))
            .child(
                Node::new("cpu", "value")
                    .prop("label", "CPU")
                    .prop("value", 41),
            ),
    )
}

#[test]
fn the_default_theme_is_rune() {
    assert_eq!(Theme::default(), Theme::rune());
    let svg = SvgRenderer::new(400.0, 240.0).render(&card());
    // Inter, rounded cards with a hairline edge, no pixel type.
    assert!(svg.contains("Inter"), "{svg}");
    assert!(
        svg.contains("rx=\"12.0\"") || svg.contains("rx=\"14.0\""),
        "{svg}"
    );
    assert!(svg.contains("stroke="));
    assert!(!svg.contains("Pixelify"));
}

#[test]
fn the_pixel_theme_is_stepped_with_hard_shadows() {
    let svg = SvgRenderer::new(400.0, 240.0)
        .theme(Theme::pixel())
        .render(&card());
    assert!(svg.contains("Pixelify Sans"), "{svg}");
    assert!(svg.contains("VT323"));
    assert!(svg.contains(r##"fill="#000000""##));
    assert!(!svg.contains("rx="));
}

#[test]
fn the_rounded_themes_stay_rounded() {
    for theme in [Theme::dark(), Theme::light()] {
        assert_eq!(theme.corners, Corners::Round);
        let svg = SvgRenderer::new(400.0, 240.0).theme(theme).render(&card());
        assert!(svg.contains("rx=\"14.0\""));
        assert!(!svg.contains("Pixelify"));
    }
}

#[test]
fn themes_are_found_by_name() {
    assert_eq!(Theme::named("pixel"), Some(Theme::pixel()));
    assert_eq!(Theme::named("dark"), Some(Theme::dark()));
    assert_eq!(Theme::named("light"), Some(Theme::light()));
    assert_eq!(Theme::named("neon"), None);
}
