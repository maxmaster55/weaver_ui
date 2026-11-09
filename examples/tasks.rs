//! A live UI from live work: real background jobs run on `weaver-tasks`,
//! and each frame their `snapshot()` becomes a genui document that the
//! animated `Scene` draws. New rows slide in, bars and numbers glide.
//!
//! ```sh
//! cargo run --example tasks --features svg,motion -- /tmp/frames
//! convert -delay 3 -loop 0 /tmp/frames/tasks-*.svg -layers Optimize assets/tasks.gif
//! ```

use std::time::Duration;
use std::{env, fs, path::PathBuf, thread};

use weaver_genui::render::{Scene, SvgRenderer, Theme};
use weaver_genui::{Catalog, Document, Node};
use weaver_tasks::{Status, Task, TaskInfo, Tasks};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The whole UI is a pure function of the task list.
fn view(tasks: &[TaskInfo]) -> Document {
    let running = tasks.iter().filter(|t| !t.status.is_done()).count();
    let mut list = Node::new("jobs", "column").prop("gap", 10);
    for t in tasks {
        let tone = match t.status {
            Status::Succeeded => "good",
            Status::Failed | Status::Panicked | Status::TimedOut => "bad",
            Status::Retrying => "warn",
            _ => "accent",
        };
        let percent = match t.status {
            Status::Succeeded => 100.0,
            _ => (t.fraction().unwrap_or(0.0) * 100.0).round(),
        };
        let id = t.id.0;
        list = list.child(
            Node::new(format!("job-{id}"), "panel")
                .prop("padding", 12)
                .prop("gap", 6)
                .child(
                    Node::new(format!("job-{id}-row"), "row")
                        .prop("height", 24)
                        .child(
                            Node::new(format!("job-{id}-name"), "label")
                                .prop("content", t.name.clone()),
                        )
                        .child(
                            Node::new(format!("job-{id}-status"), "status")
                                .prop("label", t.status.label().to_uppercase())
                                .prop("tone", tone)
                                .prop("width", 120),
                        ),
                )
                .child(
                    Node::new(format!("job-{id}-bar"), "progress")
                        .prop(
                            "label",
                            t.message.clone().or(t.error.clone()).unwrap_or_default(),
                        )
                        .prop("value", percent)
                        .prop("max", 100)
                        .prop("unit", "%"),
                ),
        );
    }
    Document::new(
        "tasks",
        Node::new("page", "page")
            .prop("padding", 22)
            .prop("gap", 14)
            .child(
                Node::new("title", "header")
                    .prop("title", "Background jobs")
                    .prop(
                        "subtitle",
                        format!("{running} running · weaver-tasks + weaver-genui"),
                    )
                    .prop("icon", "list-checks"),
            )
            .child(list),
    )
    .with_catalog(Catalog::desktop())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args().nth(1).unwrap_or_else(|| "target/frames".into()));
    fs::create_dir_all(&out)?;
    let tasks = Tasks::with_workers(2);
    let steps = |n: u64, each: u64, what: &'static str| {
        move |ctx: &weaver_tasks::Context| {
            for i in 1..=n {
                ctx.sleep(ms(each))?;
                ctx.progress(i, n);
                ctx.message(format!("{what} {i} of {n}"));
            }
            Ok(())
        }
    };

    let mut scene = Scene::new(SvgRenderer::new(640.0, 372.0).theme(Theme::dark()));
    let frames = 150;
    for i in 0..frames {
        match i {
            2 => drop(tasks.spawn("Download assets", steps(30, 50, "file"))),
            20 => drop(tasks.spawn(
                Task::new("Resize images").retries(1).backoff(ms(400)),
                |ctx: &weaver_tasks::Context| {
                    for n in 1..=20 {
                        ctx.sleep(ms(45))?;
                        ctx.progress(n, 20);
                        if ctx.attempt() == 0 && n == 9 {
                            return Err("image 9 is corrupt, retrying".into());
                        }
                        ctx.message(format!("image {n} of 20"));
                    }
                    Ok(())
                },
            )),
            40 => drop(tasks.spawn("Build search index", steps(16, 60, "batch"))),
            _ => {}
        }
        scene.show(&view(&tasks.snapshot()));
        scene.advance(1.0 / 30.0);
        fs::write(out.join(format!("tasks-{i:04}.svg")), scene.svg())?;
        thread::sleep(ms(33));
    }
    println!("wrote {frames} frames to {}", out.display());
    Ok(())
}
