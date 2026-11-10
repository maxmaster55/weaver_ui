//! Renders the README animations with the built-in renderer: a dashboard
//! document builds itself, then a patch arrives and the dashboard reflows.
//!
//! ```sh
//! cargo run --example dashboard --features svg,motion -- /tmp/frames
//! convert -delay 3 -loop 0 /tmp/frames/build-*.svg -layers Optimize assets/build.gif
//! convert -delay 3 -loop 0 /tmp/frames/patch-*.svg -layers Optimize assets/patch.gif
//! ```

use std::{env, fs, path::PathBuf};

use weaver_genui::render::{Scene, SvgRenderer, Theme};
use weaver_genui::{Catalog, Document, Patch};

const DOC: &str = include_str!("ops-dashboard.wui.json");
const PATCH: &str = include_str!("ops-dashboard.patch.json");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/frames".into()));
    fs::create_dir_all(&out)?;
    let doc = Document::from_json_with(DOC, Catalog::desktop())?;
    let renderer = SvgRenderer::new(760.0, 480.0).theme(Theme::dark());
    let dt = 1.0 / 30.0;

    // 1. The document builds itself.
    let mut scene = Scene::new(renderer.clone());
    scene.show(&doc);
    for i in 0..170 {
        scene.advance(dt);
        fs::write(out.join(format!("build-{i:04}.svg")), scene.svg())?;
    }

    // 2. A patch arrives; the dashboard reflows and the numbers glide.
    let mut patched = doc.clone();
    patched.apply(Patch::from_json(PATCH)?)?;
    let mut scene = Scene::new(renderer);
    scene.show(&doc);
    scene.settle();
    for i in 0..130 {
        if i == 15 {
            scene.show(&patched);
        }
        if i == 90 {
            scene.show(&doc);
        }
        scene.advance(dt);
        fs::write(out.join(format!("patch-{i:04}.svg")), scene.svg())?;
    }
    // 3. A still of the patched dashboard in the light theme.
    let light = SvgRenderer::new(760.0, 480.0).theme(Theme::light());
    fs::write(out.join("light.svg"), light.render(&patched))?;
    println!("wrote frames to {}", out.display());
    Ok(())
}
