//! A gallery of small apps in the default pixel theme, each recorded as a
//! short animation: a music player, a weather screen, a sign-in form and a
//! system monitor. Each screen draws itself in, then reacts to patches or
//! key presses the way a real app would.
//!
//! cargo run --example gallery --features svg,motion -- /tmp/gallery
//! convert -delay 3 -loop 0 /tmp/gallery/music-*.svg -layers Optimize assets/music.gif

use std::path::{Path, PathBuf};
use std::{env, fs};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Writes the frames of one screen as `<name>-NNNN.svg`.
struct Recorder {
    out: PathBuf,
    name: &'static str,
    scene: Scene,
    frame: usize,
}

impl Recorder {
    fn new(out: &Path, name: &'static str, width: f64, height: f64, doc: &Document) -> Self {
        let mut scene = Scene::new(SvgRenderer::new(width, height));
        scene.show(doc);
        Recorder {
            out: out.to_path_buf(),
            name,
            scene,
            frame: 0,
        }
    }

    /// Run the animation for `frames` frames at 30 fps.
    fn wait(&mut self, frames: usize) -> Result {
        for _ in 0..frames {
            self.scene.advance(1.0 / 30.0);
            let file = self
                .out
                .join(format!("{}-{:04}.svg", self.name, self.frame));
            fs::write(file, self.scene.svg())?;
            self.frame += 1;
        }
        Ok(())
    }

    /// Apply `patch` to `doc` and show the result.
    fn apply(&mut self, doc: &mut Document, patch: Patch) -> Result {
        doc.apply(patch)?;
        self.scene.show(doc);
        Ok(())
    }
}

fn main() -> Result {
    let out = PathBuf::from(
        env::args()
            .nth(1)
            .unwrap_or_else(|| "target/gallery".into()),
    );
    fs::create_dir_all(&out)?;
    music(&out)?;
    weather(&out)?;
    sign_in(&out)?;
    system(&out)?;
    println!("wrote frames to {}", out.display());
    Ok(())
}

fn button(id: &str, label: &str, icon: &str, variant: &str) -> Node {
    Node::new(id, "button")
        .prop("label", label)
        .prop("icon", icon)
        .prop("variant", variant)
        .on_press(Action::command(format!("player.{id}")))
}

fn track(id: &str, title: &str, artist: &str, length: &str) -> Node {
    Node::new(id, "item")
        .prop("title", title)
        .prop("subtitle", artist)
        .prop("icon", "music")
        .prop("value", length)
}

/// A music player: the song plays on, then skips to the next track.
fn music(out: &Path) -> Result {
    let mut doc = Document::new(
        "music",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "Night Drive")
                    .prop("subtitle", "Ember Static · Side A")
                    .prop("icon", "list-music")
                    .prop("status_label", "PLAYING"),
            )
            .child(
                Node::new("now", "panel")
                    .prop("gap", 14)
                    .child(
                        Node::new("time", "progress")
                            .prop("label", "1:12 / 3:40")
                            .prop("value", 33)
                            .prop("unit", "%"),
                    )
                    .child(
                        Node::new("volume", "slider")
                            .prop("label", "Volume")
                            .prop("value", 60)
                            .prop("max", 100)
                            .prop("unit", "%"),
                    ),
            )
            .child(
                Node::new("controls", "button_group")
                    .child(button("back", "Back", "skip-back", "secondary"))
                    .child(button("play", "Pause", "pause", "primary"))
                    .child(button("next", "Next", "skip-forward", "secondary"))
                    .child(button("shuffle", "Shuffle", "shuffle", "secondary")),
            )
            .child(
                Node::new("queue", "list")
                    .child(track("t2", "Low Sun", "Ember Static", "4:02"))
                    .child(track("t3", "Glass Cavern", "Frost Lattice", "3:15")),
            ),
    );
    doc.validate()?;
    let mut rec = Recorder::new(out, "music", 600.0, 440.0, &doc);
    rec.wait(130)?;
    // The song plays on.
    for (label, value) in [
        ("1:40 / 3:40", 45),
        ("2:08 / 3:40", 58),
        ("2:36 / 3:40", 71),
    ] {
        let p = doc
            .patch("tick")
            .set("time", "label", label)
            .set("time", "value", value);
        rec.apply(&mut doc, p)?;
        rec.wait(18)?;
    }
    // Next track: the queue moves up and the title changes.
    let p = doc
        .patch("next")
        .set("title", "title", "Low Sun")
        .set("time", "label", "0:00 / 4:02")
        .set("time", "value", 0)
        .remove_node("t2")
        .insert("queue", 1, track("t4", "Forge Song", "Anvil Choir", "5:20"));
    rec.apply(&mut doc, p)?;
    rec.wait(40)?;
    // Paused.
    let p = doc
        .patch("pause")
        .set("play", "label", "Play")
        .set("play", "icon", "play")
        .set("title", "status_label", "PAUSED")
        .set("title", "tone", "warn");
    rec.apply(&mut doc, p)?;
    rec.wait(45)
}

/// A weather screen: today's hourly temperatures, then the week.
fn weather(out: &Path) -> Result {
    let value = |id: &str, label: &str, v: f64, unit: &str, icon: &str| {
        Node::new(id, "value")
            .prop("label", label)
            .prop("value", v)
            .prop("unit", unit)
            .prop("icon", icon)
    };
    let mut doc = Document::new(
        "weather",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "Cairo")
                    .prop("subtitle", "Tuesday · clear skies")
                    .prop("icon", "cloud-sun")
                    .prop("status_label", "UV HIGH")
                    .prop("tone", "warn"),
            )
            .child(
                Node::new("view", "tabs")
                    .prop("tabs", vec!["Today", "Week"])
                    .prop("selected", "Today"),
            )
            .child(
                Node::new("now", "row")
                    .prop("gap", 14)
                    .child(value("temp", "Temp", 28.0, "°", "thermometer"))
                    .child(value("wind", "Wind", 14.0, " km/h", "wind"))
                    .child(value("humidity", "Humidity", 22.0, "%", "droplets")),
            )
            .child(
                Node::new("chart", "chart")
                    .prop("title", "Hourly °C")
                    .prop("chart", "line")
                    .prop("series_name", "°C")
                    .prop(
                        "series",
                        vec![19.0, 18.0, 21.0, 25.0, 28.0, 29.0, 26.0, 22.0],
                    )
                    .prop(
                        "labels",
                        vec!["00", "03", "06", "09", "12", "15", "18", "21"],
                    )
                    .prop("grow", 1),
            ),
    );
    doc.validate()?;
    let mut rec = Recorder::new(out, "weather", 600.0, 420.0, &doc);
    rec.wait(130)?;
    // The week view: bars per day, the numbers count to the week's average.
    let p = doc
        .patch("week")
        .set("view", "selected", "Week")
        .set("title", "subtitle", "This week · mostly sunny")
        .set("temp", "value", 31.0)
        .set("wind", "value", 9.0)
        .set("humidity", "value", 18.0)
        .set("chart", "title", "Daily high °C")
        .set("chart", "chart", "bar")
        .set(
            "chart",
            "series",
            vec![30.0, 31.0, 33.0, 34.0, 32.0, 29.0, 28.0],
        )
        .set(
            "chart",
            "labels",
            vec!["Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "Mon"],
        );
    rec.apply(&mut doc, p)?;
    rec.wait(60)?;
    let p = doc
        .patch("rain")
        .set("title", "icon", "cloud-rain")
        .set("title", "status_label", "RAIN FRI")
        .set("title", "tone", "neutral");
    rec.apply(&mut doc, p)?;
    rec.wait(40)
}

/// A sign-in form: type an email and a password, press Enter, get in.
fn sign_in(out: &Path) -> Result {
    let mut doc = Document::new(
        "sign-in",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "Welcome back")
                    .prop("subtitle", "Sign in to the forge")
                    .prop("icon", "log-in"),
            )
            .child(
                Node::new("form", "panel")
                    .prop("gap", 14)
                    .child(
                        Node::new("email", "input")
                            .prop("label", "Email")
                            .prop("placeholder", "you@example.com"),
                    )
                    .child(
                        Node::new("password", "input")
                            .prop("label", "Password")
                            .prop("placeholder", "At least 8 characters")
                            .prop("secret", true),
                    )
                    .child(
                        Node::new("remember", "toggle")
                            .prop("label", "Keep me signed in")
                            .prop("on", false),
                    ),
            )
            .child(
                Node::new("actions", "button_group")
                    .child(
                        Node::new("go", "button")
                            .prop("label", "Sign in")
                            .prop("icon", "lock")
                            .on_press(Action::command("auth.sign_in")),
                    )
                    .child(
                        Node::new("forgot", "button")
                            .prop("label", "Forgot it?")
                            .prop("variant", "secondary")
                            .on_press(Action::command("auth.reset")),
                    ),
            ),
    );
    doc.validate()?;
    let mut rec = Recorder::new(out, "signin", 560.0, 380.0, &doc);
    let mut focus = Focus::new();
    rec.wait(120)?;
    let mut press = |rec: &mut Recorder, doc: &mut Document, key: Key, wait: usize| -> Result {
        focus.key(doc, key)?;
        rec.scene.focus(focus.current(doc));
        rec.scene.show(doc);
        rec.wait(wait)
    };
    press(&mut rec, &mut doc, Key::Tab, 10)?;
    for c in "ada@forge.dev".chars() {
        press(&mut rec, &mut doc, Key::Char(c), 2)?;
    }
    press(&mut rec, &mut doc, Key::Tab, 10)?;
    for c in "hunter22".chars() {
        press(&mut rec, &mut doc, Key::Char(c), 2)?;
    }
    press(&mut rec, &mut doc, Key::Tab, 10)?;
    press(&mut rec, &mut doc, Key::Space, 14)?;
    press(&mut rec, &mut doc, Key::Tab, 14)?;
    // The app answers the sign-in command with a toast.
    let p = doc
        .patch("signed-in")
        .set("title", "title", "Hello, Ada")
        .set("title", "subtitle", "Signed in")
        .set("title", "status_label", "ONLINE")
        .insert(
            "page",
            1,
            Node::new("toast", "toast").prop("message", "Signed in. Welcome to the forge."),
        );
    rec.apply(&mut doc, p)?;
    rec.wait(60)
}

/// A system monitor: live numbers, sparklines and a growing log.
fn system(out: &Path) -> Result {
    let stat = |id: &str, label: &str, v: f64, unit: &str, icon: &str| {
        Node::new(id, "value")
            .prop("label", label)
            .prop("value", v)
            .prop("unit", unit)
            .prop("icon", icon)
    };
    let mut cpu = vec![22.0, 30.0, 26.0, 41.0, 38.0, 45.0, 40.0, 52.0, 47.0, 44.0];
    let mut doc = Document::new(
        "system",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "forge-01")
                    .prop("subtitle", "NixOS 26.05 · up 12 days")
                    .prop("icon", "server")
                    .prop("status_label", "OK"),
            )
            .child(
                Node::new("stats", "row")
                    .prop("gap", 14)
                    .child(stat("cpu", "CPU", 44.0, "%", "cpu"))
                    .child(stat("mem", "Memory", 6.2, " GB", "memory-stick"))
                    .child(stat("disk", "Disk", 71.0, "%", "hard-drive")),
            )
            .child(
                Node::new("body", "row")
                    .prop("gap", 14)
                    .prop("grow", 1)
                    .child(
                        Node::new("load", "panel")
                            .prop("title", "Load")
                            .prop("padding", 16)
                            .prop("gap", 10)
                            .prop("grow", 1)
                            .child(
                                Node::new("spark", "sparkline")
                                    .prop("series", cpu.clone())
                                    .prop("height", 40),
                            )
                            .child(
                                Node::new("core0", "meter")
                                    .prop("label", "core 0")
                                    .prop("value", 52),
                            )
                            .child(
                                Node::new("core1", "meter")
                                    .prop("label", "core 1")
                                    .prop("value", 36),
                            ),
                    )
                    .child(
                        Node::new("log", "terminal")
                            .prop(
                                "content",
                                "$ journalctl -f\nweaver: compositor up\nweaver: 3 apps",
                            )
                            .prop("grow", 1),
                    ),
            ),
    )
    .with_catalog(Catalog::desktop());
    doc.validate()?;
    let mut rec = Recorder::new(out, "system", 640.0, 400.0, &doc);
    rec.wait(130)?;
    let mut log = String::from("$ journalctl -f\nweaver: compositor up\nweaver: 3 apps");
    let lines = ["nix: building forge", "nix: 12 paths", "deploy: ok"];
    for (i, (c, m)) in [(63.0, 6.9), (58.0, 7.4), (35.0, 6.6)]
        .into_iter()
        .enumerate()
    {
        cpu.remove(0);
        cpu.push(c);
        log.push('\n');
        log.push_str(lines[i]);
        let p = doc
            .patch("tick")
            .set("cpu", "value", c)
            .set("mem", "value", m)
            .set("spark", "series", cpu.clone())
            .set("core0", "value", c + 8.0)
            .set("core1", "value", c - 10.0)
            .set("log", "content", log.clone());
        rec.apply(&mut doc, p)?;
        rec.wait(30)?;
    }
    rec.wait(20)
}
