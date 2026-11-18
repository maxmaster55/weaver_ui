//! Boxes, dots and outlines in the theme's corner style: smooth rounded
//! corners, or square corners cut by one pixel step.

use std::fmt::Write as _;

use weaver_layout::Rect;

use super::theme::{Corners, Theme};
use crate::draw;

/// A box's outline, as the head of an SVG element (`rect …` or `path …`)
/// plus the polygon the drawing pen walks.
pub(super) struct Outline {
    /// The element name and geometry, without fill or stroke.
    pub head: String,
    /// The length of the outline.
    pub length: f64,
    points: Vec<(f64, f64)>,
}

impl Outline {
    /// The outline of `r` with corners of `radius` in `t`'s style.
    pub fn of(t: &Theme, r: Rect, radius: f64) -> Outline {
        let (w, h) = (r.width.max(0.0), r.height.max(0.0));
        let radius = radius.max(0.0).min(w / 2.0).min(h / 2.0);
        let points = draw::outline(r.x, r.y, w, h, radius, t.corners);
        let head = match t.corners {
            Corners::Round => format!(
                r#"rect x="{:.1}" y="{:.1}" width="{w:.1}" height="{h:.1}" rx="{radius:.1}""#,
                r.x, r.y
            ),
            Corners::Pixel(_) => {
                let mut d = String::new();
                for (i, (x, y)) in points.iter().enumerate() {
                    let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { "L" });
                }
                d.push('Z');
                format!(r#"path d="{d}""#)
            }
        };
        Outline {
            head,
            length: draw::perimeter(&points),
            points,
        }
    }

    /// The point `distance` along the outline, clockwise from its start.
    pub fn point_at(&self, distance: f64) -> (f64, f64) {
        draw::point_along(&self.points, distance)
    }
}

/// A filled box with corners of `radius`.
pub(super) fn fill(svg: &mut String, t: &Theme, r: Rect, radius: f64, color: &str) {
    let head = Outline::of(t, r, radius).head;
    let _ = write!(svg, r#"<{head} fill="{color}"/>"#);
}

/// A filled box sitting on the theme's hard shadow, `depth` of the full
/// shadow (1 for cards, 0.5 for buttons).
pub(super) fn raised(svg: &mut String, t: &Theme, r: Rect, radius: f64, color: &str, depth: f64) {
    let offset = (t.shadow * depth).round();
    if offset > 0.0 {
        let below = Rect::new(r.x + offset, r.y + offset, r.width, r.height);
        fill(svg, t, below, radius, &t.shadow_color);
    }
    match t.card_border.as_deref().filter(|_| depth >= 1.0) {
        Some(border) => {
            let head = Outline::of(t, r, radius).head;
            let _ = write!(svg, r#"<{head} fill="{color}" stroke="{border}"/>"#);
        }
        None => fill(svg, t, r, radius, color),
    }
}

/// A dot of `radius` centred on (`x`, `y`): round, or a square pixel.
pub(super) fn dot(svg: &mut String, t: &Theme, x: f64, y: f64, radius: f64, attrs: &str) {
    match t.corners {
        Corners::Round => {
            let _ = write!(
                svg,
                r#"<circle cx="{x:.1}" cy="{y:.1}" r="{radius:.1}" {attrs}/>"#
            );
        }
        Corners::Pixel(_) => {
            let _ = write!(
                svg,
                r#"<rect x="{:.1}" y="{:.1}" width="{s:.1}" height="{s:.1}" {attrs}/>"#,
                x - radius,
                y - radius,
                s = 2.0 * radius
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close((x, y): (f64, f64), (ex, ey): (f64, f64)) {
        assert!(
            (x - ex).abs() < 1e-6 && (y - ey).abs() < 1e-6,
            "({x}, {y}) != ({ex}, {ey})"
        );
    }

    #[test]
    fn pixel_corners_step_in_whole_pixels() {
        let t = Theme::pixel();
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        // A card corner steps two art pixels (8 px); the outline is as
        // long as the box's perimeter, since steps only move the corner.
        let card = Outline::of(&t, r, 14.0);
        assert!(card
            .head
            .starts_with("path d=\"M8.0 0.0L92.0 0.0L92.0 8.0L100.0 8.0"));
        assert!((card.length - 280.0).abs() < 1e-9);
        close(card.point_at(0.0), (8.0, 0.0));
        close(card.point_at(84.0 + 4.0), (92.0, 4.0));
        close(card.point_at(280.0), (8.0, 0.0));
        // Small radii stay square.
        assert!(Outline::of(&t, r, 4.0)
            .head
            .starts_with("path d=\"M0.0 0.0L100.0 0.0"));
    }

    #[test]
    fn hard_shadows_sit_below_and_right() {
        let mut svg = String::new();
        raised(
            &mut svg,
            &Theme::pixel(),
            Rect::new(0.0, 0.0, 40.0, 20.0),
            0.0,
            "red",
            1.0,
        );
        assert!(svg
            .starts_with(r##"<path d="M8.0 8.0L48.0 8.0L48.0 28.0L8.0 28.0Z" fill="#000000"/>"##));
        let mut flat = String::new();
        raised(
            &mut flat,
            &Theme::dark(),
            Rect::new(0.0, 0.0, 40.0, 20.0),
            4.0,
            "red",
            1.0,
        );
        assert_eq!(flat.matches("<rect").count(), 1);
    }
}
