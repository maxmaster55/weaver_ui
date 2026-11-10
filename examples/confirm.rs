//! A destructive button that asks first, recorded: press "Remove all" (it
//! turns red and asks), press again (the rows go), then undo brings them
//! back.
//!
//! cargo run --example confirm --features svg,motion -- /tmp/confirm

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer, Theme};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(
        env::args()
            .nth(1)
            .unwrap_or_else(|| "target/confirm".into()),
    );
    fs::create_dir_all(&out)?;
    let row = |name: &str, region: &str, p95: f64| -> Json {
        Json::Arr(vec![name.into(), region.into(), p95.into()])
    };
    let rows = Json::from(vec![
        row("api", "eu-west", 112.0),
        row("auth", "eu-west", 48.0),
        row("billing", "us-east", 230.0),
        row("cdn", "global", 9.0),
    ]);
    let mut doc = Document::new(
        "services",
        Node::new("page", "page")
            .prop("padding", 22)
            .child(
                Node::new("title", "header")
                    .prop("title", "Services")
                    .prop("subtitle", "Remove all asks first; undo brings them back")
                    .prop("icon", "server"),
            )
            .child(
                Node::new("svc", "table")
                    .prop("columns", vec!["Service", "Region", "p95 ms"])
                    .prop("align", vec!["left", "left", "right"])
                    .prop("empty", "No services")
                    .prop("rows", rows),
            )
            .child(
                Node::new("actions", "button_group")
                    .child(
                        Node::new("undo", "button")
                            .prop("label", "Undo")
                            .prop("icon", "undo")
                            .prop("variant", "secondary")
                            .on_press(Action::command("undo")),
                    )
                    .child(
                        Node::new("wipe", "button")
                            .prop("label", "Remove all")
                            .prop("icon", "trash")
                            .prop("variant", "secondary")
                            .prop("confirm", "Really remove all?")
                            .on_press(Action::command("wipe")),
                    ),
            ),
    )
    .with_catalog(Catalog::desktop());
    doc.validate()?;

    let mut history = History::new();
    let mut scene = Scene::new(SvgRenderer::new(560.0, 340.0).theme(Theme::dark()));
    let mut frame = 0;
    let mut run = |scene: &mut Scene, frames: usize| -> std::io::Result<()> {
        for _ in 0..frames {
            scene.advance(1.0 / 30.0);
            fs::write(out.join(format!("confirm-{frame:04}.svg")), scene.svg())?;
            frame += 1;
        }
        Ok(())
    };
    scene.show(&doc);
    run(&mut scene, 110)?;
    for step in ["wipe", "wipe", "undo"] {
        match history.edit(&mut doc, |doc| doc.press(step))? {
            Activation::Command { command_id, .. } if command_id == "wipe" => {
                let clear = doc.patch("wipe").set("svc", "rows", Json::Arr(Vec::new()));
                history.apply(&mut doc, clear)?;
            }
            Activation::Command { command_id, .. } if command_id == "undo" => {
                history.undo(&mut doc)?;
            }
            _ => {}
        }
        scene.show(&doc);
        run(&mut scene, 40)?;
    }
    println!("wrote {frame} frames to {}", out.display());
    Ok(())
}
