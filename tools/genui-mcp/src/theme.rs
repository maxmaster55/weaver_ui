//! The theme for genui windows.
//!
//! Sources, first match wins:
//! 1. `WEAVER_GENUI_THEME=/path/theme.json`: a flat JSON object of role
//!    colours (`bg`, `surface`, `raised`, `line`, `text`, `text-soft`,
//!    `accent`, `on-accent`, `ok`, `working`, `attention`, `fault`), plus
//!    optional `radius-scale`, `border`, `font`, `heading-font`, `mono-font`.
//!    Dyehouse's resolved JSON can be reduced to this.
//! 2. The style: `WEAVER_GENUI_STYLE`, else the first word of
//!    `~/.config/weaver-genui/style`:
//!    - `rune` (the default): weaver-genui's `Theme::rune()`, after Rune
//!      (anomalyco/rune): dark neutral surfaces, a blue accent, rounded
//!      cards with a hairline edge, Inter and Geist Mono, and every box
//!      drawn on by a pen when it appears.
//!    - `pixel`: the pixel-art look, the same as the SVG renderer's
//!      `Theme::pixel()`: Glowgrid colours, stepped corners, hard shadows,
//!      Pixelify Sans / Silkscreen / VT323 / IBM Plex Sans.
//!    - `system`: follow the desktop. Noctalia
//!      (`~/.config/noctalia/config.toml`): the active palette under
//!      `[theme]`, `[shell] font_family` and `corner_radius_scale`, the panel
//!      border width, `[shell.animation] enabled`, and the font the desktop
//!      widgets use most for headings; without Noctalia, a neutral dark
//!      theme.
//!
//! Windows poll the source files and restyle live when they change.

use eframe::egui::Color32;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
pub use weaver_genui::draw::Corners;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Where it came from, for the window's tooltip and logs.
    pub name: String,
    pub bg: Color32,
    pub inset: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    /// Titles.
    pub heading: Color32,
    pub soft: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub ok: Color32,
    pub working: Color32,
    pub attention: Color32,
    pub fault: Color32,
    /// Multiplies every corner radius (0 = square).
    pub radius: f32,
    /// Border width for controls and insets.
    pub border: f32,
    /// Motion on (false when the desktop turned animation off).
    pub motion: bool,
    /// Boxes appear drawn by a pen (outline traced, then content revealed).
    pub drawing: bool,
    /// Round or pixel-stepped corners for cards and buttons.
    pub corners: Corners,
    /// Content tiles sit on cards of this colour (`None`: no cards).
    pub card: Option<Color32>,
    /// A hairline around cards.
    pub card_border: Option<Color32>,
    /// Hard shadow offset under cards, px (buttons get half); 0 for none.
    pub shadow: f32,
    pub shadow_color: Color32,
    pub font: Option<PathBuf>,
    pub heading_font: Option<PathBuf>,
    /// Small labels and buttons (falls back to the body font).
    pub label_font: Option<PathBuf>,
    /// Big numbers (falls back to the heading font).
    pub number_font: Option<PathBuf>,
    /// Number size multiplier (pixel number faces read small).
    pub number_scale: f32,
    pub mono_font: Option<PathBuf>,
    /// Files whose change triggers a reload, with their mtimes.
    pub sources: Vec<(PathBuf, Option<SystemTime>)>,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: "fallback".into(),
            bg: rgb(0x1b, 0x1e, 0x25),
            inset: rgb(0x14, 0x16, 0x1b),
            raised: rgb(0x2a, 0x2e, 0x38),
            line: rgb(0x3d, 0x42, 0x4f),
            text: rgb(0xe6, 0xe8, 0xee),
            heading: rgb(0xe6, 0xe8, 0xee),
            soft: rgb(0x9a, 0xa0, 0xad),
            accent: rgb(0x6d, 0x8c, 0xff),
            on_accent: Color32::WHITE,
            ok: rgb(0x46, 0xc9, 0x8b),
            working: rgb(0x6d, 0x8c, 0xff),
            attention: rgb(0xf0, 0xa5, 0x4a),
            fault: rgb(0xff, 0x6b, 0x6b),
            radius: 1.0,
            border: 1.0,
            motion: true,
            drawing: false,
            corners: Corners::Round,
            card: None,
            card_border: None,
            shadow: 0.0,
            shadow_color: Color32::BLACK,
            font: None,
            heading_font: None,
            label_font: None,
            number_font: None,
            number_scale: 1.0,
            mono_font: None,
            sources: Vec::new(),
        }
    }
}

/// A `#rrggbb` colour from weaver-genui's theme.
fn genui(c: &str) -> Color32 {
    hex(c).unwrap_or(Color32::from_rgb(255, 0, 255))
}

impl Theme {
    /// weaver-genui's own look: the colours of its SVG renderer's
    /// `Theme::pixel()` (Glowgrid), stepped corners, hard shadows, cards,
    /// pixel type and the draw-on entrance.
    pub fn pixel() -> Theme {
        let g = weaver_genui::render::Theme::pixel();
        Theme::from_genui(&g)
    }

    /// Rune's look (anomalyco/rune), the default: weaver-genui's
    /// `Theme::rune()` colours, rounded cards with a hairline edge, Inter.
    pub fn rune() -> Theme {
        let g = weaver_genui::render::Theme::rune();
        Theme {
            name: "rune".into(),
            line: genui("#2f3033"),
            working: genui(&g.accent),
            radius: (g.radius / 14.0) as f32,
            border: 1.0,
            font: font_file("Inter"),
            heading_font: font_file("Inter"),
            label_font: font_file("Inter"),
            number_font: font_file("Inter"),
            number_scale: 1.0,
            mono_font: font_file("Geist Mono").or_else(|| font_file("DejaVu Sans Mono")),
            ..Theme::from_genui(&g)
        }
    }

    /// Colours, corners, shadow and cards from one of weaver-genui's SVG
    /// themes, with the pixel fonts.
    fn from_genui(g: &weaver_genui::render::Theme) -> Theme {
        Theme {
            name: "pixel".into(),
            bg: genui(&g.background),
            inset: genui(&g.code_background),
            raised: genui(&g.surface_alt),
            line: genui("#3b2a3f"),
            text: genui(&g.text),
            heading: genui(&g.heading),
            soft: genui(&g.muted),
            accent: genui(&g.accent),
            on_accent: genui(&g.on_accent),
            ok: genui(&g.good),
            working: genui("#4bc6e9"),
            attention: genui(&g.warn),
            fault: genui(&g.bad),
            radius: 0.0,
            border: 2.0,
            motion: true,
            drawing: true,
            corners: g.corners,
            card: Some(genui(&g.surface)),
            card_border: g.card_border.as_deref().and_then(hex),
            shadow: g.shadow as f32,
            shadow_color: genui(&g.shadow_color),
            font: font_file("IBM Plex Sans"),
            heading_font: font_file("Pixelify Sans"),
            label_font: font_file("Silkscreen"),
            number_font: font_file("VT323"),
            number_scale: 1.3,
            mono_font: font_file("VT323"),
            sources: Vec::new(),
        }
    }
}

/// The style asked for: `WEAVER_GENUI_STYLE`, else the first word of
/// `~/.config/weaver-genui/style`, else `rune`.
pub fn style() -> (String, Option<(PathBuf, Option<SystemTime>)>) {
    if let Ok(style) = std::env::var("WEAVER_GENUI_STYLE") {
        return (style.trim().to_lowercase(), None);
    }
    let path = config_home().join("weaver-genui").join("style");
    let chosen = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.split_whitespace().next().map(str::to_lowercase));
    let when = mtime(&path);
    (chosen.unwrap_or_else(|| "rune".into()), Some((path, when)))
}

/// `#rrggbb` (or `#rrggbbaa`, alpha ignored).
pub fn hex(s: &str) -> Option<Color32> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 && s.len() != 8 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    Some(rgb(byte(0)?, byte(2)?, byte(4)?))
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The file `fc-match` picks for a font family, if it is installed under
/// that family name (not a fallback).
pub fn font_file(family: &str) -> Option<PathBuf> {
    let out = std::process::Command::new("fc-match")
        // `--` so a family name starting with `-` is not read as a flag.
        .args(["-f", "%{family}\n%{file}", "--", family])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let families = lines.next()?.to_lowercase();
    let file = lines.next()?;
    let wanted = family.to_lowercase();
    if !families.split(',').any(|f| f.trim() == wanted) {
        return None;
    }
    let path = PathBuf::from(file);
    let ext = path.extension()?.to_str()?.to_lowercase();
    (ext == "ttf" || ext == "otf").then_some(path)
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

impl Theme {
    /// Loads the theme (see the module docs).
    pub fn load() -> Theme {
        if let Some(path) = std::env::var_os("WEAVER_GENUI_THEME").map(PathBuf::from) {
            if let Some(theme) = Theme::from_json_file(&path) {
                return theme;
            }
        }
        let (style, source) = style();
        let mut theme = match style.as_str() {
            "system" => Theme::system(),
            "pixel" => Theme::pixel(),
            _ => Theme::rune(),
        };
        // A change to the style file restyles open windows.
        theme.sources.extend(source);
        theme
    }

    /// The desktop's theme: Noctalia, else a neutral dark one.
    pub fn system() -> Theme {
        let noctalia = config_home().join("noctalia");
        if let Some(theme) = Theme::from_noctalia(&noctalia) {
            return theme;
        }
        Theme {
            sources: vec![(
                noctalia.join("config.toml"),
                mtime(&noctalia.join("config.toml")),
            )],
            ..Theme::default()
        }
    }

    /// Whether a source file changed since this theme was loaded.
    pub fn stale(&self) -> bool {
        self.sources.iter().any(|(path, when)| mtime(path) != *when)
    }

    fn from_json_file(path: &Path) -> Option<Theme> {
        let text = std::fs::read_to_string(path).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let c = |k: &str| v.get(k).and_then(Value::as_str).and_then(hex);
        let d = Theme::default();
        let font = |k: &str| v.get(k).and_then(Value::as_str).and_then(font_file);
        Some(Theme {
            name: format!("theme file {}", path.display()),
            bg: c("surface").or(c("bg")).unwrap_or(d.bg),
            inset: c("bg").unwrap_or(d.inset),
            raised: c("raised").unwrap_or(d.raised),
            line: c("line").unwrap_or(d.line),
            text: c("text").unwrap_or(d.text),
            heading: c("heading").or(c("text")).unwrap_or(d.text),
            soft: c("text-soft").unwrap_or(d.soft),
            accent: c("accent").unwrap_or(d.accent),
            on_accent: c("on-accent").unwrap_or(d.on_accent),
            ok: c("ok").unwrap_or(d.ok),
            working: c("working").or(c("accent")).unwrap_or(d.working),
            attention: c("attention").unwrap_or(d.attention),
            fault: c("fault").unwrap_or(d.fault),
            radius: v
                .get("radius-scale")
                .and_then(Value::as_f64)
                .map_or(1.0, |r| r.clamp(0.0, 4.0) as f32),
            border: v
                .get("border")
                .and_then(Value::as_f64)
                .map_or(1.0, |b| b.clamp(0.0, 4.0) as f32),
            motion: v.get("motion").and_then(Value::as_bool).unwrap_or(true),
            font: font("font"),
            heading_font: font("heading-font"),
            mono_font: font("mono-font"),
            sources: vec![(path.to_path_buf(), mtime(path))],
            ..d
        })
    }

    fn from_noctalia(dir: &Path) -> Option<Theme> {
        let config_path = dir.join("config.toml");
        let config: toml::Table =
            toml::from_str(&std::fs::read_to_string(&config_path).ok()?).ok()?;
        let get = |path: &[&str]| -> Option<&toml::Value> {
            let mut v = config.get(path[0])?;
            for key in &path[1..] {
                v = v.get(key)?;
            }
            Some(v)
        };
        let s = |path: &[&str]| get(path).and_then(|v| v.as_str()).map(str::to_string);
        let f = |path: &[&str]| {
            get(path).and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        };
        let palette_name = s(&["theme", "custom_palette"])?;
        // A palette name, not a path: stay inside palettes/.
        if palette_name.is_empty()
            || palette_name.contains(['/', '\\'])
            || palette_name.starts_with('.')
        {
            return None;
        }
        let mode = s(&["theme", "mode"]).unwrap_or_else(|| "dark".into());
        let palette_path = dir.join("palettes").join(format!("{palette_name}.json"));
        let palette: Value =
            serde_json::from_str(&std::fs::read_to_string(&palette_path).ok()?).ok()?;
        let p = palette.get(&mode).or_else(|| palette.get("dark"))?;
        let c = |k: &str| p.get(k).and_then(Value::as_str).and_then(hex);
        let term = |group: &str, k: &str| {
            p.get("terminal")
                .and_then(|t| t.get(group))
                .and_then(|g| g.get(k))
                .and_then(Value::as_str)
                .and_then(hex)
        };
        let term_top = |k: &str| {
            p.get("terminal")
                .and_then(|t| t.get(k))
                .and_then(Value::as_str)
                .and_then(hex)
        };
        let d = Theme::default();

        // Headings use the font the desktop widgets use most (Glowgrid:
        // Silkscreen); body text uses the shell font.
        let body_family = s(&["shell", "font_family"]);
        let mut counts: HashMap<String, usize> = HashMap::new();
        if let Some(widgets) = get(&["desktop_widgets", "widget"]).and_then(|w| w.as_table()) {
            for widget in widgets.values() {
                if let Some(fam) = widget
                    .get("settings")
                    .and_then(|s| s.get("font_family"))
                    .and_then(|f| f.as_str())
                {
                    *counts.entry(fam.to_string()).or_default() += 1;
                }
            }
        }
        let heading_family = counts
            .into_iter()
            .filter(|(fam, _)| Some(fam) != body_family.as_ref())
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(fam, _)| fam);

        Some(Theme {
            name: format!("noctalia {palette_name} ({mode})"),
            bg: c("mSurface").unwrap_or(d.bg),
            inset: term_top("background").unwrap_or(d.inset),
            raised: c("mSurfaceVariant").unwrap_or(d.raised),
            line: c("mOutline").unwrap_or(d.line),
            text: c("mOnSurface").unwrap_or(d.text),
            heading: c("mOnSurface").unwrap_or(d.text),
            soft: c("mOnSurfaceVariant").unwrap_or(d.soft),
            accent: c("mPrimary").unwrap_or(d.accent),
            on_accent: c("mOnPrimary").unwrap_or(d.on_accent),
            ok: term("normal", "green").unwrap_or(d.ok),
            working: c("mSecondary").unwrap_or(d.working),
            attention: term("normal", "yellow")
                .or(c("mOnHover"))
                .unwrap_or(d.attention),
            fault: c("mError").unwrap_or(d.fault),
            radius: f(&["shell", "corner_radius_scale"]).map_or(1.0, |r| r.clamp(0.0, 4.0) as f32),
            border: f(&["shell", "panel", "border_width"])
                .map_or(1.0, |b| b.clamp(1.0, 4.0) as f32),
            motion: get(&["shell", "animation", "enabled"])
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            font: body_family.as_deref().and_then(font_file),
            heading_font: heading_family.as_deref().and_then(font_file),
            mono_font: None,
            sources: vec![
                (config_path.clone(), mtime(&config_path)),
                (palette_path.clone(), mtime(&palette_path)),
            ],
            ..d
        })
    }

    /// egui font definitions: body font first in Proportional, the heading
    /// font as the `heading` family; egui's own fonts stay as fallbacks
    /// (they carry the symbols the renderer draws).
    pub fn fonts(&self) -> eframe::egui::FontDefinitions {
        use eframe::egui::{FontData, FontDefinitions, FontFamily};
        let mut defs = FontDefinitions::default();
        let add =
            |name: &str, path: &Option<PathBuf>, family: FontFamily, defs: &mut FontDefinitions| {
                if let Some(bytes) = path.as_ref().and_then(|p| std::fs::read(p).ok()) {
                    defs.font_data
                        .insert(name.into(), FontData::from_owned(bytes));
                    defs.families
                        .entry(family)
                        .or_default()
                        .insert(0, name.into());
                    true
                } else {
                    false
                }
            };
        add(
            "theme-body",
            &self.font,
            FontFamily::Proportional,
            &mut defs,
        );
        add(
            "theme-mono",
            &self.mono_font,
            FontFamily::Monospace,
            &mut defs,
        );
        let proportional = defs
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        // Each role falls back to the body font (then egui's own).
        for (family, name, path) in [
            ("heading", "theme-heading", &self.heading_font),
            ("label", "theme-label", &self.label_font),
            ("number", "theme-number", &self.number_font),
        ] {
            let family = FontFamily::Name(family.into());
            defs.families.insert(family.clone(), proportional.clone());
            add(name, path, family, &mut defs);
        }
        defs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_parse() {
        assert_eq!(hex("#ff8a2a"), Some(rgb(0xff, 0x8a, 0x2a)));
        assert_eq!(hex("#ff8a2aff"), Some(rgb(0xff, 0x8a, 0x2a)));
        assert_eq!(hex("ff8a2a"), None);
        assert_eq!(hex("#ff8a2"), None);
        assert_eq!(hex("#gg8a2a"), None);
    }

    #[test]
    fn noctalia_config_maps_to_roles() {
        let dir = std::env::temp_dir().join(format!("genui-theme-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("palettes")).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[shell]\ncorner_radius_scale = 0.0\nfont_family = \"No Such Font Family\"\n[shell.panel]\nborder_width = 2.0\n[shell.animation]\nenabled = false\n[theme]\ncustom_palette = \"p\"\nmode = \"dark\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("palettes/p.json"),
            r##"{"dark":{"mPrimary":"#ff8a2a","mSurface":"#170d24","mOnSurface":"#e9def0","mError":"#ff5f5f",
               "terminal":{"background":"#0b0714","normal":{"green":"#7cf36b","yellow":"#ffd36b"}}}}"##,
        )
        .unwrap();
        let t = Theme::from_noctalia(&dir).unwrap();
        assert_eq!(t.accent, rgb(0xff, 0x8a, 0x2a));
        assert_eq!(t.bg, rgb(0x17, 0x0d, 0x24));
        assert_eq!(t.inset, rgb(0x0b, 0x07, 0x14));
        assert_eq!(t.ok, rgb(0x7c, 0xf3, 0x6b));
        assert_eq!(t.radius, 0.0);
        assert_eq!(t.border, 2.0);
        assert!(!t.motion);
        assert!(
            t.font.is_none(),
            "an uninstalled family must not fall back silently"
        );
        assert!(!t.stale());
        std::fs::write(
            dir.join("palettes/p.json"),
            r##"{"dark":{"mPrimary":"#000000"}}"##,
        )
        .unwrap();
        // mtime granularity can hide a same-second rewrite; force a change.
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(dir.join("palettes/p.json"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(t.stale());
        std::fs::remove_dir_all(&dir).ok();
    }
}
