//! `weaver-genui`: drive weaver-genui windows from a shell or any program,
//! over the same Unix-socket protocol the MCP server uses. Prints JSON.
//!
//! Arguments are parsed by hand: a handful of subcommands does not justify
//! a parser dependency, and the viewer binary does the same.

use genui_mcp::{client, valid_window_id};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

const USAGE: &str = "\
usage: weaver-genui <command> [args]

  list                                    open windows
  open <id> [--title T] [--width W] [--height H] [DOC]
                                          open a window showing DOC
  set <id> [DOC]                          replace a window's document
  patch <id> [--base REV] [OPS]           apply patch operations (array or one op)
  watch <id> [SOURCES]                    link live sources ({id: {file, regex, ...} | null})
  events <id> [--wait SECS]               take unread events (wait up to 120 s for one)
  subscribe <id> [--event NAME] [-- CMD ARGS...]
                                          print every event as a JSON line as it
                                          happens, until the window closes; with
                                          CMD, run it per event instead (event JSON
                                          on stdin, WEAVER_EVENT/WEAVER_NODE set)
  close <id>                              close a window

JSON arguments (DOC, OPS, SOURCES): inline JSON text, @FILE, or - / omitted
for stdin.";

type Result<T> = std::result::Result<T, String>;

/// Splits `args` into positionals and `--flag value` options, stopping at
/// `--` (everything after it is returned as the trailing command).
struct Args {
    positional: Vec<String>,
    options: Vec<(String, String)>,
    command: Vec<String>,
}

impl Args {
    fn parse(raw: &[String], flags: &[&str]) -> Result<Args> {
        let mut args = Args {
            positional: vec![],
            options: vec![],
            command: vec![],
        };
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            if a == "--" {
                args.command = it.cloned().collect();
                break;
            } else if flags.contains(&a.as_str()) {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                args.options.push((a.clone(), v.clone()));
            } else if a.starts_with("--") {
                return Err(format!("unknown option {a}"));
            } else {
                args.positional.push(a.clone());
            }
        }
        Ok(args)
    }

    fn opt(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn num(&self, name: &str) -> Result<Option<f64>> {
        self.opt(name)
            .map(|v| {
                v.parse()
                    .map_err(|_| format!("{name}: `{v}` is not a number"))
            })
            .transpose()
    }

    /// The window id: the first positional.
    fn id(&self) -> Result<String> {
        let id = self.positional.first().ok_or("missing window id")?;
        if !valid_window_id(id) {
            return Err(format!("invalid window id `{id}`: use a-z, 0-9, - and _"));
        }
        Ok(id.clone())
    }

    /// The JSON argument after the id: inline text, @file, or stdin.
    fn json(&self) -> Result<Value> {
        if self.positional.len() > 2 {
            return Err(format!("unexpected argument `{}`", self.positional[2]));
        }
        let text = match self.positional.get(1).map(String::as_str) {
            None | Some("-") => {
                let mut s = String::new();
                std::io::stdin()
                    .read_to_string(&mut s)
                    .map_err(|e| e.to_string())?;
                s
            }
            Some(arg) => match arg.strip_prefix('@') {
                Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
                None => arg.to_string(),
            },
        };
        serde_json::from_str(&text).map_err(|e| format!("bad JSON: {e}"))
    }
}

/// Runs `command` for one event, with the event on its stdin.
fn run_for(command: &[String], event: &Value) {
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..]).stdin(Stdio::piped());
    for (var, key) in [
        ("WEAVER_EVENT", "event"),
        ("WEAVER_NODE", "node_id"),
        ("WEAVER_KIND", "kind"),
    ] {
        if let Some(v) = event[key].as_str() {
            cmd.env(var, v);
        }
    }
    match cmd.spawn() {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = writeln!(stdin, "{event}");
            }
            if let Err(e) = child.wait() {
                eprintln!("weaver-genui: {}: {e}", command[0]);
            }
        }
        Err(e) => eprintln!("weaver-genui: cannot run {}: {e}", command[0]),
    }
}

fn subscribe(args: &Args) -> Result<Value> {
    let id = args.id()?;
    let only = args.opt("--event");
    let mut out = std::io::stdout().lock();
    client::subscribe(&id, |event| {
        // `closed` always ends the stream; pass it on to a reader, not to CMD.
        let closed = event["kind"] == "closed";
        let wanted = only.map_or(true, |name| event["event"] == name);
        if args.command.is_empty() {
            if wanted || closed {
                // A reader that went away (a closed pipe) ends the stream.
                return writeln!(out, "{event}").and_then(|_| out.flush()).is_ok();
            }
        } else if wanted && !closed {
            run_for(&args.command, &event);
        }
        true
    })?;
    Ok(Value::Null)
}

fn run(raw: &[String]) -> Result<Value> {
    let (cmd, rest) = raw.split_first().ok_or(USAGE)?;
    let flags: &[&str] = match cmd.as_str() {
        "open" => &["--title", "--width", "--height"],
        "patch" => &["--base"],
        "events" => &["--wait"],
        "subscribe" => &["--event"],
        _ => &[],
    };
    let args = Args::parse(rest, flags)?;
    if !args.command.is_empty() && cmd != "subscribe" {
        return Err("`--` is only for subscribe".into());
    }
    match cmd.as_str() {
        "list" => Ok(json!({ "windows": client::list() })),
        "open" => {
            let id = args.id()?;
            let title = args.opt("--title").unwrap_or(&id).to_string();
            let size = client::Size {
                width: args.num("--width")?,
                height: args.num("--height")?,
            };
            let revision = client::open(&id, &title, &args.json()?, size)?;
            Ok(json!({ "window_id": id, "revision": revision }))
        }
        "set" => {
            let id = args.id()?;
            Ok(json!({ "window_id": id, "revision": client::set_document(&id, &args.json()?)? }))
        }
        "patch" => {
            let id = args.id()?;
            let ops = match args.json()? {
                op @ Value::Object(_) => json!([op]),
                ops => ops,
            };
            let base = args.opt("--base").map(|b| {
                b.parse::<i64>()
                    .map(Value::from)
                    .map_err(|_| format!("--base: `{b}` is not a revision"))
            });
            let base = base.transpose()?;
            Ok(json!({ "window_id": id, "revision": client::patch(&id, &ops, base.as_ref())? }))
        }
        "watch" => {
            let id = args.id()?;
            Ok(json!({ "window_id": id, "sources": client::watch(&id, &args.json()?)? }))
        }
        "events" => {
            let id = args.id()?;
            let wait = args
                .num("--wait")?
                .unwrap_or(0.0)
                .clamp(0.0, client::MAX_WAIT.as_secs_f64());
            let (events, closed) = client::events(&id, Duration::from_secs_f64(wait))?;
            Ok(json!({ "window_id": id, "events": events, "closed": closed }))
        }
        "subscribe" => subscribe(&args),
        "close" => {
            let id = args.id()?;
            client::close(&id)?;
            Ok(json!({ "window_id": id, "closed": true }))
        }
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            Ok(Value::Null)
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match run(&raw) {
        Ok(Value::Null) => ExitCode::SUCCESS,
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("weaver-genui: {e}");
            ExitCode::FAILURE
        }
    }
}
