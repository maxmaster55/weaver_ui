//! Lesson windows: documents with state (formulas, rules, timers) drawn by
//! weaver-genui's own animated SVG renderer, rasterised with resvg.
//!
//! Agent tiles are drawn natively by [`crate::render`]. A lesson is a small
//! interactive program instead (a simulation, a step-through, a quiz), so
//! it needs the whole desktop catalog: sliders, steppers, choices, charts
//! and cards. The window runs the document's timers, turns clicks and
//! slider drags into presses, and keys into [`Focus`] moves, and draws
//! every frame of the [`Scene`].

use std::sync::{Arc, OnceLock};

use eframe::egui::{self, ColorImage, Event, Key as EKey, Pos2, TextureHandle, TextureOptions};
use resvg::{tiny_skia, usvg};
use weaver_genui::render::{Scene, SvgRenderer, Theme as SvgTheme};
use weaver_genui::{Activation, Document, Focus, Key, Kind};

use crate::model::Model;

/// What one lesson frame needs from the window.
pub struct Frame {
    /// Agents should be woken: an event was queued.
    pub notify: bool,
    /// Draw again soon: something moves or a timer runs.
    pub animating: bool,
    /// The height the content wants, in points.
    pub content_height: f32,
}

#[derive(Default)]
pub struct LessonView {
    scene: Option<Scene>,
    size: (f32, f32),
    revision: i64,
    last: Option<f64>,
    texture: Option<TextureHandle>,
    focus: Focus,
    /// Where the primary button went down, in document coordinates.
    press: Option<Pos2>,
    /// While dragging a slider: the y of its track.
    drag_y: Option<f32>,
}

/// Font files the renderer's themes name: Inter and Geist Mono (Rune), the
/// pixel faces, and DejaVu as a fallback. Only these are loaded, so a
/// desktop with thousands of fonts doesn't cost a second at startup.
const FACES: [&str; 8] = [
    "inter",
    "geist",
    "pixelify",
    "silkscreen",
    "vt323",
    "plex",
    "dejavusans.",
    "dejavusansmono",
];

fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from) {
        dirs.push(data.join("fonts"));
    }
    dirs.push("/usr/local/share/fonts".into());
    dirs.push("/usr/share/fonts".into());
    dirs
}

fn load_faces(db: &mut usvg::fontdb::Database, dir: &std::path::Path, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth < 4 {
            load_faces(db, &path, depth + 1);
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let font = name.ends_with(".ttf") || name.ends_with(".otf");
        if font && FACES.iter().any(|face| name.contains(face)) {
            if let Ok(data) = std::fs::read(&path) {
                db.load_font_data(data);
            }
        }
    }
}

/// The fonts lessons are drawn with.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        for dir in font_dirs() {
            load_faces(&mut db, &dir, 0);
        }
        for data in egui::FontDefinitions::default().font_data.values() {
            db.load_font_data(data.font.to_vec());
        }
        Arc::new(db)
    })
    .clone()
}

fn rasterize(svg: &str, width: u32, height: u32) -> Option<ColorImage> {
    let opt = usvg::Options {
        fontdb: fonts(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt).ok()?;
    let mut pix = tiny_skia::Pixmap::new(width, height)?;
    let s = tree.size();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(width as f32 / s.width(), height as f32 / s.height()),
        &mut pix.as_mut(),
    );
    Some(ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        pix.data(),
    ))
}

/// The SVG theme for a window style: `pixel`, `rune`, or dark for `system`.
pub fn svg_theme(style: &str) -> SvgTheme {
    match style {
        "pixel" => SvgTheme::pixel(),
        "system" => SvgTheme::dark(),
        _ => SvgTheme::rune(),
    }
}

/// The height the lesson's content needs at `width`.
fn natural_height(doc: &Document, width: f32) -> f32 {
    let layout = doc.layout(width as f64, 4000.0);
    let bottom = layout
        .iter()
        .filter(|(id, _)| **id != doc.root.id)
        .map(|(_, r)| r.y + r.height)
        .fold(0.0, f64::max);
    (bottom + 24.0) as f32
}

fn key_of(key: EKey, shift: bool) -> Option<Key> {
    Some(match key {
        EKey::Tab if shift => Key::ShiftTab,
        EKey::Tab => Key::Tab,
        EKey::Enter => Key::Enter,
        EKey::Space => Key::Space,
        EKey::Escape => Key::Escape,
        EKey::ArrowLeft => Key::Left,
        EKey::ArrowRight => Key::Right,
        EKey::ArrowUp => Key::Up,
        EKey::ArrowDown => Key::Down,
        EKey::Home => Key::Home,
        EKey::End => Key::End,
        EKey::Backspace => Key::Backspace,
        _ => return None,
    })
}

impl LessonView {
    pub fn ui(&mut self, ctx: &egui::Context, m: &mut Model, style: &str, now: f64) -> Frame {
        let mut frame = Frame {
            notify: false,
            animating: false,
            content_height: 0.0,
        };
        let bg = svg_theme(style).background;
        let fill = egui::Color32::from_hex(&bg).unwrap_or(egui::Color32::BLACK);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(fill))
            .show(ctx, |ui| {
                let area = ui.max_rect();
                let (w, h) = (
                    area.width().round().max(1.0),
                    area.height().round().max(1.0),
                );
                let Some(doc) = m.doc.as_mut() else {
                    return;
                };
                let dt = self
                    .last
                    .map_or(1.0 / 60.0, |last| (now - last).clamp(0.0, 0.1));
                self.last = Some(now);
                if self.size != (w, h) || self.scene.is_none() {
                    // A new size lays everything out again; keep it still.
                    let fresh = self.scene.is_none();
                    let mut scene =
                        Scene::new(SvgRenderer::new(w as f64, h as f64).theme(svg_theme(style)))
                            .stagger(0.07);
                    scene.show(doc);
                    if !fresh {
                        scene.settle();
                    }
                    self.scene = Some(scene);
                    self.size = (w, h);
                    self.revision = doc.revision;
                }
                let scene = self.scene.as_mut().expect("made above");

                // Timers run on the window's clock.
                if !doc.timers.is_empty() {
                    let _ = doc.tick(dt * 1000.0);
                    frame.animating = true;
                }

                // Pointer: a click presses; dragging a slider follows the pointer.
                let local = |p: Pos2| Pos2::new(p.x - area.min.x, p.y - area.min.y);
                let (pos, pressed, released, held) = ctx.input(|i| {
                    (
                        i.pointer.interact_pos().map(local),
                        i.pointer.primary_pressed(),
                        i.pointer.primary_released(),
                        i.pointer.primary_down(),
                    )
                });
                let mut activation = None;
                if pressed {
                    self.press = pos;
                    let layout = doc.layout(w as f64, h as f64);
                    self.drag_y = pos.and_then(|p| {
                        let node = doc.node_at(&layout, p.x as f64, p.y as f64)?;
                        (doc.kind_of(node) == Kind::Slider).then_some(p.y)
                    });
                    if self.drag_y.is_none()
                        && pos.is_some_and(|p| {
                            doc.node_at(&layout, p.x as f64, p.y as f64)
                                .is_none_or(|n| n.id == doc.root.id)
                        })
                    {
                        // Nothing under the pointer: move the window.
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                }
                if let (Some(y), Some(p), true) = (self.drag_y, pos, held) {
                    let layout = doc.layout(w as f64, h as f64);
                    let _ = doc.press_at(&layout, p.x as f64, y as f64);
                    frame.animating = true;
                }
                if released {
                    let click = self.drag_y.is_none()
                        && matches!((self.press, pos), (Some(a), Some(b)) if a.distance(b) < 8.0);
                    if let (true, Some(p)) = (click, pos) {
                        let layout = doc.layout(w as f64, h as f64);
                        let id = doc
                            .node_at(&layout, p.x as f64, p.y as f64)
                            .map(|n| n.id.clone())
                            .unwrap_or_default();
                        if let Ok(a) = doc.press_at(&layout, p.x as f64, p.y as f64) {
                            activation = Some((id, a));
                        }
                        // A pointer user doesn't need the focus ring.
                        self.focus.clear();
                        scene.focus(None);
                    }
                    self.press = None;
                    self.drag_y = None;
                }

                // Keys: Tab moves focus, Enter/Space press, arrows adjust.
                let events = ctx.input(|i| i.events.clone());
                for event in events {
                    let key = match event {
                        Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } => key_of(key, modifiers.shift),
                        Event::Text(text) => text.chars().next().map(Key::Char),
                        _ => None,
                    };
                    let Some(key) = key else { continue };
                    if let Ok(a) = self.focus.key(doc, key) {
                        let id = self.focus.get().unwrap_or_default().to_owned();
                        activation = Some((id, a));
                    }
                    scene.focus(self.focus.current(doc));
                }

                if doc.revision != self.revision {
                    self.revision = doc.revision;
                    scene.show(doc);
                }
                frame.content_height = natural_height(doc, w);
                frame.animating |= scene.advance(dt) || self.drag_y.is_some();

                let ppp = ctx.pixels_per_point();
                let (pw, ph) = ((w * ppp).round() as u32, (h * ppp).round() as u32);
                if let Some(image) = rasterize(&scene.svg(), pw.max(1), ph.max(1)) {
                    match &mut self.texture {
                        Some(tex) => tex.set(image, TextureOptions::LINEAR),
                        None => {
                            self.texture =
                                Some(ctx.load_texture("lesson", image, TextureOptions::LINEAR));
                        }
                    }
                }
                if let Some(tex) = &self.texture {
                    ui.painter().image(
                        tex.id(),
                        area,
                        egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                if let Some((id, a)) = activation {
                    if matches!(a, Activation::Command { .. }) {
                        m.changed();
                        frame.notify = m.lesson_activation(&id, a);
                    }
                }
            });
        frame
    }
}
