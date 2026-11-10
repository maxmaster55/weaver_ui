//! Boxes, dots and outlines in the theme's corner style: smooth rounded
//! corners, or square corners cut by one pixel step.

use std::fmt::Write as _;

use weaver_layout::Rect;

use super::theme::{Corners, Theme};

/// A box's outline, as the head of an SVG element (`rect …` or `path …`)
/// plus what is needed to walk along it.
pub(super) struct Outline {
    /// The element name and geometry, without fill or stroke.
    pub head: String,
    /// The length of the outline.
    pub length: f64,
    kind: Walk,
}

enum Walk {
    /// A rounded rectangle and its corner radius.
    Round(Rect, f64),
    /// A closed polygon, starting where SVG starts stroking it.
    Points(Vec<(f64, f64)>),
}

impl Outline {
    /// The outline of `r` with corners of `radius` in `t`'s style.
    pub fn of(t: &Theme, r: Rect, radius: f64) -> Outline {
        let (w, h) = (r.width.max(0.0), r.height.max(0.0));
        let radius = radius.max(0.0).min(w / 2.0).min(h / 2.0);
        match t.corners {
            Corners::Round => Outline {
                head: format!(
                    r#"rect x="{:.1}" y="{:.1}" width="{w:.1}" height="{h:.1}" rx="{radius:.1}""#,
                    r.x, r.y
                ),
                length: 2.0 * (w + h) - (8.0 - 2.0 * std::f64::consts::PI) * radius,
                kind: Walk::Round(r, radius),
            },
            Corners::Pixel(pixel) => {
                let points = stepped(r, step(pixel, radius, w, h));
                let mut d = String::new();
                for (i, (x, y)) in points.iter().enumerate() {
                    let _ = write!(d, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { "L" });
                }
                d.push('Z');
                let length = points
                    .iter()
                    .zip(points.iter().cycle().skip(1))
                    .map(|(a, b)| (b.0 - a.0).abs() + (b.1 - a.1).abs())
                    .sum();
                Outline {
                    head: format!(r#"path d="{d}""#),
                    length,
                    kind: Walk::Points(points),
                }
            }
        }
    }

    /// The point `distance` along the outline, clockwise from its start.
    pub fn point_at(&self, distance: f64) -> (f64, f64) {
        match &self.kind {
            Walk::Round(r, radius) => point_on_outline(*r, *radius, distance),
            Walk::Points(points) => {
                let mut left = distance.max(0.0);
                for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                    let len = (b.0 - a.0).abs() + (b.1 - a.1).abs();
                    if left <= len && len > 0.0 {
                        let f = left / len;
                        return (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                    }
                    left -= len;
                }
                points.first().copied().unwrap_or_default()
            }
        }
    }
}

/// How deep a pixel corner steps for a corner of `radius`: a whole number
/// of art pixels, at most two, and none for small radii.
fn step(pixel: f64, radius: f64, w: f64, h: f64) -> f64 {
    if pixel <= 0.0 {
        return 0.0;
    }
    ((radius * 0.6 / pixel).floor() * pixel)
        .min(2.0 * pixel)
        .min(w / 2.0)
        .min(h / 2.0)
        .max(0.0)
}

/// The corners of `r` with each corner cut by one square step of `n`,
/// clockwise from the top edge.
fn stepped(r: Rect, n: f64) -> Vec<(f64, f64)> {
    let (x0, y0) = (r.x, r.y);
    let (x1, y1) = (r.x + r.width.max(0.0), r.y + r.height.max(0.0));
    if n <= 0.0 {
        return vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    }
    vec![
        (x0 + n, y0),
        (x1 - n, y0),
        (x1 - n, y0 + n),
        (x1, y0 + n),
        (x1, y1 - n),
        (x1 - n, y1 - n),
        (x1 - n, y1),
        (x0 + n, y1),
        (x0 + n, y1 - n),
        (x0, y1 - n),
        (x0, y0 + n),
        (x0 + n, y0 + n),
    ]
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
    fill(svg, t, r, radius, color);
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

/// The point `distance` along a rounded rectangle's outline, starting where
/// SVG starts stroking a `<rect>`: the top edge, just after the top-left
/// corner, going clockwise.
pub(super) fn point_on_outline(r: Rect, radius: f64, distance: f64) -> (f64, f64) {
    use std::f64::consts::FRAC_PI_2;
    let (w, h) = (
        (r.width - 2.0 * radius).max(0.0),
        (r.height - 2.0 * radius).max(0.0),
    );
    let arc = FRAC_PI_2 * radius;
    let corners = [
        (r.x + r.width - radius, r.y + radius, -FRAC_PI_2),
        (r.x + r.width - radius, r.y + r.height - radius, 0.0),
        (r.x + radius, r.y + r.height - radius, FRAC_PI_2),
        (r.x + radius, r.y + radius, std::f64::consts::PI),
    ];
    let edges = [
        ((r.x + radius, r.y), (1.0, 0.0), w),
        ((r.x + r.width, r.y + radius), (0.0, 1.0), h),
        ((r.x + r.width - radius, r.y + r.height), (-1.0, 0.0), w),
        ((r.x, r.y + r.height - radius), (0.0, -1.0), h),
    ];
    let mut left = distance.max(0.0);
    for i in 0..4 {
        let ((sx, sy), (dx, dy), len) = edges[i];
        if left <= len {
            return (sx + dx * left, sy + dy * left);
        }
        left -= len;
        if left <= arc && arc > 0.0 {
            let (cx, cy, start) = corners[i];
            let angle = start + left / radius;
            return (cx + radius * angle.cos(), cy + radius * angle.sin());
        }
        left -= arc;
    }
    (r.x + radius, r.y)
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
    fn the_pen_walks_a_rounded_outline_clockwise() {
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        // Square corners: the perimeter is 280.
        close(point_on_outline(r, 0.0, 0.0), (0.0, 0.0));
        close(point_on_outline(r, 0.0, 100.0), (100.0, 0.0));
        close(point_on_outline(r, 0.0, 140.0), (100.0, 40.0));
        close(point_on_outline(r, 0.0, 240.0), (0.0, 40.0));
        // Rounded: start after the corner, and pass through the arc.
        close(point_on_outline(r, 10.0, 0.0), (10.0, 0.0));
        let quarter = std::f64::consts::FRAC_PI_2 * 10.0;
        close(point_on_outline(r, 10.0, 80.0 + quarter), (100.0, 10.0));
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
