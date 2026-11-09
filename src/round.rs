//! Geometry for round displays (watches): a 240x240 design space centred
//! on the circle, and the width of the safe area at each height.

/// The design space is a 240x240 square centred on the physical circle.
pub const DESIGN_SIZE: i32 = 240;

/// The centre of the design space, in design units.
pub const CENTER: i32 = 120;

/// The visual radius of the screen, in design units.
pub const VISUAL_RADIUS: i32 = 120;

/// The conservative safe radius, in design units.
pub const SAFE_RADIUS: i32 = 104;

/// The half width of the safe chord at `y_du`, in design units.
///
/// `half_width(y) = sqrt(max(0, Rs^2 - (y - 120)^2))`.
pub fn safe_chord_half_width_du(y_du: i32) -> i32 {
    let dy = (y_du - CENTER).abs() as i64;
    let r2 = (SAFE_RADIUS as i64) * (SAFE_RADIUS as i64);
    let d2 = r2 - dy * dy;
    if d2 <= 0 {
        return 0;
    }
    isqrt(d2)
}

/// The full width of the safe chord at `y_du`, in design units.
///
/// `width(y) = 2 * sqrt(max(0, Rs^2 - (y - 120)^2))`.
pub fn safe_chord_width_du(y_du: i32) -> i32 {
    2 * safe_chord_half_width_du(y_du)
}

/// The full width of the safe chord at `y_px`, in panel pixels.
///
/// `panel_px` is the width of the round panel (480 on the Watch7 44 mm).
pub fn safe_chord_width_px(y_px: i32, panel_px: i32) -> i32 {
    if panel_px <= 0 {
        return 0;
    }
    let y_du = y_px * DESIGN_SIZE / panel_px;
    let half = safe_chord_half_width_du(y_du) as i64;
    (2 * half * panel_px as i64 / DESIGN_SIZE as i64) as i32
}

/// Integer square root, rounded down.
fn isqrt(n: i64) -> i32 {
    if n <= 0 {
        return 0;
    }
    let mut x = (n as f64).sqrt() as i64;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x as i32
}
