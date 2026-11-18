//! Drawing a UI in real time: the timing and geometry every renderer
//! shares, so the SVG [`Scene`](crate::render::Scene), agent windows
//! ([`TileMotion`](crate::motion::TileMotion) hosts) and your own renderer
//! draw a box the same way.
//!
//! A box is drawn over [`DRAW_SECONDS`]: a pen traces its outline, its
//! content fades in behind an edge that sweeps across, a faint sheen
//! crosses it, and the line fades once the box is filled. [`Phases::at`]
//! turns the drawing's progress (0 to 1) into those parts, and
//! [`outline`] gives the path the pen follows, with round or pixel-stepped
//! corners.
//!
//! ```
//! use weaver_genui::draw::{outline, point_along, Corners, Phases};
//!
//! let halfway = Phases::at(0.3).unwrap();
//! assert!(halfway.trace > 0.0 && halfway.trace < 1.0);
//! assert!(Phases::at(1.0).is_none()); // finished: paint the box plainly
//!
//! let path = outline(0.0, 0.0, 100.0, 40.0, 14.0, Corners::Pixel(4.0));
//! assert_eq!(point_along(&path, 0.0), (8.0, 0.0));
//! ```

/// How long drawing one box takes, in seconds: slow enough to watch the
/// pen go round.
pub const DRAW_SECONDS: f64 = 1.8;

/// The time between one box starting to draw and the next.
pub const DRAW_STAGGER: f64 = 0.14;

/// The draw-on tween: an even pace, since each phase eases itself.
#[cfg(feature = "motion")]
pub fn draw_config() -> weaver_motion::TweenConfig {
    weaver_motion::TweenConfig::new(DRAW_SECONDS).with_easing(weaver_motion::Easing::Linear)
}

/// One moment of a box being drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phases {
    /// How much of the outline is traced (0..1).
    pub trace: f64,
    /// How far across the content is revealed (0..1).
    pub reveal: f64,
    /// The content's opacity (0..1).
    pub fill: f64,
    /// The outline's opacity (0..1): it fades once the fill is in.
    pub ink: f64,
    /// Where the sheen is across the box (0..1), while it shows.
    pub shine: Option<f64>,
}

impl Phases {
    /// The phases at `progress` (0..1), or `None` once the box is finished
    /// and should be painted plainly.
    pub fn at(progress: f64) -> Option<Phases> {
        let p = progress.clamp(0.0, 1.0);
        if p >= 0.999 {
            return None;
        }
        let phase = |from: f64, to: f64| ((p - from) / (to - from)).clamp(0.0, 1.0);
        // Smoothstep inside each phase so nothing starts or stops abruptly.
        let smooth = |x: f64| x * x * (3.0 - 2.0 * x);
        let shine = phase(0.4, 1.0);
        Some(Phases {
            trace: smooth(phase(0.0, 0.6)),
            reveal: smooth(phase(0.22, 0.92)),
            fill: smooth(phase(0.18, 0.7)),
            ink: 1.0 - smooth(phase(0.68, 1.0)),
            shine: (shine > 0.0 && shine < 1.0).then_some(smooth(shine)),
        })
    }
}

/// How corners are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corners {
    /// Smooth rounded corners.
    Round,
    /// Square corners cut by one step, like pixel art scaled up. The value
    /// is the size of one art pixel; steps are one or two of them.
    Pixel(f64),
}

impl Corners {
    /// How deep a pixel corner steps for a corner of `radius` on a `w × h`
    /// box: whole art pixels, at most two, none for small radii. Always 0
    /// for round corners.
    pub fn step(self, radius: f64, w: f64, h: f64) -> f64 {
        match self {
            Corners::Round => 0.0,
            Corners::Pixel(pixel) if pixel > 0.0 => ((radius * 0.6 / pixel).floor() * pixel)
                .min(2.0 * pixel)
                .min(w / 2.0)
                .min(h / 2.0)
                .max(0.0),
            Corners::Pixel(_) => 0.0,
        }
    }
}

/// The outline of the box at (`x`, `y`) of `w × h` with corners of
/// `radius`, as a closed polygon clockwise from the top edge just after the
/// top-left corner, where SVG starts stroking. Round corners are split into
/// short segments.
pub fn outline(x: f64, y: f64, w: f64, h: f64, radius: f64, corners: Corners) -> Vec<(f64, f64)> {
    let (w, h) = (w.max(0.0), h.max(0.0));
    let (x1, y1) = (x + w, y + h);
    match corners {
        Corners::Pixel(_) => {
            let n = corners.step(radius, w, h);
            if n <= 0.0 {
                return vec![(x, y), (x1, y), (x1, y1), (x, y1)];
            }
            vec![
                (x + n, y),
                (x1 - n, y),
                (x1 - n, y + n),
                (x1, y + n),
                (x1, y1 - n),
                (x1 - n, y1 - n),
                (x1 - n, y1),
                (x + n, y1),
                (x + n, y1 - n),
                (x, y1 - n),
                (x, y + n),
                (x + n, y + n),
            ]
        }
        Corners::Round => {
            use std::f64::consts::{FRAC_PI_2, PI};
            let r = radius.max(0.0).min(w / 2.0).min(h / 2.0);
            let steps = if r > 0.0 { 8 } else { 0 };
            let corners = [
                (x1 - r, y + r, -FRAC_PI_2),
                (x1 - r, y1 - r, 0.0),
                (x + r, y1 - r, FRAC_PI_2),
                (x + r, y + r, PI),
            ];
            let mut points = Vec::with_capacity(4 * (steps + 1));
            for (cx, cy, start) in corners {
                for i in 0..=steps {
                    let a = start + FRAC_PI_2 * i as f64 / steps.max(1) as f64;
                    points.push((cx + r * a.cos(), cy + r * a.sin()));
                }
            }
            // Start on the top edge, after the top-left corner.
            points.rotate_right(1);
            points.dedup();
            points
        }
    }
}

/// The length of a closed polygon.
pub fn perimeter(points: &[(f64, f64)]) -> f64 {
    edges(points).map(|(a, b)| distance(a, b)).sum()
}

/// The point `along` the closed polygon `points` from its first point.
pub fn point_along(points: &[(f64, f64)], along: f64) -> (f64, f64) {
    let mut left = along.max(0.0);
    for (a, b) in edges(points) {
        let len = distance(a, b);
        if left <= len && len > 0.0 {
            let f = left / len;
            return (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
        }
        left -= len;
    }
    points.first().copied().unwrap_or_default()
}

/// The part of the closed polygon `points` from its start up to `along`,
/// as an open polyline: the line a pen has drawn so far.
pub fn traced(points: &[(f64, f64)], along: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let Some(&first) = points.first() else {
        return out;
    };
    out.push(first);
    let mut left = along.max(0.0);
    for (a, b) in edges(points) {
        let len = distance(a, b);
        if left > len {
            out.push(b);
            left -= len;
        } else {
            if len > 0.0 && left > 0.0 {
                let f = left / len;
                out.push((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f));
            }
            break;
        }
    }
    out
}

fn edges(points: &[(f64, f64)]) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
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
    fn phases_run_in_order_and_finish() {
        let start = Phases::at(0.0).unwrap();
        assert_eq!((start.trace, start.fill, start.ink), (0.0, 0.0, 1.0));
        let mid = Phases::at(0.5).unwrap();
        assert!(mid.trace > mid.reveal && mid.fill > 0.0);
        let late = Phases::at(0.95).unwrap();
        assert_eq!(late.trace, 1.0);
        assert!(late.ink < 0.1);
        assert_eq!(Phases::at(1.0), None);
    }

    #[test]
    fn a_pixel_outline_steps_and_is_walked_clockwise() {
        let path = outline(0.0, 0.0, 100.0, 40.0, 14.0, Corners::Pixel(4.0));
        assert_eq!(path.len(), 12);
        assert!((perimeter(&path) - 280.0).abs() < 1e-9);
        close(point_along(&path, 0.0), (8.0, 0.0));
        close(point_along(&path, 88.0), (92.0, 4.0));
        assert_eq!(traced(&path, 84.0), vec![(8.0, 0.0), (92.0, 0.0)]);
        // Small radii stay square.
        assert_eq!(
            outline(0.0, 0.0, 10.0, 10.0, 4.0, Corners::Pixel(4.0)).len(),
            4
        );
    }

    #[test]
    fn a_round_outline_starts_after_the_corner() {
        let path = outline(0.0, 0.0, 100.0, 40.0, 10.0, Corners::Round);
        close(path[0], (10.0, 0.0));
        let quarter = std::f64::consts::FRAC_PI_2 * 10.0;
        let full = 2.0 * (80.0 + 20.0) + 4.0 * quarter;
        assert!(
            (perimeter(&path) - full).abs() < 0.2,
            "{}",
            perimeter(&path)
        );
        let square = outline(0.0, 0.0, 100.0, 40.0, 0.0, Corners::Round);
        assert!((perimeter(&square) - 280.0).abs() < 1e-9);
    }
}
