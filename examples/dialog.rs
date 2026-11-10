//! A modal dialog, recorded: the page dims and the dialog springs in, Tab
//! moves the focus ring inside it, and Escape closes it again.
//!
//! cargo run --example dialog --features svg,motion -- /tmp/dialog

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer, Theme};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/dialog".into()));
    fs::create_dir_all(&out)?;
    let mut doc = Document::new(
        "project",
        Node::new("page", "page")
            .prop("padding", 22)
            .child(
                Node::new("title", "header")
                    .prop("title", "weaver-site")
                    .prop("subtitle", "3 environments · last deploy 2 h ago")
                    .prop("icon", "folder"),
            )
            .child(
                Node::new("stats", "row")
                    .prop("height", 76)
                    .child(
                        Node::new("builds", "value")
                            .prop("label", "Builds")
                            .prop("value", 128),
                    )
                    .child(
                        Node::new("uptime", "value")
                            .prop("label", "Uptime")
                            .prop("value", 99.9)
                            .prop("unit", "%"),
                    ),
            )
            .child(
                Node::new("actions", "button_group")
                    .child(
                        Node::new("settings", "button")
                            .prop("label", "Settings")
                            .prop("variant", "secondary")
                            .prop("icon", "settings"),
                    )
                    .child(
                        Node::new("delete", "button")
                            .prop("label", "Delete project")
                            .prop("variant", "danger")
                            .prop("icon", "trash")
                            .on_press(Action::open_dialog("sure")),
                    ),
            )
            .child(
                Node::new("sure", "dialog")
                    .prop("title", "Delete weaver-site?")
                    .child(
                        Node::new("note", "label")
                            .prop("content", "Its 3 environments and 128 builds go too."),
                    )
                    .child(
                        Node::new("buttons", "button_group")
                            .child(
                                Node::new("cancel", "button")
                                    .prop("label", "Cancel")
                                    .prop("variant", "secondary")
                                    .on_press(Action::CloseDialog),
                            )
                            .child(
                                Node::new("yes", "button")
                                    .prop("label", "Delete")
                                    .prop("variant", "danger")
                                    .on_press(Action::command("delete")),
                            ),
                    ),
            ),
    )
    .with_catalog(Catalog::desktop());
    doc.validate()?;

    let mut scene = Scene::new(SvgRenderer::new(620.0, 330.0).theme(Theme::dark()));
    let mut focus = Focus::new();
    let mut frame = 0;
    let mut run = |scene: &mut Scene, frames: usize| -> std::io::Result<()> {
        for _ in 0..frames {
            scene.advance(1.0 / 30.0);
            fs::write(out.join(format!("dialog-{frame:04}.svg")), scene.svg())?;
            frame += 1;
        }
        Ok(())
    };
    scene.show(&doc);
    run(&mut scene, 110)?;
    doc.press("delete")?;
    scene.show(&doc);
    run(&mut scene, 35)?;
    for key in [Key::Tab, Key::Tab, Key::Tab] {
        focus.key(&mut doc, key)?;
        scene.focus(focus.get());
        scene.show(&doc);
        run(&mut scene, 18)?;
    }
    focus.key(&mut doc, Key::Escape)?;
    focus.clear();
    scene.focus(None);
    scene.show(&doc);
    run(&mut scene, 45)?;
    println!("wrote {frame} frames to {}", out.display());
    Ok(())
}
