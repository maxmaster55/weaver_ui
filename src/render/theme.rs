//! Themes: colours, typefaces and shapes of the built-in renderer.
//!
//! Four come ready: [`Theme::rune`] (the default), [`Theme::pixel`],
//! [`Theme::dark`] and [`Theme::light`]. The Rune theme follows the look of
//! [Rune](https://github.com/anomalyco/rune): dark neutral surfaces, a blue
//! accent, rounded cards with a hairline edge, Inter and Geist Mono. The
//! pixel theme follows the
//! [Glowgrid](https://github.com/maxmaster55/pixal_design_system) design
//! system: a dark world lit by glowing accents, stepped pixel corners, hard
//! offset shadows and pixel type (Pixelify Sans for titles, Silkscreen for
//! labels, VT323 for numbers and code, IBM Plex Sans for running text).
//! The fonts are not bundled: install them, or load them on the web page
//! (they are all on Google Fonts). Without them the renderer falls back to
//! the usual sans-serif and monospace fonts.

pub use crate::draw::Corners;

/// Colours, typefaces and shapes of the built-in renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Page background.
    pub background: String,
    /// Card background.
    pub surface: String,
    /// Inset background (tracks, chips, inputs).
    pub surface_alt: String,
    /// Main text.
    pub text: String,
    /// Titles (headers, dialogs).
    pub heading: String,
    /// Secondary text.
    pub muted: String,
    /// Accent colour for selections and primary actions.
    pub accent: String,
    /// Text on the accent colour.
    pub on_accent: String,
    /// Positive state.
    pub good: String,
    /// Warning state.
    pub warn: String,
    /// Error state.
    pub bad: String,
    /// Code and terminal background.
    pub code_background: String,
    /// Code and terminal text.
    pub code_text: String,
    /// Card corner radius. With [`Corners::Pixel`] it sets how deep the
    /// corner steps are.
    pub radius: f64,
    /// Round or stepped corners.
    pub corners: Corners,
    /// How far a hard shadow falls below and right of each card, in pixels
    /// (buttons get half). 0 means no hard shadow.
    pub shadow: f64,
    /// The hard shadow's colour.
    pub shadow_color: String,
    /// A hairline around cards, if any.
    pub card_border: Option<String>,
    /// Small labels (card labels, table headers) in capitals.
    pub label_caps: bool,
    /// Font family for running text.
    pub font: String,
    /// Typefaces for titles, labels, numbers and code.
    pub faces: Faces,
    /// Chart colours.
    pub chart: weaver_charts::Theme,
}

/// The typefaces a theme uses for each role besides running text.
#[derive(Clone, Debug, PartialEq)]
pub struct Faces {
    /// Headers, dialog and chart titles.
    pub display: Face,
    /// Small labels: card labels, table headers, chips, buttons.
    pub label: Face,
    /// Big numbers: values, readouts.
    pub number: Face,
    /// Code and terminals.
    pub code: Face,
}

/// One typeface and how to set it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// Font family list, as in CSS.
    pub family: String,
    /// A weight to use whatever a component asks for, for faces that come
    /// in one weight. `None` keeps the component's weight.
    pub weight: Option<u16>,
    /// Size multiplier: some pixel faces read small at the same size.
    pub scale: f64,
    /// Average glyph width in em, for placing things after the text.
    pub width: f64,
}

impl Face {
    /// `family` at the component's weight and size.
    pub fn new(family: impl Into<String>) -> Self {
        Face {
            family: family.into(),
            weight: None,
            scale: 1.0,
            width: 0.56,
        }
    }

    /// Always set in `weight`.
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Drawn `scale` times the size a component asks for.
    pub fn scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    /// Average glyph width in em.
    pub fn width(mut self, width: f64) -> Self {
        self.width = width;
        self
    }
}

impl Faces {
    /// Every role in `family`.
    pub fn all(family: &str) -> Self {
        Faces {
            display: Face::new(family),
            label: Face::new(family),
            number: Face::new(family),
            code: Face::new("DejaVu Sans Mono, monospace").width(0.6),
        }
    }
}

const SANS: &str = "DejaVu Sans, Inter, Helvetica, Arial, sans-serif";

impl Theme {
    /// The pixel theme, after the Glowgrid design system's
    /// Ember palette: a dark violet world, orange and gold light, stepped
    /// corners and hard shadows.
    pub fn pixel() -> Self {
        let accent = "#ff8a2a";
        let pixel = |family: &str| format!("{family}, DejaVu Sans, sans-serif");
        Theme {
            background: "#0b0714".into(),
            surface: "#170d24".into(),
            surface_alt: "#2c1a35".into(),
            text: "#e9def0".into(),
            heading: "#ffd36b".into(),
            muted: "#a493b0".into(),
            accent: accent.into(),
            on_accent: "#0b0714".into(),
            good: "#7cf36b".into(),
            warn: "#ffd36b".into(),
            bad: "#ff5a4f".into(),
            code_background: "#05030a".into(),
            code_text: "#7cf36b".into(),
            radius: 14.0,
            corners: Corners::Pixel(4.0),
            shadow: 8.0,
            shadow_color: "#000000".into(),
            card_border: None,
            label_caps: true,
            font: "IBM Plex Sans, DejaVu Sans, Helvetica, Arial, sans-serif".into(),
            faces: Faces {
                display: Face::new(pixel("Pixelify Sans")).weight(700),
                label: Face::new(pixel("Silkscreen")).weight(400).width(0.72),
                number: Face::new("VT323, DejaVu Sans Mono, monospace")
                    .weight(400)
                    .scale(1.3)
                    .width(0.4),
                code: Face::new("VT323, DejaVu Sans Mono, monospace")
                    .weight(400)
                    .scale(1.3)
                    .width(0.4),
            },
            chart: weaver_charts::Theme {
                background: None,
                grid: "#241433".into(),
                axis: "#3b2a3f".into(),
                label: "#a493b0".into(),
                track: "#2c1a35".into(),
                value: "#ffd36b".into(),
                series: [accent, "#4bc6e9", "#7cf36b", "#e94bd6", "#ffd36b"]
                    .map(String::from)
                    .to_vec(),
                font: pixel("Pixelify Sans"),
            },
        }
    }

    /// Light theme with rounded corners.
    pub fn light() -> Self {
        let chart = weaver_charts::Theme::light();
        Theme {
            background: "#f2f4f8".into(),
            surface: "#ffffff".into(),
            surface_alt: "#eef1f6".into(),
            text: "#172033".into(),
            heading: "#172033".into(),
            muted: "#6b7588".into(),
            accent: "#4f6ef7".into(),
            on_accent: "#ffffff".into(),
            good: "#16a34a".into(),
            warn: "#d97706".into(),
            bad: "#dc2626".into(),
            code_background: "#0b0f17".into(),
            code_text: "#c9d4ea".into(),
            radius: 14.0,
            corners: Corners::Round,
            shadow: 0.0,
            shadow_color: "#000000".into(),
            card_border: None,
            label_caps: true,
            font: SANS.into(),
            faces: Faces::all(SANS),
            chart: weaver_charts::Theme {
                background: None,
                ..chart
            },
        }
    }

    /// Dark theme with rounded corners.
    pub fn dark() -> Self {
        let chart = weaver_charts::Theme::dark();
        Theme {
            background: "#0f1420".into(),
            surface: "#171e2d".into(),
            surface_alt: "#222b3d".into(),
            text: "#eef2fb".into(),
            heading: "#eef2fb".into(),
            muted: "#8d97ad".into(),
            accent: "#6c8cff".into(),
            on_accent: "#0f1420".into(),
            good: "#34d399".into(),
            warn: "#fbbf24".into(),
            bad: "#f87171".into(),
            chart: weaver_charts::Theme {
                background: None,
                ..chart
            },
            ..Theme::light()
        }
    }

    /// The default theme, after the look of
    /// [Rune](https://github.com/anomalyco/rune) (anomalyco), a native GPU
    /// UI framework: its dark token colours
    /// (converted from OKLCH), blue accent, 12 px rounded cards with a
    /// hairline edge and no shadow, and Inter throughout.
    pub fn rune() -> Self {
        let inter = "Inter, IBM Plex Sans, DejaVu Sans, Helvetica, Arial, sans-serif";
        let accent = "#4392f7";
        Theme {
            background: "#121314".into(),
            surface: "#1c1d20".into(),
            surface_alt: "#2f3033".into(),
            text: "#eff0f2".into(),
            heading: "#eff0f2".into(),
            muted: "#a2a5aa".into(),
            accent: accent.into(),
            on_accent: "#ffffff".into(),
            good: "#3aba6a".into(),
            warn: "#f48d2f".into(),
            bad: "#f75d59".into(),
            code_background: "#121314".into(),
            code_text: "#eff0f2".into(),
            radius: 12.0,
            corners: Corners::Round,
            shadow: 0.0,
            shadow_color: "#000000".into(),
            card_border: Some("#2a2b2e".into()),
            label_caps: false,
            font: inter.into(),
            faces: Faces {
                display: Face::new(inter).weight(600),
                label: Face::new(inter).weight(600),
                number: Face::new(inter).weight(600),
                code: Face::new("Geist Mono, DejaVu Sans Mono, monospace").width(0.6),
            },
            chart: weaver_charts::Theme {
                background: None,
                grid: "#27282b".into(),
                axis: "#2f3033".into(),
                label: "#a2a5aa".into(),
                track: "#2f3033".into(),
                value: "#eff0f2".into(),
                series: [accent, "#a473ee", "#ee5b9a", "#f48d2f", "#3aba6a"]
                    .map(String::from)
                    .to_vec(),
                font: inter.into(),
            },
        }
    }

    /// A theme by name: `"pixel"`, `"rune"`, `"dark"` or `"light"`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "pixel" => Some(Theme::pixel()),
            "rune" => Some(Theme::rune()),
            "dark" => Some(Theme::dark()),
            "light" => Some(Theme::light()),
            _ => None,
        }
    }
}

impl Theme {
    /// `label` as this theme sets small labels.
    pub fn caps(&self, label: &str) -> String {
        if self.label_caps {
            label.to_uppercase()
        } else {
            label.to_owned()
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::rune()
    }
}
