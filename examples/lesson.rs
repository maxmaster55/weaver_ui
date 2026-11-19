//! Interactive lessons, recorded: a document with state, formulas and
//! rules teaches how a bounded channel works (send until it is full, the
//! sender suspends, receive to wake it), and a wave explorer whose sliders
//! and timer drive a chart, a bubble sort step-through and a quiz.
//!
//! cargo run --example lesson --features svg,motion -- /tmp/lesson

use std::{env, fs, path::PathBuf};

use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer};

const FPS: f64 = 30.0;

/// Records frames, with a pointer that glides between controls and
/// ripples when it clicks.
struct Recorder {
    out: PathBuf,
    prefix: String,
    frame: usize,
    pointer: (f64, f64),
    ripple: Option<(f64, f64, f64)>,
}

impl Recorder {
    fn frames(
        &mut self,
        scene: &mut Scene,
        doc: &mut Document,
        count: usize,
    ) -> std::io::Result<()> {
        for _ in 0..count {
            // Timers run on the same clock as the animation.
            if doc.tick(1000.0 / FPS).unwrap_or(false) {
                scene.show(doc);
            }
            scene.advance(1.0 / FPS);
            self.write(scene)?;
        }
        Ok(())
    }

    fn write(&mut self, scene: &Scene) -> std::io::Result<()> {
        let mut svg = scene.svg();
        svg.truncate(svg.len() - "</svg>".len());
        if let Some((x, y, age)) = self.ripple {
            let r = 6.0 + age * 60.0;
            let o = (1.0 - age * 2.2).max(0.0);
            svg += &format!(
                r##"<circle cx="{x:.1}" cy="{y:.1}" r="{r:.1}" fill="#4f8cff" opacity="{:.2}"/>"##,
                o * 0.35
            );
            self.ripple = (age < 0.5).then_some((x, y, age + 1.0 / FPS));
        }
        let (x, y) = self.pointer;
        svg += &format!(
            r##"<path transform="translate({x:.1} {y:.1})" d="M0 0 L0 17 L4.5 13 L7.5 20 L10.5 18.6 L7.6 12 L13 12 Z" fill="#fff" stroke="#111" stroke-width="1.3" stroke-linejoin="round"/></svg>"##
        );
        fs::write(
            self.out
                .join(format!("{}-{:04}.svg", self.prefix, self.frame)),
            svg,
        )?;
        self.frame += 1;
        Ok(())
    }

    /// Glide the pointer to `to` over `frames` frames.
    fn glide(
        &mut self,
        scene: &mut Scene,
        doc: &mut Document,
        to: (f64, f64),
        frames: usize,
    ) -> std::io::Result<()> {
        let from = self.pointer;
        for i in 1..=frames {
            let t = i as f64 / frames as f64;
            let e = t * t * (3.0 - 2.0 * t);
            self.pointer = (from.0 + (to.0 - from.0) * e, from.1 + (to.1 - from.1) * e);
            self.frames(scene, doc, 1)?;
        }
        Ok(())
    }

    /// Move to the node `id` (at `fx`, `fy` across it, then `dx` pixels
    /// right), click, and let it play for `after` frames.
    #[allow(clippy::too_many_arguments)]
    fn click(
        &mut self,
        scene: &mut Scene,
        doc: &mut Document,
        size: (f64, f64),
        id: &str,
        (fx, dx): (f64, f64),
        fy: f64,
        after: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let layout = doc.layout(size.0, size.1);
        let r = layout[id];
        let at = (r.x + r.width * fx + dx, r.y + r.height * fy);
        self.glide(scene, doc, at, 16)?;
        doc.press_at(&layout, at.0, at.1)?;
        self.ripple = Some((at.0, at.1, 0.0));
        scene.show(doc);
        self.frames(scene, doc, after)?;
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/lesson".into()));
    fs::create_dir_all(&out)?;

    // The bounded channel.
    let size = (760.0, 330.0);
    let mut doc =
        Document::from_json_with(include_str!("lessons/channel.wui.json"), Catalog::desktop())?;
    let mut scene = Scene::new(SvgRenderer::new(size.0, size.1)).stagger(0.07);
    let mut rec = Recorder {
        out: out.clone(),
        prefix: "channel".into(),
        frame: 0,
        pointer: (380.0, 310.0),
        ripple: None,
    };
    scene.show(&doc);
    rec.frames(&mut scene, &mut doc, 90)?;
    for (id, fx, after) in [
        ("send", 0.5, 30),
        ("send", 0.5, 45),
        ("recv", 0.5, 45),
        ("recv", 0.5, 34),
        ("recv", 0.5, 30),
    ] {
        rec.click(&mut scene, &mut doc, size, id, (fx, 0.0), 0.5, after)?;
    }
    // Raise the capacity to 2 and fill it.
    rec.click(&mut scene, &mut doc, size, "reset", (0.5, 0.0), 0.5, 20)?;
    rec.click(&mut scene, &mut doc, size, "cap", (0.5, 38.0), 0.5, 24)?;
    for _ in 0..3 {
        rec.click(&mut scene, &mut doc, size, "send", (0.5, 0.0), 0.5, 26)?;
    }
    rec.frames(&mut scene, &mut doc, 30)?;
    println!("wrote {} channel frames", rec.frame);

    // The wave explorer.
    let size = (760.0, 470.0);
    let mut doc =
        Document::from_json_with(include_str!("lessons/wave.wui.json"), Catalog::desktop())?;
    let mut scene = Scene::new(SvgRenderer::new(size.0, size.1)).stagger(0.07);
    let mut rec = Recorder {
        out: out.clone(),
        prefix: "wave".into(),
        frame: 0,
        pointer: (380.0, 440.0),
        ripple: None,
    };
    scene.show(&doc);
    rec.frames(&mut scene, &mut doc, 60)?;
    rec.click(&mut scene, &mut doc, size, "amp", (0.85, 0.0), 0.75, 24)?;
    rec.click(&mut scene, &mut doc, size, "freq", (0.7, 0.0), 0.75, 24)?;
    rec.click(&mut scene, &mut doc, size, "play", (0.5, 0.0), 0.5, 60)?;
    rec.click(&mut scene, &mut doc, size, "amp", (0.3, 0.0), 0.75, 40)?;
    rec.click(&mut scene, &mut doc, size, "play", (0.5, 0.0), 0.5, 30)?;
    println!("wrote {} wave frames", rec.frame);

    // A step-through: bubble sort, by hand and then on Play.
    let size = (760.0, 540.0);
    let mut doc =
        Document::from_json_with(include_str!("lessons/sort.wui.json"), Catalog::desktop())?;
    let mut scene = Scene::new(SvgRenderer::new(size.0, size.1)).stagger(0.07);
    let mut rec = Recorder {
        out: out.clone(),
        prefix: "sort".into(),
        frame: 0,
        pointer: (380.0, 520.0),
        ripple: None,
    };
    scene.show(&doc);
    rec.frames(&mut scene, &mut doc, 50)?;
    for _ in 0..3 {
        rec.click(&mut scene, &mut doc, size, "step", (0.5, 0.0), 0.5, 22)?;
    }
    rec.click(&mut scene, &mut doc, size, "play", (0.5, 0.0), 0.5, 290)?;
    println!("wrote {} sort frames", rec.frame);

    // A quiz: a wrong answer, then a right one.
    let size = (760.0, 330.0);
    let mut doc =
        Document::from_json_with(include_str!("lessons/quiz.wui.json"), Catalog::desktop())?;
    let mut scene = Scene::new(SvgRenderer::new(size.0, size.1)).stagger(0.07);
    let mut rec = Recorder {
        out,
        prefix: "quiz".into(),
        frame: 0,
        pointer: (380.0, 310.0),
        ripple: None,
    };
    scene.show(&doc);
    rec.frames(&mut scene, &mut doc, 50)?;
    rec.click(&mut scene, &mut doc, size, "pick", (0.5, 0.0), 0.5, 16)?;
    rec.click(&mut scene, &mut doc, size, "check", (0.5, 0.0), 0.5, 40)?;
    rec.click(&mut scene, &mut doc, size, "next", (0.5, 0.0), 0.5, 24)?;
    rec.click(&mut scene, &mut doc, size, "pick", (0.17, 0.0), 0.5, 16)?;
    rec.click(&mut scene, &mut doc, size, "check", (0.5, 0.0), 0.5, 50)?;
    println!("wrote {} quiz frames", rec.frame);
    Ok(())
}
