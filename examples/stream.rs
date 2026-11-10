//! A model "typing" a dashboard, recorded: the reply arrives a few
//! characters at a time, `DocumentStream` turns each prefix into a valid
//! document, and the `Scene` animates every node in as soon as it is
//! complete.
//!
//! cargo run --example stream --features svg,motion -- /tmp/stream

use std::{env, fs, path::PathBuf};

use weaver_genui::render::{Scene, SvgRenderer, Theme};
use weaver_genui::{Catalog, DocumentStream};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/stream".into()));
    fs::create_dir_all(&out)?;
    let reply: Vec<char> = include_str!("ops-dashboard.wui.json").chars().collect();

    let mut stream = DocumentStream::with_catalog(Catalog::desktop());
    let mut scene = Scene::new(SvgRenderer::new(760.0, 480.0).theme(Theme::dark()));
    let mut frame = 0;
    // About 30 characters a frame, like a fast model.
    for chunk in reply.chunks(30) {
        if let Some(doc) = stream.push(&chunk.iter().collect::<String>()) {
            scene.show(doc);
        }
        scene.advance(1.0 / 30.0);
        // Nothing to draw until the root node has arrived.
        if stream.document().is_some() {
            fs::write(out.join(format!("stream-{frame:04}.svg")), scene.svg())?;
            frame += 1;
        }
    }
    while scene.advance(1.0 / 30.0) || frame % 30 != 0 {
        fs::write(out.join(format!("stream-{frame:04}.svg")), scene.svg())?;
        frame += 1;
    }
    for _ in 0..45 {
        fs::write(out.join(format!("stream-{frame:04}.svg")), scene.svg())?;
        frame += 1;
    }
    stream.finish()?;
    println!("wrote {frame} frames to {}", out.display());
    Ok(())
}
