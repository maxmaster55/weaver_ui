//! Charts come from weaver-charts as SVG; this rasterises them with resvg
//! into egui textures, cached by content and pixel size.

use crate::theme::Theme;
use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions, Vec2 as EVec2};
use resvg::{tiny_skia, usvg};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

type Fonts = (Arc<usvg::fontdb::Database>, String);

/// The font database for a theme font (plus egui's bundled fonts as a
/// fallback, since system font paths vary), and the family name to ask for.
fn fonts(t: &Theme) -> Fonts {
    static CACHE: OnceLock<Mutex<HashMap<Option<PathBuf>, Fonts>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    cache
        .entry(t.font.clone())
        .or_insert_with(|| {
            let mut db = usvg::fontdb::Database::new();
            let mut family = None;
            if let Some(path) = &t.font {
                if let Ok(data) = std::fs::read(path) {
                    db.load_font_data(data);
                    family = db
                        .faces()
                        .next()
                        .and_then(|f| f.families.first())
                        .map(|f| f.0.clone());
                }
            }
            for data in egui::FontDefinitions::default().font_data.values() {
                db.load_font_data(data.font.to_vec());
            }
            let fallback = db
                .faces()
                .last()
                .and_then(|f| f.families.first())
                .map(|f| f.0.clone());
            let family = family.or(fallback).unwrap_or_else(|| "sans-serif".into());
            db.set_sans_serif_family(family.clone());
            (Arc::new(db), family)
        })
        .clone()
}

/// The font family charts should name, so the raster finds it.
pub fn family(t: &Theme) -> String {
    format!("{}, sans-serif", fonts(t).1)
}

/// Rasterised SVGs. Sizes are rounded to 2 px so animation does not
/// rasterise every frame; the stretch in between is invisible.
#[derive(Default)]
pub struct Raster {
    cache: RefCell<HashMap<(u64, u32, u32), TextureHandle>>,
}

impl Raster {
    pub fn texture(
        &self,
        ctx: &egui::Context,
        svg: &str,
        size: EVec2,
        t: &Theme,
    ) -> Option<TextureId> {
        let ppp = ctx.pixels_per_point();
        let q = |v: f32| (((v * ppp) / 2.0).round() as u32 * 2).clamp(2, 4096);
        let (w, h) = (q(size.x), q(size.y));
        let mut hasher = DefaultHasher::new();
        svg.hash(&mut hasher);
        let key = (hasher.finish(), w, h);
        let mut cache = self.cache.borrow_mut();
        if let Some(tex) = cache.get(&key) {
            return Some(tex.id());
        }
        let opt = usvg::Options {
            fontdb: fonts(t).0,
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(svg, &opt).ok()?;
        let mut pix = tiny_skia::Pixmap::new(w, h)?;
        let s = tree.size();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(w as f32 / s.width(), h as f32 / s.height()),
            &mut pix.as_mut(),
        );
        let img = ColorImage::from_rgba_premultiplied([w as usize, h as usize], pix.data());
        if cache.len() > 96 {
            cache.clear();
        }
        let tex = ctx.load_texture("chart", img, TextureOptions::LINEAR);
        let id = tex.id();
        cache.insert(key, tex);
        Some(id)
    }
}
