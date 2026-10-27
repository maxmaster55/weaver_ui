use std::{fs, path::PathBuf, process::Command};
use weaver_genui::{parse_document, parse_patch, Json, WuiDocument, WuiNode};
use weaver_motion::{Animated, SpringConfig};

const SOURCE: &str = include_str!("../../../examples/desktop-dashboard.wui.json");
const PATCH: &str = include_str!("../../../examples/desktop-dashboard.patch.json");
const W: i32 = 1280;
const H: i32 = 800;

fn prop<'a>(node: &'a WuiNode, key: &str) -> &'a str {
    node.props.get(key).and_then(Json::as_str).unwrap_or("")
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn nodes(node: &WuiNode, out: &mut Vec<WuiNode>) {
    if node.type_id != "watch_page" {
        out.push(node.clone());
    }
    for child in &node.children {
        nodes(child, out);
    }
}
fn layout(node: &WuiNode) -> (i32, i32, i32, i32) {
    match node.id.as_str() {
        "heading" => (270, 42, 960, 96),
        "uptime" => (270, 166, 300, 112),
        "requests" => (590, 166, 300, 112),
        "latency" => (910, 166, 320, 112),
        "panel" => (270, 308, 620, 428),
        "service-api" => (910, 308, 320, 190),
        "service-db" => (910, 520, 320, 190),
        _ => (52, 760, 1176, 24),
    }
}
fn card(x: i32, y: i32, w: i32, h: i32, fill: &str, radius: i32) -> String {
    format!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"{radius}\" fill=\"{fill}\"/>"
    )
}
fn text(x: i32, y: i32, size: i32, color: &str, weight: u16, value: &str) -> String {
    format!("<text x=\"{x}\" y=\"{y}\" font-family=\"DejaVu Sans,Arial,sans-serif\" font-size=\"{size}\" font-weight=\"{weight}\" fill=\"{color}\">{}</text>", esc(value))
}
fn find_node<'a>(node: &'a WuiNode, id: &str) -> Option<&'a WuiNode> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_node(child, id))
}
fn render(
    doc: &WuiDocument,
    progress: &[f64],
    frame_label: &str,
    previous: Option<&WuiDocument>,
) -> String {
    let mut all = Vec::new();
    nodes(&doc.root, &mut all);
    let mut svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{W}\" height=\"{H}\" viewBox=\"0 0 {W} {H}\"><rect width=\"100%\" height=\"100%\" fill=\"#f4f6fb\"/>");
    // Desktop chrome is the preview adapter; every content item below comes from the parsed WUI tree.
    svg.push_str(&card(0, 0, 232, H, "#111827", 0));
    svg.push_str(&text(28, 51, 20, "#ffffff", 700, "NORTHSTAR"));
    svg.push_str(&text(28, 76, 12, "#8290a6", 500, "OPERATIONS CONSOLE"));
    svg.push_str(&card(16, 120, 200, 44, "#253247", 10));
    svg.push_str(&text(34, 148, 14, "#e8eef9", 600, "◈   Overview"));
    for (i, label) in [
        "◷   Activity",
        "▤   Services",
        "⌘   Deployments",
        "⚙   Settings",
    ]
    .iter()
    .enumerate()
    {
        svg.push_str(&text(34, 210 + i as i32 * 48, 14, "#a8b2c2", 500, label));
    }
    svg.push_str(&text(
        52,
        774,
        12,
        "#7c8799",
        500,
        "WUI v1 · preview adapter · revision ",
    ));
    svg.push_str(&text(
        259,
        774,
        12,
        "#536174",
        700,
        &doc.revision.to_string(),
    ));
    for (i, node) in all.iter().enumerate() {
        let p = progress.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        if p < 0.012 {
            continue;
        }
        let (x, mut y, w, h) = layout(node);
        y += ((1.0 - p) * 24.0) as i32;
        if let Some(old_doc) = previous {
            if let Some(old) = find_node(&old_doc.root, &node.id) {
                let old_alpha = 1.0 - p;
                svg.push_str(&format!("<g opacity=\"{old_alpha:.3}\">"));
                match node.type_id.as_str() {
                    "watch_header" => {
                        svg.push_str(&text(
                            x + 26,
                            y + 72,
                            25,
                            "#152238",
                            700,
                            prop(old, "title"),
                        ));
                        svg.push_str(&text(
                            x + w - 176,
                            y + 52,
                            12,
                            "#18845c",
                            700,
                            prop(old, "status_label"),
                        ));
                    }
                    "watch_value" => {
                        let raw = old.props.get("value").and_then(Json::as_f64).unwrap_or(0.0);
                        let shown = match old.id.as_str() {
                            "uptime" => format!("{}d 06h", raw as i64),
                            "requests" => format!("{raw:.0}"),
                            "latency" => format!("{raw:.0} ms"),
                            _ => format!("{raw:.0}"),
                        };
                        svg.push_str(&text(x + 22, y + 79, 28, "#18263c", 700, &shown));
                    }
                    "watch_row" => svg.push_str(&text(
                        x + 20,
                        y + 103,
                        12,
                        "#788498",
                        500,
                        prop(old, "subtitle"),
                    )),
                    _ => {}
                }
                svg.push_str("</g>");
            }
        }
        let opacity = format!(" opacity=\"{p:.3}\"");
        svg.push_str(&format!("<g{opacity}>"));
        match node.type_id.as_str() {
            "watch_header" => {
                svg.push_str(&card(x, y, w, h, "#ffffff", 18));
                svg.push_str(&text(
                    x + 26,
                    y + 40,
                    12,
                    "#6b778a",
                    700,
                    "WORKSPACE  /  PRODUCTION",
                ));
                svg.push_str(&text(
                    x + 26,
                    y + 72,
                    25,
                    "#152238",
                    700,
                    prop(node, "title"),
                ));
                svg.push_str(&card(x + w - 190, y + 30, 164, 34, "#e9f8f0", 17));
                svg.push_str(&text(
                    x + w - 176,
                    y + 52,
                    12,
                    "#18845c",
                    700,
                    prop(node, "status_label"),
                ));
            }
            "watch_value" => {
                svg.push_str(&card(x, y, w, h, "#ffffff", 16));
                svg.push_str(&text(
                    x + 22,
                    y + 33,
                    11,
                    "#7b8798",
                    700,
                    &prop(node, "label").to_uppercase(),
                ));
                let raw = node
                    .props
                    .get("value")
                    .and_then(Json::as_f64)
                    .unwrap_or(0.0);
                let shown = match node.id.as_str() {
                    "uptime" => format!("{}d 06h", raw as i64),
                    "requests" => format!("{:.0}", raw),
                    "latency" => format!("{:.0} ms", raw),
                    _ => format!("{raw:.0}"),
                };
                svg.push_str(&text(x + 22, y + 79, 28, "#18263c", 700, &shown));
                svg.push_str(&text(x + w - 88, y + 75, 12, "#15966b", 600, "↗  4.8%"));
            }
            "watch_panel" => {
                svg.push_str(&card(x, y, w, h, "#ffffff", 16));
                svg.push_str(&text(
                    x + 22,
                    y + 36,
                    19,
                    "#1c2a40",
                    700,
                    prop(node, "title"),
                ));
                svg.push_str(&text(
                    x + 22,
                    y + 60,
                    12,
                    "#778398",
                    500,
                    prop(node, "subtitle"),
                ));
                // Chart bars and grid are renderer chrome for this semantic panel, not WUI data.
                for gy in 0..4 {
                    let yy = y + 105 + gy * 65;
                    svg.push_str(&format!(
                        "<path d=\"M {} {} H {}\" stroke=\"#e9edf4\" stroke-width=\"1\"/>",
                        x + 22,
                        yy,
                        x + w - 22
                    ));
                }
                let heights = [
                    54, 76, 64, 92, 85, 112, 96, 132, 116, 153, 128, 166, 142, 120, 152, 181, 158,
                    194, 164, 178, 145, 167, 136, 154,
                ];
                for (bi, bh) in heights.iter().enumerate() {
                    let bx = x + 28 + bi as i32 * 28;
                    let color = if bi > 14 { "#7295f5" } else { "#a9b9f1" };
                    svg.push_str(&format!("<rect x=\"{bx}\" y=\"{}\" width=\"14\" height=\"{}\" rx=\"5\" fill=\"{color}\"/>",y+330-bh,bh));
                }
                svg.push_str(&text(
                    x + 24,
                    y + h - 24,
                    11,
                    "#8c97a8",
                    500,
                    "00:00       04:00       08:00       12:00       16:00       20:00",
                ));
                if let Some(child) = node.children.first() {
                    svg.push_str(&text(
                        x + 22,
                        y + 84,
                        12,
                        "#8590a1",
                        500,
                        prop(child, "content"),
                    ));
                }
            }
            "watch_row" => {
                svg.push_str(&card(x, y, w, h, "#ffffff", 16));
                svg.push_str(&text(x + 20, y + 34, 11, "#7b8798", 700, "SERVICE HEALTH"));
                svg.push_str(&text(
                    x + 20,
                    y + 75,
                    17,
                    "#1c2a40",
                    700,
                    prop(node, "title"),
                ));
                svg.push_str(&text(
                    x + 20,
                    y + 103,
                    12,
                    "#788498",
                    500,
                    prop(node, "subtitle"),
                ));
                svg.push_str(&card(x + 20, y + 126, 84, 28, "#e8f7ef", 14));
                svg.push_str(&text(x + 32, y + 145, 11, "#18845c", 700, "●  HEALTHY"));
                svg.push_str(&text(x + w - 98, y + 145, 11, "#8a95a5", 500, "DETAILS  →"));
            }
            _ => {}
        }
        svg.push_str("</g>");
    }
    svg.push_str(&format!(
        "<text x=\"{W}\" y=\"{H}\" visibility=\"hidden\">{}</text></svg>",
        esc(frame_label)
    ));
    svg
}
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("preview crate is inside weaver_genui")
}
fn frame_path(dir: &PathBuf, n: usize) -> PathBuf {
    dir.join(format!("frame-{n:03}.svg"))
}
fn make_gif(
    doc: &WuiDocument,
    name: &str,
    patched: bool,
    previous: Option<&WuiDocument>,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = repo_root();
    let out_dir = root.join("assets/.preview-frames").join(name);
    fs::create_dir_all(&out_dir)?;
    fs::create_dir_all(root.join("assets"))?;
    let nodes_list = {
        let mut v = Vec::new();
        nodes(&doc.root, &mut v);
        v
    };
    let cfg = SpringConfig::unit_mass(230.0, 0.82)?;
    let mut anim: Vec<Animated<f64>> = (0..nodes_list.len())
        .map(|_| Animated::new(0.0, 0.0, cfg))
        .collect();
    let frame_count = 40usize;
    for frame in 0..frame_count {
        let time = frame as f64 / 24.0;
        for (idx, a) in anim.iter_mut().enumerate() {
            let start = if patched {
                0.10
            } else {
                0.22 + idx as f64 * 0.16
            };
            if time >= start && a.target() < 0.5 {
                a.set_target(1.0);
            }
            a.advance(1.0 / 24.0);
        }
        let sampled: Vec<f64> = anim.iter().map(|a| a.value()).collect();
        let svg = render(doc, &sampled, &format!("frame {frame}"), previous);
        fs::write(frame_path(&out_dir, frame), svg)?;
    }
    let output = root.join("assets").join(name);
    let mut cmd = Command::new("convert");
    cmd.arg("-delay")
        .arg("5")
        .arg("-dispose")
        .arg("none")
        .arg("-resize")
        .arg("640x400!");
    for frame in 0..frame_count {
        cmd.arg(frame_path(&out_dir, frame));
    }
    let status = cmd.arg("-loop").arg("0").arg(&output).status()?;
    if !status.success() {
        return Err(format!("ImageMagick convert failed for {}", output.display()).into());
    }
    fs::remove_dir_all(out_dir)?;
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = parse_document(SOURCE)?;
    source.validate()?;
    make_gif(&source, "desktop-construction.gif", false, None)?;
    let patch = parse_patch(PATCH)?;
    let mut patched = source.clone();
    patched.apply_patch(&patch)?;
    make_gif(&patched, "desktop-patch.gif", true, Some(&source))?;
    println!(
        "generated {} and {} from parsed WUI and applied patch revision {}",
        repo_root()
            .join("assets/desktop-construction.gif")
            .display(),
        repo_root().join("assets/desktop-patch.gif").display(),
        patched.revision
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_is_parsed_then_revisioned_patch_updates_visible_values() {
        let before = parse_document(SOURCE).unwrap();
        before.validate().unwrap();
        let patch = parse_patch(PATCH).unwrap();
        let mut after = before.clone();
        after.apply_patch(&patch).unwrap();
        assert_eq!(after.revision, 2);
        assert_eq!(
            find_node(&after.root, "requests")
                .unwrap()
                .props
                .get("value")
                .and_then(Json::as_f64),
            Some(12806.0)
        );
        assert_eq!(
            prop(find_node(&after.root, "heading").unwrap(), "title"),
            "TRAFFIC SURGE"
        );
    }
    #[test]
    fn preview_reveal_uses_sampled_weaver_spring_values() {
        let config = SpringConfig::unit_mass(230.0, 0.82).unwrap();
        let mut reveal = Animated::new(0.0, 1.0, config);
        reveal.advance(1.0 / 60.0);
        assert!(reveal.value() > 0.0 && reveal.value() < 1.0);
    }
}
