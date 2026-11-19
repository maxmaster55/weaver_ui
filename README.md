# weaver-genui

**Generated UI for Rust.** Describe an interface as a small JSON (or Rust)
document, let a program, a server or an LLM change it with safe patches, bind
it to live data, and draw it anywhere: with your own renderer, or with the
built-in animated SVG renderer.

<p align="center">
  <img src="assets/build.gif" width="640" alt="An operations dashboard drawing itself: each card's border is traced by a glowing pen, then its content wipes in">
</p>
<p align="center"><em>The document below, drawn in real time by the built-in renderer: a pen traces each border, then the content fills in.</em></p>

<p align="center">
  <img src="assets/patch.gif" width="640" alt="The same dashboard reflowing when a patch adds a service and a button, then reverting">
</p>
<p align="center"><em>A patch arrives: numbers glide, the chart morphs, a new list item and button slide in, then it reverts.</em></p>

- **Documents** are trees of nodes from a closed catalog (`header`, `value`,
  `chart`, `slider`, `list`, ...). They validate against limits on depth and
  size, so generated input can't run away.
- **Patches** are revisioned and atomic: a patch fully applies and validates,
  or the document is left untouched.
- **Signals** bind props to live data you supply; a source that can't be read
  shows as offline instead of a made-up value.
- **Interaction**: toggles, sliders, tables, text inputs and choices update
  locally, by pointer or keyboard; buttons hand you a command to run with
  your own permissions.
- **Logic**: documents can keep state, compute props with small safe
  formulas, change state on a press and run timers. That is enough for
  interactive lessons, simulations and quizzes, like the explainers chat
  assistants draw, and it is still plain data a model can write.
- **Made for models**: the catalog exports a JSON Schema and a prompt guide,
  so an LLM writes documents that validate, and `diff` turns a whole new
  document into a minimal patch. Stream a reply and the UI builds itself
  as the model writes.
- **Optional rendering**: layout, charts, icons and animation, each behind
  a cargo feature. The default look follows [Rune](https://github.com/anomalyco/rune)
  (dark neutral cards, a blue accent, Inter); pixel art, dark and light
  themes come too. The animated
  `Scene` draws the UI in real time, tracing every border and revealing its
  content. The core has no dependencies.

[Install](#install) · [A document in 20 lines](#a-document-in-20-lines) ·
[Interactive lessons](#interactive-lessons) ·
[Models](#generate-it-with-a-model) · [Live data](#live-data) ·
[Draw it](#draw-it) · [Gallery](#gallery) · [Tables](#tables) ·
[Keyboard and text input](#keyboard-and-text-input) · [Dialogs](#dialogs) · [Undo](#undo-and-redo) ·
[JavaScript](#javascript-and-typescript) · [Components](#components)

## Install

```toml
[dependencies]
weaver-genui = { git = "https://github.com/maxmaster55/weaver_ui" }
# or, with the built-in renderer and animation:
weaver-genui = { git = "https://github.com/maxmaster55/weaver_ui", features = ["svg", "motion"] }
```

| Feature | Adds | Uses |
| --- | --- | --- |
| *(none)* | Documents, patches, signals, interaction | nothing |
| `layout` | `Document::layout(w, h)`: a rectangle per node | [weaver-layout](https://github.com/maxmaster55/weaver-layout) |
| `svg` | `render::SvgRenderer`: draw a document to SVG | + [weaver-charts](https://github.com/maxmaster55/weaver-charts), [weaver-icons](https://github.com/maxmaster55/weaver-icons) |
| `motion` | `render::Scene` (with `svg`) and `motion::TileMotion`: animated frames | + [weave-motion](https://github.com/maxmaster55/weave-motion) |

## A document in 20 lines

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new(
    "server",
    Node::new("page", "page")
        .child(Node::new("title", "header").prop("title", "Server"))
        .child(Node::new("cpu", "value").prop("label", "CPU").bind("value", "host.cpu"))
        .child(Node::new("restart", "button")
            .prop("label", "Restart")
            .on_press(Action::command("service.restart"))),
);
doc.validate()?;

// Change it with a patch. Patches are atomic and revisioned.
doc.apply(doc.patch("rename").set("title", "title", "Server (eu-1)"))?;
assert_eq!(doc.node("title").unwrap().str_prop("title"), Some("Server (eu-1)"));

// A press gives you the command; you decide whether to run it.
match doc.press("restart")? {
    Activation::Command { command_id, .. } => assert_eq!(command_id, "service.restart"),
    _ => unreachable!(),
}
# Ok::<(), weaver_genui::Error>(())
```

The same document as JSON, which is what a server or a model would send:

```json
{
  "version": "1.0", "document_id": "server", "revision": 1,
  "root": { "id": "page", "type": "page", "children": [
    { "id": "title", "type": "header", "props": { "title": "Server" } },
    { "id": "cpu", "type": "value", "props": { "label": "CPU" }, "bind": { "value": "host.cpu" } },
    { "id": "restart", "type": "button", "props": { "label": "Restart" },
      "actions": [{ "on": "press", "action": { "kind": "invoke_registered_command", "command_id": "service.restart" } }] }
  ] }
}
```

Load it with `Document::from_json(text)`, and patches with `Patch::from_json`
and `doc.apply(patch)`. See [examples/ops-dashboard.wui.json](examples/ops-dashboard.wui.json)
and [its patch](examples/ops-dashboard.patch.json) for the dashboard above.

## Interactive lessons

A document can be a small program: it keeps **state**, computes props from
it with **formulas**, changes it with **rules** when the reader presses
something, and can run **timers**. A model can write a lesson that the
reader plays with, and you never run code from it: formulas are a tiny
bounded language over the document's own state.

<p align="center">
  <img src="assets/lesson.gif" width="680" alt="A lesson on bounded channels: pressing Send puts Msg 1 in the buffer, a second Send finds it full and the sender card lights up as suspended, Receive frees the slot and the waiting message moves in, then the capacity goes up to 2">
</p>
<p align="center"><em><a href="examples/lessons/channel.wui.json">channel.wui.json</a>: what <code>channel(1)</code> means, by trying it. One document, no host code.</em></p>

- `"state": {"count": 0}` holds named values (numbers, text, booleans, lists).
- `"bind": {"title": "='Count: ' + count"}` computes a prop. Formulas have
  arithmetic, comparisons, `c ? a : b`, lists with `map`/`filter`/`range`
  and arrow functions, and math and text functions (see
  [`expr`](src/expr.rs)). Bind `visible` to show or hide a node and
  `emphasis` to light one up.
- `"bind": {"value": "=amp"}` on a slider, toggle, stepper, choice, tabs or
  input is two-way: the control reads and writes the state `amp`.
- An `update` action changes state on a press:
  `{"kind": "update", "if": "len(queue) < capacity", "set": {"queue": "push(queue, next)"}, "else": {...}}`.
- `"timers": [{"every": 100, "if": "playing", "set": {"phase": "phase + 0.3"}}]`
  run on the clock you drive with `doc.tick(ms)` (the browser `mount` does it for you).
- `doc.hints()` reviews a lesson the way a teacher would: a slider that
  writes no state, a button without an action, state nobody sees, a chart
  whose axis rescales, a timer that never stops, no line that explains
  what just happened. Models get these back and fix them.

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new(
    "quiz",
    Node::new("page", "page")
        .child(Node::new("q", "choice").prop("items", vec!["O(n)", "O(log n)", "O(n²)"]).bind("selected", "=answer"))
        .child(Node::new("check", "button").prop("label", "Check")
            .on_press(Rule::new().set("checked", true)))
        .child(Node::new("verdict", "toast")
            .bind("message", "=answer == 'O(log n)' ? 'Right: each step halves the range.' : 'Not quite. How much is left after one step?'")
            .bind("visible", "=checked")),
)
.with_state("answer", "O(n)")
.with_state("checked", false);
doc.validate()?; // a typo in a formula or a state name is an error here

doc.press("q")?;     // the choice writes `answer`
doc.press("check")?; // the rule sets `checked`
let shown = doc.resolved(); // what renderers draw: formulas filled in, hidden nodes gone
assert_eq!(shown.node("verdict").unwrap().str_prop("message"), Some("Right: each step halves the range."));
# Ok::<(), weaver_genui::Error>(())
```

State changes are ordinary revisioned patches (`set_state`), so undo,
`diff` and streaming work as before. `Catalog::prompt()` teaches models the
formula language, and `doc.logic_errors()` tells them what failed.

<p align="center">
  <img src="assets/wave.gif" width="680" alt="A wave explorer: dragging the amplitude and frequency sliders reshapes a sine chart, and Play starts a timer that makes the wave travel">
</p>
<p align="center"><em><a href="examples/lessons/wave.wui.json">wave.wui.json</a>: sliders bound to state drive a chart, and a timer animates the phase.</em></p>

Most lessons are one of four patterns, and [`examples/lessons`](examples/lessons)
has one of each:

| Pattern | Teaches | Example |
| --- | --- | --- |
| Explorer | what a parameter does to a result | [wave](examples/lessons/wave.wui.json): sliders drive a chart |
| Simulation | what happens in a system with limits | [channel](examples/lessons/channel.wui.json): buttons send and receive |
| Step-through | how an algorithm works, one step at a time | [sort](examples/lessons/sort.wui.json): bubble sort with Step, Play and Shuffle |
| Quiz | whether it stuck | [quiz](examples/lessons/quiz.wui.json): pick, check, see why, keep score |

<table>
  <tr>
    <td><img src="assets/sort.gif" alt="A bubble sort step-through: Step compares two neighbouring bars and swaps them, then Play runs the passes until the bars are sorted"></td>
    <td><img src="assets/quiz.gif" alt="A Big-O quiz: a wrong pick shows the right answer and why, Next moves on, and a right pick raises the score"></td>
  </tr>
  <tr>
    <td align="center"><em><a href="examples/lessons/sort.wui.json">sort.wui.json</a>: Step, then Play.</em></td>
    <td align="center"><em><a href="examples/lessons/quiz.wui.json">quiz.wui.json</a>: check, see why, keep score.</em></td>
  </tr>
</table>

### Expressive motion

Every document moves with the expressive springs from
[weave-motion](https://github.com/maxmaster55/weave-motion) by default:
boxes bounce into their new places and numbers overshoot and settle.
`"motion": "standard"` tightens the springs for busy screens and `"calm"`
settles everything gently. On top of that, in every style:

- a node whose content changes swells and flashes its edge, once per
  change (a steady stream, like a playing chart, doesn't flicker),
- `emphasis` fades smoothly: `high` lights the edge in the accent colour,
  `low` recedes,
- nodes that leave (removed by a patch, or hidden by `visible`) fade out
  where they were while the rest reflow around them.

`Scene::new(..).motion(Motion::Expressive)` forces a style whatever the
document asks for.

## Generate it with a model

The catalog can describe itself. `catalog.prompt()` is a short guide (about
4 KB) to put in a system prompt, and `catalog.json_schema()` is a JSON Schema
for whole documents that you can hand to any structured-output API, so the
model can only produce documents of the right shape.

```rust
use weaver_genui::prelude::*;

let catalog = Catalog::desktop();
let guide: String = catalog.prompt();
assert!(guide.contains("- button (leaf): label*, icon, variant (primary|secondary|danger), confirm."));

let schema: String = catalog.json_schema().to_string();
assert!(schema.contains("\"$schema\":\"https://json-schema.org/draft/2020-12/schema\""));

// Whatever comes back, validate before you show it.
let reply = r#"{"version":"1.0","document_id":"m","revision":1,
  "root":{"id":"t","type":"header","props":{"title":"Hello"}}}"#;
let doc = Document::from_json_with(reply, catalog)?;
doc.validate()?;
# Ok::<(), weaver_genui::Error>(())
```

Custom components show up in both, and the legacy `watch_*` names stay
valid but are left out so models learn the current ones. Print them with
`cargo run --example schema` (add `-- --json` for the schema).

### Show it while the model is still writing

`DocumentStream` takes the reply as it streams in and, after each chunk,
gives the largest valid document so far: unfinished JSON is closed at the
last complete value, and a node shows up once it has its id, type and
required props. Feed each one to a `Scene` and the UI builds itself as the
model types.

<p align="center">
  <img src="assets/stream.gif" width="640" alt="A dashboard drawing itself node by node while its JSON streams in thirty characters at a time">
</p>

```rust
use weaver_genui::{Catalog, DocumentStream};

let reply = r#"{"version":"1.0","document_id":"d","revision":1,
  "root":{"id":"t","type":"header","props":{"title":"Hello"}}}"#;
let mut stream = DocumentStream::with_catalog(Catalog::desktop());
for chunk in reply.as_bytes().chunks(8) {
    if let Some(doc) = stream.push(std::str::from_utf8(chunk).unwrap()) {
        // scene.show(doc);
        assert!(doc.validate().is_ok());
    }
}
let doc = stream.finish()?; // strict: errors if the reply stopped early
# Ok::<(), weaver_genui::Error>(())
```

### Send whole documents, apply small patches

A model finds it easier to write the whole UI again than a patch.
`doc.diff(&next)` turns the new document into the smallest patch: nodes are
matched by id, a changed prop becomes one `set_property`, and a reordered
list moves only the items that left their order. The renderer then animates
just those changes.

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new("d", Node::new("page", "page")
    .child(Node::new("title", "header").prop("title", "Server"))
    .child(Node::new("cpu", "value").prop("label", "CPU")));

// The model's next answer: a new title and one more value.
let next = Document::new("d", Node::new("page", "page")
    .child(Node::new("title", "header").prop("title", "Server (eu-1)"))
    .child(Node::new("cpu", "value").prop("label", "CPU"))
    .child(Node::new("mem", "value").prop("label", "Memory")));

let patch = doc.diff(&next);
assert_eq!(patch.operations.len(), 2); // one set_property, one insert_child
doc.apply(&patch)?;
assert_eq!(doc.root, next.root);
# Ok::<(), weaver_genui::Error>(())
```

## Live data

You register the sources; documents only name them. That keeps device,
network and app state out of anything a model can write.

```rust
use weaver_genui::prelude::*;

struct Host { cpu: f64 }

let doc = Document::new(
    "d",
    Node::new("cpu", "value").prop("label", "CPU").bind("value", "host.cpu"),
);
let mut signals = Signals::<Host>::new();
signals.number("host.cpu", |host| host.cpu);

let reading = signals.read_bound(doc.node("cpu").unwrap(), "value", &Host { cpu: 41.0 });
assert_eq!(reading.unwrap().text, "41");
```

`signals.tick(&doc, &context, now_ms)` samples bound numbers about once a
second and keeps a short history for sparklines and charts.

<p align="center">
  <img src="assets/tasks.gif" width="560" alt="A job board whose progress bars and status chips follow real background tasks">
</p>
<p align="center"><em>A job board driven by <a href="https://github.com/maxmaster55/weaver-tasks">weaver-tasks</a>: rebuild the document from <code>tasks.snapshot()</code> each frame and the scene animates the difference. See <a href="examples/tasks.rs">examples/tasks.rs</a>.</em></p>

## Draw it

With the `svg` feature, one call gives you an SVG string. Layout is flexbox
and grid: `row` lays children out side by side, other containers stack them,
and props like `width`, `height`, `grow`, `gap`, `padding`, `align`,
`justify`, `columns` and `span` override the defaults on any node.

```rust
use weaver_genui::prelude::*;
use weaver_genui::render::SvgRenderer;

let doc = Document::new(
    "d",
    Node::new("page", "page")
        .child(Node::new("title", "header").prop("title", "Hello").prop("icon", "sparkles"))
        .child(Node::new("load", "arc_meter").prop("label", "Load").prop("value", 64)),
);
let svg = SvgRenderer::new(400.0, 300.0).render(&doc);
assert!(svg.starts_with("<svg"));
```

Add `motion` and use a `Scene` to animate. Call `show` whenever the document
changes, and `advance` once per frame:

```rust
use weaver_genui::prelude::*;
use weaver_genui::render::{Scene, SvgRenderer};

let doc = Document::new("d", Node::new("v", "value").prop("label", "Users").prop("value", 10));
let mut scene = Scene::new(SvgRenderer::new(300.0, 120.0));
scene.show(&doc);
while scene.advance(1.0 / 60.0) {
    let _frame: String = scene.svg(); // hand it to your window, file or browser
}
```

Nodes fade and slide in with a stagger, moved nodes spring to their new
rectangles, numbers count to their new value and chart series morph.
`scene.set_reduced_motion(true)` skips straight to the end.

### Themes

The default look, `Theme::rune()`, follows
[Rune](https://github.com/anomalyco/rune) (anomalyco's native GPU UI
framework): its dark neutral tokens, a blue accent, 12 px rounded cards with
a hairline edge, Inter for text and Geist Mono for numbers. Every GIF on this
page uses it. Both fonts are free; install them (or load them in your web
page) and the renderer picks them up, otherwise it falls back to the usual
system fonts.

`Theme::pixel()` is pixel art after the
[Glowgrid](https://github.com/maxmaster55/pixal_design_system) design system:
a dark world lit by glowing orange and gold, stepped corners, hard black
shadows, Pixelify Sans, Silkscreen and VT323. `Theme::dark()` and
`Theme::light()` are plain rounded looks. Pick one with `.theme(...)`, or by
name with `Theme::named("pixel")`. Every colour, the corners, the shadow and each
typeface are fields you can change.

```rust
use weaver_genui::render::{SvgRenderer, Theme};

let pixel = SvgRenderer::new(760.0, 480.0).theme(Theme::pixel());
let mine = SvgRenderer::new(760.0, 480.0).theme(Theme { accent: "#4bc6e9".into(), ..Theme::rune() });
# let _ = (pixel, mine);
```

<table>
  <tr>
    <td><img src="assets/pixel.png" alt="The dashboard in the pixel theme: stepped corners, hard black shadows, orange and gold accents, pixel type"></td>
    <td><img src="assets/light.png" alt="The patched dashboard in the light theme"></td>
  </tr>
  <tr>
    <td align="center"><em><code>Theme::pixel()</code></em></td>
    <td align="center"><em><code>Theme::light()</code></em></td>
  </tr>
</table>

Prefer your own renderer? Use `doc.layout(w, h)` for rectangles and match on
`doc.kind_of(node)`: every catalog entry maps to one of a fixed set of `Kind`s.

## Gallery

Four small apps from [examples/gallery.rs](examples/gallery.rs), each one
document plus a few patches or key presses, in the default theme.

<table>
  <tr>
    <td><img src="assets/music.gif" alt="A music player draws itself, the song plays on, the queue moves up to the next track, then it pauses"></td>
    <td><img src="assets/weather.gif" alt="A weather screen draws itself, then switches from today's hourly line chart to the week's bar chart"></td>
  </tr>
  <tr>
    <td align="center"><em>Music: progress, a volume slider and a queue that moves up.</em></td>
    <td align="center"><em>Weather: one patch turns the line chart into the week's bars.</em></td>
  </tr>
  <tr>
    <td><img src="assets/signin.gif" alt="A sign-in form: the user tabs in, types an email and a hidden password, flips a toggle, and a toast says they are signed in"></td>
    <td><img src="assets/system.gif" alt="A system monitor with live numbers, a sparkline, core meters and a terminal log that grows"></td>
  </tr>
  <tr>
    <td align="center"><em>Sign in: typed with the keyboard, the password stays hidden.</em></td>
    <td align="center"><em>System monitor: numbers count, the sparkline scrolls, the log grows.</em></td>
  </tr>
</table>

## Tables

A `table` takes `columns` and `rows`. Numeric columns are right-aligned and
sort as numbers; pressing a header (or Left/Right and Enter with `Focus`)
sorts by it, and pressing again flips the order. In a `Scene` the rows
spring to their new places, whether the sort changed or new rows arrived
in a patch.
Set `align` (`"left"`/`"right"` per column) to keep alignment fixed while
the data changes, and `empty` for the line shown when there are no rows.

```rust
use weaver_genui::prelude::*;

let rows = Json::Arr(vec![
    Json::Arr(vec!["api".into(), 112.into()]),
    Json::Arr(vec!["cdn".into(), 9.into()]),
]);
let mut doc = Document::new(
    "d",
    Node::new("svc", "table").prop("columns", vec!["Service", "p95 ms"]).prop("rows", rows),
);
doc.validate()?;
doc.sort_table("svc", "p95 ms")?; // or a press on the header
assert_eq!(weaver_genui::table::display_order(doc.node("svc").unwrap()), [1, 0]);
# Ok::<(), weaver_genui::Error>(())
```

<p align="center">
  <img src="assets/table.gif" width="560" alt="A services table sorting by latency, flipping to descending, then reordering itself as new numbers arrive">
</p>

## Keyboard and text input

`Focus` turns keys into the same bounded changes a pointer makes. Tab and
Shift-Tab move through the controls in tree order, Enter and Space press,
and the arrows, Home and End move sliders, steppers, tabs and choices (by
the node's `step` prop, or a twentieth of the range).

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new(
    "d",
    Node::new("page", "page")
        .child(Node::new("night", "toggle").prop("label", "Night light").prop("on", false))
        .child(Node::new("bright", "slider").prop("label", "Brightness").prop("value", 40).prop("max", 100).prop("step", 10)),
);
let mut focus = Focus::new();
focus.key(&mut doc, Key::Tab)?;   // the toggle
focus.key(&mut doc, Key::Space)?; // on
focus.key(&mut doc, Key::Tab)?;   // the slider
focus.key(&mut doc, Key::Right)?; // 40 -> 50
assert_eq!(doc.node("bright").unwrap().num_prop("value"), Some(50.0));
# Ok::<(), weaver_genui::Error>(())
```

Text `input`s take typing the same way: `Key::Char` appends, `Key::Backspace`
deletes, and Enter runs the input's command with the text in `args.value`.
The text never grows past `max_length` (200 unless set), and `secret: true`
shows dots.

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new(
    "d",
    Node::new("q", "input")
        .prop("label", "Search")
        .prop("placeholder", "Service name")
        .on_press(Action::command("search")),
);
let mut focus = Focus::new();
focus.set("q");
for c in "api".chars() {
    focus.key(&mut doc, Key::Char(c))?;
}
match focus.key(&mut doc, Key::Enter)? {
    Activation::Command { command_id, args } => {
        assert_eq!(command_id, "search");
        assert_eq!(args.unwrap().get("value").and_then(|v| v.as_str()), Some("api"));
    }
    _ => unreachable!(),
}
# Ok::<(), weaver_genui::Error>(())
```

Draw the ring with `scene.focus(focus.current(&doc))`: it springs from
control to control and fades in and out, and reduced motion snaps it. In
the browser, `mount` does all of this for you, and a click into an input
focuses it for typing. The caret is steady, not blinking, and fades in with
the ring.

<p align="center">
  <img src="assets/focus.gif" width="520" alt="A focus ring moving through a settings panel: a toggle flips on, a brightness slider steps up, a scale choice moves to 150%, then focus lands on the buttons">
</p>

### Confirm before destructive commands

Give a button a `confirm` text and its command needs two presses: the
first turns the button red and shows the question, the second runs it.
Pressing anything else, tabbing away or Escape cancels.

<p align="center">
  <img src="assets/confirm.gif" width="560" alt="A Remove all button turns red and asks Really remove all?, the second press empties the table, and undo brings the rows back">
</p>

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new("d", Node::new("wipe", "button")
    .prop("label", "Delete all")
    .prop("confirm", "Really delete?")
    .on_press(Action::command("delete_all")));
assert_eq!(doc.press("wipe")?, Activation::Changed); // asks first
assert!(matches!(doc.press("wipe")?, Activation::Command { .. }));
# Ok::<(), weaver_genui::Error>(())
```

### Dialogs

A `dialog` is a container with a `title` that stays hidden until a button
opens it (`Action::open_dialog(id)`, or `open_dialog` in JSON). While it is
open it is modal: Tab stays inside it, Escape or a `close_dialog` button
closes it, and so does pressing the dimmed page around it. The page fades
back and the dialog springs in.

<p align="center">
  <img src="assets/dialog.gif" width="620" alt="The page dims, a Delete weaver-site? dialog springs in, the focus ring moves between Cancel and Delete, and Escape closes it">
</p>

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new("d", Node::new("page", "page")
    .child(Node::new("about", "button").prop("label", "About").on_press(Action::open_dialog("info")))
    .child(Node::new("info", "dialog").prop("title", "About")
        .child(Node::new("ok", "button").prop("label", "OK").on_press(Action::CloseDialog))));
doc.press("about")?;
assert_eq!(doc.focus_order(), ["ok"]); // modal
Focus::new().key(&mut doc, Key::Escape)?;
assert!(doc.open_dialog().is_none());
# Ok::<(), weaver_genui::Error>(())
```

### Undo and redo

Wrap changes in a `History` and step back and forth. Undo is itself a
patch (from `diff`), so the revision moves on and the renderer animates the
step back. `edit_grouped` makes a run of keystrokes one step.

```rust
use weaver_genui::prelude::*;

let mut doc = Document::new("d", Node::new("name", "input").prop("label", "Name").prop("value", ""));
let (mut history, mut focus) = (History::new(), Focus::new());
focus.set("name");
for c in "Ada".chars() {
    history.edit_grouped(&mut doc, "name", |doc| focus.key(doc, Key::Char(c)))?;
}
history.undo(&mut doc)?; // the whole word goes
assert_eq!(doc.node("name").unwrap().str_prop("value"), Some(""));
# Ok::<(), weaver_genui::Error>(())
```

## Agent windows

`Catalog::tiles()` is a closed, strictly typed component set for windows an
agent opens and drives: `heading`, `text`, `markdown`, `diff`, `value`,
`meter`, `progress`, `status`, `kv`, `table`, `log`, `checklist`, `steps`,
`chart` (line, area, bar or donut, drawn with weaver-charts), `gauge`,
`diagram` (boxes joined by arrows), `button`, `toggle` and `approval`. A misspelt prop or a value of the
wrong type is an error that says what was expected, so a model can correct
itself. Tile actions only `emit` events back to the agent, and
`"confirm": true` makes the host ask the user first.

```rust
use weaver_genui::tiles::Interaction;
use weaver_genui::{Activation, Catalog, Document};

let mut doc = Document::from_json_with(
    r#"{"version":"1.0","document_id":"review","revision":1,
        "root":{"id":"root","type":"column","children":[
          {"id":"ask","type":"approval","props":{"title":"Apply the fix?"},
           "actions":[{"on":"approve","action":{"kind":"emit","event":"apply","confirm":true}},
                      {"on":"deny","action":{"kind":"emit","event":"skip"}}]}]}}"#,
    Catalog::tiles(),
)?;
let answer = doc.interact("ask", Interaction::Approve)?;
assert!(matches!(answer, Activation::Emit { confirm: true, .. }));
# Ok::<(), weaver_genui::Error>(())
```

`tiles::catalog_json()` describes the set for a model. Nodes carry an
`emphasis` (`low`, `normal`, `high`) and documents a `motion` character
(`standard`, `expressive`, `calm`); patches can also `insert_node` and
`move_node` next to a sibling id. Hosts that draw tiles themselves animate them
with `motion::TileMotion` (feature `motion`).

[`tools/genui-mcp`](tools/genui-mcp) is an MCP server that opens these
documents as native desktop windows, so an agent can show its progress and ask
for approvals. It also opens [interactive lessons](#interactive-lessons):
ask your agent to explain something and it can open a window you play with.
The server tells the agent when a question calls for a lesson rather than a
status window, which pattern fits (explorer, simulation, step-through or
quiz), gives it a worked example of each, and sends back hints when a lesson
it wrote would not teach well. The windows look and move like the rest of this page: the Rune
theme by default (or `pixel`, or your desktop's theme), and every card drawn by
a pen as it appears.

<table>
  <tr>
    <td><img src="assets/agent-window.gif" alt="An agent window drawing itself card by card, then updating as the agent works through its plan"></td>
    <td><img src="tools/genui-mcp/assets/lesson-window.gif" alt="A lesson window an agent opened: Send fills a bounded channel's buffer, a second Send suspends the sender, Receive frees it"></td>
  </tr>
  <tr>
    <td align="center"><em>An agent's progress window.</em></td>
    <td align="center"><em>A lesson window, clicked through by hand.</em></td>
  </tr>
</table>

Install it, with the fonts, and register it with Claude Code, Codex, opencode
and Antigravity in one go (Debian/Ubuntu/Mint, Fedora, Arch, openSUSE or
NixOS):

```sh
git clone https://github.com/maxmaster55/weaver_ui && cd weaver_ui && ./install.sh
```

Later, `./update.sh` in the same folder pulls the latest version and
rebuilds it, keeping your settings.

`./install.sh --style pixel` (or `system`) picks another look; change it later in
`~/.config/weaver-genui/style`. `./install.sh --uninstall` removes it. [`wasm/`](wasm) builds the same documents and motion for the
browser as a small C ABI with a JavaScript wrapper.

## JavaScript and TypeScript

The whole library, renderer included, also runs in the browser and Node
through WebAssembly. `mount(element, doc)` draws a document, animates its
changes, and handles clicks, the keyboard and typing. See
[bindings/js](bindings/js/README.md) and its [demo page](bindings/js/demo/index.html).

```js
import { init, Document, mount } from "weaver-genui";
await init();
mount(document.querySelector("#app"), Document.fromJson(json), {
  onCommand: ({ command }) => run(command),
});
```

## Components

| Group | Types |
| --- | --- |
| Layout | `page`, `column`, `row`, `panel` / `card`, `list`, `button_group`, `quick_actions` |
| Content | `header`, `text`, `label`, `value`, `status`, `badge`, `icon`, `divider`, `code`, `terminal` |
| Data | `table`, `chart` (line, area, bar, donut), `sparkline`, `meter`, `arc_meter`, `progress` |
| Input | `button`, `input`, `toggle`, `slider`, `choice`, `stepper`, `tabs`, `item` |
| Logic | document `state` and `timers`, `=formula` bindings, `update` actions |
| Feedback | `toast`, `loading`, `empty`, `error` |

Icons are any of the 4,400+ names in [weaver-icons](https://github.com/maxmaster55/weaver-icons).
Need your own types? Extend a catalog:

```rust
use weaver_genui::{Catalog, Component, Kind};

let catalog = Catalog::standard()
    .with(Component::leaf("rating").requires(["stars"]))
    .with(Component::leaf("switch").kind(Kind::Toggle));
assert!(catalog.get("rating").is_some());
```

`Catalog::standard()` uses compact limits (depth 6, 80 nodes) that suit small
screens and model output; `Catalog::desktop()` allows depth 16 and 2,000 nodes.
The older `watch_*` type names are still accepted.

## Regenerate the GIFs

```sh
sh scripts/gifs.sh
```

Each GIF comes from an example in [examples/](examples) that writes SVG
frames. The script needs ImageMagick and `rsvg-convert` (librsvg).

## Test

```sh
cargo test                # core, no dependencies
cargo test --all-features # with layout, rendering and motion
```

## License

MIT.
