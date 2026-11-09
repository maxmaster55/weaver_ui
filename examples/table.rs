//! A sortable table, recorded: sort by latency, flip the order, then new
//! data arrives and the rows spring to their places.
//!
//! cargo run --example table --features svg,motion -- /tmp/table

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer, Theme};

fn rows(data: &[(&str, &str, f64, f64)]) -> Json {
    Json::Arr(
        data.iter()
            .map(|(name, region, rps, p95)| {
                Json::Arr(vec![
                    (*name).into(),
                    (*region).into(),
                    (*rps).into(),
                    (*p95).into(),
                ])
            })
            .collect(),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/table".into()));
    fs::create_dir_all(&out)?;
    let before = [
        ("api", "eu-west", 8420.0, 112.0),
        ("auth", "eu-west", 2310.0, 48.0),
        ("billing", "us-east", 640.0, 230.0),
        ("cdn", "global", 15200.0, 9.0),
        ("search", "us-east", 3900.0, 164.0),
    ];
    let after = [
        ("api", "eu-west", 9100.0, 96.0),
        ("auth", "eu-west", 2280.0, 51.0),
        ("billing", "us-east", 700.0, 140.0),
        ("cdn", "global", 16800.0, 11.0),
        ("search", "us-east", 4400.0, 310.0),
    ];
    let mut doc = Document::new(
        "services",
        Node::new("page", "page")
            .prop("padding", 22)
            .child(
                Node::new("title", "header")
                    .prop("title", "Services")
                    .prop("subtitle", "Press a header to sort")
                    .prop("icon", "server"),
            )
            .child(
                Node::new("svc", "table")
                    .prop("columns", vec!["Service", "Region", "Req/s", "p95 ms"])
                    .prop("rows", rows(&before)),
            ),
    )
    .with_catalog(Catalog::desktop());
    doc.validate()?;

    let mut scene = Scene::new(SvgRenderer::new(620.0, 300.0).theme(Theme::dark()));
    let mut frame = 0;
    let mut run = |scene: &mut Scene, frames: usize| -> std::io::Result<()> {
        for _ in 0..frames {
            scene.advance(1.0 / 30.0);
            fs::write(out.join(format!("table-{frame:04}.svg")), scene.svg())?;
            frame += 1;
        }
        Ok(())
    };
    scene.show(&doc);
    run(&mut scene, 40)?;
    for step in 0..3 {
        match step {
            0 => drop(doc.sort_table("svc", "p95 ms")?),
            1 => drop(doc.sort_table("svc", "p95 ms")?),
            _ => doc.apply(doc.patch("data").set("svc", "rows", rows(&after)))?,
        }
        scene.show(&doc);
        run(&mut scene, 40)?;
    }
    println!("wrote {frame} frames to {}", out.display());
    Ok(())
}
