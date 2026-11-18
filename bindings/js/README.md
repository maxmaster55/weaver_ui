# weaver-genui for JavaScript

The [weaver-genui](../../README.md) Rust library compiled to WebAssembly, with
a small JavaScript API and TypeScript types. You get the same documents,
atomic patches, live values and animated SVG renderer in the browser or in
Node.

<p align="center">
  <img src="../../assets/patch.gif" width="560" alt="A dashboard animating as a patch is applied">
</p>

## Build

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100
sh build.sh      # writes pkg/
npm test
```

## Use it in a page

```js
import { init, Document, mount } from "weaver-genui";

await init();
const doc = Document.fromJson(await (await fetch("dashboard.wui.json")).text());

const view = mount(document.querySelector("#app"), doc, {
  theme: "rune", // the default; also "pixel", "dark" or "light"
  onCommand: ({ command, args }) => console.log("run", command, args),
});

// Later: a server or model sends a patch.
doc.apply(patch);   // atomic: throws and changes nothing if it is invalid
view.update();      // animates the change
```

`mount` draws the document, animates every change with springs (and
respects `prefers-reduced-motion`), and handles input: toggles, tabs,
choices, sliders and table headers change locally, text inputs take typing,
and buttons (or Enter in an input) call `onCommand` so you decide what
actually runs. The element joins the page's tab order: <kbd>Tab</kbd> moves
between controls, arrows and <kbd>Enter</kbd> act, and Tab past the last
control moves on to the rest of the page.

Try [demo/index.html](demo/index.html): build, run `python3 -m http.server`
in the repository root and open `/bindings/js/demo/`. It shows the animated
dashboard, and a searchable, sortable services table driven from
`onCommand`.

## Live values

```js
import { Signals } from "weaver-genui";

// A node with "bind": { "value": "host.cpu" } shows this value.
const signals = new Signals({ "host.cpu": 41 });
const view = mount(el, doc, { signals });

setInterval(() => {
  signals.set("host.cpu", readCpu());
  view.update();
}, 1000);
```

## Without the DOM

```js
import { readFileSync } from "node:fs";
import { init, Document, Renderer, Scene } from "weaver-genui";

await init(readFileSync("node_modules/weaver-genui/pkg/wasm/weaver_genui_bg.wasm"));

const doc = Document.fromJson(json);
const svg = new Renderer(760, 480, { theme: "light" }).render(doc);

const scene = new Scene(760, 480).show(doc);
while (scene.advance(1 / 30)) frames.push(scene.svg());
```

## Ask a model for a document

```js
import { catalogPrompt, catalogSchema, Document, DocumentStream } from "weaver-genui";

const system = "You design dashboards.\n\n" + catalogPrompt();
const schema = catalogSchema(); // JSON Schema for structured output
const reply = await callYourModel({ system, schema, prompt: "CPU and memory for host eu-1" });
const doc = Document.fromJson(reply); // throws if it is not a valid document
```

Stream the reply to show the UI while the model is still writing:

```js
const stream = new DocumentStream();
for await (const chunk of modelReply) {
  const partial = stream.push(chunk); // null until something new is complete
  if (partial) view.update(partial);
}
const doc = stream.finish(); // throws if the reply stopped early
```

When the model answers again with a whole new document, apply only what
changed, so the page animates instead of redrawing:

```js
const patch = doc.update(nextReply); // = doc.apply(doc.diff(nextReply))
console.log(patch.operations.length); // e.g. 2: a new title, one more value
```

## API

| | |
| --- | --- |
| `Document.fromJson(textOrObject, { catalog })` | Parse and validate. `catalog: "desktop"` allows bigger trees. |
| `doc.apply(patch)` / `doc.set(id, prop, value)` | Change it atomically. |
| `doc.diff(next)` / `doc.update(next)` | The smallest patch to a whole new document, or apply it. |
| `doc.undo()` / `doc.redo()` / `doc.canUndo` / `doc.canRedo` | Every change made through `doc` is an undo step; typing into one input or dragging one slider is a single step. `mount` binds Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z. |
| `doc.node(id)` / `doc.toJson()` / `doc.revision` | Read it. |
| `doc.press(id)` / `doc.press({x, y}, {width, height})` | Press by id or by point. Returns `{ type: "none" \| "changed" \| "command" \| "emit" }`. |
| `doc.setValue(id, value)` | Set a control's value as a user would. |
| `doc.layout(width, height)` | `{ id: { x, y, width, height } }` for your own renderer. |
| `new Signals(values)` / `.set(id, value)` / `.tick(doc)` | Live values and history. |
| `new Renderer(w, h, { theme })` / `.render(doc, signals?)` | One SVG string. |
| `new Scene(w, h, { theme, reducedMotion })` | `.show(doc, signals?)`, `.advance(dt)`, `.settle()`, `.svg()`. |
| `mount(element, doc, options)` | All of the above, wired to the DOM, including the keyboard: Tab into the element, arrows and Enter act, Escape cancels a button waiting for confirmation, Ctrl/Cmd+Z undoes, Tab past the last control leaves. |
| `doc.key(focused, event.key, { shift })` / `doc.focusOrder()` / `doc.focusableAt(point, size)` / `scene.focus(id)` | Keyboard focus and typing without `mount`. |
| `new DocumentStream({ catalog })` / `.push(chunk)` / `.finish()` | Build a document from a reply as it streams in. |
| `catalogPrompt({ catalog })` / `catalogSchema({ catalog })` | Describe the components to a model: a prompt guide and a JSON Schema. |

The `.wasm` file is about 1.5 MB (most of it is the 4,400 icons).
