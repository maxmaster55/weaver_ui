//! The same dashboard in every built-in theme, as stills, plus the drawing
//! animation in one theme.
//!
//! cargo run --example themes --features svg,motion -- /tmp/themes [rune]
//! (writes pixel.svg, rune.svg, dark.svg, light.svg and <theme>-NNNN.svg)

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer, Theme};

const DOC: &str = include_str!("ops-dashboard.wui.json");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "target/themes".into()));
    let animate = args.next().unwrap_or_else(|| "rune".into());
    fs::create_dir_all(&out)?;
    let doc = Document::from_json_with(DOC, Catalog::desktop())?;
    for name in ["pixel", "rune", "dark", "light"] {
        let theme = Theme::named(name).expect("a built-in theme");
        let svg = SvgRenderer::new(760.0, 480.0).theme(theme).render(&doc);
        fs::write(out.join(format!("{name}.svg")), svg)?;
    }
    let theme = Theme::named(&animate).ok_or("unknown theme")?;
    let mut scene = Scene::new(SvgRenderer::new(760.0, 480.0).theme(theme));
    scene.show(&doc);
    for i in 0..170 {
        scene.advance(1.0 / 30.0);
        fs::write(out.join(format!("{animate}-{i:04}.svg")), scene.svg())?;
    }
    println!("wrote themes to {}", out.display());
    Ok(())
}
