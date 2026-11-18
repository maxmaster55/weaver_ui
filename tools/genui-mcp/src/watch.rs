//! Live sources: the window reads changing values itself, so an agent sets a
//! watch once instead of patching on every change.
//!
//! A source tails a file (a training log, a download's progress output) and
//! keeps the first capture group of every new match of its regex. Nodes bind
//! props to a source id (`"bind": {"value": "loss"}`), and the window fills
//! them on every new reading:
//! - `series` gets the recent history (charts),
//! - text props (`text`, `detail`, `label`, `title`) get the latest capture as text,
//! - every other prop gets the latest number, times `scale`.
//!
//! The document the agent sent is never changed; the window draws a copy with
//! the bound props filled, so agent patches and revisions are unaffected.

use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use weaver_genui::{Document, Json};

/// At most this many sources per window.
pub const MAX_SOURCES: usize = 16;
/// The most new bytes one poll reads from a file; a fast writer is caught up
/// over several polls.
const MAX_READ: u64 = 256 * 1024;
/// The first poll of an existing file reads only its tail.
const FIRST_TAIL: u64 = 64 * 1024;
const TEXT_PROPS: &[&str] = &["text", "detail", "label", "title"];

struct Source {
    file: PathBuf,
    re: Regex,
    every: Duration,
    scale: f64,
    keep: usize,
    offset: Option<u64>,
    carry: String,
    next: Instant,
}

#[derive(Default)]
struct Reading {
    numbers: VecDeque<f64>,
    text: String,
}

#[derive(Default)]
pub struct Watch {
    sources: BTreeMap<String, Source>,
    readings: HashMap<String, Reading>,
}

fn spec_err(id: &str, e: impl std::fmt::Display) -> String {
    format!("source {id:?}: {e}")
}

impl Watch {
    /// Adds, replaces (an id given again) or removes (`null`) sources.
    /// `spec`: `{"id": {"file": "/abs/path", "regex": "loss ([0-9.]+)",
    /// "every_ms"?: 500, "scale"?: 1, "history"?: 64} | null, ...}`.
    pub fn set(&mut self, spec: &Value) -> Result<usize, String> {
        let obj = spec
            .as_object()
            .ok_or("sources must be an object of id -> source")?;
        let mut new = Vec::new();
        for (id, s) in obj {
            if id.is_empty()
                || id.len() > 64
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.:/".contains(c))
            {
                return Err(spec_err(id, "ids are 1-64 letters, digits or _ - . : /"));
            }
            if s.is_null() {
                new.push((id.clone(), None));
                continue;
            }
            let file = s
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| spec_err(id, "needs `file`"))?;
            let file = PathBuf::from(file);
            if !file.is_absolute() {
                return Err(spec_err(id, "`file` must be an absolute path"));
            }
            let pattern = s
                .get("regex")
                .and_then(Value::as_str)
                .ok_or_else(|| spec_err(id, "needs `regex`"))?;
            let re = Regex::new(pattern).map_err(|e| spec_err(id, e))?;
            if re.captures_len() < 2 {
                return Err(spec_err(
                    id,
                    "`regex` needs a capture group, e.g. \"loss ([0-9.]+)\"",
                ));
            }
            let every = s
                .get("every_ms")
                .and_then(Value::as_u64)
                .unwrap_or(500)
                .clamp(100, 60_000);
            let scale = s.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
            let keep = s
                .get("history")
                .and_then(Value::as_u64)
                .unwrap_or(64)
                .clamp(2, 128) as usize;
            new.push((
                id.clone(),
                Some(Source {
                    file,
                    re,
                    every: Duration::from_millis(every),
                    scale,
                    keep,
                    offset: None,
                    carry: String::new(),
                    next: Instant::now(),
                }),
            ));
        }
        for (id, s) in new {
            self.readings.remove(&id);
            match s {
                Some(s) => {
                    self.sources.insert(id, s);
                }
                None => {
                    self.sources.remove(&id);
                }
            }
        }
        if self.sources.len() > MAX_SOURCES {
            return Err(format!("at most {MAX_SOURCES} sources per window"));
        }
        Ok(self.sources.len())
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Reads every source that is due. Returns whether any reading changed.
    pub fn poll(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        for (id, s) in self.sources.iter_mut() {
            if now < s.next {
                continue;
            }
            s.next = now + s.every;
            let Some(text) = read_new(s) else { continue };
            let r = self.readings.entry(id.clone()).or_default();
            for caps in s.re.captures_iter(&text) {
                let Some(m) = caps.get(1) else { continue };
                r.text = m.as_str().trim().to_owned();
                if let Ok(v) = r.text.parse::<f64>() {
                    if v.is_finite() {
                        r.numbers.push_back(v * s.scale);
                        if r.numbers.len() > s.keep {
                            r.numbers.pop_front();
                        }
                    }
                }
                changed = true;
            }
        }
        changed
    }

    /// The document with every bound prop filled from the latest readings.
    pub fn fill(&self, doc: &Document) -> Document {
        let mut out = doc.clone();
        if self.readings.is_empty() {
            return out;
        }
        let bound: Vec<(String, Vec<(String, String)>)> = doc
            .nodes()
            .filter_map(|n| {
                let pairs: Vec<(String, String)> = n
                    .bind
                    .as_ref()?
                    .as_obj()?
                    .iter()
                    .filter_map(|(p, s)| Some((p.clone(), s.as_str()?.to_owned())))
                    .collect();
                Some((n.id.clone(), pairs))
            })
            .collect();
        for (id, pairs) in bound {
            let Some(node) = out.node_mut(&id) else {
                continue;
            };
            for (prop, src) in pairs {
                let Some(r) = self.readings.get(&src) else {
                    continue;
                };
                let value = if prop == "series" {
                    Json::Arr(r.numbers.iter().map(|v| Json::Num(*v)).collect())
                } else if TEXT_PROPS.contains(&prop.as_str()) {
                    Json::Str(r.text.clone())
                } else if let Some(v) = r.numbers.back() {
                    Json::Num(*v)
                } else {
                    continue;
                };
                node.props.insert(prop, value);
            }
        }
        out
    }
}

/// New complete lines of the file since the last read ("\n" or "\r" ends a
/// line, so progress bars that redraw one line count too). A shrunk file
/// (rotated or rewritten) is read again from the start.
fn read_new(s: &mut Source) -> Option<String> {
    let mut f = std::fs::File::open(&s.file).ok()?;
    let len = f.metadata().ok()?.len();
    let start = match s.offset {
        Some(o) if o <= len => o,
        Some(_) => {
            s.carry.clear();
            0
        }
        None => len.saturating_sub(FIRST_TAIL),
    };
    if start == len {
        s.offset = Some(len);
        return None;
    }
    let end = len.min(start + MAX_READ);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = vec![0u8; (end - start) as usize];
    f.read_exact(&mut buf).ok()?;
    s.offset = Some(end);
    let mut text = std::mem::take(&mut s.carry);
    text.push_str(&String::from_utf8_lossy(&buf));
    match text.rfind(['\n', '\r']) {
        Some(i) => {
            s.carry = text[i + 1..].to_owned();
            text.truncate(i + 1);
            Some(text)
        }
        None => {
            s.carry = text;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn tails_a_file_and_fills_bound_props() {
        let dir = std::env::temp_dir().join(format!("genui-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("train.log");
        std::fs::write(&path, "step 1 loss 2.5\n").unwrap();
        let mut w = Watch::default();
        w.set(
            &json!({ "loss": { "file": path, "regex": "loss ([0-9.]+)", "every_ms": 100 },
                        "step": { "file": path, "regex": "(step [0-9]+)", "every_ms": 100 } }),
        )
        .unwrap();
        assert!(w.poll());
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(f, "step 2 loss 2.0\nstep 3 loss 1.").unwrap(); // the last line is still being written
        for s in w.sources.values_mut() {
            s.next = Instant::now();
        }
        assert!(w.poll());
        assert_eq!(w.readings["loss"].numbers, [2.5, 2.0]);
        let doc = Document::from_json_with(
            r#"{"version":"1.0","document_id":"t","revision":1,"root":{"id":"root","type":"column","children":[
              {"id":"v","type":"value","props":{"label":"loss"},"bind":{"value":"loss"}},
              {"id":"c","type":"chart","props":{"series":[]},"bind":{"series":"loss"}},
              {"id":"s","type":"status","props":{"label":"run","state":"running"},"bind":{"detail":"step"}}]}}"#,
            weaver_genui::Catalog::tiles(),
        )
        .unwrap();
        let shown = w.fill(&doc);
        assert_eq!(
            shown.node("v").unwrap().props.get("value"),
            Some(&Json::Num(2.0))
        );
        assert_eq!(
            shown
                .node("c")
                .unwrap()
                .props
                .get("series")
                .and_then(Json::as_arr)
                .map(<[Json]>::len),
            Some(2)
        );
        assert_eq!(
            shown.node("s").unwrap().props.get("detail"),
            Some(&Json::Str("step 2".into()))
        );
        assert!(
            doc.node("v").unwrap().props.get("value").is_none(),
            "the agent's document is untouched"
        );
        assert!(w
            .set(&json!({ "x": { "file": "rel.log", "regex": "(1)" } }))
            .is_err());
        assert!(w
            .set(&json!({ "x": { "file": "/a", "regex": "no group" } }))
            .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
