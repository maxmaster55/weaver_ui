//! Keyboard navigation, recorded: Tab through a settings panel, flip a
//! toggle, nudge a slider and pick a choice, all with the keyboard.
//!
//! cargo run --example focus --features svg,motion -- /tmp/focus

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer, Theme};

fn panel() -> Document {
    Document::new(
        "settings",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "Display")
                    .prop("subtitle", "Tab, arrows, Enter")
                    .prop("icon", "keyboard"),
            )
            .child(
                Node::new("card", "panel")
                    .prop("gap", 14)
                    .child(
                        Node::new("night", "toggle")
                            .prop("label", "Night light")
                            .prop("on", false),
                    )
                    .child(
                        Node::new("bright", "slider")
                            .prop("label", "Brightness")
                            .prop("value", 40)
                            .prop("max", 100)
                            .prop("step", 10)
                            .prop("unit", "%"),
                    )
                    .child(
                        Node::new("scale", "choice")
                            .prop("items", vec!["100%", "125%", "150%"])
                            .prop("selected", "100%"),
                    ),
            )
            .child(
                Node::new("actions", "button_group")
                    .child(
                        Node::new("apply", "button")
                            .prop("label", "Apply")
                            .prop("icon", "check")
                            .on_press(Action::command("display.apply")),
                    )
                    .child(
                        Node::new("reset", "button")
                            .prop("label", "Reset")
                            .prop("variant", "secondary")
                            .on_press(Action::command("display.reset")),
                    ),
            ),
    )
    .with_catalog(Catalog::desktop())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/focus".into()));
    fs::create_dir_all(&out)?;
    let mut doc = panel();
    doc.validate()?;
    let mut scene = Scene::new(SvgRenderer::new(560.0, 330.0).theme(Theme::dark()));
    let mut focus = Focus::new();
    scene.show(&doc);

    // (frames to wait, key) — a short keyboard session.
    use Key::*;
    let script = [
        (80, Tab),
        (14, Space),
        (14, Tab),
        (10, Right),
        (8, Right),
        (8, Right),
        (14, Tab),
        (12, Right),
        (10, Right),
        (14, Tab),
        (14, Tab),
        (14, ShiftTab),
        (24, Tab),
    ];
    let mut frame = 0;
    let mut write = |scene: &Scene| -> std::io::Result<()> {
        fs::write(out.join(format!("focus-{frame:04}.svg")), scene.svg())?;
        frame += 1;
        Ok(())
    };
    for (wait, key) in script {
        for _ in 0..wait {
            scene.advance(1.0 / 30.0);
            write(&scene)?;
        }
        focus.key(&mut doc, key)?;
        scene.focus(focus.current(&doc));
        scene.show(&doc);
    }
    for _ in 0..30 {
        scene.advance(1.0 / 30.0);
        write(&scene)?;
    }
    println!("wrote {frame} frames to {}", out.display());
    Ok(())
}
